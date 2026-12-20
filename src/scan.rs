use std::io;
use std::path::{Path, PathBuf};

pub const EXTENSIONS: [&str; 4] = ["cia", "tik", "cetk", "3dsx"];

#[derive(Debug, Clone, PartialEq)]
pub struct GameFile {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

/// Supported files directly inside `dir`, sorted by name (case-insensitive).
pub fn list_games(dir: &Path) -> io::Result<Vec<GameFile>> {
    let mut games = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        // Follow symlinks like the script did; skip entries that vanish or can't be read.
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_supported(name) {
            games.push(GameFile {
                name: name.to_string(),
                path: path.clone(),
                size: meta.len(),
            });
        }
    }
    games.sort_by_key(|g| g.name.to_lowercase());
    Ok(games)
}

fn is_supported(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::temp_dir;

    #[test]
    fn list_games_filters_and_sorts() {
        let dir = temp_dir("scan");
        for f in ["b.cia", "A.CIA", "x.txt", "d.3dsx"] {
            std::fs::write(dir.join(f), b"12345").unwrap();
        }
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/c.cia"), b"1").unwrap();
        std::fs::create_dir(dir.join("folder.cia")).unwrap();

        let games = list_games(&dir).unwrap();
        let names: Vec<_> = games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["A.CIA", "b.cia", "d.3dsx"]);
        assert_eq!(games[0].size, 5);
        assert_eq!(games[0].path, dir.join("A.CIA"));
    }

    #[test]
    fn follows_symlinks_and_skips_broken_ones() {
        let dir = temp_dir("scan");
        let real = temp_dir("scan-real").join("real.cia");
        std::fs::write(&real, b"abc").unwrap();
        std::os::unix::fs::symlink(&real, dir.join("link.cia")).unwrap();
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("broken.cia")).unwrap();
        let games = list_games(&dir).unwrap();
        let names: Vec<_> = games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["link.cia"]);
        assert_eq!(games[0].size, 3);
    }

    #[test]
    fn missing_dir_is_error() {
        assert!(list_games(Path::new("/definitely/not/here")).is_err());
    }
}
