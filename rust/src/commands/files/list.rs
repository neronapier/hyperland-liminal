//! Contents of folders: what is known of each file, their order and the search.
use super::{disk, mime, pick::Accept, remote, trash, uri};
use crate::util::*;
use serde_json::{Map, Value, json};
use std::{
    cmp::Ordering,
    ffi::OsStr,
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u32,
    pub path: PathBuf,
    pub name: String,
    pub key: Vec<u8>,
    folded: String,
    pub dir: bool,
    link: bool,
    broken: bool,
    pub hidden: bool,
    exec: bool,
    pub size: u64,
    pub mtime: i64,
    pub mime: String,
    /// Where it was, for what is in the trash can, and when it was thrown away.
    from: Option<PathBuf>,
    date: String,
    /// Shows the folder it is in, for searches and recent files.
    pub place: bool,
}

impl Entry {
    pub fn read(path: PathBuf, name: &OsStr) -> io::Result<Self> {
        let l = fs::symlink_metadata(&path)?;
        let link = l.is_symlink();
        let target = if link { fs::metadata(&path).ok() } else { None };
        let broken = link && target.is_none();
        let m = target.unwrap_or(l);
        let shown = uri::shown(name);
        let mime = if m.is_dir() { mime::FOLDER } else { mime::database().by_name(&shown).unwrap_or(mime::UNKNOWN) };
        Ok(Self {
            id: 0,
            key: key(&shown),
            folded: fold(&shown),
            hidden: shown.starts_with('.'),
            dir: m.is_dir(),
            link,
            broken,
            exec: m.is_file() && m.mode() & 0o111 != 0,
            size: if m.is_file() { m.size() } else { 0 },
            mtime: m.mtime(),
            mime: mime.into(),
            name: shown,
            path,
            from: None,
            date: String::new(),
            place: false,
        })
    }

    pub fn from_path(path: PathBuf) -> io::Result<Self> {
        let name = path.file_name().unwrap_or(OsStr::new("/")).to_owned();
        Self::read(path, &name)
    }

    pub fn from_trash(i: trash::Item) -> io::Result<Self> {
        let name = i.from.as_ref().and_then(|p| p.file_name()).or(i.file.file_name()).unwrap_or_default().to_owned();
        let mut e = Self::read(i.file, &name)?;
        e.hidden = false;
        (e.from, e.date) = (i.from, i.date);
        Ok(e)
    }

    pub fn json(&self) -> Value {
        let mut o = Map::new();
        let mut put = |k: &str, v: Value| drop(o.insert(k.into(), v));
        put("i", self.id.into());
        put("n", (&*self.name).into());
        put("u", uri::of(&self.path).into());
        put("s", self.size.into());
        put("t", self.mtime.into());
        put("m", (&*self.mime).into());
        put("k", mime::kind(&self.mime).into());
        for (k, on) in [("d", self.dir), ("l", self.link), ("b", self.broken), ("h", self.hidden), ("x", self.exec)] {
            if on {
                put(k, true.into());
            }
        }
        if let Some(p) = self.from.as_deref().and_then(Path::parent) {
            put("p", short(p).into());
        } else if self.place
            && let Some(p) = self.path.parent()
        {
            put("p", short(p).into());
        }
        if !self.date.is_empty() {
            put("dt", (&*self.date).into());
        }
        Value::Object(o)
    }

    pub fn fits(&self, words: &[String]) -> bool {
        words.iter().all(|w| self.folded.contains(w.as_str()))
    }
}

/// With `~` instead of the home folder.
pub fn short(p: &Path) -> String {
    let show = |p: &Path| p.components().map(|c| uri::shown(c.as_os_str())).collect::<Vec<_>>().join("/");
    if let Some(mount) = remote::mount_name(p) {
        let rest = p.strip_prefix(remote::base().join(&mount)).map(show).unwrap_or_default();
        if remote::is_phone(p) {
            return rest;
        }
        return format!("{}/{rest}", remote::shown(&mount.to_string_lossy())).trim_end_matches('/').to_owned();
    }
    match p.strip_prefix(home()) {
        Ok(r) if r.as_os_str().is_empty() => "~".into(),
        Ok(r) => format!("~/{}", show(r)),
        _ => format!("/{}", show(p.strip_prefix("/").unwrap_or(p))),
    }
}

