//! The screen reader: Orca, which is not included because it takes about 30 MB to download and few people need it.
use crate::{cli::Command, util::*};
use serde_json::json;
use std::time::Duration;

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system reader",
        about: "Si el lector de pantalla está instalado, encendido y en marcha, en JSON",
        run: |_| answer(&json!({ "installed": installed(), "on": on(), "running": running(&["orca"]) })),
        ..Command::BASE
    },
    Command {
        name: "system reader set",
        args: "<on|off>",
        about: "Enciende o apaga el lector de pantalla, ahora y en las próximas sesiones",
        notify: true,
        run: |a| set(on_off(&a.rest[0])?),
        ..Command::BASE
    },
    Command {
        name: "system reader toggle",
        about: "Lo cambia; si no está instalado, abre la página que lo instala",
        notify: true,
        run: |_| {
            if installed() {
                return set(!running(&["orca"]));
            }
            detach("liminal", &["settings", "accessibility"]);
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system reader start",
        about: "Al empezar la sesión: lo abre si se dejó encendido",
        run: |_| {
            if installed() && on() {
                start();
            }
            Ok(0)
        },
        ..Command::BASE
    },
];

const SCHEMA: &str = "org.gnome.desktop.a11y.applications";
const KEY: &str = "screen-reader-enabled";

fn installed() -> bool {
    which("orca").is_some()
}

fn on() -> bool {
    output("gsettings", &["get", SCHEMA, KEY]).is_some_and(|v| v.trim() == "true")
}

fn start() -> bool {
    if running(&["orca"]) {
        return true;
    }
    // One that came from another session may have stopped answering, even to SIGTERM, and Orca would wait for it in silence.
    // It opens on its own as soon as someone wants to speak. The kernel cuts its name.
    pids_of("speech-dispatch").into_iter().for_each(|p| signal(p, libc::SIGKILL));
    detach("orca", &[])
}

fn set(on: bool) -> Res<i32> {
    if on && !installed() {
        return Err("el lector de pantalla no está instalado".into());
    }
    // Other desktops look at the same setting.
    if !quiet("gsettings", &["set", SCHEMA, KEY, if on { "true" } else { "false" }]) {
        return Err("no se ha podido guardar el ajuste".into());
    }
    if on {
        return if start() { Ok(0) } else { Err("el lector de pantalla no se abre".into()) };
    }
    // It says goodbye, and tells the programs that nobody listens any more.
    pids_of("orca").into_iter().for_each(|p| signal(p, libc::SIGTERM));
    for _ in 0..30 {
        if !running(&["orca"]) {
            return Ok(0);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    pids_of("orca").into_iter().for_each(|p| signal(p, libc::SIGKILL));
    Ok(0)
}
