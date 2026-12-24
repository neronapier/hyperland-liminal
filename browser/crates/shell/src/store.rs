//! Files of the profile.
use std::{
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

fn folder(variable: &str, home: &str) -> Option<PathBuf> {
    let absolute = |v: &str| {
        std::env::var_os(v)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute(variable).or_else(|| Some(absolute("HOME")?.join(home)))
}

pub fn profile() -> Option<PathBuf> {
    Some(folder("XDG_DATA_HOME", ".local/share")?.join("liminal-browser"))
}

/// The system may have moved the folder of downloads or translated its name.
pub fn downloads() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let named = folder("XDG_CONFIG_HOME", ".config")
        .and_then(|c| std::fs::read_to_string(c.join("user-dirs.dirs")).ok())
        .and_then(|t| {
            let line = t
                .lines()
                .find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
            let path = line.trim_matches('"');
            Some(match path.strip_prefix("$HOME/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(path),
            })
        })
        .filter(|p| p.is_absolute() && *p != home);
    Some(named.unwrap_or_else(|| home.join("Downloads")))
}

pub fn make_folder(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

/// Whole or not at all, and only for its owner.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(f) = path.parent() {
        make_folder(f)?;
    }
    let new = path.with_extension("nuevo");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(new, path)
}
