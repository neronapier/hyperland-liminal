//! Screens, through Hyprland. A change is tried first: if nobody accepts it in time, another
//! process undoes it, because the new mode may leave the screen black and the interface out of reach.
use crate::{cli::Command, util::*};
use serde_json::{Value, json};
use std::{fmt::Write as _, fs, path::PathBuf, time::Duration};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system displays",
        about: "Pantallas con sus modos, escalas y posición, en JSON",
        run: |_| status(),
        ..Command::BASE
    },
    Command {
        name: "system displays try",
        about: "Prueba la disposición que llega en JSON por la entrada estándar; se deshace sola a los 15 segundos",
        run: |_| {
            let new = read_all(&stdin_json()?)?;
            let before = current();
            let trial = runtime_file("displays.json");
            // Over another trial, what is restored is what there was before the first one.
            let before = read_json(&trial).map_or(before, |t| t["before"].clone());
            let id = format!("{}-{}", epoch(), random(1 << 30));
            write_json(&trial, &json!({"id": id, "before": before}))?;
            if let Err(e) = apply(&new) {
                undo()?;
                return Err(e);
            }
            let me = std::env::current_exe().map_err(|e| e.to_string())?;
            detach(&me.to_string_lossy(), &["system", "displays", "guard", &id]);
            answer(&json!({"seconds": PATIENCE.as_secs()}))
        },
        ..Command::BASE
    },
    Command {
        name: "system displays follow",
        about: "Gira la pantalla del equipo según cómo se sujeta, mientras siga en marcha",
        run: |_| rotation::follow(),
        ..Command::BASE
    },
    Command {
        name: "system displays keep",
        about: "Conserva la disposición que se está probando, también al reiniciar",
        run: |_| {
            let trial = runtime_file("displays.json");
            if !trial.exists() {
                return Err("ya se ha vuelto a la disposición anterior".into());
            }
            save(&current())?;
            fs::remove_file(&trial).map_err(|e| fail(&trial, e))?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system displays undo",
        about: "Vuelve a la disposición anterior a la prueba",
        run: |_| undo().map(|()| 0),
        ..Command::BASE
    },
    Command {
        name: "system displays guard",
        args: "<prueba>",
        about: "Espera y deshace una prueba que nadie ha aceptado; lo usa «try»",
        run: |a| {
            std::thread::sleep(PATIENCE);
            if read_json(&runtime_file("displays.json")).is_some_and(|t| t["id"] == a.rest[0].as_str()) {
                undo()?;
            }
            Ok(0)
        },
        ..Command::BASE
    },
];

#[path = "rotation.rs"]
mod rotation;

const PATIENCE: Duration = Duration::from_secs(15);

fn file() -> PathBuf {
    config().join("hypr/monitors.lua")
}

fn all() -> Vec<Value> {
    items(&hyprland("monitors all")).cloned().collect()
}

/// What is saved of each screen.
fn current() -> Value {
    let one = |m: &Value| {
        let mode = format!("{}x{}@{:.2}", m["width"], m["height"], m["refreshRate"].as_f64().unwrap_or(60.0));
        json!({
            "name": m["name"], "on": m["disabled"] != true, "mode": mode, "x": m["x"], "y": m["y"],
            "scale": m["scale"], "transform": m["transform"], "vrr": m["vrr"] == true,
            "hdr": m["colorManagementPreset"].as_str().is_some_and(|p| p.starts_with("hdr")),
        })
    };
    Value::Array(all().iter().map(one).collect())
}

