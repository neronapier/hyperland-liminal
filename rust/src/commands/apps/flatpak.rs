//! Programs of Flathub, which come with everything they need and run apart from the system.
//!
//! They are installed only for the user: no password, they are not part of the copies of the system and stopping halfway leaves
//! nothing behind. The events are the same as those of pacman, so the window follows both in the same way.
use super::catalog::Catalog;
use crate::util::*;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::LazyLock,
    time::{Duration, Instant},
};

pub const REPO: &str = "flathub";
const SETTINGS: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";
pub const LIST: &str = "https://dl.flathub.org/repo/appstream/x86_64/appstream.xml.gz";
const WEEK: Duration = Duration::from_secs(7 * 86400);
/// For GTK 3 programs to look like the rest, in light and in dark.
const THEMES: [&str; 2] = ["org.gtk.Gtk3theme.adw-gtk3", "org.gtk.Gtk3theme.adw-gtk3-dark"];

pub fn there() -> bool {
    which("flatpak").is_some()
}

pub fn folder() -> PathBuf {
    data().join("flatpak")
}

/// The interface only looks for new programs and icons in the folders that exist when it starts, and flatpak creates its own with
/// the first program: that one would not be in the launcher until the next session.
pub fn prepare() {
    if there() {
        for d in ["applications", "icons/hicolor"] {
            let _ = fs::create_dir_all(folder().join("exports/share").join(d));
        }
    }
}

/// `org.gnome.Mines`. Nothing else reaches the command line.
pub fn valid(id: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
    id.len() < 256 && !id.starts_with('-') && id.split('.').count() > 2 && id.split('.').all(part)
}

fn ask(limit: u64, args: &[&str]) -> Res<String> {
    let mut c = Command::new("flatpak");
    c.args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let done = run_for(Duration::from_secs(limit), &mut c)?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    Err(String::from_utf8_lossy(&done.stderr).trim().trim_start_matches("error: ").to_owned())
}

/// `1.5 MB`, with the space that does not break and the comma of some languages.
fn bytes(number: &str, unit: &str) -> u64 {
    let by = match unit {
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        _ => 1.0,
    };
    (number.replace(',', ".").parse::<f64>().unwrap_or(0.0) * by) as u64
}

fn size(text: &str) -> u64 {
    let mut parts = text.split_whitespace().filter(|p| *p != "<");
    bytes(parts.next().unwrap_or_default(), parts.next().unwrap_or_default())
}

pub struct Program {
    pub id: String,
    pub name: String,
    pub version: String,
    pub size: u64,
    /// For all the users: someone installed it from the terminal.
    system: bool,
}

pub fn installed() -> Vec<Program> {
    let some = |d: PathBuf| fs::read_dir(d.join("app")).is_ok_and(|mut d| d.next().is_some());
    if !there() || !(some(folder()) || some("/var/lib/flatpak".into())) {
        return vec![];
    }
    let list = ask(15, &["list", "--app", "--columns=application,name,version,size,installation"]).unwrap_or_default();
    let one = |l: &str| {
        let f: Vec<&str> = l.split('\t').collect();
        let [id, name, version, takes, place] = f[..] else { return None };
        // Some do not say it, and an empty one means that it is not installed.
        let version = if version.is_empty() { "—" } else { version };
        let system = place.trim() != "user";
        let base = if system { "/var/lib/flatpak".into() } else { folder() };
        let more = fs::read_to_string(base.join("app").join(id).join("current/active/metadata")).map_or(0, |m| outside(&m));
        Some(Program { id: id.into(), name: name.into(), version: version.into(), size: size(takes) + more, system })
    };
    list.lines().filter_map(one).collect()
}

pub fn versions() -> HashMap<String, String> {
    installed().into_iter().map(|p| (p.id, p.version)).collect()
}

pub struct Update {
    pub id: String,
    pub name: String,
    pub version: String,
    pub download: u64,
    pub program: bool,
}

