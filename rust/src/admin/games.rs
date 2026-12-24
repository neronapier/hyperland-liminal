//! `games …`: the driver of NVIDIA and what is needed to play. The packages are installed by the engine of `liminal apps`;
//! here, what goes around: which ones, how the computer starts with them and the last details. It goes on if the window is
//! closed, and leaves how far it is in [`STATE`], which `liminal system games` reads.
use super::cards;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Seek, Write},
    os::{
        fd::AsRawFd,
        unix::{fs::OpenOptionsExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const DIR: &str = "/run/liminal";
const STATE: &str = "/run/liminal/games.json";
/// Held while it works, with the process number inside.
const LOCK: &str = "/run/liminal/games.lock";
/// The other one is only a sign for the windows: whoever can read it can also hold it.
const TURN: &str = "/run/liminal/games.turn";
const LOG: &str = "/var/log/liminal-games.log";
/// What the engine tells, and where it is answered.
const EVENTS: &str = "/run/liminal/apps/events";
const CONTROL: &str = "/run/liminal/apps/control";
/// What the start image needs to be written again, with room to spare.
const BOOT_ROOM: u64 = 80 << 20;

/// Why it did not end: a word for the interface, which has the text in each language, and the details.
struct Fail(&'static str, String);

impl Fail {
    fn text(&self) -> String {
        let why = match self.0 {
            "offline" => "no hay conexión a internet",
            "space" => "no caben en el disco",
            "boot-space" => "no queda sitio en la partición de arranque",
            "busy" => "hay otro programa instalando o actualizando",
            "repository" => "el controlador está en el repositorio de Liminal OS, que no responde o aún no está publicado",
            "build" => "el controlador no se ha podido preparar para el núcleo de este equipo",
            "card" => "este equipo no tiene ninguna tarjeta que use ese controlador",
            "download" => "no se han podido descargar los programas",
            "cancelled" => "cancelado",
            _ => "no se han podido instalar los programas",
        };
        if self.1.is_empty() { why.into() } else { format!("{why}: {}", self.1) }
    }
}

impl From<String> for Fail {
    fn from(e: String) -> Self {
        Fail("install", e)
    }
}

type Done<T = ()> = Result<T, Fail>;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What the interface shows.
struct Report {
    value: Value,
    last: Option<Instant>,
}

impl Report {
    fn set(&mut self, changes: &[(&str, Value)]) {
        for (k, v) in changes {
            self.value[*k] = v.clone();
        }
        self.last = Some(Instant::now());
        // Not being able to say it is no reason to stop.
        let _ = super::write(STATE, &self.value.to_string());
    }

    fn progress(&mut self, p: f64) {
        if self.last.is_none_or(|l| l.elapsed() > Duration::from_millis(300)) {
            self.set(&[("progress", json!((p.clamp(0.0, 1.0) * 1000.0).round() / 1000.0))]);
        }
    }
}

fn log(text: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(LOG) {
        let _ = writeln!(f, "{}", text.trim_end());
    }
}

/// Runs a program and returns what it prints.
fn quiet(program: &str, args: &[&str]) -> Result<String, String> {
    log(&format!("$ {program} {}", args.join(" ")));
    let mut c = Command::new(program);
    c.args(args).env_clear().env("PATH", "/usr/bin").env("LC_ALL", "C.UTF-8").env("HOME", "/root");
    // The engine lets who asked for it cancel.
    if let Some(who) = std::env::var_os("PKEXEC_UID") {
        c.env("PKEXEC_UID", who);
    }
    let done = c.stdin(Stdio::null()).process_group(0).output().map_err(|e| format!("{program}: {e}"))?;
    let (out, err) = (String::from_utf8_lossy(&done.stdout).into_owned(), String::from_utf8_lossy(&done.stderr).into_owned());
    log(&format!("{out}{err}"));
    if done.status.success() { Ok(out) } else { Err(reason(&err, &out)) }
}

/// The line that says the most: the first error, not the last one, which is usually a summary.
fn reason(err: &str, out: &str) -> String {
    let lines = || err.lines().chain(out.lines()).map(str::trim).filter(|l| !l.is_empty());
    let clean = |l: &str| l.trim_start_matches("error: ").trim_start_matches("==> ERROR: ").to_owned();
    lines().find(|l| l.contains("error: ") || l.contains("ERROR: ")).or_else(|| lines().next_back()).map_or(String::new(), clean)
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let (remove, what) = match args {
        ["install", what @ ("nvidia" | "games")] => (false, *what),
        ["remove", "nvidia"] => (true, "nvidia"),
        _ => return Err("orden no válida".into()),
    };
    fs::create_dir_all(DIR).map_err(|e| format!("{DIR}: {e}"))?;
    let turn = crate::private_lock(TURN).map_err(|e| format!("{TURN}: {e}"))?;
    if turn.try_lock().is_err() {
        return Err(Fail("busy", String::new()).text());
    }
    let mut lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(LOCK);
    let lock = lock.as_mut().map_err(|e| format!("{LOCK}: {e}"))?;
    // SAFETY: flock(2) on an open descriptor.
    unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    // The window may be closed, and the session too: only `liminal apps cancel` stops it.
    for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGPIPE] {
        // SAFETY: ignoring a signal has no conditions.
        unsafe { libc::signal(s, libc::SIG_IGN) };
    }
    let note = lock.set_len(0).and_then(|()| lock.rewind()).and_then(|()| write!(lock, "{}", std::process::id()));
    note.map_err(|e| format!("{LOCK}: {e}"))?;
    let _ = fs::write(LOG, "");
    // The computer must not go to sleep nor be turned off halfway. It ends by itself when we do.
    let tail = format!("--pid={}", std::process::id());
    let awake = Command::new("/usr/bin/systemd-inhibit")
        .args(["--what=shutdown:sleep:idle:handle-lid-switch", "--who=Liminal OS", "--why=Instalando", "tail", &tail, "-f"])
        .arg("/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    let mut report = Report { value: json!({ "id": now(), "what": what, "remove": remove }), last: None };
    report.set(&[("state", json!("running")), ("step", json!("prepare")), ("progress", json!(0)), ("cancellable", json!(false))]);
    let done = work(what, remove, &mut report);
    if let Ok(mut a) = awake {
        let _ = a.kill();
        let _ = a.wait();
    }
    let end = ("ended", json!(now()));
    match &done {
        Ok(()) => report.set(&[("state", json!("done")), ("progress", json!(1)), ("cancellable", json!(false)), end]),
        Err(e) => {
            log(&e.text());
            let state = if e.0 == "cancelled" { "cancelled" } else { "failed" };
            report.set(&[
                ("state", json!(state)),
                ("error", json!(e.0)),
                ("detail", json!(e.1)),
                ("cancellable", json!(false)),
                end,
            ]);
        }
    }
    done.map_err(|e| e.text())
}

fn work(what: &str, remove: bool, report: &mut Report) -> Done {
    let root = Path::new("/");
    let cards = cards::read(Path::new(cards::DEVICES));
    let nvidia = what == "nvidia";
    let wanted = cards::wanted(&cards);
    let old = wanted == Some("nvidia-580");
    if nvidia && !remove {
        if wanted.is_none() {
            return Err(Fail("card", String::new()));
        }
        if old && !cards::own_repository(root) {
            return Err(Fail("repository", String::new()));
        }
    }
    let has = |p: &str| cards::installed(root).iter().any(|i| i == p);
    let driver = || cards::driver(&cards::installed(root)).map(|d| d.0);
    let had = driver();
    // Playing needs a Vulkan driver of 32 bits, so if NVIDIA's goes, the free one has to come.
    let packages = match (nvidia, remove) {
        (true, false) => cards::driver_packages(&cards, &cards::kernels(root)),
        (true, true) if !has("steam") => vec![],
        (true, true) => cards::game_packages(&cards, false),
        (false, _) => cards::game_packages(&cards, had == Some("nvidia")),
    };
    if space(Path::new("/boot")).is_some_and(|free| free < BOOT_ROOM) {
        return Err(Fail("boot-space", String::new()));
    }
    let start = SystemTime::now();
    let mut done = change(&packages, nvidia, remove, &cards, report);
    if nvidia && !remove && old {
        done = match done {
            Err(Fail("missing", _)) => Err(Fail("repository", String::new())),
            Ok(()) if !built() => {
                // It would only be in the way of the free one.
                change(&[], true, true, &cards, report)?;
                Err(Fail("build", String::new()))
            }
            done => done,
        };
    }
    report.set(&[("step", json!("install")), ("cancellable", json!(false))]);
    // As it has ended up, which is not always as it was asked for.
    let driver = driver();
    let useful = driver.is_some() && driver == wanted;
    let settings = cards::configure(root, &cards, driver).and_then(|()| cards::steam_entry(root, &cards, useful));
    let changed = driver != had || done.is_ok();
    if nvidia && changed && !images().iter().all(|i| written_since(i, start)) || !healthy() {
        // With another one to start with, if this is cut.
        quiet("/usr/bin/liminal", &["root-kernel", "begin"]).map_err(|_| Fail("boot-space", String::new()))?;
        quiet("/usr/bin/mkinitcpio", &["-P"])?;
        quiet("/usr/bin/liminal", &["root-kernel", "end"])?;
    }
    done?;
    settings?;
    if !healthy() {
        return Err(Fail("install", "falta la imagen de arranque".into()));
    }
    if !nvidia {
        // It lets the performance be changed while playing, without asking for a password.
        for person in people(&fs::read_to_string("/etc/passwd").unwrap_or_default()) {
            quiet("/usr/bin/gpasswd", &["-a", &person, "gamemode"])?;
        }
        // Without this the controllers already connected and the synchronization of Proton would wait for a restart.
        let _ = quiet("/usr/bin/modprobe", &["ntsync"]);
        let _ = quiet("/usr/bin/udevadm", &["control", "--reload"]);
        let _ = quiet(
            "/usr/bin/udevadm",
            &["trigger", "--subsystem-match=hidraw", "--subsystem-match=input", "--subsystem-match=misc"],
        );
    }
    Ok(())
}

/// The 580 series is built by a hook of pacman, that only does it when something changes: with everything up to date, repairing it
/// is asking again.
fn built() -> bool {
    if !cards::built(Path::new("/")) {
        for kernel in fs::read_dir("/usr/lib/modules").into_iter().flatten().flatten() {
            if kernel.path().join("pkgbase").is_file() {
                let _ = quiet("/usr/bin/dkms", &["autoinstall", "-k", &kernel.file_name().to_string_lossy()]);
            }
        }
    }
    cards::built(Path::new("/"))
}

fn change(packages: &[String], nvidia: bool, remove: bool, cards: &[cards::Card], report: &mut Report) -> Done {
    let root = Path::new("/");
    if nvidia {
        // Before, because the packages make the start image again.
        cards::configure(root, cards, cards::wanted(cards).filter(|_| !remove))?;
    }
    let ours = |p: &String| {
        cards::of_driver(p)
            || ["libva-nvidia-driver", "nvidia-prime", "nvidia-settings"].contains(&p.trim_start_matches("lib32-"))
    };
    let gone: Vec<String> = cards::installed(root).into_iter().filter(|p| remove && ours(p)).collect();
    let both = !packages.is_empty() && !gone.is_empty();
    if !packages.is_empty() {
        // With everything else up to date: the driver only works with the kernel it was built for.
        engine(&["install-packages", "--update", "--multilib"], packages, 0.0, if both { 0.7 } else { 1.0 }, report)?;
    }
    if !gone.is_empty() {
        engine(&["remove-packages"], &gone, if both { 0.7 } else { 0.0 }, 1.0, report)?;
    }
    Ok(())
}

/// Asks the engine of packages for an operation and tells how it goes, which is from `low` to `high` of the total.
fn engine(order: &[&str], packages: &[String], low: f64, high: f64, report: &mut Report) -> Done {
    let list = packages.iter().map(String::as_str);
    let args: Vec<&str> = order.iter().copied().chain(["--"]).chain(list).collect();
    // As another process, because it ends when there is an operation in progress.
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Err(e) = quiet(&me.to_string_lossy(), &args) {
        // That is the only case in which it says nothing.
        return Err(if e.is_empty() { Fail("busy", e) } else { Fail("install", e) });
    }
    let mut events = fs::File::open(EVENTS).map_err(|e| format!("{EVENTS}: {e}"))?;
    let (mut text, mut last) = (String::new(), Instant::now());
    loop {
        let mut bytes = vec![];
        events.read_to_end(&mut bytes).map_err(|e| format!("{EVENTS}: {e}"))?;
        if bytes.is_empty() {
            if last.elapsed() > Duration::from_secs(3) {
                last = Instant::now();
                let state = quiet("/usr/bin/systemctl", &["show", "--property=ActiveState", "--value", "liminal-apps.service"]);
                let over = state.is_ok_and(|s| ["inactive", "failed"].contains(&s.trim()));
                if over && fs::metadata(EVENTS).is_ok_and(|m| events.stream_position().is_ok_and(|p| p >= m.len())) {
                    return Err(Fail("install", "se ha cortado a medias".into()));
                }
            }
            thread::sleep(Duration::from_millis(200));
            continue;
        }
        last = Instant::now();
        text += &String::from_utf8_lossy(&bytes);
        while let Some((line, rest)) = text.split_once('\n') {
            let event: Value = serde_json::from_str(line).unwrap_or_default();
            text = rest.to_owned();
            if event["done"] == true {
                return Ok(());
            }
            if let Some(code) = event["code"].as_str() {
                return Err(broken(code, event["error"].as_str().unwrap_or_default(), report));
            }
            if let Some(q) = event["question"].as_object() {
                answer(&json!(q));
            }
            tell(&event, low, high, report);
        }
    }
}

fn tell(event: &Value, low: f64, high: f64, report: &mut Report) {
    if let Some(stage) = event["stage"].as_str() {
        let step = match stage {
            "resolve" => "prepare",
            "download" | "waiting" => stage,
            _ => "install",
        };
        report.set(&[("step", json!(step)), ("cancellable", event["cancellable"].clone())]);
    }
    if event["plan"].is_object() {
        report.set(&[("total", event["plan"]["download"].clone())]);
    }
    if let Some(p) = event["percent"].as_f64() {
        if event["total"].as_u64().is_some_and(|t| t > 0) {
            report.value["got"] = event["done"].clone();
            report.value["total"] = event["total"].clone();
        }
        report.progress((low + (high - low) * p / 100.0) * 0.98);
    }
}

/// Nobody is asked anything here: the driver that is being installed takes the place of the one that there was, and for the rest,
/// what changes nothing.
fn answer(question: &Value) {
    let swap = question["kind"] == "conflict" && question["old"].as_str().is_some_and(cards::of_driver);
    let choice = if swap { 0 } else { question["default"].as_u64().unwrap_or(1) };
    let line = format!("answer {} {choice}\n", question["id"]);
    // Without waiting: if the engine has just ended, nobody is going to read it.
    let control = fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(CONTROL);
    if let Err(e) = control.and_then(|mut f| f.write_all(line.as_bytes())) {
        log(&format!("{CONTROL}: {e}"));
    }
}

/// The reason, with the words of [`Fail`].
fn broken(code: &str, text: &str, report: &mut Report) -> Fail {
    let word = match code {
        "cancelled" => "cancelled",
        "boot-space" => "boot-space",
        "running" | "busy" => "busy",
        "missing" => return Fail("missing", reason(text, "")),
        // The rest of the servers do answer.
        "network" | "stale" if text.contains("nvidia-580xx") && online() => "repository",
        "network" | "stale" if online() => "download",
        "network" | "stale" => "offline",
        "space" => {
            let mut sizes = text.split(' ').map(|n| json!(n.parse::<u64>().unwrap_or_default()));
            report.set(&[("need", sizes.next().unwrap_or_default()), ("free", sizes.next().unwrap_or_default())]);
            return Fail("space", String::new());
        }
        _ => return Fail("install", reason(text, "")),
    };
    Fail(word, String::new())
}

fn online() -> bool {
    let check = ["--wait", "6", "-t", "networking", "connectivity", "check"];
    quiet("/usr/bin/nmcli", &check).is_ok_and(|o| o.starts_with("full"))
}

fn space(p: &Path) -> Option<u64> {
    let path = std::ffi::CString::new(p.to_string_lossy().as_bytes()).ok()?;
    // SAFETY: `path` is a valid C string and `s` is written by the call.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(path.as_ptr(), &mut s) == 0).then_some(s.f_bavail * s.f_frsize)
    }
}

/// The start image of each kernel of the system.
fn images() -> Vec<PathBuf> {
    let kernels = cards::kernels(Path::new("/"));
    kernels.iter().map(|k| Path::new("/boot").join(format!("initramfs-{k}.img"))).collect()
}

fn written_since(file: &Path, when: SystemTime) -> bool {
    // The boot partition only keeps even seconds.
    let when = when - Duration::from_secs(2);
    fs::metadata(file).and_then(|m| m.modified()).is_ok_and(|m| m >= when)
}

fn healthy() -> bool {
    images().iter().all(|i| fs::metadata(i).is_ok_and(|m| m.len() > 1 << 20))
}

/// The accounts of persons, neither root nor those of the services.
fn people(passwd: &str) -> Vec<String> {
    let one = |l: &str| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() == 7 && f[2].parse().is_ok_and(|id: u32| (1000..60_000).contains(&id))).then(|| f[0].to_owned())
    };
    passwd.lines().filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_that_say_something() {
        let e = "warning: x\nerror: failed retrieving file 'steam.pkg' from geo : Could not resolve host\nerror: failed to commit transaction (download library error)\n";
        assert_eq!(reason(e, ""), "failed retrieving file 'steam.pkg' from geo : Could not resolve host");
        assert_eq!(reason("", "uno\ndos\n"), "dos");
        assert_eq!((reason("", ""), Fail("offline", String::new()).text()), (String::new(), "no hay conexión a internet".into()));
    }

    #[test]
    fn what_the_engine_tells() {
        let mut r = Report { value: json!({}), last: Some(Instant::now() - Duration::from_secs(1)) };
        r.value["got"] = json!(1);
        assert_eq!(broken("boot-space", "/boot", &mut r).0, "boot-space");
        let other = broken("dependencies", "error: a breaks b\n", &mut r);
        assert_eq!((other.0, other.1.as_str()), ("install", "a breaks b"));
    }

    #[test]
    fn accounts() {
        let all = "root:x:0:0::/root:/bin/bash\nalberto:x:1000:1000:Gonzales Alberto:/home/alberto:/usr/bin/fish\nnobody:x:65534:65534::/:/bin/false\nmala";
        assert_eq!(people(all), ["alberto"]);
    }
}
