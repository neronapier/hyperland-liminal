//! Firmware of the board, the disks and what is plugged in. fwupd does the delicate part: it knows the devices, checks the
//! signatures and writes. Here, what the page shows, the download, keeping the computer awake meanwhile and how it ended.
use crate::{
    cli::{Command, flag},
    util::*,
};
use dbus::{
    arg::{PropMap, RefArg, Variant},
    blocking::LocalConnection,
    message::MatchRule,
};
use serde_json::{Value, json};
use sha2::Digest;
use std::{
    fs,
    io::{Read, Seek, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command as Program, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system firmware",
        about: "Aparatos con firmware actualizable, su versión y lo que hay nuevo, en JSON",
        options: &[
            flag(&["--refresh"], "antes, descarga la lista de LVFS si tiene más de un día"),
            flag(&["--force"], "la descarga aunque sea reciente"),
        ],
        run: |a| answer(&page(a.flag("--refresh"), a.flag("--force"))?),
        ..Command::BASE
    },
    Command {
        name: "system firmware watch",
        about: "La actualización en marcha, o cómo acabó la última; una línea cada vez que cambia",
        run: |_| watch(),
        ..Command::BASE
    },
    Command {
        name: "system firmware install",
        args: "<aparato> <versión>",
        about: "Actualiza un aparato; sigue aunque se cierre la ventana",
        run: |a| start(&a.rest[0], &a.rest[1]),
        ..Command::BASE
    },
    Command {
        name: "system firmware cancel",
        about: "Cancela la actualización, si aún está descargando",
        run: |_| write(&cancel_file(), "").map(|()| 0),
        ..Command::BASE
    },
    Command {
        name: "system firmware dismiss",
        about: "Olvida cómo acabó la última actualización",
        run: |_| dismiss(),
        ..Command::BASE
    },
    Command {
        name: "system firmware activate",
        args: "<aparato>",
        about: "Estrena una versión ya instalada que espera a que se le diga",
        run: |a| activate(&a.rest[0]),
        ..Command::BASE
    },
    Command {
        name: "system firmware reports",
        args: "<on|off>",
        about: "Envía o no a LVFS cómo acaba cada actualización",
        run: |a| reports(on_off(&a.rest[0])?),
        ..Command::BASE
    },
    Command {
        name: "system firmware notice",
        about: "Avisa de cómo acabó una actualización tras reiniciar y, una sola vez, de cada versión nueva",
        options: &[flag(&["--result"], "solo cómo acabó la que esperaba al reinicio")],
        needs: &["notify-send"],
        run: |a| notice(a.flag("--result")),
        ..Command::BASE
    },
    Command {
        name: "system firmware work",
        args: "<aparato> <versión>",
        about: "Hace el trabajo de «install», que es quien la llama",
        run: |a| work(&a.rest[0], &a.rest[1]),
        ..Command::BASE
    },
];

const SERVICE: &str = "org.freedesktop.fwupd";
/// The first call starts it, and with many devices it takes a while to look at them all.
const ASK: Duration = Duration::from_secs(90);
/// A dock has several parts, and each one takes minutes.
const INSTALL: Duration = Duration::from_secs(2 * 3600);
const DAY: u64 = 86_400;
/// More than any firmware takes up.
const MOST: u64 = 512 << 20;
/// After this long without receiving anything, the connection is lost.
const SILENCE: Duration = Duration::from_secs(60);
/// How long an update that has ended is worth telling about.
const RECENT: u64 = 1800;

/// What this interface knows how to do. fwupd does not offer what needs more. Sending reports is not here: it is optional.
const FEATURES: u64 = 1 << 2 // the instructions for afterwards
    | 1 << 4 // asks for something halfway, such as unplugging
    | 1 << 5 // warns about encrypted disks
    | 1 << 6 // says that it does not come from the manufacturer
    | 1 << 7 // says why it cannot be done now
    | 1 << 8 // asks for the password
    | 1 << 9;

/// Flags of a device.
mod is {
    pub const INTERNAL: u64 = 1;
    pub const UPDATABLE: u64 = 1 << 1;
    pub const REQUIRE_AC: u64 = 1 << 3;
    pub const SUPPORTED: u64 = 1 << 5;
    pub const NEEDS_REBOOT: u64 = 1 << 8;
    pub const NEEDS_SHUTDOWN: u64 = 1 << 17;
    pub const NEEDS_ACTIVATION: u64 = 1 << 20;
    pub const USABLE_DURING_UPDATE: u64 = 1 << 29;
    pub const INSTALL_ALL_RELEASES: u64 = 1 << 31;
    pub const UPDATABLE_HIDDEN: u64 = 1 << 37;
    pub const AFFECTS_FDE: u64 = 1 << 45;
    pub const ONLY_EXPLICIT: u64 = 1 << 51;
}

/// How an update ended, as fwupd counts it.
const SUCCESS: u64 = 2;
const FAILED: u64 = 3;
const NEEDS_REBOOT: u64 = 4;
const FAILED_TRANSIENT: u64 = 5;

/// Why something did not work: a word for the interface, which has the text in each language, and the detail.
#[derive(Debug, PartialEq)]
struct Failure(&'static str, String);

impl From<String> for Failure {
    fn from(text: String) -> Self {
        Failure("other", text)
    }
}

impl From<dbus::Error> for Failure {
    fn from(e: dbus::Error) -> Self {
        Failure(reason(e.name().unwrap_or_default()), e.message().unwrap_or_default().trim().to_owned())
    }
}

impl Failure {
    /// For the terminal.
    fn text(&self) -> String {
        match self.0 {
            "denied" => DENIED.into(),
            "missing" => "falta fwupd".into(),
            "programs" => "se están instalando programas".into(),
            "running" => "ya hay una actualización de firmware en marcha".into(),
            _ if self.1.is_empty() => format!("no se ha podido ({})", self.0),
            _ => self.1.clone(),
        }
    }
}

/// From the name of an error of fwupd, or of D-Bus.
fn reason(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "AcPowerRequired" => "power",
        "BatteryLevelTooLow" => "battery",
        "AuthFailed" | "PermissionDenied" | "AuthExpired" | "AccessDenied" | "NotAuthorized" => "denied",
        "SignatureInvalid" => "signature",
        "InvalidFile" | "InvalidData" => "file",
        "NotFound" | "NotReachable" => "gone",
        "NeedsUserAction" => "action",
        "AlreadyPending" => "pending",
        "Busy" => "busy",
        "Read" | "Write" | "TimedOut" => "write",
        "NotSupported" => "unsupported",
        "BrokenSystem" => "system",
        "NoReply" | "Timeout" | "ServiceUnknown" | "NameHasNoOwner" | "Disconnected" => "silent",
        _ if name.contains(".Error.Spawn.") => "silent",
        _ => "other",
    }
}

