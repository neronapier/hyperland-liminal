//! Energy: when the session locks, the screen turns off and the computer sleeps (hypridle), and
//! what closing the lid does (logind). The profiles and the battery are read by the interface.
use super::{admin, admin_slow};
use crate::{
    cli::{Args, Command, flag, opt},
    commands::apps::copies,
    hibernation, luks,
    util::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command { name: "system power", about: "Tiempos de espera, tapa y batería, en JSON", run: |_| status(), ..Command::BASE },
    Command {
        name: "system power idle",
        about: "Segundos sin usar el equipo hasta cada cosa; 0, nunca",
        options: &[
            opt(&["--lock"], "<segundos>", "bloquear la sesión"),
            opt(&["--screen"], "<segundos>", "apagar la pantalla"),
            opt(&["--sleep"], "<segundos>", "suspender"),
        ],
        run: idle,
        ..Command::BASE
    },
    Command {
        name: "system power lid",
        args: "<suspend|lock|ignore>",
        about: "Qué hace el equipo al cerrar la tapa",
        run: |a| {
            if !["suspend", "lock", "ignore"].contains(&a.rest[0].as_str()) {
                return Err(format!("valor no válido: {}", a.rest[0]));
            }
            admin(&["lid", &a.rest[0]])?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system power limit",
        args: "<on|off>",
        about: "Deja de cargar la batería antes de llenarla, para que dure más años",
        run: |a| limit(on_off(&a.rest[0])?),
        ..Command::BASE
    },
    Command {
        name: "system power hibernation",
        args: "<on|off>",
        about: "Reserva en el disco el sitio para hibernar, o lo devuelve",
        run: |a| {
            on_off(&a.rest[0])?;
            // Bringing back what is in the disk can take minutes.
            admin_slow(&["hibernation", &a.rest[0]])?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system power hibernate-after",
        args: "<minutos|never>",
        about: "Cuánto espera suspendido el equipo antes de hibernar",
        run: |a| {
            admin(&["hibernation", "after", &a.rest[0]])?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "root-sleep",
        args: "<servicio>",
        about: "Suspende y después hiberna, o solo suspende si no se podría volver (lo hacen los servicios de systemd)",
        run: |a| sleep(&a.rest[0]),
        ..Command::BASE
    },
    Command {
        name: "system power hibernate",
        about: "Bloquea la sesión, guarda la memoria en el disco y apaga el equipo",
        options: &[
            flag(&["--check"], "no hace nada: acaba en 1 si no se puede hibernar"),
            flag(&["--safe"], "lo mismo, mirando solo si después se podría volver (lo usa el servicio de hibernar)"),
        ],
        notify: true,
        run: hibernate,
        ..Command::BASE
    },
];

struct Step {
    name: &'static str,
    option: &'static str,
    /// What its command contains, to find it in a file that the user may have changed.
    mark: &'static [&'static str],
    lines: &'static str,
}

const STEPS: &[Step] = &[
    Step {
        name: "lock",
        option: "--lock",
        mark: &["lock-session", "hyprlock"],
        lines: "    on-timeout = loginctl lock-session\n",
    },
    Step {
        name: "screen",
        option: "--screen",
        mark: &["dpms"],
        lines: "    on-timeout = hyprctl dispatch 'hl.dsp.dpms({ action = \"disable\" })'\n    on-resume = hyprctl dispatch 'hl.dsp.dpms({ action = \"enable\" })'\n",
    },
    Step { name: "sleep", option: "--sleep", mark: &["suspend"], lines: "    on-timeout = liminal session suspend\n" },
];

fn file() -> PathBuf {
    config().join("hypr/hypridle.conf")
}

/// The `listener { … }` blocks: where they start and end, their command and their time.
fn listeners(text: &str) -> Vec<(usize, usize, String, i64)> {
    let mut out = vec![];
    let (mut at, mut open): (usize, Option<(usize, String, i64)>) = (0, None);
    for l in text.split_inclusive('\n') {
        let code = l.split('#').next().unwrap_or_default().trim();
        match &mut open {
            None if code.starts_with("listener") && code.contains('{') => open = Some((at, String::new(), 0)),
            Some((start, command, time)) => {
                if code.starts_with('}') {
                    out.push((*start, at + l.len(), std::mem::take(command), *time));
                    open = None;
                } else if let Some((k, v)) = code.split_once('=') {
                    match k.trim() {
                        "timeout" => *time = v.trim().parse().unwrap_or(0),
                        "on-timeout" => *command = v.trim().to_owned(),
                        _ => {}
                    }
                }
            }
            None => {}
        }
        at += l.len();
    }
    out
}

fn is(step: &Step, command: &str) -> bool {
    // The default file names its command in a variable.
    step.mark.iter().any(|m| command.contains(m))
}

fn change(text: &str, step: &Step, seconds: i64) -> String {
    let mut text = text.to_owned();
    let mine: Vec<_> = listeners(&text).into_iter().filter(|l| is(step, &l.2)).collect();
    let time = regex::Regex::new(r"(?m)^(\s*timeout\s*=\s*)\d+.*$").expect("expresión fija");
    // From the end, so that the positions of the others are still right.
    for (i, (start, end, _, _)) in mine.iter().enumerate().rev() {
        if seconds > 0 && i == 0 {
            let block = time.replace(&text[*start..*end], format!("${{1}}{seconds}")).into_owned();
            text.replace_range(*start..*end, &block);
        } else {
            text.replace_range(*start..*end, "");
        }
    }
    if seconds > 0 && mine.is_empty() {
        text = format!("{}\n\nlistener {{\n    timeout = {seconds}\n{}}}\n", text.trim_end(), step.lines);
    }
    text
}

fn status() -> Res<i32> {
    let text = fs::read_to_string(file()).unwrap_or_default();
    let all = listeners(&text);
    let mut out = json!({"idle": {}});
    for s in STEPS {
        out["idle"][s.name] = json!(all.iter().find(|l| is(s, &l.2)).map_or(0, |l| l.3));
    }
    let bus = Bus::system()?;
    let upower = bus.object("org.freedesktop.UPower", "/org/freedesktop/UPower");
    let logind = bus.object("org.freedesktop.login1", "/org/freedesktop/login1");
    let lid = upower.get::<bool>("org.freedesktop.UPower", "LidIsPresent").unwrap_or(false);
    out["lid"] = if lid {
        let action = logind.get::<String>("org.freedesktop.login1.Manager", "HandleLidSwitch").unwrap_or_default();
        // Both suspend; what comes afterwards is of hibernation.
        json!(if ["sleep", "suspend-then-hibernate"].contains(&action.as_str()) { "suspend" } else { &action })
    } else {
        Value::Null
    };
    out["limit"] = limits(&bus).unwrap_or_default();
    out["hibernation"] = space(&logind);
    answer(&out)
}

const BATTERY: &str = "org.freedesktop.UPower.Device";

/// The batteries of the computer that can stop charging before being full. UPower does it, and does it again each time that
/// the computer starts.
fn limited(bus: &Bus) -> Vec<Object<'_>> {
    let all: Res<(Vec<dbus::Path<'static>>,)> =
        bus.object("org.freedesktop.UPower", "/org/freedesktop/UPower").call("org.freedesktop.UPower", "EnumerateDevices", ());
    let own = |d: &Object| {
        // 2 is a battery. That of a mouse is not of the computer.
        d.get::<u32>(BATTERY, "Type") == Some(2)
            && d.get::<bool>(BATTERY, "PowerSupply") == Some(true)
            && d.get::<bool>(BATTERY, "ChargeThresholdSupported") == Some(true)
    };
    let all = all.map(|a| a.0).unwrap_or_default();
    all.into_iter().map(|p| bus.object("org.freedesktop.UPower", p)).filter(own).collect()
}

/// None if this computer does not have it.
fn limits(bus: &Bus) -> Option<Value> {
    let all = limited(bus);
    let end = all.first()?.get::<u32>(BATTERY, "ChargeEndThreshold").filter(|e| (1..100).contains(e));
    let on = all.iter().all(|d| d.get::<bool>(BATTERY, "ChargeThresholdEnabled") == Some(true));
    // Without a number, the computer decides it.
    Some(json!({ "on": on, "end": end }))
}

fn limit(on: bool) -> Res<i32> {
    let bus = Bus::system()?;
    let all = limited(&bus);
    if all.is_empty() {
        return Err("la batería de este equipo no admite un límite de carga".into());
    }
    for d in all {
        d.call::<_, ()>(BATTERY, "EnableChargeThreshold", (on,))
            .map_err(|e| if e == DENIED { e } else { "la batería no ha aceptado el cambio".into() })?;
    }
    Ok(0)
}

/// `{on, why…}`, as in the page of energy.
pub(super) fn hibernation() -> Value {
    Bus::system().map(|b| space(&b.object("org.freedesktop.login1", "/org/freedesktop/login1"))).unwrap_or_default()
}

/// `why`: a word that says why it can't be turned on, or why it can't be used now although it is.
fn space(logind: &Object) -> Value {
    let on = hibernation::active();
    let size = hibernation::memory().map_or(0, hibernation::needed);
    let free = copies::free(Path::new("/"));
    let why = match hibernation::place() {
        Err(why) => why,
        Ok(_) if !on && !hibernation::fits(size, free) => "space",
        Ok(_) if on => unsafe_now().unwrap_or(if can(logind) { "" } else { "memory" }),
        Ok(_) => "",
    };
    json!({ "on": on, "after": hibernation::after(), "why": why, "size": size, "free": free, "encrypted": luks::encrypted() })
}

fn can(logind: &Object) -> bool {
    let answer = logind.call::<_, (String,)>("org.freedesktop.login1.Manager", "CanHibernate", ());
    answer.is_ok_and(|a| ["yes", "challenge"].contains(&a.0.as_str()))
}

/// Why the memory of now would not be of use to the system that starts next time.
fn unsafe_now() -> Option<&'static str> {
    if copies::elsewhere().is_some() {
        return Some("copy");
    }
    if !hibernation::same_kernel() {
        return Some(if crate::commands::apps::other_kernel() { "other" } else { "restart" });
    }
    (!hibernation::zram_leaves_room()).then_some("pending")
}

fn hibernate(a: Args) -> Res<i32> {
    go(a.flag("--safe"), a.flag("--check"))
}

/// `safe`: only whether it would be possible to come back. `check`: does nothing, and 1 is that it is not possible.
pub fn go(safe: bool, check: bool) -> Res<i32> {
    let why = match unsafe_now() {
        Some("copy") => "esta es una copia del sistema, o acabas de volver a una: reinicia antes de hibernar",
        Some("pending") => "falta reiniciar el equipo para terminar de activar la hibernación",
        Some("other") => "has arrancado con otro núcleo: para hibernar, reinicia con el de siempre",
        Some(_) => "el núcleo del sistema se ha actualizado: reinicia antes de hibernar",
        None if safe => return Ok(0),
        None if can(&Bus::system()?.object("org.freedesktop.login1", "/org/freedesktop/login1")) => "",
        None => "ahora no se puede hibernar: actívalo en Configuración, Energía, o cierra algún programa",
    };
    if check {
        // The interface asks in order to show its button or not: it is not a failure.
        return Ok(i32::from(!why.is_empty()));
    }
    if !why.is_empty() {
        return Err(why.into());
    }
    // On returning, nobody should see what was open before the password.
    crate::commands::session::lock_now()?;
    let done = std::process::Command::new("systemctl").arg("hibernate").status().map_err(|e| format!("systemctl: {e}"))?;
    if done.success() { Ok(0) } else { Err("no se ha podido hibernar".into()) }
}

/// Refusing would leave the computer on inside a bag: what does not depend on the disk is always done.
fn sleep(service: &str) -> Res<i32> {
    let how = service.trim_start_matches("systemd-");
    if !["suspend-then-hibernate", "hybrid-sleep"].contains(&how) {
        return Err(format!("valor no válido: {service}"));
    }
    let how = match unsafe_now() {
        None => how,
        Some(why) => {
            eprintln!("sin hibernar ({why}): solo se suspende");
            "suspend"
        }
    };
    let program = "/usr/lib/systemd/systemd-sleep";
    let run = |how| {
        let end = std::process::Command::new(program).arg(how).status().map_err(|e| format!("{program}: {e}"))?;
        Ok::<i32, String>(end.code().unwrap_or(1))
    };
    let start = since_boot();
    let end = run(how)?;
    let after = hibernation::after().map(|m| Duration::from_secs(u64::from(m) * 60));
    if end == 0 && how == "suspend-then-hibernate" && after.is_some_and(|a| too_soon(since_boot().saturating_sub(start), a)) {
        eprintln!("el reloj del equipo se ha adelantado: se hiberna ahora");
        return run("hibernate");
    }
    Ok(end)
}

/// The clock that wakes the computer only counts whole seconds, so it may do it up to one before time. If it is quick to wake up,
/// systemd sees that the time has not come, takes it for the user and leaves it on. Having hibernated and come back takes longer
/// than this.
fn too_soon(passed: Duration, after: Duration) -> bool {
    passed + Duration::from_secs(2) >= after && passed <= after + Duration::from_secs(2)
}

/// With the time that it has been suspended.
fn since_boot() -> Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: it only writes in `t`, which lives longer than the call.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

fn idle(a: Args) -> Res<i32> {
    let f = file();
    let _turn = lock("hypridle");
    let old = fs::read_to_string(&f).map_err(|e| fail(&f, e))?;
    let mut new = old.clone();
    for s in STEPS {
        if a.value(s.option).is_some() {
            let seconds = a.number(s.option, 0)?;
            if !(0..=86_400).contains(&seconds) || (1..30).contains(&seconds) {
                return Err("el tiempo va de 30 segundos a 24 horas; 0 es nunca".into());
            }
            new = change(&new, s, seconds);
        }
    }
    if new != old {
        write(&f, new)?;
        // It only reads its file at the start.
        for pid in pids_of("hypridle") {
            signal(pid, libc::SIGTERM);
        }
        if !detach("hypridle", &[]) {
            return Err("falta hypridle: el equipo no se bloqueará ni suspenderá solo".into());
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_wakes_it_too_soon_is_not_the_user() {
        let hour = Duration::from_secs(3600);
        let at = |ms: i64| too_soon(Duration::from_millis((3_600_000 + ms) as u64), hour);
        assert!(at(-616) && at(-1) && at(300));
        // Someone opens the lid halfway, or it hibernated and came back.
        assert!(!at(-60_000) && !at(-3_000) && !at(8_000));
    }

    const DEFAULT: &str = include_str!("../../../../dots/.config/hypr/hypridle.conf");

    fn times(text: &str) -> Vec<i64> {
        STEPS.iter().map(|s| listeners(text).iter().find(|l| is(s, &l.2)).map_or(0, |l| l.3)).collect()
    }

    #[test]
    fn times_change_and_the_rest_stays() {
        assert_eq!(times(DEFAULT), [300, 600, 900]);
        let mut t = change(DEFAULT, &STEPS[2], 0);
        assert_eq!(times(&t), [300, 600, 0]);
        t = change(&t, &STEPS[1], 1200);
        t = change(&t, &STEPS[2], 3600);
        assert_eq!(times(&t), [300, 1200, 3600]);
        assert!(t.starts_with("$lock_cmd") && t.contains("on-resume") && t.contains("inhibit_sleep"));
        assert_eq!(change(&t, &STEPS[2], 3600), t);
    }
}
