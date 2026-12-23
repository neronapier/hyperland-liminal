//! Running other programs. Everything has a time limit, except what waits for the user.
use super::*;
use std::{
    env, fs,
    io::{self, Read},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

/// Enough for a query or a small change. A program that takes longer is stuck.
const LIMIT: Duration = Duration::from_secs(15);

/// More output than this means that the program has gone mad.
const MOST: usize = 256 << 20;

pub struct Finished {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs a program and closes it if it takes longer than the limit. Returns what it writes to the
/// outputs left as `piped`. Uses no threads, so it is safe before a `fork`.
pub fn run_for(limit: Duration, cmd: &mut Command) -> Res<Finished> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.spawn().map_err(|e| format!("{name}: {e}"))?;
    let end = Instant::now() + limit;
    let done = collect(&mut child, end);
    if done.as_ref().is_ok_and(Option::is_some) {
        return Ok(done.ok().flatten().expect("recién comprobado"));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(match done {
        Err(e) => format!("{name}: {e}"),
        _ => format!("{name} no responde"),
    })
}

/// None if the time runs out.
fn collect(child: &mut Child, end: Instant) -> io::Result<Option<Finished>> {
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (mut stdout, mut stderr) = (vec![], vec![]);
    let mut buf = [0; 16384];
    while out.is_some() || err.is_some() {
        let fd = |f: Option<i32>| libc::pollfd { fd: f.unwrap_or(-1), events: libc::POLLIN, revents: 0 };
        let mut fds = [fd(out.as_ref().map(AsRawFd::as_raw_fd)), fd(err.as_ref().map(AsRawFd::as_raw_fd))];
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || stdout.len().max(stderr.len()) > MOST {
            return Ok(None);
        }
        // SAFETY: `fds` is valid for the two entries announced, and negative descriptors are ignored.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, left.as_millis().clamp(1, 60_000) as i32) };
        if n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return Err(io::Error::last_os_error());
        }
        if n <= 0 {
            continue;
        }
        if fds[0].revents != 0 && read_some(&mut out, &mut buf, &mut stdout)? == 0 {
            out = None;
        }
        if fds[1].revents != 0 && read_some(&mut err, &mut buf, &mut stderr)? == 0 {
            err = None;
        }
    }
    let mut pause = Duration::from_micros(200);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(Finished { status, stdout, stderr }));
        }
        if Instant::now() >= end {
            return Ok(None);
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    }
}

fn read_some(from: &mut Option<impl Read>, buf: &mut [u8], to: &mut Vec<u8>) -> io::Result<usize> {
    let Some(f) = from else { return Ok(0) };
    let n = f.read(buf)?;
    to.extend(&buf[..n]);
    Ok(n)
}

fn command(cmd: &str, args: &[&str]) -> Command {
    let mut c = Command::new(cmd);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim().to_owned()
}

/// Runs and returns trimmed stdout, or None if it can't run, fails or gets stuck.
pub fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let done = run_for(LIMIT, command(cmd, args).stdout(Stdio::piped())).ok()?;
    done.status.success().then(|| text(&done.stdout))
}

/// Same, for a program that waits for the user to choose something.
pub fn chosen(cmd: &str, args: &[&str]) -> Option<String> {
    let o = command(cmd, args).stdout(Stdio::piped()).output().ok()?;
    o.status.success().then(|| text(&o.stdout)).filter(|t| !t.is_empty())
}

/// Whether it works. Its output is discarded.
pub fn quiet(cmd: &str, args: &[&str]) -> bool {
    quiet_for(LIMIT, cmd, args)
}

pub fn quiet_for(limit: Duration, cmd: &str, args: &[&str]) -> bool {
    run_for(limit, &mut command(cmd, args)).is_ok_and(|d| d.status.success())
}

/// Starts a program that outlives us.
pub fn detach(cmd: &str, args: &[&str]) -> bool {
    use std::os::unix::process::CommandExt;
    command(cmd, args).process_group(0).spawn().is_ok()
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?).map(|d| d.join(cmd)).find(|p| is_exec(p))
}

pub fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn notify(app: &str, title: &str, body: &str) {
    detach("notify-send", &["-a", app, "--", title, body]);
}

/// (pid, executable name, full argv) of this user's processes.
pub fn processes() -> Vec<(i32, String, Vec<String>)> {
    use std::os::unix::fs::MetadataExt;
    let me = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
    let Ok(dir) = fs::read_dir("/proc") else { return vec![] };
    dir.flatten()
        .filter_map(|e| {
            let pid: i32 = e.file_name().to_str()?.parse().ok()?;
            if e.metadata().ok()?.uid() != me {
                return None;
            }
            let raw = fs::read(e.path().join("cmdline")).ok()?;
            let argv: Vec<String> =
                raw.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
            let comm = fs::read_to_string(e.path().join("comm")).ok()?.trim().to_owned();
            Some((pid, comm, argv))
        })
        .collect()
}

pub fn signal(pid: i32, sig: i32) {
    // SAFETY: kill(2) has no memory effects on this process.
    unsafe { libc::kill(pid, sig) };
}

pub fn pids_of(comm: &str) -> Vec<i32> {
    processes().into_iter().filter(|p| p.1 == comm).map(|p| p.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stuck_programs_are_closed() {
        let start = Instant::now();
        let limit = Duration::from_millis(200);
        assert!(!quiet_for(limit, "sleep", &["30"]));
        // Also one that closes its output and stays, and one that never stops writing.
        for script in ["exec >&-; sleep 30", "yes"] {
            let e = run_for(limit, command("sh", &["-c", script]).stdout(Stdio::piped())).err().unwrap();
            assert_eq!(e, "sh no responde");
        }
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn both_outputs_are_read() {
        let mut c = command("sh", &["-c", "head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2; exit 3"]);
        let d = run_for(LIMIT, c.stdout(Stdio::piped()).stderr(Stdio::piped())).unwrap();
        assert_eq!((d.stdout.len(), d.stderr.len(), d.status.code()), (300_000, 300_000, Some(3)));
        assert_eq!(output("echo", &[" a b "]).as_deref(), Some("a b"));
        assert_eq!((output("false", &[]), output("no-existe-liminal", &[])), (None, None));
    }
}
