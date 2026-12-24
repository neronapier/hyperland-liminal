//! Answers what the interface asks of Hyprland. The windows are drawn by sway, because Hyprland does not start without a graphics
//! card, which the machines of GitHub do not have.
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    thread,
};

pub const SIGNATURE: &str = "pruebas";

fn workspace() -> Value {
    json!({ "address": "1", "id": 1, "type": "normal", "name": "1", "monitor": "HEADLESS-1", "monitorID": 0, "windows": 1,
        "hasfullscreen": false, "lastwindow": "0xa1", "lastwindowtitle": "Notas", "ispersistent": false, "tiledLayout": "dwindle" })
}
fn client() -> Value {
    json!({ "address": "0xa1", "mapped": true, "hidden": false, "at": [40, 80], "size": [900, 600], "workspace": { "id": 1, "name": "1" },
        "floating": false, "monitor": 0, "class": "org.kde.kate", "title": "Notas", "initialClass": "org.kde.kate", "initialTitle": "Kate",
        "pid": 1, "xwayland": false, "pinned": false, "fullscreen": 0, "fullscreenClient": 0, "grouped": [], "tags": [], "focusHistoryID": 0 })
}
fn answer(request: &str, [width, height]: [u32; 2]) -> String {
    let plain = request.split_once('/').map_or(request, |(_, r)| r).trim();
    let value = match plain.split(' ').next().unwrap_or_default() {
        "monitors" => {
            json!([{ "id": 0, "name": "HEADLESS-1", "description": "Pantalla de prueba", "make": "", "model": "", "serial": "",
            "width": width, "height": height, "physicalWidth": 400, "physicalHeight": 220, "refreshRate": 60.0, "x": 0, "y": 0, "scale": 1.0,
            "activeWorkspace": { "address": "1", "id": 1, "name": "1" }, "specialWorkspace": { "id": 0, "name": "" }, "reserved": [0, 40, 0, 0],
            "transform": 0, "focused": true, "dpmsStatus": true, "vrr": false, "disabled": false, "currentFormat": "XRGB8888",
            "mirrorOf": "none", "availableModes": ["1600x900@60.00Hz", "1280x720@60.00Hz"] }])
        }
        "workspaces" => json!([workspace()]),
        "activeworkspace" => workspace(),
        "clients" => json!([client()]),
        "activewindow" => client(),
        "layers" => json!({ "HEADLESS-1": { "levels": { "0": [], "1": [], "2": [], "3": [] } } }),
        "binds" => json!([]),
        "devices" => {
            json!({ "mice": [], "tablets": [], "touch": [], "switches": [], "keyboards": [{ "address": "0x1", "name": "teclado",
            "rules": "", "model": "pc105", "layout": "latam", "variant": "", "options": "", "active_layout_index": 0,
            "active_keymap": "Spanish (Latin American)", "capsLock": false, "numLock": false, "main": true }] })
        }
        "getoption" => json!({ "option": plain.split(' ').nth(1), "int": 1, "float": 1.0, "str": "", "set": false }),
        "cursorpos" => json!({ "x": 800, "y": 450 }),
        "version" => json!({ "version": "0.57.2", "tag": "v0.57.2" }),
        "locked" => json!({ "locked": false }),
        _ => return "ok".into(),
    };
    value.to_string()
}

/// The two sockets that Hyprland has: orders, and events (which here never come).
pub fn serve(runtime: &Path, size: [u32; 2]) -> std::io::Result<()> {
    let dir = runtime.join("hypr").join(SIGNATURE);
    std::fs::create_dir_all(&dir)?;
    let orders = UnixListener::bind(dir.join(".socket.sock"))?;
    let events = UnixListener::bind(dir.join(".socket2.sock"))?;
    thread::spawn(move || {
        for mut s in orders.incoming().flatten() {
            let mut b = [0; 8192];
            let n = s.read(&mut b).unwrap_or(0);
            let _ = s.write_all(answer(&String::from_utf8_lossy(&b[..n]), size).as_bytes());
        }
    });
    thread::spawn(move || {
        let mut open: Vec<UnixStream> = vec![];
        open.extend(events.incoming().flatten());
    });
    Ok(())
}
