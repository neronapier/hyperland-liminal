//! Types of files, from the shared database of the system.
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

pub const FOLDER: &str = "inode/directory";
pub const UNKNOWN: &str = "application/octet-stream";

#[derive(Default)]
pub struct Database {
    /// `makefile` → type.
    names: HashMap<String, String>,
    /// `tar.gz` → type.
    endings: HashMap<String, String>,
    /// The ones that need the whole pattern, such as `*.anim[1-9j]`, are so rare that they are left out.
    aliases: HashMap<String, String>,
    parents: HashMap<String, Vec<String>>,
}

pub fn data_dirs() -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty());
    let system = system.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::iter::once(crate::util::data()).chain(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from)).collect()
}

pub fn database() -> &'static Database {
    static DB: OnceLock<Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Database::default();
        let mut weights: HashMap<String, u32> = HashMap::new();
        for dir in data_dirs() {
            let read = |f: &str| fs::read_to_string(dir.join("mime").join(f)).unwrap_or_default();
            db.read_globs(&read("globs2"), &mut weights);
            let pairs = |t: String| -> Vec<(String, String)> {
                t.lines().filter_map(|l| l.split_once(' ')).map(|(a, b)| (a.into(), b.trim().into())).collect()
            };
            db.aliases.extend(pairs(read("aliases")));
            for (child, parent) in pairs(read("subclasses")) {
                db.parents.entry(child).or_default().push(parent);
            }
        }
        db
    })
}

impl Database {
    fn read_globs(&mut self, text: &str, weights: &mut HashMap<String, u32>) {
        for l in text.lines().filter(|l| !l.starts_with('#')) {
            let mut f = l.splitn(4, ':');
            let (Some(w), Some(t), Some(glob)) = (f.next().and_then(|w| w.parse::<u32>().ok()), f.next(), f.next()) else {
                continue;
            };
            let glob_low = glob.to_lowercase();
            let (key, map) = match glob_low.strip_prefix("*.") {
                Some(e) if !e.contains(['*', '?', '[']) => (e, &mut self.endings),
                None if !glob.contains(['*', '?', '[']) => (&*glob_low, &mut self.names),
                _ => continue,
            };
            // `*.C` is C++ and `*.c` is C: the one in lowercase is the usual one.
            let w = w * 2 + u32::from(glob == glob_low);
            if weights.get(&glob_low).is_none_or(|old| *old < w) {
                weights.insert(glob_low.clone(), w);
                map.insert(key.into(), t.into());
            }
        }
    }

    /// By its name. The longest ending wins: `a.tar.gz` is not just a `.gz`.
    pub fn by_name(&self, name: &str) -> Option<&str> {
        let low = name.to_lowercase();
        if let Some(t) = self.names.get(&low) {
            return Some(t);
        }
        let dots = low.match_indices('.').map(|(i, _)| i + 1);
        dots.filter_map(|i| self.endings.get(&low[i..])).map(String::as_str).next()
    }

    pub fn canonical<'a>(&'a self, t: &'a str) -> &'a str {
        self.aliases.get(t).map_or(t, String::as_str)
    }

    /// The type and what it is also: a script is also plain text.
    pub fn family(&self, t: &str) -> Vec<String> {
        let mut out = vec![self.canonical(t).to_owned()];
        let mut i = 0;
        while i < out.len() {
            for p in self.parents.get(&out[i]).into_iter().flatten() {
                let p = self.canonical(p);
                if !out.iter().any(|o| o == p) {
                    out.push(p.into());
                }
            }
            i += 1;
        }
        if t.starts_with("text/") && !out.iter().any(|o| o == "text/plain") {
            out.push("text/plain".into());
        }
        out
    }
}

