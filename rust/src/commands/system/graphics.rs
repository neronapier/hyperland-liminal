//! Programs that are always opened with the NVIDIA card in computers with two. The choice is a copy of the entry of the program in
//! the folder of the user, so everything that opens programs respects it, and not only this interface.
use super::apps::{Entry, find, folders, with_key};
use crate::{cards, cli::Command, util::*};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system graphics",
        about: "Si hay una tarjeta NVIDIA aparte y qué programas se abren siempre con ella, en JSON",
        run: |_| {
            refresh()?;
            let on = if available() { chosen() } else { vec![] };
            answer(&json!({"available": available(), "programs": on}))
        },
        ..Command::BASE
    },
    Command {
        name: "system graphics open",
        args: "<programa>",
        about: "Abre un programa con la tarjeta NVIDIA, solo esta vez",
        notify: true,
        run: |a| {
            ready()?;
            let from = program(&a.rest[0])?;
            let text = with_card(&read(&from.file)?, true);
            let (program, args) = Entry::parse(from.id, from.file, &text).and_then(|e| e.command()).ok_or(NO_COMMAND)?;
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            if detach(&program, &args) { Ok(0) } else { Err(NO_COMMAND.into()) }
        },
        ..Command::BASE
    },
    Command {
        name: "system graphics set",
        args: "<programa> <on|off>",
        about: "Abre siempre un programa con la tarjeta NVIDIA, o deja de hacerlo",
        notify: true,
        run: |a| {
            let on = on_off(&a.rest[1])?;
            ready()?;
            set(&program(&a.rest[0])?, on)?;
            Ok(0)
        },
        ..Command::BASE
    },
];

const RUN: &str = "/usr/bin/prime-run";
const NO_COMMAND: &str = "ese programa no dice cómo se abre";
/// The choice, and where the entry comes from if it is a copy.
const CHOICE: &str = "X-Liminal-NVIDIA";
const SOURCE: &str = "X-Liminal-Source";

/// The screen hangs from another card, and its driver is there.
fn available() -> bool {
    is_exec(Path::new(RUN)) && cards::hybrid(&cards::read(Path::new(cards::DEVICES)))
}

fn ready() -> Res {
    if available() { Ok(()) } else { Err("este equipo no tiene una tarjeta NVIDIA aparte, o le falta su controlador".into()) }
}

fn read(file: &Path) -> Res<String> {
    fs::read_to_string(file).map_err(|e| fail(file, e))
}

/// The interface names them without `.desktop`.
fn program(id: &str) -> Res<Entry> {
    find(&format!("{}.desktop", id.trim_end_matches(".desktop"))).ok_or_else(|| "ese programa ya no está instalado".into())
}

fn own() -> PathBuf {
    data().join("applications")
}

/// What an entry says, without the calls to the card in any of its orders, or with them.
fn with_card(text: &str, on: bool) -> String {
    let line = |l: &str| {
        let Some(order) = l.strip_prefix("Exec=") else { return format!("{l}\n") };
        let plain = order.trim_start().trim_start_matches("/usr/bin/").strip_prefix("prime-run ").unwrap_or(order).trim_start();
        if on { format!("Exec={RUN} {plain}\n") } else { format!("Exec={plain}\n") }
    };
    let text: String = text.lines().map(line).collect();
    // Otherwise it would be opened through D-Bus, without looking at its order.
    if on && text.lines().any(|l| l.replace(' ', "") == "DBusActivatable=true") {
        return with_key(&text, "DBusActivatable", Some("false"));
    }
    text
}

fn uses_card(e: &Entry) -> bool {
    match e.get(CHOICE) {
        "" => e.get("Exec").trim_start_matches("/usr/bin/").starts_with("prime-run "),
        choice => choice == "true",
    }
}

/// The entry of the system that a copy hides.
fn original(id: &str) -> Option<Entry> {
    let own = own();
    folders().iter().filter(|d| **d != own).find_map(|d| in_folder(d, id))
}

