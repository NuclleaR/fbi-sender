//! Minimal HTTP/1.x file server for the files of one transfer.

use crate::scan::GameFile;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const CHUNK: usize = 64 * 1024;
const MAX_HEAD: usize = 8 * 1024;
/// A 3DS that stops reading for this long is treated as gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Bytes sent so far, per file (same index as the `files` given to `start`).
pub struct Progress {
    pub sent: Vec<AtomicU64>,
    /// Files the user chose not to send (DS mode, already on the SD card).
    pub skipped: Vec<AtomicBool>,
}

impl Progress {
    pub fn new(n: usize) -> Self {
        Progress {
            sent: (0..n).map(|_| AtomicU64::new(0)).collect(),
            skipped: (0..n).map(|_| AtomicBool::new(false)).collect(),
        }
    }
}

pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(http_port: u16, files: Vec<GameFile>, progress: Arc<Progress>) -> io::Result<Server> {
        let listener = TcpListener::bind(("0.0.0.0", http_port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let files = Arc::new(files);
        let stop2 = stop.clone();
        let handle = thread::spawn(move || accept_loop(listener, files, progress, stop2));
        Ok(Server {
            port,
            stop,
            handle: Some(handle),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Stops accepting and aborts transfers in progress. Dropping does the same.
    #[cfg(test)]
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn accept_loop(
    listener: TcpListener,
    files: Arc<Vec<GameFile>>,
    progress: Arc<Progress>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let (files, progress, stop) = (files.clone(), progress.clone(), stop.clone());
                thread::spawn(move || {
                    let _ = handle(stream, &files, &progress, &stop);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50))
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn handle(
    mut stream: TcpStream,
    files: &[GameFile],
    progress: &Progress,
    stop: &AtomicBool,
) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let request_line = read_head(&stream)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let path = target.split('?').next().unwrap_or("");

    let found = path
        .strip_prefix('/')
        .and_then(crate::urlenc::unquote)
        .and_then(|name| files.iter().position(|f| f.name == name));

    let (Some(idx), "GET" | "HEAD") = (found, method) else {
        let body = b"Not Found";
        write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )?;
        return stream.write_all(body);
    };

    let file = &files[idx];
    let mut f = std::fs::File::open(&file.path)?;
    let len = f.metadata()?.len();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
    )?;
    if method == "HEAD" {
        return Ok(());
    }
    progress.sent[idx].store(0, Ordering::SeqCst);
    let mut buf = vec![0u8; CHUNK];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        stream.write_all(&buf[..n])?;
        progress.sent[idx].fetch_add(n as u64, Ordering::SeqCst);
    }
}

/// Reads the request head and returns its first line.
fn read_head(stream: &TcpStream) -> io::Result<String> {
    let mut reader = BufReader::new(stream.take(MAX_HEAD as u64));
    let mut first = String::new();
    reader.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
    }
    Ok(first.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::temp_dir;

    fn setup(name: &str, content: &[u8]) -> (Server, Arc<Progress>) {
        let dir = temp_dir("server");
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        let files = vec![GameFile {
            name: name.into(),
            path,
            size: content.len() as u64,
        }];
        let progress = Arc::new(Progress::new(1));
        let server = Server::start(0, files, progress.clone()).unwrap();
        (server, progress)
    }

    fn request(port: u16, req: &str) -> Vec<u8> {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        out
    }

    fn split(resp: &[u8]) -> (String, Vec<u8>) {
        let pos = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (
            String::from_utf8(resp[..pos].to_vec()).unwrap(),
            resp[pos + 4..].to_vec(),
        )
    }

    #[test]
    fn serves_selected_file_and_counts_bytes() {
        let content: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let (server, progress) = setup("Game (USA).cia", &content);
        let resp = request(
            server.port(),
            "GET /Game%20%28USA%29.cia HTTP/1.1\r\nHost: x\r\n\r\n",
        );
        let (head, body) = split(&resp);
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("Content-Length: 200000"));
        assert_eq!(body, content);
        assert_eq!(progress.sent[0].load(Ordering::SeqCst), 200_000);
        server.stop();
    }

    #[test]
    fn unknown_path_is_404() {
        let (server, _) = setup("a.cia", b"x");
        for path in ["/other.cia", "/../etc/passwd", "/%zz", "/"] {
            let resp = request(server.port(), &format!("GET {path} HTTP/1.1\r\n\r\n"));
            let (head, _) = split(&resp);
            assert!(head.starts_with("HTTP/1.1 404"), "{path}: {head}");
        }
        server.stop();
    }

    #[test]
    fn head_has_length_no_body() {
        let (server, progress) = setup("a.cia", b"hello");
        let resp = request(server.port(), "HEAD /a.cia HTTP/1.1\r\n\r\n");
        let (head, body) = split(&resp);
        assert!(head.contains("Content-Length: 5"));
        assert!(body.is_empty());
        assert_eq!(progress.sent[0].load(Ordering::SeqCst), 0);
        server.stop();
    }

    #[test]
    fn port_in_use_is_error() {
        let taken = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let res = Server::start(port, vec![], Arc::new(Progress::new(0)));
        assert!(res.is_err());
    }
}
