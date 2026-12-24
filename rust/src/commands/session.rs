//! The session: ending it, turning off, what the lock screen shows and the location agent.
use super::{apps, files};
use crate::{
    cli::{Args, Command, opt},
    util::*,
};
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
        options: &[opt(&["--wait"], "<ms>", "espera antes, para que se cierre lo que lo ha pedido")],
        needs: &["hyprpicker"],
        notify: true,
        run: |a| {
            std::thread::sleep(Duration::from_millis(a.number("--wait", 0)?));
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
        name: "session",
        args: "<suspend|hibernate|poweroff|reboot|firmware|logout>",
        about: "Suspende, apaga, reinicia (firmware: en los ajustes de la placa) o cierra la sesión",
        notify: true,
        run: |a| end(&a.rest[0]),
        ..Command::BASE
    },
    Command {
        name: "session menu",
        about: "Lo que tiene en cuenta el menú de sesión, en JSON: instalaciones, descargas y si puede entrar otra persona",
        run: |_| {
            let switch = several(&fs::read_to_string("/etc/passwd").unwrap_or_default()) && greeter_again();
            answer(&serde_json::json!({ "packages": installing(), "downloads": downloading(), "switch": switch }))
        },
        ..Command::BASE
    },
    Command {
        name: "session switch",
        about: "Va a la pantalla de entrada para que entre otra persona; esta sesión sigue abierta y bloqueada",
        notify: true,
        run: |_| switch(),
        ..Command::BASE
    },
    Command {
        name: "once",
        args: "<programa> [argumentos...]",
        about: "Abre un programa si no está ya abierto",
        run: once,
        ..Command::BASE
    },
    Command {
        name: "geoclue-agent",
        about: "Inicia el agente que da permiso para usar la ubicación",
        run: |_| geoclue_agent(),
        ..Command::BASE
    },
];

fn end(how: &str) -> Res<i32> {
    let (order, closing): (&[&str], bool) = match how {
        // It has its own checks, and locks the screen first.
        "hibernate" => return if apps::safe() { super::system::power::go(false, false) } else { Ok(1) },
        // If it can't hibernate later, «sleep» only suspends.
        "suspend" if crate::hibernation::after().is_some() => (&["sleep"], false),
        "suspend" => (&["suspend"], false),
        "poweroff" => (&["poweroff"], true),
        "reboot" => (&["reboot"], true),
        "firmware" => (&["reboot", "--firmware-setup"], true),
        "logout" => return logout(),
        _ => return Err(format!("no existe «{how}»: suspend, hibernate, poweroff, reboot, firmware o logout")),
    };
    // Closing the windows comes after the check: if programs are being installed, nothing happens except the notice.
    if !apps::safe() {
        return Ok(1);
    }
    if closing && !apps::startable() {
        return Ok(1);
    }
    if closing {
        close_windows();
    }
    // It may ask for a password, or wait for a program that is saving something.
    let limit = Duration::from_secs(600);
    // Without --no-wall the notice for other terminals is what is seen on screen when the session closes.
    let wall: &[&str] = if closing { &["--no-wall"] } else { &[] };
    if quiet_for(limit, "systemctl", &[order, wall].concat()) || quiet_for(limit, "loginctl", order) {
        return Ok(0);
    }
    Err("el sistema no lo ha permitido".into())
}

fn close_windows() {
    // From a terminal, it is one of the windows that are closed.
    // SAFETY: ignoring a signal runs no code of ours.
    unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    // Those of X11 may come without a number, and -1 would be every program of the user.
    let windows = hyprland("clients");
    let pids = items(&windows).filter_map(|w| i32::try_from(w["pid"].as_i64()?).ok()).filter(|p| *p > 1);
    pids.collect::<std::collections::BTreeSet<_>>().into_iter().for_each(|p| signal(p, libc::SIGTERM));
}

