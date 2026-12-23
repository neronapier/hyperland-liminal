//! Names of files are bytes and may not be text, so the window only handles `file://` addresses.
use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

/// Same encoding as JavaScript's encodeURIComponent on each path component, which is also the one
/// that names the thumbnails.
pub fn of(path: &Path) -> String {
    format!("file://{}", encode(path.as_os_str().as_bytes()))
}

pub fn encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || b"/-_.!~*'()".contains(&b) {
            s.push(b as char);
        } else {
            s += &format!("%{b:02X}");
        }
    }
    s
}

pub fn decode(s: &str) -> Vec<u8> {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    while i < b.len() {
        let pair = (b[i] == b'%').then(|| Some((hex(*b.get(i + 1)?)?, hex(*b.get(i + 2)?)?))).flatten();
        out.push(pair.map_or(b[i], |(h, l)| h << 4 | l));
        i += if pair.is_some() { 3 } else { 1 };
    }
    out
}

/// Absolute path of a local address. Other programs also write `file://localhost/…` and `file:/…`.
pub fn path(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file:")?;
    let rest = match rest.strip_prefix("//") {
        Some(r) => &r[r.find('/')?..],
        None => rest,
    };
    let bytes = decode(rest);
    (bytes.starts_with(b"/") && !bytes.contains(&0)).then(|| clean(Path::new(&OsString::from_vec(bytes))))
}

/// Without `.`, `..`, nor repeated or final slashes. Does not touch the disk.
pub fn clean(path: &Path) -> PathBuf {
    use std::path::Component::*;
    let mut out = PathBuf::from("/");
    for c in path.components() {
        match c {
            Normal(n) => out.push(n),
            ParentDir => drop(out.pop()),
            _ => {}
        }
    }
    out
}

/// To show. Control characters would break the line, so they are drawn as symbols.
pub fn shown(name: &std::ffi::OsStr) -> String {
    let text = name.to_string_lossy();
    if !text.chars().any(char::is_control) {
        return text.into_owned();
    }
    let symbol = |c: char| match c as u32 {
        n @ 0..=0x1F => char::from_u32(0x2400 + n).unwrap_or('\u{FFFD}'),
        0x7F => '\u{2421}',
        _ => '\u{FFFD}',
    };
    text.chars().map(|c| if c.is_control() { symbol(c) } else { c }).collect()
}

pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(|| "/".into(), shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_name_survives() {
        for raw in [&b"/a b/\xff\xfe%41\n'\"$.txt"[..], "/Año/ñ 100%".as_bytes(), b"/"] {
            let p = PathBuf::from(OsString::from_vec(raw.to_vec()));
            assert_eq!(path(&of(&p)), Some(p));
        }
        assert_eq!(path("file://localhost/a/../b//c/."), Some("/b/c".into()));
        assert_eq!(path("file:/a%2"), Some("/a%2".into()));
        for bad in ["http://x/a", "file://", "/a", "file:///a%00b"] {
            assert_eq!(path(bad), None, "{bad}");
        }
        assert_eq!(name(Path::new("/a/b\nc")), "b\u{240A}c");
    }
}
