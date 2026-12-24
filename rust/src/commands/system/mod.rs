//! `system …`: what the pages of the settings window ask for and change. Everything is JSON, for the
//! interface. Changes go through the official service of each thing, which asks for permission by itself.
use crate::{cli, util::*};
use std::{
    process::{Command, Stdio},
    time::Duration,
};

mod about;
mod alarm;
mod apps;
mod backup;
mod bluetooth;
mod calendar;
mod check;
mod displays;
mod encryption;
mod fingerprint;
mod firewall;
pub mod firmware;
mod games;
mod graphics;
mod health;
mod hotspot;
pub use games::steam_language;
mod input;
mod kernel;
mod locale;
mod network;
pub mod power;
mod printers;
mod reader;
mod report;
mod scanner;
mod secure_boot;
mod storage;
mod time;
mod users;

/// Also for the file manager, which finds servers in the same way.
pub use printers::unescape as avahi_text;

pub use apps::default_command;

pub const TABLES: &[&[cli::Command]] = &[
    time::COMMANDS,
    alarm::COMMANDS,
    calendar::COMMANDS,
    network::COMMANDS,
    hotspot::COMMANDS,
    bluetooth::COMMANDS,
    displays::COMMANDS,
    input::COMMANDS,
    power::COMMANDS,
    users::COMMANDS,
    fingerprint::COMMANDS,
    locale::COMMANDS,
    apps::COMMANDS,
    storage::COMMANDS,
    health::COMMANDS,
    encryption::COMMANDS,
    firewall::COMMANDS,
    firmware::COMMANDS,
    backup::COMMANDS,
    printers::COMMANDS,
    scanner::COMMANDS,
    games::COMMANDS,
    graphics::COMMANDS,
    reader::COMMANDS,
    about::COMMANDS,
    kernel::COMMANDS,
    secure_boot::COMMANDS,
    report::COMMANDS,
    check::COMMANDS,
];

/// The few changes that no service of the system offers. polkit asks for permission for each one,
/// with its own text, and the program that runs as root only knows how to do those.
const ADMIN: &str = "/usr/lib/liminal/liminal-admin";

fn admin(args: &[&str]) -> Res<String> {
    admin_with(args, "", CHANGE)
}

/// Enough to type the password and for a change that is almost immediate.
const CHANGE: Duration = Duration::from_secs(600);

/// For those that download: they have their own limits, and it is no use to stop waiting for them.
fn admin_slow(args: &[&str]) -> Res<String> {
    admin_with(args, "", Duration::from_secs(86_400))
}

/// `input` arrives through its standard input: the arguments can be seen by any program.
fn admin_with(args: &[&str], input: &str, limit: Duration) -> Res<String> {
    if !is_exec(std::path::Path::new(ADMIN)) {
        return Err(format!("falta {ADMIN}: actualiza el paquete liminal"));
    }
    let (reader, mut writer) = std::io::pipe().map_err(|e| format!("pkexec: {e}"))?;
    // It fits in the pipe: nobody has to be reading yet.
    std::io::Write::write_all(&mut writer, input.as_bytes()).map_err(|e| format!("pkexec: {e}"))?;
    drop(writer);
    let mut c = Command::new("pkexec");
    c.arg(ADMIN).args(args).stdin(reader).stdout(Stdio::piped()).stderr(Stdio::piped());
    let done = run_for(limit, &mut c)?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_owned();
    match done.status.code() {
        Some(0) => Ok(text(&done.stdout)),
        Some(126 | 127) => Err(crate::util::DENIED.into()),
        _ => Err(text(&done.stderr).trim_start_matches("liminal-admin: ").to_owned()),
    }
}

/// A QR code as rows of ones and zeros. It is made here, and the text goes through a pipe: it always carries a secret.
fn qr(text: &str) -> Res<Vec<String>> {
    let mut child = Command::new("qrencode")
        .args(["-t", "ASCII", "-m", "0", "-l", "M", "-o", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("qrencode: {e}"))?;
    use std::io::Write;
    child.stdin.take().ok_or("qrencode sin entrada")?.write_all(text.as_bytes()).map_err(|e| format!("qrencode: {e}"))?;
    let out = child.wait_with_output().map_err(|e| format!("qrencode: {e}"))?;
    // Every module is two characters wide.
    let rows: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.as_bytes().chunks(2).map(|c| if c[0] == b'#' { '1' } else { '0' }).collect())
        .collect();
    if rows.is_empty() {
        return Err("no se ha podido crear el código QR".into());
    }
    Ok(rows)
}