/// Without accents nor capitals.
fn letter(c: char, out: &mut String) {
    for c in c.to_lowercase() {
        out.push(match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'ā' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'ē' | 'ę' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'ī' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' | 'ō' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'ū' | 'ů' => 'u',
            'ç' | 'č' | 'ć' => 'c',
            'ñ' | 'ń' => 'n',
            'š' | 'ś' => 's',
            'ž' | 'ź' | 'ż' => 'z',
            'ý' | 'ÿ' => 'y',
            // Loose accents, as macOS writes them.
            '\u{300}'..='\u{36F}' => continue,
            c => c,
        });
    }
}

pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    s.chars().for_each(|c| letter(c, &mut out));
    out
}

pub fn words(filter: &str) -> Vec<String> {
    fold(filter).split_whitespace().map(str::to_owned).collect()
}

/// Comparing these bytes sorts as a person would: «Foto 2» before «foto 10», and «ñ» after «n».
fn key(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + 8);
    let mut it = name.trim_start_matches('.').chars().peekable();
    let mut one = String::new();
    while let Some(c) = it.next() {
        if c.is_ascii_digit() {
            let mut n = String::from(c);
            while let Some(d) = it.next_if(char::is_ascii_digit) {
                n.push(d);
            }
            let n = n.trim_start_matches('0');
            out.extend([b'0', n.len().min(255) as u8]);
            out.extend(n.as_bytes());
            continue;
        }
        one.clear();
        letter(c, &mut one);
        out.extend(one.as_bytes());
        if matches!(c, 'ñ' | 'Ñ') || it.peek() == Some(&'\u{303}') && matches!(c, 'n' | 'N') {
            out.push(0xFF);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum By {
    #[default]
    Name,
    Size,
    Type,
    Date,
    Place,
    Deleted,
    /// As they were found.
    Found,
}

#[derive(Clone, Default, Debug)]
pub struct Sort {
    pub by: By,
    pub desc: bool,
    pub hidden: bool,
    pub filter: Vec<String>,
    /// What the program that asks for a file accepts.
    pub accept: Accept,
}

impl Sort {
    pub fn read(v: &Value) -> Self {
        let by = match v["by"].as_str().unwrap_or_default() {
            "size" => By::Size,
            "type" => By::Type,
            "date" => By::Date,
            "place" => By::Place,
            "deleted" => By::Deleted,
            "found" => By::Found,
            _ => By::Name,
        };
        let on = |k: &str| v[k].as_bool().unwrap_or(false);
        let filter = words(v["filter"].as_str().unwrap_or_default());
        Self { by, desc: on("desc"), hidden: on("hidden"), filter, accept: Accept::read(&v["accept"]) }
    }

    /// Identifiers of what is seen, in order.
    pub fn apply(&self, entries: &[Entry]) -> Vec<u32> {
        let mut known = Default::default();
        let seen =
            entries.iter().filter(|e| (self.hidden || !e.hidden) && e.fits(&self.filter) && self.accept.fits(e, &mut known));
        let mut v: Vec<(&Entry, Option<String>)> =
            seen.map(|e| (e, (self.by == By::Type).then(|| mime::describe(&e.mime)))).collect();
        v.sort_by(|a, b| self.compare(a, b));
        v.into_iter().map(|e| e.0.id).collect()
    }

    fn compare(&self, (a, at): &(&Entry, Option<String>), (b, bt): &(&Entry, Option<String>)) -> Ordering {
        if self.by == By::Found {
            return if self.desc { b.id.cmp(&a.id) } else { a.id.cmp(&b.id) };
        }
        let by = match self.by {
            By::Size => a.size.cmp(&b.size),
            By::Date => a.mtime.cmp(&b.mtime),
            By::Type => at.cmp(bt),
            By::Place => (&a.from, a.path.parent()).cmp(&(&b.from, b.path.parent())),
            By::Deleted => a.date.cmp(&b.date),
            By::Name | By::Found => Ordering::Equal,
        };
        let names = || a.key.cmp(&b.key).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id));
        let turn = |o: Ordering| if self.desc { o.reverse() } else { o };
        let own = if self.by == By::Name { turn(names()) } else { turn(by).then_with(names) };
        // Folders always first.
        b.dir.cmp(&a.dir).then(own)
    }
}

