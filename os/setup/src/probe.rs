//! What a partition has inside. Everything is mounted read-only and without replaying journals, so that it stays as it was.
use crate::{Res, boot, disks::MIB, sys::ask, ui::t};
use serde::Serialize;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub os: String,
    /// The least it can be shrunk to, with some room; 0 if it can't.
    pub min_size: u64,
    /// Why it can't.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// It has the boot manager of Windows.
    #[serde(skip)]
    pub windows_boot: bool,
    /// Free bytes, of a FAT one.
    #[serde(skip)]
    pub room: u64,
    /// Something starts from it, even if there is no system inside.
    #[serde(skip)]
    pub boots: bool,
    /// Files with names that Liminal OS also uses, of a FAT one.
    #[serde(skip)]
    pub taken: Vec<&'static str>,
    /// The partition of the only system that starts from it, of a FAT one with nothing else inside.
    #[serde(skip)]
    pub starts: Option<String>,
    /// A boot partition that an installation cut halfway left behind: nothing starts from it.
    #[serde(skip)]
    pub unfinished: bool,
    #[serde(skip)]
    pub hibernated: bool,
    /// It is only a piece of something that takes several disks or partitions.
    #[serde(skip)]
    pub piece: bool,
}

/// Options to look at a file system without changing anything in it, not even replaying its journal.
pub fn untouched(fs: &str) -> Option<&'static str> {
    Some(match fs {
        "fat32" | "ntfs" => "ro",
        "ext2" | "ext3" | "ext4" => "ro,noload",
        "btrfs" => "ro,rescue=nologreplay",
        "xfs" => "ro,norecovery,nouuid",
        "f2fs" => "ro,norecovery",
        _ => return None,
    })
}

fn kind(fs: &str) -> &str {
    match fs {
        "fat32" => "vfat",
        "ntfs" => "ntfs3",
        "ext2" | "ext3" => "ext4",
        f => f,
    }
}

/// A mounted partition, until it goes out of scope.
pub struct Mounted(pub PathBuf);

impl Mounted {
    pub fn new(device: &str, fs: &str) -> Res<Mounted> {
        let options = untouched(fs).ok_or("")?;
        let kind = kind(fs);
        let at = PathBuf::from("/run/liminal-setup/probe").join(device.trim_start_matches('/').replace('/', "-"));
        fs::create_dir_all(&at).map_err(|e| e.to_string())?;
        ask("mount", &["-t", kind, "-o", &format!("{options},nosuid,nodev,noexec"), device, &at.to_string_lossy()])?;
        Ok(Mounted(at))
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        let _ = ask("umount", &[&*self.0.to_string_lossy()]);
        let _ = fs::remove_dir(&self.0);
    }
}

fn why(es: &str, en: &str) -> Found {
    Found { why: t(es, en), ..Found::default() }
}

/// Never fails: what can't be read is just not known.
pub fn look(device: &str, fs: &str, size: u64) -> Found {
    let known = |f: &str| match f {
        "ntfs" => ntfs(device),
        "ext2" | "ext3" | "ext4" => linux(device, fs, |_| ext4_min(device)),
        "btrfs" => linux(device, fs, |at| btrfs_min(device, at)),
        "xfs" => linux(device, fs, |_| Err(t("XFS no se puede encoger", "XFS can't be shrunk"))),
        "f2fs" => linux(device, fs, |_| Err(t("F2FS no se puede encoger", "F2FS can't be shrunk"))),
        "fat32" => fat(device),
        "BitLocker" => Found {
            os: "Windows (BitLocker)".into(),
            ..why(
                "Está cifrada con BitLocker. Desactívalo en Windows y espera a que termine de descifrar.",
                "It is encrypted with BitLocker. Turn it off in Windows and wait until it finishes decrypting.",
            )
        },
        "crypto_LUKS" => why("Está cifrada", "It is encrypted"),
        _ => why("No contiene un sistema de archivos que se pueda encoger", "It has no file system that can be shrunk"),
    };
    let mut f = known(fs);
    if f.min_size != 0 && f.min_size.saturating_add(MIB) > size {
        f = Found { min_size: 0, why: t("No le sobra espacio que se pueda quitar", "It has no spare space to give up"), ..f };
    }
    f.piece = match fs {
        "btrfs" => matches!(btrfs_id(device), Ok(None)),
        _ => fs.ends_with("_raid_member") || ["LVM2_member", "zfs_member", "bcache", "bcachefs"].contains(&fs),
    };
    f
}