/// `cached`: what was known the last time, without connection. Flatpak has a cache for this, but it loses it when its server does
/// not answer.
pub fn updates(cached: bool) -> Res<Vec<Update>> {
    let programs = installed();
    if programs.is_empty() {
        return Ok(vec![]);
    }
    let file = cache().join("liminal/apps/flathub-updates");
    let list = if cached {
        fs::read_to_string(&file).unwrap_or_default()
    } else {
        let list = ask(60, &["remote-ls", "--updates", "--columns=application,name,version,download-size,ref,commit"])?;
        write(&file, &list)?;
        list
    };
    if list.trim().is_empty() {
        return Ok(vec![]);
    }
    let have = ask(15, &["list", "--columns=ref,active"])?;
    Ok(pending(&list, &have, &programs.iter().map(|p| p.id.as_str()).collect::<Vec<_>>()))
}

/// Of a list of updates, those of something that is still installed and still older.
fn pending(list: &str, have: &str, programs: &[&str]) -> Vec<Update> {
    let have: HashMap<&str, &str> = have.lines().filter_map(|l| l.split_once('\t')).collect();
    let one = |l: &str| {
        let f: Vec<&str> = l.split('\t').collect();
        let [id, name, version, download, r#ref, commit] = f[..] else { return None };
        // `app/` or `runtime/` goes before.
        let now = have.get(r#ref.split_once('/')?.1)?;
        (now.trim() != commit.trim()).then(|| Update {
            program: programs.contains(&id),
            id: id.into(),
            name: if name.is_empty() { id } else { name }.into(),
            version: version.into(),
            download: size(download),
        })
    };
    list.lines().filter_map(one).collect()
}

// ---------------------------------------------------------------- the list of programs

pub fn list_file() -> PathBuf {
    cache().join("liminal/apps/flathub.xml.gz")
}

pub fn list_there() -> bool {
    there() && list_file().is_file()
}

fn add_repository() -> Res {
    // It would ask its server for the settings even if it already has them.
    if fs::read_to_string(folder().join("repo/config")).is_ok_and(|t| t.contains("[remote \"flathub\"]")) {
        return Ok(());
    }
    ask(60, &["remote-add", "--user", "--if-not-exists", REPO, SETTINGS]).map(drop)
}

/// Downloads the list of programs, the first time because the user asks for it.
pub fn fetch(lang: &str) -> Res<i32> {
    if !there() {
        return Err("falta el paquete flatpak".into());
    }
    add_repository().map_err(|e| if classify(&e) == "network" { net_error() } else { e })?;
    download_small(LIST, &list_file(), "", 128 << 20)?;
    match Catalog::flathub(lang) {
        Some(c) if !c.entries.is_empty() => answer(&json!({ "programs": c.entries.len() })),
        _ => {
            let _ = fs::remove_file(list_file());
            Err("la lista de Flathub no se entiende".into())
        }
    }
}

fn net_error() -> String {
    tr("Could not reach %1. Check your internet connection.").replace("%1", "dl.flathub.org")
}

/// Only if the user already wanted it. Without connection the one that there is goes on.
pub fn renew() {
    let old = fs::metadata(list_file()).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > WEEK));
    if old && there() {
        let _ = download_small(LIST, &list_file(), "", 128 << 20);
    }
}

// ---------------------------------------------------------------- what they can touch

/// What a program can do beyond its own things, from its `metadata`: the code of each one and, in `folders`, which.
fn access(metadata: &str) -> Vec<(&'static str, Vec<String>)> {
    let mut section = "";
    let (mut lists, mut bus): (HashMap<&str, Vec<&str>>, Vec<&str>) = Default::default();
    for line in metadata.lines() {
        if let Some(name) = line.strip_prefix('[') {
            section = name.trim_end_matches(']');
        } else if let Some((k, v)) = line.split_once('=') {
            match section {
                "Context" => _ = lists.insert(k, v.split(';').filter(|v| !v.is_empty()).collect()),
                "Session Bus Policy" if ["talk", "own"].contains(&v) => bus.push(k),
                _ => {}
            }
        }
    }
    let has = |list: &str, what: &str| lists.get(list).is_some_and(|l| l.contains(&what));
    let mut found = vec![];
    if bus.iter().any(|b| *b == "org.freedesktop.Flatpak" || *b == "org.freedesktop.*") {
        found.push(("escape", vec![]));
    }
    let (mut all, mut home, mut folders) = (None, None, vec![]);
    for f in lists.get("filesystems").into_iter().flatten().filter(|f| !f.starts_with('!')) {
        let (path, mode) = f.rsplit_once(':').unwrap_or((f, "rw"));
        let only_read = mode == "ro";
        let widest = |old: Option<bool>| Some(old.unwrap_or(true) && only_read);
        match path {
            "host" | "/" => all = widest(all),
            "home" | "~" | "~/" => home = widest(home),
            // Sockets, and the look of the desktop.
            p if p.starts_with("xdg-run") || p.starts_with("host-") || (p.starts_with("xdg-config") && only_read) => {}
            p => folders.push(p.to_owned()),
        }
    }
    match (all, home) {
        (Some(false), _) => found.push(("files", vec![])),
        (Some(true), _) => found.push(("files-read", vec![])),
        (_, Some(false)) => found.push(("home", vec![])),
        (_, Some(true)) => found.push(("home-read", vec![])),
        _ if !folders.is_empty() => found.push(("folders", folders)),
        _ => {}
    }
    if has("sockets", "session-bus") || has("sockets", "system-bus") {
        found.push(("bus", vec![]));
    }
    if has("devices", "all") {
        found.push(("devices", vec![]));
    }
    // With `fallback-x11` it is only used without Wayland.
    if has("sockets", "x11") && !has("sockets", "fallback-x11") {
        found.push(("x11", vec![]));
    }
    found
}

