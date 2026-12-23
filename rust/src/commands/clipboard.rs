//! `clipboard`: the history of what is copied, which `cliphist` keeps. Each thing has a number, and that is all that
//! travels in the orders: never what was copied.
use crate::{
    cli::{Args, Command},
    util::*,
};
use std::{path::Path, process::Stdio, time::Duration};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "clipboard store",
        about: "Guarda en el historial lo que llega por la entrada estándar y avisa a la interfaz; lo llama wl-paste",
        needs: &["cliphist", "wl-paste"],
        run: |_| store(),
        ..Command::BASE
    },
    Command {
        name: "clipboard copy",
        args: "<número>",
        about: "Vuelve a copiar algo del historial",
        needs: &["cliphist", "wl-copy"],
        notify: true,
        run: |a| again(&a.rest[0]).map(|()| 0),
        ..Command::BASE
    },
    Command {
        name: "clipboard paste",
        args: "<número...>",
        about: "Copia y pega varias cosas del historial, una tras otra",
        needs: &["ydotool"],
        notify: true,
        run: paste,
        ..Command::BASE
    },
    Command {
        name: "clipboard decode",
        args: "<número> <archivo>",
        about: "Guarda algo del historial en un archivo, si no está ya",
        run: |a| {
            let to = Path::new(&a.rest[1]);
            if !to.is_file() {
                write(to, decode(&a.rest[0])?)?;
            }
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "clipboard delete",
        args: "<número>",
        about: "Borra algo del historial",
        run: |a| {
            let line = format!("{}\t", number(&a.rest[0])?);
            feed(Duration::from_secs(15), "cliphist", &["delete"], line.as_bytes()).map(|_| 0)
        },
        ..Command::BASE
    },
];

fn store() -> Res<i32> {
    // It inherits the input, and the variable where wl-paste says that it is a password.
    let mut c = std::process::Command::new("cliphist");
    let done = run_for(Duration::from_secs(60), c.arg("store").stdout(Stdio::null()))?;
    if done.status.success() {
        shell_call(&["cliphistService", "update"]);
    }
    Ok(done.status.code().unwrap_or(1))
}

fn number(text: &str) -> Res<u64> {
    text.parse().map_err(|_| format!("no es un número del historial: {text}"))
}

fn decode(id: &str) -> Res<Vec<u8>> {
    feed(Duration::from_secs(15), "cliphist", &["decode", &number(id)?.to_string()], b"")
        .map_err(|_| "ya no está en el historial".into())
}

fn again(id: &str) -> Res {
    let data = decode(id)?;
    to_clipboard(&data, kind(&data))
}

/// Only pictures and text are kept. Some pictures are known by two letters, such as «BM», which also start a text.
fn kind(data: &[u8]) -> &'static str {
    if std::str::from_utf8(data).is_ok_and(|t| !t.contains('\0')) {
        return "text/plain";
    }
    image::guess_format(data).map_or("text/plain", |f| f.to_mime_type())
}

fn paste(a: Args) -> Res<i32> {
    // What is copied takes a moment to reach the window, and the window another one to read it.
    let pause = || std::thread::sleep(Duration::from_millis(50));
    for id in &a.rest {
        again(id)?;
        pause();
        // Control and V.
        if !quiet("ydotool", &["key", "-d", "1", "29:1", "47:1", "47:0", "29:0"]) {
            return Err("ydotool no ha podido pulsar las teclas".into());
        }
        pause();
    }
    Ok(0)
}

/// Copies what is chosen in a list of `fuzzel`, for when the interface does not answer.
pub fn choose() -> Res<i32> {
    let list = output("cliphist", &["list"]).ok_or("no se puede leer el historial")?;
    let mut c = std::process::Command::new("fuzzel");
    c.args(["--match-mode", "fzf", "--dmenu"]).stdin(input(list.as_bytes())?).stdout(Stdio::piped());
    let out = c.output().map_err(|e| format!("fuzzel: {e}"))?;
    let line = String::from_utf8_lossy(&out.stdout).into_owned();
    match line.split_once('\t') {
        Some((id, _)) if out.status.success() => again(id).map(|()| 0),
        _ => Ok(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_copied_says_what_it_is() {
        assert_eq!(kind(b"\x89PNG\r\n\x1a\n...."), "image/png");
        assert_eq!(kind(b"BM\x9a\0\0\0\0\0\0\0"), "image/bmp");
        for text in ["<html>hola", "", "ñ", "BMW o tren", "P1 y P3", "GIF89a"] {
            assert_eq!(kind(text.as_bytes()), "text/plain", "{text}");
        }
    }

    #[test]
    fn only_numbers_reach_the_history() {
        assert_eq!(number("12"), Ok(12));
        assert!(["", "-1", "1 2", "1\t", "$(x)"].iter().all(|n| number(n).is_err()));
    }
}
