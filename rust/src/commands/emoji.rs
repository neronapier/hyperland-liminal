//! `emoji`: chooses an emoji without the shell's own search.
use crate::{
    cli::{Args, Command},
    util::*,
};
use std::{fs, io::Write, process::Stdio};

pub const COMMANDS: &[Command] = &[Command {
    name: "emoji",
    args: "[type|copy|both]",
    about: "Elige un emoji y lo escribe (type), lo copia (copy) o las dos cosas (both)",
    needs: &["fuzzel", "wl-copy", "wtype"],
    notify: true,
    run: emoji,
    ..Command::BASE
}];

fn emoji(a: Args) -> Res<i32> {
    choose(a.arg(0).unwrap_or("type"))
}

pub fn choose(mode: &str) -> Res<i32> {
    if !["type", "copy", "both"].contains(&mode) {
        return Err(format!("modo desconocido: {mode} (type, copy o both)"));
    }
    let file = shell_dir().join("assets/emojis.txt");
    let text = fs::read_to_string(&file).map_err(|e| fail(&file, e))?;
    let data = text.split_once("### DATA ###\n").map_or(text.as_str(), |t| t.1);
    let mut child = std::process::Command::new("fuzzel")
        .args(["--match-mode", "fzf", "--dmenu"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("fuzzel: {e}"))?;
    // Closing it before reading everything (Escape) is not a failure.
    let _ = child.stdin.take().expect("es un pipe").write_all(data.as_bytes());
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Ok(out.status.code().unwrap_or(1));
    }
    let line = String::from_utf8_lossy(&out.stdout);
    let emoji = line.trim_end_matches('\n').split(' ').next().unwrap_or("");
    let typed = mode != "copy" && quiet("wtype", &[emoji]);
    if (typed && mode == "type") || quiet("wl-copy", &[emoji]) {
        return Ok(0);
    }
    Err("no se pudo escribir ni copiar el emoji".into())
}
