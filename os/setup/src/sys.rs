//! Running programs, always with the log of what was run and never with a password in it.
use crate::Res;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub const LOG: &str = "/var/log/liminal-setup.log";

pub fn log(text: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(LOG) {
        let _ = writeln!(f, "{text}");
    }
}

/// Runs it and returns what it printed. The error is its last lines.
pub fn cmd(program: &str, args: &[&str]) -> Res<String> {
    with_input(program, args, None)
}

/// `input` is not logged.
pub fn with_input(program: &str, args: &[&str], input: Option<&str>) -> Res<String> {
    log(&format!("$ {program} {}", args.join(" ")));
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        pipe.write_all(text.as_bytes()).map_err(|e| format!("{program}: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("{program}: {e}"))?;
    let (o, e) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    log(&format!("{o}{e}"));
    if out.status.success() {
        return Ok(o.into_owned());
    }
    let lines: Vec<&str> = e.lines().chain(o.lines()).filter(|l| !l.trim().is_empty()).collect();
    Err(format!("{program}: {}", lines[lines.len().saturating_sub(4)..].join("\n")))
}

pub fn write(path: &Path, text: &str) -> Res {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}
