//! What the computer says of itself, without judging it: that is for `judge`. Nothing here says whose it is: no names of
//! networks, serial numbers or addresses are kept. Each piece answers alone, with its own time limit.
use super::vulkan;
use crate::{
    cards,
    commands::{apps::secure, system},
    util::*,
};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Seek, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Started from the USB stick, without installing.
pub fn live() -> bool {
    Path::new("/run/archiso").exists()
}

/// In this order they are looked at, and shown.
pub const STEPS: [&str; 15] = [
    "graphics",
    "screens",
    "kernel",
    "firmware",
    "services",
    "wired",
    "wifi",
    "bluetooth",
    "sound",
    "microphone",
    "camera",
    "battery",
    "sensors",
    "secure-boot",
    "disk",
];

pub fn gather(step: &str) -> Value {
    if let Some(v) = invented(step) {
        return v;
    }
    match step {
        "graphics" => graphics(),
        "screens" => screens(),
        "kernel" => kernel(None),
        "firmware" => json!({ "readable": readable(), "lines": firmware(&journal(&["-b"])) }),
        "services" => json!(services()),
        "wired" => network(1, 0x0200),
        "wifi" => network(2, 0x0280),
        "bluetooth" => bluetooth(),
        "sound" => json!({ "outputs": sounds("sinks"), "cards": sound_cards() }),
        "microphone" => microphone(),
        "camera" => camera(),
        "battery" => battery(Path::new("/sys/class/power_supply")),
        "sensors" => sensors(Path::new("/sys/class/hwmon"), Path::new("/sys/bus/iio/devices")),
        "secure-boot" => json!(secure::firmware()),
        "disk" => disk(),
        _ => Value::Null,
    }
}

/// To test each failure without having it: a JSON file whose keys replace what would be found. Only for whoever starts the
/// program with that variable.
pub fn invented(key: &str) -> Option<Value> {
    let file = std::env::var_os("LIMINAL_CHECK_FACTS")?;
    read_json(Path::new(&file))?.get(key).cloned()
}

fn text(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().to_owned()
}