/// What the program brings from another place when it is installed, because Flathub cannot distribute it. Its sizes do not count it.
fn outside(metadata: &str) -> u64 {
    let mut here = false;
    let lines = metadata.lines().filter_map(|l| {
        if l.starts_with('[') {
            here = l == "[Extra Data]";
        }
        l.strip_prefix("size=").filter(|_| here)?.parse::<u64>().ok()
    });
    lines.sum()
}

fn field<'a>(text: &'a str, name: &str) -> &'a str {
    text.lines().find_map(|l| l.trim().strip_prefix(name)?.trim().strip_prefix(':')).unwrap_or_default().trim()
}

/// What the page of a program shows and only its repository knows.
pub fn details(id: &str) -> Res<i32> {
    if !valid(id) {
        return Err(format!("nombre no válido: {id:?}"));
    }
    if let Some(p) = installed().into_iter().find(|p| p.id == id) {
        let place = if p.system { "--system" } else { "--user" };
        return print_details(&ask(15, &["info", place, "--show-metadata", id])?, 0, p.size, 0);
    }
    let get = |what: &[&str]| ask(30, &[&["remote-info", "--user"], what].concat());
    let explain = |e: String| if classify(&e) == "network" { net_error() } else { e };
    let wanted = format!("app/{id}//stable");
    let metadata = get(&["--show-metadata", REPO, &wanted]).map_err(explain)?;
    let info = get(&[REPO, &wanted]).map_err(explain)?;
    let outside = outside(&metadata);
    let runtime = format!("runtime/{}", field(&info, "Runtime"));
    let shared = if ask(15, &["info", &runtime]).is_ok() {
        0
    } else {
        get(&[REPO, &runtime]).map(|i| size(field(&i, "Download Size"))).unwrap_or(0)
    };
    print_details(
        &metadata,
        size(field(&info, "Download Size")) + outside,
        size(field(&info, "Installed Size")) + outside,
        shared,
    )
}

fn print_details(metadata: &str, download: u64, takes: u64, shared: u64) -> Res<i32> {
    let list: Vec<Value> = access(metadata).into_iter().map(|(what, which)| json!({ "what": what, "which": which })).collect();
    answer(&json!({ "access": list, "download": download, "size": takes, "shared": shared }))
}

// ---------------------------------------------------------------- installing, removing and updating

pub fn events_file() -> PathBuf {
    runtime_file("flathub-events")
}

fn cancel_file() -> PathBuf {
    runtime_file("flathub-cancel")
}

fn turn_file() -> PathBuf {
    runtime_file("flathub.lock")
}

pub fn busy() -> bool {
    fs::File::open(turn_file()).is_ok_and(|f| matches!(f.try_lock_shared(), Err(fs::TryLockError::WouldBlock)))
}

pub fn cancel() -> Res {
    write(&cancel_file(), "")
}

