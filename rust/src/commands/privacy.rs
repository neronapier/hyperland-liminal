//! `privacy watch`: what PipeWire does not know about who is watching. Most programs open the camera on their own, and our
//! recordings take the screen straight from the compositor.
use super::record;
use crate::{cli::Command, util::*};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ffi::CString,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::Path,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[Command {
    name: "privacy watch",
    about: "Dice en JSON qué programas usan la cámara y si se graba la pantalla, cada vez que cambia",
    run: |_| watch(),
    ..Command::BASE
}];

/// They open the cameras on behalf of others, and the interface already asks them.
const GO_BETWEEN: &[&str] = &["pipewire", "wireplumber"];

/// Without asking every so often: the kernel says when a camera is opened and when the file of the recording changes.
fn watch() -> Res<i32> {
    let last_error = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
    // SAFETY: it only creates a descriptor, whose owner is the `File` from here on.
    let notify = match unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) } {
        n if n < 0 => return Err(last_error("inotify")),
        n => unsafe { File::from_raw_fd(n) },
    };
    let add = |path: &Path, events: u32| {
        let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else { return false };
        // SAFETY: the text ends in zero and the descriptor is ours.
        unsafe { libc::inotify_add_watch(notify.as_raw_fd(), path.as_ptr(), events) >= 0 }
    };
    let state = record::state_file();
    let (Some(folder), Some(name)) = (state.parent(), state.file_name()) else {
        return Err("falta la carpeta de la sesión".into());
    };
    if !add(folder, libc::IN_MOVED_TO | libc::IN_DELETE) {
        return Err(last_error(&folder.display().to_string()));
    }
    // ATTRIB: the permission to use it arrives after the camera.
    if !add(Path::new("/dev"), libc::IN_CREATE | libc::IN_ATTRIB) {
        return Err(last_error("/dev"));
    }
    let mut out = std::io::stdout();
    let mut told = Value::Null;
    let mut look = true;
    loop {
        let recording = recording(&state);
        if look {
            cameras().iter().for_each(|c| {
                add(c, libc::IN_OPEN | libc::IN_CLOSE);
            });
            let now = json!({
                "cameras": watching(Path::new("/proc")),
                "recording": recording.as_ref().map(|r| &r.0),
            });
            if now != told {
                if writeln!(out, "{now}").and_then(|()| out.flush()).is_err() {
                    return Ok(0);
                }
                told = now;
            }
        }
        let wait = |fd, events| libc::pollfd { fd, events, revents: 0 };
        let recorder = recording.as_ref().map_or(-1, |r| r.1.as_raw_fd());
        // A negative descriptor is skipped.
        let mut all = [wait(notify.as_raw_fd(), libc::POLLIN), wait(out.as_raw_fd(), 0), wait(recorder, libc::POLLIN)];
        // SAFETY: the list is given with its length.
        if unsafe { libc::poll(all.as_mut_ptr(), all.len() as libc::nfds_t, -1) } < 0 {
            match std::io::Error::last_os_error() {
                e if e.kind() == ErrorKind::Interrupted => continue,
                e => return Err(format!("poll: {e}")),
            }
        }
        // The interface has gone.
        if all[1].revents != 0 {
            return Ok(0);
        }
        // Its file may stay behind, but whoever recorded is not there any more.
        look = all[2].revents != 0;
        if all[0].revents != 0 {
            look |= matters(&notify, name.as_encoded_bytes());
        }
        if look {
            // Programs open every camera for a moment to know what there is, and that is not using them.
            std::thread::sleep(Duration::from_millis(250));
            matters(&notify, name.as_encoded_bytes());
        }
    }
}

/// Reads everything that has happened. The folder of the session is also of others, and so is `/dev`.
fn matters(mut notify: &File, state: &[u8]) -> bool {
    const HEAD: usize = size_of::<libc::inotify_event>();
    let mut buf = [0; 8192];
    let mut found = false;
    while let Ok(n @ 1..) = notify.read(&mut buf) {
        let mut data = &buf[..n];
        while data.len() >= HEAD {
            // SAFETY: there are enough bytes, and it does not matter how they are aligned.
            let e: libc::inotify_event = unsafe { std::ptr::read_unaligned(data.as_ptr().cast()) };
            let end = (HEAD + e.len as usize).min(data.len());
            let name = data[HEAD..end].split(|b| *b == 0).next().unwrap_or_default();
            // Without a name it is one of the cameras.
            found |= name.is_empty() || name == state || name.starts_with(b"video");
            data = &data[end..];
        }
    }
    found
}

