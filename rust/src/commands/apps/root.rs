//! The part with permissions. `liminal-admin` checks what it is given and starts `root-work` as a service of the system:
//! closing the window, or the whole session, does not cut a transaction halfway. The service writes what happens in
//! `events`, a JSON object per line, and reads answers from `control`, which only the user who asked for it can write to.
use super::{RUN, STATE, copies, copies::Disk, kernel, pacman, secure};
use crate::{accounts, cli::Args, util::*};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{
            fs::{OpenOptionsExt, PermissionsExt},
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};

const UNIT: &str = "liminal-apps.service";
const LOG: &str = "/var/log/liminal-apps.log";
const CACHE: &str = "/var/cache/pacman/pkg";
const LCK: &str = "/var/lib/pacman/db.lck";
/// Without them the computer does not start, or there is no way of coming back.
const VITAL: [&str; 17] = [
    // pacman.conf reads its list of servers: without it, pacman does nothing at all.
    "liminal-keyring",
    "base",
    "linux",
    "linux-firmware",
    "systemd",
    "pacman",
    "glibc",
    "sudo",
    "polkit",
    "mkinitcpio",
    "btrfs-progs",
    "networkmanager",
    "sddm",
    "hyprland",
    "quickshell",
    "liminal",
    "liminal-os",
];
/// Left free after a transaction.
const SPARE: u64 = 512 << 20;

pub fn vital(name: &str) -> bool {
    VITAL.contains(&name) || kernel::running().is_some_and(|k| k == name)
}

pub fn events_file() -> PathBuf {
    Path::new(RUN).join("events")
}

pub fn control_file() -> PathBuf {
    Path::new(RUN).join("control")
}

/// Whoever can open a file can lock it, and the list of copies would never be made again.
pub(super) fn private_lock(path: &Path) -> std::io::Result<fs::File> {
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path)?;
    f.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(f)
}

/// It exists while turning the computer off would leave the system half changed.
fn firm_file() -> PathBuf {
    Path::new(RUN).join("firm")
}

pub fn delicate() -> bool {
    firm_file().exists() && busy()
}

pub fn busy() -> bool {
    let state = output("systemctl", &["show", "--property=ActiveState", "--value", UNIT]).unwrap_or_default();
    ["active", "activating", "deactivating", "reloading"].contains(&state.as_str())
}

pub fn is_root() -> bool {
    // SAFETY: it has no conditions.
    unsafe { libc::geteuid() == 0 }
}

/// Keeps the list of copies up to date. Runs when the computer starts and after each operation.
pub fn refresh() -> Res<i32> {
    if !is_root() {
        return Err("hacen falta permisos de administrador".into());
    }
    let run = Path::new(RUN);
    fs::create_dir_all(run).map_err(|e| fail(run, e))?;
    secure::start();
    kernel::sweep_lent();
    // Those of accounts deleted by hand.
    for f in accounts::orphans(Path::new(accounts::LOGIN), accounts::exists) {
        let _ = fs::remove_dir_all(f);
    }
    if copies::place().is_err() {
        copies::sweep_hibernation();
        write(&run.join("copies.json"), r#"{"copies":[],"limit":0}"#)?;
        return Ok(0);
    }
    Disk::open()?.refresh()?;
    Ok(0)
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Relaxed);
}

/// Why something did not work: a code that the window translates, and the detail.
#[derive(Debug)]
struct Failure {
    code: &'static str,
    text: String,
}

impl From<String> for Failure {
    fn from(text: String) -> Self {
        Failure { code: "other", text }
    }
}

/// For a window: a conflict can name thousands of files, which are all in the log.
fn few(lines: &[&str]) -> String {
    const MOST: usize = 30;
    let mut text = lines[..lines.len().min(MOST)].join("\n");
    if lines.len() > MOST {
        text += &format!("\n… (+{})", lines.len() - MOST);
    }
    text
}

fn failure<T>(code: &'static str, text: impl Into<String>) -> Result<T, Failure> {
    Err(Failure { code, text: text.into() })
}

#[derive(Debug, PartialEq, Clone)]
enum Question {
    Proceed,
    Conflict {
        new: String,
        old: String,
    },
    Replace {
        old: String,
        new: String,
    },
    Provider {
        of: String,
        options: Vec<String>,
        default: usize,
    },
    Key {
        text: String,
    },
    Corrupt {
        file: String,
    },
    Ignored,
    /// Anything else gets the answer that pacman proposes.
    Other {
        yes: bool,
    },
}

/// `before`: the lines written before the prompt, which has no end of line.
fn question(before: &[String], prompt: &str) -> Option<Question> {
    let prompt = prompt.trim_end();
    if let Some(n) = prompt.strip_prefix("Enter a number (default=").and_then(|r| r.strip_suffix("):")) {
        let head = before.iter().rposition(|l| l.contains("providers available for"))?;
        let of = before[head].split("available for ").nth(1)?.trim_end_matches(':').to_owned();
        let mut options = vec![];
        for l in before[head + 1..].iter().filter(|l| !l.starts_with("::")) {
            // `   1) jack2  2) pipewire-jack`
            options.extend(l.split_whitespace().filter(|w| !w.ends_with(')')).map(str::to_owned));
        }
        return Some(Question::Provider { of, options, default: n.parse::<usize>().ok()?.saturating_sub(1) });
    }
    let yes = prompt.ends_with("[Y/n]");
    if !yes && !prompt.ends_with("[y/N]") {
        return None;
    }
    let text = prompt[..prompt.len() - 5].trim().trim_start_matches(":: ");
    let first = |s: &str| s.split_whitespace().next().unwrap_or_default().to_owned();
    if text.starts_with("Proceed with") || text.starts_with("Do you want to remove these packages") {
        return Some(Question::Proceed);
    }
    if let Some((left, right)) = text.split_once(" are in conflict") {
        let old = right.rsplit_once("Remove ")?.1.trim_end_matches('?').to_owned();
        return Some(Question::Conflict { new: first(left), old });
    }
    if let Some(rest) = text.strip_prefix("Replace ") {
        let (old, new) = rest.split_once(" with ")?;
        return Some(Question::Replace { old: old.into(), new: new.trim_end_matches('?').into() });
    }
    if let Some(rest) = text.strip_prefix("Import PGP key ") {
        return Some(Question::Key { text: rest.trim_end_matches('?').into() });
    }
    if text.contains("Do you want to delete it") {
        let line = before.iter().rev().find(|l| l.contains("is corrupted")).cloned().unwrap_or_default();
        return Some(Question::Corrupt { file: line });
    }
    if text.contains("is in IgnorePkg") {
        return Some(Question::Ignored);
    }
    Some(Question::Other { yes })
}

