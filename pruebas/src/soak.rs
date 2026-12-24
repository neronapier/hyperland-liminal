//! Hours of use in a loop, with the memory written down every few minutes: what grows without end is a leak.
use crate::{
    stage::{Look, Program, Stage, wait},
    windows::{PANELS, desktop},
    *,
};
use std::{
    io::Write,
    time::{Duration, Instant},
};

/// Memory of its own and shared out, only its own, and open files. What has gone to the swap also counts.
fn use_of(pid: u32) -> Option<(u64, u64, usize)> {
    let text = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    let field = |name: &str| text.lines().find(|l| l.starts_with(name))?.split_whitespace().nth(1)?.parse::<u64>().ok();
    let out = field("SwapPss:").unwrap_or(0);
    let files = fs::read_dir(format!("/proc/{pid}/fd")).ok()?.count();
    Some(((field("Pss:")? + out) / 1024, (field("Private_Dirty:")? + out) / 1024, files))
}

fn round(s: &Stage, shell: &Program, settings: &Program, pages: &[&str], turn: usize) {
    for (target, call) in PANELS {
        s.call(shell, &[target, call]);
        wait(500);
        s.call(shell, &[target, call]);
        wait(250);
    }
    for page in pages {
        s.call(settings, &["settings", "open", page]);
        wait(350);
    }
    let small = ["calculadora.qml", "archivos.qml", "visor.qml", "programas.qml", "welcome.qml"];
    if let Ok(mut p) = s.open("ventana", small[turn % small.len()], &[]) {
        wait(2500);
        p.close();
    }
    // Notifications also come and go all day.
    let id = turn.to_string();
    let args = [
        "--session",
        "--type=method_call",
        "--dest=org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications.Notify",
        "string:Prueba",
        "uint32:0",
        "string:",
        "string:Aviso de prueba",
        &format!("string:Vuelta {id}"),
        "array:string:",
        "dict:string:string:",
        "int32:1500",
    ];
    s.output("dbus-send", &args);
}

pub fn run(args: &[&str]) -> Res<bool> {
    let minutes: u64 = args.first().and_then(|m| m.parse().ok()).ok_or("¿cuántos minutos?")?;
    let place = args.get(1).map_or_else(|| left("uso.csv"), PathBuf::from);
    let mut out = fs::File::create(&place).map_err(|e| format!("{}: {e}", place.display()))?;
    let mut note = |line: String| writeln!(out, "{line}").and_then(|()| out.flush()).map_err(|e| e.to_string());
    note("minuto,vueltas,escritorio_pss_mb,escritorio_propia_mb,escritorio_archivos,ajustes_pss_mb,ajustes_propia_mb,ajustes_archivos".into())?;
    let s = Stage::new(Look { family: "ii", colors: "oscuro", language: "es_MX" }, false)?;
    let mut shell = desktop(&s)?;
    let mut settings = s.open("ajustes", "settings.qml", &[])?;
    wait(5000);
    let start = Instant::now();
    let (mut turn, mut next) = (0, Duration::ZERO);
    let pages = ["network", "sound", "displays", "input", "users", "storage", "accessibility", "bar", "interface", "about"];
    while start.elapsed() < Duration::from_secs(minutes * 60) {
        if start.elapsed() >= next {
            let (a, b) = (use_of(shell.pid()), use_of(settings.pid()));
            let (Some(a), Some(b)) = (a, b) else { return Err(format!("se ha cerrado en la vuelta {turn}")) };
            note(format!("{},{turn},{},{},{},{},{},{}", start.elapsed().as_secs() / 60, a.0, a.1, a.2, b.0, b.1, b.2))?;
            next += Duration::from_secs(180);
        }
        if !shell.alive() || !settings.alive() {
            return Err(format!("se ha cerrado en la vuelta {turn}"));
        }
        round(&s, &shell, &settings, &pages, turn);
        turn += 1;
    }
    Ok(true)
}
