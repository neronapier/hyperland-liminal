//! Running programs, always with the log of what was run and never with a password in it.
use crate::{
    Res,
    ui::{say, t},
};
use std::{
    fs,
    io::{Read, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const LOG: &str = "/var/log/liminal-setup.log";
/// Time limit of anything that is not known to be slow.
const LIMIT: Duration = Duration::from_secs(600);

static LOGGING: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// Only `run` writes the log: the others are asked again and again by the window.
pub fn start_log() -> Res {
    LOGGING.store(true, Relaxed);
    fs::write(LOG, "").map_err(|e| format!("{LOG}: {e}"))
}

/// For the file, and for whoever opens the details in the window.
pub fn log(text: &str) {
    note(text);
    if LOGGING.load(Relaxed) {
        text.lines().filter(|l| !l.trim().is_empty()).for_each(|l| say(serde_json::json!({ "log": l })));
    }
}

/// Only for the file.
pub fn note(text: &str) {
    if !LOGGING.load(Relaxed) {
        return;
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(LOG) {
        let _ = writeln!(f, "{text}");
    }
}

extern "C" fn on_signal(_: libc::c_int) {
    CANCELLED.store(true, Relaxed);
}

/// From here on, being asked to stop only takes note of it.
pub fn catch_signals() {
    let handler: extern "C" fn(libc::c_int) = on_signal;
    for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only stores in an atomic.
        unsafe { libc::signal(s, handler as libc::sighandler_t) };
    }
}

pub fn cancelled() -> bool {
    CANCELLED.load(Relaxed)
}

/// The error of an installation that has been asked to stop.
pub fn check_cancel() -> Res {
    if CANCELLED.load(Relaxed) { Err(t("Instalación cancelada.", "Installation cancelled.")) } else { Ok(()) }
}

/// The cleaning that follows a cancellation must be able to run programs.
pub fn forget_cancel() {
    CANCELLED.store(false, Relaxed);
}

type OnText<'a> = &'a mut dyn FnMut(&str);

pub struct Job<'a> {
    program: &'a str,
    args: Vec<String>,
    input: Option<&'a str>,
    limit: Option<Duration>,
    /// Stopping it halfway would damage data: it is always left to finish.
    firm: bool,
    on_text: Option<OnText<'a>>,
    on_tick: Option<&'a mut dyn FnMut()>,
    env: Vec<(&'a str, &'a str)>,
}

impl<'a> Job<'a> {
    pub fn new<S: AsRef<str>>(program: &'a str, args: &[S]) -> Self {
        let args = args.iter().map(|a| a.as_ref().to_owned()).collect();
        Job { program, args, input: None, limit: Some(LIMIT), firm: false, on_text: None, on_tick: None, env: vec![] }
    }
    /// It is not logged.
    pub fn input(mut self, text: &'a str) -> Self {
        self.input = Some(text);
        self
    }
    pub fn firm(mut self) -> Self {
        (self.firm, self.limit) = (true, None);
        self
    }
    pub fn limit(mut self, d: Duration) -> Self {
        self.limit = Some(d);
        self
    }
    pub fn unlimited(mut self) -> Self {
        self.limit = None;
        self
    }
    /// Receives the standard output as it comes, in pieces of any length.
    pub fn on_text(mut self, f: OnText<'a>) -> Self {
        self.on_text = Some(f);
        self
    }
    pub fn on_tick(mut self, f: &'a mut dyn FnMut()) -> Self {
        self.on_tick = Some(f);
        self
    }

    /// Returns what it printed. The error is its last lines.
    pub fn run(mut self) -> Res<String> {
        if !self.firm {
            check_cancel()?;
        }
        let program = self.program;
        log(&format!("$ {program} {}", self.args.join(" ")));
        // In a group of its own, so that it can be stopped with its children, and only by us.
        let mut child = Command::new(program)
            .args(&self.args)
            .env("LC_ALL", "C.UTF-8")
            .envs(self.env.iter().copied())
            .stdin(if self.input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|e| format!("{program}: {e}"))?;
        if let (Some(text), Some(mut pipe)) = (self.input, child.stdin.take()) {
            // If it does not read it, its own error says why.
            let _ = pipe.write_all(text.as_bytes());
        }
        let (send, receive) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            forward(out, true, send.clone());
        }
        if let Some(err) = child.stderr.take() {
            forward(err, false, send);
        }

        let (mut out, mut err) = (vec![], vec![]);
        let (start, mut stop, mut status) = (Instant::now(), None, None);
        loop {
            match receive.recv_timeout(Duration::from_millis(200)) {
                Ok((true, bytes)) => {
                    if let Some(f) = &mut self.on_text {
                        f(&String::from_utf8_lossy(&bytes));
                    }
                    out.extend(bytes);
                }
                Ok((false, bytes)) => err.extend(bytes),
                // A service left behind can keep the pipes open after the program ends.
                Err(mpsc::RecvTimeoutError::Timeout) if status.is_some() => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if status.is_some() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            }
            if let Some(f) = &mut self.on_tick {
                f();
            }
            if status.is_none() {
                status = child.try_wait().map_err(|e| format!("{program}: {e}"))?;
            }
            let late = self.limit.is_some_and(|l| start.elapsed() > l);
            if status.is_none() && (late || (!self.firm && CANCELLED.load(Relaxed))) {
                let since = *stop.get_or_insert_with(|| {
                    signal_group(child.id(), libc::SIGTERM);
                    Instant::now()
                });
                if since.elapsed() > Duration::from_secs(4) {
                    signal_group(child.id(), libc::SIGKILL);
                }
            }
        }
        let (out, err) = (String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned());
        log(&format!("{}{}", for_log(&out), for_log(&err)));
        if stop.is_some() {
            check_cancel()?;
            return Err(t(&format!("{program}: ha tardado demasiado"), &format!("{program}: it took too long")));
        }
        if status.is_some_and(|s| s.success()) {
            return Ok(out);
        }
        // What it normally writes, like a percentage, only counts if it did not say what failed.
        let said = if err.trim().is_empty() { &out } else { &err };
        let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
        Err(format!("{program}: {}", lines[lines.len().saturating_sub(4)..].join("\n")))
    }
}