/// By its contents, for those whose name says nothing.
pub fn sniff(p: &Path) -> &'static str {
    let mut buf = [0u8; 1024];
    let open = fs::File::options().read(true).custom_flags(libc::O_NONBLOCK).open(p);
    let Ok(n) = open.and_then(|mut f| f.read(&mut buf)) else { return UNKNOWN };
    let b = &buf[..n];
    const MAGIC: [(usize, &[u8], &str); 21] = [
        (0, b"\x89PNG\r\n\x1a\n", "image/png"),
        (0, b"\xff\xd8\xff", "image/jpeg"),
        (0, b"GIF8", "image/gif"),
        (8, b"WEBP", "image/webp"),
        (0, b"%PDF-", "application/pdf"),
        (0, b"PK\x03\x04", "application/zip"),
        (0, b"7z\xbc\xaf\x27\x1c", "application/x-7z-compressed"),
        (0, b"Rar!\x1a\x07", "application/vnd.rar"),
        (0, b"\x1f\x8b", "application/gzip"),
        (0, b"BZh", "application/x-bzip2"),
        (0, b"\xfd7zXZ\0", "application/x-xz"),
        (0, b"\x28\xb5\x2f\xfd", "application/zstd"),
        (257, b"ustar", "application/x-tar"),
        (0, b"\x7fELF", "application/x-executable"),
        (0, b"#!", "application/x-shellscript"),
        (0, b"OggS", "audio/ogg"),
        (0, b"fLaC", "audio/flac"),
        (0, b"ID3", "audio/mpeg"),
        (4, b"ftyp", "video/mp4"),
        (0, b"\x1aE\xdf\xa3", "video/x-matroska"),
        (0, b"SQLite format 3\0", "application/vnd.sqlite3"),
    ];
    if let Some(m) = MAGIC.iter().find(|m| b.get(m.0..).is_some_and(|r| r.starts_with(m.1))) {
        return m.2;
    }
    // Text in UTF-8, maybe cut in the middle of a letter.
    let text = match std::str::from_utf8(b) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && e.valid_up_to() > 0,
    };
    if text && !b.contains(&0) { "text/plain" } else { UNKNOWN }
}

/// Group that decides the icon and the preview.
pub fn kind(t: &str) -> &'static str {
    let (top, sub) = t.split_once('/').unwrap_or((t, ""));
    let has = |words: &[&str]| words.iter().any(|w| sub.contains(w));
    match top {
        "inode" => "folder",
        "image" => "image",
        "video" => "video",
        "audio" => "audio",
        "font" => "font",
        "message" => "mail",
        _ if has(&["epub", "mobipocket", "fictionbook"]) => "book",
        _ if has(&["pdf", "postscript", "djvu"]) => "pdf",
        _ if has(&["font"]) => "font",
        _ if has(&["spreadsheet", "excel", "csv", "tab-separated", "sheet"]) => "sheet",
        _ if has(&["presentation", "powerpoint", "impress"]) => "slides",
        _ if has(&["msword", "wordprocessing", "opendocument.text", "rtf", "abiword"]) => "doc",
        _ if has(&["iso9660", "cd-image", "raw-disk", "qemu", "disk-image", "virtualbox", "vmdk", "vhd"]) => "disk",
        _ if has(&["compressed", "zip", "tar", "rar", "zstd", "-xz", "bzip", "lz4", "lzma", "cpio", "archive"]) => "archive",
        _ if has(&["x-desktop"]) => "app",
        _ if has(&["executable", "sharedlib", "x-msdownload", "portable-executable", "appimage", "x-elf"]) => "exec",
        _ if has(&["package", "x-rpm", "vnd.debian", "flatpak"]) => "package",
        _ if has(&["certificate", "pgp", "pkcs", "pem"]) => "key",
        _ if has(&["sqlite", "msaccess"]) => "database",
        _ if has(&["bittorrent"]) => "torrent",
        "text" if matches!(sub, "plain" | "markdown" | "x-log" | "x-readme" | "x-changelog" | "x-copying") => "text",
        "text" => "code",
        _ if has(&["json", "xml", "yaml", "toml", "javascript", "shellscript", "x-perl", "x-ruby", "x-php", "sql", "wasm"]) => {
            "code"
        }
        _ => "file",
    }
}

