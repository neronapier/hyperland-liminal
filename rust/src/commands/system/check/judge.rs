//! What the facts mean, said for somebody who knows nothing about computers. It only looks at what it is given, so any
//! computer and any failure can be written in a test.
//!
//! Each result is `{id, state, title, text, lines, page}`. `state`: `good`; `warn`, it works but there is something to look at;
//! `bad`, it does not work; `none`, this computer does not have it or it cannot be known. `lines` is for whoever helps, and
//! `page`, the one of the settings where it is solved.
use super::facts::STEPS;
use crate::util::*;
use serde_json::{Value, json};

pub fn fill(text: String, with: &[&dyn std::fmt::Display]) -> String {
    // From the last one, so that nothing that is put in is taken for a mark.
    with.iter().enumerate().rev().fold(text, |t, (i, w)| t.replace(&format!("%{}", i + 1), &w.to_string()))
}

struct Item(Value);

fn item(id: &str, state: &str, title: String, text: String) -> Item {
    Item(json!({ "id": id, "state": state, "title": title, "text": text, "lines": [], "page": "" }))
}

impl Item {
    fn page(mut self, page: &str) -> Self {
        self.0["page"] = page.into();
        self
    }
    fn lines(mut self, lines: &Value) -> Self {
        self.0["lines"] = lines.clone();
        self
    }
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

fn join(all: Vec<String>) -> String {
    all.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")
}

pub fn name(step: &str) -> String {
    match step {
        "graphics" => tr("Graphics card"),
        "screens" => tr("Screens"),
        "kernel" => tr("Errors of the system"),
        "firmware" => tr("Files for the devices"),
        "services" => tr("Services"),
        "wired" => tr("Wired network"),
        "wifi" => tr("Wi-Fi"),
        "bluetooth" => tr("Bluetooth"),
        "sound" => tr("Sound"),
        "microphone" => tr("Microphone"),
        "camera" => tr("Camera"),
        "battery" => tr("Battery"),
        "sensors" => tr("Temperature"),
        "secure-boot" => tr("Secure Boot"),
        "disk" => tr("Disk"),
        "suspend" => tr("Suspend and come back"),
        "hibernate" => tr("Hibernate and come back"),
        _ => step.to_owned(),
    }
}

/// Of all that has been looked at so far, in its order.
pub fn judge(facts: &Value) -> Vec<Value> {
    let done = STEPS.iter().filter(|s| facts.get(**s).is_some());
    done.flat_map(|s| {
        let f = &facts[*s];
        if f["hung"] == true {
            return vec![item(
                s,
                "bad",
                name(s),
                tr("The computer stopped or was restarted while this was being checked. If you did not do it, save the report."),
            )];
        }
        match *s {
            "graphics" => graphics(facts),
            "screens" => screens(f),
            "kernel" => vec![kernel(f)],
            "firmware" => vec![firmware(f)],
            "services" => vec![services(f)],
            "wired" => vec![wired(f)],
            "wifi" => vec![wifi(f)],
            "bluetooth" => vec![bluetooth(f)],
            "sound" => vec![sound(f)],
            "microphone" => vec![microphone(f)],
            "camera" => cameras(f),
            "battery" => batteries(f),
            "sensors" => vec![sensors(f, facts["virtual"] == true)],
            "secure-boot" => vec![secure_boot(f)],
            _ => disk(f),
        }
    })
    .map(|i| i.0)
    .collect()
}

fn built_in(port: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|p| port.starts_with(p))
}