/// Scales that give whole pixels: Hyprland does not accept others.
fn scales(w: i64, h: i64) -> Vec<f64> {
    let exact: Vec<i64> = (60..=480).filter(|n| w * 120 % n == 0 && h * 120 % n == 0).collect();
    let mut out: Vec<i64> = vec![];
    for wanted in [90, 120, 150, 180, 210, 240, 300, 360] {
        let Some(best) = exact.iter().min_by_key(|n| (*n - wanted).abs()) else { continue };
        // Less than this does not leave room for the interface.
        let fits = *best <= 120 || (w.max(h) * 120 / best >= 960 && w.min(h) * 120 / best >= 540);
        if (best - wanted).abs() <= 20 && fits && out.last().is_none_or(|l| best - l >= 12) {
            out.push(*best);
        }
    }
    out.into_iter().map(|n| n as f64 / 120.0).collect()
}

fn status() -> Res<i32> {
    let now = all();
    if now.is_empty() {
        return Err("Hyprland no responde".into());
    }
    let now: Vec<Value> = now
        .iter()
        .zip(items(&current()))
        .map(|(m, c)| {
            // «1920x1080@60.00Hz», grouped by size and from the largest to the smallest.
            let mut sizes: Vec<(i64, i64, Vec<f64>)> = vec![];
            for mode in items(&m["availableModes"]).filter_map(Value::as_str).filter_map(parse_mode) {
                match sizes.iter_mut().find(|s| (s.0, s.1) == (mode.0, mode.1)) {
                    Some(s) if !s.2.contains(&mode.2) => s.2.push(mode.2),
                    Some(_) => {}
                    None => sizes.push((mode.0, mode.1, vec![mode.2])),
                }
            }
            sizes.sort_by_key(|s| std::cmp::Reverse((s.0 * s.1, s.0)));
            let sizes: Vec<Value> = sizes
                .into_iter()
                .map(|(w, h, mut rates)| {
                    rates.sort_by(|a, b| b.total_cmp(a));
                    json!({"width": w, "height": h, "rates": rates, "scales": scales(w, h)})
                })
                .collect();
            let mut c = c.clone();
            c["title"] = json!(title(m));
            c["description"] = m["description"].clone();
            c["width"] = m["width"].clone();
            c["height"] = m["height"].clone();
            c["rate"] = m["refreshRate"].clone();
            c["sizes"] = json!(sizes);
            // Without its wide range of colors, what the screen calls HDR only looks washed out.
            c["hdrCapable"] = json!(m["hardwareDetails"]["hdr"] == true && m["hardwareDetails"]["bt2020"] == true);
            c["builtin"] = json!(built_in(m["name"].as_str().unwrap_or_default()));
            c["vrrCapable"] = json!(m["hardwareDetails"]["vrrCapable"] == true);
            c
        })
        .collect();
    let trial = runtime_file("displays.json").exists();
    answer(&json!({"displays": now, "trying": trial, "sensor": rotation::sensor(), "follower": rotation::installed(),
        "autoHdr": hyprland("getoption render:cm_auto_hdr")["int"].as_i64().unwrap_or(0) != 0}))
}

/// The name that is written on it, or its connector.
/// "Samsung" out of "Samsung Electric Company", and "Red Hat" out of "Red Hat, Inc.".
fn brand(make: &str) -> &str {
    const LEGAL: [&str; 14] = [
        "Inc",
        "Electric",
        "Electronics",
        "Company",
        "Co",
        "Corporation",
        "Corp",
        "Ltd",
        "Display",
        "Technologies",
        "Technology",
        "Computer",
        "International",
        "GmbH",
    ];
    let make = make.split(',').next().unwrap_or(make).trim();
    let end = make.split(' ').skip(1).find(|w| LEGAL.contains(&w.trim_end_matches('.')));
    end.and_then(|w| make.split_once(&format!(" {w}"))).map_or(make, |(name, _)| name)
}

fn built_in(name: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|p| name.starts_with(p))
}

fn title(m: &Value) -> String {
    let text = |k: &str| m[k].as_str().unwrap_or_default().trim().to_owned();
    let (name, make, model) = (text("name"), text("make"), text("model"));
    match () {
        () if built_in(&name) => tr("Built-in screen"),
        () if model.is_empty() || model.starts_with("0x") => name,
        () if make.is_empty() || model.starts_with(&make) => model,
        () => format!("{} {model}", brand(&make)),
    }
}

