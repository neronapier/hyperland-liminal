//! The disks, and which of them can be used.
use crate::{Res, sys::cmd};
use serde::Serialize;
use serde_json::Value;

/// What the system takes, with room to use it.
pub const MIN: u64 = 20 << 30;
pub const ESP: u64 = 1 << 30;

#[derive(Serialize, Debug, PartialEq)]
pub struct Part {
    pub path: String,
    pub size: u64,
    pub fs: String,
    pub label: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Disk {
    pub path: String,
    pub model: String,
    pub serial: String,
    pub size: u64,
    pub removable: bool,
    pub parts: Vec<Part>,
    /// Largest piece without partitions; 0 if they can't be added to this disk.
    pub free: u64,
    /// Why it can't be touched at all; empty if it can.
    pub blocked: String,
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().trim().to_owned()
}

fn children(v: &Value) -> impl Iterator<Item = &Value> {
    v["children"].as_array().into_iter().flatten()
}

fn mounted(v: &Value) -> bool {
    v["mountpoints"].as_array().is_some_and(|m| m.iter().any(|p| !p.is_null())) || children(v).any(mounted)
}

/// `free` is asked only of the disks where it makes sense.
pub fn parse(lsblk: &Value, free: impl Fn(&str) -> u64) -> Vec<Disk> {
    let all = lsblk["blockdevices"].as_array().into_iter().flatten();
    let real =
        all.filter(|d| d["type"] == "disk" && !["zram", "loop", "ram", "fd"].iter().any(|p| text(d, "name").starts_with(p)));
    real.filter(|d| d["size"].as_u64().unwrap_or(0) > 0)
        .map(|d| {
            let size = d["size"].as_u64().unwrap_or(0);
            // Volumes on top of the disk (LVM, RAID, an open encrypted one) can be in use without being mounted.
            let on_top = children(d).any(|p| p["type"] != "part" || children(p).next().is_some());
            let blocked = if d["ro"] == true {
                "es de solo lectura"
            } else if mounted(d) {
                "está en uso"
            } else if on_top {
                "contiene volúmenes LVM, RAID o cifrados abiertos"
            } else if size < MIN {
                "es demasiado pequeño: hacen falta 20 GiB"
            } else {
                ""
            };
            let path = text(d, "path");
            Disk {
                free: if blocked.is_empty() && d["pttype"] == "gpt" { free(&path) } else { 0 },
                model: text(d, "model"),
                serial: text(d, "serial"),
                size,
                removable: d["rm"] == true || d["tran"] == "usb",
                parts: children(d)
                    .map(|p| Part {
                        path: text(p, "path"),
                        size: p["size"].as_u64().unwrap_or(0),
                        fs: text(p, "fstype"),
                        label: text(p, "label"),
                    })
                    .collect(),
                blocked: blocked.into(),
                path,
            }
        })
        .collect()
}

/// The largest free piece, in bytes.
fn free(path: &str) -> u64 {
    let ask = |what: &str| -> Option<u64> { cmd("sgdisk", &[what, path]).ok()?.lines().last()?.trim().parse().ok() };
    let sector = cmd("blockdev", &["--getss", path]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(512);
    match (ask("-F"), ask("-E")) {
        (Some(first), Some(last)) if last > first => (last - first + 1) * sector,
        _ => 0,
    }
}

pub fn list() -> Res<Vec<Disk>> {
    let columns = "NAME,PATH,TYPE,SIZE,MODEL,SERIAL,RM,RO,TRAN,PTTYPE,FSTYPE,LABEL,MOUNTPOINTS";
    let json = cmd("lsblk", &["--json", "--bytes", "--output", columns])?;
    let v = serde_json::from_str(&json).map_err(|e| format!("lsblk: {e}"))?;
    Ok(parse(&v, free))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(extra: Value) -> Disk {
        let mut d = json!({"name":"sda","path":"/dev/sda","type":"disk","size":500u64 << 30,"model":" Disco ","serial":"X1",
            "rm":false,"ro":false,"tran":"sata","pttype":"gpt","mountpoints":[null]});
        d.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        parse(&json!({ "blockdevices": [d] }), |_| 7).remove(0)
    }

    #[test]
    fn usable() {
        let d = one(
            json!({"children":[{"path":"/dev/sda1","type":"part","size":5,"fstype":"ntfs","label":"Windows","mountpoints":[null]}]}),
        );
        assert_eq!((d.blocked.as_str(), d.free, d.model.as_str()), ("", 7, "Disco"));
        assert_eq!(d.parts[0].label, "Windows");
        assert_eq!(one(json!({"pttype":"dos"})).free, 0);
    }

    #[test]
    fn never_touched() {
        let part = |x: Value| {
            let mut p = json!({"path":"/dev/sda1","type":"part","size":5,"mountpoints":[null]});
            p.as_object_mut().unwrap().extend(x.as_object().unwrap().clone());
            json!({ "children": [p] })
        };
        for bad in [
            json!({"mountpoints":["/run/archiso/bootmnt"]}),
            json!({"ro":true}),
            json!({"size":8u64 << 30}),
            part(json!({"mountpoints":["/mnt"]})),
            part(json!({"mountpoints":["[SWAP]"]})),
            part(json!({"children":[{"type":"crypt","mountpoints":[null]}]})),
            part(json!({"children":[{"type":"lvm","mountpoints":["/home"]}]})),
            part(json!({"type":"raid1"})),
        ] {
            let d = one(bad.clone());
            assert!(!d.blocked.is_empty() && d.free == 0, "{bad}");
        }
    }

    #[test]
    fn not_disks() {
        let v = json!({"blockdevices":[
            {"name":"zram0","path":"/dev/zram0","type":"disk","size":9},
            {"name":"sr0","path":"/dev/sr0","type":"rom","size":9},
            {"name":"loop0","path":"/dev/loop0","type":"loop","size":9},
            {"name":"sdb","path":"/dev/sdb","type":"disk","size":0}]});
        assert!(parse(&v, |_| 0).is_empty());
    }
}
