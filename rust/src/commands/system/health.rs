//! How the disks are, by what they say of themselves (SMART), and one warning when one begins to fail.
//! UDisks2 asks them every ten minutes; here its answers are only read and judged.
use crate::{cli::Command, util::*};
use dbus::arg::PropMap;
use serde_json::{Value, json};
use std::{collections::HashMap, fs, path::PathBuf, process::Stdio, time::Duration};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system storage health",
        about: "Salud, temperatura y horas de cada disco que las diga, en JSON",
        run: |_| answer(&json!(disks(true)?)),
        ..Command::BASE
    },
    Command {
        name: "system storage notice",
        about: "Avisa, una sola vez por disco, si alguno empieza a fallar",
        run: |_| notice(),
        ..Command::BASE
    },
];

const SERVICE: &str = "org.freedesktop.UDisks2";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FS: &str = "org.freedesktop.UDisks2.Filesystem";
/// A disk that is failing may not answer at all.
const PATIENCE: Duration = Duration::from_secs(8);
/// Percentage of its life after which a disk of memory chips is worn. They usually go on beyond 100.
const WORN: u64 = 90;

type Objects = HashMap<dbus::Path<'static>, HashMap<String, PropMap>>;

/// Every object of UDisks, with its interfaces, as JSON.
pub fn objects(bus: &Bus) -> Res<HashMap<String, Value>> {
    let root = bus.object(SERVICE, "/org/freedesktop/UDisks2");
    let (all,): (Objects,) = root.call("org.freedesktop.DBus.ObjectManager", "GetManagedObjects", ())?;
    let faces = |f: HashMap<String, PropMap>| f.into_iter().map(|(name, props)| (name, json_of(&props))).collect();
    Ok(all.into_iter().map(|(path, f)| (path.to_string(), Value::Object(faces(f)))).collect())
}

/// `fresh`: they are asked now, except those that are asleep.
pub fn disks(fresh: bool) -> Res<Vec<Value>> {
    let bus = Bus::system()?;
    let mut all = objects(&bus)?;
    let options = || PropMap::from([("nowakeup".into(), dbus::arg::Variant(Box::new(true) as _))]);
    let paths: Vec<(String, &str)> =
        all.iter().filter_map(|(p, f)| Some((p.clone(), [ATA, NVME].into_iter().find(|i| f[*i].is_object())?))).collect();
    if fresh && !paths.is_empty() {
        for (path, face) in &paths {
            let _ = bus.object(SERVICE, path.as_str()).attempt::<_, ()>(PATIENCE, face, "SmartUpdate", (options(),));
        }
        all = objects(&bus)?;
    }
    let mut out = vec![];
    for (path, face) in &paths {
        let Some(faces) = all.get(path) else { continue };
        let disk = bus.object(SERVICE, path.as_str());
        let details = if *face == NVME {
            disk.attempt::<_, (PropMap,)>(PATIENCE, face, "SmartGetAttributes", (options(),)).map(|a| json_of(&a.0))
        } else {
            type Attribute = (u8, String, u16, i32, i32, i32, i64, i32, PropMap);
            // The number, what it means, and how it is against its limit.
            let row = |a: Attribute| json!({"id": a.0, "flags": a.2, "value": a.3, "limit": a.5});
            disk.attempt::<_, (Vec<Attribute>,)>(PATIENCE, face, "SmartGetAttributes", (options(),))
                .map(|a| a.0.into_iter().map(row).collect())
        };
        let Some(mut found) = judge(faces, &details.unwrap_or_default()) else { continue };
        let drive = &faces[DRIVE];
        let word = |k: &str| drive[k].as_str().unwrap_or_default().trim().to_owned();
        found["id"] = Some(word("Id")).filter(|i| !i.is_empty()).unwrap_or_else(|| path.clone()).into();
        found["name"] = name(&word("Vendor"), &word("Model")).into();
        found["size"] = drive["Size"].clone();
        found["system"] = holds_system(&all, path).into();
        found["removable"] = (drive["ConnectionBus"] == "usb").into();
        out.push(found);
    }
    out.sort_by_key(|d| (d["system"] != true, d["removable"] == true, d["name"].to_string(), d["id"].to_string()));
    Ok(out)
}