fn logout() -> Res<i32> {
    close_windows();
    // These two crash if the compositor goes away before them
    pids_of("hyprsunset").into_iter().for_each(|p| signal(p, libc::SIGTERM));
    quiet_for(Duration::from_secs(1), "systemctl", &["--user", "stop", "xdg-desktop-portal-hyprland"]);
    for _ in 0..25 {
        if pids_of("hyprsunset").is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for (pid, name, _) in processes() {
        if name.to_lowercase().contains("hyprland") {
            signal(pid, libc::SIGTERM);
        }
    }
    Ok(0)
}

/// More than one person has an account.
fn several(passwd: &str) -> bool {
    let person = |line: &&str| {
        let mut parts = line.split(':');
        let uid = parts.nth(2).and_then(|u| u.parse::<u32>().ok());
        let enters = parts.next_back().is_some_and(|shell| !shell.ends_with("/nologin") && !shell.ends_with("/false"));
        uid.is_some_and(|u| (1000..60000).contains(&u)) && enters
    };
    passwd.lines().filter(person).count() > 1
}

/// SDDM 0.21 looks for this text instead of «tty1», takes the terminal of the open session and leaves it frozen.
/// Corrected in its repository (`Display.cpp`, `fetchAvailableVt`), in no version yet.
fn greeter_again() -> bool {
    let wrong: Vec<u8> = "ttySDDM_INITIAL_VT".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::read("/usr/bin/sddm").is_ok_and(|program| !program.windows(wrong.len()).any(|w| w == wrong))
}

fn switch() -> Res<i32> {
    if !greeter_again() {
        return Err("esta versión de la pantalla de entrada no puede abrirse dos veces".into());
    }
    lock_now()?;
    let seat = std::env::var("XDG_SEAT_PATH").unwrap_or_else(|_| "/org/freedesktop/DisplayManager/Seat0".into());
    let bus = Bus::system()?;
    bus.object("org.freedesktop.DisplayManager", seat).call::<_, ()>(
        "org.freedesktop.DisplayManager.Seat",
        "SwitchToGreeter",
        (),
    )?;
    Ok(0)
}

fn once(a: Args) -> Res<i32> {
    use std::os::unix::process::CommandExt;
    if !pids_of(&a.rest[0]).is_empty() {
        return Ok(0);
    }
    let error = std::process::Command::new(&a.rest[0]).args(&a.rest[1..]).exec();
    Err(format!("{}: {error}", a.rest[0]))
}

fn installing() -> bool {
    const MANAGERS: &[&str] = &["yay", "paru", "dnf", "zypper", "apt", "apx", "xbps", "snap", "apk", "yum", "epsi", "pikman"];
    running(MANAGERS)
        || Path::new("/var/lib/pacman/db.lck").exists()
        || quiet("systemctl", &["is-active", "--quiet", "liminal-apps"])
}

fn downloading() -> bool {
    running(&["curl", "wget", "aria2c", "yt-dlp"])
        || files::user_dir("downloads").is_some_and(|d| {
            let mut names = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.file_name());
            names.any(|n| [".crdownload", ".part"].iter().any(|end| n.to_string_lossy().ends_with(end)))
        })
}

/// That the shell is running does not mean that it locks: it may be stuck, or be only a window.
pub fn lock_now() -> Res<i32> {
    let locked = || hyprland("locked")["locked"] == true;
    if locked() {
        return Ok(0);
    }
    quiet("hyprctl", &["dispatch", "hl.dsp.global(\"quickshell:lock\")"]);
    // The shell may have been told to open hyprlock: a second one would stay behind after unlocking.
    let mut waits = 0;
    while waits < 30 || (waits < 100 && running(&["hyprlock"])) {
        if locked() {
            return Ok(0);
        }
        std::thread::sleep(Duration::from_millis(50));
        waits += 1;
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
    if read("status") == "Charging" { format!("(+) {level}%") } else { tr("%1% remaining").replace("%1", &level) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_has_an_account() {
        let one = "root:x:0:0::/root:/bin/bash\nalberto:x:1000:1000:Gonzales Alberto:/home/alberto:/usr/bin/fish\nnobody:x:65534:65534::/:/usr/bin/nologin\n";
        assert!(!several(one));
        assert!(!several(&format!("{one}copias:x:1001:1001::/srv:/usr/bin/nologin\nrota\n")));
        assert!(several(&format!("{one}rosa:x:1001:1001:Gonzales Rosa:/home/rosa:/bin/bash\n")));
    }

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
