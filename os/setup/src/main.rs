//! Installer of Liminal OS. The window (`setup.qml`) only asks; everything that touches a disk is here.
//!
//!     liminal-setup data            what can be chosen: disks, languages, keyboards, time zones (JSON)
//!     liminal-setup keys  <layout> [variant]   what each key types, to draw the keyboard
//!     liminal-setup plan  < answers what would be done, without doing it
//!     liminal-setup run   < answers does it; one JSON line per step
//!     liminal-setup cancel          stops it, and waits until the disks are closed
//!     liminal-setup repair find [lang]   the systems that could be repaired
//!     liminal-setup repair look < {root, id, password}   what is wrong with one, and what would be done
//!     liminal-setup repair run  < {root, id, password, copy}   does it; one JSON line per step, as `run`
//!
//! The answers go through stdin because they carry passwords, which any user could read in the arguments.
mod answers;
mod boot;
/// The same cards as in the installed system.
#[path = "../../../rust/src/cards.rs"]
mod cards;
#[path = "../../../rust/src/country.rs"]
#[allow(dead_code, reason = "part of it is only for `liminal`")]
mod country;
mod data;
mod disks;
mod extras;
/// Which kernels a system has, told in the same way as in the installed system.
#[path = "../../../rust/src/hibernation.rs"]
#[allow(dead_code, reason = "turning it on is only for the installed system")]
mod hibernation;
mod install;
mod keys;
mod layout;
/// The same rules for the keys of the disk as in the installed system.
#[path = "../../../rust/src/luks.rs"]
#[allow(dead_code, reason = "changing them is only for the installed system")]
mod luks;
mod partition;
mod probe;
mod repair;
mod signing;
mod sys;
mod ui;

use answers::Answers;
use serde_json::json;
use std::io::Read;

type Res<T = ()> = Result<T, String>;

fn read<T: serde::de::DeserializeOwned>() -> Res<T> {
    let mut text = String::new();
    std::io::stdin().take(1 << 20).read_to_string(&mut text).map_err(|e| e.to_string())?;
    // serde's message could quote the text, and with it a password.
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    ui::set_language(value["lang"].as_str().unwrap_or_default());
    serde_json::from_str(&text).map_err(|e| {
        let (l, c) = (e.line(), e.column());
        ui::t(&format!("respuestas mal escritas (línea {l}, columna {c})"), &format!("malformed answers (line {l}, column {c})"))
    })
}

fn window_data(lang: &str) -> Res<serde_json::Value> {
    ui::set_language(lang);
    install::prepare()?;
    data::data()
}

fn cancel(lang: &str) -> Res {
    ui::set_language(lang);
    install::cancel()
}

fn main() {
    let arg: Vec<String> = std::env::args().skip(1).collect();
    let result = match arg.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["data"] => window_data("").map(|d| println!("{d}")),
        ["data", lang] => window_data(lang).map(|d| println!("{d}")),
        ["keys", layout] => keys::keys(layout, "").map(|k| println!("{k}")),
        ["keys", layout, variant] => keys::keys(layout, variant).map(|k| println!("{k}")),
        ["plan"] => read::<Answers>().and_then(|a| install::plan(&a)).map(|p| println!("{}", json!(p))),
        ["run"] => read::<Answers>().and_then(|a| install::run(&a)),
        ["repair", "find"] => repair::find("").map(|v| println!("{v}")),
        ["repair", "find", lang] => repair::find(lang).map(|v| println!("{v}")),
        ["repair", "look"] => read().and_then(|r| repair::look(&r)).map(|v| println!("{v}")),
        ["repair", "run"] => read().and_then(|r| repair::run(&r)),
        ["cancel"] => cancel("").map(|()| println!("{}", json!({ "done": true }))),
        ["cancel", lang] => cancel(lang).map(|()| println!("{}", json!({ "done": true }))),
        _ => {
            eprintln!(
                "uso: liminal-setup data [idioma] | keys <distribución> [variante] | plan | run | cancel [idioma] | repair find [idioma] | repair look | repair run   (plan, run, look y repair run leen las respuestas de la entrada)"
            );
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        println!("{}", json!({ "error": e }));
        std::process::exit(1);
    }
}