/// The reason, from the errors of pacman in English.
fn classify(errors: &str) -> &'static str {
    let has = |all: &[&str]| all.iter().any(|t| errors.contains(t));
    if has(&["unable to lock database"]) {
        "busy"
    } else if has(&["not enough free disk space", "No space left", "too full"]) {
        "space"
    } else if has(&["exists in filesystem"]) {
        "files"
    } else if has(&["unresolvable package conflicts"]) {
        "conflict"
    } else if has(&["breaks dependency", "could not satisfy dependencies"]) {
        "dependencies"
    } else if has(&["target not found"]) {
        "missing"
    } else if has(&["Could not resolve", "Failed to connect", "Couldn't connect", "timed out", "Timeout", "Operation too slow"]) {
        "network"
    } else if has(&["error: 404"]) {
        "stale"
    } else if has(&["PGP signature", "unknown trust", "required key missing", "keyring", "corrupted package"]) {
        "signature"
    } else if has(&["failed retrieving", "failed to synchronize", "failed to retrieve"]) {
        "network"
    } else {
        "pacman"
    }
}

#[derive(Default)]
struct Ran {
    /// Ended by itself, and well.
    ok: bool,
    killed: bool,
    /// It got to the point of asking for the final confirmation.
    reached: bool,
    /// Lines with `installing`, `upgrading`, `removing`…
    touched: usize,
    lines: Vec<String>,
    errors: String,
    key: Option<String>,
}

impl Ran {
    fn failure(&self) -> Failure {
        // The answers are echoed among the errors.
        let text: Vec<&str> = self.errors.lines().filter(|l| !["y", "n"].contains(&l.trim())).collect();
        Failure {
            code: classify(&self.errors),
            text: match few(&text).trim() {
                "" => "pacman ha terminado de golpe".into(),
                t => t.to_owned(),
            },
        }
    }

    /// `Total Download Size:   12.26 MiB`
    fn total(&self, what: &str) -> u64 {
        self.lines.iter().find_map(|l| l.strip_prefix(what)?.strip_prefix(':')).map_or(0, pacman::bytes)
    }
}

/// What to do with the final confirmation, and what is told meanwhile.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Resolve,
    Download,
    /// With the number of packages. From here on nothing stops it.
    Commit(usize),
}

struct Work {
    events: fs::File,
    control: Option<fs::File>,
    typed: String,
    questions: u32,
    /// So that the same thing is only asked once, although pacman runs three times.
    answers: HashMap<String, usize>,
    firm: bool,
    cancelled: bool,
    /// What has happened with our own repository: `away`, `refused` or nothing.
    ours: &'static str,
    /// Some of what is being downloaded is ours, and the rest can go on without it.
    spare: bool,
    percent: i64,
}

const ACTIONS: [&str; 5] = ["installing ", "upgrading ", "reinstalling ", "downgrading ", "removing "];

impl Work {
    fn say(&mut self, v: Value) {
        let _ = self.events.write_all(format!("{v}\n").as_bytes());
        note(&v.to_string());
    }

    /// From here on nothing stops it: neither the user, nor turning the computer off or sending it to sleep.
    fn hold(&mut self) {
        self.firm = true;
        let _ = fs::write(firm_file(), "");
        awake("shutdown:sleep:handle-lid-switch");
    }

    fn stage(&mut self, name: &str) {
        self.say(json!({ "stage": name, "cancellable": !self.firm }));
    }

    fn progress(&mut self, percent: f64, more: Value) {
        let p = (percent.clamp(0.0, 100.0) * 10.0) as i64;
        if p <= self.percent {
            return;
        }
        self.percent = p;
        let mut v = json!({ "percent": p as f64 / 10.0 });
        if let (Some(v), Some(more)) = (v.as_object_mut(), more.as_object()) {
            v.extend(more.clone());
        }
        let _ = self.events.write_all(format!("{v}\n").as_bytes());
    }

    /// Reads what the user has sent. Returns the answer to the current question.
    fn listen(&mut self) -> Option<usize> {
        let mut buffer = [0; 256];
        while let Some(Ok(n @ 1..)) = self.control.as_mut().map(|c| c.read(&mut buffer)) {
            self.typed += &String::from_utf8_lossy(&buffer[..n]);
            // No order is this long, and this runs as root: it must neither fill the memory nor stay here.
            if self.typed.len() > 4096 {
                self.typed.clear();
                break;
            }
        }
        if STOP.load(Relaxed) {
            self.cancelled |= !self.firm;
        }
        let mut answer = None;
        while let Some((line, rest)) = self.typed.split_once('\n') {
            let words: Vec<&str> = line.split(' ').collect();
            match words[..] {
                ["cancel"] if self.firm => {}
                ["cancel"] => self.cancelled = true,
                ["answer", id, n] if id.parse() == Ok(self.questions) => answer = n.parse().ok(),
                _ => {}
            }
            self.typed = rest.to_owned();
        }
        answer
    }

    fn check(&mut self) -> Result<(), Failure> {
        self.listen();
        if self.cancelled { failure("cancelled", "cancelado") } else { Ok(()) }
    }