/// Where each boot loader writes in a partition that it shares.
const OURS: [&str; 7] = [
    "vmlinuz-linux",
    "initramfs-linux.img",
    "liminal",
    "EFI/liminal",
    "grub",
    "loader/loader.conf",
    "EFI/systemd/systemd-bootx64.efi",
];

/// The minimum of the tool, plus room to go on using it.
fn with_room(min: u64, room: u64) -> u64 {
    min.saturating_add(room.max(min / 10)).next_multiple_of(MIB)
}

fn fat(device: &str) -> Found {
    let mut f = why("Una partición FAT no se encoge", "A FAT partition is not shrunk");
    if let Ok(m) = Mounted::new(device, "fat32") {
        f.windows_boot = m.0.join("EFI/Microsoft/Boot/bootmgfw.efi").is_file();
        f.boots = m.0.join("EFI").is_dir();
        // What an installation of ours that was cut had already put there is no other system's.
        if !m.0.join(boot::PENDING).exists() {
            f.taken = OURS.into_iter().filter(|p| m.0.join(p).exists()).collect();
        }
        f.starts = only_system(&m.0);
        f.unfinished = unfinished(&m.0);
        f.room = free_space(&m.0);
    }
    f
}

/// The UUID of the root of the system that owns a boot partition: `None` if it has anything that is not known to be of that one.
fn only_system(boot: &Path) -> Option<String> {
    let names = |d: &str| -> Vec<String> {
        let all = fs::read_dir(boot.join(d)).into_iter().flatten().flatten();
        all.map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    };
    let known = |n: &String| {
        ["EFI", "loader", "grub", "liminal", "limine.conf"].contains(&n.as_str())
            || ["vmlinuz-", "initramfs-"].iter().any(|p| n.starts_with(p))
            || n.ends_with("-ucode.img")
    };
    let ours = |n: &String| ["BOOT", "liminal", "systemd", "Linux"].contains(&n.as_str());
    if !names("").iter().all(known) || !names("EFI").iter().all(ours) || !names("EFI/Linux").is_empty() {
        return None;
    }
    // With its own Secure Boot keys, the menu of Limine is next to it.
    let menus = ["limine.conf", "EFI/BOOT/limine.conf", "EFI/liminal/limine.conf", "grub/grub.cfg"];
    let mut menus = menus.map(str::to_owned).to_vec();
    menus.extend(names("loader/entries").into_iter().map(|n| format!("loader/entries/{n}")));
    let text: String = menus.iter().filter_map(|m| fs::read_to_string(boot.join(m)).ok()).collect::<Vec<_>>().join("\n");
    let mut roots = text.split_whitespace().filter_map(|w| {
        let id = w.strip_prefix("root=UUID=").or_else(|| w.strip_prefix("rd.luks.name=")?.split('=').next())?;
        Some(id.to_lowercase())
    });
    let first = roots.next()?;
    roots.all(|r| r == first).then_some(first)
}

/// Just formatted, or with the notice that is there until the installation ends.
fn unfinished(boot: &Path) -> bool {
    let notice = small_text(&boot.join("limine.conf")).is_some_and(|t| t.starts_with(boot::NOTICE));
    notice || fs::read_dir(boot).is_ok_and(|mut d| d.next().is_none())
}

pub fn free_space(at: &Path) -> u64 {
    let ask = ask("stat", &["-f", "-c", "%a %S", &at.to_string_lossy()]).unwrap_or_default();
    let mut n = ask.split_whitespace().filter_map(|n| n.parse::<u64>().ok());
    n.next().unwrap_or(0).saturating_mul(n.next().unwrap_or(0))
}

/// Windows leaves the memory in this file when it hibernates, which is also what «fast startup» does on every shutdown.
fn hibernated(root: &Path) -> bool {
    let mut magic = [0u8; 4];
    let read = fs::File::open(root.join("hiberfil.sys")).and_then(|mut f| f.read_exact(&mut magic));
    read.is_ok() && ["hibr", "rstr"].iter().any(|m| magic.eq_ignore_ascii_case(m.as_bytes()))
}