/// Progress bars redraw the same line thousands of times, or write each percentage alone in its own.
fn for_log(text: &str) -> String {
    let percentage = |l: &&str| l.trim().parse::<u8>().is_ok_and(|n| n <= 100);
    let last = |l: &'_ str| l.trim_end_matches('\r').rsplit('\r').next().map(str::to_owned);
    text.lines().filter(|l| !percentage(l)).filter_map(last).fold(String::new(), |s, l| s + &l + "\n")
}

fn forward(mut from: impl Read + Send + 'static, out: bool, to: mpsc::Sender<(bool, Vec<u8>)>) {
    thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        while let Ok(n @ 1..) = from.read(&mut buffer) {
            if to.send((out, buffer[..n].to_vec())).is_err() {
                break;
            }
        }
    });
}

fn signal_group(pid: u32, signal: libc::c_int) {
    if let Ok(pid @ 2..) = libc::pid_t::try_from(pid) {
        // SAFETY: kill(2) on the group that was created for this child, which has not been waited for yet.
        unsafe { libc::kill(-pid, signal) };
    }
}

pub fn cmd<S: AsRef<str>>(program: &str, args: &[S]) -> Res<String> {
    Job::new(program, args).run()
}

/// Asking something to a disk that may be failing.
pub fn ask<S: AsRef<str>>(program: &str, args: &[S]) -> Res<String> {
    Job::new(program, args).limit(Duration::from_secs(60)).run()
}

/// Never stopped halfway, not even when cancelling.
pub fn firm<S: AsRef<str>>(program: &str, args: &[S]) -> Res<String> {
    Job::new(program, args).firm().run()
}

pub fn write(path: &Path, text: &str) -> Res {
    // On a full disk, writing even the same again would leave it empty.
    if fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Puts a file that the computer reads when it starts: whole, or as it was. A copy that is cut would leave half a loader.
pub fn replace(path: &Path, content: &[u8]) -> Res {
    let error = |e: std::io::Error| format!("{}: {e}", path.display());
    if fs::read(path).is_ok_and(|old| old == content) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(error)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".nuevo");
    let written = fs::File::create(&tmp).and_then(|mut f| f.write_all(content).and_then(|()| f.sync_all()));
    written.and_then(|()| fs::rename(&tmp, path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        error(e)
    })
}

/// Mounts made from here on are only seen by this program and its children, and vanish with it, however it ends.
pub fn private_mounts() -> Res {
    // SAFETY: called before starting any thread.
    if unsafe { libc::unshare(libc::CLONE_NEWNS) } != 0 {
        return Err(format!("unshare: {}", std::io::Error::last_os_error()));
    }
    cmd("mount", &["--make-rprivate", "/"]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs() {
        assert_eq!(cmd("printf", &["%s", "a b"]).as_deref(), Ok("a b"));
        assert_eq!(Job::new::<&str>("cat", &[]).input("clave").run().as_deref(), Ok("clave"));
        assert!(cmd("sh", &["-c", "echo uno; echo dos >&2; exit 3"]).is_err_and(|e| e.contains("dos")));
        assert!(cmd("programa-que-no-existe", &["x"]).is_err());
        let late = Job::new("sleep", &["30"]).limit(Duration::from_millis(300)).run();
        assert!(late.is_err_and(|e| e.contains("demasiado")));
        // A child that stays behind with the output open does not block.
        let start = Instant::now();
        assert!(cmd("sh", &["-c", "sleep 20 & echo ya"]).is_ok_and(|o| o == "ya\n"));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn progress_bars_in_the_log() {
        assert_eq!(for_log("1%\r2%\r3%\nfin\n"), "3%\nfin\n");
    }
}
