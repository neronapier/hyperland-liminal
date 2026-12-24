//! Secure Boot: how it is, and the steps to turn it on. What is signed and how, in `apps::secure`.
use super::admin_with;
use crate::{cli::Command, commands::apps::secure, luks, util::*};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system secure-boot",
        about: "Arranque seguro: estado de la placa y de las firmas de este equipo, en JSON",
        run: |_| status(),
        ..Command::BASE
    },
    Command {
        name: "system secure-boot change",
        args: "<prepare|enroll|off>",
        about: "Crea las claves y firma el arranque, las guarda en la placa, o deja de firmar",
        run: |a| {
            if !["prepare", "enroll", "off"].contains(&a.rest[0].as_str()) {
                return Err(format!("valor no válido: {}", a.rest[0]));
            }
            admin_with(&["secure-boot", &a.rest[0]], "", secure::LIMIT)?;
            Ok(0)
        },
        ..Command::BASE
    },
];

fn status() -> Res<i32> {
    // A service writes it when the computer starts, and whoever changes something.
    let known: Value = fs::read(secure::SHOWN).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    let ours = Path::new("/usr/share/liminal-os").is_dir() && !Path::new("/run/archiso").exists();
    answer(&json!({
        "firmware": secure::firmware(),
        "supported": ours && known["loader"].is_string(),
        "loader": known["loader"],
        "tool": is_exec(Path::new("/usr/bin/sbctl")),
        "active": known["active"] == true,
        "enrolled": known["enrolled"] == true,
        "problem": known["problem"],
        "changed": known["changed"].as_array().map_or(0, Vec::len),
        "quirks": known["quirks"].as_array().map_or(0, Vec::len),
        "encrypted": luks::encrypted(),
    }))
}
