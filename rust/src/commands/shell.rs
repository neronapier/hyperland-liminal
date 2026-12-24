//! `shell`: opens the interface and stays with it. Without it there is no bar, no notifications and no way of unlocking the screen,
//! so if it goes away and nobody has asked for it, it comes back.
use crate::{
    cli::{Command, flag},
    util::*,
};
use serde_json::Value;
use std::{
    env,
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{net::UnixStream, process::ExitStatusExt},
    },
    path::PathBuf,
    process::{Child, ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "shell",
        about: "Abre la interfaz y, si se cierra por un fallo, vuelve a abrirla",
        options: &[flag(&["--check"], "solo si no queda nadie que lo haga y hace falta")],
        needs: &["qs"],
        run: |a| if a.flag("--check") && !abandoned() { Ok(0) } else { shell() },
        ..Command::BASE
    },
    Command {
        name: "lock orphan",
        about: "Si la sesión está bloqueada y ya no hay nada que pida la contraseña; responde con el código de salida",
        run: |_| Ok(i32::from(!locked())),
        ..Command::BASE
    },
];

/// More often than this, it does not open because of something that opening it again does not fix.
const TIMES: usize = 4;
const WITHIN: Duration = Duration::from_secs(60);
const LAST: i64 = i32::MAX as i64;

/// Whoever watches the interface keeps this file locked, with a word inside. If it leaves on purpose, it takes the word away.
fn mark() -> Option<File> {
    File::options().read(true).write(true).create(true).truncate(false).open(runtime_file("shell")).ok()
}

/// Neither the interface nor who opens it again: they have been killed, or closed with the screen locked.
fn abandoned() -> bool {
    // Who watches needs a moment to open it again, and so does the shortcut that does it.
    std::thread::sleep(Duration::from_secs(1));
    let Some(mut f) = mark() else { return locked() };
    let mut word = String::new();
    // If it is locked, someone is there.
    f.try_lock().is_ok() && compositor() && (f.read_to_string(&mut word).is_ok_and(|_| !word.is_empty()) || locked())
}

fn shell() -> Res<i32> {
    // Without the file it cannot be told if someone is there, but the interface has to open anyway.
    let Some(mut mark) = mark() else { return watch_over() };
    // The previous one may be just leaving. If it stays, two would open two interfaces.
    let free = (0..60).any(|n| {
        std::thread::sleep(Duration::from_millis(if n == 0 { 0 } else { 50 }));
        mark.try_lock().is_ok()
    });
    if !free {
        return Ok(0);
    }
    let _ = mark.set_len(0).and_then(|()| mark.write_all(b"open"));
    let end = watch_over();
    let _ = mark.set_len(0);
    end
}

fn watch_over() -> Res<i32> {
    let name = env::var("qsConfig").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "ii".into());
    let mut falls: Vec<Instant> = vec![];
    super::apps::flatpak::prepare();
    loop {
        let mut c = std::process::Command::new("qs");
        // Its own handler opens a window in English that offers to report it, and there is nothing to do: it is opened again here.
        // Without it, the kernel gives the fall to systemd, which keeps it: `coredumpctl info quickshell`.
        c.env("QS_DISABLE_CRASH_HANDLER", "1");
        let mut child = c.args(["-c", &name]).stdin(Stdio::null()).spawn().map_err(|e| format!("qs: {e}"))?;
        watch(&child);
        let end = child.wait().map_err(|e| e.to_string())?;
        // Closed on purpose, but with the screen locked nobody could come back in.
        if asked(end) && !locked() {
            return Ok(0);
        }
        // When the session ends, the compositor goes first.
        std::thread::sleep(Duration::from_millis(500));
        if !compositor() {
            return Ok(0);
        }
        eprintln!("liminal shell: {end}");
        if !again(&mut falls, Instant::now()) {
            break;
        }
    }
    if locked() && detach("hyprlock", &[]) {
        // Not before it covers the screen.
        std::thread::sleep(Duration::from_millis(1500));
        let back = go_back(&monitors());
        if !back.is_empty() {
            quiet("hyprctl", &["--batch", &back.join("; ")]);
        }
    }
    let text = tr("The interface closes as soon as it opens. Ctrl+Super+R tries again");
    quiet("hyprctl", &["notify", "3", "15000", "0", &text]);
    Err("la interfaz se cierra nada más abrirse".into())
}

/// Returns when it closes or is closed. The compositor throws out whoever takes too long to listen («error in client
/// communication»), and Qt then stays waiting for itself: a process that is alive, with nothing on the screen.
fn watch(child: &Child) {
    let pid = child.id() as libc::pid_t;
    // SAFETY: a system call without pointers; it gives a new descriptor or an error.
    let Some(process) = owned(unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) }) else { return };
    let Some(screen) = (0..150).find_map(|_| {
        // It connects a moment after starting.
        if ready(&[(process.as_raw_fd(), libc::POLLIN)], 200) {
            return Some(None);
        }
        connection(pid, &process).map(Some)
    }) else {
        return;
    };
    let Some(screen) = screen else { return };
    let ends = (process.as_raw_fd(), libc::POLLIN);
    // Being closed is always told, even without asking for it.
    ready(&[ends, (screen.as_raw_fd(), 0)], -1);
    // While this one is open, the compositor does not know that the other has gone.
    drop(screen);
    if ready(&[ends], 3000) {
        return;
    }
    // With a fall, what it was doing is kept. At the end of the session there is nothing to look into.
    let signal = if compositor() { libc::SIGABRT } else { libc::SIGKILL };
    // SAFETY: it is a child that nobody has waited for yet, so the number is still its own.
    unsafe { libc::kill(pid, signal) };
}