    fn ask(&mut self, key: String, mut v: Value, count: usize) -> Option<usize> {
        if let Some(n) = self.answers.get(&key) {
            return Some(*n);
        }
        self.questions += 1;
        v["id"] = self.questions.into();
        self.say(json!({ "question": v }));
        loop {
            match self.listen() {
                Some(n) if n < count => {
                    self.say(json!({ "answered": self.questions }));
                    self.answers.insert(key, n);
                    return Some(n);
                }
                _ if self.cancelled => return None,
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    /// What is written to pacman, or None to stop.
    fn reply(&mut self, q: &Question, phase: Phase, ran: &mut Ran) -> Option<String> {
        let yes = |b: bool| Some(if b { "y" } else { "n" }.to_owned());
        match q {
            Question::Proceed => {
                ran.reached = true;
                yes(phase != Phase::Resolve)
            }
            // The distribution renames packages this way; saying no only delays it.
            Question::Replace { old, new } => {
                self.say(json!({ "replaced": { "old": old, "new": new } }));
                yes(true)
            }
            Question::Conflict { new, old } => {
                // name-version-release
                let new = new.rsplitn(3, '-').nth(2).unwrap_or(new);
                let v = json!({ "kind": "conflict", "new": new, "old": old, "default": 1 });
                self.agree(format!("conflict {old}"), v)
            }
            Question::Provider { of, options, default } => {
                let v = json!({ "kind": "provider", "of": of, "options": options, "default": default });
                self.ask(format!("provider {of}"), v, options.len().max(1)).map(|n| (n + 1).to_string())
            }
            Question::Key { text } => {
                // First, the keys that the distribution itself brings.
                if !self.answers.contains_key("keyring") {
                    ran.key = Some(text.clone());
                    return yes(false);
                }
                // Ours always come with a key that is already here: another one is not offered.
                if self.spare {
                    return yes(false);
                }
                let v = json!({ "kind": "key", "key": text, "default": 1 });
                self.agree(format!("key {text}"), v)
            }
            Question::Corrupt { file } => {
                note(file);
                yes(ran.key.is_none())
            }
            Question::Ignored => yes(true),
            Question::Other { yes: default } => yes(*default),
        }
    }

    /// Whoever says no has not found an error: it is as good as cancelling.
    fn agree(&mut self, key: String, question: Value) -> Option<String> {
        let yes = self.ask(key, question, 2)? == 0;
        self.cancelled |= !yes && !self.firm;
        Some(if yes { "y" } else { "n" }.into())
    }

    fn pacman(&mut self, db: &Path, args: &[&str], packages: &[String], phase: Phase) -> Result<Ran, Failure> {
        let mut c = Command::new("pacman");
        c.args(["--color", "never", "--noprogressbar"]);
        let own = db != Path::new(pacman::SYSTEM);
        let mut conf = if own { db.join("pacman.conf") } else { "/etc/pacman.conf".into() };
        // Not when asking for the lists, which is when it may come back.
        let text = fs::read_to_string(&conf).unwrap_or_default();
        if let Some(rest) = pacman::without_ours(&text, db, !self.ours.is_empty()).filter(|_| args != ["-Sy"]) {
            conf = Path::new(STATE).join("db/without-ours.conf");
            write(&conf, rest)?;
        }
        if own {
            c.arg("--dbpath").arg(db);
        }
        c.arg("--config").arg(conf);
        c.args(args);
        if !packages.is_empty() {
            c.arg("--").args(packages);
        }
        note(&format!("$ {c:?}"));
        // Through a terminal of its own, because with a pipe it writes the list of a question after asking it.
        let (master, slave) = terminal()?;
        c.env("LC_ALL", "C").env("TERM", "dumb").stdin(Stdio::piped()).stdout(slave).stderr(Stdio::piped()).process_group(0);
        // SAFETY: only calls signal(2), which can be used after a fork. We ignore SIGPIPE; pacman and its hooks expect the usual.
        unsafe {
            c.pre_exec(|| {
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                Ok(())
            })
        };
        let mut child = c.spawn().map_err(|e| format!("pacman: {e}"))?;
        // The copies of our end of the terminal that `c` holds would keep it open.
        drop(c);
        let mut input = child.stdin.take();
        let mut streams = [Some(fs::File::from(master)), child.stderr.take().map(|e| fs::File::from(OwnedFd::from(e)))];
        let mut pending = [String::new(), String::new()];
        let mut ran = Ran::default();
        let mut stopping: Option<Instant> = None;
        let before = size(Path::new(CACHE));
        let mut last = Instant::now();
        let mut total = 0;
        while streams.iter().any(Option::is_some) {
            let fd = |s: &Option<fs::File>| libc::pollfd {
                fd: s.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: libc::POLLIN,
                revents: 0,
            };
            let mut fds = [fd(&streams[0]), fd(&streams[1])];
            // SAFETY: `fds` is a valid array of that length while the call lasts.
            unsafe { libc::poll(fds.as_mut_ptr(), 2, 200) };
            for i in 0..2 {
                if fds[i].revents == 0 {
                    continue;
                }
                let mut buffer = [0; 8192];
                let n = streams[i].as_mut().map_or(Ok(0), |s| s.read(&mut buffer)).unwrap_or(0);
                if n == 0 {
                    streams[i] = None;
                }
                pending[i] += &String::from_utf8_lossy(&buffer[..n]);
                while let Some((line, rest)) = pending[i].split_once('\n') {
                    let line = line.trim_end_matches('\r').to_owned();
                    pending[i] = rest.to_owned();
                    note(&line);
                    if i == 1 && !line.trim().is_empty() {
                        ran.errors += &line;
                        ran.errors.push('\n');
                    }
                    if let Phase::Commit(of) = phase {
                        self.commit_line(&line, of, &mut ran);
                    }
                    if total == 0 {
                        total = line.strip_prefix("Total Download Size:").map_or(0, pacman::bytes);
                    }
                    ran.lines.push(line);
                }
            }
            // Its questions go through the error output, but the list of options goes through the normal one.
            if fds[0].revents == 0
                && let Some(q) = question(&ran.lines, &pending[1])
            {
                note(&pending[1]);
                pending[1].clear();
                match self.reply(&q, phase, &mut ran) {
                    Some(text) => {
                        note(&text);
                        let _ = input.as_mut().map(|i| i.write_all(format!("{text}\n").as_bytes()));
                    }
                    None => self.cancelled = true,
                }
            }
            self.listen();
            if self.cancelled && !self.firm {
                let since = *stopping.get_or_insert_with(|| {
                    signal(-(child.id() as i32), libc::SIGINT);
                    Instant::now()
                });
                if since.elapsed() > Duration::from_secs(5) {
                    signal(-(child.id() as i32), libc::SIGKILL);
                }
            }
            if phase == Phase::Download && total > 0 && last.elapsed() > Duration::from_millis(250) {
                last = Instant::now();
                let done = size(Path::new(CACHE)).saturating_sub(before).min(total);
                self.progress(2.0 + 58.0 * done as f64 / total as f64, json!({ "done": done, "total": total }));
            }
            // A service started by a package may keep the outputs open.
            if let Ok(Some(_)) = child.try_wait()
                && fds.iter().all(|f| f.revents == 0)
            {
                break;
            }
        }
        // Closing it before would be a «yes» to anything it asks.
        let status = child.wait().map_err(|e| format!("pacman: {e}"))?;
        drop(input);
        (ran.ok, ran.killed) = (status.success(), status.signal().is_some());
        if self.cancelled && !self.firm {
            return failure("cancelled", "cancelado");
        }
        Ok(ran)
    }

    fn commit_line(&mut self, line: &str, of: usize, ran: &mut Ran) {
        // `(3/40) installing steam...`, or without the count.
        let text = line.split_once(") ").filter(|_| line.starts_with('(')).map_or(line, |l| l.1);
        let hook = line.split_once('/').and_then(|(n, _)| n.strip_prefix('(')?.trim().parse::<f64>().ok());
        if let Some(name) = ACTIONS.iter().find_map(|a| text.strip_prefix(a)).and_then(|n| n.strip_suffix("...")) {
            ran.touched += 1;
            let part = ran.touched as f64 / of.max(ran.touched) as f64;
            self.progress(64.0 + 26.0 * part, json!({ "package": name, "n": ran.touched, "of": of.max(ran.touched) }));
        } else if ran.lines.iter().any(|l| l.contains("Running post-transaction hooks"))
            && let Some(n) = hook
        {
            let of = line.split(['/', ')']).nth(1).and_then(|n| n.trim().parse::<f64>().ok()).unwrap_or(n).max(1.0);
            self.progress(90.0 + 8.0 * n / of, json!({ "package": "", "hook": text }));
        } else if line.contains("warning: ") || line.starts_with("error: ") {
            self.say(json!({ "log": line }));
        }
    }

    /// Waits for any other program that is changing packages, and only removes the mark of one that is no longer there.
    fn wait_for_others(&mut self) -> Result<(), Failure> {
        let mut told = String::new();
        loop {
            // An update can change fwupd itself, or ask for a restart in the middle.
            let firmware = crate::commands::system::firmware::writing();
            if !firmware && !Path::new(LCK).exists() {
                return Ok(());
            }
            match if firmware { Some("fwupd".to_owned()) } else { holder() } {
                Some(who) => {
                    if who != told {
                        self.say(json!({ "stage": "waiting", "who": who, "cancellable": !self.firm }));
                        told = who;
                    }
                    self.check()?;
                    std::thread::sleep(Duration::from_millis(500));
                }
                None => {
                    note("db.lck sin dueño: se retira");
                    fs::remove_file(LCK).map_err(|e| format!("{LCK}: {e}"))?;
                }
            }
        }
    }

    fn transaction(&mut self, kind: &str, packages: &[String], options: &Options) -> Result<Value, Failure> {
        let system = Path::new(pacman::SYSTEM);
        let ours = Path::new(STATE).join("db");
        if copies::elsewhere().is_some() {
            return failure("elsewhere", "el sistema en marcha no es el que arrancará la próxima vez");
        }
        // A cut transaction leaves files that belong to no package.
        let cut = pending();
        let update = options.update || kind == "update" || kind == "repair";
        let mut packages = packages.to_vec();
        let lent = kernel::lent();
        let mut extra: Vec<&str> = vec!["--needed"];
        extra.extend(lent.iter().flat_map(|f| ["--overwrite", f]));
        if kind == "repair" {
            let again = cut.as_ref().map(|c| c["packages"].clone()).unwrap_or_default();
            let known = pacman::repositories(system)?;
            let names = again.as_array().into_iter().flatten().filter_map(Value::as_str);
            self.wait_for_others()?;
            packages = names.filter(|n| pacman::valid(n) && known.contains_key(*n)).map(str::to_owned).collect();
            drop_unwritten(&system.join("local"), &packages)?;
            extra = vec!["--overwrite", "*"];
        }

        self.stage("resolve");
        let list = if kind == "remove" {
            self.plan_removal(&packages)?
        } else {
            self.prepare(system, &ours, update, options.multilib)?;
            self.plan(&ours, if update { "-Su" } else { "-S" }, &extra, &packages)?
        };
        let Some(mut list) = list else {
            // The system is up to date with the new lists: with them, installing something later is not a partial update.
            if update {
                self.wait_for_others()?;
                adopt(&ours, system)?;
            }
            return Ok(json!({ "nothing": true }));
        };
        if kind != "remove" {
            self.stage("download");
            let made = if update { pacman::made_by_us(&system.join("local")) } else { vec![] };
            self.spare = self.ours.is_empty() && list.iter().any(|n| made.contains(n));
            let done = self.download(&ours, if update { "-Suw" } else { "-Sw" }, &extra, &packages);
            if let (Err(f), true) = (&done, std::mem::take(&mut self.spare)) {
                // What fails may be only ours, and the security updates of Arch do not wait for it.
                self.ours = match f.code {
                    "signature" => "refused",
                    "network" | "stale" => "away",
                    _ => return done.map(|()| Value::Null),
                };
                note(&f.text);
                match self.plan(&ours, "-Su", &extra, &packages)? {
                    Some(rest) => list = rest,
                    None => return done.map(|()| Value::Null),
                }
                self.download(&ours, "-Suw", &extra, &packages)?;
            } else {
                done?;
            }
        }
        self.check()?;
        self.wait_for_others()?;

        self.hold();
        self.stage("copy");
        self.progress(61.0, json!({}));
        let _turn = copies::turn()?;
        let reason = if ["repair", "update"].contains(&kind) { "update" } else { kind };
        let asked = if kind == "update" { &list } else { &packages };
        // The one from before the cut is the good one: a copy of a half changed system is of no use.
        let before = cut.as_ref().filter(|_| kind == "repair").and_then(|c| c["copy"].as_str());
        let before = before.filter(|id| Disk::open().is_ok_and(|d| d.list().iter().any(|c| c.id == **id)));
        let copy = match copies::place() {
            // Without that one, the kernel is kept all the same: its hook sees that there is no copy.
            _ if kind == "repair" && cut.is_some() => before.unwrap_or_default().to_owned(),
            Ok(_) if !options.no_copy => match Disk::open().and_then(|d| d.make(reason, asked)) {
                Ok(c) => c.id,
                Err(e) => return failure("copy", e),
            },
            _ => String::new(),
        };
        let mark = Path::new(STATE).join("pending.json");
        // What was not asked for by name: finishing it later names everything, and it would no longer go away with its program.
        let deps = match &cut {
            Some(c) if kind == "repair" => c["deps"].clone(),
            _ => {
                let names = |q: &str| {
                    pacman::ask(system, &[q])
                        .unwrap_or_default()
                        .lines()
                        .map(str::to_owned)
                        .collect::<std::collections::HashSet<_>>()
                };
                let (all, deps) = (names("-Qq"), names("-Qdq"));
                list.iter().filter(|n| deps.contains(*n) || !all.contains(*n) && !packages.contains(n)).cloned().collect()
            }
        };
        let doing = json!({ "kind": kind, "packages": list, "deps": deps, "copy": copy, "update": update });
        write(&mark, doing.to_string())?;
        run_sync();
        if !copy.is_empty() {
            // Nothing has changed yet.
            Disk::open().and_then(|d| d.menu_now()).or_else(|e| {
                let _ = fs::remove_file(&mark);
                failure("copy", e)
            })?;
        }

        self.stage(if kind == "remove" { "remove" } else { "install" });
        let old = if update { Some(adopt(&ours, system)?) } else { None };
        let args: Vec<&str> = match kind {
            "remove" => vec!["-Rs"],
            _ => [&[if update { "-Su" } else { "-S" }], &extra[..]].concat(),
        };
        let ran = loop {
            let ran = self.pacman(system, &args, &packages, Phase::Commit(list.len()))?;
            // Someone was faster than us.
            if !ran.ok && ran.touched == 0 && classify(&ran.errors) == "busy" {
                self.wait_for_others()?;
                continue;
            }
            break ran;
        };
        if !ran.ok {
            if ran.touched == 0 && !ran.killed {
                // Its hook may have prepared the change that has not been made.
                let _ = kernel::end().inspect_err(|e| note(e));
                if let Some(old) = old {
                    old.back(system)?;
                }
                if let Some(c) = cut.as_ref().filter(|_| before.is_some()) {
                    write(&mark, c.to_string())?;
                    return Err(ran.failure());
                }
                let _ = fs::remove_file(&mark);
                if !copy.is_empty() {
                    let _ = Disk::open().and_then(|d| d.remove(&copy));
                }
                // Our hook is the one that has stopped it: something else than the kernel makes its image again.
                if let Some(more) = kernel::lacking(0).filter(|_| ran.errors.contains("hook")) {
                    return failure("boot-space", format!("/boot: {more}"));
                }
                return Err(ran.failure());
            }
            return failure("interrupted", ran.failure().text);
        }
        self.stage("finish");
        if kind == "repair" {
            let deps: Vec<&str> =
                deps.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|n| pacman::valid(n)).collect();
            // It only says why each one is there, and one that is missing is no reason to fail.
            for some in deps.chunks(200) {
                quiet("pacman", &[&["-D", "--asdeps", "--"], some].concat());
            }
        }
        self.finish(&ran, &list, &copy, kind)
    }

    /// Our own copy of the database, where everything that can still be cancelled happens.
    fn prepare(&mut self, system: &Path, ours: &Path, update: bool, multilib: bool) -> Result<(), Failure> {
        let sync = ours.join("sync");
        fs::create_dir_all(&sync).map_err(|e| fail(&sync, e))?;
        if !ours.join("local").exists() {
            let _ = fs::remove_file(ours.join("local"));
            std::os::unix::fs::symlink(system.join("local"), ours.join("local")).map_err(|e| fail(ours, e))?;
        }
        // It is only ours, and there is only one of us.
        let _ = fs::remove_file(ours.join("db.lck"));
        let conf = fs::read_to_string("/etc/pacman.conf").map_err(|e| format!("/etc/pacman.conf: {e}"))?;
        let conf = if multilib { crate::cards::with_multilib(&conf) } else { conf };
        let file = ours.join("pacman.conf");
        write(&file, &conf)?;
        if update {
            self.progress(0.5, json!({}));
            let mut ran = self.pacman(ours, &["-Sy"], &[], Phase::Download)?;
            self.ours = pacman::trouble(&ran.errors, ours).unwrap_or_default();
            if let Some(rest) = crate::cards::without_ours(&conf).filter(|_| !ran.ok && !self.ours.is_empty()) {
                write(&file, rest)?;
                ran = self.pacman(ours, &["-Sy"], &[], Phase::Download)?;
                write(&file, &conf)?;
            }
            if !ran.ok {
                let f = ran.failure();
                return failure(if f.code == "pacman" { "network" } else { f.code }, f.text);
            }
            return Ok(());
        }
        let lists: Vec<PathBuf> = databases(&system.join("sync"));
        if lists.is_empty() {
            return failure("stale", "el sistema no se ha actualizado nunca");
        }
        copy_databases(&system.join("sync"), &sync).map_err(Into::into)
    }

    /// Asks everything that has to be asked and stops before doing anything. None if there is nothing to do.
    fn plan(&mut self, db: &Path, operation: &str, extra: &[&str], packages: &[String]) -> Result<Option<Vec<String>>, Failure> {
        let ran = self.pacman(db, &[&[operation], extra].concat(), packages, Phase::Resolve)?;
        if !ran.reached {
            return if ran.ok { Ok(None) } else { Err(ran.failure()) };
        }
        let (mut names, mut removed) = (vec![], vec![]);
        let shown = ran.lines.iter().skip_while(|l| !l.starts_with("Packages (")).take_while(|l| !l.trim().is_empty());
        let text = shown.map(|l| l.split_once(") ").filter(|_| l.starts_with("Packages (")).map_or(l.as_str(), |p| p.1));
        let words: Vec<String> = text.flat_map(str::split_whitespace).map(str::to_owned).collect();
        for (i, w) in words.iter().enumerate().filter(|(_, w)| *w != "[removal]") {
            let name = w.rsplitn(3, '-').nth(2).unwrap_or(w).to_owned();
            if words.get(i + 1).is_some_and(|n| n == "[removal]") { removed.push(name) } else { names.push(name) }
        }
        let (download, size) = (ran.total("Total Download Size"), ran.total("Total Installed Size"));
        self.say(json!({ "plan": { "download": download, "size": size, "packages": names, "removed": removed } }));
        // With copies, the files that are replaced are still there: what counts is all that is written.
        let old = if copies::place().is_ok() { 0 } else { size.saturating_sub(ran.total("Net Upgrade Size")) };
        let need = download + size.saturating_sub(old) + SPARE;
        let free = copies::free(Path::new("/"));
        if free < need {
            return failure("space", format!("{need} {free}"));
        }
        // The one of the kernel, that nobody else checks.
        let known: Vec<String> = kernel::extras(Path::new("/")).into_iter().map(|e| e.package).collect();
        let other = |n: &&String| {
            let kinds = ["linux-lts", "linux-zen", "linux-hardened", "linux-rt", "linux-rt-lts"];
            kinds.contains(&n.as_str()) && !known.contains(n)
        };
        let added = names.iter().filter(other).count() as u64;
        if (added > 0 || names.iter().any(|n| ["linux", "mkinitcpio", "systemd"].contains(&n.as_str())))
            && let Some(more) = kernel::lacking(added)
        {
            return failure("boot-space", format!("/boot: {more}"));
        }
        Ok(Some(names))
    }

    fn plan_removal(&mut self, packages: &[String]) -> Result<Option<Vec<String>>, Failure> {
        let list = match removal(packages) {
            Ok(l) => l,
            Err(e) => return failure(classify(&e), e),
        };
        if let Some(v) = list.iter().find(|n| vital(n)) {
            return failure("vital", v.clone());
        }
        self.say(json!({ "plan": { "download": 0, "size": 0, "packages": [], "removed": list } }));
        Ok(Some(list))
    }

    fn download(&mut self, db: &Path, operation: &str, extra: &[&str], packages: &[String]) -> Result<(), Failure> {
        let args = [&[operation], extra].concat();
        let mut ran = self.pacman(db, &args, packages, Phase::Download)?;
        if !ran.ok && ran.key.is_some() {
            // The packager is new: the keys come in a package, signed by someone already known.
            self.answers.insert("keyring".into(), 0);
            for file in keyrings() {
                self.wait_for_others()?;
                let file = file.to_string_lossy().into_owned();
                self.pacman(Path::new(pacman::SYSTEM), &["-U", "--needed", &file], &[], Phase::Download)?;
            }
            ran = self.pacman(db, &args, packages, Phase::Download)?;
        }
        // A damaged file has just been deleted: it is downloaded again, once.
        if !ran.ok && ran.errors.contains("invalid or corrupted package") {
            ran = self.pacman(db, &args, packages, Phase::Download)?;
        }
        // A half that is as long as the whole, or longer, cannot be continued, and pacman would stumble over it forever.
        let stuck = ["could not find package in cache", "failed to resume", "annot resume", "error: 416"];
        if !ran.ok && stuck.iter().any(|t| ran.errors.contains(t)) {
            for f in
                fs::read_dir(CACHE).into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "part"))
            {
                let _ = fs::remove_file(f.path());
            }
            ran = self.pacman(db, &args, packages, Phase::Download)?;
        }
        // One server that stops for a moment among hundreds of files: what is already here is not asked for again.
        for _ in 0..2 {
            if ran.ok || self.cancelled || classify(&ran.errors) != "network" {
                break;
            }
            std::thread::sleep(Duration::from_secs(3));
            self.check()?;
            ran = self.pacman(db, &args, packages, Phase::Download)?;
        }
        if ran.ok { Ok(()) } else { Err(ran.failure()) }
    }

