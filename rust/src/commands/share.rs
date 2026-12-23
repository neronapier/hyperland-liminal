//! `share`: what the portal of Hyprland starts to ask which screen or window to share.
use crate::{
    cli::{Args, Command},
    util::*,
};
use serde_json::json;
use std::{env, process::Stdio};

/// The portal starts a program by its name, without arguments: a link with this one is `liminal share`.
pub const LINK: &str = "liminal-share-picker";

pub const COMMANDS: &[Command] = &[Command {
    name: "share",
    about: "Pregunta qué pantalla o ventana compartir; lo llama el portal de Hyprland, que da la lista en el entorno",
    needs: &["qs"],
    run: share,
    ..Command::BASE
}];

/// `9:DP-1:0:0:1920:1080;` for each screen.
fn screens(list: &str) -> Vec<(String, String)> {
    list.split(';')
        .filter_map(|s| match s.split(':').collect::<Vec<_>>()[..] {
            [_, name, _, _, width, height] => Some((name.into(), format!("{width} × {height}"))),
            _ => None,
        })
        .collect()
}

/// `id[HC>]class[HT>]title[HE>]address[HA>]` for each window.
fn windows(list: &str) -> Vec<(u64, String, String)> {
    list.split("[HA>]")
        .filter_map(|w| {
            let (id, rest) = w.split_once("[HC>]")?;
            let (class, rest) = rest.split_once("[HT>]")?;
            let title = rest.rsplit_once("[HE>]").map_or(rest, |(t, _)| t);
            Some((id.trim().parse().ok()?, class.into(), title.into()))
        })
        .collect()
}

fn share(_: Args) -> Res<i32> {
    let list = |name| env::var(name).unwrap_or_default();
    let (screens, windows) = (screens(&list("XDPH_OUTPUT_SHARING_LIST")), windows(&list("XDPH_WINDOW_SHARING_LIST")));
    if screens.is_empty() && windows.is_empty() {
        return Err("no hay nada que compartir: esta orden la llama el portal de Hyprland".into());
    }
    let what = json!({
        "screens": screens.iter().map(|(name, size)| json!({ "name": name, "size": size })).collect::<Vec<_>>(),
        "windows": windows.iter().map(|(_, app, title)| json!({ "app": app, "title": title })).collect::<Vec<_>>(),
    });
    let code = std::process::Command::new("qs")
        .arg("-p")
        .arg(shell_dir().join("compartir.qml"))
        .env("LIMINAL_OPEN", what.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("qs: {e}"))?
        .code();
    let Some(place) = code.and_then(|c| usize::try_from(c - 10).ok()) else { return Ok(1) };
    if let Some((name, _)) = screens.get(place) {
        println!("[SELECTION]/screen:{name}");
    } else if let Some((id, ..)) = windows.get(place - screens.len()) {
        println!("[SELECTION]/window:{id}");
    } else {
        return Ok(1);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_of_the_portal() {
        assert_eq!(
            super::screens("9:DP-1:0:0:1600:900;12:HDMI-A-1:1600:0:1920:1080;"),
            [("DP-1".into(), "1600 × 900".into()), ("HDMI-A-1".into(), "1920 × 1080".into())]
        );
        assert_eq!(
            super::windows("37[HC>]firefox[HT>]Reunión — Mozilla Firefox[HE>]943[HA>]38[HC>]kitty[HT>][HE>]944[HA>]"),
            [(37, "firefox".into(), "Reunión — Mozilla Firefox".into()), (38, "kitty".into(), String::new())]
        );
        assert!(super::windows("").is_empty() && super::screens("").is_empty());
    }
}