fn entries(dir: impl AsRef<Path>) -> Vec<std::path::PathBuf> {
    let mut all: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    all
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn is_virtual() -> bool {
    quiet("systemd-detect-virt", &["--quiet", "--vm"])
}

/// Each card with its driver, the screens that hang from it and what it answers through Vulkan.
pub fn graphics() -> Value {
    let answers = vulkan::gather();
    let states = system::games::cards();
    let slots = cards::read(Path::new(cards::DEVICES));
    let row = |(c, mut v): (&cards::Card, Value)| {
        let (screens, ports) = connectors(Path::new("/sys/class/drm"), &c.slot);
        v["slot"] = c.slot.as_str().into();
        v["screens"] = json!(screens);
        v["ports"] = ports.into();
        let mine = items(&answers).find(|a| a["vendor"] == c.vendor && a["device"] == c.device);
        v["vulkan"] = mine.cloned().unwrap_or_default();
        v
    };
    slots.iter().zip(states).map(row).collect()
}

/// The connectors of a card with something plugged in, and how many it has.
fn connectors(drm: &Path, slot: &str) -> (Vec<String>, usize) {
    let (mut on, mut all) = (vec![], 0);
    for p in entries(drm) {
        let name = file_name(&p);
        let Some((card, port)) = name.split_once('-').filter(|(c, _)| c.starts_with("card")) else { continue };
        let owner = fs::canonicalize(drm.join(card).join("device")).map(|d| file_name(&d)).unwrap_or_default();
        // The one for recording the screen, which is not a plug.
        if owner != slot || port.starts_with("Writeback") {
            continue;
        }
        all += 1;
        if text(p.join("status")) == "connected" {
            on.push(port.to_owned());
        }
    }
    (on, all)
}

fn screens() -> Value {
    let rate = |mode: &str| mode.split_once('@').and_then(|(_, r)| r.trim_end_matches("Hz").parse::<f64>().ok());
    let one = |m: &Value| {
        let size = format!("{}x{}@", m["width"], m["height"]);
        let same = items(&m["availableModes"]).filter_map(Value::as_str).filter(|a| a.starts_with(&size)).filter_map(rate);
        json!({
            "name": m["name"], "width": m["width"], "height": m["height"], "rate": m["refreshRate"],
            "most": same.fold(0.0, f64::max),
            "hdr": m["hardwareDetails"]["hdr"] == true && m["hardwareDetails"]["bt2020"] == true,
        })
    };
    monitors().iter().map(one).collect()
}

/// Messages of the kernel, oldest first. Without dates: the same one many times is counted.
fn journal(args: &[&str]) -> String {
    output("journalctl", &[&["-k", "--no-pager", "-q", "-o", "cat"], args].concat()).unwrap_or_default()
}

/// Only administrators can read it.
fn readable() -> bool {
    !journal(&["-b", "-n", "1"]).is_empty()
}

/// Errors since a moment (seconds of the clock), or since the computer was turned on.
pub fn kernel(since: Option<u64>) -> Value {
    let since = since.map(|s| format!("--since=@{s}"));
    let from: Vec<&str> = since.iter().map(String::as_str).chain(["-b"]).collect();
    let mut found = sort(&journal(&[&from[..], &["-p", "warning"]].concat()), &journal(&[&from[..], &["-p", "err"]].concat()));
    found["readable"] = readable().into();
    found
}

/// The last thing the kernel said before the computer was turned off without having come back.
pub fn last_words() -> Vec<String> {
    let text = journal(&["-b", "-1", "-n", "12"]);
    text.lines().map(|l| short(l)).collect()
}

fn short(l: &str) -> String {
    if l.chars().count() > 220 { l.chars().take(220).collect::<String>() + "…" } else { l.to_owned() }
}

/// What does break things. Some of these the kernel only calls warnings.
const SERIOUS: &str = r"(?i)NVRM: Xid|fallen off the bus|\bring \S+ timeout|GPU (?:reset|hang)|GPU HANG|\bBUG:|\bOops\b|kernel panic|general protection fault|Hardware Error|Machine check|I/O error|soft lockup|hard LOCKUP|blocked for more than|nvme\S* .*(?:timeout|controller is down)|link is not ready.*fatal|failed to (?:suspend|resume)|Some devices failed to suspend|critical temperature|(?:BTRFS|EXT4-fs).*(?:error|corrupt)";

/// The graphics card of the virtual machine, which loses the image when it wakes up.
const OF_THE_MACHINE: &str = "response 0x1203";

fn sort(warnings: &str, errors: &str) -> Value {
    let serious = Regex::new(SERIOUS).expect("expresión fija");
    let (mut bad, mut known, mut rest) = (vec![], 0, vec![]);
    let mut put = |l: &str, only_serious: bool| {
        if l.contains(OF_THE_MACHINE) {
            known += usize::from(!only_serious);
        } else if serious.is_match(l) {
            count(&mut bad, l);
        } else if !only_serious {
            count(&mut rest, l);
        }
    };
    errors.lines().filter(|l| !l.trim().is_empty()).for_each(|l| put(l, false));
    let already: Vec<&str> = errors.lines().collect();
    warnings.lines().filter(|l| !already.contains(l)).for_each(|l| put(l, true));
    json!({ "serious": told(bad), "others": told(rest), "machine": known })
}

/// The same but for its numbers is the same message.
fn count(all: &mut Vec<(String, String, usize)>, line: &str) {
    let numbers = Regex::new(r"0x[0-9a-f]+|\d+").expect("expresión fija");
    let shape = numbers.replace_all(line, "#").into_owned();
    match all.iter_mut().find(|a| a.0 == shape) {
        Some(a) => a.2 += 1,
        None => all.push((shape, short(line), 1)),
    }
}

fn told(all: Vec<(String, String, usize)>) -> Vec<String> {
    let left = all.len().saturating_sub(15);
    all.into_iter().skip(left).map(|(_, l, n)| if n > 1 { format!("{l}  (×{n})") } else { l }).collect()
}

/// Files that a driver asked for and are not there. Several drivers ask for the newest one first and then for older ones: if
/// they end up with one, nothing is missing.
fn firmware(log: &str) -> Vec<String> {
    let missing = Regex::new(
        r"(?i)(?:^|\s)(\S+?)(?: [0-9a-f:.]+)?: (?:Direct firmware load for|firmware: failed to load|failed to load firmware|Possible missing firmware) (\S+)",
    )
    .expect("expresión fija");
    let mut out: Vec<String> = vec![];
    for c in log.lines().filter_map(|l| missing.captures(l)) {
        let (driver, file) = (&c[1], c[2].trim_end_matches([',', ':']));
        let loaded =
            Regex::new(&format!(r"(?i)^{}\b.*(?:loaded firmware|firmware version|using firmware)", regex::escape(driver)));
        let done = loaded.is_ok_and(|r| log.lines().any(|l| r.is_match(l)));
        // The rules of radio of each country, which the system also reads in another way.
        if done || file.starts_with("regulatory.db") {
            continue;
        }
        let line = format!("{driver}: {file}");
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out
}

pub fn services() -> Vec<String> {
    let failed = |who: &str| output("systemctl", &[who, "--failed", "--plain", "--no-legend", "--no-pager"]).unwrap_or_default();
    let names = [failed("--system"), failed("--user")].concat_lines();
    names.into_iter().filter(|n| n != "liminal-check.service").collect()
}

trait Lines {
    fn concat_lines(&self) -> Vec<String>;
}
impl Lines for [String; 2] {
    /// The first word of each line of both.
    fn concat_lines(&self) -> Vec<String> {
        self.iter().flat_map(|t| t.lines()).filter_map(|l| l.split_whitespace().next()).map(str::to_owned).collect()
    }
}

/// Cards of the computer of this class of PCI that no driver has taken.
fn orphans(class: u32) -> Vec<String> {
    let names = output("lspci", &["-Dmm"]).unwrap_or_default();
    let is = |p: &Path| u32::from_str_radix(text(p.join("class")).trim_start_matches("0x"), 16).is_ok_and(|c| c >> 8 == class);
    let all = entries(cards::DEVICES).into_iter().filter(|p| is(p) && !p.join("driver").exists());
    all.map(|p| cards::name(&names, &file_name(&p))).collect()
}

/// 1 is a cable and 2, Wi-Fi, as NetworkManager counts them.
fn network(kind: u32, class: u32) -> Value {
    use system::network::{DEVICE, NM, WIRELESS};
    let mut found = json!({ "devices": [], "orphans": orphans(class), "asked": false, "internet": false });
    let Ok(bus) = Bus::system() else { return found };
    let Ok(all) = system::network::devices(&bus) else { return found };
    found["asked"] = true.into();
    found["internet"] = (system::network::nm(&bus).get::<u32>(NM, "Connectivity") == Some(4)).into();
    found["enabled"] = system::network::nm(&bus).get::<bool>(NM, "WirelessEnabled").unwrap_or(false).into();
    let mut rows = vec![];
    for path in all {
        let d = bus.object(NM, path);
        // Those that a program makes up (containers, virtual machines) have no driver of a card.
        let name = d.get::<String>(DEVICE, "Interface").unwrap_or_default();
        if d.get::<u32>(DEVICE, "DeviceType") != Some(kind) || !Path::new("/sys/class/net").join(&name).join("device").exists() {
            continue;
        }
        let connected = d.get::<u32>(DEVICE, "State") == Some(100);
        let mut row = json!({ "driver": d.get::<String>(DEVICE, "Driver"), "connected": connected });
        if kind == 1 {
            let wired = "org.freedesktop.NetworkManager.Device.Wired";
            row["cable"] = d.get::<bool>(wired, "Carrier").unwrap_or(false).into();
            row["speed"] = d.get::<u32>(wired, "Speed").unwrap_or(0).into();
        } else {
            // It has to be able to listen, although it is not connected to anything.
            let see = || d.get::<Vec<dbus::Path<'static>>>(WIRELESS, "AccessPoints").map_or(0, |a| a.len());
            if see() == 0 {
                let options = dbus::arg::PropMap::new();
                let _ = d.attempt::<_, ()>(Duration::from_secs(5), WIRELESS, "RequestScan", (options,));
                let end = Instant::now() + Duration::from_secs(8);
                while see() == 0 && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
            row["networks"] = see().into();
        }
        rows.push(row);
    }
    found["devices"] = rows.into();
    found
}

fn bluetooth() -> Value {
    let there = entries("/sys/class/bluetooth").len();
    let blocked = system::network::radios().iter().any(|r| r.0 == "bluetooth" && r.1);
    let mut out = json!({ "adapters": there, "blocked": blocked, "answers": false, "on": false });
    if there > 0
        && let Ok(bus) = Bus::system()
    {
        for p in entries("/sys/class/bluetooth") {
            let a = bus.object("org.bluez", format!("/org/bluez/{}", file_name(&p)));
            if let Some(on) = a.get::<bool>("org.bluez.Adapter1", "Powered") {
                out["answers"] = true.into();
                out["on"] = (out["on"] == true || on).into();
            }
        }
    }
    out
}

/// How many places there are for the sound to come out (`sinks`) or in (`sources`). Those of Bluetooth carry the name of
/// somebody, and the silent one is put by the system when there is no other.
pub fn sounds(kind: &str) -> usize {
    let text = output("pactl", &["-f", "json", "list", "short", kind]).unwrap_or_default();
    let all: Value = serde_json::from_str(&text).unwrap_or_default();
    let is = |n: &str| !n.contains("auto_null") && !n.ends_with(".monitor") && !n.starts_with("bluez");
    items(&all).filter(|s| s["name"].as_str().is_some_and(is)).count()
}

fn sound_cards() -> usize {
    entries("/proc/asound").iter().filter(|p| file_name(p).strip_prefix("card").is_some_and(|n| n.parse::<u8>().is_ok())).count()
}

/// Listens for a second and only looks at whether there is something else than zeros.
fn microphone() -> Value {
    let there = sounds("sources");
    if there == 0 {
        return json!({ "inputs": 0 });
    }
    // One second of it. When nobody was using it, it takes a while to begin.
    let mut heard = vec![];
    let mut c = Command::new("timeout");
    c.args(["6", "pw-record", "--raw", "--channels", "1", "--rate", "16000", "--format", "s16", "-"]);
    if let Ok(mut child) = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        if let Some(out) = child.stdout.take() {
            // With nobody to give it to, it ends.
            let _ = out.take(32_000).read_to_end(&mut heard);
        }
        let _ = child.wait();
    }
    json!({ "inputs": there, "bytes": heard.len(), "sound": heard.iter().filter(|b| **b != 0).count() * 100 > heard.len() })
}

/// One picture of each camera, that is thrown away.
fn camera() -> Value {
    let one = |p: &std::path::PathBuf| {
        // The second device of each camera only carries its data.
        if text(p.join("index")) != "0" {
            return None;
        }
        let device = format!("/dev/{}", file_name(p));
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-f", "v4l2", "-i", &device, "-frames:v", "1", "-f", "null", "-"]);
        let done = run_for(Duration::from_secs(10), c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()));
        let (ok, error) = match done {
            Ok(d) => (d.status.success(), String::from_utf8_lossy(&d.stderr).to_lowercase()),
            Err(_) => (false, "no responde".to_owned()),
        };
        Some(json!({ "name": text(p.join("name")), "ok": ok, "busy": !ok && error.contains("busy") }))
    };
    entries("/sys/class/video4linux").iter().filter_map(one).collect()
}

fn battery(supplies: &Path) -> Value {
    let one = |p: &std::path::PathBuf| {
        let number = |f: &str| text(p.join(f)).parse::<f64>().ok();
        // That of a mouse says «Device».
        if text(p.join("type")) != "Battery" || text(p.join("scope")) == "Device" {
            return None;
        }
        let pair = |a: &str, b: &str| number(a).zip(number(b)).filter(|x| x.1 > 0.0).map(|(a, b)| (a / b * 100.0).round());
        let health = pair("energy_full", "energy_full_design").or_else(|| pair("charge_full", "charge_full_design"));
        Some(json!({ "charge": number("capacity"), "health": health, "status": text(p.join("status")) }))
    };
    entries(supplies).iter().filter_map(one).collect()
}

fn sensors(hwmon: &Path, iio: &Path) -> Value {
    let (mut hottest, mut n, mut fans) = (None::<(i64, String)>, 0, 0);
    for chip in entries(hwmon) {
        for f in entries(&chip) {
            let name = file_name(&f);
            fans += usize::from(name.starts_with("fan") && name.ends_with("_input"));
            let is = name.starts_with("temp") && name.ends_with("_input");
            // Those that are not connected say impossible things.
            let Some(t) = is.then(|| text(&f).parse::<i64>().ok()).flatten().map(|t| t / 1000).filter(|t| (1..=125).contains(t))
            else {
                continue;
            };
            n += 1;
            if hottest.as_ref().is_none_or(|h| t > h.0) {
                hottest = Some((t, text(chip.join("name"))));
            }
        }
    }
    let has = |f: &str| entries(iio).iter().any(|d| d.join(f).exists());
    json!({
        "temperatures": n, "hottest": hottest.as_ref().map(|h| h.0), "where": hottest.map(|h| h.1), "fans": fans,
        "light": has("in_illuminance_raw") || has("in_illuminance_input"), "motion": has("in_accel_x_raw"),
    })
}

const SAMPLE: usize = 64 << 20;
const PIECE: usize = 4 << 20;

fn disk() -> Value {
    let health = system::health::disks(true).unwrap_or_default();
    let health: Vec<Value> = health.iter().map(|d| json!({"name": d["name"], "state": d["state"], "hot": d["hot"]})).collect();
    let mut out = json!({ "health": health, "kind": kind(), "read": null, "write": null, "why": "" });
    if live() {
        out["why"] = "live".into();
        return out;
    }
    let folder = state().join("liminal");
    let _ = fs::create_dir_all(&folder);
    if system::storage::space(&folder).is_none_or(|(_, free)| free < 2 << 30) {
        out["why"] = "space".into();
        return out;
    }
    match speed(&folder) {
        Ok((write, read)) => (out["write"], out["read"]) = (write.into(), read.into()),
        Err(_) => out["why"] = "error".into(),
    }
    out
}

/// What the folder of the user is in: `nvme`, `ssd`, `hdd` or `virtual`.
fn kind() -> &'static str {
    let from = output("findmnt", &["-no", "SOURCE", "-T", &home().to_string_lossy()]).unwrap_or_default();
    let from = from.split('[').next().unwrap_or_default().to_owned();
    let all = output("lsblk", &["-snrpo", "NAME,TYPE,ROTA", &from]).unwrap_or_default();
    kind_of(&all)
}

