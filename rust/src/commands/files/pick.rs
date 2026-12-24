//! What the dialog to open and save files checks before giving an answer: which files fit what the program asks for, and
//! whether what has been chosen can be read or written.
use super::{disk, info, list, mime, remote, uri};
use crate::util::*;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::{CString, OsStr},
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::Duration,
};

/// The files that a program accepts. Without anything, all of them.
#[derive(Clone, Default, Debug)]
pub struct Accept {
    globs: Vec<CString>,
    types: Vec<String>,
    /// Only folders.
    dirs: bool,
}

impl Accept {
    pub fn read(v: &Value) -> Self {
        let texts = |k: &str| items(&v[k]).filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
        Self {
            globs: texts("globs").into_iter().filter_map(|g| CString::new(g).ok()).collect(),
            types: texts("types"),
            dirs: v["dirs"].as_bool().unwrap_or(false),
        }
    }

    /// Folders always fit: what is looked for may be inside. `known` keeps what has been said of each type.
    pub fn fits<'a>(&self, e: &'a list::Entry, known: &mut HashMap<&'a str, bool>) -> bool {
        if e.dir || !self.dirs && self.globs.is_empty() && self.types.is_empty() {
            return true;
        }
        if self.dirs {
            return false;
        }
        if e.path.file_name().is_some_and(|n| self.globs.iter().any(|g| matches(g, n))) {
            return true;
        }
        if self.types.is_empty() {
            return false;
        }
        if e.mime == mime::UNKNOWN {
            // Its name says nothing. Looking inside is quick here, and from a server it could take minutes.
            return remote::is_remote(&e.path) || self.is_of(mime::sniff(&e.path));
        }
        *known.entry(&e.mime).or_insert_with(|| self.is_of(&e.mime))
    }

    fn is_of(&self, t: &str) -> bool {
        let family = mime::database().family(t);
        self.types.iter().any(|w| match w.strip_suffix("/*") {
            Some("*") => true,
            Some(top) => family.iter().any(|f| f.split('/').next() == Some(top)),
            None => family.iter().any(|f| f == mime::database().canonical(w)),
        })
    }
}

/// Without looking at capitals: a program that asks for `*.jpg` also wants the `FOTO.JPG` of the camera.
fn matches(glob: &CString, name: &OsStr) -> bool {
    let Ok(name) = CString::new(name.as_bytes()) else { return false };
    // SAFETY: both strings end in zero and outlive the call.
    unsafe { libc::fnmatch(glob.as_ptr(), name.as_ptr(), libc::FNM_CASEFOLD) == 0 }
}

