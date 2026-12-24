//! `system check`: the first day of a real computer. It looks by itself at almost everything, tries to sleep and come back, asks
//! what only a person can see and leaves a report. Nothing is sent, and nothing is changed.
//!
//! The work is done by a service of the user (`liminal-check`), so it goes on if the window is closed, and stopping it is
//! stopping the service. What is known is in a file from the first moment: if the computer has to be restarted because it did
//! not wake up, which is the most useful thing that this can find, the next start knows what was being tried.
use super::{about, power, report};
use crate::{
    cli::{Command, flag},
    commands::apps,
    util::*,
};
use judge::fill;
use serde_json::{Map, Value, json};
use std::{
    fs,
    os::fd::AsRawFd,
    path::PathBuf,
    process::Stdio,
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod facts;
mod judge;
mod sound;
mod vulkan;

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system check",
        about: "Comprobación del equipo: lo que se sabe hasta ahora, en JSON",
        run: |_| answer(&view(&settled())),
        ..Command::BASE
    },
    Command {
        name: "system check watch",
        about: "Lo mismo, una línea cada vez que cambia algo",
        run: |_| watch(),
        ..Command::BASE
    },
    Command {
        name: "system check start",
        args: "<auto|suspend|hibernate>",
        about: "Comprueba el equipo, o duerme y vuelve; sigue donde se quedó",
        options: &[flag(&["--again"], "desde el principio")],
        run: |a| start(&a.rest[0], a.flag("--again")),
        ..Command::BASE
    },
    Command {
        name: "system check stop",
        about: "Para la comprobación en marcha; lo ya comprobado se conserva",
        run: |_| stop(),
        ..Command::BASE
    },
    Command {
        name: "system check answer",
        args: "<pregunta> <yes|no|skip>",
        about: "Apunta lo que ha visto el usuario: image, speakers, hdr, printing, controller o game",
        run: |a| reply(&a.rest[0], &a.rest[1]),
        ..Command::BASE
    },
    Command {
        name: "system check play",
        about: "Una nota por la izquierda y otra por la derecha",
        needs: &["pw-play", "wpctl"],
        run: |_| sound::play(),
        ..Command::BASE
    },
    Command {
        name: "system check report",
        about: "El resultado en un texto, sin datos privados",
        run: |_| {
            print!("{}", report::clean(&written(&settled()), &report::private()));
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system check save",
        about: "Guarda en Documentos el resultado que llega por la entrada estándar, y dice dónde",
        run: |_| report::store(&tr("Check of this computer")),
        ..Command::BASE
    },
    Command {
        name: "system check notice",
        about: "Al iniciar la sesión, avisa si el equipo se reinició a mitad de una comprobación",
        run: |_| notice(),
        ..Command::BASE
    },
    Command {
        name: "system check work",
        args: "<auto|suspend|hibernate>",
        about: "Uso interno: lo que ejecuta el servicio liminal-check",
        run: |a| work(&a.rest[0]),
        ..Command::BASE
    },
    Command {
        name: "system check vulkan",
        about: "Uso interno: hace trabajar un instante a cada tarjeta gráfica",
        run: |_| vulkan::probe(),
        ..Command::BASE
    },
];

const UNIT: &str = "liminal-check";
/// Seconds asleep before the clock wakes the computer. Going to sleep has to fit in them.
const NAP: u64 = 30;
/// Seconds in which it can still be stopped.
const COUNTDOWN: u64 = 8;
/// The network needs a while, above all Wi-Fi.
const COMING_BACK: Duration = Duration::from_secs(45);

fn file() -> PathBuf {
    state().join("liminal/check.json")
}

