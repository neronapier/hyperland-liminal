//! Reads and unlocks the login keyring.
use crate::util::*;
use std::{
    io::{IsTerminal, Write},
    process::{Command, Stdio},
    time::Duration,
};

pub fn run(args: Vec<String>) -> Res<i32> {
    match args.first().map(String::as_str) {
        Some("is-unlocked") => Ok(if is_unlocked() { 0 } else { 1 }),
        Some("lookup") => {
            let (text, code) = match search() {
                Search::Found(d) => (d, 0),
                Search::Nothing if is_unlocked() => ("not found".into(), 1),
                _ => ("locked".into(), 2),
            };
            println!("{text}");
            Ok(code)
        }
        Some("unlock") => unlock(),
        _ => Err("uso: liminal keyring is-unlocked|lookup|unlock".into()),
    }
}

enum Search {
    Found(String),
    Nothing,
    Failed,
}

/// The shell starts an empty keyring on `Nothing`, so any doubt must be `Failed` or keys would be lost.
fn search() -> Search {
    let Ok(o) = Command::new("secret-tool").args(["lookup", "application", "illogical-impulse"]).output() else {
        return Search::Failed;
    };
    let text = String::from_utf8_lossy(&o.stdout).trim().to_owned();
    match o.status.code() {
        Some(0) if !text.is_empty() => Search::Found(text),
        Some(1) if text.is_empty() && o.stderr.is_empty() => Search::Nothing,
        _ => Search::Failed,
    }
}

/// The shell's secrets (a JSON text), if there are any and they can be read.
pub fn lookup() -> Option<String> {
    match search() {
        Search::Found(d) => Some(d),
        _ => None,
    }
}

fn is_unlocked() -> bool {
    let locked = output(
        "busctl",
        &[
            "--user",
            "get-property",
            "org.freedesktop.secrets",
            "/org/freedesktop/secrets/collection/login",
            "org.freedesktop.Secret.Collection",
            "Locked",
        ],
    );
    let open = locked.as_deref() == Some("b false");
    eprintln!("Keyring is {}", if open { "unlocked" } else { "locked" });
    open
}

fn daemons() -> Vec<i32> {
    processes()
        .into_iter()
        .filter(|(_, _, argv)| argv.first().is_some_and(|a| a.rsplit('/').next() == Some("gnome-keyring-daemon")))
        .map(|p| p.0)
        .collect()
}

fn unlock() -> Res<i32> {
    if is_unlocked() {
        return Ok(1);
    }
    let password = match std::env::var("UNLOCK_PASSWORD") {
        Ok(p) if !p.is_empty() => p,
        _ => ask_password()?,
    };
    daemons().into_iter().for_each(|p| signal(p, libc::SIGTERM));
    // The new daemon can't take the D-Bus name while the old one is alive.
    for _ in 0..40 {
        if daemons().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut child = Command::new("gnome-keyring-daemon")
        .args(["--daemonize", "--login"])
        .env_remove("UNLOCK_PASSWORD")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("gnome-keyring-daemon: {e}"))?;
    // Taking stdin closes it after writing, which tells the daemon the password is complete.
    child.stdin.take().unwrap().write_all(password.as_bytes()).map_err(|e| e.to_string())?;
    let ok = child.wait().is_ok_and(|s| s.success());
    eprintln!();
    Ok(if ok { 0 } else { 1 })
}

fn ask_password() -> Res<String> {
    let stdin = std::io::stdin();
    eprint!("Login password: ");
    // SAFETY: termios is plain data filled in by tcgetattr before it is used.
    let old = stdin.is_terminal().then(|| unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        libc::tcgetattr(0, &mut t);
        let mut hidden = t;
        hidden.c_lflag &= !libc::ECHO;
        libc::tcsetattr(0, libc::TCSANOW, &hidden);
        t
    });
    let mut s = String::new();
    let read = stdin.read_line(&mut s);
    if let Some(t) = old {
        // SAFETY: restores the settings read above.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) };
    }
    match s.trim_end_matches('\n') {
        p if read.is_ok() && !p.is_empty() => Ok(p.to_owned()),
        _ => Err("sin contraseña".into()),
    }
}