/// Leaves the work to a service of the user, which goes on if the window is closed.
pub fn start(kind: &str, ids: &[String]) -> Res {
    if let Some(bad) = ids.iter().find(|i| !valid(i)) {
        return Err(format!("nombre no válido: {bad:?}"));
    }
    let _ = fs::remove_file(cancel_file());
    write(&events_file(), json!({ "job": kind, "packages": ids, "update": false, "flathub": true }).to_string() + "\n")?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new("systemd-run");
    c.args(["--user", "--quiet", "--collect", "--service-type=exec", "--unit=liminal-flathub"]).arg(me);
    c.args(["flathub-work", kind]).args(ids).stdin(Stdio::null()).stderr(Stdio::piped());
    let done = run_for(Duration::from_secs(15), &mut c)?;
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).trim().to_owned());
    }
    let end = Instant::now() + Duration::from_secs(5);
    while !busy() && fs::read_to_string(events_file()).is_ok_and(|t| t.lines().count() < 2) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// How flatpak begins to say that it could not ask about something that is installed.
const SKIPPED: &str = "Treating remote fetch error as non-fatal";

struct Failure(&'static str, String);

impl From<String> for Failure {
    fn from(e: String) -> Self {
        Failure(classify(&e), e)
    }
}

fn classify(error: &str) -> &'static str {
    let has = |all: &[&str]| all.iter().any(|t| error.contains(t));
    if has(&["No space left", "min-free-space", "Disk quota", "not enough disk space", "free space, but only"]) {
        "space"
    } else if has(&["GPG", "signature"]) {
        "signature"
    } else if has(&[
        "Could not resolve",
        "Couldn't resolve",
        "onnect to",
        "imeout",
        "imed out",
        "Unable to load summary",
        "transfer closed",
    ]) || has(&["Network is unreachable", "While fetching", "Server returned", "Connection", "no responde"])
    {
        "network"
    } else if has(&["Nothing matches", "not found in remote", "No such ref", "No remote refs"]) {
        "missing"
    } else {
        "flatpak"
    }
}

/// What flatpak writes in a terminal, which is the only place where it says how far it is.
#[derive(Default)]
struct Reading {
    pending: Vec<u8>,
    /// What each part weighs in the total: what it says that it will download.
    parts: Vec<f64>,
    /// The part in progress and its percentage.
    at: (usize, f64),
    errors: Vec<String>,
}

impl Reading {
    fn feed(&mut self, new: &[u8]) {
        self.pending.extend_from_slice(new);
        while let Some(i) = self.pending.iter().position(|b| b"\r\n".contains(b)) {
            let line: Vec<u8> = self.pending.drain(..=i).collect();
            self.line(&String::from_utf8_lossy(&line));
        }
    }

    fn line(&mut self, line: &str) {
        static ORDERS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)").expect("fija"));
        static STEP: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(?:Installing|Updating|Uninstalling) (\d+)/(\d+)…(?:.*?(\d+)%)?").expect("fija"));
        let line = ORDERS.replace_all(line, "");
        let line = line.trim();
        // It comes right after the last percentage, in its same line.
        if let Some(e) = ["error: ", "Error: ", "Warning: "].into_iter().find_map(|p| Some(line.split_once(p)?.1)) {
            self.errors.push(e.to_owned());
        } else if let Some(m) = STEP.captures(line) {
            let number = |i: usize| m.get(i).and_then(|n| n.as_str().parse::<usize>().ok());
            let (n, of) = (number(1).unwrap_or(1).max(1), number(2).unwrap_or(1));
            self.parts.resize(of.max(n), 1.0);
            self.at = (n - 1, number(3).unwrap_or(0) as f64);
        } else if self.at.1 == 0.0 {
            // ` 1.  org.gnome.Mines  stable  i  flathub  < 714.0 kB`
            let words: Vec<&str> = line.split_whitespace().collect();
            let numbered = |w: &str| w.strip_suffix('.').is_some_and(|n| n.parse::<usize>() == Ok(self.parts.len() + 1));
            if words.len() > 3 && numbered(words[0]) {
                let takes = bytes(words[words.len() - 2], words[words.len() - 1]) as f64;
                // Only the languages in use are downloaded, but it announces all of them.
                let part = if words[1].ends_with(".Locale") { 0.05 } else { 1.0 };
                self.parts.push((takes * part).max(1.0));
            }
        }
    }

    fn percent(&self) -> f64 {
        let before: f64 = self.parts.iter().take(self.at.0).sum();
        let now = self.parts.get(self.at.0).copied().unwrap_or(0.0) * self.at.1 / 100.0;
        (before + now) * 100.0 / self.parts.iter().sum::<f64>().max(1.0)
    }
}