    fn finish(&mut self, ran: &Ran, list: &[String], copy: &str, kind: &str) -> Result<Value, Failure> {
        let has = |n: &str| list.iter().any(|p| p == n);
        if Path::new("/boot").join(copies::KERNEL[0]).exists() || has("linux") {
            let whole = kernel::whole();
            if kind == "repair" || !whole {
                note("Se rehace la imagen de arranque");
                // A good one is not touched without another one to start with.
                let ready = kernel::begin().inspect_err(|e| note(e)).is_ok();
                if ready || !whole {
                    let _ = copies::run("mkinitcpio", &["-P"]).inspect_err(|e| note(e));
                    let _ = kernel::end().inspect_err(|e| note(e));
                }
            }
            if !kernel::whole() {
                return failure("boot", "el núcleo de /boot no es el de sus módulos");
            }
        }
        let new = |l: &String| l.split(" installed as ").nth(1).filter(|f| f.ends_with(".pacnew")).map(str::to_owned);
        let pacnew: Vec<String> = ran.lines.iter().filter_map(new).collect();
        let failed = ran.lines.iter().any(|l| l.contains("command failed to execute correctly"));
        // Two versions of each package are enough to go back one by hand.
        for args in [["-rqk2"], ["-ruqk0"]] {
            let _ = copies::run("paccache", &args);
        }
        sweep_downloads();
        let _ = fs::remove_file(Path::new(STATE).join("pending.json"));
        run_sync();
        if !copy.is_empty() {
            let _ = Disk::open().and_then(|d| d.menu_now()).inspect_err(|e| note(e));
        }
        // The last thing: also what has just been written in the menu.
        if let Err(e) = secure::check() {
            return failure("unsigned", e);
        }
        let reboot = reboot(list);
        if !reboot.is_empty() {
            write(&Path::new(RUN).join("reboot"), reboot.join(" "))?;
        }
        run_sync();
        Ok(json!({ "copy": copy, "pacnew": pacnew, "reboot": reboot, "session": has("liminal"), "hooks": failed }))
    }
}