fn kind_of(lsblk: &str) -> &'static str {
    let last =
        lsblk.lines().filter_map(|l| l.split(' ').collect::<Vec<_>>().try_into().ok()).rfind(|f: &[&str; 3]| f[1] == "disk");
    match last {
        Some([name, ..]) if name.starts_with("/dev/vd") => "virtual",
        Some([name, ..]) if name.starts_with("/dev/nvme") => "nvme",
        Some([_, _, "1"]) => "hdd",
        Some(_) => "ssd",
        None => "",
    }
}

/// In MB/s, writing and reading. The file never has a name: whatever happens, nothing is left of it.
fn speed(folder: &Path) -> std::io::Result<(u64, u64)> {
    let mut f =
        fs::OpenOptions::new().read(true).write(true).mode(0o600).custom_flags(libc::O_TMPFILE | libc::O_DIRECT).open(folder)?;
    // Going past the memory of the system needs pieces aligned to a page. And that cannot be compressed.
    let mut room = vec![0u8; PIECE + 4096];
    let at = room.as_ptr().align_offset(4096);
    let piece = &mut room[at..at + PIECE];
    fs::File::open("/dev/urandom")?.read_exact(piece)?;
    let rate = |t: Instant| (SAMPLE as f64 / 1e6 / t.elapsed().as_secs_f64().max(0.001)).round() as u64;
    let start = Instant::now();
    for _ in 0..SAMPLE / PIECE {
        f.write_all(piece)?;
        if start.elapsed() > Duration::from_secs(30) {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
    }
    f.sync_all()?;
    let write = rate(start);
    f.rewind()?;
    let start = Instant::now();
    for _ in 0..SAMPLE / PIECE {
        f.read_exact(piece)?;
        if start.elapsed() > Duration::from_secs(30) {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
    }
    Ok((write, rate(start)))
}

/// What has to be the same before and after sleeping. The time it takes to come back is given to it by whoever compares.
pub fn moment() -> Value {
    let on = |kind| {
        let n = network(kind, if kind == 1 { 0x0200 } else { 0x0280 });
        items(&n["devices"]).filter(|d| d["connected"] == true).count()
    };
    let names: Vec<Value> = monitors().iter().map(|m| m["name"].clone()).collect();
    json!({
        "wired": on(1), "wifi": on(2), "outputs": sounds("sinks"), "inputs": sounds("sources"),
        "bluetooth": entries("/sys/class/bluetooth").len(), "screens": names, "services": services(),
    })
}

/// The cards that answer.
pub fn drawing() -> Value {
    let all = vulkan::gather();
    items(&all).filter(|c| c["ok"] == true && c["type"] != "processor").map(|c| c["name"].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(std::path::PathBuf);
    impl Dir {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let d = std::env::temp_dir().join(format!("liminal-check-{name}-{}", std::process::id()));
            for (f, t) in files {
                fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
                fs::write(d.join(f), t).unwrap();
            }
            Self(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_the_kernel_says() {
        let errors = "tpm tpm0: A TPM error (256) occurred\ntpm tpm0: A TPM error (300) occurred\n[drm:virtio_gpu_dequeue_ctrl_func [virtio_gpu]] *ERROR* response 0x1203 (command 0x105)";
        let warnings = format!("{errors}\nNVRM: Xid (PCI:0000:01:00): 79, GPU has fallen off the bus.\nACPI: button: x");
        let s = sort(&warnings, errors);
        assert_eq!(s["serious"].as_array().unwrap().len(), 1);
        assert_eq!(s["others"], json!(["tpm tpm0: A TPM error (256) occurred  (×2)"]));
        assert_eq!(s["machine"], 1);
        for l in [
            "amdgpu 0000:71:00.0: amdgpu: ring gfx_0.0.0 timeout, signaled seq=1",
            "nvme nvme0: I/O tag 5 (1005) QID 1 timeout, aborting",
            "Buffer I/O error on dev sda1, logical block 0",
            "INFO: task kworker/0:1 blocked for more than 122 seconds.",
            "mce: [Hardware Error]: Machine check events logged",
        ] {
            assert_eq!(sort(l, "")["serious"].as_array().unwrap().len(), 1, "{l}");
        }
        assert_eq!(sort("i8042: PNP: No PS/2 controller found.", "")["serious"], json!([]));
    }

    #[test]
    fn firmware_that_is_missing() {
        let log = "iwlwifi 0000:03:00.0: Direct firmware load for iwlwifi-gl-c0-fm-c0-100.ucode failed with error -2\n\
            iwlwifi 0000:03:00.0: loaded firmware version 98.3b8f3c2b.0 gl-c0-fm-c0-98.ucode\n\
            platform regulatory.0: Direct firmware load for regulatory.db failed with error -2\n\
            mt7925e 0000:04:00.0: Direct firmware load for mediatek/mt7925/WIFI_RAM_CODE.bin failed with error -2\n\
            mt7925e 0000:04:00.0: Direct firmware load for mediatek/mt7925/WIFI_RAM_CODE.bin failed with error -2\n\
            r8169 0000:05:00.0: Possible missing firmware rtl_nic/x.fw for module r8169";
        assert_eq!(firmware(log), ["mt7925e: mediatek/mt7925/WIFI_RAM_CODE.bin", "r8169: rtl_nic/x.fw"]);
    }

    #[test]
    fn batteries_and_sensors() {
        let d = Dir::new(
            "sys",
            &[
                ("p/BAT0/type", "Battery\n"),
                ("p/BAT0/capacity", "80\n"),
                ("p/BAT0/energy_full", "30000\n"),
                ("p/BAT0/energy_full_design", "60000\n"),
                ("p/BAT0/serial_number", "FICT0003\n"),
                ("p/hidpp_0/type", "Battery\n"),
                ("p/hidpp_0/scope", "Device\n"),
                ("p/AC/type", "Mains\n"),
                ("h/hwmon0/name", "k10temp\n"),
                ("h/hwmon0/temp1_input", "61250\n"),
                ("h/hwmon1/name", "nct6799\n"),
                ("h/hwmon1/temp2_input", "-62000\n"),
                ("h/hwmon1/fan1_input", "900\n"),
            ],
        );
        let b = battery(&d.0.join("p"));
        assert_eq!(b, json!([{"charge": 80.0, "health": 50.0, "status": ""}]));
        let s = sensors(&d.0.join("h"), &d.0.join("no"));
        assert_eq!(
            (&s["temperatures"], &s["hottest"], &s["where"], &s["fans"]),
            (&json!(1), &json!(61), &json!("k10temp"), &json!(1))
        );
        assert_eq!(battery(&d.0.join("no")), json!([]));
    }

    #[test]
    fn the_screen_hangs_from_its_card() {
        let d = Dir::new(
            "drm",
            &[
                ("pci/0000:01:00.0/x", ""),
                ("pci/0000:71:00.0/x", ""),
                ("drm/card0-HDMI-A-1/status", "disconnected\n"),
                ("drm/card1-DP-1/status", "connected\n"),
                ("drm/card1-DP-2/status", "disconnected\n"),
                ("drm/card1-Writeback-1/status", "unknown\n"),
                ("drm/card0/x", ""),
                ("drm/card1/x", ""),
            ],
        );
        for (card, slot) in [("card0", "0000:71:00.0"), ("card1", "0000:01:00.0")] {
            std::os::unix::fs::symlink(d.0.join("pci").join(slot), d.0.join("drm").join(card).join("device")).unwrap();
        }
        assert_eq!(connectors(&d.0.join("drm"), "0000:01:00.0"), (vec!["DP-1".to_owned()], 2));
        assert_eq!(connectors(&d.0.join("drm"), "0000:71:00.0"), (vec![], 1));
    }

    #[test]
    fn kinds_of_disk() {
        let luks = "/dev/mapper/liminal-root crypt 0\n/dev/nvme0n1p2 part 0\n/dev/nvme0n1 disk 0";
        assert_eq!((kind_of(luks), kind_of("/dev/sda2 part 1\n/dev/sda disk 1")), ("nvme", "hdd"));
        assert_eq!((kind_of("/dev/sda disk 0"), kind_of("/dev/vda disk 1"), kind_of("")), ("ssd", "virtual", ""));
    }

    #[test]
    fn the_sample_leaves_nothing() {
        let d = Dir::new("speed", &[("x", "")]);
        // Not every temporary folder allows it.
        if let Ok((w, r)) = speed(&d.0) {
            assert!(w > 0 && r > 0);
        }
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 1);
    }
}