/// The languages of the user, for the texts of the programs. English always comes.
fn languages() {
    let known = ask(15, &["config", "--user", "--get", "extra-languages"]).unwrap_or_default();
    if let Some(all) = more_languages(&known, &language()) {
        // Without this the programs work, in English.
        let _ = ask(15, &["config", "--user", "--set", "extra-languages", &all]);
    }
}

/// `known` with the language of `locale`, if it lacks it.
fn more_languages(known: &str, locale: &str) -> Option<String> {
    let known = known.trim();
    let ours = locale.split(['.', '@', '_']).next().filter(|l| matches!(l.len(), 2 | 3) && *l != "en")?;
    // `*unset*` is how it says that there are none.
    let mut all: Vec<&str> = known.split(';').filter(|l| !l.is_empty() && !l.contains('*')).collect();
    if all.contains(&ours) {
        return None;
    }
    all.push(ours);
    Some(all.join(";"))
}

struct Work {
    events: fs::File,
    said: f64,
}

impl Work {
    fn say(&mut self, v: &Value) {
        // Without anyone reading, the work goes on.
        let _ = writeln!(self.events, "{v}");
    }

    fn flatpak(&mut self, args: &[&str]) -> Result<(), Failure> {
        let (ours, theirs) = super::root::terminal()?;
        let copy = |t: &std::os::fd::OwnedFd| t.try_clone().map(Stdio::from).map_err(|e| e.to_string());
        let mut c = Command::new("flatpak");
        // To understand it. It also takes from here the languages that it downloads, so ours is asked for in `languages`.
        c.args(args).env_remove("LC_ALL").env("LANGUAGE", "en").env("TERM", "xterm");
        c.stdin(copy(&theirs)?).stdout(copy(&theirs)?).stderr(copy(&theirs)?);
        let mut child = c.spawn().map_err(|e| format!("flatpak: {e}"))?;
        drop((c, theirs));
        let mut from = fs::File::from(ours);
        let mut reading = Reading::default();
        let mut buffer = [0; 8192];
        loop {
            if cancel_file().exists() {
                signal(child.id() as i32, libc::SIGTERM);
                let _ = child.wait();
                return Err(Failure("cancelled", "cancelado".into()));
            }
            let mut p = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: a single valid entry.
            if unsafe { libc::poll(&mut p, 1, 200) } <= 0 {
                continue;
            }
            // It fails when nobody else has the terminal open.
            let Ok(n @ 1..) = from.read(&mut buffer) else { break };
            reading.feed(&buffer[..n]);
            let percent = 1.0 + 0.97 * reading.percent();
            if !reading.parts.is_empty() && percent >= self.said + 0.5 {
                self.said = percent;
                self.say(
                    &json!({ "percent": (percent * 10.0).round() / 10.0, "n": reading.at.0 + 1, "of": reading.parts.len() }),
                );
            }
        }
        reading.feed(b"\n");
        let status = child.wait().map_err(|e| e.to_string())?;
        if status.success() {
            return Ok(());
        }
        let (skipped, errors): (Vec<_>, Vec<_>) = reading.errors.into_iter().partition(|e| e.starts_with(SKIPPED));
        // Without connection, an update only says this of everything that is installed.
        if !skipped.is_empty() && errors.iter().all(|e| e.starts_with("There were one or more errors")) {
            return Err(Failure("network", net_error()));
        }
        let text = errors.join("\n");
        Err(if text.is_empty() { Failure("flatpak", format!("flatpak: {status}")) } else { text.into() })
    }

    fn stage(&mut self, name: &str, cancellable: bool) {
        self.say(&json!({ "stage": name, "cancellable": cancellable }));
    }

