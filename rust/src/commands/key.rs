//! `key`: what a shortcut does when the interface does not answer. If it does, it already attends to the same keys.
use super::{clipboard, emoji};
use crate::{
    cli::{self, Args, Command},
    util::*,
};
use std::env;

pub const COMMANDS: &[Command] = &[Command {
    name: "key",
    args: "<atajo>",
    about: "Lo que hace un atajo cuando la interfaz no responde: search, clipboard, emoji, session, wallpaper, copy…",
    needs: &["fuzzel", "wlogout", "brightnessctl"],
    notify: true,
    run: key,
    ..Command::BASE
}];

fn key(a: Args) -> Res<i32> {
    let what = a.rest[0].as_str();
    let code = |done: bool| Ok(i32::from(!done));
    match what {
        // These two are not attended by the interface on its own: it has to be asked.
        "search" => return if shell_call(&["search", "toggle"]) { Ok(0) } else { menu(|| code(detach("fuzzel", &[]))) },
        "brightness-up" | "brightness-down" => {
            let (order, step) = if what.ends_with("up") { ("increment", "5%+") } else { ("decrement", "5%-") };
            return code(shell_call(&["brightness", order]) || quiet("brightnessctl", &["set", step]));
        }
        "restart" => return restart(),
        "clipboard" | "emoji" | "session" | "wallpaper" | "copy" | "search-region" | "text" | "record" => {}
        _ => return Err(format!("no existe el atajo «{what}»")),
    }
    if shell_call(&["TEST_ALIVE"]) {
        return Ok(0);
    }
    let run = |line: &[&str]| Ok(cli::run(line.iter().map(|w| (*w).to_owned()).collect()));
    match what {
        "clipboard" => menu(clipboard::choose),
        "emoji" => menu(|| emoji::choose("copy")),
        "session" if end("wlogout") => Ok(0),
        "session" => code(detach("wlogout", &["-p", "layer-shell"])),
        "wallpaper" => run(&["wallpaper"]),
        // Someone is already choosing a region.
        _ if running(&["slurp"]) => Ok(0),
        "copy" => run(&["shot", "region", "copy"]),
        "text" => run(&["shot", "region", "text"]),
        "search-region" => run(&["shot", "region", "search"]),
        _ => run(&["record"]),
    }
}

/// The same key closes the menu.
fn menu(open: impl FnOnce() -> Res<i32>) -> Res<i32> {
    if end("fuzzel") { Ok(0) } else { open() }
}

fn end(program: &str) -> bool {
    let all = pids_of(program);
    all.iter().for_each(|p| signal(*p, libc::SIGTERM));
    !all.is_empty()
}

fn restart() -> Res<i32> {
    for program in ["ydotool", "qs", "quickshell"] {
        end(program);
    }
    let name = env::var("qsConfig").unwrap_or_else(|_| "ii".into());
    if detach("qs", &["-c", &name]) { Ok(0) } else { Err("no se ha podido abrir la interfaz".into()) }
}
