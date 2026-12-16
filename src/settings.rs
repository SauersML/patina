//! What the window remembers between starts: one `name value` a line, in a
//! file in the player's own settings folder. A file that is missing or makes
//! no sense means the defaults.

use std::io;
use std::path::{Path, PathBuf};

/// Where the settings are kept, if this computer has a place for them.
pub fn file() -> Option<PathBuf> {
    let folder = |variable: &str| {
        let path = std::env::var_os(variable).filter(|path| !path.is_empty())?;
        Some(PathBuf::from(path))
    };
    let folder = if cfg!(target_os = "macos") {
        folder("HOME")?.join("Library/Application Support/Patina")
    } else if cfg!(target_os = "windows") {
        folder("APPDATA")?.join("Patina")
    } else {
        folder("XDG_CONFIG_HOME")
            .or_else(|| Some(folder("HOME")?.join(".config")))?
            .join("patina")
    };
    Some(folder.join("settings.txt"))
}

/// Did the player choose the sky, or choose against it?
pub fn sky(file: &Path) -> Option<bool> {
    let text = std::fs::read_to_string(file).ok()?;
    match text.lines().find_map(|line| line.strip_prefix("sky "))? {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

pub fn save_sky(file: &Path, on: bool) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, if on { "sky on\n" } else { "sky off\n" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("patina-{name}-{}", std::process::id()))
    }

    #[test]
    fn the_sky_is_remembered() {
        let folder = folder("remembers");
        let file = folder.join("not there yet/settings.txt");
        assert_eq!(sky(&file), None);
        for on in [true, false] {
            save_sky(&file, on).unwrap();
            assert_eq!(sky(&file), Some(on));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_broken_file_means_the_default() {
        let folder = folder("broken");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.txt");
        for text in [&b""[..], b"sky perhaps", b"cloud on", b"\xff\xfe\x00"] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(sky(&file), None);
        }
        // No folder can be made inside a file
        assert!(save_sky(&file.join("settings.txt"), true).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