/// What is being recorded, and the process that does it, which can be waited for.
fn recording(file: &Path) -> Option<(Value, OwnedFd)> {
    let state = read_json(file)?;
    let pid = i32::try_from(state["pid"].as_i64()?).ok()?;
    let comm = fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    if comm.trim_end() != record::RECORDER {
        return None;
    }
    // SAFETY: a system call that only creates a descriptor, which nobody else has.
    let fd = unsafe {
        match libc::syscall(libc::SYS_pidfd_open, pid, 0) {
            n if n < 0 => return None,
            n => OwnedFd::from_raw_fd(n as i32),
        }
    };
    Some((json!({ "since": state["since"], "sound": state["sound"], "mic": state["mic"] }), fd))
}

fn cameras() -> Vec<std::path::PathBuf> {
    let all = fs::read_dir("/dev").into_iter().flatten().flatten();
    all.filter(|e| is_camera(Path::new(&e.path()))).map(|e| e.path()).collect()
}

fn is_camera(p: &Path) -> bool {
    let number = p.to_str().and_then(|p| p.strip_prefix("/dev/video"));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The programs of this user that have a camera open.
fn watching(proc: &Path) -> BTreeSet<String> {
    let has = |p: &Path| {
        let all = fs::read_dir(p.join("fd")).into_iter().flatten().flatten();
        all.filter_map(|e| fs::read_link(e.path()).ok()).any(|to| is_camera(&to))
    };
    let name = |p: &Path| {
        let program = fs::read_link(p.join("exe")).ok().and_then(|e| Some(e.file_name()?.to_string_lossy().into_owned()));
        // After an update, the kernel adds this to the ones that were already open.
        program
            .map(|n| n.trim_end_matches(" (deleted)").to_owned())
            .or_else(|| Some(fs::read_to_string(p.join("comm")).ok()?.trim().into()))
    };
    let all = fs::read_dir(proc).into_iter().flatten().flatten().map(|e| e.path());
    let all = all.filter(|p| p.file_name().is_some_and(|n| n.as_encoded_bytes()[0].is_ascii_digit()));
    all.filter(|p| has(p)).filter_map(|p| name(&p)).filter(|n| !GO_BETWEEN.contains(&n.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn it_finds_who_has_the_camera_open() {
        let dir = std::env::temp_dir().join(format!("liminal-privacy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let program = |pid: &str, exe: &str, open: &[&str]| {
            fs::create_dir_all(dir.join(pid).join("fd")).unwrap();
            symlink(exe, dir.join(pid).join("exe")).unwrap();
            open.iter().enumerate().for_each(|(n, to)| symlink(to, dir.join(pid).join("fd").join(n.to_string())).unwrap());
        };
        program("10", "/usr/lib/firefox/firefox (deleted)", &["/dev/null", "/dev/video0"]);
        program("11", "/usr/lib/firefox/firefox", &["/dev/video0"]);
        program("12", "/usr/bin/wireplumber", &["/dev/video0"]);
        program("13", "/usr/bin/mpv", &["/home/alberto/dev/video0", "/dev/videoscaler", "/dev/snd/pcmC0D0c"]);
        assert_eq!(watching(&dir), BTreeSet::from(["firefox".to_owned()]));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_left_behind_is_not_a_recording() {
        let file = std::env::temp_dir().join(format!("liminal-recording-{}", std::process::id()));
        assert!(recording(&file).is_none());
        // Someone else has that number now.
        fs::write(&file, json!({ "pid": std::process::id(), "since": 1, "sound": true, "mic": true }).to_string()).unwrap();
        assert!(recording(&file).is_none());
        fs::remove_file(&file).unwrap();
    }
}
