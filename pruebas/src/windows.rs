//! Opens every window for real and walks its pages: nothing may complain, and each one has to be on the screen.
use crate::{
    stage::{Look, Program, Stage, WIDE, until, wait},
    *,
};
use regex::Regex;
use serde_json::json;
use std::{collections::BTreeSet, io::Write, os::unix::net::UnixListener, path::Path, thread};

pub const LOOKS: [Look; 5] = [
    Look { family: "ii", colors: "oscuro", language: "es_MX", size: WIDE },
    Look { family: "ii", colors: "claro", language: "en_US", size: WIDE },
    Look { family: "ii", colors: "claro", language: "es_MX", size: WIDE },
    Look { family: "ii", colors: "oscuro", language: "en_US", size: WIDE },
    Look { family: "waffle", colors: "claro", language: "es_MX", size: WIDE },
];

/// What is missing in a container and not in the interface.
const EXPECTED: &[&str] = &[
    r"Read of \S+ failed: File does not exist",
    r"quickshell\.service\.(pipewire|upower|polkit|greetd)",
    r"quickshell\.(bluetooth|network|dbus|hyprland)",
    r"host portal|org\.freedesktop\.portal|\[Cliphist\] Failed to refresh",
    // The picture of the user, and the thumbnails that are made right after.
    r"Cannot open: \S*(/thumbnails/|/\.face|/AccountsService/icons/)",
    r"hyprland.global.shortcuts|GlobalShortcut will not work|hyprland-toplevel-mapping|hyprland_focus_grab|HyprlandFocusGrab",
];

/// The lines that are a fault of the interface.
pub fn faults(log: &str) -> Vec<String> {
    let bad = Regex::new(
        r"(?i)\b(WARN|ERROR|FATAL|CRITICAL)\s+(scene|qml)|\bERROR\b|binding loop|(Type|Reference|Syntax|Range)Error|is not (a type|defined|installed)|cannot (anchor|assign)|unable to assign|unavailable|\.qml[:\[]\d+.*(warn|error)",
    );
    let expected: Vec<Regex> = EXPECTED.iter().filter_map(|e| Regex::new(e).ok()).collect();
    let Ok(bad) = bad else { return vec![] };
    let mut seen = BTreeSet::new();
    let lines = log.lines().map(str::trim).filter(|l| bad.is_match(l) && !expected.iter().any(|e| e.is_match(l)));
    lines.filter(|l| seen.insert(l.to_string())).map(str::to_owned).collect()
}

/// A window: its file, the name of its program, what it has to show and what to do with it.
struct Case {
    name: &'static str,
    qml: &'static str,
    id: &'static str,
    walk: fn(&Stage, &mut Program) -> Res,
}

fn still(s: &Stage, _: &mut Program) -> Res {
    wait(1500);
    s.listen(&s.windows().first().map(|w| w.0.clone()).unwrap_or_default())
}

