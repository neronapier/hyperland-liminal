//! Keyboard, mouse and touchpad: options of Hyprland, and the keyboard of the login screen.
use crate::{
    cli::{Args, Command},
    commands::hyprconfig,
    util::*,
};
use serde_json::{Map, Value, json};
use std::{fs, path::Path};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system input",
        about: "Ajustes del teclado, el ratón y el panel táctil, en JSON",
        run: |_| status(),
        ..Command::BASE
    },
    Command {
        name: "system input layouts",
        about: "Distribuciones de teclado con su nombre traducido, en JSON",
        run: |_| answer(&Value::Array(layouts()?)),
        ..Command::BASE
    },
    Command {
        name: "system input set",
        args: "<ajuste> <valor>",
        about: "Cambia uno de los ajustes que muestra «system input»",
        run: set,
        ..Command::BASE
    },
    Command {
        name: "system input login",
        about: "Usa las distribuciones de la sesión también en la pantalla de inicio",
        run: |_| login(),
        ..Command::BASE
    },
];

enum Kind {
    Switch,
    /// Between two numbers.
    Number(f64, f64),
    One(&'static [&'static str]),
}
use Kind::*;

/// Name for the interface, option of Hyprland, and what it admits.
const OPTIONS: &[(&str, &str, Kind)] = &[
    ("repeatDelay", "input:repeat_delay", Number(100.0, 2000.0)),
    ("repeatRate", "input:repeat_rate", Number(1.0, 100.0)),
    ("numlock", "input:numlock_by_default", Switch),
    ("speed", "input:sensitivity", Number(-1.0, 1.0)),
    ("acceleration", "input:accel_profile", One(&["adaptive", "flat"])),
    ("natural", "input:natural_scroll", Switch),
    ("leftHanded", "input:left_handed", Switch),
    ("scroll", "input:scroll_factor", Number(0.1, 5.0)),
    ("focusFollows", "input:follow_mouse", One(&["1", "2"])),
    ("padTap", "input:touchpad:tap_to_click", Switch),
    ("padNatural", "input:touchpad:natural_scroll", Switch),
    ("padTyping", "input:touchpad:disable_while_typing", Switch),
    ("padFingers", "input:touchpad:clickfinger_behavior", Switch),
    ("padScroll", "input:touchpad:scroll_factor", Number(0.1, 5.0)),
];

/// Keys that change to the next layout.
const SWITCHES: &[&str] = &[
    "grp:alt_shift_toggle",
    "grp:ctrl_shift_toggle",
    "grp:ctrl_alt_toggle",
    "grp:caps_toggle",
    "grp:shifts_toggle",
    "grp:menu_toggle",
];

const EMPTY: &str = "[[EMPTY]]";

/// The modifiers wait for the next key instead of having to be held; twice, they stay. xkb does it, but no option of its
/// own turns it on, so it goes in the folder of the user. Super is left out: on its own it opens the menu.
const STICKY: &str = "umbra:sticky";
const STICKY_RULE: &str = "! option = symbols\n  umbra:sticky = +umbra(sticky)\n\n";

fn sticky_symbols() -> String {
    let keys = [
        ("LFSH", "Shift_L", "Shift"),
        ("RTSH", "Shift_R", "Shift"),
        ("LCTL", "Control_L", "Control"),
        ("RCTL", "Control_R", "Control"),
        ("LALT", "Alt_L", "Mod1"),
    ];
    let one = |(key, symbol, modifier): (&str, &str, &str)| {
        format!(
            "    override key <{key}> {{ type = \"ONE_LEVEL\", symbols[Group1] = [ {symbol} ], actions[Group1] = [ LatchMods(modifiers = {modifier}, clearLocks, latchToLock) ] }};\n"
        )
    };
    format!("partial modifier_keys\nxkb_symbols \"sticky\" {{\n{}}};\n", keys.map(one).concat())
}

/// What the user had there stays.
fn teach_sticky(folder: &Path) -> Res {
    write(&folder.join("symbols/umbra"), sticky_symbols())?;
    let rules = folder.join("rules/evdev");
    let old = match fs::read_to_string(&rules) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "! include %S/evdev\n".into(),
        Err(e) => return Err(fail(&rules, e)),
    };
    if old.contains(STICKY) { Ok(()) } else { write(&rules, format!("{STICKY_RULE}{old}")) }
}