fn load() -> Value {
    read_json(&file()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

fn change(how: impl FnOnce(&mut Value)) -> Res<Value> {
    let _turn = lock("check-state");
    let mut v = load();
    how(&mut v);
    write_json(&file(), &v)?;
    // What is being tried can hang the computer, and then this is all that is left.
    for p in [Some(file().as_path()), file().parent()].into_iter().flatten() {
        let _ = fs::File::open(p).and_then(|f| f.sync_all());
    }
    Ok(v)
}

fn clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn boot() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_owned()
}

/// Held by whoever is working: the kernel lets it go however the program ends.
fn turn() -> Option<fs::File> {
    let f = fs::File::create(runtime_file("check-work.lock")).ok()?;
    f.try_lock().is_ok().then_some(f)
}

fn working() -> bool {
    turn().is_none()
}

/// What is known, after writing down how something ended that can no longer say it itself.
fn settled() -> Value {
    let v = load();
    if v["job"].is_null() || working() {
        return v;
    }
    let (now, boot) = (clock(), boot());
    // It is being started.
    if v["job"]["boot"] == boot && v["job"]["phase"] == "start" && now.saturating_sub(v["job"]["since"].as_u64().unwrap_or(0)) < 5
    {
        return v;
    }
    let restarted = v["job"]["boot"] != boot;
    let asleep = restarted && v["job"]["phase"] == "sleeping";
    let proof = if asleep { json!({ "last": facts::last_words() }) } else { Value::Null };
    change(|s| end(s, restarted, &proof)).unwrap_or(v)
}

/// `restarted`: the computer has started again since. While it slept, that is the result: it did not come back.
fn end(s: &mut Value, restarted: bool, proof: &Value) {
    let job = s["job"].take();
    let Some(kind) = job["kind"].as_str() else { return };
    s["cut"] = json!({ "kind": kind, "restarted": restarted, "told": false });
    if restarted && job["phase"] == "sleeping" {
        let round = json!({ "result": "restarted", "before": job["before"], "last": proof["last"] });
        push(&mut s["sleep"][kind], round);
    }
    // It may be what hung the computer: it is written down and not tried again on going on.
    if let Some(step) = job["step"].as_str().filter(|_| restarted && job["phase"] == "looking") {
        s["facts"][step] = json!({ "hung": true });
    }
}

fn push(list: &mut Value, v: Value) {
    if let Some(l) = list.as_array_mut() { l.push(v) } else { *list = json!([v]) }
}

fn known(kind: &str) -> Res {
    if ["auto", "suspend", "hibernate"].contains(&kind) { Ok(()) } else { Err(format!("valor no válido: {kind}")) }
}

fn start(kind: &str, again: bool) -> Res<i32> {
    known(kind)?;
    let old = settled();
    if working() {
        return Err(tr("A check is already under way."));
    }
    if kind != "auto" {
        if let Some(why) = closed(kind) {
            return Err(why);
        }
        if !apps::safe() {
            return Err(tr("Programs or firmware are being installed. Try again when it ends."));
        }
    }
    change(|s| {
        if kind == "auto" && (again || old["ended"].is_u64()) {
            s["facts"] = json!({});
        }
        if kind == "auto" {
            s["ended"] = Value::Null;
        } else {
            s["sleep"][kind] = json!([]);
            s["answers"][kind] = Value::Null;
        }
        s["cut"] = Value::Null;
        s["job"] = json!({ "kind": kind, "phase": "start", "since": clock(), "boot": boot() });
    })?;
    let done = launch(kind);
    if done.is_err() {
        change(|s| s["job"] = Value::Null)?;
    }
    done.map(|()| 0)
}

fn launch(kind: &str) -> Res {
    let me = std::env::current_exe().map_err(|e| format!("liminal: {e}"))?;
    let _ = quiet("systemctl", &["--user", "reset-failed", UNIT]);
    let mut c = std::process::Command::new("systemd-run");
    c.args(["--user", "--collect", "--quiet", &format!("--unit={UNIT}")]);
    if kind != "auto" {
        // To set the clock that wakes the computer. The services of the user can have it without being root.
        c.args(["-p", "AmbientCapabilities=CAP_WAKE_ALARM"]);
    }
    // Not all sessions give them to their services.
    for name in ["PATH", "LANG", "WAYLAND_DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "LIMINAL_CHECK_FACTS"] {
        if std::env::var_os(name).is_some() {
            c.arg(format!("--setenv={name}"));
        }
    }
    c.arg(me).args(["system", "check", "work", kind]);
    let done = run_for(Duration::from_secs(15), c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()))?;
    if done.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&done.stderr).trim().to_owned()) }
}

fn stop() -> Res<i32> {
    quiet("systemctl", &["--user", "stop", UNIT]);
    change(|s| {
        if s["job"].is_object() {
            end(s, false, &Value::Null);
        }
    })?;
    Ok(0)
}