/// The names of the pages, as the window itself has them.
fn pages(file: &str) -> Res<Vec<String>> {
    let one = Regex::new(r#"\{ id: "([a-z]+)""#).map_err(|e| e.to_string())?;
    let all: Vec<_> = one.captures_iter(&read(&shell().join(file))?).map(|c| c[1].to_owned()).collect();
    if all.len() > 10 { Ok(all) } else { Err(format!("{file}: no se encuentran las páginas")) }
}

fn settings(s: &Stage, p: &mut Program) -> Res {
    for page in pages("modules/settings/SettingsIndex.qml")? {
        s.call(p, &["settings", "open", &page]).ok_or_else(|| format!("la página «{page}» no contesta"))?;
        wait(900);
        s.listen(&page)?;
    }
    Ok(())
}
fn programs(s: &Stage, p: &mut Program) -> Res {
    for page in ["installed", "updates", "copies", "category/games", "package/vlc", "explore"] {
        s.call(p, &["programs", "open", page]).ok_or_else(|| format!("la página «{page}» no contesta"))?;
        wait(1200);
        s.listen(page)?;
    }
    Ok(())
}
fn installer(s: &Stage, _: &mut Program) -> Res {
    wait(2500);
    // What each page needs has its answer already. The one that installs is further on.
    for n in 0..4 {
        s.listen(&format!("instalador-{n}"))?;
        s.press(&[&s.tr("Next")])?;
        wait(1300);
    }
    Ok(())
}
fn welcome(s: &Stage, _: &mut Program) -> Res {
    wait(1500);
    for n in 0..3 {
        s.listen(&format!("bienvenida-{n}"))?;
        s.press(&[&s.tr("Get started"), &s.tr("Next")])?;
        wait(1000);
    }
    Ok(())
}

const CASES: &[Case] = &[
    Case { name: "configuracion", qml: "settings.qml", id: "liminal-ajustes", walk: settings },
    Case { name: "programas", qml: "programas.qml", id: "liminal-programas", walk: programs },
    Case { name: "archivos", qml: "archivos.qml", id: "liminal-archivos", walk: still },
    Case { name: "elegir", qml: "elegir.qml", id: "liminal-elegir", walk: still },
    Case { name: "guardar", qml: "elegir.qml", id: "liminal-elegir", walk: still },
    Case { name: "visor", qml: "visor.qml", id: "liminal-imagenes", walk: still },
    Case { name: "calculadora", qml: "calculadora.qml", id: "liminal-calculadora", walk: still },
    Case { name: "camara", qml: "camara.qml", id: "liminal-camara", walk: still },
    Case { name: "grabadora", qml: "grabadora.qml", id: "liminal-grabadora", walk: still },
    Case { name: "compartir", qml: "compartir.qml", id: "liminal-compartir", walk: still },
    Case { name: "bienvenida", qml: "welcome.qml", id: "umbra", walk: welcome },
    Case { name: "instalador", qml: "instalador.qml", id: "liminal-setup", walk: installer },
    Case { name: "cerrar-programas", qml: "killDialog.qml", id: "", walk: still },
];

/// Panels of the desktop, and the call that opens and closes each one.
pub const PANELS: &[(&str, &str)] = &[
    ("sidebarLeft", "toggle"),
    ("sidebarRight", "toggle"),
    ("search", "toggle"),
    ("search", "clipboardToggle"),
    ("mediaControls", "toggle"),
    ("cheatsheet", "toggle"),
    ("overlay", "toggle"),
    ("osk", "toggle"),
    ("wallpaperSelector", "toggle"),
    ("session", "toggle"),
    ("region", "screenshot"),
];

/// In the place of `liminal files portal`: hears the dialog and asks it for a file.
fn asks(s: &Stage, name: &str, question: serde_json::Value) -> Res<String> {
    let path = s.dir.join(format!("{name}.sock"));
    let _ = fs::remove_file(&path);
    let door = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    thread::spawn(move || {
        let Ok((mut dialog, _)) = door.accept() else { return };
        // It closes by itself when nobody listens
        if dialog.write_all(format!("{question}\n").as_bytes()).is_ok() {
            let _ = std::io::copy(&mut dialog, &mut std::io::sink());
        }
    });
    Ok(path.display().to_string())
}

/// What a window is started with.
fn start(s: &Stage, name: &str) -> Res<Vec<(&'static str, String)>> {
    let home = s.home();
    let uri = |p: &str| format!("file://{}", home.join(p).display().to_string().replace(' ', "%20").replace('$', "%24"));
    if ["elegir", "guardar"].contains(&name) {
        let kind = if name == "guardar" { "save" } else { "open" };
        let question = json!({
            "do": "pick", "id": 1, "kind": kind, "title": "", "accept": "", "multiple": true, "start": uri("Documentos"), "select": [],
            "name": "Informe nuevo.txt", "filter": 0, "program": "Editor", "parent": null,
            "filters": [{ "name": "Texto", "globs": ["*.txt"], "types": [] }, { "name": "Todo", "globs": ["*"], "types": [] }],
            "choices": [{ "id": "a", "name": "Con copia", "options": [], "value": "false" },
                { "id": "b", "name": "Codificación", "options": [{ "id": "u", "name": "UTF-8" }], "value": "u" }],
        });
        return Ok(vec![("LIMINAL_PICKER", asks(s, name, question)?)]);
    }
    let open = match name {
        "archivos" => json!({ "places": [{ "uri": uri("Documentos"), "select": [] }] }),
        "visor" => json!({ "files": [uri("Imágenes/Fondo d'été $1.jpg")] }),
        "compartir" => json!({ "screens": [{ "name": "HEADLESS-1", "size": "1600 × 900" }], "windows": [] }),
        _ => json!({}),
    };
    Ok(vec![("LIMINAL_OPEN", open.to_string())])
}

/// Whether the whole picture is of one color: something is in front, or nothing has been drawn.
fn flat(picture: &Path) -> bool {
    image::open(picture).is_ok_and(|i| {
        let i = i.into_rgb8();
        let first = i.get_pixel(0, 0);
        i.pixels().all(|p| p == first)
    })
}

fn judge(s: &Stage, name: &str, walked: Res, p: &mut Program, bad: &mut Vec<String>) {
    let head = format!("[{}] {name}", s.look.name());
    let alive = p.alive();
    if name != "cerrar-programas" && !alive {
        bad.push(format!("{head}: se ha cerrado"));
    }
    let picture = left(&format!("{}-{name}.png", s.look.name()));
    // Without a graphics card, what covers the whole screen takes its time.
    if !until(10, || s.picture(&picture).is_ok() && !(alive && flat(&picture))) {
        bad.push(format!("{head}: en la pantalla no hay nada"));
    }
    p.close();
    let log = read(&p.log).unwrap_or_default();
    if let Err(e) = walked {
        bad.push(format!("{head}: {e}"));
    }
    if !log.contains("Configuration Loaded") {
        bad.push(format!("{head}: no se ha cargado\n{}", log.lines().rev().take(8).collect::<Vec<_>>().join("\n")));
    }
    bad.extend(faults(&log).into_iter().map(|l| format!("{head}: {l}")));
    let _ = write(&left(&format!("{}-{name}.log", s.look.name())), log);
}

pub fn desktop(s: &Stage) -> Res<Program> {
    desktop_in(s, "escritorio", &s.home().join(".config/quickshell/ii"))
}
/// The same, from another copy of the interface.
pub fn desktop_in(s: &Stage, name: &str, dir: &Path) -> Res<Program> {
    let shell = dir.join("shell.qml").display().to_string();
    let mut p = s.open(name, &shell, &[])?;
    let ready =
        until(40, || !p.alive() || s.output("qs", &["-p", &shell, "ipc", "show"]).is_some_and(|t| t.contains("target session")));
    if ready { Ok(p) } else { Err("los paneles no han llegado a abrirse".into()) }
}

fn panels(s: &Stage, p: &mut Program) -> Res {
    wait(2500);
    for (target, call) in PANELS {
        // Not all of them are in the two families.
        let Some(_) = s.call(p, &[target, call]) else { continue };
        wait(1000);
        let _ = s.picture(&left(&format!("{}-panel-{target}-{call}.png", s.look.name())));
        if !p.alive() {
            return Err(format!("se ha cerrado al abrir «{target}»"));
        }
        s.listen(&format!("{target}-{call}"))?;
        s.call(p, &[target, call]);
        wait(500);
    }
    if s.piled.is_some() {
        passing(s, p)?;
    }
    // The last one: from here it does not come back without a password.
    s.call(p, &["lock", "activate"]).ok_or("no se puede bloquear")?;
    wait(1500);
    s.listen("bloqueo")
}

/// What comes on its own and goes away.
fn passing(s: &Stage, p: &mut Program) -> Res {
    let (title, text) = (s.tr("Low battery"), s.tr("Please connect to a power source"));
    s.output("notify-send", &["-a", "Umbra", "-t", "9000", "-A", "si=OK", &title, &text]);
    wait(1200);
    let _ = s.picture(&left(&format!("{}-panel-aviso.png", s.look.name())));
    s.listen("aviso")?;
    if s.call(p, &["osdVolume", "trigger"]).is_some() {
        wait(600);
        let _ = s.picture(&left(&format!("{}-panel-volumen.png", s.look.name())));
    }
    Ok(())
}

fn all(look: Look, only: &[&str]) -> Res<Vec<String>> {
    let s = Stage::new(look, true)?;
    walk(&s, only)
}

pub fn walk(s: &Stage, only: &[&str]) -> Res<Vec<String>> {
    let look = s.look;
    let mut bad = vec![];
    let wanted = |name: &str| only.is_empty() || only.contains(&name);
    // The windows are the same in both families.
    for c in CASES.iter().filter(|c| look.family == "ii" && wanted(c.name)) {
        let mut p = s.open(c.name, c.qml, &start(s, c.name)?)?;
        let shown = until(25, || !p.alive() || s.windows().iter().any(|w| c.id.is_empty() || w.0 == c.id));
        let walked = if shown && p.alive() { (c.walk)(s, &mut p) } else { Err("la ventana no ha salido".into()) };
        judge(s, c.name, walked, &mut p, &mut bad);
    }
    if s.heard() && s.piled.is_none() {
        for (name, walk) in consent::CASES.iter().filter(|c| wanted(c.0)) {
            match walk(s) {
                Ok((mut p, walked)) => judge(s, name, walked, &mut p, &mut bad),
                Err(e) => bad.push(format!("[{}] {name}: {e}", look.name())),
            }
        }
    }
    // At the end, because it leaves the session locked and nothing else would be drawn.
    if wanted("escritorio") {
        match desktop(s) {
            Ok(mut p) => {
                let walked = panels(s, &mut p);
                judge(s, "escritorio", walked, &mut p, &mut bad);
            }
            Err(e) => bad.push(format!("[{}] escritorio: {e}", look.name())),
        }
    }
    bad.extend(s.mute.borrow().iter().map(|m| format!("[{}] {m}", look.name())));
    Ok(bad)
}

pub fn check(only: &[&str]) -> Res<bool> {
    let results: Vec<Res<Vec<String>>> = thread::scope(|t| {
        // Two at a time: with all of them, each would take so long to draw that it would be measuring the machine.
        let lanes = env::var("UMBRA_A_LA_VEZ").ok().and_then(|n| n.parse().ok()).unwrap_or(2_usize).clamp(1, LOOKS.len());
        let lane = |n| t.spawn(move || LOOKS.iter().skip(n).step_by(lanes).map(|l| all(*l, only)).collect::<Vec<_>>());
        let started: Vec<_> = (0..lanes).map(lane).collect();
        started.into_iter().flat_map(|h| h.join().unwrap_or_else(|_| vec![Err("una prueba se ha roto".into())])).collect()
    });
    let mut bad = vec![];
    for r in results {
        bad.extend(r?);
    }
    bad.iter().for_each(|l| println!("{l}"));
    println!("ventanas: {} combinaciones, {} fallos; capturas y registros en {}", LOOKS.len(), bad.len(), left("").display());
    Ok(bad.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_a_fault_from_what_a_container_lacks() {
        let log = "  INFO: Configuration Loaded\n  WARN scene: QML ToolbarTabBar at a.qml[3:5]: Binding loop detected for property \"x\"\n  WARN: The active compositor does not support hyprland_global_shortcuts_v1.\n  WARN scene: QML FileView at @a.qml[31:5]: Read of /x/y.txt failed: File does not exist.\n  WARN scene: @services/B.qml[8:-1]: TypeError: Cannot read property 'a' of null\n  WARN: Could not load icon \"x\"\n";
        let all = faults(log);
        assert_eq!(all.len(), 2, "{all:?}");
    }
}