/// `*.png` → `png`; also `*.[pP][nN][gG]`, as some programs write it.
fn ending(glob: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = glob.strip_prefix("*.")?.chars();
    while let Some(c) = it.next() {
        match c {
            '[' => {
                let (a, b, end) = (it.next()?, it.next()?, it.next()?);
                if end != ']' || !a.eq_ignore_ascii_case(&b) {
                    return None;
                }
                out.push(a.to_ascii_lowercase());
            }
            '*' | '?' | '\\' => return None,
            c => out.push(c),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The name when another kind of file is chosen: `dibujo.png` becomes `dibujo.jpg`. Only the ending that another of the
/// kinds had put is changed, so that `informe.v2` keeps its name.
fn renamed(name: &str, kinds: &[Vec<String>], to: usize) -> String {
    let ends = |k: &[String]| k.iter().filter_map(|g| ending(g)).collect::<Vec<_>>();
    let low = name.to_lowercase();
    let has = |e: &String| low.len() > e.len() + 1 && low.ends_with(&format!(".{}", e.to_lowercase()));
    let new = kinds.get(to).map(|k| ends(k)).unwrap_or_default();
    let Some(first) = new.first().filter(|_| !new.iter().any(has)) else { return name.into() };
    let old = kinds.iter().flat_map(|k| ends(k)).filter(has).max_by_key(String::len);
    match old.and_then(|o| name.get(..name.len() - o.len())) {
        Some(stem) => format!("{stem}{first}"),
        None => name.into(),
    }
}

fn access(p: &Path, how: libc::c_int) -> bool {
    // SAFETY: the string ends in zero and outlives the call.
    disk::c(p).is_ok_and(|p| unsafe { libc::faccessat(libc::AT_FDCWD, p.as_ptr(), how, libc::AT_EACCESS) == 0 })
}

/// The answer to one of the questions of the dialog. If the disk does not answer it says so, instead of leaving the user
/// in front of a button that does nothing.
pub fn check(v: &Value) -> Res<Value> {
    let v = v.clone();
    disk::soon(Duration::from_secs(6), move || answer(&v)).unwrap_or_else(|| Err("el disco no responde".into()))
}

fn answer(v: &Value) -> Res<Value> {
    let text = |k: &str| v[k].as_str().unwrap_or_default();
    let paths = || items(&v["uris"]).filter_map(Value::as_str).filter_map(uri::path).collect::<Vec<PathBuf>>();
    match text("what") {
        "open" => open(&paths(), false),
        "folder" => open(&paths(), true),
        "save" => {
            let base = uri::path(text("base")).ok_or("esa dirección no es de este equipo")?;
            save(&base, text("name"), uri::path(text("chosen")))
        }
        "name" => {
            let kinds = items(&v["kinds"]).map(|k| items(k).filter_map(Value::as_str).map(str::to_owned).collect());
            let to = v["to"].as_u64().unwrap_or(0) as usize;
            Ok(json!({ "name": renamed(text("name"), &kinds.collect::<Vec<_>>(), to) }))
        }
        k => Err(format!("orden desconocida: {k}")),
    }
}

fn open(all: &[PathBuf], dirs: bool) -> Res<Value> {
    if all.is_empty() {
        return Err("no hay nada elegido".into());
    }
    for p in all {
        let m = fs::metadata(p).map_err(|e| disk::about(p, &e))?;
        if dirs && !m.is_dir() {
            return Err(format!("«{}»: no es una carpeta", uri::name(p)));
        }
        if !access(p, if m.is_dir() { libc::R_OK | libc::X_OK } else { libc::R_OK }) {
            return Err(format!("«{}»: no tienes permiso", uri::name(p)));
        }
    }
    for p in all.iter().filter(|_| !dirs) {
        let _ = list::remember(p, &info::type_of(p));
    }
    Ok(json!({ "uris": all.iter().map(|p| uri::of(p)).collect::<Vec<_>>() }))
}

/// Where it would be saved, and whether there is something already. `chosen` is the file whose name was taken: its real
/// name may not be text, and then what is written in the field is not the same.
fn save(base: &Path, name: &str, chosen: Option<PathBuf>) -> Res<Value> {
    let route = name.starts_with("file:") || name.starts_with("~/") || name == "~" || name.contains('/');
    let path = match (chosen, uri::path(name)) {
        (Some(p), _) if uri::name(&p) == name => p,
        (_, Some(p)) => p,
        _ if route => uri::clean(&base.join(expand(name))),
        _ if name.trim().is_empty() => return Err("escribe un nombre".into()),
        _ => base.join(disk::check_name(name)?),
    };
    let to = uri::of(&path);
    if path.is_dir() {
        return Ok(json!({ "enter": to }));
    }
    if let Some(last) = path.file_name().and_then(OsStr::to_str) {
        disk::check_name(last)?;
    }
    let dir = path.parent().unwrap_or(Path::new("/"));
    let m = fs::metadata(dir).map_err(|e| disk::about(dir, &e))?;
    if !m.is_dir() {
        return Err(format!("«{}»: no es una carpeta", uri::name(dir)));
    }
    if fs::metadata(&path).is_ok() {
        if !disk::writable(&path) {
            return Err(format!("«{}»: no tienes permiso", uri::name(&path)));
        }
        return Ok(json!({ "uri": to, "exists": uri::name(&path), "folder": uri::name(dir) }));
    }
    if !disk::writable(dir) {
        return Err(format!("no tienes permiso para guardar en «{}»", uri::name(dir)));
    }
    Ok(json!({ "uri": to }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    #[test]
    fn what_a_program_accepts() {
        let d = super::super::tests::dir("acepta");
        let raw = OsString::from_vec(b"ma\xf1ana.JPG".to_vec());
        let names = [OsStr::new("a.png"), &raw, OsStr::new("b.txt"), OsStr::new("c.c"), OsStr::new("sin nombre")];
        names.iter().for_each(|n| fs::write(d.join(n), "").unwrap());
        fs::write(d.join("sin nombre"), b"\x89PNG\r\n\x1a\n").unwrap();
        fs::create_dir(d.join("sub")).unwrap();
        let mut all = vec![];
        list::read(&d, |e| {
            all.push(e);
            true
        })
        .unwrap();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        let seen = |v: Value| {
            let (a, mut known) = (Accept::read(&v), HashMap::new());
            all.iter().filter(|e| a.fits(e, &mut known)).map(|e| e.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(seen(json!({})).len(), 6);
        assert_eq!(seen(json!({ "dirs": true })), ["sub"]);
        assert_eq!(seen(json!({ "globs": ["*.[jJ][pP][gG]"] })), ["ma\u{FFFD}ana.JPG", "sub"]);
        assert_eq!(seen(json!({ "globs": ["*.jpg", "*.txt"] })), ["b.txt", "ma\u{FFFD}ana.JPG", "sub"]);
        assert_eq!(seen(json!({ "types": ["image/png"] })), ["a.png", "sin nombre", "sub"]);
        assert_eq!(seen(json!({ "types": ["image/*"] })), ["a.png", "ma\u{FFFD}ana.JPG", "sin nombre", "sub"]);
        assert_eq!(seen(json!({ "types": ["*/*"] })).len(), 6);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_ending_follows_the_kind() {
        let kinds: Vec<Vec<String>> = [&["*.png"][..], &["*.[jJ][pP][gG]", "*.jpeg"], &["*.tar.gz"], &["*"]]
            .iter()
            .map(|k| k.iter().map(|g| g.to_string()).collect())
            .collect();
        for (name, to, new) in [
            ("dibujo.png", 1, "dibujo.jpg"),
            ("dibujo.JPEG", 1, "dibujo.JPEG"),
            ("dibujo.jpeg", 0, "dibujo.png"),
            ("copia.tar.gz", 0, "copia.png"),
            ("informe.v2", 0, "informe.v2"),
            ("año.png", 3, "año.png"),
            (".png", 1, ".png"),
            ("x.png", 9, "x.png"),
        ] {
            assert_eq!(renamed(name, &kinds, to), new, "{name}");
        }
        assert_eq!(ending("*.[ab]c"), None);
    }

    #[test]
    fn where_it_is_saved() {
        let d = super::super::tests::dir("guarda");
        fs::create_dir_all(d.join("sub")).unwrap();
        let raw = d.join(OsString::from_vec(b"a\xff\n'$(x)`.txt".to_vec()));
        fs::write(&raw, "").unwrap();
        let ok = |n: &str| save(&d, n, None).unwrap();
        assert_eq!(ok("nuevo '$HOME'\n.txt")["uri"], uri::of(&d.join("nuevo '$HOME'\n.txt")));
        assert_eq!(ok("sub/x")["uri"], uri::of(&d.join("sub/x")));
        assert_eq!(ok("../guarda/x")["uri"], uri::of(&d.join("x")));
        assert_eq!(ok(&d.join("x").to_string_lossy())["uri"], uri::of(&d.join("x")));
        assert_eq!(ok("sub")["enter"], uri::of(&d.join("sub")));
        // Its own file, although its name can't be written
        let v = save(&d, &uri::name(&raw), Some(raw.clone())).unwrap();
        assert_eq!((v["uri"].as_str(), v["exists"].is_string()), (Some(&*uri::of(&raw)), true));
        // If the name has been changed, it is another one
        assert!(save(&d, "otro.txt", Some(raw.clone())).unwrap()["exists"].is_null());
        for bad in ["", "  ", ".", "..", "no existe/x", &"ñ".repeat(200), &format!("sub/{}", "x".repeat(300))] {
            // `..` leads to a folder, which is entered instead of failing.
            let r = save(&d, bad, None);
            assert!(r.is_err() || r.is_ok_and(|v| v["enter"].is_string()), "{bad}");
        }
        assert!(open(std::slice::from_ref(&raw), true).is_err());
        assert!(open(&[d.join("no")], false).is_err());
        assert!(open(&[], false).is_err());
        fs::remove_dir_all(d).unwrap();
    }
}
