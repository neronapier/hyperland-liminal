//! `shell`: opens the interface and stays with it. Without it there is no bar, no notifications and no way of unlocking the screen,
//! so if it goes away and nobody has asked for it, it comes back.
use crate::{cli::Command, util::*};
use serde_json::Value;
use std::{
    env,
    os::unix::{net::UnixStream, process::ExitStatusExt},
    path::PathBuf,
    process::{ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub const COMMANDS: &[Command] = &[Command {
    name: "shell",
    about: "Abre la interfaz y, si se cierra por un fallo, vuelve a abrirla",
    needs: &["qs"],
    run: |_| shell(),
    ..Command::BASE
}];

/// More often than this, it does not open because of something that opening it again does not fix.
const TIMES: usize = 4;
const WITHIN: Duration = Duration::from_secs(60);
const LAST: i64 = i32::MAX as i64;

fn shell() -> Res<i32> {
    let name = env::var("qsConfig").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "ii".into());
    let mut falls: Vec<Instant> = vec![];
    loop {
        let mut c = std::process::Command::new("qs");
        let mut child = c.args(["-c", &name]).stdin(Stdio::null()).spawn().map_err(|e| format!("qs: {e}"))?;
        if !falls.is_empty() {
            relock();
        }
        let end = child.wait().map_err(|e| e.to_string())?;
        if asked(end) {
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

/// Someone has closed it: with its own order, or with the shortcut that opens it again.
fn asked(end: ExitStatus) -> bool {
    end.success() || end.signal().is_some_and(|s| [libc::SIGTERM, libc::SIGINT, libc::SIGHUP].contains(&s))
}

fn again(falls: &mut Vec<Instant>, now: Instant) -> bool {
    falls.retain(|f| now.duration_since(*f) < WITHIN);
    falls.push(now);
    falls.len() < TIMES
}

fn compositor() -> bool {
    let display = env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
    // With a whole path, it is the one that counts.
    env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| UnixStream::connect(PathBuf::from(d).join(display)).is_ok())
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

/// The screen is still locked, but whoever asked for the password is gone: the new one takes its place.
fn relock() {
    if !locked() {
        return;
    }
    for _ in 0..100 {
        if shell_call(&["lock", "activate"]) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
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