pub struct Options {
    update: bool,
    multilib: bool,
    no_copy: bool,
}

/// `root-work`: the service. Its arguments come from `liminal-admin`, already checked.
pub fn work(a: &Args) -> Res<i32> {
    if !is_root() {
        return Err("hacen falta permisos de administrador".into());
    }
    // SAFETY: the handler only stores in an atomic.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        let handler: extern "C" fn(libc::c_int) = on_signal;
        libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
    }
    let (kind, what) = a.rest.split_first().ok_or("falta la operación")?;
    let on_copy = ["restore", "forget"].contains(&kind.as_str());
    if on_copy && !what.first().is_some_and(|id| copies::valid(id)) || !on_copy && !what.iter().all(|p| pacman::valid(p)) {
        return Err("datos no válidos".into());
    }
    let open = |p: PathBuf, o: &mut fs::OpenOptions| o.open(&p).map_err(|e| fail(&p, e));
    let mut w = Work {
        events: open(events_file(), fs::OpenOptions::new().append(true))?,
        // Also for writing: that way it does not end when whoever writes closes it.
        control: Some(open(
            control_file(),
            fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW),
        )?),
        typed: String::new(),
        questions: 0,
        answers: HashMap::new(),
        firm: false,
        cancelled: false,
        ours: "",
        spare: false,
        percent: -1,
    };
    // Nobody rotates it. This is about a year of updates.
    if fs::metadata(LOG).is_ok_and(|m| m.len() > 4 << 20) {
        let _ = fs::rename(LOG, format!("{LOG}.old"));
    }
    note(&format!("\n== {} {kind} {what:?}", now("%Y-%m-%d %H:%M:%S")));
    let _ = fs::remove_file(firm_file());
    // While it downloads, the user can still turn it off: that only cancels it.
    awake("idle");
    let result = match kind.as_str() {
        "restore" => {
            w.hold();
            w.stage("restore");
            let mut step = |f: f64| w.progress(f * 100.0, json!({}));
            let done = copies::turn().and_then(|_turn| Disk::open()?.restore(&what[0], &mut step));
            done.map(|kept| json!({ "restored": what[0], "kept": kept, "reboot": ["restore"] }))
                .map_err(|text| Failure { code: "restore", text })
        }
        "forget" => {
            let done = copies::turn().and_then(|_turn| {
                let d = Disk::open()?;
                d.remove(&what[0]).and_then(|()| d.publish())
            });
            done.map(|()| json!({})).map_err(Failure::from)
        }
        _ => {
            let options = Options { update: a.flag("--update"), multilib: a.flag("--multilib"), no_copy: a.flag("--no-copy") };
            w.transaction(kind, what, &options)
        }
    };
    let code = match result {
        Ok(mut v) => {
            v["done"] = true.into();
            v["ours"] = w.ours.into();
            w.progress(100.0, json!({}));
            w.say(v);
            0
        }
        Err(f) => {
            let copy = pending().and_then(|p| p["copy"].as_str().map(str::to_owned)).unwrap_or_default();
            w.say(json!({ "error": f.text, "code": f.code, "copy": copy }));
            1
        }
    };
    let _ = fs::remove_file(firm_file());
    quiet("systemctl", &["start", "--no-block", "liminal-copies.service"]);
    Ok(code)
}

