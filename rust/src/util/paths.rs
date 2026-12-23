//! Where things are, and writing files safely.
use super::*;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

fn xdg(var: &str, default: &str) -> PathBuf {
    match env::var_os(var) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => home().join(default),
    }
}

pub fn config() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}
pub fn data() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share")
}
pub fn cache() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache")
}
pub fn state() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
}
/// Files generated from the wallpaper.
pub fn generated() -> PathBuf {
    state().join("quickshell/user/generated")
}
pub fn shell_dir() -> PathBuf {
    config().join("quickshell/ii")
}
pub fn shell_config() -> PathBuf {
    config().join("illogical-impulse/config.json")
}

/// `~` and `~/…` as the shell does.
pub fn expand(p: &str) -> PathBuf {
    match p.strip_prefix('~') {
        Some("") => home(),
        Some(rest) if rest.starts_with('/') => home().join(&rest[1..]),
        _ => PathBuf::from(p),
    }
}

pub fn pictures() -> PathBuf {
    user_dir("PICTURES", "Pictures")
}

pub fn videos() -> PathBuf {
    user_dir("VIDEOS", "Videos")
}

fn user_dir(key: &str, default: &str) -> PathBuf {
    output("xdg-user-dir", &[key]).filter(|s| !s.is_empty()).map_or_else(|| home().join(default), PathBuf::from)
}

/// An error with the file it is about.
pub fn fail(p: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", p.display())
}

/// Writes through a temporary file, so readers never see half a file.
pub fn write(path: &Path, data: impl AsRef<[u8]>) -> Res {
    let dir = path.parent().unwrap_or(Path::new("."));
    let err = |e: io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(dir).map_err(err)?;
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut tmp = real.clone().into_os_string();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let done = write_new(Path::new(&tmp), &real, data.as_ref()).and_then(|()| fs::rename(&tmp, &real));
    done.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        err(e)
    })
}

/// Creates `tmp` with the permissions of `like` from the start: a private file is never readable meanwhile.
fn write_new(tmp: &Path, like: &Path, data: &[u8]) -> io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let old = fs::metadata(like).ok().map(|m| m.permissions());
    let mode = if old.is_some() { 0o600 } else { 0o666 };
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(tmp)?;
    f.write_all(data)?;
    old.map_or(Ok(()), |p| f.set_permissions(p))
}

fn runtime() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()).map_or_else(env::temp_dir, PathBuf::from)
}

pub fn runtime_file(name: &str) -> PathBuf {
    runtime().join(format!("liminal-{name}"))
}

/// Makes several liminal processes take turns while the result is alive.
/// Gives up after a while: a hung process must not block the others forever.
pub fn lock(name: &str) -> Option<fs::File> {
    let f = fs::File::create(runtime_file(&format!("{name}.lock"))).ok()?;
    for _ in 0..600 {
        if f.try_lock().is_ok() {
            return Some(f);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn home_is_expanded() {
        assert_eq!(expand("~"), home());
        assert_eq!(expand("~/a b"), home().join("a b"));
        assert_eq!(expand("~otro/a"), PathBuf::from("~otro/a"));
    }

    #[test]
    fn write_keeps_links_and_permissions() {
        let dir = env::temp_dir().join(format!("liminal-write-{}", std::process::id()));
        let (real, link) = (dir.join("a"), dir.join("b"));
        write(&real, "1").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write(&link, "2").unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "2");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}