fn ntfs(device: &str) -> Found {
    let Ok(m) = Mounted::new(device, "ntfs") else {
        return why("No se puede leer; revísala desde Windows", "It can't be read; check it from Windows");
    };
    let os = if m.0.join("Windows/System32").is_dir() { "Windows".to_owned() } else { String::new() };
    let hibernated = hibernated(&m.0);
    drop(m);
    if hibernated {
        return Found {
            os,
            hibernated,
            ..why(
                "Windows está hibernado. Entra en Windows, desactiva el inicio rápido y apágalo con «Apagar».",
                "Windows is hibernated. Start Windows, turn off fast startup and choose “Shut down”.",
            )
        };
    }
    match ask("ntfsresize", &["--info", "--no-progress-bar", device]) {
        Ok(out) => match ntfs_min(&out) {
            Some(min) => Found { os, min_size: with_room(min, 5 << 30), ..Found::default() },
            None => Found { os, ..why("No se sabe cuánto ocupa", "It is not known how much it holds") },
        },
        Err(_) => Found {
            os,
            ..why(
                "Tiene errores o un cierre pendiente. Entra en Windows, ejecuta «chkdsk /f» y apágalo con «Apagar».",
                "It has errors or was not shut down cleanly. Start Windows, run “chkdsk /f” and choose “Shut down”.",
            )
        },
    }
}

fn ntfs_min(out: &str) -> Option<u64> {
    out.lines().find_map(|l| l.strip_prefix("You might resize at ")?.split(' ').next()?.parse().ok())
}

fn linux(device: &str, fs: &str, min: impl Fn(&Path) -> Res<u64>) -> Found {
    let Ok(m) = Mounted::new(device, fs) else {
        return why("No se puede leer", "It can't be read");
    };
    let os = os_name(&m.0);
    let boots = ["grub", "grub2", "loader"].iter().any(|d| m.0.join(d).is_dir());
    match min(&m.0) {
        Ok(n) => Found { os, boots, min_size: with_room(n, 2 << 30), ..Found::default() },
        Err(why) => Found { os, boots, why, ..Found::default() },
    }
}

pub fn os_name(root: &Path) -> String {
    // The subvolumes where distributions put the system.
    for sub in ["", "@", "root", "@rootfs"] {
        if root.join(sub).join(boot::UNFINISHED).is_file() {
            return t("Liminal OS (sin terminar)", "Liminal OS (unfinished)");
        }
        for file in ["etc/os-release", "usr/lib/os-release"] {
            if let Some(n) = small_text(&root.join(sub).join(file)).and_then(|t| pretty_name(&t)) {
                return n;
            }
        }
    }
    String::new()
}

/// The disk may be anyone's: a pipe would wait for ever and a huge file would fill the memory.
pub fn small_text(path: &Path) -> Option<String> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut text = Vec::new();
    fs::File::open(path).ok()?.take(64 << 10).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

fn pretty_name(text: &str) -> Option<String> {
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    let v = value("PRETTY_NAME").or_else(|| value("NAME"))?.trim_matches(['"', '\'']);
    // Someone else's text, that will be shown.
    Some(v.chars().filter(|c| !c.is_control()).take(60).collect::<String>()).filter(|v| !v.is_empty())
}

fn ext4_min(device: &str) -> Res<u64> {
    let unknown = || t("No se sabe cuánto ocupa", "It is not known how much it holds");
    let head = ask("dumpe2fs", &["-h", device])?;
    let value = |key: &str| head.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
    if value("Filesystem state:") != Some("clean")
        || value("Filesystem features:").is_some_and(|f| f.split(' ').any(|w| w == "needs_recovery"))
    {
        return Err(t(
            "No se cerró bien. Arranca su sistema y apágalo con normalidad.",
            "It was not closed cleanly. Start its system and shut it down normally.",
        ));
    }
    let block: u64 = value("Block size:").and_then(|b| b.parse().ok()).ok_or_else(unknown)?;
    let out = ask("resize2fs", &["-P", device]).map_err(|_| unknown())?;
    let blocks: u64 = out.lines().find_map(|l| l.rsplit_once(": ")?.1.trim().parse().ok()).ok_or_else(unknown)?;
    blocks.checked_mul(block).ok_or_else(unknown)
}

fn btrfs_min(device: &str, at: &Path) -> Res<u64> {
    let unknown = || t("No se sabe cuánto ocupa", "It is not known how much it holds");
    if btrfs_id(device)?.is_none() {
        return Err(t("Se reparte entre varios discos", "It is spread over several disks"));
    }
    let out = ask("btrfs", &["inspect-internal", "min-dev-size", &at.to_string_lossy()]).map_err(|_| unknown())?;
    out.split_whitespace().next().and_then(|n| n.parse().ok()).ok_or_else(unknown)
}

