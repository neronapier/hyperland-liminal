//! Programs that open files: `.desktop` entries and who is the default for each type.
use super::{mime, uri};
use crate::util::*;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Default, Debug)]
pub struct App {
    pub id: String,
    pub name: String,
    pub icon: String,
    exec: String,
    types: Vec<String>,
    terminal: bool,
    shown: bool,
    dir: Option<PathBuf>,
    file: PathBuf,
}

impl App {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "icon": self.icon })
    }
}

#[derive(Default)]
pub struct Apps {
    all: HashMap<String, App>,
    defaults: HashMap<String, Vec<String>>,
    added: HashMap<String, Vec<String>>,
    removed: HashMap<String, HashSet<String>>,
}

/// Lines `key=value` of a section.
fn section<'a>(text: &'a str, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let header = format!("[{name}]");
    let lines = text.lines().map(str::trim).skip_while(move |l| *l != header).skip(1);
    lines.take_while(|l| !l.starts_with('[')).filter(|l| !l.starts_with('#')).filter_map(|l| {
        let (k, v) = l.split_once('=')?;
        Some((k.trim(), v.trim()))
    })
}

fn unescape(v: &str) -> String {
    let (mut out, mut it) = (String::new(), v.chars());
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('s') => out.push(' '),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(o) => out.extend(['\\', o]),
                None => out.push('\\'),
            },
            _ => out.push(c),
        }
    }
    out
}

fn parse(id: String, file: PathBuf, text: &str, langs: &[String]) -> Option<App> {
    let f: HashMap<&str, &str> = section(text, "Desktop Entry").collect();
    let on = |k: &str| f.get(k).is_some_and(|v| *v == "true");
    let installed = |p: &&str| if p.starts_with('/') { is_exec(Path::new(p)) } else { which(p).is_some() };
    if f.get("Type") != Some(&"Application") || on("Hidden") || !f.get("TryExec").is_none_or(installed) {
        return None;
    }
    let name = langs.iter().find_map(|l| f.get(&*format!("Name[{l}]"))).or(f.get("Name"))?;
    Some(App {
        id,
        name: unescape(name),
        icon: f.get("Icon").map(|i| unescape(i)).unwrap_or_default(),
        exec: unescape(f.get("Exec")?),
        types: f.get("MimeType").map(|t| t.split(';').filter(|t| !t.is_empty()).map(str::to_owned).collect()).unwrap_or_default(),
        terminal: on("Terminal"),
        shown: !on("NoDisplay"),
        dir: f.get("Path").filter(|p| !p.is_empty()).map(|p| PathBuf::from(unescape(p))),
        file,
    })
}

fn languages() -> Vec<String> {
    let var = |v: &str| std::env::var(v).ok().filter(|s| !s.is_empty());
    let l = var("LC_ALL").or_else(|| var("LC_MESSAGES")).or_else(|| var("LANG")).unwrap_or_default();
    let full = l.split(['.', '@']).next().unwrap_or_default().to_owned();
    let short = full.split('_').next().unwrap_or_default().to_owned();
    vec![full, short]
}

/// It opens this same program to ask which one to use: here, it would never end.
const CHOOSER: &str = "liminal-abrir.desktop";

/// Files with the choices of the user, of the administrator and of the distribution, most important first.
fn choices() -> Vec<PathBuf> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let etc = std::env::var("XDG_CONFIG_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    let mut dirs = vec![config()];
    dirs.extend(etc.split(':').map(PathBuf::from));
    dirs.extend(mime::data_dirs().into_iter().map(|d| d.join("applications")));
    let names: Vec<String> = desktops.split(':').filter(|d| !d.is_empty()).map(|d| format!("{d}-mimeapps.list")).collect();
    dirs.iter().flat_map(|d| names.iter().map(String::as_str).chain(["mimeapps.list"]).map(|n| d.join(n))).collect()
}

