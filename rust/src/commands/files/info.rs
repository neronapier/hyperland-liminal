//! Everything there is to know about a file, for the side panel and the properties.
use super::{apps, archive, disk, list, mime, remote, trash, uri};
use crate::{graphics::image_ops, util::*};
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString},
    fs,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, UNIX_EPOCH},
};

/// Text shown in the preview.
const TEXT: u64 = 16 << 10;

fn owner(id: u32, group: bool) -> String {
    let mut buf = vec![0; 16384];
    // SAFETY: the result only points to `buf`, which outlives its use, and both are given their real size.
    let name = unsafe {
        if group {
            let (mut g, mut out): (libc::group, _) = (std::mem::zeroed(), std::ptr::null_mut());
            libc::getgrgid_r(id, &mut g, buf.as_mut_ptr(), buf.len(), &mut out);
            (!out.is_null()).then(|| CStr::from_ptr(g.gr_name).to_string_lossy().into_owned())
        } else {
            let (mut p, mut out): (libc::passwd, _) = (std::mem::zeroed(), std::ptr::null_mut());
            libc::getpwuid_r(id, &mut p, buf.as_mut_ptr(), buf.len(), &mut out);
            (!out.is_null()).then(|| CStr::from_ptr(p.pw_name).to_string_lossy().into_owned())
        }
    };
    name.unwrap_or_else(|| id.to_string())
}

/// What can be known at once. `None` if it no longer exists.
pub fn of(path: &Path) -> Option<Value> {
    let l = fs::symlink_metadata(path).ok()?;
    let m = fs::metadata(path).unwrap_or_else(|_| l.clone());
    let mut e = list::Entry::from_path(path.into()).ok()?;
    if e.mime == mime::UNKNOWN && m.is_file() {
        e.mime = mime::sniff(path).into();
    }
    let kind = mime::kind(&e.mime);
    let mut v = e.json();
    let born = l.created().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
    let from = trash::item(path).and_then(|i| i.from);
    v["type"] = mime::describe(&e.mime).into();
    v["path"] = uri::shown(path.as_os_str()).into();
    let place = from.as_deref().unwrap_or(path).parent().unwrap_or(Path::new("/"));
    v["folder"] = match remote::mount_name(path) {
        // Where gvfs puts it says nothing to anybody.
        Some(m) if place == remote::base() => {
            if remote::is_phone(path) {
                String::new()
            } else {
                remote::host_of(&m.to_string_lossy())
            }
        }
        _ => list::short(place),
    }
    .into();
    v["born"] = born.into();
    v["seen"] = m.atime().into();
    v["mode"] = (m.mode() & 0o7777).into();
    v["owner"] = owner(m.uid(), false).into();
    v["group"] = owner(m.gid(), true).into();
    v["mine"] = (m.uid() == disk::uid()).into();
    v["archive"] = (!e.dir && archive::is_archive(&e.name, &e.mime)).into();
    if l.is_symlink() {
        v["target"] = fs::read_link(path).map(|t| uri::shown(t.as_os_str())).unwrap_or_default().into();
    }
    if e.dir {
        v["count"] = fs::read_dir(path).map(|d| d.count()).ok().into();
        if disk::mount_point(&path.join("x")) == path {
            let s = disk::space(path).unwrap_or_default();
            (v["free"], v["total"]) = (s.free.into(), s.total.into());
        }
    }
    if kind == "image"
        && let Ok((w, h)) = image_ops::size(path)
    {
        (v["width"], v["height"]) = (w.into(), h.into());
    }
    Some(v)
}