/// The number of the only device it has.
pub fn btrfs_id(device: &str) -> Res<Option<String>> {
    let out = ask("btrfs", &["filesystem", "show", device])?;
    let ids: Vec<&str> = out.lines().filter_map(|l| l.trim().strip_prefix("devid")?.split_whitespace().next()).collect();
    Ok(match ids[..] {
        [id] if out.contains("Total devices 1 ") => Some(id.to_owned()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names() {
        let root = std::env::temp_dir().join(format!("liminal-setup-probe-{}", std::process::id()));
        fs::create_dir_all(root.join("etc")).unwrap();
        fs::create_dir_all(root.join("usr/lib")).unwrap();
        // Nobody writes in it: opening it would wait for ever.
        assert!(std::process::Command::new("mkfifo").arg(root.join("etc/os-release")).status().unwrap().success());
        fs::write(root.join("usr/lib/os-release"), "NAME=Otro\n").unwrap();
        let name = os_name(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(name, "Otro");
    }

    #[test]
    fn owner_of_the_boot() {
        let d = std::env::temp_dir().join(format!("liminal-boot-{}", std::process::id()));
        for dir in ["EFI/BOOT", "EFI/liminal", "loader/entries"] {
            fs::create_dir_all(d.join(dir)).unwrap();
        }
        fs::write(d.join("vmlinuz-linux"), "").unwrap();
        assert_eq!(only_system(&d), None);
        fs::write(d.join("limine.conf"), "/Liminal OS\n  cmdline: root=UUID=2b37-A rw\n").unwrap();
        assert_eq!(only_system(&d).as_deref(), Some("2b37-a"));
        let entry = d.join("loader/entries/a.conf");
        fs::write(&entry, "options rd.luks.name=2b37-a=liminal-root root=/dev/mapper/liminal-root rw\n").unwrap();
        assert_eq!(only_system(&d).as_deref(), Some("2b37-a"));
        fs::write(&entry, "efi /EFI/liminal/a.efi\n# root=UUID=2b37-a rw\n").unwrap();
        fs::rename(d.join("limine.conf"), d.join("EFI/liminal/limine.conf")).unwrap();
        assert_eq!(only_system(&d).as_deref(), Some("2b37-a"));
        fs::write(&entry, "options root=UUID=other rw\n").unwrap();
        assert_eq!(only_system(&d), None);
        fs::remove_file(&entry).unwrap();
        fs::create_dir_all(d.join("EFI/fedora")).unwrap();
        assert_eq!(only_system(&d), None);
        fs::remove_dir_all(&d).unwrap();
        fs::create_dir_all(&d).unwrap();
        assert!(unfinished(&d));
        fs::write(d.join("limine.conf"), "timeout: 2\n").unwrap();
        assert!(!unfinished(&d));
        fs::write(d.join("limine.conf"), boot::notice("")).unwrap();
        assert!(unfinished(&d) && only_system(&d).is_none());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn outputs() {
        assert_eq!(ntfs_min("x\nYou might resize at 71016448 bytes or 72 MB (freeing 75090 MB).\n"), Some(71016448));
        assert_eq!(ntfs_min("ERROR"), None);
        assert_eq!(pretty_name("NAME=\"A\"\nPRETTY_NAME=\"Fedora Linux 43\"\n").as_deref(), Some("Fedora Linux 43"));
        assert_eq!(pretty_name("NAME='B\u{1b}[2J'\n").as_deref(), Some("B[2J"));
        assert_eq!(pretty_name(""), None);
        assert_eq!(with_room(100 << 30, 5 << 30), 110 << 30);
        assert_eq!(with_room(1, 5 << 30), (5 << 30) + MIB);
    }

    #[test]
    fn hibernation() {
        let d = std::env::temp_dir().join(format!("liminal-hiber-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        for (bytes, yes) in
            [(&b"HIBR0000"[..], true), (b"hibr0000", true), (b"wake0000", false), (b"\0\0\0\0", false), (b"", false)]
        {
            fs::write(d.join("hiberfil.sys"), bytes).unwrap();
            assert_eq!(hibernated(&d), yes, "{bytes:?}");
        }
        fs::remove_dir_all(&d).unwrap();
        assert!(!hibernated(&d));
    }
}
