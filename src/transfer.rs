//! One send to the 3DS: serve the files, hand FBI the URL list, wait for its reply.

use crate::job::{Job, Phase};
use crate::server::Server;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub const TICK: Duration = Duration::from_millis(100);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Starts an FBI Remote Install send. `host_ip: None` detects the LAN address.
/// `on_change` is called whenever the phase or progress may have changed.
pub fn start(
    target: SocketAddr,
    http_port: u16,
    files: Vec<crate::scan::GameFile>,
    host_ip: Option<Ipv4Addr>,
    on_change: impl Fn() + Send + 'static,
) -> Job {
    let job = Job::new(files);
    let worker = Worker {
        target,
        http_port,
        host_ip,
        job: job.clone(),
        on_change: Box::new(on_change),
    };
    thread::spawn(move || {
        let end = worker.run().unwrap_or_else(Phase::Failed);
        worker.set(end);
    });
    job
}

/// Connects on a helper thread so Cancel works while the OS is still trying.
/// `Ok(None)` means cancelled.
pub fn connect_cancellable(job: &Job, target: SocketAddr, what: &str) -> Result<Option<TcpStream>, String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(TcpStream::connect_timeout(&target, CONNECT_TIMEOUT));
    });
    loop {
        match rx.recv_timeout(TICK) {
            Ok(Ok(s)) => return Ok(Some(s)),
            Ok(Err(e)) => return Err(format!("Cannot connect to {what} at {target}: {e}")),
            Err(mpsc::RecvTimeoutError::Timeout) if job.is_cancelled() => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Connect thread died".into()),
        }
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
    host_ip: Option<Ipv4Addr>,
    job: Job,
    on_change: Box<dyn Fn() + Send>,
}

impl Worker {
    fn set(&self, p: Phase) {
        self.job.set_phase(p);
        (self.on_change)();
    }

    fn cancelled(&self) -> bool {
        self.job.is_cancelled()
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
        let server = Server::start(self.http_port, self.job.files.clone(), self.job.progress.clone())
            .map_err(|e| format!("Cannot open HTTP port {}: {e}", self.http_port))?;

        self.set(Phase::Connecting);
        let Some(mut sock) = connect_cancellable(&self.job, self.target, "the 3DS")? else {
            return Ok(Phase::Cancelled);
        };
        let names: Vec<String> = self.job.files.iter().map(|f| f.name.clone()).collect();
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::test_util::{game, wait_finished};
    use std::net::TcpListener;
    use std::sync::atomic::Ordering;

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

        let t = start(target, 0, files, Some(Ipv4Addr::LOCALHOST), || {});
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
        let t = start(target, 0, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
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
        let t = start(target, 0, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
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
        let t = start(target, 0, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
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
        let t = start(target, port, vec![game("a.cia", b"x")], Some(Ipv4Addr::LOCALHOST), || {});
        let phase = wait_finished(&t, Duration::from_secs(2));
        assert!(matches!(&phase, Phase::Failed(m) if m.contains(&port.to_string())), "{phase:?}");
    }
}