    fn act(&mut self, kind: &str, ids: &[String]) -> Result<(), Failure> {
        languages();
        let place = |id: &String| installed().iter().any(|p| p.id == *id && p.system);
        match kind {
            "install" => {
                self.stage("resolve", true);
                add_repository()?;
                self.stage("flathub", true);
                let refs: Vec<String> = ids.iter().map(|i| format!("app/{i}//stable")).collect();
                let refs: Vec<&str> = refs.iter().map(String::as_str).collect();
                self.flatpak(&[&["install", "--user", "-y", REPO], &refs[..]].concat())?;
                self.stage("finish", false);
                for t in THEMES.iter().filter(|t| !folder().join("runtime").join(t).exists()) {
                    // Without them it works the same.
                    let _ = ask(120, &["install", "--user", "-y", "--noninteractive", REPO, &format!("runtime/{t}//3.22")]);
                }
            }
            "remove" => {
                self.stage("remove", false);
                for id in ids {
                    let place = if place(id) { "--system" } else { "--user" };
                    self.flatpak(&["uninstall", place, "-y", &format!("app/{id}")])?;
                }
            }
            "update" => {
                self.stage("flathub", true);
                self.flatpak(&["update", "--user", "-y"])?;
                if installed().iter().any(|p| p.system) {
                    self.flatpak(&["update", "--system", "-y"])?;
                }
            }
            _ => return Err(format!("operación desconocida: {kind}").into()),
        }
        Ok(())
    }
}

/// What the service runs.
pub fn work(kind: &str, ids: &[String]) -> Res<i32> {
    let _turn = lock("flathub").ok_or("ya hay otra operación en marcha")?;
    let path = events_file();
    let events = fs::OpenOptions::new().append(true).open(&path).map_err(|e| fail(&path, e))?;
    let mut w = Work { events, said: 0.0 };
    let done = w.act(kind, ids);
    if done.is_err() {
        w.stage("cancelling", false);
    }
    // What was shared and nobody uses any more, also what had arrived when it was stopped.
    let _ = ask(300, &["uninstall", "--user", "-y", "--noninteractive", "--unused"]);
    // Also after ending well: an earlier one may have been cut, as when the power goes out.
    let repo = folder().join("repo");
    leftovers(&repo.join("tmp"));
    if unused_refs(&repo.join("refs/remotes").join(REPO), &repo.join("refs/heads/deploy")) || done.is_err() {
        // What had arrived of a part that did not finish. Flatpak would keep it until something else is removed.
        quiet_for(Duration::from_secs(300), "ostree", &["prune", "--refs-only", "--repo", &repo.to_string_lossy()]);
    }
    let _ = fs::remove_file(cancel_file());
    w.say(&match &done {
        Ok(()) => json!({ "done": true, "copy": "", "pacnew": [], "reboot": [] }),
        Err(Failure(code, text)) => json!({ "error": text, "code": code, "copy": "" }),
    });
    Ok(i32::from(done.is_err()))
}

/// Halves of downloads, that flatpak keeps for a day.
fn leftovers(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // In use by another flatpak.
        let free = |f: PathBuf| fs::File::open(f).map_or(true, |f| f.try_lock().is_ok());
        if name.starts_with("staging-") && !name.ends_with("-lock") && free(dir.join(format!("{name}-lock"))) {
            let _ = fs::remove_dir_all(e.path());
            let _ = fs::remove_file(dir.join(format!("{name}-lock")));
        }
    }
}