/// Until this process ends.
fn awake(what: &str) {
    let (what, tail) = (format!("--what={what}"), format!("--pid={}", std::process::id()));
    let who = ["--mode=block", "--who=Liminal OS", "--why=Installing programs"];
    detach("systemd-inhibit", &[&[&*what], &who[..], &["tail", &tail, "-f", "/dev/null"]].concat());
}

/// What was being done when something cut it.
pub fn pending() -> Option<Value> {
    serde_json::from_slice(&fs::read(Path::new(STATE).join("pending.json")).ok()?).ok()
}

/// What would go away with these packages.
pub fn removal(packages: &[String]) -> Res<Vec<String>> {
    let mut args = vec!["-Rs", "--print", "--print-format", "%n", "--"];
    args.extend(packages.iter().map(String::as_str));
    Ok(pacman::ask(Path::new(pacman::SYSTEM), &args)?.lines().map(str::to_owned).collect())
}

/// Why the computer should be restarted after changing these packages.
pub fn reboot(packages: &[String]) -> Vec<&'static str> {
    let any = |f: &dyn Fn(&str) -> bool| packages.iter().any(|p| f(p));
    let mut v = vec![];
    // Another one that has just been added is not in use.
    let running = kernel::running();
    if any(&|p| p == "linux" || running.as_deref() == Some(p)) {
        v.push("kernel");
    }
    if any(&|p| (p.starts_with("nvidia") && !p.contains("settings")) || p == "mesa") {
        v.push("driver");
    }
    if any(&|p| ["systemd", "glibc", "dbus", "dbus-broker", "linux-firmware", "amd-ucode", "intel-ucode"].contains(&p)) {
        v.push("system");
    }
    v
}