/// Many disks of SATA say «ATA» as their maker, or repeat it in the model.
fn name(vendor: &str, model: &str) -> String {
    let repeated = model.to_lowercase().starts_with(&vendor.to_lowercase());
    let name = if repeated || vendor == "ATA" { model.to_owned() } else { format!("{vendor} {model}") };
    name.replace('_', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the system starts from this drive, also from inside an encrypted partition.
fn holds_system(all: &HashMap<String, Value>, drive: &str) -> bool {
    let root = |f: &Value| {
        // Addresses are lists of bytes that end in zero.
        items(&f[FS]["MountPoints"]).any(|m| *m == json!([b'/', 0]))
    };
    all.values().filter(|f| root(f)).any(|f| {
        let mut block = &f[BLOCK];
        for _ in 0..4 {
            if block["Drive"] == drive {
                return true;
            }
            let Some(below) = block["CryptoBackingDevice"].as_str().and_then(|b| all.get(b)) else { return false };
            block = &below[BLOCK];
        }
        false
    })
}

/// `state` is `good`, `worn` (it goes on working, but it is to be watched) or `failing`; `why`, a word for the interface.
/// None if the disk says nothing about its health.
fn judge(faces: &Value, details: &Value) -> Option<Value> {
    if faces[NVME].is_object() { nvme(&faces[NVME], details) } else { ata(faces, details) }
}

/// From kelvins. A disk without a thermometer says zero.
fn celsius(kelvin: Option<f64>) -> Option<i64> {
    kelvin.map(|k| (k - 273.15).round() as i64).filter(|c| (-40..=130).contains(c))
}

fn verdict(state: &str, why: &str, temperature: Option<i64>, hot: bool, hours: u64, used: Option<u64>, errors: u64) -> Value {
    let hours = Some(hours).filter(|h| *h > 0);
    json!({"state": state, "why": why, "temperature": temperature, "hot": hot, "hours": hours, "used": used, "errors": errors})
}

fn nvme(c: &Value, details: &Value) -> Option<Value> {
    if c["SmartUpdated"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    let warns = |w: &str| items(&c["SmartCriticalWarning"]).any(|x| x == w);
    let get = |k: &str| details[k].as_u64();
    let (used, errors) = (get("percent_used"), get("media_errors").unwrap_or(0));
    let little = get("avail_spare").zip(get("spare_thresh")).is_some_and(|(left, limit)| left < limit);
    let temperature = celsius(c["SmartTemperature"].as_f64());
    let (state, why) = if warns("readonly") {
        ("failing", "readonly")
    } else if warns("degraded") {
        ("failing", "self")
    } else if warns("spare") || little {
        ("failing", "spare")
    } else if warns("volatile_mem") {
        ("failing", "power")
    } else if errors > 0 {
        ("worn", "errors")
    } else if used.is_some_and(|u| u >= WORN) {
        ("worn", "used")
    } else {
        ("good", "")
    };
    let hours = c["SmartPowerOnHours"].as_u64().unwrap_or(0);
    Some(verdict(state, why, temperature, warns("temperature"), hours, used, errors))
}

/// Attributes in which the makers of SSD write what is left, from 100 down.
const LEFT: [u64; 5] = [231, 202, 169, 233, 177];

fn ata(faces: &Value, details: &Value) -> Option<Value> {
    let a = &faces[ATA];
    if a["SmartSupported"] != true || a["SmartEnabled"] != true || a["SmartUpdated"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    let number = |v: &Value| v.as_i64().unwrap_or(0);
    let solid = number(&faces[DRIVE]["RotationRate"]) == 0;
    // In a disk that spins, those numbers mean other things.
    let left = LEFT.iter().filter(|_| solid).find_map(|id| {
        let row = items(details).find(|r| r["id"].as_u64() == Some(*id))?;
        row["value"].as_u64().filter(|v| (1..=100).contains(v))
    });
    let used = left.map(|l| 100 - l);
    let sectors = number(&a["SmartNumBadSectors"]).max(0) as u64;
    // The limit of libatasmart: some are normal, and more than this grow quickly.
    let many = u64::from((faces[DRIVE]["Size"].as_u64().unwrap_or(0) / 512).max(2).ilog2());
    // Under its limit, one of the attributes that announce a failure; the rest only tell the age.
    let below = |r: &Value| number(&r["limit"]) > 0 && number(&r["value"]) > 0 && number(&r["value"]) <= number(&r["limit"]);
    let announces = |r: &Value| r["flags"].as_u64().unwrap_or(0) & 1 == 1;
    let temperature = celsius(a["SmartTemperature"].as_f64());
    let (state, why) = if a["SmartFailing"] == true || items(details).any(|r| below(r) && announces(r)) {
        ("failing", "self")
    } else if sectors > many {
        ("failing", "sectors")
    } else if sectors > 0 {
        ("worn", "sectors")
    } else if used.is_some_and(|u| u >= WORN) {
        ("worn", "used")
    } else {
        ("good", "")
    };
    let hot = temperature.is_some_and(|t| t >= if solid { 70 } else { 60 });
    Some(verdict(state, why, temperature, hot, a["SmartPowerOnSeconds"].as_u64().unwrap_or(0) / 3600, used, sectors))
}

fn told_file() -> PathBuf {
    state().join("liminal/disks.json")
}

/// Those that are failing and nobody has been told about.
fn news<'a>(disks: &'a [Value], told: &Value) -> Vec<&'a Value> {
    disks.iter().filter(|d| d["state"] == "failing" && !items(told).any(|t| *t == d["id"])).collect()
}

fn notice() -> Res<i32> {
    // The installer has its own warning, and from the USB stick there is nothing to copy yet.
    if fs::exists("/run/archiso").unwrap_or(false) {
        return Ok(0);
    }
    let told = read_json(&told_file()).unwrap_or_else(|| json!([]));
    let all = disks(false)?;
    let new = news(&all, &told);
    if new.is_empty() {
        return Ok(0);
    }
    let names = new.iter().filter_map(|d| d["name"].as_str()).collect::<Vec<_>>().join(", ");
    let known: Vec<&Value> = items(&told).chain(new.iter().map(|d| &d["id"])).collect();
    // Before showing it, since the answer may take an hour.
    write_json(&told_file(), &json!(known))?;
    let mut c = std::process::Command::new("notify-send");
    let copy = format!("--action=copy={}", tr("Make a backup"));
    let text = tr("%1 may stop working at any time. Copy your files to another disk as soon as you can.").replace("%1", &names);
    c.args(["-u", "critical", "-i", "umbra", "-a", &tr("Settings"), &copy, "--", &tr("A disk is failing"), &text]);
    let answer = run_for(Duration::from_secs(86_400), c.stdout(Stdio::piped()).stdin(Stdio::null()))?;
    let page = match String::from_utf8_lossy(&answer.stdout).trim() {
        "copy" => "backup",
        _ => return Ok(0),
    };
    super::super::launch::window("settings.qml", "settings", "LIMINAL_SETTINGS_PAGE", page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(v: &Option<Value>) -> (&str, &str) {
        v.as_ref().map(|v| (v["state"].as_str().unwrap(), v["why"].as_str().unwrap())).unwrap_or(("", ""))
    }

    fn chips(warnings: &[&str], details: Value) -> Option<Value> {
        let c = json!({"SmartUpdated": 1_766_000_000u64, "SmartCriticalWarning": warnings, "SmartPowerOnHours": 1204, "SmartTemperature": 311});
        judge(&json!({ NVME: c }), &details)
    }

    #[test]
    fn disks_of_memory_chips() {
        let fine = json!({"avail_spare": 100, "spare_thresh": 10, "percent_used": 3, "media_errors": 0});
        let good = chips(&[], fine.clone()).unwrap();
        assert_eq!(
            (&good["state"], &good["temperature"], &good["hours"], &good["used"]),
            (&json!("good"), &json!(38), &json!(1204), &json!(3))
        );
        assert_eq!(state(&chips(&["readonly", "spare"], fine.clone())), ("failing", "readonly"));
        assert_eq!(state(&chips(&["degraded"], fine.clone())), ("failing", "self"));
        assert_eq!(state(&chips(&["volatile_mem"], fine.clone())), ("failing", "power"));
        // Hot is not failing.
        let hot = chips(&["temperature"], fine);
        assert_eq!((state(&hot), &hot.as_ref().unwrap()["hot"]), (("good", ""), &json!(true)));
        assert_eq!(state(&chips(&[], json!({"avail_spare": 4, "spare_thresh": 10}))), ("failing", "spare"));
        // Some put the limit in 100, which is what a new one has.
        assert_eq!(state(&chips(&[], json!({"avail_spare": 100, "spare_thresh": 100}))), ("good", ""));
        assert_eq!(state(&chips(&[], json!({"percent_used": 104}))), ("worn", "used"));
        assert_eq!(state(&chips(&[], json!({"media_errors": 2, "percent_used": 5}))), ("worn", "errors"));
        // The details could not be read: what it warns about is enough.
        assert_eq!(state(&chips(&["spare"], Value::Null)), ("failing", "spare"));
        assert!(judge(&json!({ NVME: {"SmartUpdated": 0} }), &Value::Null).is_none());
    }

    fn plates(change: Value, rows: Value, spins: i64) -> Option<Value> {
        let mut a = json!({"SmartSupported": true, "SmartEnabled": true, "SmartUpdated": 1u64, "SmartFailing": false,
            "SmartNumBadSectors": 0, "SmartPowerOnSeconds": 36_000_000u64, "SmartTemperature": 308.15});
        a.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        judge(&json!({ ATA: a, DRIVE: {"RotationRate": spins, "Size": 1_000_204_886_016u64} }), &rows)
    }

    #[test]
    fn disks_of_sata() {
        let row = |id: u64, flags: u64, value: i64, limit: i64| json!({"id": id, "flags": flags, "value": value, "limit": limit});
        let good = plates(json!({}), json!([row(5, 0x33, 100, 36), row(194, 0x22, 35, 0)]), 7200).unwrap();
        assert_eq!((&good["state"], &good["hours"], &good["temperature"]), (&json!("good"), &json!(10_000), &json!(35)));
        assert_eq!(state(&plates(json!({"SmartFailing": true}), json!([]), 7200)), ("failing", "self"));
        assert_eq!(state(&plates(json!({}), json!([row(5, 0x33, 20, 36)]), 7200)), ("failing", "self"));
        // One that only tells the age, under its limit, announces nothing.
        assert_eq!(state(&plates(json!({}), json!([row(9, 0x32, 1, 20)]), 7200)), ("good", ""));
        assert_eq!(state(&plates(json!({"SmartNumBadSectors": 8}), json!([]), 7200)), ("worn", "sectors"));
        assert_eq!(state(&plates(json!({"SmartNumBadSectors": 900}), json!([]), 7200)), ("failing", "sectors"));
        // Unknown.
        assert_eq!(state(&plates(json!({"SmartNumBadSectors": -1}), json!([]), 7200)), ("good", ""));
        let worn = json!([row(177, 0x13, 6, 0)]);
        assert_eq!(state(&plates(json!({}), worn.clone(), 0)), ("worn", "used"));
        assert_eq!(state(&plates(json!({}), worn, 5400)), ("good", ""));
        assert_eq!(plates(json!({"SmartTemperature": 0.0}), json!([]), 0).unwrap()["temperature"], Value::Null);
        assert!(plates(json!({"SmartEnabled": false}), json!([]), 0).is_none());
        assert!(judge(&json!({ DRIVE: {} }), &Value::Null).is_none());
    }

    #[test]
    fn each_disk_is_told_once() {
        let all =
            [json!({"id": "a", "state": "failing"}), json!({"id": "b", "state": "worn"}), json!({"id": "c", "state": "failing"})];
        assert_eq!(news(&all, &json!([])).len(), 2);
        assert_eq!(news(&all, &json!(["a"])), [&all[2]]);
        assert!(news(&all, &json!(["a", "c"])).is_empty());
    }

    #[test]
    fn the_disk_of_the_system() {
        let all = HashMap::from([
            ("/m".to_owned(), json!({ BLOCK: {"Drive": "/", "CryptoBackingDevice": "/p"}, FS: {"MountPoints": [[47, 0]]} })),
            ("/p".to_owned(), json!({ BLOCK: {"Drive": "/d1", "CryptoBackingDevice": "/"} })),
            ("/q".to_owned(), json!({ BLOCK: {"Drive": "/d2"}, FS: {"MountPoints": [[47, 109, 0]]} })),
        ]);
        assert!(holds_system(&all, "/d1") && !holds_system(&all, "/d2"));
    }

    #[test]
    fn names() {
        assert_eq!(name("ATA", "Samsung_SSD_870"), "Samsung SSD 870");
        assert_eq!(name("", "KINGSTON  A400"), "KINGSTON A400");
        assert_eq!(name("WD", "Elements 25A2"), "WD Elements 25A2");
        assert_eq!(name("Samsung", "samsung T7"), "samsung T7");
    }
}