/// Why a device cannot be updated now. The first one that the user can do something about.
fn problem(bits: u64) -> &'static str {
    let all = [
        (4, "power"),
        (0, "battery"),
        (2, "device-battery"),
        (5, "lid"),
        (3, "pending"),
        (10, "in-use"),
        (11, "display"),
        (1, "unreachable"),
        (7, "license"),
        (14, "locked"),
        (9, "running"),
        (8, "inhibited"),
    ];
    match all.iter().find(|(bit, _)| bits & (1 << bit) != 0) {
        Some((_, name)) => name,
        None if bits != 0 => "other",
        None => "",
    }
}

struct Daemon(Bus);

impl Daemon {
    fn open() -> Result<Self, Failure> {
        if !installed() {
            return Err(Failure("missing", String::new()));
        }
        let d = Self(Bus::system()?);
        d.call::<_, ()>("SetFeatureFlags", (FEATURES,))?;
        Ok(d)
    }

    fn call<A: dbus::arg::AppendAll, R: dbus::arg::ReadAll>(&self, method: &str, args: A) -> Result<R, Failure> {
        self.waiting(ASK, method, args)
    }

    fn waiting<A: dbus::arg::AppendAll, R: dbus::arg::ReadAll>(
        &self,
        limit: Duration,
        method: &str,
        args: A,
    ) -> Result<R, Failure> {
        Ok(self.0.object(SERVICE, "/").attempt(limit, SERVICE, method, args)?)
    }

    fn list<A: dbus::arg::AppendAll>(&self, method: &str, args: A) -> Result<Vec<Value>, Failure> {
        let (all,): (Vec<PropMap>,) = self.call(method, args)?;
        Ok(all.iter().map(|m| json_of(m as &dyn RefArg)).collect())
    }

    /// New versions of a device, the newest first. There being none is not an error.
    fn upgrades(&self, device: &str) -> Vec<Value> {
        self.list("GetUpgrades", (device,)).unwrap_or_default()
    }

    fn device(&self, id: &str) -> Result<Value, Failure> {
        let found = self.list("GetDevices", ())?.into_iter().find(|d| d["DeviceId"] == id);
        found.ok_or_else(|| Failure("gone", "el aparato ya no está conectado".into()))
    }
}

fn installed() -> bool {
    Path::new("/usr/lib/fwupd/fwupd").exists()
}

fn bits(v: &Value) -> u64 {
    v["Flags"].as_u64().unwrap_or(0)
}

/// The version to install: the newest one, unless the device needs to go through all of them.
fn choose<'a>(device: &Value, releases: &'a [Value]) -> Option<&'a Value> {
    // Not older, nor blocked, nor of another branch.
    let mut fine = releases.iter().filter(|r| r["TrustFlags"].as_u64().unwrap_or(0) & (1 << 3 | 1 << 4 | 1 << 5 | 1 << 6) == 0);
    if bits(device) & is::INSTALL_ALL_RELEASES != 0 { fine.next_back() } else { fine.next() }
}

/// What the manufacturer says, in lines: `[text, whether it is an item of a list]`. It comes in a bit of XML.
fn notes(xml: &str) -> Vec<(String, bool)> {
    let whole = format!("<x>{xml}</x>");
    let Ok(doc) = roxmltree::Document::parse(&whole) else {
        // Better without marks than nothing.
        let mut inside = false;
        let plain = xml.chars().filter(|c| {
            inside = *c == '<' || inside && *c != '>';
            !inside && *c != '>'
        });
        let line = plain.collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        return if line.is_empty() { vec![] } else { vec![(line, false)] };
    };
    let lines = doc.descendants().filter(|n| n.has_tag_name("p") || n.has_tag_name("li") || n.is_text());
    let lines = lines.filter(|n| !n.is_text() || n.parent().is_some_and(|p| p.has_tag_name("x")));
    let text = |n: roxmltree::Node| {
        let all: String = n.descendants().filter(roxmltree::Node::is_text).filter_map(|t| t.text()).collect();
        all.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    lines.map(|n| (text(n), n.has_tag_name("li"))).filter(|l| !l.0.is_empty()).collect()
}

/// What kind of thing it is, to give it a picture and, to those of the board, a name that is understood.
fn kind(device: &Value) -> &'static str {
    let plugin = device["Plugin"].as_str().unwrap_or_default();
    let icon = device["Icon"][0].as_str().unwrap_or_default();
    match plugin {
        "uefi_capsule" if device["Name"] == "System Firmware" => "board",
        "uefi_dbx" | "uefi_db" | "uefi_kek" | "uefi_pk" | "uefi_sbat" => "secure-boot",
        "nvme" | "ata" | "scsi" | "emmc" => "disk",
        "thunderbolt" => "dock",
        "cpu" => "chip",
        _ if icon.starts_with("drive") => "disk",
        _ if icon.contains("dock") || icon == "thunderbolt" => "dock",
        _ if icon.starts_with("camera") => "camera",
        _ if icon.contains("keyboard") => "keyboard",
        _ if icon.contains("mouse") || icon.contains("touchpad") => "mouse",
        _ if icon.contains("display") => "display",
        _ if icon.starts_with("audio") || icon.contains("headset") => "audio",
        _ if icon.starts_with("network") || icon.starts_with("modem") => "network",
        _ if icon.contains("usb") => "usb",
        _ if icon.contains("bluetooth") => "bluetooth",
        _ if icon.contains("battery") => "battery",
        _ => "chip",
    }
}