fn note(text: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).mode(0o600).open(LOG) {
        let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        let _ = writeln!(f, "{text}");
    }
}

fn run_sync() {
    let _ = copies::run("sync", &["-f", "/"]);
}

pub fn size(dir: &Path) -> u64 {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    files.map(|f| f.metadata().map_or(0, |m| if m.is_dir() { size(&f.path()) } else { m.len() })).sum()
}

/// Name of the live process that has the lock open.
fn holder() -> Option<String> {
    let all =
        fs::read_dir("/proc").ok()?.flatten().filter(|p| p.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()));
    all.map(|p| p.path()).find_map(|p| {
        let open = fs::read_dir(p.join("fd")).ok()?.flatten().any(|f| fs::read_link(f.path()).is_ok_and(|l| l == Path::new(LCK)));
        open.then(|| fs::read_to_string(p.join("comm")).unwrap_or_default().trim().to_owned())
    })
}

/// Folders where pacman was downloading when something stopped it, and an empty one that it leaves each time. Nobody else
/// removes them.
fn sweep_downloads() {
    if Path::new(LCK).exists() {
        return;
    }
    for f in fs::read_dir(CACHE).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with("download-") && f.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = fs::remove_dir_all(f.path());
        }
    }
}

fn databases(dir: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
    all.filter(|p| p.extension().is_some_and(|e| e == "db" || e == "sig")).collect()
}

fn copy_databases(from: &Path, to: &Path) -> Res {
    fs::create_dir_all(to).map_err(|e| fail(to, e))?;
    for old in databases(to) {
        let _ = fs::remove_file(old);
    }
    for f in databases(from) {
        let Some(name) = f.file_name() else { continue };
        // With its date, that pacman compares with the one of the server.
        let date = fs::metadata(&f).and_then(|m| m.modified());
        let target = to.join(name);
        fs::copy(&f, &target).map_err(|e| fail(&target, e))?;
        if let (Ok(date), Ok(file)) = (date, fs::File::options().write(true).open(&target)) {
            let _ = file.set_modified(date);
        }
    }
    Ok(())
}