/// What takes a little longer: length of a video, first lines of a text…
pub fn more(path: &Path, t: &str) -> Value {
    let kind = mime::kind(t);
    let mut v = json!({});
    if matches!(kind, "video" | "audio") {
        let mut c = Command::new("ffprobe");
        c.args(["-v", "error", "-of", "json", "-show_entries"]);
        c.arg("format=duration:format_tags=title,artist,album:stream=width,height,codec_type:stream_disposition=attached_pic");
        c.arg(path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let out = run_for(Duration::from_secs(8), &mut c).map(|o| o.stdout).unwrap_or_default();
        let all: Value = serde_json::from_slice(&out).unwrap_or_default();
        v["duration"] = all["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).into();
        for k in ["title", "artist", "album"] {
            let tags = &all["format"]["tags"];
            let tag = tags.get(k).or_else(|| tags.get(k.to_uppercase()));
            v[k] = tag.and_then(Value::as_str).map(|s| s.chars().take(200).collect::<String>()).into();
        }
        if let Some(s) = items(&all["streams"]).find(|s| s["codec_type"] == "video" && kind == "video") {
            (v["width"], v["height"]) = (s["width"].clone(), s["height"].clone());
        }
    }
    if matches!(kind, "text" | "code") || mime::database().family(t).iter().any(|t| t == "text/plain") {
        let mut data = vec![];
        let open = fs::File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path);
        if open.is_ok_and(|f| f.take(TEXT).read_to_end(&mut data).is_ok()) && !data.contains(&0) {
            let text = String::from_utf8_lossy(&data);
            // Very long lines make drawing the text slow.
            let lines = text.trim_end_matches('\u{FFFD}').lines().take(200);
            let clean = |l: &str| l.chars().take(300).filter(|c| !c.is_control() || *c == '\t').collect::<String>();
            v["text"] = lines.map(clean).collect::<Vec<_>>().join("\n").into();
        }
    }
    v
}

/// Adds up everything there is inside, telling how it goes. False from `tell` stops it.
pub fn measure(paths: &[PathBuf], mut tell: impl FnMut(u64, u64, u64, bool) -> bool) {
    let mut stack = paths.to_vec();
    let (mut bytes, mut files, mut dirs) = (0, 0, 0);
    let mut last = Instant::now();
    // A file with several names only takes up space once.
    let mut links = std::collections::HashSet::new();
    while let Some(p) = stack.pop() {
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        if m.is_dir() {
            dirs += 1;
            stack.extend(fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()));
        } else {
            files += 1;
            if m.is_file() && (m.nlink() < 2 || links.insert((m.dev(), m.ino()))) {
                bytes += m.size();
            }
        }
        if last.elapsed() > Duration::from_millis(150) {
            last = Instant::now();
            if !tell(bytes, files, dirs, false) {
                return;
            }
        }
    }
    let given = paths.iter().filter(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())).count() as u64;
    tell(bytes, files, dirs - given.min(dirs), true);
}

/// Where a typed address leads.
pub fn resolve(text: &str, base: &Path) -> Res<Value> {
    let text = text.trim();
    let path = match uri::path(text) {
        Some(p) => p,
        None if text.is_empty() => return Err("escribe una ruta".into()),
        None => uri::clean(&base.join(expand(text))),
    };
    let m = fs::metadata(&path).map_err(|e| disk::about(&path, &e))?;
    let dir = path.parent().unwrap_or(Path::new("/"));
    Ok(json!({ "uri": uri::of(&path), "dir": m.is_dir(), "parent": uri::of(dir) }))
}

/// Folders that complete what is being typed.
pub fn complete(text: &str, base: &Path) -> Vec<String> {
    let (dir, start) = text.rsplit_once('/').map_or(("", text), |(d, s)| (&text[..d.len() + 1], s));
    let root = if dir.is_empty() { base.into() } else { base.join(expand(dir)) };
    let start_low = list::fold(start);
    let mut v: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| list::fold(n).starts_with(&start_low) && (start.starts_with('.') || !n.starts_with('.')))
        .collect();
    v.sort_by_key(|n| list::fold(n));
    v.into_iter().take(8).map(|n| format!("{dir}{n}/")).collect()
}