/// Reads a folder calling `each` with every file. It stops when `each` returns false.
pub fn read(dir: &Path, mut each: impl FnMut(Entry) -> bool) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name();
        if disk::is_busy_temporary(&name) {
            continue;
        }
        let entry = match Entry::read(dir.join(&name), &name) {
            Ok(entry) => entry,
            // Half of a folder of a server that went away is not that folder.
            Err(e) if remote::is_lost(dir) => return Err(e),
            // It may have disappeared in the meantime.
            Err(_) => continue,
        };
        if !each(entry) {
            break;
        }
    }
    Ok(())
}

/// Folders that only have noise for whoever looks for a document.
pub const NOISE: [&str; 3] = ["node_modules", "__pycache__", ".git"];

/// Looks for names in a folder and everything inside it, nearest first. Does not follow links to folders.
pub fn search(root: &Path, words: &[String], hidden: bool, mut each: impl FnMut(Entry) -> bool, going: impl Fn() -> bool) {
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    while let Some(dir) = queue.pop_front() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            if !going() {
                return;
            }
            let name = e.file_name();
            let text = name.to_string_lossy();
            if !hidden && text.starts_with('.') || disk::is_busy_temporary(&name) {
                continue;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) && !NOISE.contains(&&*text) && !is_virtual(&dir, &name) {
                queue.push_back(e.path());
            }
            let folded = fold(&text);
            if words.iter().all(|w| folded.contains(w.as_str()))
                && let Ok(mut entry) = Entry::read(e.path(), &name)
            {
                entry.place = true;
                if !each(entry) {
                    return;
                }
            }
        }
    }
}

fn is_virtual(dir: &Path, name: &OsStr) -> bool {
    dir == Path::new("/") && ["proc", "sys", "dev", "run"].iter().any(|v| name == *v)
}

/// The recently used files, which GTK and KDE programs write in the same place.
pub fn recent() -> Vec<Entry> {
    let text = fs::read_to_string(recent_file()).unwrap_or_default();
    let mut v: Vec<(String, PathBuf)> = bookmarks(&text).filter_map(|(u, date, _)| Some((date, uri::path(&u)?))).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    let entries = v.into_iter().filter_map(|(_, p)| Entry::from_path(p).ok()).filter(|e| !e.dir);
    entries
        .take(200)
        .map(|mut e| {
            (e.place, e.hidden) = (true, false);
            e
        })
        .collect()
}

pub fn recent_file() -> PathBuf {
    data().join("recently-used.xbel")
}

/// (address, date, position of its opening tag) of each bookmark.
fn bookmarks(text: &str) -> impl Iterator<Item = (String, String, std::ops::Range<usize>)> {
    text.match_indices("<bookmark ").filter_map(|(at, _)| {
        let end = at + text[at..].find('>')? + 1;
        let tag = &text[at..end];
        let field = |k: &str| Some(tag.split_once(&format!(" {k}=\""))?.1.split_once('"')?.0.to_owned());
        let uri = field("href")?.replace("&apos;", "'").replace("&quot;", "\"").replace("&amp;", "&");
        Some((uri, field("modified")?, at..end))
    })
}

/// Adds a file to the recent ones.
pub fn remember(path: &Path, mime: &str) -> Res {
    let _turn = lock("recent");
    let file = recent_file();
    let mut text = fs::read_to_string(&file).unwrap_or_default();
    if !text.contains("</xbel>") {
        if !text.trim().is_empty() {
            return Err(format!("{} está dañado; no se modifica", file.display()));
        }
        text = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xbel version=\"1.0\"\n      xmlns:bookmark=\"http://www.freedesktop.org/standards/desktop-bookmarks\"\n      xmlns:mime=\"http://www.freedesktop.org/standards/shared-mime-info\"\n>\n</xbel>\n".into();
    }
    let uri = uri::of(path);
    let old = bookmarks(&text).find(|b| b.0 == uri).map(|b| b.2);
    if let Some(tag) = old {
        let end = text[tag.start..].find("</bookmark>").map(|e| tag.start + e + "</bookmark>".len());
        let end = end.unwrap_or(tag.end);
        text.replace_range(tag.start..end, "");
    }
    let date = output("date", &["-u", "+%Y-%m-%dT%H:%M:%S.000000Z"]).unwrap_or_default();
    let href = uri.replace('&', "&amp;").replace('\'', "&apos;");
    let item = format!(
        "  <bookmark href=\"{href}\" added=\"{date}\" modified=\"{date}\" visited=\"{date}\">\n    <info>\n      \
         <metadata owner=\"http://freedesktop.org\">\n        <mime:mime-type type=\"{mime}\"/>\n        \
         <bookmark:applications>\n          <bookmark:application name=\"Archivos\" exec=\"&apos;xdg-open %u&apos;\" \
         modified=\"{date}\" count=\"1\"/>\n        </bookmark:applications>\n      </metadata>\n    </info>\n  </bookmark>\n"
    );
    let at = text.rfind("</xbel>").unwrap_or(text.len());
    text.insert_str(at, &item);
    write(&file, text)
}

