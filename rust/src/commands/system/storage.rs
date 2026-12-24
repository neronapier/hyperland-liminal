//! Space of the disks: what takes it up, and cleaning only what programs create again by themselves.
use super::admin;
use crate::{cli::Command, util::*};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system storage",
        about: "Discos montados y su espacio, en JSON",
        run: |_| answer(&json!(disks())),
        ..Command::BASE
    },
    Command {
        name: "system storage usage",
        about: "Qué ocupa el espacio y cuánto se puede limpiar, en JSON; tarda, porque lo recorre todo",
        run: |_| usage(),
        ..Command::BASE
    },
    Command {
        name: "system storage clean",
        args: "<thumbnails|cache|trash|packages>",
        about: "Limpia una de las cosas que muestra «usage»",
        run: |a| {
            match a.rest[0].as_str() {
                "thumbnails" => empty(&cache().join("thumbnails"), None),
                "cache" => empty(&cache(), Some(OLD)),
                "trash" => {
                    for d in ["files", "info", "expunged"] {
                        empty(&trash().join(d), None);
                    }
                    let _ = fs::remove_file(trash().join("directorysizes"));
                }
                "packages" => drop(admin(&["clean-packages"])?),
                other => return Err(format!("no se puede limpiar «{other}»")),
            }
            Ok(0)
        },
        ..Command::BASE
    },
];

/// A file that nobody has used in this time.
const OLD: Duration = Duration::from_secs(30 * 86_400);
const PACKAGES: &str = "/var/cache/pacman/pkg";

fn trash() -> PathBuf {
    data().join("Trash")
}

fn disks() -> Vec<Value> {
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut seen = HashSet::new();
    let mut out: Vec<Value> = vec![];
    for l in mounts.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        let [device, at, kind, ..] = f[..] else { continue };
        // The first place of each disk: with btrfs, each part of it is mounted apart.
        if !device.starts_with("/dev/") || device.starts_with("/dev/loop") || !seen.insert(device.to_owned()) {
            continue;
        }
        // Spaces and others travel in octal.
        let at = at.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
        let Some((total, free)) = space(Path::new(&at)) else { continue };
        let system = ["/boot", "/efi"].iter().any(|b| at.starts_with(b));
        out.push(json!({"device": device, "path": at, "kind": kind, "total": total, "free": free, "boot": system}));
    }
    let names = output("lsblk", &["-J", "-o", "PATH,LABEL,MODEL,PARTLABEL"]).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    fn label(v: &Value, device: &str) -> Option<String> {
        items(v).find_map(|d| {
            let own = || d["label"].as_str().filter(|l| !l.is_empty()).map(str::to_owned);
            if d["path"] == device { own() } else { label(&d["children"], device) }
        })
    }
    for d in &mut out {
        let device = d["device"].as_str().unwrap_or_default().to_owned();
        d["label"] = json!(names.as_ref().and_then(|n| label(&n["blockdevices"], &device)));
    }
    out.sort_by_key(|d| (d["path"] != "/", d["boot"] == true, d["path"].as_str().map(str::to_owned)));
    out
}

/// (total, available) in bytes.
pub(super) fn space(p: &Path) -> Option<(u64, u64)> {
    let path = std::ffi::CString::new(p.to_string_lossy().as_bytes()).ok()?;
    // SAFETY: `path` is a valid C string and `s` is written by the call.
    let s = unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(path.as_ptr(), &mut s) == 0).then_some(s)?
    };
    let total = s.f_blocks * s.f_frsize;
    (total > 0).then_some((total, s.f_bavail * s.f_frsize))
}

/// Adds up what a folder takes up on the disk, without leaving it for another disk or counting twice
/// a file with several names. `skip` are folders counted apart.
struct Count {
    seen: HashSet<(u64, u64)>,
}

impl Count {
    fn add(&mut self, dir: &Path, skip: &[PathBuf]) -> u64 {
        let Ok(root) = fs::symlink_metadata(dir) else { return 0 };
        if !root.is_dir() {
            return 0;
        }
        let (mut total, mut left) = (0, vec![dir.to_path_buf()]);
        while let Some(d) = left.pop() {
            for e in fs::read_dir(&d).into_iter().flatten().flatten() {
                let Ok(m) = e.metadata() else { continue };
                if m.is_dir() {
                    let p = e.path();
                    if m.dev() == root.dev() && !skip.contains(&p) {
                        left.push(p);
                    }
                } else if m.nlink() < 2 || self.seen.insert((m.dev(), m.ino())) {
                    total += m.blocks() * 512;
                }
            }
        }
        total
    }
}

fn unused(m: &fs::Metadata, age: Duration) -> bool {
    let limit = SystemTime::now().checked_sub(age);
    let old = |t: std::io::Result<SystemTime>| t.ok().zip(limit).is_none_or(|(t, l)| t < l);
    old(m.modified()) && old(m.accessed())
}