/// What was downloaded whole but did not get to be installed. For flatpak it is in use, and it would never delete it.
fn unused_refs(from: &Path, installed: &Path) -> bool {
    let mut some = false;
    for e in fs::read_dir(from).into_iter().flatten().flatten() {
        let (path, same) = (e.path(), installed.join(e.file_name()));
        if path.is_dir() {
            some |= unused_refs(&path, &same);
        } else if !same.exists() {
            some |= fs::remove_file(path).is_ok();
        }
    }
    some
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_updates() {
        let list = "org.a.B\tB\t2\t1,4\u{a0}MB\tapp/org.a.B/x86_64/stable\tnew\norg.a.C\t\t\t1 kB\truntime/org.a.C/x86_64/1\tnew\n\
                    org.a.D\tD\t2\t1 kB\tapp/org.a.D/x86_64/stable\tnew";
        let have = "org.a.B/x86_64/stable\told\norg.a.C/x86_64/1\tnew";
        let left = pending(list, have, &["org.a.B"]);
        assert!(left.len() == 1 && left[0].id == "org.a.B" && left[0].program && left[0].download == 1_400_000);
        assert!(pending("", have, &[]).is_empty());
    }

    #[test]
    fn languages_of_the_texts() {
        assert_eq!(more_languages("*unset*\n", "es_PE.UTF-8").as_deref(), Some("es"));
        assert_eq!(more_languages("fr;de\n", "es_ES").as_deref(), Some("fr;de;es"));
        for (known, locale) in [("es", "es_PE.UTF-8"), ("*unset*", "en_US.UTF-8"), ("*unset*", "C.UTF-8"), ("", "")] {
            assert_eq!(more_languages(known, locale), None, "{known} {locale}");
        }
    }

    #[test]
    fn names() {
        assert!(valid("org.gnome.Mines") && valid("io.github.a_b.C-1"));
        for bad in ["vlc", "a.b", "--user.a.b", "a..b", "org.x.y/z", "org.x.y z", ""] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn progress_of_flatpak() {
        let mut r = Reading::default();
        r.feed("\x1b[1m        ID   Branch  Op  Remote  Download\x1b[22m\r\n".as_bytes());
        r.feed(" 1.  \t org.x.Platform.Locale  50  i  flathub  < 400,0\u{a0}MB\r\n 2.  org.x.Platform  50  i".as_bytes());
        r.feed("  flathub  < 60.0\u{a0}MB\r\n 3.  org.x.Foto  stable  i  flathub  < 20.0\u{a0}MB\r\n".as_bytes());
        assert_eq!(r.parts, [2e7, 6e7, 2e7]);
        r.feed("\x1b[?25l\x1b[6n\rInstalling 1/3… \x1b[2m██\x1b[22m  50%  7.0 MB/s\x1b]9;4;1;50\x1b\\\x1b[6n\r".as_bytes());
        assert_eq!(r.percent().round(), 10.0);
        r.feed(
            "Installing 3/3…   0%\rInstalling 3/3… 100%\rInstalling 3/3… 100%\x1b[6n\x1b[31m\x1b[1merror: \x1b[22m\x1b[0mCould not resolve hostname\n"
                .as_bytes(),
        );
        assert_eq!((r.percent().round(), classify(&r.errors[0])), (100.0, "network"));
        assert_eq!(classify("min-free-space-size 500MB would be exceeded"), "space");
        assert_eq!(classify("Delta requires 1.1 GB free space, but only 688.9 MB available"), "space");
    }

    #[test]
    fn wide_permissions() {
        let of = |t: &str| access(t).into_iter().map(|(c, w)| format!("{c}{}", w.join(","))).collect::<Vec<_>>().join(" ");
        assert_eq!(of("[Context]\nshared=network;\nsockets=x11;wayland;fallback-x11;\nfilesystems=xdg-run/pipewire-0:ro;"), "");
        assert_eq!(
            of("[Context]\nfilesystems=home:ro;xdg-music;host;!host-etc;\ndevices=dri;all;\nsockets=x11;"),
            "files devices x11"
        );
        assert_eq!(of("[Context]\nfilesystems=xdg-music:ro;~/Games;xdg-config/kdeglobals:ro;"), "foldersxdg-music,~/Games");
        assert_eq!(of("[Context]\nfilesystems=home:ro;\n[Session Bus Policy]\norg.freedesktop.Flatpak=talk"), "escape home-read");
        assert_eq!(of("[Environment]\nfilesystems=host"), "");
    }

    #[test]
    fn halves() {
        let dir = std::env::temp_dir().join(format!("liminal-flathub-{}", std::process::id()));
        let (from, to) = (dir.join("remotes"), dir.join("deploy"));
        for f in [from.join("app/a.b.C/x86_64/stable"), from.join("runtime/a.b.D/x86_64/1"), to.join("app/a.b.C/x86_64/stable")] {
            write(&f, "").unwrap();
        }
        unused_refs(&from, &to);
        assert!(from.join("app/a.b.C/x86_64/stable").exists() && !from.join("runtime/a.b.D/x86_64/1").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sizes() {
        assert_eq!(outside("[Application]\nsize=9\n[Extra Data]\nname=a\nsize=5\nsize=6\n[Build]\nsize=1"), 11);
        assert_eq!((size("< 1.5\u{a0}MB"), size("692,7 kB"), size("0 bytes"), size("")), (1_500_000, 692_700, 0, 0));
        assert_eq!(field(" Download Size: 9,8 MB\n   Runtime: a/b/c", "Runtime"), "a/b/c");
    }
}