impl Apps {
    pub fn load() -> Self {
        let mut me = Self::default();
        let langs = languages();
        let mut hidden = HashSet::new();
        for dir in mime::data_dirs().into_iter().map(|d| d.join("applications")) {
            let mut files = vec![];
            collect(&dir, "", &mut files, 0);
            for (id, file) in files {
                // The one of the user replaces the one of the system, even to hide it.
                if me.all.contains_key(&id) || hidden.contains(&id) {
                    continue;
                }
                match fs::read_to_string(&file).ok().and_then(|t| parse(id.clone(), file, &t, &langs)) {
                    Some(a) => drop(me.all.insert(id, a)),
                    None => drop(hidden.insert(id)),
                }
            }
        }
        for file in choices() {
            me.read_choices(&fs::read_to_string(file).unwrap_or_default());
        }
        me
    }

    fn read_choices(&mut self, text: &str) {
        let ids = |v: &str| v.split(';').map(str::trim).filter(|i| !i.is_empty()).map(str::to_owned).collect::<Vec<_>>();
        // They may use an old name of the type.
        let name = |t: &str| mime::database().canonical(t).to_owned();
        for (t, v) in section(text, "Default Applications") {
            self.defaults.entry(name(t)).or_default().extend(ids(v));
        }
        for (t, v) in section(text, "Added Associations") {
            self.added.entry(name(t)).or_default().extend(ids(v));
        }
        for (t, v) in section(text, "Removed Associations") {
            self.removed.entry(name(t)).or_default().extend(ids(v));
        }
    }

    pub fn get(&self, id: &str) -> Option<&App> {
        self.all.get(id)
    }

    /// The programs that open this type, best first.
    pub fn for_type<'a>(&'a self, t: &str) -> Vec<&'a App> {
        // Removed for this type, it does not come back as something that opens its family: a document is also a ZIP.
        let first = mime::database().canonical(t).to_owned();
        let add = |out: &mut Vec<&'a App>, a: &'a App, t: &str| {
            let removed = [t, &first].iter().any(|t| self.removed.get(*t).is_some_and(|r| r.contains(&a.id)));
            if !removed && a.id != CHOOSER && !out.iter().any(|o| o.id == a.id) {
                out.push(a);
            }
        };
        let mut out: Vec<&App> = vec![];
        let family = mime::database().family(t);
        for t in &family {
            for id in self.defaults.get(t).into_iter().flatten().chain(self.added.get(t).into_iter().flatten()) {
                self.all.get(id).into_iter().for_each(|a| add(&mut out, a, t));
            }
            let mut own: Vec<&App> =
                self.all.values().filter(|a| a.types.iter().any(|x| mime::database().canonical(x) == t)).collect();
            own.sort_by_key(|a| (!a.shown, a.name.to_lowercase(), a.id.clone()));
            own.into_iter().for_each(|a| add(&mut out, a, t));
        }
        out
    }

    pub fn visible(&self) -> Vec<&App> {
        let mut v: Vec<&App> = self.all.values().filter(|a| a.shown).collect();
        v.sort_by_key(|a| super::list::fold(&a.name));
        v
    }

    /// Opens files with a program.
    pub fn open(&self, id: &str, files: &[PathBuf]) -> Res {
        let app = self.get(id).ok_or_else(|| format!("no está instalado el programa «{id}»"))?;
        for args in command_lines(app, files)? {
            let (first, rest) = args.split_first().ok_or("el programa no dice cómo se abre")?;
            let dir = app.dir.clone().or_else(|| files.first()?.parent().map(Path::to_path_buf)).unwrap_or_else(home);
            if app.terminal {
                let mut all = vec![first.clone()];
                all.extend(rest.iter().cloned());
                terminal(&dir, &all)?;
            } else {
                spawn(Command::new(first).args(rest), &dir).map_err(|e| format!("«{}»: {e}", app.name))?;
            }
        }
        Ok(())
    }
}

/// `kde/ark.desktop` is called `kde-ark.desktop`.
fn collect(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>, depth: u8) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Some(name) = e.file_name().to_str().map(str::to_owned) else { continue };
        let path = e.path();
        if name.ends_with(".desktop") {
            out.push((format!("{prefix}{name}"), path));
        } else if depth < 4 && path.is_dir() {
            collect(&path, &format!("{prefix}{name}-"), out, depth + 1);
        }
    }
}

type Words = Vec<std::ffi::OsString>;