/// The options of the keyboard with those that `out` does not want taken away, and one more.
fn with_option(old: &str, out: impl Fn(&str) -> bool, more: Option<&str>) -> String {
    let all = old.split(',').map(str::trim).filter(|o| !o.is_empty() && !out(o));
    all.chain(more).collect::<Vec<_>>().join(",")
}

fn option(name: &str) -> Value {
    let v = hyprland(&format!("getoption {name}"));
    ["bool", "int", "float", "str"].iter().map(|k| v[k].clone()).find(|v| !v.is_null()).unwrap_or_default()
}

fn text_option(name: &str) -> String {
    option(name).as_str().filter(|t| *t != EMPTY).unwrap_or_default().to_owned()
}

/// [{layout, variant}], in the order in which they alternate.
fn chosen_layouts() -> Vec<(String, String)> {
    let (l, v) = (text_option("input:kb_layout"), text_option("input:kb_variant"));
    let mut variants = v.split(',');
    let all = l.split(',').map(str::trim).filter(|l| !l.is_empty());
    all.map(|l| (l.to_owned(), variants.next().unwrap_or_default().trim().to_owned())).collect()
}

fn status() -> Res<i32> {
    let mut out: Map<String, Value> = Map::new();
    for (name, key, kind) in OPTIONS {
        let v = option(key);
        out.insert(
            (*name).into(),
            match kind {
                Switch => json!(v == true || v == 1),
                Number(..) => v,
                One(_) => {
                    json!(v.as_str().map_or_else(|| v.to_string(), |t| if t == EMPTY { String::new() } else { t.to_owned() }))
                }
            },
        );
    }
    let layouts: Vec<Value> = chosen_layouts().into_iter().map(|(l, v)| json!({"layout": l, "variant": v})).collect();
    let options = text_option("input:kb_options");
    out.insert("layouts".into(), json!(layouts));
    out.insert("switch".into(), json!(options.split(',').map(str::trim).find(|o| o.starts_with("grp:")).unwrap_or_default()));
    out.insert("sticky".into(), json!(options.split(',').any(|o| o.trim() == STICKY)));
    out.insert("touchpad".into(), json!(has_touchpad()));
    answer(&Value::Object(out))
}

/// udev recognises them.
fn has_touchpad() -> bool {
    let all = fs::read_dir("/run/udev/data").into_iter().flatten().flatten();
    all.filter(|e| e.file_name().to_string_lossy().starts_with("c13:"))
        .any(|e| fs::read_to_string(e.path()).is_ok_and(|t| t.contains("ID_INPUT_TOUCHPAD=1")))
}

fn layouts() -> Res<Vec<Value>> {
    const RULES: &str = "/usr/share/X11/xkb/rules/evdev.lst";
    let text = fs::read_to_string(RULES).map_err(|e| format!("{RULES}: {e}"))?;
    let mut section = "";
    let mut out = vec![];
    for l in text.lines() {
        if let Some(s) = l.strip_prefix('!') {
            section = s.trim();
            continue;
        }
        let Some((code, name)) = l.trim().split_once(char::is_whitespace) else { continue };
        let name = name.trim();
        match section {
            // «custom» is for whoever writes their own file.
            "layout" if code != "custom" => out.push((code.to_owned(), String::new(), name)),
            "variant" => {
                let Some((layout, name)) = name.split_once(": ") else { continue };
                out.push((layout.to_owned(), code.to_owned(), name));
            }
            _ => {}
        }
    }
    let show = |(l, v, n): (String, String, &str)| json!({"layout": l, "variant": v, "name": translated("xkeyboard-config", n)});
    let mut all: Vec<Value> = out.into_iter().map(show).collect();
    all.sort_by_key(|x| x["name"].as_str().map(str::to_lowercase));
    Ok(all)
}