/// One line of the page. None if there is nothing to say about it: it is not updated from here.
fn row(device: &Value, releases: &[Value]) -> Option<Value> {
    let flags = bits(device);
    let has = |f: u64| flags & f != 0;
    if !has(is::UPDATABLE | is::UPDATABLE_HIDDEN) {
        return None;
    }
    let release = choose(device, releases);
    let problem = problem(device["Problems"].as_u64().unwrap_or(0));
    let waiting = device["UpdateState"] == NEEDS_REBOOT || problem == "pending";
    let state = if waiting {
        if has(is::NEEDS_SHUTDOWN) { "shutdown" } else { "restart" }
    } else if has(is::NEEDS_ACTIVATION) {
        "activate"
    } else if release.is_some() {
        "update"
    } else if has(is::SUPPORTED) {
        "current"
    } else {
        return None;
    };
    let kind = kind(device);
    let release = release.map(|r| {
        json!({
            "version": r["Version"], "date": r["Created"], "urgency": r["Urgency"].as_u64().unwrap_or(0),
            "seconds": r["InstallDuration"].as_u64().unwrap_or(0), "vendor": r["Vendor"], "url": r["Homepage"],
            "community": r["TrustFlags"].as_u64().unwrap_or(0) & 1 << 7 != 0,
            "notes": notes(r["Description"].as_str().unwrap_or_default()),
        })
    });
    Some(json!({
        "id": device["DeviceId"], "name": device["Name"], "vendor": device["Vendor"], "version": device["Version"], "kind": kind,
        "state": state, "problem": if waiting { "" } else { problem }, "release": release,
        "internal": has(is::INTERNAL), "power": has(is::REQUIRE_AC), "restarts": has(is::NEEDS_REBOOT), "shutdown": has(is::NEEDS_SHUTDOWN),
        "usable": has(is::USABLE_DURING_UPDATE), "explicit": has(is::ONLY_EXPLICIT),
        // What the board measures before starting changes, and with it the key that the chip gives.
        "unlocks": has(is::AFFECTS_FDE) || kind == "secure-boot" || device["Plugin"] == "uefi_capsule",
    }))
}

