//! One send to the 3DS: serve the files, hand FBI the URL list, wait for its reply.

use crate::scan::GameFile;
use crate::server::{Progress, Server};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const TICK: Duration = Duration::from_millis(100);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Starting,
    Connecting,
    Sending,
    Done,
    Failed(String),
    Cancelled,
}

impl Phase {
    pub fn is_finished(&self) -> bool {
        matches!(self, Phase::Done | Phase::Failed(_) | Phase::Cancelled)
    }
}

pub struct Transfer {
    pub files: Vec<GameFile>,
    pub progress: Arc<Progress>,
    pub phase: Arc<Mutex<Phase>>,
    cancel: Arc<AtomicBool>,
}

impl Transfer {
    /// Starts the worker thread. `host_ip: None` detects the LAN address.
    /// `on_change` is called whenever the phase or progress may have changed.
    pub fn start(
        target: SocketAddr,
        http_port: u16,
        files: Vec<GameFile>,
        host_ip: Option<Ipv4Addr>,
        on_change: impl Fn() + Send + 'static,
    ) -> Transfer {
        let t = Transfer {
            progress: Arc::new(Progress::new(files.len())),
            phase: Arc::new(Mutex::new(Phase::Starting)),
            cancel: Arc::new(AtomicBool::new(false)),
            files,
        };
        let worker = Worker {
            target,
            http_port,
            files: t.files.clone(),
            host_ip,
            progress: t.progress.clone(),
            phase: t.phase.clone(),
            cancel: t.cancel.clone(),
            on_change: Box::new(on_change),
        };
        thread::spawn(move || {
            let end = worker.run().unwrap_or_else(Phase::Failed);
            worker.set(end);
        });
        t
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn phase(&self) -> Phase {
        self.phase.lock().unwrap().clone()
    }
}

/// The local address the OS would use to reach `toward` (no packet is sent).
/// Picking the route to the 3DS gets the right interface with a VPN or two NICs.
pub fn detect_host_ip(toward: Ipv4Addr) -> io::Result<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.connect((toward, 5000))?;
    match sock.local_addr()? {
        SocketAddr::V4(a) => Ok(*a.ip()),
        SocketAddr::V6(_) => Err(io::Error::other("no IPv4 address")),
    }
}

struct Worker {
    target: SocketAddr,
    http_port: u16,
    files: Vec<GameFile>,
    host_ip: Option<Ipv4Addr>,
    progress: Arc<Progress>,
    phase: Arc<Mutex<Phase>>,
    cancel: Arc<AtomicBool>,
    on_change: Box<dyn Fn() + Send>,
}

impl Worker {
    fn set(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
        (self.on_change)();
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Returns the final phase; the HTTP server is stopped when this returns.
    fn run(&self) -> Result<Phase, String> {
        let toward = match self.target.ip() {
            std::net::IpAddr::V4(ip) => ip,
            std::net::IpAddr::V6(_) => return Err("The 3DS IP must be IPv4".into()),
        };
        let host = match self.host_ip {
            Some(ip) => ip,
            None => detect_host_ip(toward).map_err(|e| format!("Cannot detect this computer's IP: {e}"))?,
        };
        let server = Server::start(self.http_port, self.files.clone(), self.progress.clone())
            .map_err(|e| format!("Cannot open HTTP port {}: {e}", self.http_port))?;

        self.set(Phase::Connecting);
        let Some(mut sock) = self.connect()? else {
            return Ok(Phase::Cancelled);
        };
        let names: Vec<String> = self.files.iter().map(|f| f.name.clone()).collect();
        let payload = crate::payload::build(host, server.port(), &names);
        sock.write_all(&payload)
            .map_err(|e| format!("Cannot send the list to the 3DS: {e}"))?;

        self.set(Phase::Sending);
        sock.set_read_timeout(Some(TICK)).map_err(|e| e.to_string())?;
        let mut ack = [0u8; 1];
        loop {
            if self.cancelled() {
                return Ok(Phase::Cancelled);
            }
            match sock.read(&mut ack) {
                Ok(0) => return Err("3DS closed the connection without confirming".into()),
                Ok(_) => return Ok(Phase::Done),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    (self.on_change)()
                }
                Err(e) => return Err(format!("Connection to the 3DS failed: {e}")),
            }
        }
    }