fn parse_mode(text: &str) -> Option<(i64, i64, f64)> {
    let (size, rate) = text.trim_end_matches("Hz").split_once('@')?;
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?, rate.parse().ok()?))
}

struct Screen {
    name: String,
    on: bool,
    mode: (i64, i64, f64),
    x: i64,
    y: i64,
    scale: f64,
    transform: i64,
    vrr: bool,
    hdr: bool,
}

/// Reads and checks a whole arrangement: nothing is applied if a part is wrong.
fn read_all(v: &Value) -> Res<Vec<Screen>> {
    let known: Vec<String> = all().iter().filter_map(|m| m["name"].as_str().map(str::to_owned)).collect();
    let mut out = vec![];
    for d in items(v) {
        let name = d["name"].as_str().unwrap_or_default().to_owned();
        if !known.contains(&name) {
            return Err(format!("la pantalla {name} ya no está conectada"));
        }
        let mode = d["mode"].as_str().and_then(parse_mode).ok_or_else(|| format!("modo no válido para {name}"))?;
        let number = |k: &str| d[k].as_f64().filter(|n| n.abs() < 100_000.0).ok_or_else(|| format!("falta «{k}» de {name}"));
        let scale = number("scale")?;
        if !(0.4..=5.0).contains(&scale) {
            return Err(format!("escala no válida para {name}: {scale}"));
        }
        out.push(Screen {
            on: d["on"] != false,
            mode,
            x: number("x")? as i64,
            y: number("y")? as i64,
            scale,
            transform: (number("transform")? as i64).rem_euclid(8),
            vrr: d["vrr"] == true,
            hdr: d["hdr"] == true,
            name,
        });
    }
    if !out.iter().any(|s| s.on) {
        return Err("tiene que quedar una pantalla encendida".into());
    }
    // The first one at the origin: negative positions confuse old programs that run through XWayland.
    let on = || out.iter().filter(|s| s.on);
    let (x, y) = (on().map(|s| s.x).min().unwrap_or(0), on().map(|s| s.y).min().unwrap_or(0));
    for s in &mut out {
        (s.x, s.y) = (s.x - x, s.y - y);
    }
    Ok(out)
}

fn quoted(t: &str) -> String {
    format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " "))
}

impl Screen {
    fn lua(&self) -> String {
        let name = quoted(&self.name);
        if !self.on {
            return format!("hl.monitor({{ output = {name}, disabled = true }})");
        }
        let (w, h, rate) = self.mode;
        format!(
            "hl.monitor({{ output = {name}, mode = \"{w}x{h}@{rate:.2}\", position = \"{}x{}\", scale = {:.6}, transform = {}, vrr = {}{} }})",
            self.x,
            self.y,
            self.scale,
            self.transform,
            u8::from(self.vrr),
            // What is not HDR would look too dark with the 80 nits of the standard.
            if self.hdr { ", bitdepth = 10, cm = \"hdr\", sdr_max_luminance = 200" } else { "" }
        )
    }
}

fn apply(new: &[Screen]) -> Res {
    // First the ones that stay on, so that there is always somewhere to put the windows.
    let mut order: Vec<&Screen> = new.iter().collect();
    order.sort_by_key(|s| !s.on);
    let code: Vec<String> = order.iter().map(|s| s.lua()).collect();
    let said = output("hyprctl", &["eval", &code.join(" ")]).ok_or("Hyprland no responde")?;
    if said != "ok" {
        return Err(format!("Hyprland no ha aceptado el cambio: {said}"));
    }
    // It applies them in its next turn. A mode that the screen does not admit is replaced by another.
    std::thread::sleep(Duration::from_millis(700));
    let now = all();
    for s in new.iter().filter(|s| s.on) {
        let m = now.iter().find(|m| m["name"] == s.name.as_str());
        if m.is_none_or(|m| {
            m["disabled"] == true || (m["width"].as_i64(), m["height"].as_i64()) != (Some(s.mode.0), Some(s.mode.1))
        }) {
            return Err(format!("{} no admite {}×{} a {:.0} Hz", s.name, s.mode.0, s.mode.1, s.mode.2));
        }
    }
    Ok(())
}