/// Whether some disk is encrypted by Windows: `lsblk -J -o FSTYPE`.
fn bitlocker(disks: &Value) -> bool {
    items(&disks["blockdevices"]).any(|d| {
        d["fstype"].as_str().is_some_and(|f| f.eq_ignore_ascii_case("bitlocker"))
            || bitlocker(&json!({ "blockdevices": d["children"] }))
    })
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn secure_boot() -> bool {
    let file = "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";
    fs::read(file).is_ok_and(|v| v.get(4) == Some(&1))
}

/// Everything in the page.
fn look(d: &Daemon) -> Result<Value, Failure> {
    let (mut rows, mut others) = (vec![], vec![]);
    let secure = secure_boot();
    for device in d.list("GetDevices", ())? {
        let updatable = bits(&device) & (is::UPDATABLE | is::UPDATABLE_HIDDEN) != 0;
        let id = device["DeviceId"].as_str().unwrap_or_default();
        let releases = if updatable { d.upgrades(id) } else { vec![] };
        match row(&device, &releases) {
            // Those keys do nothing while it is turned off, and changing them makes Windows ask for the one of its disk.
            Some(r) if r["kind"] == "secure-boot" && !secure => {}
            Some(r) => rows.push(r),
            None if device["Name"].is_string() => {
                others.push(json!({ "name": device["Name"], "vendor": device["Vendor"], "version": device["Version"], "kind": kind(&device) }));
            }
            None => {}
        }
    }
    let order = |r: &Value| match r["state"].as_str() {
        Some("restart" | "shutdown" | "activate") => 0,
        Some("update") => 1,
        _ => 2,
    };
    rows.sort_by_key(|r| (order(r), r["internal"] == false));
    let remotes = d.list("GetRemotes", ())?;
    let main = remotes.iter().find(|r| r["RemoteId"] == "lvfs");
    let made = |r: &Value| r["ModificationTime"].as_u64().filter(|t| (1..u64::MAX).contains(t));
    let disks = output("lsblk", &["-J", "-o", "FSTYPE"]).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    Ok(json!({
        "installed": true, "busy": false, "devices": rows, "others": others, "checked": main.and_then(made),
        "bitlocker": bitlocker(&disks), "reports": main.is_some_and(|r| r["AutomaticReports"] == true),
    }))
}

fn page(refresh: bool, force: bool) -> Res<Value> {
    if !installed() {
        return Ok(json!({ "installed": false, "devices": [], "others": [] }));
    }
    // It would not answer until it ends.
    if working() || writing() {
        let mut v = read_json(&known_file()).unwrap_or_else(|| json!({ "installed": true, "devices": [], "others": [] }));
        v["busy"] = true.into();
        return Ok(v);
    }
    let d = Daemon::open().map_err(|e| e.text())?;
    let offline = refresh && !renew(force);
    let mut v = look(&d).map_err(|e| e.text())?;
    write_json(&known_file(), &v)?;
    settle(&d, &v);
    v["result"] = remembered()["result"].clone();
    v["offline"] = offline.into();
    // Whoever has seen it here does not need to be told.
    remember(|m| m["told"] = json!(offers(&v)));
    Ok(v)
}

/// Downloads the list again. fwupd decides if it is time, and checks who signs it.
fn renew(force: bool) -> bool {
    let mut c = Program::new("fwupdmgr");
    c.args(["refresh", "--json"])
        .args(force.then_some("--force"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // 2: there was nothing to do.
    run_for(Duration::from_secs(120), &mut c).is_ok_and(|d| matches!(d.status.code(), Some(0 | 2)))
}

/// The last thing that was seen, for whoever cannot wait for fwupd to start.
fn known_file() -> PathBuf {
    cache().join("liminal/firmware.json")
}

/// How many devices had something new the last time.
pub fn known() -> usize {
    let v = if installed() { read_json(&known_file()).unwrap_or_default() } else { Value::Null };
    offers(&v).len()
}

/// `device version`, of those that are offered.
fn offers(v: &Value) -> Vec<String> {
    let new = items(&v["devices"]).filter(|d| d["state"] == "update" && d["explicit"] != true);
    new.map(|d| format!("{} {}", d["id"].as_str().unwrap_or_default(), d["release"]["version"].as_str().unwrap_or_default()))
        .collect()
}

// What has to survive a restart: `pending`, an update that ends while starting; `result`, how it went, until the user
// closes it; `told`, the versions already notified; `asked`, when.

fn memory_file() -> PathBuf {
    state().join("liminal/firmware.json")
}

fn remembered() -> Value {
    read_json(&memory_file()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

fn remember(change: impl FnOnce(&mut Value)) {
    let _turn = lock("firmware-memory");
    let old = remembered();
    let mut new = old.clone();
    change(&mut new);
    if new != old {
        // Not being able to note it down is no reason to stop.
        let _ = write_json(&memory_file(), &new);
    }
}

fn boot() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_owned()
}

/// How the update that was waiting for a restart has ended. None if it is still not known.
fn outcome(pending: &Value, boot: &str, device: Option<&Value>) -> Option<Value> {
    if !pending.is_object() || pending["boot"] == boot {
        return None;
    }
    // Something that is unplugged does not say how it went.
    let device = device?;
    let failed = [FAILED, FAILED_TRANSIENT].iter().any(|s| device["UpdateState"] == *s);
    let ok = !failed && (device["Version"] == pending["version"] || device["UpdateState"] == SUCCESS);
    let detail = if ok { "" } else { device["UpdateError"].as_str().unwrap_or_default() };
    Some(json!({ "ok": ok, "name": pending["name"], "kind": pending["kind"], "version": pending["version"], "detail": detail }))
}

/// Notes down how it went, if there was an update waiting for the restart.
fn settle(d: &Daemon, seen: &Value) {
    let pending = &remembered()["pending"];
    if !pending.is_object() || pending["boot"] == boot() {
        return;
    }
    let devices = d.list("GetDevices", ()).unwrap_or_default();
    // Its identity can change with the version.
    let same = |key: &str, of: &str| devices.iter().find(|d| d[key].is_string() && d[key] == pending[of]);
    let Some(result) = outcome(pending, &boot(), same("DeviceId", "id").or_else(|| same("Name", "name"))) else { return };
    remember(|m| {
        m["pending"] = Value::Null;
        m["result"] = result;
    });
    if seen["reports"] == true {
        send_report();
    }
}

/// Only with permission: see `reports`.
fn send_report() {
    quiet_for(Duration::from_secs(60), "fwupdmgr", &["report-history", "--assume-yes", "--json"]);
}

fn reports(on: bool) -> Res<i32> {
    let d = Daemon::open().map_err(|e| e.text())?;
    // It waits for the password.
    let args = ("lvfs", "AutomaticReports", if on { "true" } else { "false" });
    d.waiting::<_, ()>(Duration::from_secs(300), "ModifyRemote", args).map_err(|e| e.text())?;
    Ok(0)
}

fn activate(device: &str) -> Res<i32> {
    let d = Daemon::open().map_err(|e| e.text())?;
    d.waiting::<_, ()>(Duration::from_secs(600), "Activate", (device,)).map_err(|e| e.text())?;
    Ok(0)
}

fn dismiss() -> Res<i32> {
    remember(|m| m["result"] = Value::Null);
    if !working() {
        let _ = fs::remove_file(job_file());
    }
    Ok(0)
}

/// Whether firmware is being written, by us or by any other program: turning the computer off now could leave a device
/// useless. It is asked to logind because fwupd does not answer meanwhile.
pub fn writing() -> bool {
    type Held = (String, String, String, String, u32, u32);
    let Ok(bus) = Bus::system() else { return false };
    let logind = bus.object("org.freedesktop.login1", "/org/freedesktop/login1");
    let all = logind.attempt::<_, (Vec<Held>,)>(Duration::from_secs(5), "org.freedesktop.login1.Manager", "ListInhibitors", ());
    all.is_ok_and(|(all,)| all.iter().any(|(_, who, why, mode, ..)| mode == "block" && (who == FWUPD || who == US && why == WHY)))
}

const FWUPD: &str = "fwupd";
const US: &str = "Liminal OS";
const WHY: &str = "Updating firmware";

/// While the answer is alive, the computer neither sleeps nor turns off.
fn hold() -> Result<OwnedFd, Failure> {
    let bus = Bus::system()?;
    let logind = bus.object("org.freedesktop.login1", "/org/freedesktop/login1");
    let what = "shutdown:sleep:idle:handle-power-key:handle-suspend-key:handle-hibernate-key:handle-lid-switch";
    let held: Result<(OwnedFd,), _> = logind.attempt(ASK, "org.freedesktop.login1.Manager", "Inhibit", (what, US, WHY, "block"));
    held.map(|h| h.0).map_err(|e| Failure("awake", e.message().unwrap_or_default().to_owned()))
}

fn job_file() -> PathBuf {
    runtime_file("firmware.json")
}

fn cancel_file() -> PathBuf {
    runtime_file("firmware.cancel")
}

fn turn() -> Res<fs::File> {
    let path = runtime_file("firmware.lock");
    fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| fail(&path, e))
}

fn working() -> bool {
    turn().is_ok_and(|f| f.try_lock().is_err())
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The update in progress, or how the last one ended.
fn job() -> Value {
    let Some(mut job) = read_json(&job_file()) else { return Value::Null };
    if job["state"] == "running" {
        if !working() {
            job["state"] = "failed".into();
            job["error"] = "interrupted".into();
        }
        return job;
    }
    if now_seconds().saturating_sub(job["ended"].as_u64().unwrap_or(0)) < RECENT { job } else { Value::Null }
}

fn watch() -> Res<i32> {
    let mut last = None;
    loop {
        let now = job();
        if last.as_ref() != Some(&now) {
            println!("{now}");
            last = Some(now);
        }
        // Nobody is reading any more.
        let mut out = libc::pollfd { fd: std::io::stdout().as_raw_fd(), events: 0, revents: 0 };
        // SAFETY: a single valid entry.
        if unsafe { libc::poll(&mut out, 1, 250) } > 0 {
            return Ok(0);
        }
    }
}

/// Between one step of the bar and the next.
const PAUSE: Duration = Duration::from_millis(200);

/// What the interface shows.
struct Report {
    value: Value,
    last: Instant,
}

impl Report {
    fn set(&mut self, changes: Value) {
        if let (Some(v), Value::Object(new)) = (self.value.as_object_mut(), changes) {
            v.extend(new);
        }
        self.last = Instant::now();
        // Not being able to say it is no reason to stop.
        let _ = write(&job_file(), self.value.to_string());
    }

    fn progress(&mut self, part: f64) {
        if self.last.elapsed() > PAUSE {
            self.set(json!({ "progress": (part.clamp(0.0, 1.0) * 1000.0).round() / 1000.0 }));
        }
    }
}

/// Leaves someone working on it, who does not depend on the window.
fn start(device: &str, version: &str) -> Res<i32> {
    let turn = turn()?;
    if turn.try_lock().is_err() || writing() {
        return Err(Failure("running", String::new()).text());
    }
    let _ = fs::remove_file(cancel_file());
    let known = read_json(&known_file()).unwrap_or_default();
    let row = items(&known["devices"]).find(|d| d["id"] == device).cloned().unwrap_or_default();
    let mut report = Report { value: json!({}), last: Instant::now() };
    report.set(json!({
        "id": now_seconds(), "device": device, "name": row["name"], "kind": row["kind"], "version": version, "old": row["version"],
        "state": "running", "step": "prepare", "progress": 0, "cancellable": false,
    }));
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Program::new(me);
    // The turn goes with it, and nobody can see it free in between.
    c.args(["system", "firmware", "work", "--", device, version]).stdin(turn).stdout(Stdio::null()).stderr(Stdio::null());
    c.process_group(0).spawn().map_err(|e| format!("liminal: {e}"))?;
    Ok(0)
}

fn work(device: &str, version: &str) -> Res<i32> {
    // Closing the window or the session does not stop it.
    for s in [libc::SIGHUP, libc::SIGINT, libc::SIGPIPE] {
        // SAFETY: ignoring a signal has no conditions.
        unsafe { libc::signal(s, libc::SIG_IGN) };
    }
    let value = read_json(&job_file()).filter(|j| j["device"] == device).ok_or("lo tiene que llamar «install»")?;
    let report = Arc::new(Mutex::new(Report { value, last: Instant::now() }));
    let done = update(device, version, &report);
    let mut r = report.lock().map_err(|e| e.to_string())?;
    let end = json!({ "ended": now_seconds(), "cancellable": false, "request": null });
    r.set(end);
    match done {
        Ok(after) => {
            r.set(after);
            r.set(json!({ "state": "done", "progress": 1 }));
            Ok(0)
        }
        Err(Failure(code, detail)) => {
            r.set(json!({ "state": if code == "cancelled" { "cancelled" } else { "failed" }, "error": code, "detail": detail }));
            Ok(1)
        }
    }
}

fn say(report: &Mutex<Report>, changes: Value) {
    if let Ok(mut r) = report.lock() {
        r.set(changes);
    }
}

fn update(id: &str, version: &str, report: &Arc<Mutex<Report>>) -> Result<Value, Failure> {
    let free = || if super::super::apps::busy() { Err(Failure("programs", String::new())) } else { Ok(()) };
    free()?;
    let d = Daemon::open()?;
    let device = d.device(id)?;
    let problem = problem(device["Problems"].as_u64().unwrap_or(0));
    if !problem.is_empty() {
        return Err(Failure(problem, device["UpdateError"].as_str().unwrap_or_default().to_owned()));
    }
    let releases = d.upgrades(id);
    let release = choose(&device, &releases).filter(|r| r["Version"] == version);
    let release = release.ok_or_else(|| Failure("changed", format!("ya no se ofrece la versión {version}")))?;
    let mut file = download(release, report)?;
    say(report, json!({ "step": "install", "cancellable": false, "progress": 0 }));
    // From here on, the computer stays on until the end.
    let _awake = hold()?;
    free()?;
    let over = Arc::new(AtomicBool::new(false));
    let listener = {
        let (report, over) = (report.clone(), over.clone());
        std::thread::spawn(move || listen(&report, &over))
    };
    file.rewind().map_err(|e| e.to_string())?;
    let mut options = PropMap::new();
    options.insert("reason".into(), Variant(Box::new("user-action".to_owned())));
    if let Some(name) = release["Filename"].as_str() {
        options.insert("filename".into(), Variant(Box::new(name.to_owned())));
    }
    let done = d.waiting::<_, ()>(INSTALL, "Install", (id, OwnedFd::from(file), options));
    over.store(true, Relaxed);
    let _ = listener.join();
    done?;
    // Some come back with another identity: it is no longer there, and it is fine.
    let after = d.device(id).unwrap_or_default();
    let has = |f: u64| bits(&after) & f != 0;
    let waiting = after["UpdateState"] == NEEDS_REBOOT || has(is::NEEDS_REBOOT | is::NEEDS_SHUTDOWN);
    if waiting {
        let pending = json!({ "id": id, "name": device["Name"], "kind": kind(&device), "version": version, "boot": boot() });
        remember(|m| {
            m["pending"] = pending;
            m["result"] = Value::Null;
        });
    }
    // The page asks again, but it may be closed.
    if let Ok(seen) = look(&d) {
        let _ = write_json(&known_file(), &seen);
        if seen["reports"] == true && !waiting {
            send_report();
        }
    }
    Ok(json!({
        "restart": waiting && !has(is::NEEDS_SHUTDOWN), "shutdown": waiting && has(is::NEEDS_SHUTDOWN), "activate": has(is::NEEDS_ACTIVATION),
        "message": after["UpdateMessage"],
    }))
}

/// The file of a version, in memory and already checked. fwupd checks the signature again.
fn download(release: &Value, report: &Mutex<Report>) -> Result<fs::File, Failure> {
    let mut why = Failure("offline", String::new());
    let known = |a: &&str| a.starts_with("https://") || a.starts_with("file:///");
    for address in items(&release["Locations"]).filter_map(Value::as_str).filter(known) {
        match fetch(address, report) {
            Ok(f) if matches(&f.1, release["Checksum"].as_str().unwrap_or_default()) => return Ok(f.0),
            Ok(_) => why = Failure("file", "la suma no coincide".into()),
            Err(e) if e.0 == "cancelled" => return Err(e),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// SHA-1 and SHA-256, in hexadecimal.
type Sums = [String; 2];

/// What arrives from whoever reads the file: first how much it takes, and then it, in pieces.
enum Piece {
    Size(u64),
    Data(Vec<u8>),
}

fn read(address: &str, to: &SyncSender<Result<Piece, Failure>>) -> Result<(), Failure> {
    let offline = |e: String| Failure("offline", e);
    let mut answer;
    // The size that comes in the list is that of what is written, not that of the file.
    let size;
    let mut from: Box<dyn Read> = if let Some(path) = address.strip_prefix("file://") {
        let f = fs::File::open(path).map_err(|e| Failure("file", fail(Path::new(path), e)))?;
        size = f.metadata().map_or(0, |m| m.len());
        Box::new(f)
    } else {
        answer = http(1800).get(address).call().map_err(|e| offline(net(address)(e)))?;
        size = answer.body().content_length().unwrap_or(0);
        Box::new(answer.body_mut().with_config().limit(MOST).reader())
    };
    // Nobody listens any more if it was cancelled.
    let gone = |_| Failure("cancelled", String::new());
    to.send(Ok(Piece::Size(size))).map_err(gone)?;
    loop {
        let mut piece = vec![0; 1 << 16];
        let n = from.read(&mut piece).map_err(|e| offline(e.to_string()))?;
        if n == 0 {
            return Ok(());
        }
        piece.truncate(n);
        to.send(Ok(Piece::Data(piece))).map_err(gone)?;
    }
}

fn fetch(address: &str, report: &Mutex<Report>) -> Result<(fs::File, Sums), Failure> {
    // Without a name: nobody can change it between checking it and using it, and it goes away by itself.
    // SAFETY: a valid C string; the descriptor, new and only ours, is checked before owning it.
    let mut file = unsafe {
        let fd = libc::memfd_create(c"liminal-firmware".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return Err(std::io::Error::last_os_error().to_string().into());
        }
        fs::File::from_raw_fd(fd)
    };
    let (mut old, mut new) = (sha1::Sha1::new(), sha2::Sha256::new());
    let (mut got, mut size, mut heard) = (0, 0, Instant::now());
    say(report, json!({ "step": "download", "cancellable": true, "progress": 0, "got": 0, "total": 0 }));
    // Apart, so that a connection that says nothing can also be cancelled.
    let (to, from) = sync_channel(16);
    let address = address.to_owned();
    std::thread::spawn(move || {
        if let Err(e) = read(&address, &to) {
            let _ = to.send(Err(e));
        }
    });
    loop {
        if cancel_file().exists() {
            return Err(Failure("cancelled", String::new()));
        }
        let piece = match from.recv_timeout(Duration::from_millis(200)) {
            Ok(piece) => piece?,
            Err(RecvTimeoutError::Timeout) if heard.elapsed() < SILENCE => continue,
            Err(RecvTimeoutError::Timeout) => return Err(Failure("offline", "el servidor ha dejado de responder".into())),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        heard = Instant::now();
        match piece {
            Piece::Size(n) => {
                size = n;
                say(report, json!({ "total": size }));
            }
            Piece::Data(piece) => {
                got += piece.len() as u64;
                if got > MOST {
                    return Err(Failure("file", "el archivo es demasiado grande".into()));
                }
                old.update(&piece);
                new.update(&piece);
                file.write_all(&piece).map_err(|e| e.to_string())?;
                if let Ok(mut r) = report.lock() {
                    r.value["got"] = got.into();
                    r.progress(if size > 0 { got as f64 / size as f64 } else { 0.0 });
                }
            }
        }
    }
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    Ok((file, [hex(&old.finalize()), hex(&new.finalize())]))
}

/// `wanted` is a list with commas, of several kinds. The best of those that are known has to be right.
fn matches(sums: &Sums, wanted: &str) -> bool {
    let of = |size: usize| wanted.split(',').map(str::trim).find(|w| w.len() == size);
    match (of(64), of(40)) {
        (Some(w), _) => w.eq_ignore_ascii_case(&sums[1]),
        (None, Some(w)) => w.eq_ignore_ascii_case(&sums[0]),
        (None, None) => false,
    }
}

/// What fwupd tells while it works: how far it is, and if the user has to do something.
fn listen(report: &Mutex<Report>, over: &AtomicBool) {
    let Ok(conn) = LocalConnection::new_system() else { return };
    let heard = Arc::new(Mutex::new(vec![]));
    let rule = |i: &'static str, m: &'static str| MatchRule::new_signal(i, m).with_sender(SERVICE);
    let to = heard.clone();
    let changed =
        conn.add_match(rule("org.freedesktop.DBus.Properties", "PropertiesChanged"), move |(_, new): (String, PropMap), _, _| {
            to.lock().is_ok_and(|mut h| {
                h.push(json_of(&new as &dyn RefArg));
                true
            })
        });
    let to = heard.clone();
    let asked = conn.add_match(rule(SERVICE, "DeviceRequest"), move |(what,): (PropMap,), _, _| {
        to.lock().is_ok_and(|mut h| {
            h.push(json!({ "request": json_of(&what as &dyn RefArg) }));
            true
        })
    });
    if changed.is_err() || asked.is_err() {
        return;
    }
    let mut told = Progress::default();
    let mut shown = 0.0;
    while !over.load(Relaxed) {
        let _ = conn.process(Duration::from_millis(100));
        for v in heard.lock().map(|mut h| std::mem::take(&mut *h)).unwrap_or_default() {
            match v.get("request") {
                Some(r) => {
                    told.asking = true;
                    say(report, json!({ "request": request(r) }));
                }
                None => told.hear(&v),
            }
        }
        // There are thousands of them, and the last one counts as much as the rest.
        if told.most != shown
            && let Ok(mut r) = report.lock()
            && r.last.elapsed() > PAUSE
        {
            shown = told.most;
            r.progress(shown);
        }
        if !told.asking {
            let asked = report.lock().is_ok_and(|r| !r.value["request"].is_null());
            if asked {
                say(report, json!({ "request": null }));
            }
        }
    }
}

/// `{ id, message }`: what the user has to do. The interface has its own text for the usual ones.
fn request(r: &Value) -> Value {
    let id = r["AppstreamId"].as_str().unwrap_or_default().rsplit('.').next().unwrap_or_default();
    json!({ "id": id, "message": r["UpdateMessage"].as_str().unwrap_or_default() })
}

/// Status of fwupd while the user has to do something.
const WAITING_FOR_USER: u64 = 14;

/// fwupd counts some parts again from zero, and starts with what was left of the previous job. This only goes forward.
#[derive(Default)]
struct Progress {
    begun: bool,
    asking: bool,
    /// From 0 to 1.
    most: f64,
}

impl Progress {
    fn hear(&mut self, v: &Value) {
        if let Some(status) = v["Status"].as_u64() {
            self.asking = status == WAITING_FOR_USER;
        }
        let Some(part) = v["PercentageFull"].as_f64().or_else(|| v["Percentage"].as_f64()) else { return };
        self.begun |= part < 100.0;
        if self.begun {
            self.most = self.most.max(part.clamp(0.0, 100.0) / 100.0);
        }
    }
}

/// At the start of the session and when looking for updates. It waits for the answer to the notification.
fn notice(only_result: bool) -> Res<i32> {
    // In the session of the installation medium there is nothing to keep up to date.
    if !installed() || Path::new("/run/archiso").exists() || working() || writing() {
        return Ok(0);
    }
    let memory = remembered();
    let ended = memory["pending"].is_object() && memory["pending"]["boot"] != boot();
    let asked = memory["asked"].as_u64().unwrap_or(0);
    // With the clock set back it would never ask again.
    if !ended && (only_result || now_seconds().checked_sub(asked).is_some_and(|t| t < DAY)) {
        return Ok(0);
    }
    let d = Daemon::open().map_err(|e| e.text())?;
    if !only_result && renew(false) {
        remember(|m| m["asked"] = now_seconds().into());
    }
    let seen = look(&d).map_err(|e| e.text())?;
    write_json(&known_file(), &seen)?;
    settle(&d, &seen);
    let result = remembered()["result"].clone();
    let told: Vec<&str> = items(&memory["told"]).filter_map(Value::as_str).collect();
    let offers = offers(&seen);
    let new: Vec<&Value> = items(&seen["devices"])
        .filter(|d| {
            offers
                .iter()
                .any(|o| Some(o.split(' ').next().unwrap_or_default()) == d["id"].as_str() && !told.contains(&o.as_str()))
        })
        .collect();
    let (urgency, title, text) = if ended && result.is_object() {
        let name = name(&result);
        let version = result["version"].as_str().unwrap_or_default();
        if result["ok"] == true {
            ("normal", tr("Firmware updated"), tr("%1 now has version %2.").replace("%1", &name).replace("%2", version))
        } else {
            let text = tr("%1 keeps the version it had and goes on working. Open the page to see why.").replace("%1", &name);
            ("critical", tr("The firmware could not be updated"), text)
        }
    } else if let ([first, rest @ ..], false) = (&new[..], only_result) {
        remember(|m| m["told"] = json!(offers));
        let names = [name(first)].into_iter().chain(rest.iter().map(|d| name(d))).collect::<Vec<_>>().join(", ");
        ("normal", tr("There is new firmware"), tr("For: %1. You can install it when it suits you.").replace("%1", &names))
    } else {
        return Ok(0);
    };
    let mut c = Program::new("notify-send");
    let open = format!("--action=open={}", tr("Open"));
    c.args(["-u", urgency, "-i", "umbra", "-a", &tr("Settings"), &open, "--", &title, &text]);
    let answer = run_for(Duration::from_secs(3600), c.stdout(Stdio::piped()).stdin(Stdio::null()))?;
    if String::from_utf8_lossy(&answer.stdout).trim() == "open" {
        return super::super::launch::window("settings.qml", "settings", "LIMINAL_SETTINGS_PAGE", "firmware");
    }
    Ok(0)
}

/// As the page calls it.
fn name(device: &Value) -> String {
    match device["kind"].as_str() {
        Some("board") => tr("Board (BIOS/UEFI)"),
        Some("secure-boot") => tr("Secure Boot: %1").replace("%1", device["name"].as_str().unwrap_or_default()),
        _ => device["name"].as_str().unwrap_or_default().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str, trust: u64) -> Value {
        json!({ "Version": version, "TrustFlags": trust, "Description": "<p>Mejora.</p>", "Urgency": 3 })
    }

    fn device(flags: u64) -> Value {
        json!({ "DeviceId": "abc", "Name": "Webcam", "Version": "1.0", "Flags": flags, "Plugin": "test", "Icon": ["camera-web"] })
    }

    #[test]
    fn the_newest_version_that_can_be_installed_is_offered() {
        let all = [release("4", 1 << 4), release("3", 1 << 2), release("2", 1 << 2)];
        assert_eq!(choose(&device(0), &all).unwrap()["Version"], "3");
        // It has to go through all of them.
        assert_eq!(choose(&device(is::INSTALL_ALL_RELEASES), &all).unwrap()["Version"], "2");
        // Older, blocked by the administrator, of another branch.
        assert!(choose(&device(0), &[release("1", 1 << 3), release("2", 1 << 5), release("3", 1 << 6)]).is_none());
        assert!(choose(&device(0), &[]).is_none());
    }

    #[test]
    fn each_device_is_in_its_state() {
        let state = |flags, new: &[Value]| row(&device(flags), new).map(|r| r["state"].as_str().unwrap().to_owned());
        let new = [release("2", 1 << 2)];
        assert_eq!(state(is::SUPPORTED, &new), None);
        assert_eq!(state(is::UPDATABLE, &[]), None);
        assert_eq!(state(is::UPDATABLE | is::SUPPORTED, &[]).unwrap(), "current");
        assert_eq!(state(is::UPDATABLE, &new).unwrap(), "update");
        // Hidden while something prevents it: it is told, with the reason.
        let mut lying = device(is::UPDATABLE_HIDDEN);
        lying["Problems"] = (1 << 4).into();
        let seen = row(&lying, &new).unwrap();
        assert_eq!((seen["state"].as_str(), seen["problem"].as_str()), (Some("update"), Some("power")));
        let mut waiting = device(is::UPDATABLE_HIDDEN | is::NEEDS_REBOOT);
        waiting["Problems"] = (1 << 3).into();
        waiting["UpdateState"] = NEEDS_REBOOT.into();
        let seen = row(&waiting, &[]).unwrap();
        assert_eq!((seen["state"].as_str(), seen["problem"].as_str()), (Some("restart"), Some("")));
        waiting["Flags"] = (is::UPDATABLE | is::NEEDS_SHUTDOWN).into();
        assert_eq!(row(&waiting, &[]).unwrap()["state"], "shutdown");
    }

    #[test]
    fn what_can_be_solved_is_told_first() {
        assert_eq!(problem(0), "");
        assert_eq!(problem(1 << 4 | 1 << 8), "power");
        assert_eq!(problem(1 << 5), "lid");
        assert_eq!(problem(1 << 40), "other");
    }

    #[test]
    fn notes_lose_their_marks() {
        let xml = "<p>Corrige  dos\n fallos.</p><ul><li>Uno &amp; medio</li><li></li><li>El <em>otro</em></li></ul>";
        let told = [("Corrige dos fallos.", false), ("Uno & medio", true), ("El otro", true)];
        assert_eq!(notes(xml), told.map(|(t, l)| (t.to_owned(), l)));
        assert_eq!(notes("Sin marcas"), [("Sin marcas".to_owned(), false)]);
        // Badly written.
        assert_eq!(notes("<p>Algo <b>roto & mal</p>"), [("Algo roto & mal".to_owned(), false)]);
        assert!(notes("").is_empty());
    }

    #[test]
    fn errors_have_a_word() {
        let code = |n: &str| reason(&format!("org.freedesktop.fwupd.{n}"));
        assert_eq!(code("AcPowerRequired"), "power");
        assert_eq!(code("SignatureInvalid"), "signature");
        assert_eq!(code("Internal"), "other");
        assert_eq!(reason("org.freedesktop.DBus.Error.AccessDenied"), "denied");
        assert_eq!(reason("org.freedesktop.DBus.Error.Spawn.ChildExited"), "silent");
        assert_eq!(reason(""), "other");
    }

    #[test]
    fn a_file_that_is_not_the_one_expected_is_not_used() {
        let sums = ["a".repeat(40), "b".repeat(64)];
        assert!(matches(&sums, &"B".repeat(64)));
        assert!(matches(&sums, &format!("{},{}", "a".repeat(40), "b".repeat(64))));
        assert!(matches(&sums, &"a".repeat(40)));
        // The weak one is right and the strong one is not.
        assert!(!matches(&sums, &format!("{},{}", "a".repeat(40), "c".repeat(64))));
        assert!(!matches(&sums, ""));
        assert!(!matches(&sums, "abc"));
    }

    #[test]
    fn progress_only_goes_forward() {
        let mut p = Progress::default();
        // What was left of the previous one.
        p.hear(&json!({ "Percentage": 100 }));
        assert_eq!(p.most, 0.0);
        p.hear(&json!({ "Percentage": 40, "Status": 14 }));
        assert!(p.asking);
        p.hear(&json!({ "Percentage": 5, "Status": 5 }));
        assert_eq!((p.most, p.asking), (0.4, false));
        p.hear(&json!({ "Percentage": 60, "PercentageFull": 62.5 }));
        assert_eq!(p.most, 0.625);
    }

    #[test]
    fn after_restarting_it_is_known_how_it_went() {
        let pending = json!({ "id": "abc", "name": "Placa", "kind": "board", "version": "2.0", "boot": "ayer" });
        let now = |v: &str, state: u64| json!({ "Version": v, "UpdateState": state, "UpdateError": "fallo" });
        assert_eq!(outcome(&Value::Null, "hoy", Some(&now("2.0", 2))), None);
        // It has not been restarted yet, or the device is not there.
        assert_eq!(outcome(&pending, "ayer", Some(&now("1.0", 4))), None);
        assert_eq!(outcome(&pending, "hoy", None), None);
        assert_eq!(outcome(&pending, "hoy", Some(&now("2.0", 0))).unwrap()["ok"], true);
        let bad = outcome(&pending, "hoy", Some(&now("1.0", FAILED))).unwrap();
        assert_eq!((bad["ok"].as_bool(), bad["detail"].as_str()), (Some(false), Some("fallo")));
        assert_eq!(outcome(&pending, "hoy", Some(&now("1.0", 0))).unwrap()["ok"], false);
    }

    #[test]
    fn a_disk_of_windows_is_found_inside_another() {
        let disks =
            |kind: &str| json!({ "blockdevices": [{ "fstype": null, "children": [{ "fstype": "vfat" }, { "fstype": kind }] }] });
        assert!(bitlocker(&disks("BitLocker")));
        assert!(!bitlocker(&disks("ntfs")));
        assert!(!bitlocker(&Value::Null));
    }

    #[test]
    fn only_what_is_offered_is_notified() {
        let one = |id: &str, state: &str, explicit: bool| json!({ "id": id, "state": state, "explicit": explicit, "release": { "version": "2" } });
        let seen = json!({ "devices": [one("a", "update", false), one("b", "update", true), one("c", "current", false)] });
        assert_eq!(offers(&seen), ["a 2"]);
        assert!(offers(&Value::Null).is_empty());
    }
}
