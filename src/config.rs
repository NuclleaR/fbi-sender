use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// 3DS: FBI Remote Install over HTTP. DS: upload to ftpd on the SD card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Fbi,
    Ds,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub ip: String,
    pub port: u16,
    pub folder: Option<PathBuf>,
    pub http_port: u16,
    pub mode: Mode,
    pub ds_port: u16,
    pub ds_folder: Option<PathBuf>,
    pub ds_remote_dir: String,
}

pub const DEFAULT_DS_REMOTE_DIR: &str = "/roms/nds/";

impl Default for Config {
    fn default() -> Self {
        Config {
            ip: String::new(),
            port: 5000,
            folder: None,
            http_port: 8080,
            mode: Mode::Fbi,
            ds_port: 5000,
            ds_folder: None,
            ds_remote_dir: DEFAULT_DS_REMOTE_DIR.into(),
        }
    }
}

pub fn default_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("fbi-sender")
        .join("config.json")
}

/// A missing or unreadable file gives the default config.
pub fn load(path: &Path) -> Config {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(path: &Path, cfg: &Config) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(io::Error::other)?;
    std::fs::write(path, json)
}

#[cfg(test)]
pub(crate) fn temp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "fbi-sender-test-{}-{}-{}",
        std::process::id(),
        tag,
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values() {
        let c = Config::default();
        assert_eq!(c.ip, "");
        assert_eq!(c.port, 5000);
        assert_eq!(c.http_port, 8080);
        assert_eq!(c.folder, None);
        assert_eq!(c.mode, Mode::Fbi);
        assert_eq!(c.ds_port, 5000);
        assert_eq!(c.ds_folder, None);
        assert_eq!(c.ds_remote_dir, "/roms/nds/");
    }

    #[test]
    fn old_config_gets_ds_defaults() {
        let path = temp_dir("cfg").join("config.json");
        std::fs::write(&path, r#"{"ip":"1.2.3.4","port":5001,"http_port":8080}"#).unwrap();
        let c = load(&path);
        assert_eq!(c.port, 5001);
        assert_eq!(c.mode, Mode::Fbi);
        assert_eq!(c.ds_port, 5000);
        assert_eq!(c.ds_remote_dir, "/roms/nds/");
    }

    #[test]
    fn roundtrip() {
        let path = temp_dir("cfg").join("nested/config.json");
        let c = Config {
            ip: "192.168.1.20".into(),
            port: 5001,
            folder: Some("/games/3ds".into()),
            http_port: 9000,
            mode: Mode::Ds,
            ds_port: 5001,
            ds_folder: Some("/games/nds".into()),
            ds_remote_dir: "/roms/ds/".into(),
        };
        save(&path, &c).unwrap();
        assert_eq!(load(&path), c);
    }

    #[test]
    fn missing_file_gives_default() {
        let path = temp_dir("cfg").join("nope.json");
        assert_eq!(load(&path), Config::default());
    }

    #[test]
    fn broken_file_gives_default() {
        let path = temp_dir("cfg").join("config.json");
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(load(&path), Config::default());
    }

    #[test]
    fn partial_json_fills_defaults() {
        let path = temp_dir("cfg").join("config.json");
        std::fs::write(&path, r#"{"ip":"1.2.3.4"}"#).unwrap();
        let c = load(&path);
        assert_eq!(c.ip, "1.2.3.4");
        assert_eq!(c.port, 5000);
        assert_eq!(c.http_port, 8080);
    }
}