fn reply(question: &str, said: &str) -> Res<i32> {
    if !judge::QUESTIONS.contains(&question) || !["yes", "no", "skip"].contains(&said) {
        return Err(format!("valor no válido: {question} {said}"));
    }
    change(|s| s["answers"][question] = said.into())?;
    Ok(0)
}

fn work(kind: &str) -> Res<i32> {
    known(kind)?;
    let _turn = turn().ok_or_else(|| tr("A check is already under way."))?;
    if kind == "auto" {
        automatic()?;
    } else {
        let times = if kind == "suspend" { 2 } else { 1 };
        for round in 1..=times {
            if !nap(kind, round, times)? {
                break;
            }
        }
    }
    change(|s| {
        s["job"] = Value::Null;
        if kind == "auto" {
            s["ended"] = clock().into();
        }
    })?;
    Ok(0)
}

fn automatic() -> Res {
    let machine = facts::invented("virtual").unwrap_or_else(|| facts::is_virtual().into());
    let mut now = change(|s| {
        s["facts"]["live"] = facts::invented("live").unwrap_or_else(|| facts::live().into());
        s["facts"]["virtual"] = machine;
        s["job"]["phase"] = "looking".into();
    })?;
    for step in facts::STEPS {
        if now["facts"].get(step).is_some() {
            continue;
        }
        change(|s| s["job"]["step"] = step.into())?;
        let found = facts::gather(step);
        now = change(|s| s["facts"][step] = found)?;
    }
    Ok(())
}

/// How long the computer has been asleep since it was turned on.
fn asleep() -> Duration {
    let read = |which| {
        // SAFETY: `t` is written by the call.
        let t = unsafe {
            let mut t: libc::timespec = std::mem::zeroed();
            libc::clock_gettime(which, &mut t);
            t
        };
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    };
    read(libc::CLOCK_BOOTTIME).saturating_sub(read(libc::CLOCK_MONOTONIC))
}

/// Wakes the computer when the time comes, while it is open. None if this computer cannot: then somebody presses a key.
fn alarm(seconds: u64) -> Option<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: the descriptor is new, and the time is a local variable.
    unsafe {
        let fd = libc::timerfd_create(libc::CLOCK_BOOTTIME_ALARM, libc::TFD_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let fd = std::os::fd::OwnedFd::from_raw_fd(fd);
        let mut when: libc::itimerspec = std::mem::zeroed();
        when.it_value.tv_sec = seconds as libc::time_t;
        (libc::timerfd_settime(fd.as_raw_fd(), 0, &when, std::ptr::null_mut()) == 0).then_some(fd)
    }
}

/// Sleeps once and writes down how it came back. False if it is not worth trying again.
fn nap(kind: &str, round: u64, times: u64) -> Res<bool> {
    let phase = |name: &str, more: Value| {
        change(|s| {
            let job = &mut s["job"];
            job["phase"] = name.into();
            job["round"] = round.into();
            job["rounds"] = times.into();
            for (k, v) in more.as_object().into_iter().flatten() {
                job[k] = v.clone();
            }
        })
    };
    phase("countdown", json!({ "until": clock() + COUNTDOWN }))?;
    let mut before = facts::moment();
    before["cards"] = facts::drawing();
    let from = asleep();
    let counted = Instant::now();
    while clock() < load()["job"]["until"].as_u64().unwrap_or(0) && counted.elapsed().as_secs() < COUNTDOWN {
        sleep(Duration::from_millis(200));
    }
    let since = clock();
    phase("sleeping", json!({ "before": before, "since": since }))?;
    // If it does not come back, this has to be in the disk, and also what the kernel had said until now.
    let mut c = std::process::Command::new("journalctl");
    let _ = run_for(Duration::from_secs(5), c.arg("--sync").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()));
    // SAFETY: it takes nothing and always works.
    unsafe { libc::sync() };
    // With the memory in the disk the computer is off, and that clock does not turn it on.
    let clock_set = if kind == "suspend" { alarm(NAP) } else { None };
    let mut result = json!({ "before": before });
    let asked = if kind == "suspend" { order(&["suspend"]) } else { power::go(false, false).map(|_| ()) };
    let slept = asked.and_then(|()| wait(from));
    drop(clock_set);
    match slept {
        Err(e) => {
            result["result"] = "failed".into();
            result["error"] = e.into();
        }
        Ok(slept) => {
            phase("checking", json!({}))?;
            result["result"] = "back".into();
            result["slept"] = slept.as_secs().into();
            result["alone"] = (kind != "suspend" || slept.as_secs() < NAP + 20).into();
            result["after"] = again(&before);
        }
    }
    result["errors"] = facts::invented("errors").unwrap_or_else(|| facts::kernel(Some(since)));
    let back = result["result"] == "back";
    change(|s| {
        push(&mut s["sleep"][kind], result);
        // From here on, a restart has nothing to do with having slept.
        s["job"]["phase"] = "rest".into();
    })?;
    Ok(back)
}