/// One line for all the files, or one for each if the program only takes one.
fn command_lines(app: &App, files: &[PathBuf]) -> Res<Vec<Words>> {
    let words = split(&app.exec).ok_or_else(|| format!("«{}» tiene una orden mal escrita", app.name))?;
    let has = |codes: [&str; 2]| words.iter().any(|w| codes.iter().any(|c| w.contains(c)));
    let many = has(["%F", "%U"]) || files.is_empty();
    let line = |files: &[PathBuf]| -> Words {
        let mut out = Words::new();
        for w in &words {
            match w.as_str() {
                "%F" | "%f" => out.extend(files.iter().map(|f| f.clone().into())),
                "%U" | "%u" => out.extend(files.iter().map(|f| uri::of(f).into())),
                "%i" if !app.icon.is_empty() => out.extend(["--icon".into(), app.icon.clone().into()]),
                "%i" => {}
                _ => out.push(inline(w, app, files)),
            }
        }
        if !has(["%F", "%U"]) && !has(["%f", "%u"]) {
            out.extend(files.iter().map(|f| f.clone().into()));
        }
        out
    };
    Ok(if many { vec![line(files)] } else { files.iter().map(|f| line(std::slice::from_ref(f))).collect() })
}

fn inline(w: &str, app: &App, files: &[PathBuf]) -> std::ffi::OsString {
    let mut out = std::ffi::OsString::new();
    let mut it = w.chars();
    while let Some(c) = it.next() {
        let mut buf = [0; 4];
        if c != '%' {
            out.push(c.encode_utf8(&mut buf));
            continue;
        }
        match it.next() {
            Some('%') => out.push("%"),
            Some('f' | 'F') => files.first().into_iter().for_each(|f| out.push(f)),
            Some('u' | 'U') => files.first().into_iter().for_each(|f| out.push(uri::of(f))),
            Some('c') => out.push(&app.name),
            Some('k') => out.push(&app.file),
            _ => {}
        }
    }
    out
}

/// Words of an `Exec` line, which has its own rules for quotes.
fn split(line: &str) -> Option<Vec<String>> {
    let (mut out, mut word, mut quoted) = (vec![], None::<String>, false);
    let mut it = line.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => word.get_or_insert_default().push(it.next()?),
            c if c.is_whitespace() && !quoted => out.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    (!quoted && !out.is_empty()).then_some(out)
}