/// `kde-foto.desktop` may be `kde/foto.desktop`.
fn in_folder(folder: &Path, id: &str) -> Option<Entry> {
    let mut names = vec![folder.join(id)];
    names.extend(id.match_indices('-').map(|(i, _)| folder.join(&id[..i]).join(&id[i + 1..])));
    names.into_iter().find_map(|f| Entry::read(id.to_owned(), f))
}

fn copy(from: &Entry, on: bool, card: bool) -> Res<String> {
    let text = with_card(&read(&from.file)?, on && card);
    let text = with_key(&text, CHOICE, Some(if on { "true" } else { "false" }));
    Ok(with_key(&text, SOURCE, Some(&from.file.to_string_lossy())))
}

fn set(e: &Entry, on: bool) -> Res {
    let mine = own().join(&e.id);
    let copied = !e.get(SOURCE).is_empty();
    if e.file.starts_with(own()) && !copied {
        // An entry of the user: there is nothing behind it to go back to.
        let text = with_card(&read(&e.file)?, on);
        return write(&e.file, with_key(&text, CHOICE, on.then_some("true")));
    }
    let from = original(&e.id).ok_or("ese programa ya no está instalado")?;
    if uses_card(&from) == on {
        return match fs::remove_file(&mine) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(fail(&mine, e)),
            _ => Ok(()),
        };
    }
    write(&mine, copy(&from, on, true)?)
}

fn mine() -> Vec<Entry> {
    let all = fs::read_dir(own()).into_iter().flatten().flatten();
    all.filter_map(|f| Entry::read(f.file_name().to_string_lossy().into_owned(), f.path())).collect()
}

/// The copies follow their program when it is updated, and leave with it. Without the card, they open as always, and
/// the choice is kept.
fn refresh() -> Res {
    let card = available();
    for e in mine() {
        let new = match (e.get(SOURCE).is_empty(), original(&e.id)) {
            (true, _) if e.get(CHOICE) == "true" => with_card(&read(&e.file)?, card),
            (true, _) => continue,
            (false, Some(from)) => copy(&from, e.get(CHOICE) == "true", card)?,
            (false, None) => {
                fs::remove_file(&e.file).map_err(|x| fail(&e.file, x))?;
                continue;
            }
        };
        if new != read(&e.file)? {
            write(&e.file, new)?;
        }
    }
    Ok(())
}

fn chosen() -> Vec<String> {
    let all = super::apps::installed();
    all.iter().filter(|e| uses_card(e)).map(|e| e.id.trim_end_matches(".desktop").to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "[Desktop Entry]\nType=Application\nName=Juego\nExec=/usr/bin/juego %U\nDBusActivatable=true\nActions=nuevo;\n\n[Desktop Action nuevo]\nName=Nuevo\nExec=juego --nuevo\n";

    #[test]
    fn every_order_goes_to_the_card_and_comes_back() {
        let on = with_card(GAME, true);
        assert!(
            on.contains("Exec=/usr/bin/prime-run /usr/bin/juego %U\n") && on.contains("Exec=/usr/bin/prime-run juego --nuevo\n")
        );
        assert!(on.contains("DBusActivatable=false") && !on.contains("DBusActivatable=true"));
        assert_eq!(with_card(&on, true), on);
        assert_eq!(
            with_card(&on, false),
            GAME.replace("DBusActivatable=true\n", "").replace("[Desktop Entry]\n", "[Desktop Entry]\nDBusActivatable=false\n")
        );
        assert_eq!(with_card(GAME, false), GAME);
    }

    #[test]
    fn the_card_goes_inside_the_terminal() {
        let text = with_card("[Desktop Entry]\nType=Application\nName=X\nExec=visor \"a b\"\nTerminal=true\n", true);
        let e = Entry::parse("x.desktop".into(), "x.desktop".into(), &text).unwrap();
        assert_eq!(e.command().unwrap(), ("kitty".into(), ["-1", RUN, "visor", "a b"].map(String::from).to_vec()));
        assert!(uses_card(&e));
    }
}
