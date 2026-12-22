//! `music recognize`: says what is playing.
use crate::{
    cli::{Args, Command, opt},
    util::*,
};
use std::{
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    process::Stdio,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[Command {
    name: "music recognize",
    about: "Reconoce la música que suena y la imprime en JSON",
    options: &[
        opt(&["-i"], "<segundos>", "cada cuánto se pregunta a Shazam (2)"),
        opt(&["-t"], "<segundos>", "cuánto se escucha como máximo (30)"),
        opt(&["-s"], "<monitor|input>", "escucha lo que suena en el equipo (monitor) o el micrófono (input)"),
    ],
    needs: &["songrec", "pactl"],
    run: music,
    ..Command::BASE
}];

fn music(a: Args) -> Res<i32> {
    let interval: f64 = a.number("-i", 2.0)?;
    let wait = Duration::try_from_secs_f64(a.number("-t", 30.0)?).map_err(|e| format!("-t: {e}"))?;
    let device = match a.value("-s").unwrap_or("monitor") {
        "monitor" => output("pactl", &["get-default-sink"]).filter(|s| !s.is_empty()).map(|s| s + ".monitor"),
        "input" => output("pactl", &["get-default-source"]).filter(|s| !s.is_empty()),
        other => return Err(format!("fuente desconocida: {other} (monitor o input)")),
    };
    let sources = output("pactl", &["list", "short", "sources"]).unwrap_or_default();
    let Some(device) = device.filter(|d| sources.lines().any(|l| l.split('\t').nth(1) == Some(d))) else {
        return Err("no se encuentra el dispositivo de sonido".into());
    };

    let mut cmd = std::process::Command::new("songrec");
    cmd.args(["listen", "--audio-device", &device, "--request-interval", &interval.to_string(), "--json", "--disable-mpris"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    // The shell stops us with a signal: songrec must not keep listening after that.
    // SAFETY: prctl is async-signal-safe and touches no memory of ours.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        })
    };
    let mut child = cmd.spawn().map_err(|e| format!("songrec: {e}"))?;
    let pid = child.id() as i32;
    // Killing songrec closes the pipe, which ends the loop below.
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        signal(pid, libc::SIGTERM);
    });
    let found = BufReader::new(child.stdout.take().expect("es un pipe"))
        .lines()
        .map_while(Result::ok)
        .find(|l| l.contains("\"matches\": [") || l.contains("\"matches\":["));
    signal(pid, libc::SIGTERM);
    let _ = child.wait();
    if let Some(l) = found {
        println!("{l}");
    }
    Ok(0)
}
