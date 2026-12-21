//! Self-update from the latest GitHub release.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

const LATEST_URL: &str = "https://api.github.com/repos/NuclleaR/fbi-sender/releases/latest";
pub const ASSET_NAME: &str = "fbi-sender-linux-x86_64";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available { version: String, url: String },
    Downloading { version: String, done: u64, total: u64 },
    /// The new binary is in place; restart to run it.
    Ready { version: String },
    Failed(String),
}

/// `"v1.2.3"` or `"1.2.3"` → `(1, 2, 3)`.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let mut it = s.strip_prefix('v').unwrap_or(s).split('.');
    let v = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(v)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// From the GitHub "latest release" JSON: the tag and the Linux binary's download URL.
pub fn parse_release(json: &str) -> Result<(String, String), String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("Bad release data: {e}"))?;
    let tag = v["tag_name"].as_str().ok_or("Release has no tag")?.to_string();
    let url = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"] == ASSET_NAME)
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| format!("Release {tag} has no {ASSET_NAME}"))?
        .to_string();
    Ok((tag, url))
}

/// Runs the check and the download on worker threads; the UI reads `state()`.
pub struct Updater {
    state: Arc<Mutex<State>>,
}

impl Updater {
    pub fn new() -> Self {
        Updater {
            state: Arc::new(Mutex::new(State::Idle)),
        }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn check(&self, on_change: impl Fn() + Send + 'static) {
        let state = self.state.clone();
        *state.lock().unwrap() = State::Checking;
        thread::spawn(move || {
            let next = match fetch_latest() {
                Ok((tag, url)) if is_newer(&tag, CURRENT) => State::Available { version: tag, url },
                Ok(_) => State::UpToDate,
                Err(e) => State::Failed(e),
            };
            *state.lock().unwrap() = next;
            on_change();
        });
    }

    /// Downloads the release found by `check` and puts it over the running binary.
    pub fn install(&self, on_change: impl Fn() + Send + 'static) {
        let State::Available { version, url } = self.state() else { return };
        let state = self.state.clone();
        *state.lock().unwrap() = State::Downloading { version: version.clone(), done: 0, total: 0 };
        thread::spawn(move || {
            let progress = |done, total| {
                *state.lock().unwrap() = State::Downloading { version: version.clone(), done, total };
                on_change();
            };
            let next = match std::env::current_exe()
                .map_err(|e| format!("Cannot find the app's own file: {e}"))
                .and_then(|exe| download_over(&url, &exe, progress))
            {
                Ok(()) => State::Ready { version: version.clone() },
                Err(e) => State::Failed(e),
            };
            *state.lock().unwrap() = next;
            on_change();
        });
    }
}

/// Starts the (new) binary and returns; the caller closes this window.
pub fn restart() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot start the new version: {e}"))
}

fn fetch_latest() -> Result<(String, String), String> {
    let mut resp = ureq::get(LATEST_URL)
        .header("User-Agent", "fbi-sender")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Cannot check for updates: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Cannot read release data: {e}"))?;
    parse_release(&body)
}

/// Downloads `url` next to `exe` and renames it over `exe` (atomic on one filesystem;
/// Linux keeps the running process on the old file).
fn download_over(url: &str, exe: &Path, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let resp = ureq::get(url)
        .header("User-Agent", "fbi-sender")
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let tmp: PathBuf = exe.with_file_name(".fbi-sender.new");
    let result = (|| {
        let mut out = std::fs::File::create(&tmp)
            .map_err(|e| format!("Cannot write next to {}: {e}", exe.display()))?;
        let mut reader = resp.into_body().into_reader();
        let mut buf = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("Download failed: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| format!("Cannot write the update: {e}"))?;
            done += n as u64;
            progress(done, total);
        }
        if total > 0 && done != total {
            return Err(format!("Download incomplete: {done} of {total} bytes"));
        }
        out.sync_all().map_err(|e| e.to_string())?;
        set_executable(&tmp)?;
        std::fs::rename(&tmp, exe).map_err(|e| format!("Cannot replace {}: {e}", exe.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("1.10.3"), Some((1, 10, 3)));
        assert_eq!(parse_version("v1.2"), None);
        assert_eq!(parse_version("latest"), None);
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn parses_release_json() {
        let json = r#"{
            "tag_name": "v0.2.0",
            "assets": [
                {"name": "fbi-sender.svg", "browser_download_url": "https://x/fbi-sender.svg"},
                {"name": "fbi-sender-linux-x86_64", "browser_download_url": "https://x/bin"}
            ]
        }"#;
        assert_eq!(parse_release(json).unwrap(), ("v0.2.0".into(), "https://x/bin".into()));
    }

    #[test]
    fn release_without_binary_is_error() {
        let json = r#"{"tag_name": "v0.2.0", "assets": []}"#;
        assert!(parse_release(json).is_err());
        assert!(parse_release("not json").is_err());
    }
}
