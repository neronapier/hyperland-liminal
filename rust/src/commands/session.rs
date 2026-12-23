//! Small pieces of the session: what the lock screen shows and the location agent.
use crate::{cli::Command, util::*};
use std::{fs, path::Path, time::Duration};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "lock status",
        about: "Texto de la batería para la pantalla de bloqueo; vacío si no hay",
        run: |_| {
            println!("{}", battery(Path::new("/sys/class/power_supply")));
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "lock capslock",
        about: "Aviso de Bloq Mayús para la pantalla de bloqueo; vacío si está desactivado",
        run: |_| {
            let on = items(&hyprland("devices")["keyboards"]).any(|k| k["main"] == true && k["capsLock"] == true);
            println!("{}", if on { tr("Caps Lock active") } else { String::new() });
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "notify",
        args: "<título> [texto]",
        about: "Muestra un aviso en el idioma de la interfaz; para los atajos",
        needs: &["notify-send"],
        run: |a| {
            notify("Umbra", &tr(&a.rest[0]), &a.arg(1).map(tr).unwrap_or_default());
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "pick-color",
        about: "Copia el color del punto de la pantalla que se elija",
        needs: &["hyprpicker"],
        notify: true,
        run: |_| {
            // Without a colour, it was cancelled.
            if let Some(color) = chosen("hyprpicker", &["-a"]).filter(|c| !c.is_empty()) {
                notify("Umbra", &tr("Color copied"), &color);
            }
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "lock now",
        about: "Bloquea la pantalla con la interfaz o, si no responde, con hyprlock",
        needs: &["hyprctl", "hyprlock"],
        run: |_| lock_now(),
        ..Command::BASE
    },
    Command {
        name: "geoclue-agent",
        about: "Inicia el agente que da permiso para usar la ubicación",
        run: |_| geoclue_agent(),
        ..Command::BASE
    },
];

/// That the shell is running does not mean that it locks: it may be stuck, or be only a window.
pub fn lock_now() -> Res<i32> {
    let locked = || hyprland("locked")["locked"] == true;
    if locked() {
        return Ok(0);
    }
    quiet("hyprctl", &["dispatch", "hl.dsp.global(\"quickshell:lock\")"]);
    for _ in 0..30 {
        if locked() {
            return Ok(0);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // If the shell locks at the same time, the compositor turns the second one away.
    if detach("hyprlock", &[]) { Ok(0) } else { Err("no se ha podido bloquear la pantalla".into()) }
}

fn geoclue_agent() -> Res<i32> {
    const AGENT: &str = "geoclue-2.0/demos/agent";
    if processes().iter().any(|p| p.2.join(" ").contains(AGENT)) {
        println!("GeoClue agent is already running.");
        return Ok(0);
    }
    for path in ["/usr/libexec", "/usr/lib"].map(|d| format!("{d}/{AGENT}")) {
        if is_exec(Path::new(&path)) {
            println!("Starting GeoClue agent from: {path}");
            // As a service it ends with the session; on its own it would stay, and with it all those of the user
            let unit = ["--user", "--collect", "--quiet", "--unit=liminal-geoclue", "-pPartOf=graphical-session.target", &path];
            if !quiet("systemd-run", &unit) {
                detach(&path, &[]);
            }
            return Ok(0);
        }
    }
    println!("GeoClue agent not found in known paths.\nPlease install GeoClue.");
    Ok(1)
}

/// Text for the lock screen; empty without a battery.
fn battery(supplies: &Path) -> String {
    let mut all: Vec<_> = fs::read_dir(supplies).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    let Some(bat) =
        all.iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().contains("BAT")) && p.join("uevent").is_file())
    else {
        return String::new();
    };
    let read = |f: &str| fs::read_to_string(bat.join(f)).unwrap_or_default().trim().to_owned();
    let level = read("capacity");
    if read("status") == "Charging" { format!("(+) {level}%") } else { format!("{level}% remaining") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_text() {
        let dir = std::env::temp_dir().join(format!("liminal-bat-{}", std::process::id()));
        assert_eq!(battery(&dir), "");
        for (d, status, level) in [("AC", "", ""), ("BAT0", "Charging", "80"), ("hidpp_0", "Discharging", "5")] {
            fs::create_dir_all(dir.join(d)).unwrap();
            for (f, v) in [("uevent", ""), ("status", status), ("capacity", level)] {
                fs::write(dir.join(d).join(f), format!("{v}\n")).unwrap();
            }
        }
        assert_eq!(battery(&dir), "(+) 80%");
        fs::write(dir.join("BAT0/status"), "Discharging\n").unwrap();
        assert_eq!(battery(&dir), "80% remaining");
        fs::remove_dir_all(&dir).unwrap();
    }
}