fn old_size(dir: &Path) -> u64 {
    let (mut total, mut left) = (0, vec![dir.to_path_buf()]);
    while let Some(d) = left.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                left.push(e.path());
            } else if m.is_file() && unused(&m, OLD) {
                total += m.blocks() * 512;
            }
        }
    }
    total
}

/// Deletes what is inside a folder, or only its files without use. Links are deleted, not followed.
fn empty(dir: &Path, age: Option<Duration>) {
    // Not even if the folder itself is a link to another place.
    if fs::symlink_metadata(dir).is_ok_and(|m| m.is_symlink()) {
        return;
    }
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let (Ok(m), p) = (e.metadata(), e.path()) else { continue };
        if m.is_dir() {
            empty(&p, age);
            // Only if it was left empty. With an age, the folders stay: programs expect them.
            if age.is_none() {
                let _ = fs::remove_dir(&p);
            }
        } else if age.is_none_or(|a| m.is_file() && unused(&m, a)) {
            let _ = fs::remove_file(&p);
        }
    }
}

fn usage() -> Res<i32> {
    let mut count = Count { seen: HashSet::new() };
    let xdg = |n: &str| output("xdg-user-dir", &[n]).map(PathBuf::from).filter(|p| *p != home() && p.is_dir());
    let mut parts = vec![];
    // The programs of Flathub, that are kept there.
    let programs = crate::commands::apps::flatpak::folder();
    let mut skip: Vec<PathBuf> = vec![cache(), trash(), programs.clone()];
    let mut own = vec![];
    for (name, dir) in [
        ("documents", "DOCUMENTS"),
        ("downloads", "DOWNLOAD"),
        ("pictures", "PICTURES"),
        ("music", "MUSIC"),
        ("videos", "VIDEOS"),
    ] {
        if let Some(p) = xdg(dir).filter(|p| !skip.contains(p)) {
            skip.push(p.clone());
            own.push((name, p));
        }
    }
    for (name, p) in &own {
        // One inside another is counted once.
        let inner: Vec<PathBuf> = skip.iter().filter(|s| *s != p).cloned().collect();
        parts.push(json!({"name": name, "size": count.add(p, &inner), "path": p}));
    }
    let caches = count.add(&cache(), &[]);
    let trashed = count.add(&trash(), &[]);
    parts.push(json!({"name": "home", "size": count.add(&home(), &skip), "path": home()}));
    parts.push(json!({"name": "cache", "size": caches, "path": cache()}));
    parts.push(json!({"name": "trash", "size": trashed, "path": trash()}));
    let apps = ["/usr", "/opt"].iter().map(|d| count.add(Path::new(d), &[])).sum::<u64>();
    let flatpak = count.add(Path::new("/var/lib/flatpak"), &[]) + count.add(&programs, &[]);
    parts.push(json!({"name": "apps", "size": apps + flatpak}));
    let packages = count.add(Path::new(PACKAGES), &[]);
    parts.push(json!({"name": "packages", "size": packages}));
    // What paccache would leave: the installed version of each package.
    // The old versions of an uninstalled program are in both lists.
    let lists: [&[&str]; 2] = [&["-d", "-k", "1", "-v"], &["-d", "-u", "-k", "0", "-v"]];
    let old = lists.map(|a| output("paccache", a).unwrap_or_default()).join("\n");
    answer(&json!({
        "parts": parts,
        "clean": {
            "thumbnails": Count { seen: HashSet::new() }.add(&cache().join("thumbnails"), &[]),
            "cache": old_size(&cache()),
            "trash": trashed,
            "packages": candidates(&old),
        },
    }))
}

/// Size of the files that `paccache -d -v` names.
fn candidates(text: &str) -> u64 {
    let files = text.lines().map(str::trim).filter(|l| l.contains(".pkg.tar"));
    let names: HashSet<&str> = files.filter_map(|l| l.rsplit('/').next()).collect();
    names.iter().filter_map(|n| fs::metadata(Path::new(PACKAGES).join(n)).ok()).map(|m| m.blocks() * 512).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_does_not_leave_its_folder() {
        let dir = std::env::temp_dir().join(format!("liminal-clean-{}", std::process::id()));
        let (inside, outside) = (dir.join("cache/a b"), dir.join("fuera"));
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(inside.join("x"), [1; 9000]).unwrap();
        fs::write(outside.join("y"), "importante").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("cache/enlace")).unwrap();
        fs::hard_link(inside.join("x"), inside.join("z")).unwrap();
        let size = Count { seen: HashSet::new() }.add(&dir.join("cache"), &[]);
        assert!((9000..20_000).contains(&size), "{size}");
        empty(&dir.join("cache"), Some(OLD));
        assert!(inside.join("x").exists());
        empty(&dir.join("cache"), None);
        assert_eq!(fs::read_dir(dir.join("cache")).unwrap().count(), 0);
        assert!(outside.join("y").exists());
        empty(&dir.join("no existe"), None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