/// The folders of `user-dirs.dirs`, in the order of the side bar, and the one with the templates.
pub fn user_dirs() -> Vec<(&'static str, PathBuf)> {
    let text = fs::read_to_string(config().join("user-dirs.dirs")).unwrap_or_default();
    let find = |key: &str| {
        let v = text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("XDG_{key}_DIR=")))
            .map(|v| v.trim_matches('"').to_owned())?;
        let p = v.strip_prefix("$HOME").map_or_else(|| PathBuf::from(&v), |r| home().join(r.trim_start_matches('/')));
        // Pointing to the home folder is how one of them is turned off.
        (p.is_dir() && p != home()).then_some(p)
    };
    let keys = [
        ("desktop", "DESKTOP"),
        ("documents", "DOCUMENTS"),
        ("downloads", "DOWNLOAD"),
        ("pictures", "PICTURES"),
        ("music", "MUSIC"),
        ("videos", "VIDEOS"),
        ("templates", "TEMPLATES"),
    ];
    keys.into_iter().filter_map(|(k, key)| Some((k, find(key)?))).collect()
}

/// Programs for these files: those that open all of them, best first.
pub fn programs(all: &apps::Apps, paths: &[PathBuf]) -> Value {
    let mut types: Vec<String> = vec![];
    for p in paths {
        let t = type_of(p);
        if !types.contains(&t) {
            types.push(t);
        }
    }
    let mut lists = types.iter().map(|t| all.for_type(t));
    let mut best = lists.next().unwrap_or_default();
    for l in lists {
        best.retain(|a| l.iter().any(|b| b.id == a.id));
    }
    let json = |v: Vec<&apps::App>| v.into_iter().map(apps::App::json).collect::<Vec<_>>();
    let kind = types.first().map(|t| mime::describe(t)).unwrap_or_default();
    let only = if types.len() == 1 { types.pop() } else { None };
    json!({ "best": json(best), "all": json(all.visible()), "mime": only, "type": kind })
}

pub fn type_of(p: &Path) -> String {
    if p.is_dir() {
        return mime::FOLDER.into();
    }
    let known = mime::database().by_name(&uri::name(p)).map(str::to_owned);
    known.unwrap_or_else(|| mime::sniff(p).into())
}

/// Checks that a name can be passed to a program that only takes text.
pub fn as_text(p: &Path) -> Res<&str> {
    let ok = CString::new(p.as_os_str().as_encoded_bytes()).is_ok();
    p.to_str().filter(|_| ok).ok_or_else(|| format!("{}: el nombre tiene caracteres no válidos", uri::name(p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses() {
        let d = super::super::tests::dir("rutas");
        for n in ["Música", "Muebles", ".musgo"] {
            fs::create_dir(d.join(n)).unwrap();
        }
        fs::write(d.join("mu.txt"), "").unwrap();
        assert_eq!(complete("mu", &d), ["Muebles/", "Música/"]);
        assert_eq!(complete(&format!("{}/.mu", d.display()), &d), [format!("{}/.musgo/", d.display())]);
        assert_eq!(resolve("./Música/..//Muebles/", &d).unwrap()["uri"], uri::of(&d.join("Muebles")));
        assert_eq!(resolve("mu.txt", &d).unwrap()["dir"], false);
        assert!(resolve("nada", &d).unwrap_err().contains("no existe") && resolve(" ", &d).is_err());
        assert_eq!(resolve("~", &d).unwrap()["uri"], uri::of(&home()));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn details_and_size() {
        let d = super::super::tests::dir("detalles");
        fs::create_dir(d.join("a")).unwrap();
        fs::write(d.join("a/b"), "hola\nmundo").unwrap();
        fs::hard_link(d.join("a/b"), d.join("a/c")).unwrap();
        let v = of(&d.join("a/b")).unwrap();
        assert_eq!((v["m"].as_str(), v["mine"].as_bool(), v["s"].as_u64()), (Some("text/plain"), Some(true), Some(10)));
        assert_eq!(more(&d.join("a/b"), "text/plain")["text"], "hola\nmundo");
        let mut last = (0, 0, 0, false);
        measure(&[d.join("a")], |b, f, n, end| {
            last = (b, f, n, end);
            true
        });
        assert_eq!(last, (10, 2, 0, true));
        assert!(of(&d.join("nada")).is_none());
        fs::remove_dir_all(d).unwrap();
    }
}