fn graphics(facts: &Value) -> Vec<Item> {
    let cards: Vec<&Value> = items(&facts["graphics"]).collect();
    if cards.is_empty() {
        return vec![item("graphics", "bad", name("graphics"), tr("The system does not see any graphics card."))];
    }
    let live = facts["live"] == true;
    let screens = |c: &Value| items(&c["screens"]).filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
    let one = |(i, c): (usize, &&Value)| {
        let id = format!("graphics-{i}");
        let title = c["name"].as_str().filter(|t| !t.is_empty()).map_or_else(|| name("graphics"), str::to_owned);
        let (module, vulkan) = (c["module"].as_str().unwrap_or_default(), &c["vulkan"]);
        let mine = screens(c);
        let elsewhere = cards.iter().enumerate().any(|(j, o)| j != i && !screens(o).is_empty());
        let place = if !mine.is_empty() {
            fill(tr("Screen plugged into %1."), &[&mine.join(", ")])
        } else if elsewhere {
            tr("No screen is plugged into it, which is normal: it is on the other card.")
        } else {
            String::new()
        };
        let say = |state: &str, text: String| {
            let lines: Vec<&str> = vulkan["error"].as_str().into_iter().collect();
            item(&id, state, title.clone(), join(vec![text, place.clone()])).lines(&json!(lines))
        };
        let nvidia = c["kind"].as_str().is_some_and(|k| k.starts_with("nvidia"));
        if nvidia && live && module != "nvidia" {
            return say(
                "none",
                tr(
                    "From the USB stick it works with a basic driver. The one of NVIDIA is installed with the system: check it again then.",
                ),
            );
        }
        match c["state"].as_str().unwrap_or_default() {
            "missing" => return say("warn", tr("Its driver is missing. Install it in Games.")).page("games"),
            "restart" => {
                return say(
                    "warn",
                    tr("Its driver has just been installed or updated: restart the computer and check it again."),
                );
            }
            "failed" => return say("bad", tr("Its driver is installed but it has not started.")).page("games"),
            "blocked" => return say("bad", tr("The driver that is installed is not for this card.")).page("games"),
            _ => {}
        }
        if module.is_empty() {
            return say("bad", tr("No driver is making it work."));
        }
        let driver = fill(tr("Driver: %1."), &[&module]);
        if !vulkan.is_object() {
            // That of a virtual machine only draws the desktop.
            let real = c["kind"] != "other";
            let text = if real {
                tr("It does not answer to games (Vulkan).")
            } else {
                tr("It is of a virtual machine: it cannot be used to check games.")
            };
            return say(if real { "bad" } else { "none" }, join(vec![driver, text])).page(if real { "games" } else { "" });
        }
        if vulkan["ok"].is_null() {
            return say("bad", join(vec![driver, tr("Its driver closed when it was given something to draw (Vulkan).")]))
                .page("games");
        }
        if vulkan["ok"] != true {
            return say("bad", join(vec![driver, tr("It has not done what it was given to draw (Vulkan).")])).page("games");
        }
        let fine = join(vec![driver, tr("It draws correctly (Vulkan).")]);
        // A desktop computer with the cable in the plug of the board, and the good card without anything.
        let desktop = facts["battery"].as_array().is_some_and(Vec::is_empty) && !mine.iter().any(|p| built_in(p));
        let better = cards.iter().find(|o| o["vulkan"]["type"] == "discrete" && screens(o).is_empty() && n(&o["ports"]) > 0);
        if let Some(b) = better.filter(|_| desktop && vulkan["type"] == "integrated" && !mine.is_empty()) {
            let advice = fill(
                tr("For games to go fast, plug the screen into the other card: %1."),
                &[&b["name"].as_str().unwrap_or_default()],
            );
            return say("warn", join(vec![fine, advice]));
        }
        say("good", fine)
    };
    cards.iter().enumerate().map(one).collect()
}

fn screens(f: &Value) -> Vec<Item> {
    let one = |m: &Value| {
        let (rate, most) = (m["rate"].as_f64().unwrap_or(0.0), m["most"].as_f64().unwrap_or(0.0));
        let title = fill(tr("Screen %1"), &[&m["name"].as_str().unwrap_or_default()]);
        let now = fill(tr("%1 × %2 at %3 Hz."), &[&n(&m["width"]), &n(&m["height"]), &rate.round()]);
        let id = format!("screen-{}", m["name"].as_str().unwrap_or_default());
        if most > rate * 1.1 {
            let more = fill(tr("It can go up to %1 Hz, smoother: change it in Displays."), &[&most.round()]);
            item(&id, "warn", title, join(vec![now, more])).page("displays")
        } else {
            item(&id, "good", title, now)
        }
    };
    let all: Vec<Item> = items(f).map(one).collect();
    if all.is_empty() {
        vec![item("screens", "none", name("screens"), tr("The desktop has not said which screens there are."))]
    } else {
        all
    }
}

fn kernel(f: &Value) -> Item {
    let title = name("kernel");
    let serious = items(&f["serious"]).count();
    let others = items(&f["others"]).count();
    if f["readable"] == false {
        return item("kernel", "none", title, tr("This account cannot read them. Do the check with that of an administrator."));
    }
    let machine = if n(&f["machine"]) > 0 {
        tr("There is a known one of the graphics card of the virtual machine, which is not counted.")
    } else {
        String::new()
    };
    if serious > 0 {
        let text = fill(
            tr(
                "Serious ones: %1. Something of the computer has stopped working at some point. Save the report and ask for help.",
            ),
            &[&serious],
        );
        return item("kernel", "bad", title, join(vec![text, machine])).lines(&f["serious"]);
    }
    if others > 0 {
        let text =
            fill(tr("Minor ones: %1. Almost every computer has some; they only matter if something does not work."), &[&others]);
        return item("kernel", "good", title, join(vec![text, machine])).lines(&f["others"]);
    }
    item("kernel", "good", title, join(vec![tr("There are none since it was turned on."), machine]))
}