/// Starts a program that outlives the window, without what the window adds to its own environment.
pub fn spawn(cmd: &mut Command, dir: &Path) -> Res {
    for v in ["QT_SCALE_FACTOR", "QT_QUICK_CONTROLS_STYLE", "QT_QUICK_FLICKABLE_WHEEL_DECELERATION"] {
        cmd.env_remove(v);
    }
    for (k, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("QS_")) {
        cmd.env_remove(k);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let dir = if dir.is_dir() { dir.into() } else { home() };
    let mut child = cmd.current_dir(dir).spawn().map_err(|e| super::disk::why(&e))?;
    // Someone has to collect it when it ends.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Opens a terminal in a folder, with a program inside if `run` has one.
pub fn terminal(dir: &Path, run: &[std::ffi::OsString]) -> Res {
    // (program, option before the order)
    const KNOWN: [(&str, &str); 7] =
        [("foot", ""), ("kitty", ""), ("alacritty", "-e"), ("wezterm", "-e"), ("konsole", "-e"), ("kgx", "--"), ("xterm", "-e")];
    // The one chosen in the settings goes first.
    let chosen = setting_str("apps.terminal");
    let chosen = chosen.split_whitespace().next().and_then(|p| p.rsplit('/').next()).unwrap_or_default();
    let mut known = KNOWN;
    known.sort_by_key(|t| t.0 != chosen);
    let (name, sep) = known.into_iter().find(|t| which(t.0).is_some()).ok_or("no hay ningún terminal instalado")?;
    let mut cmd = Command::new(name);
    if !run.is_empty() {
        cmd.args([sep].iter().filter(|s| !s.is_empty())).args(run);
    }
    spawn(&mut cmd, dir)
}

/// Makes a program the default one for a type, respecting everything else in the user's file.
pub fn set_default(t: &str, id: &str) -> Res {
    if t.contains(['=', '\n', '[']) || id.contains(['=', '\n', ';']) {
        return Err("nombre no válido".into());
    }
    let _turn = lock("mimeapps");
    let file = config().join("mimeapps.list");
    let old = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(fail(&file, e)),
    };
    write(&file, with_default(&old, t, id))
}

fn with_default(old: &str, t: &str, id: &str) -> String {
    const HEADER: &str = "[Default Applications]";
    let mut out: Vec<String> = vec![];
    let (mut inside, mut done) = (false, false);
    let new = format!("{t}={id};");
    for l in old.lines() {
        if l.trim().starts_with('[') {
            inside = l.trim() == HEADER;
            out.push(l.into());
            if inside && !done {
                out.push(new.clone());
                done = true;
            }
        } else if !(inside && l.split_once('=').is_some_and(|(k, _)| k.trim() == t)) {
            out.push(l.into());
        }
    }
    if !done {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.extend([HEADER.into(), new]);
    }
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(exec: &str) -> App {
        App { id: "a.desktop".into(), name: "Uno dos".into(), icon: "ico".into(), exec: exec.into(), ..Default::default() }
    }

    #[test]
    fn command_lines_of_programs() {
        let files = ["/a b".into(), "/c'$x".into()];
        let run = |e: &str| {
            let lines = command_lines(&app(e), &files).unwrap();
            lines.iter().map(|l| l.iter().map(|w| w.to_str().unwrap()).collect::<Vec<_>>().join("|")).collect::<Vec<_>>()
        };
        assert_eq!(run("ver %F"), ["ver|/a b|/c'$x"]);
        assert_eq!(run("ver %u"), ["ver|file:///a%20b", "ver|file:///c'%24x"]);
        assert_eq!(run(r#""mi programa" --t "a \$b" %i %c 100%%"#).len(), 2);
        assert_eq!(
            run(r#""mi programa" --t "a \$b" %i --n=%c 100%% %F"#)[0],
            "mi programa|--t|a $b|--icon|ico|--n=Uno dos|100%|/a b|/c'$x"
        );
        assert!(split("a \"b").is_none() && split("  ").is_none());
    }

    #[test]
    fn entries_and_choices() {
        let text = "[Desktop Entry]\nType=Application\nName=Files\nName[es]=Archivos\\sbien\nExec=sh %U\nMimeType=inode/directory;a/b;\n[Desktop Action x]\nName=Otra\n";
        let a = parse("x.desktop".into(), "/x".into(), text, &["es_PE".into(), "es".into()]).unwrap();
        assert_eq!((&*a.name, a.types.len(), a.shown), ("Archivos bien", 2, true));
        assert!(parse("x".into(), "/x".into(), &text.replace("Type=", "Hidden=true\nType="), &[]).is_none());
        let mut apps = Apps::default();
        for id in ["uno", "dos", "tres"] {
            apps.all.insert(
                id.into(),
                App { id: id.into(), name: id.into(), types: vec!["x-prueba/a".into()], shown: true, ..Default::default() },
            );
        }
        apps.read_choices("[Default Applications]\nx-prueba/a=nada;tres;\n[Removed Associations]\nx-prueba/a=dos;\n");
        assert_eq!(apps.for_type("x-prueba/a").iter().map(|a| &*a.id).collect::<Vec<_>>(), ["tres", "uno"]);
    }

    #[test]
    fn the_default_changes_alone() {
        let old = "# mío\n[Added Associations]\na/b=x.desktop;\n\n[Default Applications]\na/b=x.desktop\nc/d=y.desktop\n";
        let new = with_default(old, "a/b", "z.desktop");
        assert_eq!(new, "# mío\n[Added Associations]\na/b=x.desktop;\n\n[Default Applications]\na/b=z.desktop;\nc/d=y.desktop\n");
        assert_eq!(with_default("", "a/b", "z"), "[Default Applications]\na/b=z;\n");
        assert_eq!(with_default("[X]\na=1", "a/b", "z"), "[X]\na=1\n\n[Default Applications]\na/b=z;\n");
    }
}
