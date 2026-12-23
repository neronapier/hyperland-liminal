//! `games …`: installs the driver of NVIDIA and what is needed to play. It can take an hour, so it goes on if the
//! window is closed and leaves how far it is in [`STATE`], which `liminal system games` reads.
use super::cards;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Seek, Write},
    os::{
        fd::AsRawFd,
        unix::{fs::MetadataExt, fs::symlink, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const DIR: &str = "/run/liminal";
const STATE: &str = "/run/liminal/games.json";
/// Held while it works, with the process number inside.
const LOCK: &str = "/run/liminal/games.lock";
const LOG: &str = "/var/log/liminal-games.log";
const PACMAN_LOCK: &str = "/var/lib/pacman/db.lck";
const SYNC: &str = "/var/lib/pacman/sync";
const CACHE: &str = "/var/cache/pacman/pkg";
/// What the start image needs to be written again, with room to spare.
const BOOT_ROOM: u64 = 80 << 20;

static CANCELLED: AtomicBool = AtomicBool::new(false);

/// Why it did not end: a word for the interface, which has the text in each language, and the details.
struct Fail(&'static str, String);

impl Fail {
    fn text(&self) -> String {
        let why = match self.0 {
            "offline" => "no hay conexión a internet",
            "space" => "no caben en el disco",
            "boot-space" => "no queda sitio en la partición de arranque",
            "busy" => "hay otro programa instalando o actualizando",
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

extern "C" fn on_signal(_: libc::c_int) {
    CANCELLED.store(true, Relaxed);
}

fn check_cancel() -> Done {
    if CANCELLED.load(Relaxed) { Err(Fail("cancelled", String::new())) } else { Ok(()) }
}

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

/// Runs a program and returns what it prints. If it can be `stopped`, cancelling closes it.
fn job(program: &str, args: &[&str], stopped: bool, tick: &mut dyn FnMut(&str)) -> Result<String, String> {
    log(&format!("$ {program} {}", args.join(" ")));
    let mut c = Command::new(program);
    c.args(args).env_clear().env("PATH", "/usr/bin").env("LC_ALL", "C.UTF-8").env("HOME", "/root");
    // In a group of its own: it is only stopped by us, and with its children.
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = c.spawn().map_err(|e| format!("{program}: {e}"))?;
    let (send, receive) = mpsc::channel();
    for (out, pipe) in [
        (true, child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
        (false, child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
    ] {
        let (send, Some(mut pipe)) = (send.clone(), pipe) else { continue };
        thread::spawn(move || {
            let mut buffer = [0; 8192];
            while let Ok(n @ 1..) = pipe.read(&mut buffer) {
                if send.send((out, buffer[..n].to_vec())).is_err() {
                    break;
                }
            }
        });
    }
    drop(send);
    let (mut out, mut err, mut line) = (vec![], vec![], String::new());
    let mut asked: Option<Instant> = None;
    let status = loop {
        match receive.recv_timeout(Duration::from_millis(200)) {
            Ok((true, bytes)) => {
                line += &String::from_utf8_lossy(&bytes);
                out.extend(bytes);
                while let Some((one, rest)) = line.split_once('\n') {
                    tick(one);
                    line = rest.to_owned();
                }
            }
            Ok((false, bytes)) => err.extend(bytes),
            Err(e) => {
                tick("");
                if let Some(s) = child.try_wait().map_err(|e| format!("{program}: {e}"))? {
                    break s;
                }
                if e == mpsc::RecvTimeoutError::Disconnected {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
        if stopped && CANCELLED.load(Relaxed) {
            match asked {
                // pacman removes what it has halfway.
                None => signal(&child, libc::SIGINT),
                Some(t) if t.elapsed() > Duration::from_secs(5) => signal(&child, libc::SIGKILL),
                _ => {}
            }
            asked.get_or_insert_with(Instant::now);
        }
    };
    let (out, err) = (String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned());
    log(&format!("{out}{err}"));
    if status.success() { Ok(out) } else { Err(reason(&err, &out)) }
}

/// The line that says the most: the first error, not the last one, which is usually a summary.
fn reason(err: &str, out: &str) -> String {
    let lines = || err.lines().chain(out.lines()).map(str::trim).filter(|l| !l.is_empty());
    let clean = |l: &str| l.trim_start_matches("error: ").trim_start_matches("==> ERROR: ").to_owned();
    lines().find(|l| l.contains("error: ") || l.contains("ERROR: ")).or_else(|| lines().next_back()).map_or(String::new(), clean)
}

fn signal(child: &Child, what: libc::c_int) {
    if let Ok(pid @ 2..) = libc::pid_t::try_from(child.id()) {
        // SAFETY: kill(2) on the group of a child that has not been waited for yet.
        unsafe { libc::kill(-pid, what) };
    }
}

fn quiet(program: &str, args: &[&str]) -> Result<String, String> {
    job(program, args, false, &mut |_| {})
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let (remove, what) = match args {
        ["install", what @ ("nvidia" | "games")] => (false, *what),
        ["remove", "nvidia"] => (true, "nvidia"),
        _ => return Err("orden no válida".into()),
    };
    fs::create_dir_all(DIR).map_err(|e| format!("{DIR}: {e}"))?;
    let mut lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(LOCK);
    let lock = lock.as_mut().map_err(|e| format!("{LOCK}: {e}"))?;
    // SAFETY: flock(2) on an open descriptor.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(Fail("busy", String::new()).text());
    }
    // The window may be closed, and the session too: only cancelling stops it.
    let cancel: extern "C" fn(libc::c_int) = on_signal;
    for (s, what) in [
        (libc::SIGTERM, cancel as libc::sighandler_t),
        (libc::SIGINT, cancel as libc::sighandler_t),
        (libc::SIGHUP, libc::SIG_IGN),
        (libc::SIGPIPE, libc::SIG_IGN),
    ] {
        // SAFETY: the handler only stores in an atomic.
        unsafe { libc::signal(s, what) };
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
    report.set(&[("state", json!("running")), ("step", json!("prepare")), ("progress", json!(0)), ("cancellable", json!(true))]);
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

/// Asks the one that is working to stop. Only while it downloads: halfway through the installation it would
/// leave the system broken, and there it is ignored.
pub fn cancel() -> Result<(), String> {
    let lock = fs::File::open(LOCK).map_err(|_| "no hay nada que cancelar")?;
    // SAFETY: flock(2) on an open descriptor.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } == 0 {
        return Err("no hay nada que cancelar".into());
    }
    let pid = fs::read_to_string(LOCK).ok().and_then(|p| p.trim().parse::<libc::pid_t>().ok()).filter(|p| *p > 1);
    let pid = pid.ok_or("no se sabe qué instalación hay en marcha")?;
    // SAFETY: kill(2) on the process that holds the lock, which only root can take.
    unsafe { libc::kill(pid, libc::SIGTERM) };
    Ok(())
}

fn work(what: &str, remove: bool, report: &mut Report) -> Done {
    let root = Path::new("/");
    let cards = cards::read(Path::new(cards::DEVICES));
    let nvidia = what == "nvidia";
    if nvidia && !remove && !cards::has(&cards, "nvidia") {
        return Err(Fail("card", String::new()));
    }
    let has = |p: &str| cards::installed(root).iter().any(|i| i == p);
    let had = has("nvidia-utils");
    // Playing needs a Vulkan driver of 32 bits, so if NVIDIA's goes, the free one has to come.
    let packages = match (nvidia, remove) {
        (true, false) => cards::driver_packages(&cards, &cards::kernels(root)),
        (true, true) if !has("steam") => vec![],
        (true, true) => cards::game_packages(&cards, false),
        (false, _) => cards::game_packages(&cards, had),
    };
    if !packages.is_empty() {
        download(&packages, report)?;
    }
    check_cancel()?;
    report.set(&[("step", json!("install")), ("progress", json!(0.7)), ("cancellable", json!(false))]);
    let free = space(Path::new("/boot")).unwrap_or(u64::MAX);
    if free < BOOT_ROOM {
        return Err(Fail("boot-space", String::new()));
    }
    let start = SystemTime::now();
    let done = change(&packages, nvidia, remove, &cards, had, report);
    // As it has ended up, which is not always as it was asked for.
    let driver = has("nvidia-utils");
    let settings = cards::configure(root, &cards, driver).and_then(|()| cards::steam_entry(root, &cards, driver));
    if nvidia && !images().iter().all(|i| written_since(i, start)) || done.is_err() && !healthy() {
        quiet("/usr/bin/mkinitcpio", &["-P"])?;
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

fn pacman<'a>(args: &[&'a str], packages: &'a [String]) -> Vec<&'a str> {
    let options = ["--noconfirm", "--noprogressbar"];
    args.iter().copied().chain(options).chain(packages.iter().map(String::as_str)).collect()
}

/// Everything is looked at and downloaded with a copy of the lists, so that until the installation begins the
/// system is exactly as it was, and from there on no connection is needed.
fn download(packages: &[String], report: &mut Report) -> Done {
    if !online() {
        return Err(Fail("offline", String::new()));
    }
    let conf = Path::new("/etc/pacman.conf");
    let old = fs::read_to_string(conf).map_err(|e| format!("{}: {e}", conf.display()))?;
    let new = cards::with_multilib(&old);
    if new != old {
        super::write("/etc/pacman.conf", &new)?;
    }
    let lists = Lists::new()?;
    let broken = |e: String| {
        let network = [
            "failed retrieving",
            "failed to retrieve",
            "failed to synchronize",
            "Operation too slow",
            "Could not resolve",
            "Connection",
        ];
        if check_cancel().is_err() {
            Fail("cancelled", String::new())
        } else if e.contains("not enough free disk space") || e.contains("No space left") {
            Fail("space", String::new())
        } else if !online() {
            Fail("offline", String::new())
        } else if network.iter().any(|n| e.contains(n)) {
            Fail("download", e)
        } else {
            Fail("install", e)
        }
    };
    let at = ["--dbpath", &lists.path()];
    job("/usr/bin/pacman", &pacman(&[&["-Sy"], &at[..]].concat(), &[]), true, &mut |_| {}).map_err(broken)?;
    let ask = pacman(&[&["-Sup", "--needed", "--print-format", "%s"], &at[..]].concat(), packages);
    let list = job("/usr/bin/pacman", &ask, true, &mut |_| {}).map_err(broken)?;
    let total: u64 = list.lines().filter_map(|l| l.trim().parse::<u64>().ok()).sum();
    // What is downloaded, and about four times as much once unpacked.
    let (need, free) = (total.saturating_mul(5), space(Path::new("/")).unwrap_or(u64::MAX));
    report.set(&[("total", json!(total)), ("need", json!(need)), ("free", json!(free))]);
    if free < need {
        return Err(Fail("space", String::new()));
    }
    report.set(&[("step", json!("download"))]);
    let before = size(Path::new(CACHE));
    let mut tick = |_: &str| {
        let got = size(Path::new(CACHE)).saturating_sub(before).min(total);
        report.value["got"] = json!(got);
        report.progress(if total > 0 { 0.7 * got as f64 / total as f64 } else { 0.7 });
    };
    let get = pacman(&[&["-Suw", "--needed"], &at[..]].concat(), packages);
    let done = job("/usr/bin/pacman", &get, true, &mut tick);
    if done.is_err() {
        // What was halfway. The packages that did arrive are kept for the next time.
        for d in fs::read_dir(CACHE).into_iter().flatten().flatten() {
            let name = d.file_name().to_string_lossy().into_owned();
            if name.starts_with("download-") && d.path().is_dir() {
                let _ = fs::remove_dir_all(d.path());
            }
        }
    }
    done.map_err(broken)?;
    wait_for_pacman()?;
    fs::create_dir_all(SYNC).map_err(|e| format!("{SYNC}: {e}"))?;
    for f in fs::read_dir(lists.0.join("sync")).into_iter().flatten().flatten().filter(|f| f.path().is_file()) {
        fs::copy(f.path(), Path::new(SYNC).join(f.file_name())).map_err(|e| format!("{SYNC}: {e}"))?;
    }
    Ok(())
}

/// A folder for the lists of packages, with those installed being the ones of the system.
struct Lists(PathBuf);

impl Lists {
    fn new() -> Result<Self, String> {
        let dir = Path::new(DIR).join("pacman");
        let _ = fs::remove_dir_all(&dir);
        let error = |e: std::io::Error| format!("{}: {e}", dir.display());
        fs::create_dir_all(&dir).map_err(error)?;
        symlink("/var/lib/pacman/local", dir.join("local")).map_err(error)?;
        Ok(Lists(dir))
    }
    fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Lists {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn change(packages: &[String], nvidia: bool, remove: bool, cards: &[cards::Card], had: bool, report: &mut Report) -> Done {
    let root = Path::new("/");
    wait_for_pacman()?;
    if nvidia {
        // Before, because the packages make the start image again.
        cards::configure(root, cards, !remove)?;
    }
    if !packages.is_empty() {
        let mut args = vec!["-Su", "--needed"];
        // The one that is built here takes the place of the one that comes built.
        if packages.iter().any(|p| p == "nvidia-open-dkms") {
            args.extend(["--ask", "4"]);
        }
        let mut tick = |line: &str| {
            if let Some(f) = cards::fraction(line) {
                report.progress(0.7 + 0.28 * f);
            }
        };
        job("/usr/bin/pacman", &pacman(&args, packages), false, &mut tick)?;
    }
    if remove && had {
        let ours = |p: &String| {
            let p = p.trim_start_matches("lib32-");
            p.starts_with("nvidia-open")
                || ["nvidia-utils", "libva-nvidia-driver", "nvidia-prime", "nvidia-settings", "opencl-nvidia"].contains(&p)
        };
        let gone: Vec<String> = cards::installed(root).into_iter().filter(ours).collect();
        job("/usr/bin/pacman", &pacman(&["-Rn"], &gone), false, &mut |_| {})?;
    }
    Ok(())
}

/// Another program may be installing something: it is given a while. A lock from before the computer started is
/// of a power cut, and nobody will ever remove it.
fn wait_for_pacman() -> Done {
    let start = Instant::now();
    loop {
        let Ok(made) = fs::metadata(PACMAN_LOCK).map(|m| m.mtime()) else { return Ok(()) };
        let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
        let boot = stat.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse::<i64>().ok());
        if boot.is_some_and(|b| made < b) {
            log("bloqueo de pacman de antes de encender el equipo: se quita");
            fs::remove_file(PACMAN_LOCK).map_err(|e| format!("{PACMAN_LOCK}: {e}"))?;
            return Ok(());
        }
        check_cancel()?;
        if start.elapsed() > Duration::from_secs(120) {
            return Err(Fail("busy", String::new()));
        }
        thread::sleep(Duration::from_secs(1));
    }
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

fn size(dir: &Path) -> u64 {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    files.map(|f| if f.path().is_dir() { size(&f.path()) } else { f.metadata().map_or(0, |m| m.len()) }).sum()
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
    fn jobs() {
        let mut lines = vec![];
        let out = job("/usr/bin/sh", &["-c", "echo uno; echo dos"], false, &mut |l| lines.push(l.to_owned()));
        assert_eq!(out.as_deref(), Ok("uno\ndos\n"));
        assert!(lines.contains(&"dos".to_owned()));
        assert_eq!(job("/usr/bin/sh", &["-c", "echo 'error: no' >&2; exit 1"], false, &mut |_| {}), Err("no".into()));
    }

    #[test]
    fn accounts() {
        let all = "root:x:0:0::/root:/bin/bash\nalberto:x:1000:1000:Gonzales Alberto:/home/alberto:/usr/bin/fish\nnobody:x:65534:65534::/:/bin/false\nmala";
        assert_eq!(people(all), ["alberto"]);
    }
}