fn owned(fd: libc::c_long) -> Option<OwnedFd> {
    // SAFETY: the kernel has just given it, and nobody else has it.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// Whether something happens to one of them before that many milliseconds; with -1, it waits for as long as needed.
fn ready(what: &[(RawFd, libc::c_short)], wait: libc::c_int) -> bool {
    let mut list: Vec<_> = what.iter().map(|&(fd, events)| libc::pollfd { fd, events, revents: 0 }).collect();
    loop {
        // SAFETY: the list lives longer than the call, and its length is the real one.
        let n = unsafe { libc::poll(list.as_mut_ptr(), list.len() as libc::nfds_t, wait) };
        if n >= 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return n > 0;
        }
    }
}

/// A copy of its connection with the compositor: the first one, which is the one of its windows.
fn connection(pid: libc::pid_t, process: &OwnedFd) -> Option<OwnedFd> {
    let mut all: Vec<RawFd> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .ok()?
        .flatten()
        .filter(|f| std::fs::read_link(f.path()).is_ok_and(|to| to.to_string_lossy().starts_with("socket:")))
        .filter_map(|f| f.file_name().to_str()?.parse().ok())
        .collect();
    all.sort_unstable();
    let path = display()?;
    all.into_iter().find_map(|fd| {
        // SAFETY: a system call without pointers; it gives a new descriptor or an error.
        let copy = owned(unsafe { libc::syscall(libc::SYS_pidfd_getfd, process.as_raw_fd(), fd, 0) })?;
        let stream = UnixStream::from(copy);
        (stream.peer_addr().ok()?.as_pathname()? == path).then(|| OwnedFd::from(stream))
    })
}

/// Someone has closed it: with its own order, or with the shortcut that opens it again.
fn asked(end: ExitStatus) -> bool {
    end.success() || end.signal().is_some_and(|s| [libc::SIGTERM, libc::SIGINT, libc::SIGHUP].contains(&s))
}

fn again(falls: &mut Vec<Instant>, now: Instant) -> bool {
    falls.retain(|f| now.duration_since(*f) < WITHIN);
    falls.push(now);
    falls.len() < TIMES
}

fn display() -> Option<PathBuf> {
    let display = env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
    // With a whole path, it is the one that counts.
    Some(PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join(display))
}

fn compositor() -> bool {
    display().is_some_and(|d| UnixStream::connect(d).is_ok())
}

fn locked() -> bool {
    hyprland("locked")["locked"] == true && !running(&["hyprlock"])
}

/// While it is locked, the interface leaves each screen in a workspace with nothing (`Lock.qml`): the last one less the one there was.
fn go_back(monitors: &[Value]) -> Vec<String> {
    let hidden = |m: &Value| m["activeWorkspace"]["id"].as_i64().filter(|id| *id > LAST / 2).map(|id| LAST - id);
    let all = monitors.iter().filter_map(|m| Some((m["name"].as_str()?, hidden(m)?)));
    all.map(|(name, id)| {
        format!("dispatch hl.dsp.focus({{monitor={}}}); dispatch hl.dsp.focus({{workspace={id}}})", Value::from(name))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fall_opens_it_again() {
        for wanted in [0, libc::SIGTERM, libc::SIGINT] {
            assert!(asked(ExitStatus::from_raw(wanted)), "{wanted}");
        }
        // Codes 1 and 255, a failure in its memory and the kernel without any left.
        for fall in [1 << 8, 255 << 8, libc::SIGSEGV, libc::SIGABRT, libc::SIGKILL] {
            assert!(!asked(ExitStatus::from_raw(fall)), "{fall}");
        }
    }

    #[test]
    fn nobody_stays_in_the_hidden_workspace() {
        let m = |name, id| serde_json::json!({ "name": name, "activeWorkspace": { "id": id } });
        assert!(go_back(&[m("DP-1", 3)]).is_empty());
        assert_eq!(
            go_back(&[m("DP-1", 3), m("DP-2", LAST - 4)]),
            ["dispatch hl.dsp.focus({monitor=\"DP-2\"}); dispatch hl.dsp.focus({workspace=4})"]
        );
    }

    #[test]
    fn it_does_not_insist_forever() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut falls = vec![];
        assert_eq!([0, 1, 2, 3].map(|s| again(&mut falls, at(s))), [true, true, true, false]);
        // One now and then does not add up.
        let mut falls = vec![];
        assert!((0..20).all(|n| again(&mut falls, at(n * 30))));
    }
}