fn firmware(f: &Value) -> Item {
    let title = name("firmware");
    if f["readable"] == false {
        return item("firmware", "none", title, tr("This account cannot read them. Do the check with that of an administrator."));
    }
    match items(&f["lines"]).count() {
        0 => item("firmware", "good", title, tr("None is missing.")),
        k => {
            let text = tr("Missing: %1. Some device may not work, or work worse.");
            item("firmware", "warn", title, fill(text, &[&k])).lines(&f["lines"])
        }
    }
}

fn services(f: &Value) -> Item {
    match items(f).count() {
        0 => item("services", "good", name("services"), tr("All of them have started.")),
        k => {
            item("services", "warn", name("services"), fill(tr("Not started: %1. Some function may be missing."), &[&k])).lines(f)
        }
    }
}

/// What is common to both networks: a card without a driver, or nothing to look at.
fn no_network(id: &str, f: &Value, nothing: String) -> Option<Item> {
    let orphans: Vec<&str> = items(&f["orphans"]).filter_map(Value::as_str).collect();
    if !orphans.is_empty() {
        let text = fill(tr("No driver is making this card work: %1."), &[&orphans.join(", ")]);
        return Some(item(id, "bad", name(id), text).page("network"));
    }
    if f["asked"] != true {
        return Some(item(id, "bad", name(id), tr("The service of the network does not answer.")));
    }
    (items(&f["devices"]).count() == 0).then(|| item(id, "none", name(id), nothing))
}

fn internet(f: &Value) -> (&'static str, String) {
    if f["internet"] == true { ("good", String::new()) } else { ("warn", tr("There is no way out to the internet.")) }
}

fn wired(f: &Value) -> Item {
    if let Some(i) = no_network("wired", f, tr("This computer has no socket for a cable.")) {
        return i;
    }
    let title = name("wired");
    let Some(d) = items(&f["devices"]).find(|d| d["connected"] == true) else {
        if items(&f["devices"]).any(|d| d["cable"] == true) {
            return item("wired", "bad", title, tr("There is a cable plugged in, but it does not connect.")).page("network");
        }
        return item(
            "wired",
            "none",
            title,
            tr("It has a socket, but no cable plugged in. Plug one in and repeat, if you want to check it."),
        );
    };
    let (state, rest) = internet(f);
    let speed = n(&d["speed"]);
    let text = if (1..1_000_000).contains(&speed) { fill(tr("Connected at %1 Mb/s."), &[&speed]) } else { tr("Connected.") };
    item("wired", state, title, join(vec![text, rest])).page(if state == "good" { "" } else { "network" })
}

fn wifi(f: &Value) -> Item {
    if let Some(i) = no_network("wifi", f, tr("This computer has no Wi-Fi, or the system does not see it.")) {
        return i;
    }
    let title = name("wifi");
    if items(&f["devices"]).any(|d| d["connected"] == true) {
        let (state, rest) = internet(f);
        return item("wifi", state, title, join(vec![tr("Connected."), rest])).page(if state == "good" { "" } else { "network" });
    }
    if f["enabled"] == false {
        return item("wifi", "none", title, tr("It is turned off. Turn it on and repeat, if you want to check it."))
            .page("network");
    }
    match items(&f["devices"]).map(|d| n(&d["networks"])).sum::<u64>() {
        0 => item("wifi", "warn", title, tr("It is on, but it does not find any network. Check the antennas.")).page("network"),
        k => item("wifi", "good", title, fill(tr("It works: it sees %1 networks. It is not connected to any."), &[&k])),
    }
}

fn bluetooth(f: &Value) -> Item {
    let title = name("bluetooth");
    if n(&f["adapters"]) == 0 {
        return item("bluetooth", "none", title, tr("This computer has no Bluetooth, or the system does not see it."));
    }
    if f["blocked"] == true || (f["answers"] == true && f["on"] != true) {
        return item("bluetooth", "none", title, tr("It is turned off. Turn it on and repeat, if you want to check it."))
            .page("bluetooth");
    }
    if f["answers"] != true {
        return item("bluetooth", "bad", title, tr("It is there, but it does not answer.")).page("bluetooth");
    }
    item("bluetooth", "good", title, tr("It is on and it answers."))
}