fn language() -> &'static str {
    static LANG: OnceLock<String> = OnceLock::new();
    LANG.get_or_init(|| {
        let var = |v: &str| std::env::var(v).ok().filter(|s| !s.is_empty());
        let l = var("LC_ALL").or_else(|| var("LC_MESSAGES")).or_else(|| var("LANG")).unwrap_or_default();
        l.split(['_', '.', '@']).next().unwrap_or_default().to_owned()
    })
}

/// «Imagen PNG», in the user's language.
pub fn describe(t: &str) -> String {
    static KNOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    if let Some(d) = known.get(t) {
        return d.clone();
    }
    let safe = t.split('/').count() == 2 && !t.contains("..");
    let file = data_dirs().into_iter().map(|d| d.join("mime").join(format!("{t}.xml"))).find(|f| safe && f.is_file());
    let text = file.and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
    let find = |open: &str| text.split_once(open)?.1.split_once("</comment>").map(|c| c.0.to_owned());
    let name = find(&format!("<comment xml:lang=\"{}\">", language())).or_else(|| find("<comment>"));
    let name = name.map(|n| n.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")).unwrap_or_else(|| t.into());
    let mut letters = name.chars();
    let name: String = letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default();
    known.insert(t.into(), name.clone());
    name
}

/// Descriptions that the window doesn't have yet.
pub fn news(types: impl Iterator<Item = String>, sent: &mut HashSet<String>) -> HashMap<String, String> {
    types.filter(|t| sent.insert(t.clone())).map(|t| (t.clone(), describe(&t))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Database {
        let mut db = Database::default();
        let globs = "50:image/png:*.png\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n\
            50:text/x-c++src:*.C:cs\n50:text/x-csrc:*.c:cs\n50:text/x-makefile:makefile\n80:text/html:*.html\n10:a/b:*.x[1-9]\n";
        db.read_globs(globs, &mut HashMap::new());
        db.parents.insert("text/x-csrc".into(), vec!["text/plain".into()]);
        db
    }

    #[test]
    fn by_name() {
        let db = sample();
        for (name, t) in [
            ("Foto.PNG", Some("image/png")),
            ("a.tar.gz", Some("application/x-compressed-tar")),
            ("v1.2.gz", Some("application/gzip")),
            ("a.c", Some("text/x-csrc")),
            ("Makefile", Some("text/x-makefile")),
            ("png", None),
            ("a.", None),
        ] {
            assert_eq!(db.by_name(name), t, "{name}");
        }
        assert_eq!(db.family("text/x-csrc"), ["text/x-csrc", "text/plain"]);
        assert_eq!(db.family("text/html"), ["text/html", "text/plain"]);
    }

    #[test]
    fn groups() {
        for (t, k) in [
            ("application/vnd.oasis.opendocument.spreadsheet", "sheet"),
            ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "doc"),
            ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "slides"),
            ("application/x-compressed-tar", "archive"),
            ("application/json", "code"),
            ("text/plain", "text"),
            (UNKNOWN, "file"),
            (FOLDER, "folder"),
        ] {
            assert_eq!(kind(t), k, "{t}");
        }
    }

    #[test]
    fn by_contents() {
        let d = super::super::tests::dir("mime");
        for (data, t) in [
            (&b"hola\n"[..], "text/plain"),
            (b"%PDF-1.7", "application/pdf"),
            (b"\0\x01", UNKNOWN),
            (b"#!/bin/sh", "application/x-shellscript"),
        ] {
            fs::write(d.join("a"), data).unwrap();
            assert_eq!(sniff(&d.join("a")), t);
        }
        fs::remove_dir_all(d).unwrap();
    }
}