fn order(what: &[&str]) -> Res {
    let mut c = std::process::Command::new("systemctl");
    let done = run_for(Duration::from_secs(30), c.args(what).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()))?;
    if done.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&done.stderr).trim().to_owned()) }
}

/// Until it has slept and come back. The order only asks for it: it takes a few seconds, or it never happens.
fn wait(from: Duration) -> Res<Duration> {
    let asked = Instant::now();
    loop {
        let slept = asleep().saturating_sub(from);
        if slept >= Duration::from_secs(3) {
            return Ok(slept);
        }
        if asked.elapsed() > Duration::from_secs(60) {
            return Err(tr("One minute after asking for it, the computer had not slept."));
        }
        sleep(Duration::from_millis(250));
    }
}

/// How everything is once it is as it was, or when it has had enough time.
fn again(before: &Value) -> Value {
    let end = Instant::now() + COMING_BACK;
    sleep(Duration::from_secs(4));
    let cards = facts::drawing();
    loop {
        let mut now = facts::moment();
        now["cards"] = cards.clone();
        let whole = |k: &str| now[k].as_u64() >= before[k].as_u64();
        let screens = items(&before["screens"]).all(|s| items(&now["screens"]).any(|t| s == t));
        if (["wired", "wifi", "outputs", "inputs", "bluetooth"].into_iter().all(whole) && screens) || Instant::now() > end {
            if let Some(Value::Object(other)) = facts::invented("after") {
                other.into_iter().for_each(|(k, v)| now[k] = v);
            }
            return now;
        }
        sleep(Duration::from_secs(1));
    }
}

/// Why it cannot be tried here.
fn closed(kind: &str) -> Option<String> {
    if facts::live() {
        return Some(tr("From the USB stick it cannot be checked: do it once the system is installed."));
    }
    if kind != "hibernate" {
        return None;
    }
    let h = power::hibernation();
    match (h["on"] == true, h["why"].as_str()) {
        (true, Some("")) => None,
        (true, Some("memory")) => Some(tr("There is not enough space for what is open. Close some program and try again.")),
        (true, _) => Some(tr("It is turned on, but the computer has to be restarted before using it.")),
        _ => Some(tr("It is turned off. If you are going to use it, turn it on in Power and come back.")),
    }
}

/// What the interface shows.
fn view(s: &Value) -> Value {
    let results = judge::judge(&s["facts"]);
    let slept: Vec<Value> =
        ["suspend", "hibernate"].iter().filter_map(|k| judge::slept(k, &s["sleep"][*k], &s["answers"][*k])).collect();
    let mut job = s["job"].clone();
    if let Some(j) = job.as_object_mut() {
        let done = facts::STEPS.iter().filter(|f| s["facts"].get(**f).is_some()).count();
        j.remove("before");
        j.insert("done".into(), done.into());
        j.insert("of".into(), facts::STEPS.len().into());
        let step = j.get("step").and_then(Value::as_str).map(judge::name).unwrap_or_default();
        j.insert("name".into(), step.into());
    }
    let why: Map<String, Value> = ["suspend", "hibernate"].iter().map(|k| ((*k).to_owned(), json!(closed(k)))).collect();
    json!({
        "live": facts::live(),
        "begun": !results.is_empty(),
        "ended": s["ended"].is_u64(),
        "job": job,
        "cut": s["cut"],
        "results": results,
        "slept": slept,
        "closed": why,
        "questions": judge::questions(&s["facts"], &s["sleep"], &s["answers"]),
    })
}

