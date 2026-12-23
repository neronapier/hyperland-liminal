//! The disks, what is in them, and which can be used. Nothing here writes to a disk.
use crate::{
    Res,
    probe::{self, Found},
    sys::ask,
    ui::t,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
};

/// File systems for `/`.
pub const ROOTS: [&str; 4] = ["btrfs", "ext4", "xfs", "f2fs"];
/// What the system takes, with room to use it.
pub const MIN: u64 = 20 << 30;
pub const ESP: u64 = 1 << 30;
pub const MIB: u64 = 1 << 20;
/// Smaller holes are only the margins between partitions.
const MIN_HOLE: u64 = 8 * MIB;

pub const ESP_TYPE: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
/// Dynamic disks and storage spaces of Windows: their volumes do not follow the partition table.
pub const WINDOWS_VOLUMES: [&str; 3] =
    ["5808C8AA-7E8F-42E0-85D2-E1E90434CFB3", "AF9B60A0-1431-4F62-BC68-3311714A69AD", "E75CAF8F-F680-4CEE-AFA3-B001E56EFC2D"];

#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct Part {
    /// Empty for a hole, whose `fs` is `free`.
    pub path: String,
    pub start: u64,
    pub size: u64,
    pub fs: String,
    pub label: String,
    #[serde(skip)]
    pub uuid: String,
    #[serde(flatten)]
    pub found: Found,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Disk {
    pub path: String,
    /// Changes if another disk takes its name, or if its partitions change. Serial numbers are often empty or repeated.
    pub id: String,
    pub model: String,
    pub serial: String,
    pub size: u64,
    pub removable: bool,
    /// `gpt`, `dos` or empty.
    pub table: String,
    /// Why it can't be touched at all; empty if it can.
    pub blocked: String,
    /// In order of position, with the holes.
    pub parts: Vec<Part>,
    #[serde(skip)]
    pub layout: Table,
}

/// A partition table as `sfdisk --dump` writes it. What is not understood is kept as it was.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub text: String,
    pub header: Vec<String>,
    pub sector: u64,
    /// Usable bytes: from the first to the one after the last.
    pub first: u64,
    pub end: u64,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub path: String,
    /// In bytes.
    pub start: u64,
    pub size: u64,
    /// Type, identifier, name and attributes, without interpreting.
    pub rest: String,
}

impl Row {
    pub fn field(&self, key: &str) -> &str {
        // The name goes last or before the attributes, and could contain anything: these fields come before it.
        let before_name = self.rest.split("name=").next().unwrap_or_default();
        before_name.split(',').find_map(|f| f.trim().strip_prefix(key)?.strip_prefix('=')).unwrap_or_default().trim()
    }
}

impl Table {
    pub fn parse(text: &str) -> Res<Table> {
        let bad =
            |l: &str| t(&format!("no se entiende la tabla de particiones: {l}"), &format!("unreadable partition table: {l}"));
        let mut table = Table { text: text.into(), sector: 512, ..Table::default() };
        let mut last = 0;
        for l in text.lines().filter(|l| !l.trim().is_empty()) {
            let Some((path, fields)) = l.split_once(" : ") else {
                let (key, value) = l.split_once(": ").ok_or_else(|| bad(l))?;
                let number = || value.trim().parse::<u64>().map_err(|_| bad(l));
                match key {
                    "first-lba" => table.first = number()?,
                    "last-lba" => last = number()?,
                    "sector-size" => table.sector = number()?,
                    _ => {}
                }
                table.header.push(l.into());
                continue;
            };
            let mut fields = fields.splitn(3, ',');
            let mut number = |key: &str| {
                let v = fields.next().and_then(|f| f.trim().strip_prefix(key)?.trim().parse::<u64>().ok());
                v.ok_or_else(|| bad(l))
            };
            let (start, size) = (number("start=")?, number("size=")?);
            let rest = fields.next().unwrap_or_default().trim().to_owned();
            table.rows.push(Row { path: path.trim().into(), start, size, rest });
        }
        let bytes = |sectors: u64| sectors.checked_mul(table.sector).ok_or_else(|| bad("tamaño imposible"));
        for r in &mut table.rows {
            (r.start, r.size) = (bytes(r.start)?, bytes(r.size)?);
            r.start.checked_add(r.size).ok_or_else(|| bad("tamaño imposible"))?;
        }
        (table.first, table.end) = (bytes(table.first)?, bytes(last.saturating_add(1))?);
        Ok(table)
    }