    /// Connects on a helper thread so Cancel works while the OS is still trying.
    /// `Ok(None)` means cancelled.
    fn connect(&self) -> Result<Option<TcpStream>, String> {
        let (tx, rx) = mpsc::channel();
        let target = self.target;
        thread::spawn(move || {
            let _ = tx.send(TcpStream::connect_timeout(&target, CONNECT_TIMEOUT));
        });
        loop {
            match rx.recv_timeout(TICK) {
                Ok(Ok(s)) => return Ok(Some(s)),
                Ok(Err(e)) => return Err(format!("Cannot connect to the 3DS at {}: {e}", self.target)),
                Err(mpsc::RecvTimeoutError::Timeout) if self.cancelled() => return Ok(None),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Connect thread died".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::temp_dir;
    use std::net::TcpListener;
    use std::time::Instant;

    fn game(name: &str, content: &[u8]) -> GameFile {
        let path = temp_dir("transfer").join(name);
        std::fs::write(&path, content).unwrap();
        GameFile {
            name: name.into(),
            path,
            size: content.len() as u64,
        }
    }

    fn wait_finished(t: &Transfer, limit: Duration) -> Phase {
        let start = Instant::now();
        while start.elapsed() < limit {
            let p = t.phase();
            if p.is_finished() {
                return p;
            }
            thread::sleep(Duration::from_millis(20));
        }
        t.phase()
    }

    fn http_get(url: &str) -> Vec<u8> {
        let rest = url.strip_prefix("http://").unwrap();
        let (addr, path) = rest.split_once('/').unwrap();
        let mut s = TcpStream::connect(addr).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn host_ip_faces_the_target() {
        assert_eq!(detect_host_ip(Ipv4Addr::LOCALHOST).unwrap(), Ipv4Addr::LOCALHOST);
    }

    #[test]
    fn full_flow() {
        let files = vec![game("a b.cia", &[1u8; 70_000]), game("c.3dsx", b"hello")];
        let fake = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = fake.local_addr().unwrap();
        let three_ds = thread::spawn(move || {
            let (mut s, _) = fake.accept().unwrap();
            let mut len = [0u8; 4];
            s.read_exact(&mut len).unwrap();
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            s.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            let urls: Vec<_> = body.lines().map(String::from).collect();
            for u in &urls {
                http_get(u);
            }
            s.write_all(&[0]).unwrap();
            urls
        });

        let t = Transfer::start(target, 0, files, Some(Ipv4Addr::LOCALHOST), || {});
        assert_eq!(wait_finished(&t, Duration::from_secs(5)), Phase::Done);
        let urls = three_ds.join().unwrap();
        assert_eq!(urls.len(), 2);
        assert!(urls[0].starts_with("http://127.0.0.1:"));
        assert!(urls[0].ends_with("/a%20b.cia"));
        assert_eq!(t.progress.sent[0].load(Ordering::SeqCst), 70_000);
        assert_eq!(t.progress.sent[1].load(Ordering::SeqCst), 5);
    }

    #[test]
    fn connection_refused_fails() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = closed.local_addr().unwrap();
        drop(closed);
        let t = Transfer::start(target, 0, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
        assert!(matches!(wait_finished(&t, Duration::from_secs(5)), Phase::Failed(_)));
    }

    #[test]
    fn closed_without_reply_fails() {
        let fake = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = fake.local_addr().unwrap();
        thread::spawn(move || {
            let (s, _) = fake.accept().unwrap();
            thread::sleep(Duration::from_millis(200));
            drop(s);
        });
        let t = Transfer::start(target, 0, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
        assert!(matches!(wait_finished(&t, Duration::from_secs(5)), Phase::Failed(_)));
    }

    #[test]
    fn cancel_while_waiting() {
        let fake = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = fake.local_addr().unwrap();
        let hold = thread::spawn(move || {
            let (s, _) = fake.accept().unwrap();
            thread::sleep(Duration::from_secs(3));
            drop(s);
        });
        let t = Transfer::start(target, 0, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
        thread::sleep(Duration::from_millis(300));
        t.cancel();
        assert_eq!(wait_finished(&t, Duration::from_secs(1)), Phase::Cancelled);
        drop(hold);
    }

    #[test]
    fn http_port_in_use_fails() {
        let taken = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let fake = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = fake.local_addr().unwrap();
        let t = Transfer::start(target, port, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
        let phase = wait_finished(&t, Duration::from_secs(2));
        assert!(matches!(&phase, Phase::Failed(m) if m.contains(&port.to_string())), "{phase:?}");
    }
}
