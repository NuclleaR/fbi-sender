//! DS mode: upload files to ftpd on the 3DS SD card.

use crate::job::{Choice, Job, Phase};
use crate::scan::GameFile;
use crate::transfer::{CONNECT_TIMEOUT, TICK};
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use suppaftp::types::FileType;
use suppaftp::{FtpStream, Mode};

const CHUNK: usize = 64 * 1024;

/// Starts an upload of `files` into `remote_dir` on the FTP server at `target`.
pub fn start(
    target: SocketAddr,
    remote_dir: &str,
    files: Vec<GameFile>,
    on_change: impl Fn() + Send + 'static,
) -> Job {
    let job = Job::new(files);
    let worker = Worker {
        target,
        remote_dir: remote_dir.to_string(),
        job: job.clone(),
        on_change: Box::new(on_change),
    };
    thread::spawn(move || {
        let end = worker.run().unwrap_or_else(Phase::Failed);
        worker.set(end);
    });
    job
}

/// Every folder from the root down: `"/roms/nds/"` → `["/roms", "/roms/nds"]`.
pub fn dir_parts(remote_dir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut path = String::new();
    for part in remote_dir.split('/').filter(|p| !p.is_empty()) {
        path.push('/');
        path.push_str(part);
        out.push(path.clone());
    }
    out
}

fn remote_path(remote_dir: &str, name: &str) -> String {
    match dir_parts(remote_dir).last() {
        Some(dir) => format!("{dir}/{name}"),
        None => format!("/{name}"),
    }
}

struct Worker {
    target: SocketAddr,
    remote_dir: String,
    job: Job,
    on_change: Box<dyn Fn() + Send>,
}

impl Worker {
    fn set(&self, p: Phase) {
        self.job.set_phase(p);
        (self.on_change)();
    }

    fn run(&self) -> Result<Phase, String> {
        self.set(Phase::Connecting);
        let Some(mut ftp) = self.connect()? else {
            return Ok(Phase::Cancelled);
        };
        let ftp_err = |what: &str| {
            let what = what.to_string();
            move |e: suppaftp::FtpError| format!("{what}: {e}")
        };
        ftp.login("anonymous", "anonymous").map_err(ftp_err("FTP login failed"))?;
        ftp.transfer_type(FileType::Binary).map_err(ftp_err("FTP binary mode failed"))?;
        ftp.set_mode(Mode::Passive);
        for dir in dir_parts(&self.remote_dir) {
            // Fails when the folder exists; a real problem shows up at STOR.
            let _ = ftp.mkdir(&dir);
        }

        let mut sticky: Option<bool> = None; // Some(true) = overwrite all
        for (i, file) in self.job.files.iter().enumerate() {
            if self.job.is_cancelled() {
                return Ok(Phase::Cancelled);
            }
            let path = remote_path(&self.remote_dir, &file.name);
            if ftp.size(&path).is_ok() {
                let overwrite = match sticky {
                    Some(o) => o,
                    None => match self.ask(&file.name) {
                        None => return Ok(Phase::Cancelled),
                        Some(Choice::Overwrite) => true,
                        Some(Choice::Skip) => false,
                        Some(Choice::OverwriteAll) => {
                            sticky = Some(true);
                            true
                        }
                        Some(Choice::SkipAll) => {
                            sticky = Some(false);
                            false
                        }
                    },
                };
                if !overwrite {
                    self.job.progress.skipped[i].store(true, Ordering::SeqCst);
                    (self.on_change)();
                    continue;
                }
            }
            self.set(Phase::Sending);
            if !self.upload(&mut ftp, i, file, &path)? {
                return Ok(Phase::Cancelled);
            }
        }
        let _ = ftp.quit();
        Ok(Phase::Done)
    }