    pub fn read(disk: &str) -> Res<Table> {
        Table::parse(&ask("sfdisk", &["--dump", disk])?)
    }
}

/// Free pieces aligned to 1 MiB, `(start, size)`.
pub fn holes(first: u64, end: u64, used: impl Iterator<Item = (u64, u64)>) -> Vec<(u64, u64)> {
    let mut used: Vec<_> = used.collect();
    used.push((end, 0));
    used.sort();
    let (mut at, mut v) = (first.max(MIB), vec![]);
    for (start, size) in used {
        let from = at.next_multiple_of(MIB);
        let to = start / MIB * MIB;
        if to > from && to - from >= MIN_HOLE {
            v.push((from, to - from));
        }
        at = at.max(start.saturating_add(size));
    }
    v
}

/// Whether this system has the program that creates it.
pub fn can_format(fs: &str) -> bool {
    cfg!(test) || std::path::Path::new("/usr/bin").join(format!("mkfs.{}", if fs == "fat32" { "fat" } else { fs })).exists()
}

impl Part {
    /// Whether this is the boot partition of that system, and of no other.
    pub fn started(&self, root: &Part) -> bool {
        !root.uuid.is_empty() && self.found.starts.as_deref() == Some(root.uuid.to_lowercase().as_str())
    }
}

