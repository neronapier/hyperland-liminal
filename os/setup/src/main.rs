//! Installer of Liminal OS. The window (`setup.qml`) only asks; everything that touches a disk is here.
//!
//!     liminal-setup data            what can be chosen: disks, languages, keyboards, time zones (JSON)
//!     liminal-setup keys  <layout> [variant]   what each key types, to draw the keyboard
//!     liminal-setup plan  < answers what would be done, without doing it
//!     liminal-setup run   < answers does it; one JSON line per step
//!
//! The answers go through stdin because they carry passwords, which any user could read in the arguments.
mod answers;
mod data;
mod disks;
mod install;
mod keys;
mod sys;

use answers::Answers;
use serde_json::json;
use std::io::Read;

type Res<T = ()> = Result<T, String>;

fn read_answers() -> Res<Answers> {
    let mut text = String::new();
    std::io::stdin().take(1 << 20).read_to_string(&mut text).map_err(|e| e.to_string())?;
    // serde's message could quote the text, and with it a password.
    serde_json::from_str(&text).map_err(|e| format!("respuestas mal escritas (línea {}, columna {})", e.line(), e.column()))
}

fn main() {
    let arg: Vec<String> = std::env::args().skip(1).collect();
    let result = match arg.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["data"] => data::data().map(|d| println!("{d}")),
        ["keys", layout] => keys::keys(layout, "").map(|k| println!("{k}")),
        ["keys", layout, variant] => keys::keys(layout, variant).map(|k| println!("{k}")),
        ["plan"] => read_answers().and_then(|a| install::plan(&a)).map(|p| println!("{}", json!(p))),
        ["run"] => read_answers().and_then(|a| install::run(&a)),
        _ => {
            eprintln!(
                "uso: liminal-setup data | keys <distribución> [variante] | plan | run   (plan y run leen las respuestas de la entrada)"
            );
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        println!("{}", json!({ "error": e }));
        std::process::exit(1);
    }
}