fn sound(f: &Value) -> Item {
    match (n(&f["outputs"]), n(&f["cards"])) {
        (0, 0) => item("sound", "bad", name("sound"), tr("The system does not see any sound card.")).page("sound"),
        (0, _) => {
            item("sound", "bad", name("sound"), tr("There is a sound card, but nowhere for the sound to come out.")).page("sound")
        }
        (k, _) => {
            item("sound", "good", name("sound"), fill(tr("Outputs: %1. Below you can listen to whether it is heard."), &[&k]))
        }
    }
}

fn microphone(f: &Value) -> Item {
    let title = name("microphone");
    if n(&f["inputs"]) == 0 {
        return item("microphone", "none", title, tr("None is connected."));
    }
    if n(&f["bytes"]) == 0 {
        return item("microphone", "bad", title, tr("There is one, but it does not give any signal.")).page("sound");
    }
    if f["sound"] != true {
        return item(
            "microphone",
            "warn",
            title,
            tr("It only gives silence. It may be muted, or nothing may be plugged into it."),
        )
        .page("sound");
    }
    item("microphone", "good", title, tr("It hears."))
}

fn cameras(f: &Value) -> Vec<Item> {
    let all: Vec<&Value> = items(f).collect();
    let title = name("camera");
    // The one of infrared that comes with many laptops does not always give a picture: one that does is enough.
    vec![if all.is_empty() {
        item("camera", "none", title, tr("There is no camera."))
    } else if all.iter().any(|c| c["ok"] == true) {
        item("camera", "good", title, tr("It gives a picture."))
    } else if all.iter().any(|c| c["busy"] == true) {
        item("camera", "none", title, tr("Another program is using it. Close it and repeat."))
    } else {
        item("camera", "bad", title, tr("There is one, but it does not give any picture."))
    }]
}

fn batteries(f: &Value) -> Vec<Item> {
    let title = name("battery");
    let one = |b: &Value| {
        let charge = b["charge"].as_f64().map(|c| fill(tr("Charge: %1 %."), &[&c.round()])).unwrap_or_default();
        match b["health"].as_f64() {
            Some(h) if h < 60.0 => {
                let text = fill(tr("It keeps %1 % of what it could hold when new: it is worn."), &[&h.round()]);
                item("battery", "warn", title.clone(), join(vec![charge, text])).page("power")
            }
            Some(h) => item(
                "battery",
                "good",
                title.clone(),
                join(vec![charge, fill(tr("It keeps %1 % of what it could hold when new."), &[&h.round()])]),
            ),
            None if charge.is_empty() => {
                item("battery", "bad", title.clone(), tr("There is one, but it does not say how it is.")).page("power")
            }
            None => item("battery", "good", title.clone(), charge),
        }
    };
    let all: Vec<Item> = items(f).map(one).collect();
    if all.is_empty() { vec![item("battery", "none", title, tr("This computer has no battery."))] } else { all }
}

fn sensors(f: &Value, machine: bool) -> Item {
    let title = name("sensors");
    let Some(t) = f["hottest"].as_u64() else {
        let state = if machine { "none" } else { "warn" };
        return item("sensors", state, title, tr("No thermometer can be read in this computer."));
    };
    let place = json!([format!("{}: {t} °C", f["where"].as_str().unwrap_or_default())]);
    let fans = if n(&f["fans"]) > 0 { fill(tr("Fans that can be read: %1."), &[&n(&f["fans"])]) } else { String::new() };
    if t >= 95 {
        let text = fill(tr("It is too hot: %1 °C. Check that the air can flow and that the fans turn."), &[&t]);
        return item("sensors", "warn", title, join(vec![text, fans])).lines(&place);
    }
    item("sensors", "good", title, join(vec![fill(tr("The hottest part is at %1 °C."), &[&t]), fans])).lines(&place)
}

fn secure_boot(f: &Value) -> Item {
    let title = name("secure-boot");
    match f.as_str().unwrap_or_default() {
        "on" => item("secure-boot", "good", title, tr("It is on.")),
        "none" => item("secure-boot", "none", title, tr("This computer does not have it.")),
        _ => item("secure-boot", "none", title, tr("It is off, which is the usual. You can turn it on in Firmware."))
            .page("firmware"),
    }
}