fn watch() -> Res<i32> {
    let mut last = None;
    loop {
        let now = settled();
        if last.as_ref() != Some(&now) {
            println!("{}", view(&now));
            last = Some(now);
        }
        // Nobody is reading any more.
        let mut out = libc::pollfd { fd: std::io::stdout().as_raw_fd(), events: 0, revents: 0 };
        // SAFETY: a single valid entry.
        if unsafe { libc::poll(&mut out, 1, 300) } > 0 {
            return Ok(0);
        }
    }
}

/// The whole result, for whoever helps. It still has to go through `report::clean`.
fn written(s: &Value) -> String {
    text(&view(s), &about::summary(), &now("%Y-%m-%d"))
}

fn text(v: &Value, computer: &str, day: &str) -> String {
    let all: Vec<&Value> = items(&v["slept"]).chain(items(&v["results"])).collect();
    let mut out = format!("# {} ({day})\n", tr("Check of this computer"));
    if v["live"] == true {
        out += &format!("{}\n", tr("Done from the USB stick, without installing."));
    }
    if v["ended"] != true {
        out += &format!("{}\n", tr("The automatic check was not finished."));
    }
    out += &format!("\n## {}\n{}\n", tr("Computer"), computer.trim_end());
    let mut part = |title: String, lines: Vec<String>| {
        if !lines.is_empty() {
            out += &format!("\n## {title}\n{}\n", lines.join("\n"));
        }
    };
    for (state, title) in [
        ("bad", tr("It does not work")),
        ("warn", tr("To look at")),
        ("good", tr("It works")),
        ("none", tr("It is not there, or it could not be checked")),
    ] {
        let one = |i: &&Value| {
            let lines = items(&i["lines"]).filter_map(Value::as_str).map(|l| format!("\n    {l}")).collect::<String>();
            format!("- {}: {}{lines}", i["title"].as_str().unwrap_or_default(), i["text"].as_str().unwrap_or_default())
        };
        part(title, all.iter().filter(|i| i["state"] == state).map(one).collect());
    }
    // That it has not slept is already in what is left.
    let asked = |q: &&Value| q["open"] == true || (q["id"] != "suspend" && q["id"] != "hibernate");
    let said = |q: &Value| {
        let answer = match q["answer"].as_str() {
            Some("yes") => tr("Yes"),
            Some("no") => tr("No"),
            Some(_) => tr("Could not be tried"),
            None => tr("Not answered"),
        };
        let why = if q["open"] == true { String::new() } else { format!(" ({})", q["text"].as_str().unwrap_or_default()) };
        format!("- {} {answer}{why}", q["title"].as_str().unwrap_or_default())
    };
    part(tr("What the person has seen"), items(&v["questions"]).filter(asked).map(said).collect());
    let left: Vec<String> = ["suspend", "hibernate"]
        .iter()
        .filter(|k| !items(&v["slept"]).any(|i| i["id"] == **k))
        .map(|k| {
            format!("- {}: {}", judge::name(k), v["closed"][*k].as_str().map_or_else(|| tr("Not tried yet."), str::to_owned))
        })
        .collect();
    part(tr("Still to be tried"), left);
    out
}