fn set(a: Args) -> Res<i32> {
    let (name, value) = (a.rest[0].as_str(), a.rest[1].as_str());
    let bad = || format!("valor no válido para {name}: {value}");
    let mut set: Vec<(String, String)> = vec![];
    let mut reset = vec![];
    match name {
        "layouts" => {
            let known = layouts()?;
            let wanted: Vec<(&str, &str)> = value.split(',').map(|l| l.split_once(':').unwrap_or((l, ""))).collect();
            for (l, v) in &wanted {
                if !known.iter().any(|k| k["layout"] == *l && k["variant"] == *v) {
                    return Err(format!("no existe la distribución {l} {v}"));
                }
            }
            // xkb does not admit more.
            if wanted.len() > 4 {
                return Err("como mucho, cuatro distribuciones a la vez".into());
            }
            let join = |f: fn(&(&str, &str)) -> String| wanted.iter().map(f).collect::<Vec<_>>().join(",");
            set.push(("input:kb_layout".into(), join(|w| w.0.to_owned())));
            set.push(("input:kb_variant".into(), join(|w| w.1.to_owned())));
        }
        "switch" => {
            if !value.is_empty() && value != "none" && !SWITCHES.contains(&value) {
                return Err(bad());
            }
            // Other options of the keyboard are of the user.
            let old = text_option("input:kb_options");
            let all = with_option(&old, |o| o.starts_with("grp:"), Some(value).filter(|v| !v.is_empty() && *v != "none"));
            set.push(("input:kb_options".into(), all));
        }
        "sticky" => {
            let on = on_off(value)?;
            if on {
                teach_sticky(&config().join("xkb"))?;
            }
            let all = with_option(&text_option("input:kb_options"), |o| o == STICKY, on.then_some(STICKY));
            set.push(("input:kb_options".into(), all));
        }
        _ => {
            let (_, key, kind) = OPTIONS.iter().find(|o| o.0 == name).ok_or_else(|| format!("no existe el ajuste {name}"))?;
            let value = match kind {
                Switch => on_off(value)?.to_string(),
                Number(least, most) => {
                    let n = value.parse::<f64>().ok().filter(|n| (*least..=*most).contains(n)).ok_or_else(bad)?;
                    format!("{}", (n * 100.0).round() / 100.0)
                }
                One(all) if all.contains(&value) => value.to_owned(),
                One(_) => return Err(bad()),
            };
            if value.is_empty() { reset.push((*key).to_owned()) } else { set.push(((*key).to_owned(), value)) }
        }
    }
    hyprconfig::write_options(&hyprconfig::overrides(), &set, &reset)?;
    // Hyprland misses the last of several quick changes, as when dragging a slider.
    quiet("hyprctl", &["reload", "config-only"]);
    Ok(0)
}

/// systemd-localed: the console and the login screen, which asks for permission.
fn login() -> Res<i32> {
    let all = chosen_layouts();
    let join = |f: fn(&(String, String)) -> &str| all.iter().map(f).collect::<Vec<_>>().join(",");
    let (layouts, variants) = (join(|l| &l.0), join(|l| &l.1));
    let variants = if variants.chars().all(|c| c == ',') { String::new() } else { variants };
    // The login screen does not have the file of the sticky keys.
    let options = with_option(&text_option("input:kb_options"), |o| o == STICKY, None);
    let bus = Bus::system()?;
    let service = bus.object("org.freedesktop.locale1", "/org/freedesktop/locale1");
    let args = (layouts.as_str(), "", variants.as_str(), options.as_str(), true, true);
    service.call::<_, ()>("org.freedesktop.locale1", "SetX11Keyboard", args)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticky_keys_respect_what_was_there() {
        let folder = std::env::temp_dir().join(format!("liminal-xkb-{}", std::process::id()));
        let rules = folder.join("rules/evdev");
        write(&rules, "! option = symbols\n  mia:tecla = +mia(tecla)\n! include %S/evdev\n").unwrap();
        teach_sticky(&folder).unwrap();
        teach_sticky(&folder).unwrap();
        let text = fs::read_to_string(&rules).unwrap();
        assert!(text.contains("mia:tecla") && text.matches(STICKY).count() == 1, "{text}");
        assert!(fs::read_to_string(folder.join("symbols/umbra")).unwrap().matches("LatchMods").count() == 5);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(with_option("grp:alt_shift_toggle, umbra:sticky", |o| o == STICKY, None), "grp:alt_shift_toggle");
        assert_eq!(with_option("", |_| false, Some(STICKY)), STICKY);
    }

    #[test]
    fn layouts_are_read() {
        // Only where xkeyboard-config is installed.
        let Ok(all) = layouts() else { return };
        let has = |l: &str, v: &str| all.iter().any(|x| x["layout"] == l && x["variant"] == v);
        assert!(has("latam", "") && has("us", "intl") && !has("custom", "") && all.len() > 300);
    }
}
