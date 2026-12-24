//! Default programs (mimeapps.list and xdg-terminals.list, the files that every program reads) and
//! programs that open at the start (~/.config/autostart).
use crate::{
    cli::{Args, Command},
    util::*,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system apps",
        about: "Programa predeterminado de cada cosa y los que pueden serlo, en JSON",
        run: |_| defaults(),
        ..Command::BASE
    },
    Command {
        name: "system apps default",
        args: "<para> <programa>",
        about: "Elige el programa de cada cosa: browser, mail, files, images, video, music, pdf, text o terminal",
        run: set_default,
        ..Command::BASE
    },
    Command {
        name: "system startup",
        about: "Programas que se abren al entrar, y los que se pueden añadir, en JSON",
        run: |_| startup(),
        ..Command::BASE
    },
    Command {
        name: "system startup add",
        args: "<programa>",
        about: "Abre un programa al entrar",
        run: |a| {
            let from = find(&a.rest[0]).ok_or("ese programa ya no está instalado")?;
            let text = fs::read_to_string(&from.file).map_err(|e| fail(&from.file, e))?;
            write(&autostart().join(&from.id), with_key(&text, "Hidden", None))?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system startup set",
        args: "<programa> <on|off>",
        about: "Activa o desactiva un programa de los que se abren al entrar",
        run: |a| {
            let file = own_entry(&a.rest[0])?;
            let on = on_off(&a.rest[1])?;
            let text = fs::read_to_string(&file).map_err(|e| fail(&file, e))?;
            let text = with_key(&text, "Hidden", (!on).then_some("true"));
            write(&file, with_key(&text, "X-GNOME-Autostart-enabled", None))?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system startup remove",
        args: "<programa>",
        about: "Quita un programa de los que se abren al entrar",
        run: |a| {
            let file = own_entry(&a.rest[0])?;
            fs::remove_file(&file).map_err(|e| fail(&file, e))?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system startup run",
        about: "Abre los programas elegidos; lo llama Hyprland al entrar",
        run: |_| {
            // Whoever has another account on this computer did not install it.
            if which("steam").is_some() {
                super::steam_language();
            }
            for e in entries().iter().filter(|e| e.enabled() && e.fits_here()) {
                if let Some((program, args)) = e.command() {
                    detach(&program, &args.iter().map(String::as_str).collect::<Vec<_>>());
                }
            }
            Ok(0)
        },
        ..Command::BASE
    },
];

/// Name, and the types of file or address it covers. The first ones say who can do it.
const KINDS: &[(&str, &[&str], &[&str])] = &[
    ("browser", &["x-scheme-handler/https"], &["x-scheme-handler/http", "text/html", "application/xhtml+xml"]),
    ("mail", &["x-scheme-handler/mailto"], &["message/rfc822"]),
    ("files", &["inode/directory"], &[]),
    (
        "images",
        &["image/png"],
        &["image/jpeg", "image/webp", "image/gif", "image/bmp", "image/tiff", "image/svg+xml", "image/avif"],
    ),
    (
        "video",
        &["video/mp4"],
        &["video/x-matroska", "video/webm", "video/quicktime", "video/x-msvideo", "video/mpeg", "video/ogg"],
    ),
    (
        "music",
        &["audio/mpeg"],
        &["audio/flac", "audio/ogg", "audio/x-wav", "audio/mp4", "audio/x-vorbis+ogg", "audio/aac", "audio/x-opus+ogg"],
    ),
    ("pdf", &["application/pdf"], &[]),
    ("text", &["text/plain"], &["text/markdown", "application/json", "application/x-shellscript"]),
    ("terminal", &[], &[]),
];

/// A .desktop file.
pub(super) struct Entry {
    pub id: String,
    pub file: PathBuf,
    keys: BTreeMap<String, String>,
}

impl Entry {
    pub fn read(id: String, file: PathBuf) -> Option<Self> {
        let text = fs::read_to_string(&file).ok()?;
        Self::parse(id, file, &text)
    }

    pub fn parse(id: String, file: PathBuf, text: &str) -> Option<Self> {
        let mut keys = BTreeMap::new();
        let mut inside = false;
        for l in text.lines().map(str::trim) {
            if l.starts_with('[') {
                inside = l == "[Desktop Entry]";
            } else if let Some((k, v)) = l.split_once('=').filter(|_| inside && !l.starts_with('#')) {
                keys.insert(k.trim().to_owned(), v.trim().to_owned());
            }
        }
        (keys.get("Type").map(String::as_str) == Some("Application")).then_some(Self { id, file, keys })
    }

    pub fn get(&self, k: &str) -> &str {
        self.keys.get(k).map(String::as_str).unwrap_or_default()
    }

    fn list(&self, k: &str) -> impl Iterator<Item = &str> {
        self.get(k).split(';').map(str::trim).filter(|x| !x.is_empty())
    }

    /// In the language of the session.
    /// kitty brings another hidden entry, only to open links.
    fn terminal(&self) -> bool {
        self.get("NoDisplay") != "true" && self.list("Categories").any(|c| c == "TerminalEmulator")
    }

    fn name(&self) -> String {
        let set = |v: &str| env::var(v).ok().filter(|v| !v.is_empty());
        let lang = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG")).unwrap_or_default();
        let full = lang.split(['.', '@']).next().unwrap_or_default();
        let short = full.split('_').next().unwrap_or_default();
        let name = [full, short].iter().find_map(|l| self.keys.get(&format!("Name[{l}]")));
        name.cloned().unwrap_or_else(|| self.get("Name").to_owned())
    }

    fn installed(&self) -> bool {
        let there = |p: &str| if p.contains('/') { is_exec(Path::new(p)) } else { which(p).is_some() };
        let tried = self.get("TryExec");
        (tried.is_empty() || there(tried)) && self.command().is_some_and(|c| there(&c.0))
    }

    fn enabled(&self) -> bool {
        self.get("Hidden") != "true" && self.get("X-GNOME-Autostart-enabled") != "false"
    }

    /// Whether it wants to open in this desktop.
    fn fits_here(&self) -> bool {
        let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Hyprland".into());
        let here = |k: &str| self.list(k).any(|d| desktop.split(':').any(|x| x.eq_ignore_ascii_case(d)));
        (self.get("OnlyShowIn").is_empty() || here("OnlyShowIn")) && !here("NotShowIn") && self.installed()
    }

    /// Program and arguments, without the places for files.
    pub fn command(&self) -> Option<(String, Vec<String>)> {
        // In the file, `\\` is a single backslash; after that, quotes follow the rules of `Exec`.
        let exec = self.get("Exec").replace("\\\\", "\\");
        let (mut words, mut word, mut quoted) = (vec![], None::<String>, false);
        let mut it = exec.chars();
        while let Some(c) = it.next() {
            match c {
                '"' => {
                    quoted = !quoted;
                    word.get_or_insert_default();
                }
                '\\' if quoted => word.get_or_insert_default().extend(it.next()),
                ' ' | '\t' if !quoted => words.extend(word.take()),
                '%' => match it.next() {
                    Some('%') => word.get_or_insert_default().push('%'),
                    Some('c') => word.get_or_insert_default().push_str(&self.name()),
                    _ => {}
                },
                c => word.get_or_insert_default().push(c),
            }
        }
        words.extend(word);
        if words.is_empty() {
            return None;
        }
        let program = words.remove(0);
        let mut words: Vec<String> = words.into_iter().filter(|w| !w.is_empty()).collect();
        if self.get("Terminal") == "true" {
            words.insert(0, program);
            return Some(("kitty".into(), [vec!["-1".to_owned()], words].concat()));
        }
        Some((program, words))
    }

    fn json(&self) -> Value {
        json!({"id": self.id, "name": self.name(), "icon": self.get("Icon")})
    }
}

/// Folders of programs, from the most important.
pub(super) fn folders() -> Vec<PathBuf> {
    let dirs = env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut all = vec![data()];
    all.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    let mut out: Vec<PathBuf> = vec![];
    for d in all.into_iter().map(|d| d.join("applications")) {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

pub(super) fn installed() -> Vec<Entry> {
    fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, PathBuf>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // `kde/foto.desktop` is called `kde-foto.desktop`.
            if e.path().is_dir() {
                walk(&e.path(), &format!("{prefix}{name}-"), out);
            } else if name.ends_with(".desktop") {
                out.entry(format!("{prefix}{name}")).or_insert_with(|| e.path());
            }
        }
    }
    let mut files = BTreeMap::new();
    for d in folders() {
        walk(&d, "", &mut files);
    }
    files.into_iter().filter_map(|(id, f)| Entry::read(id, f)).filter(|e| e.get("Hidden") != "true" && e.installed()).collect()
}

pub(super) fn find(id: &str) -> Option<Entry> {
    installed().into_iter().find(|e| e.id == id)
}

/// The first program of a list that is installed, in a group of a mimeapps.list.
fn chosen_in(file: &Path, mime: &str, all: &[Entry]) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let mut inside = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            inside = l == "[Default Applications]";
        } else if let Some((k, v)) = l.split_once('=').filter(|_| inside)
            && k.trim() == mime
        {
            return v.split(';').map(str::trim).find(|id| all.iter().any(|e| e.id == *id)).map(str::to_owned);
        }
    }
    None
}