fn disk(f: &Value) -> Vec<Item> {
    let mut out = vec![];
    for d in items(&f["health"]) {
        let title = d["name"].as_str().filter(|t| !t.is_empty()).map_or_else(|| name("disk"), str::to_owned);
        let id = format!("health-{}", out.len());
        out.push(match d["state"].as_str() {
            Some("failing") => item(
                &id,
                "bad",
                title,
                tr("The disk itself warns that it is failing. Copy your files to another one as soon as you can."),
            )
            .page("storage"),
            Some("worn") => item(&id, "warn", title, tr("It works, but it is worn: keep a copy of your files.")).page("storage"),
            _ if d["hot"] == true => item(&id, "warn", title, tr("It is healthy, but too hot.")).page("storage"),
            _ => item(&id, "good", title, tr("It is healthy.")),
        });
    }
    let title = tr("Speed of the disk");
    out.push(match (f["read"].as_u64(), f["write"].as_u64()) {
        (Some(r), Some(w)) => {
            let text = fill(tr("It reads at %1 MB/s and writes at %2 MB/s."), &[&r, &w]);
            // Much less than the slowest one of its kind.
            let least = match f["kind"].as_str() {
                Some("nvme") => 400,
                Some("ssd") => 100,
                Some("hdd") => 30,
                _ => 0,
            };
            if r.min(w * 2) < least {
                item(
                    "disk",
                    "warn",
                    title,
                    join(vec![text, tr("It is slow for a disk of its kind. If another program was using it, repeat.")]),
                )
            } else {
                item("disk", "good", title, text)
            }
        }
        _ => match f["why"].as_str().unwrap_or_default() {
            "live" => item("disk", "none", title, tr("It is not measured from the USB stick, so as not to touch your disks.")),
            "space" => {
                item("disk", "warn", title, tr("It has not been measured: there is almost no free space.")).page("storage")
            }
            _ => item("disk", "warn", title, tr("It could not be measured.")).page("storage"),
        },
    });
    out
}

/// How the computer came back from each time it slept, in one result. None if it has not been tried.
///
/// `seen` is what the person says of the image: a black screen is not noticed from inside, and it is the most usual failure.
pub fn slept(kind: &str, rounds: &Value, seen: &Value) -> Option<Value> {
    let last = items(rounds).last()?;
    let title = name(kind);
    let times = items(rounds).count();
    let (mut wrong, mut notes, mut lines) = (vec![], vec![], vec![]);
    for r in items(rounds) {
        match r["result"].as_str().unwrap_or_default() {
            "restarted" => {
                wrong.push(tr("The computer did not come back and had to be restarted."));
                lines.extend(items(&r["errors"]["serious"]).chain(items(&r["last"])).cloned());
                continue;
            }
            "failed" => {
                wrong.push(tr("The computer did not manage to sleep."));
                lines.extend(r["error"].as_str().filter(|e| !e.is_empty()).map(Value::from));
                lines.extend(items(&r["errors"]["serious"]).cloned());
                continue;
            }
            "back" => {}
            _ => continue,
        }
        let (a, b) = (&r["before"], &r["after"]);
        let lost = |k: &str| n(&b[k]) < n(&a[k]);
        if lost("wired") || lost("wifi") {
            wrong.push(tr("The network did not come back."));
        }
        if lost("outputs") || lost("inputs") {
            wrong.push(tr("Part of the sound did not come back."));
        }
        if lost("bluetooth") {
            wrong.push(tr("Bluetooth did not come back."));
        }
        if items(&a["screens"]).any(|s| !items(&b["screens"]).any(|t| s == t)) {
            wrong.push(tr("A screen did not come back."));
        }
        let gone: Vec<&str> =
            items(&a["cards"]).filter(|c| !items(&b["cards"]).any(|d| d == *c)).filter_map(Value::as_str).collect();
        if !gone.is_empty() {
            wrong.push(fill(tr("This graphics card stopped answering: %1."), &[&gone.join(", ")]));
        }
        let stopped: Vec<&Value> = items(&b["services"]).filter(|s| !items(&a["services"]).any(|t| t == *s)).collect();
        if !stopped.is_empty() {
            notes.push(tr("Some service stopped."));
            lines.extend(stopped.into_iter().cloned());
        }
        if items(&r["errors"]["serious"]).any(|_| true) {
            wrong.push(tr("There were serious errors on coming back."));
            lines.extend(items(&r["errors"]["serious"]).cloned());
        }
        if n(&r["errors"]["machine"]) > 0 {
            notes.push(tr("The image can be lost on waking up in a virtual machine: it is a known fault of its graphics card."));
        }
        if r["alone"] == false {
            notes.push(tr("It did not wake up by itself at the time it was asked to."));
        }
    }
    let woke = last["result"] == "back";
    if woke && seen == "no" {
        wrong.insert(0, tr("The image did not come back."));
    } else if woke && seen.is_null() {
        notes.insert(0, tr("Say below whether the image came back: it is the only thing that it cannot see by itself."));
    }
    let known = tr("The image can be lost on waking up in a virtual machine: it is a known fault of its graphics card.");
    for all in [&mut wrong, &mut notes] {
        let mut seen: Vec<String> = vec![];
        all.retain(|t| !seen.contains(t) && (seen.push(t.clone()), true).1);
    }
    let state = match last["result"].as_str() {
        _ if !wrong.is_empty() => "bad",
        Some("back") if notes.iter().any(|t| *t != known) => "warn",
        Some("back") => "good",
        _ => return None,
    };
    let fine = match (wrong.is_empty(), times) {
        (false, _) => String::new(),
        (_, 1) => tr("It slept and came back, and everything went on working."),
        (_, k) => fill(tr("It slept and came back %1 times, and everything went on working."), &[&k]),
    };
    let text = join([vec![fine], wrong, notes].concat());
    Some(item(kind, state, title, text).lines(&json!(lines)).0)
}