fn undo() -> Res {
    let trial = runtime_file("displays.json");
    let Some(t) = read_json(&trial) else { return Ok(()) };
    // One of them may have been unplugged meanwhile: the others go back all the same.
    let now = all();
    let before = items(&t["before"]).filter(|b| now.iter().any(|m| m["name"] == b["name"])).cloned().collect();
    let done = read_all(&Value::Array(before)).and_then(|b| apply(&b));
    // With no screen left on, Hyprland says yes and does nothing until it reads its files again, which have the ones kept.
    let done = done.or_else(|e| output("hyprctl", &["reload"]).map(drop).ok_or(e));
    match fs::remove_file(&trial) {
        // When the time runs out, the guard and the window undo it at once.
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(fail(&trial, e)),
        _ => done,
    }
}

/// Screens that are not connected now keep their line.
fn save(v: &Value) -> Res {
    let new = read_all(v)?;
    let old = fs::read_to_string(file()).unwrap_or_default();
    let mut text = String::from("-- Lo escribe la página «Pantallas» de los ajustes.\n");
    for l in old.lines().filter(|l| l.trim_start().starts_with("hl.monitor(")) {
        if !new.iter().any(|s| l.contains(&format!("output = {},", quoted(&s.name)))) {
            let _ = writeln!(text, "{l}");
        }
    }
    for s in &new {
        let _ = writeln!(text, "{}", s.lua());
    }
    write(&file(), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brands() {
        let of = ["Samsung Electric Company", "Red Hat, Inc.", "Dell Inc.", "LG Electronics", "BNQ", "Lenovo Group Limited"];
        assert_eq!(of.map(brand), ["Samsung", "Red Hat", "Dell", "LG", "BNQ", "Lenovo Group Limited"]);
    }

    #[test]
    fn scales_give_whole_pixels() {
        assert_eq!(scales(1920, 1080), [0.75, 1.0, 1.25, 1.5, 1.6666666666666667, 2.0]);
        assert_eq!(scales(3840, 2160), [0.75, 1.0, 1.25, 1.5, 1.6666666666666667, 2.0, 2.5, 3.0]);
        for (w, h) in [(1366, 768), (2560, 1600), (2256, 1504), (640, 480), (1600, 900)] {
            let s = scales(w, h);
            assert!(s.contains(&1.0), "{w}x{h}: {s:?}");
            for x in s {
                assert!((w as f64 / x).fract() < 1e-6 && (h as f64 / x).fract() < 1e-6, "{w}x{h}: {x}");
            }
        }
    }

    #[test]
    fn modes_and_lua() {
        assert_eq!(parse_mode("1920x1080@59.94Hz"), Some((1920, 1080, 59.94)));
        assert_eq!(parse_mode("preferred"), None);
        let s = Screen {
            name: "A\"b".into(),
            on: true,
            mode: (1920, 1080, 60.0),
            x: 10,
            y: 0,
            scale: 1.25,
            transform: 1,
            vrr: false,
            hdr: false,
        };
        let line = "hl.monitor({ output = \"A\\\"b\", mode = \"1920x1080@60.00\", position = \"10x0\", scale = 1.250000, transform = 1, vrr = 0 })";
        assert_eq!(s.lua(), line);
        let hdr = Screen { hdr: true, ..s }.lua();
        assert!(hdr.ends_with("vrr = 0, bitdepth = 10, cm = \"hdr\", sdr_max_luminance = 200 })"), "{hdr}");
    }
}