fn terminals_file() -> PathBuf {
    config().join("xdg-terminals.list")
}

fn current(kind: &str, all: &[Entry]) -> Option<String> {
    if kind == "terminal" {
        let text = fs::read_to_string(terminals_file()).unwrap_or_default();
        let own = text.lines().map(str::trim).find(|l| all.iter().any(|e| e.id == *l)).map(str::to_owned);
        // Without a choice, the one that the interface opens.
        let used = setting_str("apps.terminal");
        let used = used.split_whitespace().next().unwrap_or("kitty");
        let runs = |e: &&Entry| e.terminal() && e.command().is_some_and(|c| c.0.ends_with(used));
        return own.or_else(|| all.iter().find(runs).map(|e| e.id.clone()));
    }
    let mime = KINDS.iter().find(|k| k.0 == kind)?.1.first()?;
    let mut files =
        vec![config().join("hyprland-mimeapps.list"), config().join("mimeapps.list"), "/etc/xdg/mimeapps.list".into()];
    files.extend(folders().into_iter().flat_map(|d| [d.join("hyprland-mimeapps.list"), d.join("mimeapps.list")]));
    let own = files.iter().find_map(|f| chosen_in(f, mime, all));
    own.or_else(|| output("xdg-mime", &["query", "default", mime]).filter(|id| all.iter().any(|e| e.id == *id)))
}

