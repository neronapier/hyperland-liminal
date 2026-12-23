//! Alarms, countdowns and calendar reminders. A systemd timer of the user wakes `alarm ring` at the
//! next one, so they sound even if the interface is closed or restarting, and nothing runs meanwhile.
use super::calendar;
use crate::{
    cli::{Args, Command, opt},
    util::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Child, Stdio},
    time::{Duration, Instant},
};

const LABEL: crate::cli::Opt = opt(&["--label"], "<texto>", "nombre que se muestra al sonar");
const DAYS: crate::cli::Opt = opt(&["--days"], "<días>", "días que se repite, de 1 (lunes) a 7: 1,2,3; vacío, una sola vez");

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system alarm",
        about: "Alarmas y temporizadores, en JSON",
        run: |_| answer(&list(&load(), epoch())),
        ..Command::BASE
    },
    Command {
        name: "system alarm add",
        args: "<hora>",
        about: "Crea una alarma: 07:30",
        options: &[LABEL, DAYS],
        run: |a| {
            edit(|s, now| {
                let mut new = json!({"id": id("a"), "label": "", "days": [], "enabled": true, "since": now});
                fill(&mut new, &a, Some(&a.rest[0]))?;
                push(s, "alarms", new);
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm edit",
        args: "<id> <hora>",
        about: "Cambia una alarma y la activa",
        options: &[LABEL, DAYS],
        run: |a| {
            edit(|s, now| {
                let alarm = find(s, "alarms", &a.rest[0])?;
                fill(alarm, &a, Some(&a.rest[1]))?;
                (alarm["enabled"], alarm["since"], alarm["snoozed"]) = (json!(true), json!(now), Value::Null);
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm set",
        args: "<id> <on|off>",
        about: "Activa o desactiva una alarma",
        run: |a| {
            let on = on_off(&a.rest[1])?;
            edit(|s, now| {
                let alarm = find(s, "alarms", &a.rest[0])?;
                (alarm["enabled"], alarm["since"], alarm["snoozed"]) = (json!(on), json!(now), Value::Null);
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm remove",
        args: "<id>",
        about: "Borra una alarma o un temporizador",
        run: |a| {
            edit(|s, _| {
                for list in ["alarms", "timers", "ringing"] {
                    drop_id(s, list, &a.rest[0]);
                }
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm timer",
        args: "<segundos>",
        about: "Pone un temporizador",
        options: &[LABEL],
        run: |a| {
            let length = a.rest[0].parse::<i64>().ok().filter(|s| (1..=360_000).contains(s));
            let length = length.ok_or("un temporizador dura entre 1 segundo y 100 horas")?;
            edit(|s, now| {
                let label = a.value("--label").unwrap_or_default().trim();
                push(s, "timers", json!({"id": id("t"), "label": label, "length": length, "end": now + length}));
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm pause",
        args: "<id>",
        about: "Detiene un temporizador o lo reanuda",
        run: |a| {
            edit(|s, now| {
                let timer = find(s, "timers", &a.rest[0])?;
                (timer["end"], timer["left"]) = match (timer["end"].as_i64(), timer["left"].as_i64()) {
                    (Some(end), _) => (Value::Null, json!((end - now).max(1))),
                    (_, left) => (json!(now + left.unwrap_or(1)), Value::Null),
                };
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm stop",
        args: "<id>",
        about: "Calla lo que está sonando",
        run: |a| {
            edit(|s, _| {
                drop_id(s, "ringing", &a.rest[0]);
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm snooze",
        args: "<id>",
        about: "Calla lo que está sonando y lo repite a los 10 minutos",
        run: |a| {
            edit(|s, now| {
                snooze(s, &a.rest[0], now);
                Ok(())
            })
        },
        ..Command::BASE
    },
    Command {
        name: "system alarm ring",
        about: "Hace sonar lo que toca ahora; lo llama systemd",
        run: |_| ring(),
        ..Command::BASE
    },
];

const SNOOZE: i64 = 10 * 60;
/// Nobody is there: it stops by itself.
const LONGEST: i64 = 10 * 60;
/// Later than this (the computer was off), it is only announced.
const LATE: i64 = 5 * 60;
const UNIT: &str = "liminal-alarms";

fn file() -> PathBuf {
    state().join("liminal/alarms.json")
}

fn load() -> Value {
    let mut s = read_json(&file()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    for list in ["alarms", "timers", "ringing"] {
        if !s[list].is_array() {
            s[list] = json!([]);
        }
    }
    s
}

fn id(kind: &str) -> String {
    format!("{kind}{:x}{:x}", epoch(), random(0x1_0000))
}

fn push(s: &mut Value, list: &str, new: Value) {
    if let Some(all) = s[list].as_array_mut() {
        all.push(new);
    }
}

fn drop_id(s: &mut Value, list: &str, id: &str) {
    if let Some(all) = s[list].as_array_mut() {
        all.retain(|x| x["id"] != id);
    }
}

fn find<'a>(s: &'a mut Value, list: &str, id: &str) -> Res<&'a mut Value> {
    let all = s[list].as_array_mut().into_iter().flatten();
    all.into_iter().find(|x| x["id"] == id).ok_or_else(|| "eso ya no existe".to_owned())
}

fn fill(alarm: &mut Value, a: &Args, time: Option<&str>) -> Res {
    if let Some(t) = time {
        let m = clock(t)?;
        alarm["time"] = json!(format!("{:02}:{:02}", m / 60, m % 60));
    }
    if let Some(l) = a.value("--label") {
        alarm["label"] = json!(l.trim());
    }
    if let Some(list) = a.value("--days") {
        let mut days = vec![];
        for d in list.split(',').filter(|d| !d.is_empty()) {
            days.push(d.parse::<i64>().ok().filter(|d| (1..=7).contains(d)).ok_or_else(|| format!("día no válido: {d}"))?);
        }
        days.sort_unstable();
        days.dedup();
        alarm["days"] = json!(days);
    }
    Ok(())
}

/// Changes the file while no one else does, and leaves the systemd timer in agreement.
fn edit(change: impl FnOnce(&mut Value, i64) -> Res) -> Res<i32> {
    {
        let _turn = lock("alarms");
        let mut s = load();
        change(&mut s, epoch())?;
        write_json(&file(), &s)?;
    }
    schedule()?;
    Ok(0)
}

/// Next moment of an alarm after another, or None if it is off.
fn next(alarm: &Value, after: i64) -> Option<i64> {
    if let Some(at) = alarm["snoozed"].as_i64() {
        return Some(at);
    }
    if alarm["enabled"] != true {
        return None;
    }
    let after = after.max(alarm["since"].as_i64().unwrap_or(0));
    let minute = clock(alarm["time"].as_str()?).ok()?;
    let days: Vec<i64> = items(&alarm["days"]).filter_map(Value::as_i64).collect();
    let today = Wall::at(after).day();
    let fits = |d: &i64| days.is_empty() || days.contains(&weekday(*d));
    // One more week: today may have passed already.
    (today..=today + 7).filter(fits).map(|d| Wall::new(d, minute).epoch()).find(|at| *at > after)
}

/// With what the interface shows: when each one will sound.
fn list(s: &Value, now: i64) -> Value {
    let mut s = s.clone();
    for alarm in s["alarms"].as_array_mut().into_iter().flatten() {
        alarm["next"] = json!(next(alarm, now));
    }
    s
}

/// Moves to `ringing` what is due, and returns what was missed.
fn collect(s: &mut Value, now: i64) -> Vec<Value> {
    let checked = s["checked"].as_i64().unwrap_or(now - LATE);
    // The clock was days ahead and has been put right: what was noted then is worth nothing.
    let back = checked > now + LATE;
    let last = if back { now - LATE } else { checked.min(now) };
    let mut due = vec![];
    for alarm in s["alarms"].as_array_mut().into_iter().flatten() {
        if alarm["since"].as_i64().is_some_and(|since| since > now + LATE) {
            alarm["since"] = json!(now);
        }
        let Some(at) = next(alarm, last).filter(|at| *at <= now) else { continue };
        due.push(json!({"id": alarm["id"], "kind": "alarm", "label": alarm["label"], "at": at, "since": now}));
        alarm["snoozed"] = Value::Null;
        if items(&alarm["days"]).next().is_none() {
            alarm["enabled"] = json!(false);
        }
    }
    for timer in items(&s["timers"]) {
        if let Some(at) = timer["end"].as_i64().filter(|end| *end <= now) {
            due.push(json!({"id": timer["id"], "kind": "timer", "label": timer["label"], "length": timer["length"], "at": at, "since": now}));
        }
    }
    if let Some(all) = s["timers"].as_array_mut() {
        all.retain(|t| t["end"].as_i64().is_none_or(|end| end > now));
    }
    // Not at every turn: the interface reads the file each time it changes.
    if back || !due.is_empty() || now - last >= 60 {
        s["checked"] = json!(now);
    }
    let (ringing, missed): (Vec<_>, Vec<_>) = due.into_iter().partition(|d| now - d["at"].as_i64().unwrap_or(0) <= LATE);
    for r in ringing {
        let same = r["id"].as_str().unwrap_or_default().to_owned();
        drop_id(s, "ringing", &same);
        push(s, "ringing", r);
    }
    missed
}

fn snooze(s: &mut Value, id: &str, now: i64) {
    let Some(r) = items(&s["ringing"]).find(|r| r["id"] == id).cloned() else { return };
    drop_id(s, "ringing", id);
    match find(s, "alarms", id) {
        Ok(alarm) => alarm["snoozed"] = json!(now + SNOOZE),
        Err(_) => push(s, "timers", json!({"id": id, "label": r["label"], "length": SNOOZE, "end": now + SNOOZE})),
    }
}

/// Leaves the systemd timer waiting for everything that comes next. The calendar calls it too.
pub fn schedule() -> Res {
    let _turn = lock("alarms-timer");
    let (s, now) = (load(), epoch());
    let mut when: Vec<String> = items(&s["alarms"]).filter_map(|a| next(a, now)).map(moment).collect();
    when.extend(items(&s["timers"]).filter_map(|t| t["end"].as_i64()).map(moment));
    when.extend(calendar::reminders(now, now + 400 * 86_400).into_iter().map(|r| moment(r.at)));
    when.sort();
    when.dedup();
    // The rest are written when these pass.
    when.truncate(40);
    let dir = config().join("systemd/user");
    let timer = dir.join(format!("{UNIT}.timer"));
    let unit = format!("{UNIT}.timer");
    if when.is_empty() {
        if timer.exists() {
            quiet("systemctl", &["--user", "disable", "--now", &unit]);
            fs::remove_file(&timer).map_err(|e| fail(&timer, e))?;
        }
        return Ok(());
    }
    let header = "# Lo escribe «liminal system alarm»; se sustituye con cada cambio\n[Unit]\nDescription=Alarmas, temporizadores y avisos del calendario\n\n";
    let service = format!("{header}[Service]\nExecStart=liminal system alarm ring\n");
    // An alarm is at the hour of the clock of the wall: if this changes, the moments are others.
    // Persistent: what was due while the session was closed is announced at the next login.
    let lines: String = when.iter().map(|w| format!("OnCalendar={w}\n")).collect();
    let text = format!(
        "{header}[Timer]\n{lines}OnClockChange=true\nOnTimezoneChange=true\nAccuracySec=200ms\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
    );
    let same = |p: &PathBuf, t: &str| fs::read_to_string(p).is_ok_and(|old| old == t);
    let service_file = dir.join(format!("{UNIT}.service"));
    if same(&timer, &text) && same(&service_file, &service) && quiet("systemctl", &["--user", "is-active", &unit]) {
        return Ok(());
    }
    write(&service_file, service)?;
    write(&timer, text)?;
    let ready = quiet("systemctl", &["--user", "daemon-reload"])
        && quiet("systemctl", &["--user", "enable", &unit])
        && quiet("systemctl", &["--user", "restart", &unit]);
    if ready { Ok(()) } else { Err("systemd no ha aceptado la alarma: no sonará".into()) }
}

/// In UTC, so that a change of zone or season does not move a countdown. What follows the wall
/// clock is calculated again when the zone changes, because the interface asks for it.
fn moment(at: i64) -> String {
    let (y, m, d) = civil(at.div_euclid(86_400));
    let s = at.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", s / 3600, s / 60 % 60, s % 60)
}

/// What is on the screen for something that is ringing.
struct Notice {
    id: String,
    /// The service that shows it: if it changes, the interface restarted and the notice is gone.
    owner: String,
    child: Child,
    /// When it went away without choosing anything.
    closed: Option<Instant>,
}

const SETTLE: Duration = Duration::from_millis(900);

const NOTIFIER: &str = "org.freedesktop.Notifications";

fn ring() -> Res<i32> {
    // A single one: while it works it also attends what falls due.
    let alone = fs::File::create(runtime_file("alarm-ring.lock")).map_err(|e| format!("no se puede sonar: {e}"))?;
    if alone.try_lock().is_err() {
        return Ok(0);
    }
    let bus = Bus::session().ok();
    let owner = || bus.as_ref().and_then(|b| b.owner(NOTIFIER));
    let (mut notices, mut sound): (Vec<Notice>, Option<Child>) = (vec![], None);
    let mut told = load()["checked"].as_i64().unwrap_or(epoch());
    loop {
        let now = epoch();
        let (ringing, missed) = {
            let _turn = lock("alarms");
            let mut s = load();
            let before = s.clone();
            let missed = collect(&mut s, now);
            for n in &mut notices {
                match read_choice(&mut n.child).as_deref() {
                    Some("snooze") => snooze(&mut s, &n.id, now),
                    Some("stop") => drop_id(&mut s, "ringing", &n.id),
                    Some(_) => n.closed = Some(Instant::now()),
                    None => {}
                }
                // An interface that goes away closes its notices too: it is the user if a moment later it is still there.
                if n.closed.is_some_and(|c| c.elapsed() > SETTLE) && owner().as_ref() == Some(&n.owner) {
                    drop_id(&mut s, "ringing", &n.id);
                }
            }
            if let Some(all) = s["ringing"].as_array_mut() {
                all.retain(|r| now - r["since"].as_i64().unwrap_or(0) < LONGEST);
            }
            if s != before {
                write_json(&file(), &s)?;
            }
            (s["ringing"].as_array().cloned().unwrap_or_default(), missed)
        };
        for r in calendar::reminders(told, now) {
            notify(&tr("Calendar"), &r.title, &r.when);
            play_once("message-new-instant");
        }
        told = now;
        for m in &missed {
            let (title, body) = words(m);
            let at = Wall::at(m["at"].as_i64().unwrap_or(now));
            let late = tr("Missed at %1").replace("%1", &at.to_string()[11..]);
            notify(&tr("Clock"), &title, &[body, late].iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join("\n"));
        }
        let here = owner();
        notices.retain_mut(|n| {
            let keep = here.as_ref() == Some(&n.owner) && ringing.iter().any(|r| r["id"] == n.id.as_str());
            let keep = keep && (n.closed.is_some() || n.child.try_wait().is_ok_and(|s| s.is_none()));
            if !keep {
                // SIGINT makes notify-send take its notice away.
                signal(n.child.id() as i32, libc::SIGINT);
                std::thread::sleep(Duration::from_millis(100));
                let _ = n.child.kill();
                let _ = n.child.wait();
            }
            keep
        });
        if ringing.is_empty() {
            stop(&mut sound);
            schedule()?;
            // Something may have fallen due while systemd believed that this was still busy.
            let s = load();
            let more = |a: &Value| next(a, now).is_some_and(|at| at <= epoch());
            if items(&s["alarms"]).any(more) || items(&s["timers"]).any(|t| t["end"].as_i64().is_some_and(|e| e <= epoch())) {
                continue;
            }
            return Ok(0);
        }
        if sound.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None))) {
            sound = sound_file("alarm-clock-elapsed").and_then(|f| player(&f));
        }
        for r in &ringing {
            let id = r["id"].as_str().unwrap_or_default().to_owned();
            if let Some(owner) = here.clone().filter(|_| !notices.iter().any(|n| n.id == id))
                && let Some(child) = show(r)
            {
                notices.push(Notice { id, owner, child, closed: None });
            }
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

fn words(r: &Value) -> (String, String) {
    let label = r["label"].as_str().unwrap_or_default().to_owned();
    let what = if r["kind"] == "timer" { tr("Timer finished") } else { tr("Alarm") };
    if label.is_empty() { (what, String::new()) } else { (label, what) }
}

fn show(r: &Value) -> Option<Child> {
    let (title, body) = words(r);
    let (stop, snooze) = (format!("stop={}", tr("Stop")), format!("snooze={}", tr("Snooze 10 min")));
    std::process::Command::new("notify-send")
        .args(["--wait", "-u", "critical", "-t", "0", "-i", "alarm-symbolic", "-a", &tr("Clock")])
        .args(["-A", &stop, "-A", &snooze, "--", &title, &body])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// The button pressed, empty if the notice was closed, or None while it is on the screen.
fn read_choice(child: &mut Child) -> Option<String> {
    use std::io::Read;
    // A failure means that the notice could not be shown, not that somebody closed it.
    child.try_wait().ok()?.filter(std::process::ExitStatus::success)?;
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    Some(text.trim().to_owned())
}

fn sound_file(name: &str) -> Option<PathBuf> {
    let theme = Some(setting_str("sounds.theme")).filter(|t| !t.is_empty() && !t.contains('/'));
    let themes = theme.iter().map(String::as_str).chain(["freedesktop", "ocean"]);
    let files = themes.flat_map(|t| ["oga", "ogg"].map(|e| PathBuf::from(format!("/usr/share/sounds/{t}/stereo/{name}.{e}"))));
    files.into_iter().find(|f| f.is_file())
}

fn player(file: &std::path::Path) -> Option<Child> {
    let mut c = std::process::Command::new("pw-play");
    c.args(["--media-role", "Notification"]).arg(file);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
}

fn play_once(name: &str) {
    if let Some(f) = sound_file(name) {
        detach("pw-play", &["--media-role", "Notification", &f.to_string_lossy()]);
    }
}

fn stop(sound: &mut Option<Child>) {
    if let Some(mut c) = sound.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        Wall::parse(text).unwrap().epoch()
    }

    #[test]
    fn next_time_of_an_alarm() {
        // Thursday.
        let now = at("2026-12-24T08:00");
        let alarm = |days: &[i64], time: &str| json!({"time": time, "days": days, "enabled": true});
        assert_eq!(next(&alarm(&[], "07:30"), now), Some(at("2026-12-25T07:30")));
        assert_eq!(next(&alarm(&[], "08:01"), now), Some(at("2026-12-24T08:01")));
        assert_eq!(next(&alarm(&[4], "08:00"), now), Some(at("2026-12-31T08:00")));
        assert_eq!(next(&alarm(&[1, 2], "06:00"), now), Some(at("2026-12-28T06:00")));
        let mut off = alarm(&[], "09:00");
        off["enabled"] = json!(false);
        assert_eq!(next(&off, now), None);
        off["snoozed"] = json!(now + 5);
        assert_eq!(next(&off, now), Some(now + 5));
    }

    #[test]
    fn due_missed_and_repeated() {
        let now = at("2026-12-24T08:00");
        let mut s = json!({
            "checked": now - 7200,
            "ringing": [],
            "alarms": [
                {"id": "once", "label": "", "time": "07:59", "days": [], "enabled": true, "since": now - 7200},
                {"id": "daily", "label": "", "time": "06:30", "days": [1, 2, 3, 4, 5, 6, 7], "enabled": true},
                {"id": "new", "label": "", "time": "07:58", "days": [], "enabled": true, "since": now - 10},
            ],
            "timers": [{"id": "t", "label": "té", "length": 60, "end": now}, {"id": "p", "left": 9}],
        });
        let missed = collect(&mut s, now);
        assert_eq!(missed.iter().map(|m| &m["id"]).collect::<Vec<_>>(), ["daily"]);
        assert_eq!(items(&s["ringing"]).map(|m| &m["id"]).collect::<Vec<_>>(), ["once", "t"]);
        assert_eq!((&s["alarms"][0]["enabled"], &s["alarms"][1]["enabled"]), (&json!(false), &json!(true)));
        assert_eq!(s["timers"].as_array().unwrap().len(), 1);
        assert!(collect(&mut s, now + 1).is_empty() && items(&s["ringing"]).count() == 2);
        snooze(&mut s, "once", now);
        snooze(&mut s, "t", now);
        assert_eq!((s["alarms"][0]["snoozed"].as_i64(), s["timers"][1]["end"].as_i64()), (Some(now + 600), Some(now + 600)));
        assert!(items(&s["ringing"]).next().is_none());
        collect(&mut s, now + 600);
        assert_eq!((items(&s["ringing"]).count(), &s["alarms"][0]["enabled"]), (2, &json!(false)));
    }

    #[test]
    fn a_clock_that_goes_back() {
        let now = at("2026-12-24T08:00");
        let ahead = now + 4 * 86_400;
        let mut s = json!({
            "checked": ahead,
            "ringing": [],
            "alarms": [{"id": "a", "label": "", "time": "08:00", "days": [], "enabled": true, "since": now - 60},
                       {"id": "b", "label": "", "time": "08:05", "days": [], "enabled": true, "since": ahead}],
            "timers": [],
        });
        collect(&mut s, now);
        assert_eq!(items(&s["ringing"]).map(|m| &m["id"]).collect::<Vec<_>>(), ["a"]);
        collect(&mut s, now + 300);
        assert_eq!(items(&s["ringing"]).map(|m| &m["id"]).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn moments_for_systemd() {
        assert_eq!(moment(1_782_000_000), "2026-06-21 00:00:00 UTC");
    }
}