pub fn hole(start: u64, size: u64) -> Part {
    Part { start, size, fs: "free".into(), ..Part::default() }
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

/// FAT has three sizes, and the tools two names.
fn fs_name(fs: &str) -> String {
    if fs == "vfat" { "fat32" } else { fs }.to_owned()
}

fn blocked(d: &Value, size: u64) -> String {
    // Volumes on top of the disk (LVM, RAID, an open encrypted one) can be in use without being mounted.
    let on_top = children(d).any(|p| p["type"] != "part" || children(p).next().is_some());
    if d["ro"] == true {
        t("es de solo lectura", "it is read-only")
    } else if mounted(d) {
        t("está en uso", "it is in use")
    } else if on_top {
        t("contiene volúmenes LVM, RAID o cifrados abiertos", "it holds open LVM, RAID or encrypted volumes")
    } else if size < MIN {
        t("es demasiado pequeño: hacen falta 20 GiB", "it is too small: 20 GiB are needed")
    } else {
        String::new()
    }
}

fn identity(d: &Value, layout: &Table) -> String {
    let mut h = DefaultHasher::new();
    layout.text.hash(&mut h);
    for v in std::iter::once(d).chain(children(d)) {
        ["serial", "wwn", "size", "fstype", "uuid"].iter().for_each(|k| v[k].to_string().hash(&mut h));
    }
    // The kernel never repeats the first number until the computer restarts.
    format!("{}-{:016x}", d["disk-seq"], h.finish())
}

/// Whether a disk without a partition table has nothing at its start either.
fn blank(disk: &str) -> bool {
    let mut start = vec![1; MIB as usize];
    std::fs::File::open(disk).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start.iter().all(|b| *b == 0)
}

/// `read` returns the table of a disk, and `blank` is asked only of those that have none.
pub fn parse(lsblk: &Value, read: impl Fn(&str) -> Res<Table>, blank: impl Fn(&str) -> bool) -> Vec<Disk> {
    let all = lsblk["blockdevices"].as_array().into_iter().flatten();
    let real =
        all.filter(|d| d["type"] == "disk" && !["zram", "loop", "ram", "fd"].iter().any(|p| text(d, "name").starts_with(p)));
    real.filter(|d| d["size"].as_u64().unwrap_or(0) > 0)
        .map(|d| {
            let (path, size, mut table) = (text(d, "path"), d["size"].as_u64().unwrap_or(0), text(d, "pttype"));
            let mut blocked = blocked(d, size);
            let layout = match read(&path) {
                Ok(l) if ["gpt", "dos"].contains(&&*table) => l,
                // A damaged table, or none: only good for erasing.
                _ => {
                    table.clear();
                    Table::default()
                }
            };
            let mut parts: Vec<Part> = children(d)
                .filter(|p| p["type"] == "part")
                .map(|p| {
                    let path = text(p, "path");
                    let row = layout.rows.iter().find(|r| r.path == path);
                    Part {
                        start: row.map_or(0, |r| r.start),
                        size: p["size"].as_u64().unwrap_or(0),
                        fs: fs_name(&text(p, "fstype")),
                        label: text(p, "label"),
                        uuid: text(p, "uuid"),
                        path,
                        ..Part::default()
                    }
                })
                .collect();
            if table == "gpt" {
                if blocked.is_empty()
                    && (parts.len() != layout.rows.len() || layout.rows.iter().any(|r| !parts.iter().any(|p| p.path == r.path)))
                {
                    blocked = t(
                        "su tabla de particiones está dañada o acaba de cambiar; reinicia y, si sigue igual, repárala antes",
                        "its partition table is damaged or has just changed; restart and, if it goes on like this, repair it first",
                    );
                }
                let used = layout.rows.iter().map(|r| (r.start, r.size));
                parts.extend(holes(layout.first, layout.end, used).into_iter().map(|(s, z)| hole(s, z)));
            } else if table.is_empty() && parts.is_empty() {
                let fs = fs_name(&text(d, "fstype"));
                // A file system in the whole disk, or something unknown, must not pass for free space.
                parts.push(if fs.is_empty() && blank(&path) {
                    hole(0, size)
                } else {
                    Part { path: path.clone(), size, fs, label: text(d, "label"), ..Part::default() }
                });
            }
            parts.sort_by_key(|p| p.start);
            Disk {
                id: identity(d, &layout),
                model: text(d, "model"),
                serial: text(d, "serial"),
                size,
                removable: d["rm"] == true || d["hotplug"] == true || d["tran"] == "usb",
                table,
                blocked,
                parts,
                layout,
                path,
            }
        })
        .collect()
}

fn lsblk() -> Res<Value> {
    let columns = "NAME,PATH,TYPE,SIZE,MODEL,SERIAL,WWN,DISK-SEQ,RM,HOTPLUG,RO,TRAN,PTTYPE,FSTYPE,UUID,LABEL,MOUNTPOINTS";
    let json = ask("lsblk", &["--json", "--bytes", "--output", columns])?;
    serde_json::from_str(&json).map_err(|e| format!("lsblk: {e}"))
}

/// The disks and their partitions, without looking inside.
pub fn quick() -> Res<Vec<Disk>> {
    Ok(parse(&lsblk()?, Table::read, blank))
}

/// Also the systems they have and how much each partition can shrink. It mounts them, read-only.
pub fn list() -> Res<Vec<Disk>> {
    let mut disks = quick()?;
    std::thread::scope(|s| {
        for d in disks.iter_mut().filter(|d| d.blocked.is_empty()) {
            for p in d.parts.iter_mut().filter(|p| !p.path.is_empty()) {
                s.spawn(|| p.found = probe::look(&p.path, &p.fs, p.size));
            }
        }
    });
    // On resuming, Windows goes on with what it had in memory of all of them.
    let found = || disks.iter().flat_map(|d| &d.parts);
    if found().any(|p| p.found.hibernated) {
        let why = t(
            "Windows está hibernado. Entra en Windows, desactiva el inicio rápido y apágalo con «Apagar».",
            "Windows is hibernated. Start Windows, turn off fast startup and choose “Shut down”.",
        );
        for p in disks.iter_mut().flat_map(|d| &mut d.parts).filter(|p| p.fs == "ntfs") {
            (p.found.min_size, p.found.why) = (0, why.clone());
        }
    }
    Ok(disks)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub const DUMP: &str = r#"label: gpt
label-id: 6208503A-4A01-4E97-98DA-435DCD57D53F
device: /dev/vdb
unit: sectors
first-lba: 34
last-lba: 251658206
sector-size: 512

/dev/vdb1 : start=        2048, size=      409600, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=57D791C0-1FE6-4371-A6BF-21C8ADD926DD, name="EFI system partition"
/dev/vdb2 : start=      411648, size=       32768, type=E3C9E316-0B5C-4DB8-817D-F92DF00215AE, uuid=D0AB6518-270C-4AB8-B501-AA8D1477C369
/dev/vdb3 : start=      444416, size=   146800640, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, uuid=544583F7-25C0-49AB-B314-7A04B862DFB8, name="Basic, uuid=x \x22y", attrs="GUID:60"
/dev/vdb4 : start=   147245056, size=     1433600, type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC, uuid=581DA751-3D3B-4F10-87E1-53330D22FA27
"#;

    /// The simulated Windows of the tests: 120 GiB, with 49 free at the end.
    pub fn windows() -> Disk {
        let part = |path: &str, size: u64, fs: &str, label: &str| json!({"path":path,"type":"part","size":size*512,"fstype":fs,"label":label,"mountpoints":[null]});
        let v = json!({"blockdevices":[{"name":"vdb","path":"/dev/vdb","type":"disk","size":120u64<<30,"serial":"WINDOWS","pttype":"gpt","mountpoints":[null],
            "children":[part("/dev/vdb1",409600,"vfat","SYSTEM"),part("/dev/vdb2",32768,"",""),part("/dev/vdb3",146800640,"ntfs","Windows"),part("/dev/vdb4",1433600,"ntfs","R")]}]});
        let mut d = parse(&v, |_| Table::parse(DUMP), |_| true).remove(0);
        d.parts[2].found = Found { os: "Windows".into(), min_size: 25 << 30, ..Found::default() };
        d
    }

    fn one(extra: Value) -> Disk {
        let mut d = json!({"name":"sda","path":"/dev/sda","type":"disk","size":500u64 << 30,"model":" Disco ","serial":"X1",
            "rm":false,"ro":false,"tran":"sata","pttype":"gpt","mountpoints":[null]});
        d.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let empty = "label: gpt\nfirst-lba: 34\nlast-lba: 1048575966\nsector-size: 512\n";
        let two = format!("{empty}\n/dev/sda1 : start= 2048, size= 2048, type=X, uuid=Y\n");
        let with = d["children"].is_array();
        parse(&json!({ "blockdevices": [d] }), |_| Table::parse(if with { &two } else { empty }), |_| true).remove(0)
    }

    #[test]
    fn table() {
        let t = Table::parse(DUMP).unwrap();
        assert_eq!((t.sector, t.first, t.end, t.rows.len()), (512, 34 * 512, 251658207 * 512, 4));
        assert_eq!(t.rows[2].start, 444416 * 512);
        assert_eq!(t.rows[2].field("uuid"), "544583F7-25C0-49AB-B314-7A04B862DFB8");
        assert!(t.rows[2].rest.ends_with(r#"name="Basic, uuid=x \x22y", attrs="GUID:60""#));
        for bad in ["/dev/a1 : start=x, size=2", "/dev/a1 : start=1", "/dev/a1 : start=1, size=18446744073709551615", "basura"] {
            assert!(Table::parse(bad).is_err(), "{bad}");
        }
        // Disks with sectors of 4 KiB.
        let t = Table::parse("sector-size: 4096\nfirst-lba: 6\nlast-lba: 99\n/dev/a1 : start=10, size=2\n").unwrap();
        assert_eq!((t.first, t.end, t.rows[0].start), (24576, 409600, 40960));
    }

    #[test]
    fn free_space() {
        let g = 1 << 30;
        assert_eq!(holes(17408, 10 * g, std::iter::empty()), [(MIB, 10 * g - MIB)]);
        assert_eq!(holes(17408, 10 * g - 1, [(MIB, g)].into_iter()), [(g + MIB, 9 * g - 2 * MIB)]);
        // Unaligned ends, partitions in disorder and leftovers that are not worth it.
        assert_eq!(
            holes(0, 10 * g, [(5 * g + 512, 5 * g - 512), (g, g + 512)].into_iter()),
            [(MIB, g - MIB), (2 * g + MIB, 3 * g - MIB)]
        );
        assert!(holes(0, g, [(0, 2 * g)].into_iter()).is_empty());
        let w = windows();
        let free: Vec<_> = w.parts.iter().filter(|p| p.fs == "free").map(|p| (p.start, p.size)).collect();
        assert_eq!(free, [((147245056 + 1433600) * 512, 49 * g + 100 * MIB)].map(|(s, _)| (s, free[0].1)));
        assert!(free[0].1 > 49 * g && w.parts[2].path == "/dev/vdb3" && w.parts[0].fs == "fat32");
    }

    #[test]
    fn usable() {
        let d = one(
            json!({"children":[{"path":"/dev/sda1","type":"part","size":1048576,"fstype":"ntfs","label":"Windows","mountpoints":[null]}]}),
        );
        assert_eq!((d.blocked.as_str(), d.table.as_str(), d.model.as_str()), ("", "gpt", "Disco"));
        assert_eq!((d.parts[0].label.as_str(), d.parts[0].start, d.parts[1].fs.as_str()), ("Windows", MIB, "free"));
        let none = one(json!({"pttype":null}));
        assert_eq!((none.table.as_str(), none.parts.len(), none.parts[0].size), ("", 1, 500 << 30));
        assert_eq!(one(json!({"pttype":"dos"})).parts.len(), 0);
        assert!(!one(json!({"children":[]})).blocked.is_empty(), "the kernel and the table disagree");
    }

    #[test]
    fn never_touched() {
        let part = |x: Value| {
            let mut p = json!({"path":"/dev/sda1","type":"part","size":1048576,"mountpoints":[null]});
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
            assert!(!one(bad.clone()).blocked.is_empty(), "{bad}");
        }
    }

    #[test]
    fn not_disks() {
        let v = json!({"blockdevices":[
            {"name":"zram0","path":"/dev/zram0","type":"disk","size":9},
            {"name":"sr0","path":"/dev/sr0","type":"rom","size":9},
            {"name":"loop0","path":"/dev/loop0","type":"loop","size":9},
            {"name":"sdb","path":"/dev/sdb","type":"disk","size":0}]});
        assert!(parse(&v, |_| Err(String::new()), |_| true).is_empty());
    }

    #[test]
    fn whole_disk() {
        let see = |fs: Value, table: Value, blank: bool| {
            let v = json!({"blockdevices":[{"name":"sdb","path":"/dev/sdb","type":"disk","size":40u64 << 30,"fstype":fs,"pttype":table,"mountpoints":[null]}]});
            let p = parse(&v, |_| Table::parse(""), |_| blank).remove(0).parts.remove(0);
            (p.path, p.fs)
        };
        assert_eq!(see(json!(null), json!(null), true), (String::new(), "free".into()));
        assert_eq!(see(json!("ext4"), json!(null), false), ("/dev/sdb".into(), "ext4".into()));
        assert_eq!(see(json!(null), json!(null), false), ("/dev/sdb".into(), String::new()));
        // What is left of a GPT whose two copies are lost.
        assert_eq!(see(json!(null), json!("PMBR"), false), ("/dev/sdb".into(), String::new()));
    }

    #[test]
    fn identities() {
        let id = |x: Value| one(x).id;
        let same = id(json!({"disk-seq":3}));
        assert_eq!(same, id(json!({"disk-seq":3})));
        for other in [json!({"disk-seq":4}), json!({"disk-seq":3,"serial":"X2"}), json!({"disk-seq":3,"children":[]})] {
            assert_ne!(same, id(other));
        }
    }
}