fn candidates<'a>(kind: &str, mimes: &'a [&str], all: &'a [Entry]) -> Vec<&'a Entry> {
    let mut out: Vec<&Entry> = all
        .iter()
        .filter(|e| match kind {
            "terminal" => e.terminal(),
            // Editors and viewers also say that they open folders.
            "files" => e.list("Categories").any(|c| c == "FileManager"),
            _ => e.get("NoDisplay") != "true" && e.list("MimeType").any(|m| mimes.contains(&m)),
        })
        .collect();
    out.sort_by_key(|e| e.name().to_lowercase());
    out
}

fn defaults() -> Res<i32> {
    let all = installed();
    let kinds = KINDS.iter().map(|(kind, main, _)| {
        let now = current(kind, &all);
        let mut fit = candidates(kind, main, &all);
        // The one in use is shown even if it does not announce that it can do it.
        if let Some(e) = now.as_ref().and_then(|id| all.iter().find(|e| e.id == *id))
            && !fit.iter().any(|x| x.id == e.id)
        {
            fit.insert(0, e);
        }
        json!({"kind": kind, "current": now, "options": fit.iter().map(|e| e.json()).collect::<Vec<_>>()})
    });
    answer(&Value::Array(kinds.collect()))
}

fn set_default(a: Args) -> Res<i32> {
    let (kind, main, rest) = KINDS.iter().find(|k| k.0 == a.rest[0]).ok_or_else(|| format!("no existe «{}»", a.rest[0]))?;
    let all = installed();
    let app = all.iter().find(|e| e.id == a.rest[1]).ok_or("ese programa ya no está instalado")?;
    if *kind == "terminal" {
        let old = fs::read_to_string(terminals_file()).unwrap_or_default();
        let others: String = old.lines().filter(|l| l.trim() != app.id).map(|l| format!("{l}\n")).collect();
        write(&terminals_file(), format!("{}\n{others}", app.id))?;
        let (program, args) = app.command().ok_or("ese programa no dice cómo se abre")?;
        // KDE programs, and the actions of the interface that open a terminal.
        let set = |k: &str, v: &str| quiet("kwriteconfig6", &["--file", "kdeglobals", "--group", "General", "--key", k, v]);
        set("TerminalApplication", &program);
        set("TerminalService", &app.id);
        // kitty opens each window in the same process, which is immediate.
        let args = if program.ends_with("kitty") { vec!["-1".to_owned()] } else { args };
        set_setting("apps.terminal", json!([vec![program], args].concat().join(" ")))?;
        return Ok(0);
    }
    let f = config().join("mimeapps.list");
    let _turn = lock("mimeapps");
    let mut text = fs::read_to_string(&f).unwrap_or_default();
    for mime in main.iter().chain(*rest) {
        // Of the secondary ones, only those it can open.
        if main.contains(mime) || app.list("MimeType").any(|m| m == *mime) {
            text = with_default(&text, mime, &app.id);
        }
    }
    write(&f, text)?;
    Ok(0)
}

/// Puts a line in `[Default Applications]`, and leaves the rest as it is.
fn with_default(text: &str, mime: &str, id: &str) -> String {
    let new = format!("{mime}={id};");
    let (mut out, mut inside, mut done): (Vec<String>, bool, bool) = (vec![], false, false);
    for l in text.lines() {
        if l.trim_start().starts_with('[') {
            if inside && !done {
                // Before the blank lines that separate the groups.
                let at = out.iter().rposition(|x| !x.trim().is_empty()).map_or(out.len(), |i| i + 1);
                out.insert(at, new.clone());
                done = true;
            }
            inside = l.trim() == "[Default Applications]";
        } else if inside && l.split('=').next().map(str::trim) == Some(mime) {
            if !done {
                out.push(new.clone());
                done = true;
            }
            continue;
        }
        out.push(l.to_owned());
    }
    if !done {
        if !inside {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push("[Default Applications]".into());
        }
        out.push(new);
    }
    out.join("\n") + "\n"
}