/// Packages that were being noted down when it was cut. Pacman cannot do anything with them there, and they are installed again.
fn drop_unwritten(local: &Path, names: &[String]) -> Res {
    for f in fs::read_dir(local).map_err(|e| fail(local, e))?.flatten() {
        let dir = f.path();
        // `files` is empty in the packages that only bring others.
        let whole = fs::metadata(dir.join("desc")).is_ok_and(|m| m.len() > 0) && dir.join("files").is_file();
        let folder = f.file_name().to_string_lossy().into_owned();
        // name-version-release
        let name = folder.rsplitn(3, '-').nth(2).unwrap_or_default();
        if dir.is_dir() && !whole && names.iter().any(|n| n == name) {
            note(&format!("sin terminar de anotar: {}", dir.display()));
            fs::remove_dir_all(&dir).map_err(|e| fail(&dir, e))?;
        }
    }
    Ok(())
}

/// What the system had, to put it back if nothing gets installed.
struct Previous {
    lists: PathBuf,
    conf: String,
}

/// The lists of the repositories reach the system only now, with everything downloaded.
fn adopt(ours: &Path, system: &Path) -> Res<Previous> {
    let lists = ours.join("previous");
    copy_databases(&system.join("sync"), &lists)?;
    let conf = fs::read_to_string("/etc/pacman.conf").map_err(|e| format!("/etc/pacman.conf: {e}"))?;
    copy_databases(&ours.join("sync"), &system.join("sync"))?;
    let new = fs::read_to_string(ours.join("pacman.conf")).map_err(|e| format!("pacman.conf: {e}"))?;
    if new != conf {
        write(Path::new("/etc/pacman.conf"), new)?;
    }
    Ok(Previous { lists, conf })
}

impl Previous {
    fn back(&self, system: &Path) -> Res {
        copy_databases(&self.lists, &system.join("sync"))?;
        write(Path::new("/etc/pacman.conf"), &self.conf)
    }
}

/// The newest downloaded version of the packages with keys.
fn keyrings() -> Vec<PathBuf> {
    let newest = |name: &str| {
        let all = fs::read_dir(CACHE).into_iter().flatten().flatten().map(|f| f.path());
        let ours = |p: &PathBuf| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            n.starts_with(name) && !n.ends_with(".sig") && !n.ends_with(".part")
        };
        all.filter(ours).max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
    };
    ["archlinux-keyring-", "liminal-keyring-"].into_iter().filter_map(newest).collect()
}

/// Our end and the one of the program. So wide that no list is cut in several lines.
pub fn terminal() -> Res<(OwnedFd, OwnedFd)> {
    let (mut a, mut b) = (0, 0);
    let size = libc::winsize { ws_row: 50, ws_col: u16::MAX, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: the pointers are valid, and the descriptors, new and only ours, are checked before owning them.
    unsafe {
        if libc::openpty(&mut a, &mut b, std::ptr::null_mut(), std::ptr::null(), &size) != 0 {
            return Err(format!("openpty: {}", std::io::Error::last_os_error()));
        }
        libc::fcntl(a, libc::F_SETFD, libc::FD_CLOEXEC);
        Ok((OwnedFd::from_raw_fd(a), OwnedFd::from_raw_fd(b)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(before: &str, prompt: &str) -> Option<Question> {
        question(&before.lines().map(str::to_owned).collect::<Vec<_>>(), prompt)
    }

    #[test]
    fn long_errors_fit_in_a_window() {
        assert_eq!(few(&["a", "b"]), "a\nb");
        let many = few(&["x"; 500]);
        assert!(many.lines().count() == 31 && many.ends_with("… (+470)"));
    }

    #[test]
    fn questions_of_pacman() {
        assert_eq!(ask("", ":: Proceed with installation? [Y/n] "), Some(Question::Proceed));
        assert_eq!(ask("", ":: Proceed with inst"), None);
        assert_eq!(
            ask("", ":: jack2-1.9.22-2 and pipewire-jack-1:1.6.12-1 are in conflict (jack). Remove pipewire-jack? [y/N] "),
            Some(Question::Conflict { new: "jack2-1.9.22-2".into(), old: "pipewire-jack".into() })
        );
        assert_eq!(
            ask("", ":: Replace a with extra/b? [Y/n] "),
            Some(Question::Replace { old: "a".into(), new: "extra/b".into() })
        );
        let list = ":: There are 3 providers available for java-runtime:\n:: Repository extra\n   1) jre-openjdk  2) jre17-openjdk\n:: Repository multilib\n   3) otro\n";
        let options = ["jre-openjdk", "jre17-openjdk", "otro"].map(str::to_owned).to_vec();
        assert_eq!(
            ask(list, "\nEnter a number (default=2): ".trim_start()),
            Some(Question::Provider { of: "java-runtime".into(), options, default: 1 })
        );
        assert_eq!(
            ask("", ":: Import PGP key ABC, \"X <x@y>\"? [Y/n] "),
            Some(Question::Key { text: "ABC, \"X <x@y>\"".into() })
        );
        assert_eq!(ask("", "Do something odd? [y/N] "), Some(Question::Other { yes: false }));
    }

    #[test]
    fn reasons() {
        for (text, code) in [
            ("error: failed retrieving file 'x' from y : The requested URL returned error: 404", "stale"),
            ("error: failed retrieving file 'core.db' from y : Could not resolve host: y", "network"),
            ("error: failed to init transaction (unable to lock database)", "busy"),
            ("a: /usr/bin/a exists in filesystem", "files"),
            (":: removing a breaks dependency 'a' required by b", "dependencies"),
            ("error: x: signature from \"y\" is unknown trust", "signature"),
            ("algo", "pacman"),
        ] {
            assert_eq!(classify(text), code, "{text}");
        }
    }

    #[test]
    fn restarting() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(reboot(&names(&["linux", "nvidia-utils", "vlc"])), ["kernel", "driver"]);
        assert!(reboot(&names(&["linux-api-headers", "nvidia-settings", "vlc"])).is_empty());
    }

    #[test]
    fn repository() {
        let on = crate::cards::with_multilib("[core]\nInclude = x\n\n#[multilib]\n#Include = /etc/pacman.d/mirrorlist\n");
        assert!(on.contains("\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n"));
        assert_eq!(crate::cards::with_multilib(&on), on);
    }
}