fn notice() -> Res<i32> {
    let s = settled();
    let cut = &s["cut"];
    if cut["restarted"] != true || cut["told"] == true {
        return Ok(0);
    }
    // Before showing it: the answer may take an hour.
    change(|s| s["cut"]["told"] = true.into())?;
    let kind = cut["kind"].as_str().unwrap_or_default();
    let (title, body) = if kind == "auto" {
        (
            tr("The check was left halfway"),
            tr("The computer was restarted while it was being checked. It can go on where it was."),
        )
    } else {
        (
            fill(tr("The check was left halfway: %1"), &[&judge::name(kind)]),
            tr("The computer was restarted while it was being checked. It is written down in the report."),
        )
    };
    let mut c = std::process::Command::new("notify-send");
    c.args(["-i", "umbra", "-a", &tr("Settings"), &format!("--action=open={}", tr("Open")), "--", &title, &body]);
    let said = run_for(Duration::from_secs(86_400), c.stdout(Stdio::piped()).stdin(Stdio::null()))?;
    if String::from_utf8_lossy(&said.stdout).trim() != "open" {
        return Ok(0);
    }
    super::super::launch::window("settings.qml", "settings", "LIMINAL_SETTINGS_PAGE", "check")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_while_asleep_is_the_result() {
        let job = |phase: &str| json!({"job": {"kind": "suspend", "phase": phase, "before": judge::tests::moment()}, "sleep": {"suspend": []}});
        let mut s = job("sleeping");
        end(&mut s, true, &json!({"last": ["PM: suspend entry (deep)"]}));
        assert!(s["job"].is_null() && s["cut"]["restarted"] == true);
        let result = judge::slept("suspend", &s["sleep"]["suspend"], &Value::Null).unwrap();
        assert_eq!((&result["state"], &result["lines"][0]), (&json!("bad"), &json!("PM: suspend entry (deep)")));
        // Turned off on purpose before sleeping, or stopped: nothing is known.
        for (phase, restarted) in [("countdown", true), ("rest", true), ("sleeping", false)] {
            let mut s = job(phase);
            end(&mut s, restarted, &Value::Null);
            assert_eq!(s["sleep"]["suspend"], json!([]), "{phase}");
            assert_eq!(s["cut"]["kind"], "suspend");
        }
    }

    #[test]
    fn what_hangs_the_computer_is_written_down() {
        let mut s = json!({"job": {"kind": "auto", "phase": "looking", "step": "graphics"}, "facts": {"live": false}});
        let mut stopped = s.clone();
        end(&mut s, true, &Value::Null);
        let v = judge::judge(&s["facts"]);
        assert_eq!((v.len(), &v[0]["id"], &v[0]["state"]), (1, &json!("graphics"), &json!("bad")));
        // Stopped by hand: it is tried again.
        end(&mut stopped, false, &Value::Null);
        assert_eq!(judge::judge(&stopped["facts"]).len(), 0);
    }

    /// Everything that a log can say of somebody goes through the same door as the report of errors.
    #[test]
    fn the_report_says_nothing_private() {
        let mut f = judge::tests::two_cards();
        f["kernel"] = json!({"readable": true, "machine": 0, "others": [], "serious": [
            "wlan0: I/O error with 3c:84:6a:11:22:33 (SSID='Casa Gonzales 5G')",
            "nvme nvme0: I/O timeout, subnqn nqn.2014.08.org.nvmexpress:144d144dS6FICT0W123456Z Samsung",
            "Buffer I/O error on /dev/disk/by-id/ata-Disco_de_prueba_FICT0002-part1 (wwn-0x5002538fa1b2c3d4)",
            "usb 1-2: Product: Auriculares de Alberto SerialNumber: AB12CD34EF",
            "BTRFS error (device dm-0): /home/gonzales/Documentos/divorcio.odt eui.0025388b01b2c3d4",
        ]});
        f["services"] = json!(["home-gonzales-Fotos.mount", "run-media-gonzales-VACACIONES.mount"]);
        f["camera"] = json!([{"name": "Cámara de Alberto", "ok": true}]);
        let v = json!({"live": false, "ended": true, "results": judge::judge(&f), "slept": [], "questions": judge::questions(&f, &Value::Null, &json!({"image": "yes"}))});
        let known: report::Private =
            ["gonzales", "Alberto", "Casa Gonzales 5G"].iter().map(|w| ((*w).to_owned(), "[x]")).collect();
        let t = report::clean(&text(&v, "Equipo: X\n", "2026-12-24"), &known);
        for bad in [
            "gonzales",
            "alberto",
            "3c:84",
            "s6fict",
            "fict0002",
            "5002538",
            "ab12cd",
            "divorcio",
            "0025388",
            "vacaciones",
            "fotos",
        ] {
            assert!(!t.to_lowercase().contains(bad), "{bad}\n{t}");
        }
        for good in ["RTX 5090", "DP-1", "nvme0", "BTRFS error (device dm-0)", "2026-12-24"] {
            assert!(t.contains(good), "{good}\n{t}");
        }
    }
}