/// The chosen program for `liminal launch --default`, if there is one.
pub fn default_command(kind: &str) -> Res<Option<(String, Vec<String>)>> {
    if !KINDS.iter().any(|k| k.0 == kind) {
        return Err(format!("no existe «{kind}»"));
    }
    let all = installed();
    let id = current(kind, &all);
    let mut command = id.and_then(|id| all.iter().find(|e| e.id == id)).and_then(Entry::command);
    if let Some((program, args)) = &mut command
        && program.ends_with("kitty")
        && args.is_empty()
    {
        args.push("-1".into());
    }
    Ok(command)
}

fn autostart() -> PathBuf {
    config().join("autostart")
}

fn own_entry(id: &str) -> Res<PathBuf> {
    let file = autostart().join(id);
    if id.contains('/') || !file.is_file() { Err("ese programa ya no está en la lista".into()) } else { Ok(file) }
}

fn entries() -> Vec<Entry> {
    let all = fs::read_dir(autostart()).into_iter().flatten().flatten();
    let read = |e: fs::DirEntry| {
        let id = e.file_name().to_string_lossy().into_owned();
        id.ends_with(".desktop").then(|| Entry::read(id, e.path()))?
    };
    let mut all: Vec<Entry> = all.filter_map(read).collect();
    all.sort_by_key(|e| e.name().to_lowercase());
    all
}

/// Only those of the user: the ones that the packages leave in /etc/xdg/autostart are pieces of
/// other desktops (agents, trays…) that this interface already replaces.
fn startup() -> Res<i32> {
    let mine = entries();
    let show = |e: &Entry| {
        let mut v = e.json();
        v["on"] = json!(e.enabled());
        v["installed"] = json!(e.installed());
        v
    };
    let mut others: Vec<Entry> = installed().into_iter().filter(|e| e.get("NoDisplay") != "true").collect();
    others.retain(|e| !mine.iter().any(|m| m.id == e.id));
    others.sort_by_key(|e| e.name().to_lowercase());
    let others: Vec<Value> = others.iter().map(Entry::json).collect();
    answer(&json!({"entries": mine.iter().map(show).collect::<Vec<_>>(), "available": others}))
}

/// Changes or removes a key of `[Desktop Entry]`.
pub(super) fn with_key(text: &str, key: &str, value: Option<&str>) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in text.lines() {
        let title = l.trim_start().starts_with('[');
        if title {
            inside = l.trim() == "[Desktop Entry]";
        }
        if inside && !title && l.split('=').next().map(str::trim) == Some(key) {
            continue;
        }
        out += l;
        out.push('\n');
        if title
            && inside
            && let Some(v) = value
        {
            out += &format!("{key}={v}\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_edited_in_place() {
        assert_eq!(with_default("", "a/b", "x.desktop"), "[Default Applications]\na/b=x.desktop;\n");
        let t = "[Added Associations]\na/b=y.desktop;\n\n[Default Applications]\nc/d=z.desktop;\na/b=y.desktop;\n\n[Otro]\nk=v\n";
        let new = with_default(t, "a/b", "x.desktop");
        assert_eq!(new, t.replace("c/d=z.desktop;\na/b=y", "c/d=z.desktop;\na/b=x"));
        let new = with_default(t, "e/f", "x.desktop");
        assert!(new.contains("a/b=y.desktop;\ne/f=x.desktop;\n\n[Otro]"), "{new}");
    }

    #[test]
    fn command_of_a_program() {
        let e = |exec: &str| Entry { id: "a".into(), file: PathBuf::new(), keys: BTreeMap::from([("Exec".into(), exec.into())]) };
        let words = |exec: &str| e(exec).command().map(|(p, a)| [vec![p], a].concat().join("|"));
        assert_eq!(words("firefox %u").unwrap(), "firefox");
        assert_eq!(words(r#""/opt/Mi Programa/run" --a="b c" %F 100%%"#).unwrap(), "/opt/Mi Programa/run|--a=b c|100%");
        assert_eq!(words(r#"sh -c "echo \\$HOME""#).unwrap(), "sh|-c|echo $HOME");
        assert_eq!(words(""), None);
    }

    #[test]
    fn keys_change_only_in_their_group() {
        let t = "[Desktop Entry]\nName=A\nHidden=true\n[Desktop Action x]\nHidden=true\n";
        assert_eq!(with_key(t, "Hidden", None), "[Desktop Entry]\nName=A\n[Desktop Action x]\nHidden=true\n");
        assert_eq!(with_key(t, "Hidden", Some("false")).matches("Hidden=").count(), 2);
    }
}