    /// `Ok(false)` means cancelled mid-file.
    fn upload(&self, ftp: &mut FtpStream, i: usize, file: &GameFile, path: &str) -> Result<bool, String> {
        let mut src = std::fs::File::open(&file.path).map_err(|e| format!("{}: {e}", file.name))?;
        let mut data = ftp
            .put_with_stream(path)
            .map_err(|e| format!("Cannot upload {}: {e}", file.name))?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if self.job.is_cancelled() {
                return Ok(false);
            }
            let n = src.read(&mut buf).map_err(|e| format!("{}: {e}", file.name))?;
            if n == 0 {
                break;
            }
            data.write_all(&buf[..n])
                .map_err(|e| format!("Upload of {} failed: {e}", file.name))?;
            self.job.progress.sent[i].fetch_add(n as u64, Ordering::SeqCst);
            (self.on_change)();
        }
        data.finish()
            .map_err(|e| format!("Upload of {} failed: {e}", file.name))?;
        Ok(true)
    }

    /// Waits for the user's answer. `None` means cancelled.
    fn ask(&self, name: &str) -> Option<Choice> {
        self.job.take_answer();
        self.set(Phase::Asking(name.to_string()));
        loop {
            if self.job.is_cancelled() {
                return None;
            }
            if let Some(c) = self.job.take_answer() {
                return Some(c);
            }
            thread::sleep(TICK);
        }
    }

    /// Connects on a helper thread so Cancel works while the OS is still trying.
    fn connect(&self) -> Result<Option<FtpStream>, String> {
        let (tx, rx) = mpsc::channel();
        let target = self.target;
        thread::spawn(move || {
            let _ = tx.send(FtpStream::connect_timeout(target, CONNECT_TIMEOUT));
        });
        loop {
            match rx.recv_timeout(TICK) {
                Ok(Ok(s)) => return Ok(Some(s)),
                Ok(Err(e)) => return Err(format!("Cannot connect to ftpd at {target}: {e}")),
                Err(mpsc::RecvTimeoutError::Timeout) if self.job.is_cancelled() => return Ok(None),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Connect thread died".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::test_util::{game, wait_finished, wait_for};
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[derive(Default)]
    struct Fake {
        files: HashMap<String, Vec<u8>>,
        mkdirs: Vec<String>,
    }

    /// Minimal FTP server: enough of RFC 959 for suppaftp's login, PASV and STOR.
    fn fake_ftp(state: Arc<Mutex<Fake>>) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            for ctrl in listener.incoming() {
                let Ok(ctrl) = ctrl else { break };
                let state = state.clone();
                thread::spawn(move || serve(ctrl, state));
            }
        });
        addr
    }

    fn serve(ctrl: TcpStream, state: Arc<Mutex<Fake>>) {
        let mut out = ctrl.try_clone().unwrap();
        let mut reader = BufReader::new(ctrl);
        let mut data: Option<TcpListener> = None;
        let _ = out.write_all(b"220 fake ftpd\r\n");
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
            let reply = match cmd.to_ascii_uppercase().as_str() {
                "USER" => "331 password please".to_string(),
                "PASS" => "230 logged in".to_string(),
                "TYPE" => "200 ok".to_string(),
                "PASV" => {
                    let l = TcpListener::bind("127.0.0.1:0").unwrap();
                    let p = l.local_addr().unwrap().port();
                    data = Some(l);
                    format!("227 Entering Passive Mode (127,0,0,1,{},{})", p >> 8, p & 0xff)
                }
                "EPSV" => {
                    let l = TcpListener::bind("127.0.0.1:0").unwrap();
                    let p = l.local_addr().unwrap().port();
                    data = Some(l);
                    format!("229 Entering Extended Passive Mode (|||{p}|)")
                }
                "MKD" => {
                    state.lock().unwrap().mkdirs.push(arg.to_string());
                    "257 created".to_string()
                }
                "SIZE" => match state.lock().unwrap().files.get(arg) {
                    Some(f) => format!("213 {}", f.len()),
                    None => "550 no such file".to_string(),
                },
                "STOR" => {
                    let l = data.take().expect("PASV before STOR");
                    let _ = out.write_all(b"150 send it\r\n");
                    let (mut d, _) = l.accept().unwrap();
                    let mut body = Vec::new();
                    let _ = d.read_to_end(&mut body);
                    state.lock().unwrap().files.insert(arg.to_string(), body);
                    "226 stored".to_string()
                }
                "QUIT" => {
                    let _ = out.write_all(b"221 bye\r\n");
                    return;
                }
                _ => "502 not implemented".to_string(),
            };
            let _ = out.write_all(format!("{reply}\r\n").as_bytes());
        }
    }

    fn with_files(names: &[(&str, &[u8])]) -> Arc<Mutex<Fake>> {
        let mut f = Fake::default();
        for (n, c) in names {
            f.files.insert(n.to_string(), c.to_vec());
        }
        Arc::new(Mutex::new(f))
    }

    const LIMIT: Duration = Duration::from_secs(5);

    #[test]
    fn dir_parts_cases() {
        assert_eq!(dir_parts("/roms/nds/"), ["/roms", "/roms/nds"]);
        assert_eq!(dir_parts("roms/nds"), ["/roms", "/roms/nds"]);
        assert_eq!(dir_parts("/"), Vec::<String>::new());
        assert_eq!(remote_path("/roms/nds/", "a b.nds"), "/roms/nds/a b.nds");
        assert_eq!(remote_path("", "a.nds"), "/a.nds");
    }

    #[test]
    fn uploads_and_creates_dirs() {
        let state = with_files(&[]);
        let addr = fake_ftp(state.clone());
        let files = vec![game("Pokemon Black (EU).nds", &[7u8; 150_000]), game("b.dsi", b"hi")];
        let job = start(addr, "/roms/nds/", files, || {});
        assert_eq!(wait_finished(&job, LIMIT), Phase::Done);
        let s = state.lock().unwrap();
        assert_eq!(s.mkdirs, ["/roms", "/roms/nds"]);
        assert_eq!(s.files["/roms/nds/Pokemon Black (EU).nds"], vec![7u8; 150_000]);
        assert_eq!(s.files["/roms/nds/b.dsi"], b"hi");
        assert_eq!(job.progress.sent[0].load(Ordering::SeqCst), 150_000);
        assert_eq!(job.progress.sent[1].load(Ordering::SeqCst), 2);
    }

    #[test]
    fn existing_file_asks_then_skip() {
        let state = with_files(&[("/roms/nds/a.nds", b"old")]);
        let addr = fake_ftp(state.clone());
        let job = start(addr, "/roms/nds/", vec![game("a.nds", b"new")], || {});
        let p = wait_for(&job, LIMIT, |p| matches!(p, Phase::Asking(_)));
        assert_eq!(p, Phase::Asking("a.nds".into()));
        job.answer(Choice::Skip);
        assert_eq!(wait_finished(&job, LIMIT), Phase::Done);
        assert!(job.progress.skipped[0].load(Ordering::SeqCst));
        assert_eq!(state.lock().unwrap().files["/roms/nds/a.nds"], b"old");
    }

    #[test]
    fn overwrite_all_asks_once() {
        let state = with_files(&[("/roms/nds/a.nds", b"old"), ("/roms/nds/b.nds", b"old")]);
        let addr = fake_ftp(state.clone());
        let files = vec![game("a.nds", b"new-a"), game("b.nds", b"new-b")];
        let job = start(addr, "/roms/nds/", files, || {});
        wait_for(&job, LIMIT, |p| matches!(p, Phase::Asking(_)));
        job.answer(Choice::OverwriteAll);
        assert_eq!(wait_finished(&job, LIMIT), Phase::Done);
        let s = state.lock().unwrap();
        assert_eq!(s.files["/roms/nds/a.nds"], b"new-a");
        assert_eq!(s.files["/roms/nds/b.nds"], b"new-b");
    }

    #[test]
    fn cancel_while_asking() {
        let state = with_files(&[("/roms/nds/a.nds", b"old")]);
        let addr = fake_ftp(state);
        let job = start(addr, "/roms/nds/", vec![game("a.nds", b"new")], || {});
        wait_for(&job, LIMIT, |p| matches!(p, Phase::Asking(_)));
        job.cancel();
        assert_eq!(wait_finished(&job, Duration::from_secs(1)), Phase::Cancelled);
    }

    #[test]
    fn connection_refused_fails() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = closed.local_addr().unwrap();
        drop(closed);
        let job = start(addr, "/roms/nds/", vec![game("a.nds", b"x")], || {});
        assert!(matches!(wait_finished(&job, LIMIT), Phase::Failed(_)));
    }
}