/// Information of the folder for the window's header.
pub fn header(dir: &Path) -> Value {
    let mut v = place(dir);
    let space = disk::space(dir).unwrap_or_default();
    v["writable"] = disk::writable(dir).into();
    (v["free"], v["total"]) = (space.free.into(), space.total.into());
    v["trashed"] = trash::holds(dir).into();
    v
}

/// What is known of it without looking at the disk.
pub fn place(dir: &Path) -> Value {
    let mut crumbs = vec![];
    for a in dir.ancestors() {
        crumbs.push(json!({ "n": uri::name(a), "u": uri::of(a) }));
    }
    crumbs.reverse();
    json!({ "path": short(dir), "name": uri::name(dir), "crumbs": crumbs, "home": dir == home() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_like_a_person() {
        let mut names = ["foto 10.jpg", "Foto 2.jpg", "ñandú", "nz", "Ábaco", "zorro", "abad", "foto 02b.jpg", ".oculto", "oso"];
        names.sort_by_key(|n| key(n));
        assert_eq!(
            names,
            ["Ábaco", "abad", "Foto 2.jpg", "foto 02b.jpg", "foto 10.jpg", "nz", "ñandú", ".oculto", "oso", "zorro"]
        );
        assert_eq!(words("  ESPAÑA  Án "), ["espana", "an"]);
        assert_eq!(fold("an\u{303}o"), "ano");
    }

    #[test]
    fn reads_filters_and_searches() {
        let d = super::super::tests::dir("lista");
        fs::create_dir_all(d.join("b/Más hondo")).unwrap();
        fs::write(d.join("a.txt"), "12345").unwrap();
        fs::write(d.join(".oculto"), "").unwrap();
        fs::write(d.join("b/Más hondo/Año 1.txt"), "").unwrap();
        std::os::unix::fs::symlink("nada", d.join("roto")).unwrap();
        std::os::unix::fs::symlink("..", d.join("b/bucle")).unwrap();
        let mut v = vec![];
        read(&d, |mut e| {
            e.id = v.len() as u32;
            v.push(e);
            true
        })
        .unwrap();
        let shown = |s: &Sort| s.apply(&v).iter().map(|&i| v[i as usize].name.clone()).collect::<Vec<_>>();
        assert_eq!(shown(&Sort::default()), ["b", "a.txt", "roto"]);
        assert_eq!(
            shown(&Sort { by: By::Size, desc: true, hidden: true, ..Default::default() }),
            ["b", "a.txt", ".oculto", "roto"]
        );
        assert_eq!(shown(&Sort { filter: words("TX a"), ..Default::default() }), ["a.txt"]);
        assert!(v.iter().find(|e| e.name == "roto").unwrap().json()["b"].as_bool().unwrap());
        let mut found = vec![];
        search(
            &d,
            &words("ano"),
            false,
            |e| {
                found.push(e.name);
                true
            },
            || true,
        );
        assert_eq!(found, ["Año 1.txt"]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn recent_files_are_kept_in_order() {
        let d = super::super::tests::dir("recientes");
        let _ = fs::remove_file(recent_file());
        for n in ["uno & 'dos'.txt", "b.txt"] {
            fs::write(d.join(n), "").unwrap();
            remember(&d.join(n), "text/plain").unwrap();
        }
        remember(&d.join("b.txt"), "text/plain").unwrap();
        let text = fs::read_to_string(recent_file()).unwrap();
        assert_eq!((text.matches("<bookmark ").count(), text.matches("</bookmark>").count()), (2, 2));
        let mut names: Vec<_> = recent().into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, ["b.txt", "uno & 'dos'.txt"]);
        fs::remove_dir_all(d).unwrap();
    }
}
