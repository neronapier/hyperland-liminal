//! `doctor`: what is missing or has changed.
use super::{old, tree::*};
use crate::{commands, util::*};
use std::{collections::BTreeSet, fs};

/// Programs that only the interface or the key binds use. Those of `liminal` are in its table of commands.
const INTERFACE: [&str; 27] = [
    "bluetoothctl",
    "brightnessctl",
    "cava",
    "cliphist",
    "ddcutil",
    "dolphin",
    "eza",
    "fc-list",
    "fish",
    "hyprctl",
    "hypridle",
    "hyprlock",
    "hyprshot",
    "hyprsunset",
    "kitty",
    "kwriteconfig6",
    "nmcli",
    "notify-send",
    "pavucontrol-qt",
    "playerctl",
    "qalc",
    "qs",
    "starship",
    "swappy",
    "tesseract",
    "trans",
    "ydotool",
];

fn programs() -> BTreeSet<&'static str> {
    commands::all().flat_map(|c| c.needs).copied().chain(INTERFACE).collect()
}

pub(super) fn doctor(t: &Tree) -> Res<i32> {
    let mut bad = false;
    println!("liminal {}", env!("CARGO_PKG_VERSION"));
    let os = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let id = os.lines().find_map(|l| l.strip_prefix("ID=")).unwrap_or("desconocido");
    println!("sistema: {}, núcleo {}", id.trim_matches('"'), output("uname", &["-r"]).unwrap_or_default());
    for p in ["liminal", "hyprland", "quickshell", "qt6-base", "matugen"] {
        println!("paquete: {}", output("pacman", &["-Q", p]).unwrap_or_else(|| format!("{p} (no instalado)")));
    }

    let missing: Vec<&str> = programs().into_iter().filter(|p| which(p).is_none()).collect();
    if !missing.is_empty() {
        bad = true;
        println!("faltan programas: {}", missing.join(", "));
    }
    if output("fc-list", &["Google Sans Flex"]).is_none_or(|o| o.is_empty()) {
        bad = true;
        println!("falta la fuente Google Sans Flex");
    }
    let groups = output("id", &["-nG"]).unwrap_or_default();
    for g in ["video", "i2c", "input"] {
        if !groups.split_whitespace().any(|x| x == g) {
            bad = true;
            println!("la sesión no tiene el grupo {g} (tras instalar hay que cerrarla)");
        }
    }
    for (scope, unit) in [("--user", "ydotool"), ("--system", "bluetooth")] {
        if !quiet("systemctl", &[scope, "is-active", "--quiet", unit]) {
            bad = true;
            println!("servicio parado: {unit}");
        }
    }

    if t.first || t.installed.is_empty() {
        println!("instalación: no consta completa; ejecuta «liminal install»");
        return Ok(1);
    }
    let (mut changed, mut gone) = (vec![], vec![]);
    for rel in t.installed.keys() {
        match look(&dest(rel)) {
            Ok(Now::Missing) => gone.push(rel.clone()),
            Ok(now) if t.is_ours(rel, &now) => {}
            _ => changed.push(rel.clone()),
        }
    }
    println!("instalación: {} archivos, {} modificados, {} borrados", t.installed.len(), changed.len(), gone.len());
    list("modificados (los colores y ajustes que cambia la interfaz son normales):", &changed);
    list("borrados:", &gone);
    let old = old::old_references();
    bad |= !old.is_empty();
    old::advice(&old);
    if state().join("quickshell/.venv/pyvenv.cfg").exists() {
        println!("queda el entorno de Python antiguo; «liminal install» lo retira");
    }
    Ok(i32::from(bad))
}