pub const QUESTIONS: [&str; 8] = ["suspend", "hibernate", "image", "speakers", "hdr", "printing", "controller", "game"];

/// `{id, title, text, answer, open}`. `open`: false if here it cannot be answered, and `text` says why.
pub fn questions(facts: &Value, sleep: &Value, answers: &Value) -> Vec<Value> {
    let live = facts["live"] == true;
    let hdr = items(&facts["screens"]).any(|s| s["hdr"] == true);
    let one = |id: &&str| {
        let (title, text, open) = match *id {
            "suspend" | "hibernate" => {
                let title = if *id == "suspend" {
                    tr("Did the image come back after suspending?")
                } else {
                    tr("Did the image come back after hibernating?")
                };
                let woke = items(&sleep[*id]).last().is_some_and(|r| r["result"] == "back");
                let text = if woke {
                    tr("If the screen stayed black and you had to restart, the answer is no.")
                } else {
                    tr("It has not slept and come back yet.")
                };
                (title, text, woke)
            }
            "image" => (tr("Does the image look right?"), tr("Sharp, without flickering, stripes or strange colors."), true),
            "speakers" => {
                (tr("Is the sound heard?"), tr("Press “Play”: first it sounds on the left and then on the right."), true)
            }
            "hdr" if !hdr => (tr("Does HDR look right?"), tr("No screen connected here has it."), false),
            "hdr" => (tr("Does HDR look right?"), tr("Turn it on in Displays: the image must not look washed out."), true),
            "printing" => (tr("Does it print?"), tr("Print the test page from Printers."), true),
            "controller" => (tr("Does the controller work?"), tr("Connect it and move the menu of a game with it."), true),
            _ if live => (tr("Does a game work?"), tr("From the USB stick it cannot be checked."), false),
            _ => (tr("Does a game work?"), tr("Open one and play for a few minutes."), true),
        };
        json!({ "id": id, "title": title, "text": text, "open": open, "answer": answers[*id] })
    };
    QUESTIONS.iter().map(one).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The computer it is for: a powerful card with the screen, and the one of the processor without any.
    pub fn two_cards() -> Value {
        json!({ "live": false, "virtual": false, "battery": [], "graphics": [
            { "name": "NVIDIA GeForce RTX 5090", "kind": "nvidia", "module": "nvidia", "state": "ready", "main": true, "ports": 5,
              "screens": ["DP-1"], "vulkan": { "ok": true, "type": "discrete", "name": "NVIDIA GeForce RTX 5090" } },
            { "name": "AMD Granite Ridge", "kind": "amd", "module": "amdgpu", "state": "ready", "main": false, "ports": 2,
              "screens": [], "vulkan": { "ok": true, "type": "integrated", "name": "AMD Radeon Graphics" } }
        ]})
    }

    fn states(facts: &Value) -> Vec<(String, String)> {
        let word = |v: &Value| v.as_str().unwrap().to_owned();
        judge(facts).iter().map(|i| (word(&i["id"]), word(&i["state"]))).collect()
    }
    fn state(step: &str, f: Value) -> String {
        states(&json!({ step: f })).first().unwrap().1.clone()
    }
    fn change(mut f: Value, at: &str, to: Value) -> Value {
        *f.pointer_mut(at).unwrap() = to;
        f
    }

    #[test]
    fn two_graphics_cards() {
        let graphics = |f: &Value| states(f).into_iter().filter(|s| s.0.starts_with("graphics")).map(|s| s.1).collect::<Vec<_>>();
        let good = two_cards();
        assert_eq!(graphics(&good), ["good", "good"]);
        let all = judge(&good);
        assert!(all[0]["text"].as_str().unwrap().contains("DP-1"));
        // That the other one has no screen is said, and it is not a fault.
        assert!(all[1]["text"].as_str().unwrap().contains("normal"), "{}", all[1]);
        // The cable in the plug of the board.
        let wrong = change(change(good.clone(), "/graphics/0/screens", json!([])), "/graphics/1/screens", json!(["HDMI-A-1"]));
        assert_eq!(graphics(&wrong), ["good", "warn"]);
        assert!(judge(&wrong)[1]["text"].as_str().unwrap().contains("RTX 5090"));
        // In a laptop that is how it is.
        let laptop = change(wrong.clone(), "/battery", json!([{"charge": 80, "health": 90}]));
        assert_eq!(graphics(&laptop), ["good", "good"]);
        for (at, to, expected) in [
            ("/graphics/0/vulkan", Value::Null, ["bad", "good"]),
            ("/graphics/0/vulkan/ok", Value::Null, ["bad", "good"]),
            ("/graphics/1/vulkan/ok", json!(false), ["good", "bad"]),
            ("/graphics/0/module", json!(""), ["bad", "good"]),
            ("/graphics/0/state", json!("missing"), ["warn", "good"]),
            ("/graphics/0/state", json!("failed"), ["bad", "good"]),
            ("/graphics/0/state", json!("restart"), ["warn", "good"]),
        ] {
            assert_eq!(graphics(&change(good.clone(), at, to)), expected, "{at}");
        }
        // From the USB stick there is no driver of NVIDIA yet.
        let usb = change(change(good.clone(), "/live", json!(true)), "/graphics/0/module", json!("nouveau"));
        assert_eq!(graphics(&change(usb, "/graphics/0/state", json!("missing"))), ["none", "good"]);
        assert_eq!(graphics(&change(good, "/graphics", json!([]))), ["bad"]);
        let machine = json!({"graphics": [{"name": "Virtio", "kind": "other", "module": "virtio-pci", "state": "ready", "screens": ["Virtual-1"], "vulkan": null}]});
        assert_eq!(graphics(&machine), ["none"]);
    }

    #[test]
    fn each_failure() {
        let net = |devices: Value| json!({"asked": true, "enabled": true, "internet": true, "orphans": [], "devices": devices});
        for (step, f, expected) in [
            ("kernel", json!({"readable": true, "serious": [], "others": [], "machine": 0}), "good"),
            ("kernel", json!({"readable": true, "serious": ["NVRM: Xid"], "others": []}), "bad"),
            ("kernel", json!({"readable": true, "serious": [], "others": ["x"], "machine": 3}), "good"),
            ("kernel", json!({"readable": false}), "none"),
            ("firmware", json!({"readable": true, "lines": ["a: b.bin"]}), "warn"),
            ("firmware", json!({"readable": true, "lines": []}), "good"),
            ("services", json!(["cups.service"]), "warn"),
            ("services", json!([]), "good"),
            ("wired", net(json!([{"connected": true, "speed": 1000}])), "good"),
            ("wired", net(json!([{"connected": false, "cable": true}])), "bad"),
            ("wired", net(json!([{"connected": false, "cable": false}])), "none"),
            ("wired", net(json!([])), "none"),
            ("wired", json!({"asked": false}), "bad"),
            ("wifi", json!({"asked": true, "orphans": ["MEDIATEK MT7927"], "devices": []}), "bad"),
            ("wifi", net(json!([{"connected": false, "networks": 4}])), "good"),
            ("wifi", net(json!([{"connected": false, "networks": 0}])), "warn"),
            ("wifi", change(net(json!([{"connected": false, "networks": 0}])), "/enabled", json!(false)), "none"),
            ("wifi", change(net(json!([{"connected": true}])), "/internet", json!(false)), "warn"),
            ("bluetooth", json!({"adapters": 0}), "none"),
            ("bluetooth", json!({"adapters": 1, "answers": true, "on": true}), "good"),
            ("bluetooth", json!({"adapters": 1, "answers": false}), "bad"),
            ("bluetooth", json!({"adapters": 1, "answers": false, "blocked": true}), "none"),
            ("sound", json!({"outputs": 2, "cards": 1}), "good"),
            ("sound", json!({"outputs": 0, "cards": 1}), "bad"),
            ("microphone", json!({"inputs": 0}), "none"),
            ("microphone", json!({"inputs": 1, "bytes": 0}), "bad"),
            ("microphone", json!({"inputs": 1, "bytes": 9, "sound": false}), "warn"),
            ("microphone", json!({"inputs": 1, "bytes": 9, "sound": true}), "good"),
            ("camera", json!([]), "none"),
            ("camera", json!([{"ok": false}, {"ok": true}]), "good"),
            ("camera", json!([{"ok": false, "busy": true}]), "none"),
            ("camera", json!([{"ok": false}]), "bad"),
            ("battery", json!([]), "none"),
            ("battery", json!([{"charge": 80.0, "health": 41.0}]), "warn"),
            ("battery", json!([{"charge": null, "health": null}]), "bad"),
            ("sensors", json!({"hottest": 61, "where": "k10temp", "fans": 2}), "good"),
            ("sensors", json!({"hottest": 99, "where": "k10temp"}), "warn"),
            ("sensors", json!({"hottest": null}), "warn"),
            ("secure-boot", json!("on"), "good"),
            ("secure-boot", json!("off"), "none"),
            ("disk", json!({"kind": "nvme", "read": 6000, "write": 4000}), "good"),
            ("disk", json!({"kind": "nvme", "read": 90, "write": 80}), "warn"),
            ("disk", json!({"kind": "hdd", "read": 90, "write": 80}), "good"),
            ("disk", json!({"why": "live"}), "none"),
            ("disk", json!({"health": [{"name": "X", "state": "failing"}], "read": 900, "write": 900}), "bad"),
            ("screens", json!([{"name": "DP-1", "width": 3840, "height": 2160, "rate": 60.0, "most": 240.0}]), "warn"),
            ("screens", json!([{"name": "DP-1", "width": 3840, "height": 2160, "rate": 239.99, "most": 240.0}]), "good"),
        ] {
            assert_eq!(state(step, f.clone()), expected, "{step}: {f}");
        }
        // Only what has been looked at is told.
        assert!(judge(&json!({"live": true})).is_empty());
    }

    pub fn moment() -> Value {
        json!({"wired": 1, "wifi": 0, "outputs": 2, "inputs": 1, "bluetooth": 1, "screens": ["DP-1"], "services": [],
            "cards": ["NVIDIA GeForce RTX 5090", "AMD Radeon Graphics"]})
    }

    #[test]
    fn coming_back() {
        let quiet = json!({"serious": [], "others": [], "machine": 0});
        let back = |after: Value| json!({"result": "back", "alone": true, "before": moment(), "after": after, "errors": quiet});
        let of = |r: Value| {
            slept("suspend", &r, &json!("yes")).map(|i| (i["state"].as_str().unwrap().to_owned(), i["text"].to_string()))
        };
        assert_eq!(of(json!([])), None);
        assert_eq!(of(json!([back(moment()), back(moment())])).unwrap().0, "good");
        for (at, to) in [
            ("/wired", json!(0)),
            ("/outputs", json!(1)),
            ("/bluetooth", json!(0)),
            ("/screens", json!([])),
            ("/cards", json!(["AMD Radeon Graphics"])),
        ] {
            // Also if it was only the first time.
            assert_eq!(of(json!([back(change(moment(), at, to)), back(moment())])).unwrap().0, "bad", "{at}");
        }
        assert_eq!(of(json!([back(change(moment(), "/services", json!(["x.service"])))])).unwrap().0, "warn");
        assert_eq!(of(json!([change(back(moment()), "/alone", json!(false))])).unwrap().0, "warn");
        assert_eq!(of(json!([change(back(moment()), "/errors/machine", json!(2))])).unwrap().0, "good");
        assert_eq!(of(json!([change(back(moment()), "/errors/serious", json!(["Oops"]))])).unwrap().0, "bad");
        assert_eq!(of(json!([{"result": "restarted", "last": ["PM: suspend entry (deep)"]}])).unwrap().0, "bad");
        assert_eq!(of(json!([{"result": "failed", "error": "x"}])).unwrap().0, "bad");
    }

    /// The computer answers, but with the screen black: from inside everything looks well.
    #[test]
    fn the_image_is_said_by_the_person() {
        let back = json!([{"result": "back", "alone": true, "before": moment(), "after": moment(), "errors": {}}]);
        let of = |seen: Value| slept("suspend", &back, &seen).unwrap()["state"].clone();
        assert_eq!([of(Value::Null), of(json!("no")), of(json!("yes")), of(json!("skip"))], ["warn", "bad", "good", "good"]);
        let open = |sleep: Value| questions(&json!({}), &sleep, &json!({}))[0]["open"].clone();
        assert_eq!(
            [open(json!({"suspend": back})), open(json!({"suspend": [{"result": "failed"}]})), open(Value::Null)],
            [true, false, false]
        );
    }

    #[test]
    fn marks_are_filled_once() {
        assert_eq!(fill("%1 y %2".into(), &[&"%2", &"b"]), "%2 y b");
        assert_eq!(fill("%1 %".into(), &[&80]), "80 %");
    }
}
