//! The space of the disk where the memory is kept while the computer is off. Shared by `liminal`, which says how things are, and
//! `liminal-admin`, which changes them.
//!
//! It is a swap file in a place of its own: in Btrfs, a subvolume that the copies of the system leave out. zram is still used
//! first. Nothing is written in the boot menus: `systemd` notes where the memory is in a variable of the firmware, removes the
//! note before going back to it, and a normal start also removes it. So the same memory is never used twice, and it works the
//! same with any boot loader.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Where the system says that swap and mounts are.
pub const FOLDER: &str = "/var/lib/liminal/swap";
pub const FILE: &str = "/var/lib/liminal/swap/file";
/// From the top of the disk, next to `@`.
pub const SUBVOLUME: &str = "@liminal-swap";
pub const UNITS: &str = "etc/systemd/system";
pub const MOUNT: &str = "var-lib-liminal-swap.mount";
pub const SWAP: &str = "var-lib-liminal-swap-file.swap";
/// What `systemctl enable` creates.
const ENABLED: &str = "etc/systemd/system/swap.target.wants/var-lib-liminal-swap-file.swap";
/// Compressed memory of half the RAM at most. If it can be as big as the RAM, what fills it does not fit in the half that is
/// left to prepare the image, and the kernel gives up hibernating. It is sorted after the general settings.
pub const ZRAM: &str = "etc/systemd/zram-generator.conf.d/60-liminal-hibernacion.conf";
pub const ZRAM_SIZE: &str = "[zram0]\nzram-size = min(ram / 2, 8192)\n";
/// How long a suspended computer waits before hibernating, for `systemd-sleep`. Without the file, it does not.
pub const AFTER: &str = "/etc/systemd/sleep.conf.d/60-liminal.conf";
/// Held by whoever is changing this.
pub const LOCK: &str = "/run/liminal/hibernation.lock";
/// What has to be left free: a disk without room stops the updates, and Btrfs works badly.
const SPARE: u64 = 4 << 30;
const GIB: u64 = 1 << 30;

/// Size of the file for a computer with this memory. The memory is saved compressed and never more than half of it at once, but
/// the rest has to go somewhere: with this, there is always enough.
pub fn needed(memory: u64) -> u64 {
    (memory.div_ceil(GIB) + 1) * GIB
}

/// Memory of the computer, in bytes.
pub fn memory() -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    line.trim().strip_suffix("kB")?.trim().parse::<u64>().ok().map(|k| k * 1024)
}

/// Folder of the disk, type and device of what is mounted in `/`.
fn root(mountinfo: &str) -> Option<(String, String, String)> {
    mountinfo.lines().rev().find_map(|l| {
        let (left, right) = l.split_once(" - ")?;
        let mut left = left.split(' ').skip(3);
        let folder = left.next()?;
        if left.next()? != "/" {
            return None;
        }
        let mut right = right.split(' ');
        Some((folder.to_owned(), right.next()?.to_owned(), right.next()?.to_owned()))
    })
}

pub struct Place {
    pub kind: String,
    pub device: String,
}

/// Where the file would go, or a word that says why hibernating is not possible here:
/// `kernel` (it does not allow it: Secure Boot, for example), `firmware`, `copy` (started from a copy of the system, or it has
/// just gone back to one), `filesystem`.
pub fn place() -> Result<Place, &'static str> {
    let read = |p: &str| fs::read_to_string(p).unwrap_or_default();
    // The mode in use is the one between brackets.
    if !read("/sys/power/state").split_whitespace().any(|s| s == "disk") || read("/sys/power/disk").contains("[disabled]") {
        return Err("kernel");
    }
    if !Path::new("/sys/firmware/efi/efivars").is_dir() {
        return Err("firmware");
    }
    let (folder, kind, device) = root(&read("/proc/self/mountinfo")).ok_or("filesystem")?;
    if kind == "btrfs" && folder.starts_with("/@liminal/") {
        return Err("copy");
    }
    if !["btrfs", "ext4", "xfs", "f2fs"].contains(&kind.as_str()) || disks_of(&kind, &device) > 1 {
        return Err("filesystem");
    }
    Ok(Place { kind, device })
}

/// Btrfs can use several disks, and then the place of a file means nothing to who reads it at startup.
fn disks_of(kind: &str, device: &str) -> usize {
    if kind != "btrfs" {
        return 1;
    }
    let Some(name) = fs::canonicalize(device).ok().and_then(|d| Some(d.file_name()?.to_owned())) else { return 1 };
    let all = fs::read_dir("/sys/fs/btrfs").into_iter().flatten().flatten().map(|d| d.path().join("devices"));
    all.filter(|d| d.join(&name).exists()).map(|d| fs::read_dir(d).map_or(1, Iterator::count)).next().unwrap_or(1)
}

/// Whether the disk of the system has room for it.
pub fn fits(size: u64, free: u64) -> bool {
    free >= size + SPARE
}

/// Whether the usual start is with the kernel that is running: after updating it, or having chosen the previous one in the
/// menu, it is not. That its files are there says nothing, because those of the previous one are kept; its package does.
pub fn same_kernel() -> bool {
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    usual(Path::new("/"), release.trim())
}

/// The boot menus start `linux` by themselves; another one, such as `linux-lts`, only if it is the only one.
fn usual(root: &Path, release: &str) -> bool {
    let modules = root.join("usr/lib/modules");
    let package = |v: &Path| fs::read_to_string(modules.join(v).join("pkgbase")).unwrap_or_default().trim().to_owned();
    let all = fs::read_dir(&modules).into_iter().flatten().flatten().map(|d| d.file_name());
    let main = |v: std::ffi::OsString| package(Path::new(&v)) == "linux" && installed(root, &v.to_string_lossy());
    installed(root, release) && (package(Path::new(release)) == "linux" || !all.into_iter().any(main))
}

pub fn installed(root: &Path, release: &str) -> bool {
    let Ok(name) = fs::read_to_string(root.join("usr/lib/modules").join(release).join("pkgbase")) else { return false };
    let start = format!("{}-", name.trim());
    let image = format!("usr/lib/modules/{release}/vmlinuz");
    let packages = fs::read_dir(root.join("var/lib/pacman/local")).into_iter().flatten().flatten();
    let own = packages.filter(|p| p.file_name().to_string_lossy().starts_with(&start));
    own.filter_map(|p| fs::read_to_string(p.path().join("files")).ok()).any(|f| f.lines().any(|l| l == image))
}

/// Whether the compressed memory in use leaves room to hibernate. Its size only changes when the computer starts.
pub fn zram_leaves_room() -> bool {
    let size = |d: fs::DirEntry| {
        let name = d.file_name().to_string_lossy().starts_with("zram");
        name.then(|| fs::read_to_string(d.path().join("disksize")).ok()?.trim().parse::<u64>().ok()).flatten()
    };
    let used = fs::read_dir("/sys/block").into_iter().flatten().flatten().filter_map(size).sum();
    memory().is_none_or(|m| room(used, m))
}

/// The generator rounds to MiB.
fn room(zram: u64, memory: u64) -> bool {
    zram <= memory / 2 + (1 << 20)
}

/// It is set up and in use.
pub fn active() -> bool {
    configured(Path::new("/")) && in_use(&fs::read_to_string("/proc/swaps").unwrap_or_default())
}

fn in_use(swaps: &str) -> bool {
    swaps.lines().any(|l| l.split_whitespace().next() == Some(FILE))
}

/// Whether a system, which is not always the one that is running, uses it when it starts. It is the last thing that is written
/// when turning it on, and the first that is removed: without it, the rest is what a cut left.
pub fn configured(root: &Path) -> bool {
    root.join(ENABLED).is_symlink()
}

/// Minutes suspended before hibernating.
pub fn after() -> Option<u32> {
    minutes(&fs::read_to_string(AFTER).unwrap_or_default())
}

fn minutes(text: &str) -> Option<u32> {
    text.lines().find_map(|l| l.trim().strip_prefix("HibernateDelaySec=")?.strip_suffix("min")?.parse().ok())
}

pub fn after_text(minutes: u32) -> String {
    format!("[Sleep]\nHibernateDelaySec={minutes}min\n")
}

/// Removes the settings that only make sense while it is on.
pub fn sweep_settings(system: &Path) {
    if !configured(system) {
        let units = system.join(UNITS);
        for f in [system.join(ZRAM), units.join(SWAP), units.join(MOUNT)] {
            let _ = fs::remove_file(f);
        }
    }
}

/// What is left by something that was cut, or by going back to a copy of the system from before turning it on: `top` is the
/// whole disk, and `system` the one that starts. Only for root.
pub fn leftover(top: &Path, system: &Path) -> Option<PathBuf> {
    let there = top.join(SUBVOLUME);
    (there.is_dir() && !configured(system)).then_some(there)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(needed(15 * GIB + 1), 17 * GIB);
        assert_eq!(needed(16 * GIB), 17 * GIB);
        assert!(memory().is_some_and(|m| m > 256 << 20));
        assert!(fits(5 * GIB, 9 * GIB) && !fits(5 * GIB, 9 * GIB - 1) && !fits(5 * GIB, 0));
    }

    #[test]
    fn where_the_system_is() {
        let t = "29 1 0:25 /@ / rw,noatime shared:1 - btrfs /dev/mapper/liminal-root rw\n40 29 0:25 /@home /home rw - btrfs /dev/mapper/liminal-root rw\n";
        assert_eq!(root(t), Some(("/@".into(), "btrfs".into(), "/dev/mapper/liminal-root".into())));
        assert_eq!(root("40 29 0:25 / /home rw - ext4 /dev/sda1 rw\n"), None);
    }

    #[test]
    fn compressed_memory() {
        // 2 GiB of RAM, of which the kernel keeps some.
        let memory = 2_020_352 * 1024;
        assert!(room(0, memory) && room(memory / 2, memory) && !room(memory, memory));
        assert!(room(8 * GIB, 16 * GIB) && !room(8 * GIB, 12 * GIB));
        let root = std::env::temp_dir().join(format!("liminal-zram-{}", std::process::id()));
        let files = [ZRAM.to_owned(), format!("{UNITS}/{SWAP}"), format!("{UNITS}/{MOUNT}")].map(|f| root.join(f));
        for f in &files {
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, "").unwrap();
        }
        fs::create_dir_all(root.join(ENABLED).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(format!("/{UNITS}/{SWAP}"), root.join(ENABLED)).unwrap();
        sweep_settings(&root);
        assert!(files.iter().all(|f| f.exists()));
        // Cut before being enabled, or after being disabled.
        fs::remove_file(root.join(ENABLED)).unwrap();
        sweep_settings(&root);
        assert!(!files.iter().any(|f| f.exists()));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn time_before_hibernating() {
        assert_eq!(minutes(&after_text(120)), Some(120));
        assert_eq!((minutes(""), minutes("[Sleep]\n#HibernateDelaySec=2h\n")), (None, None));
    }

    #[test]
    fn in_use_or_not() {
        let head = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n/dev/zram0 partition 1996\t0\t100\n";
        assert!(!in_use(head));
        assert!(in_use(&format!("{head}{FILE}                             file\t\t5242876\t\t0\t\t1\n")));
    }

    #[test]
    fn the_previous_kernel_is_not_the_usual_one() {
        let root = std::env::temp_dir().join(format!("liminal-nucleos-{}", std::process::id()));
        for release in ["7.3.8-arch1-1", "7.3.9-arch1-1"] {
            let modules = root.join("usr/lib/modules").join(release);
            fs::create_dir_all(&modules).unwrap();
            fs::write(modules.join("vmlinuz"), "").unwrap();
            fs::write(modules.join("pkgbase"), "linux\n").unwrap();
        }
        let package = root.join("var/lib/pacman/local/linux-7.3.9.arch1-1");
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("files"), "%FILES%\nusr/lib/modules/7.3.9-arch1-1/vmlinuz\n").unwrap();
        assert!(installed(&root, "7.3.9-arch1-1"));
        assert!(!installed(&root, "7.3.8-arch1-1") && !installed(&root, "7.3.7-arch1-1"));
        // One with long support, next to it and alone.
        let long = root.join("usr/lib/modules/6.18.67-1-lts");
        fs::create_dir_all(&long).unwrap();
        fs::write(long.join("pkgbase"), "linux-lts\n").unwrap();
        let other = root.join("var/lib/pacman/local/linux-lts-6.18.67-1");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("files"), "%FILES%\nusr/lib/modules/6.18.67-1-lts/vmlinuz\n").unwrap();
        assert!(usual(&root, "7.3.9-arch1-1") && installed(&root, "6.18.67-1-lts") && !usual(&root, "6.18.67-1-lts"));
        fs::remove_dir_all(&package).unwrap();
        assert!(usual(&root, "6.18.67-1-lts") && !usual(&root, "7.3.9-arch1-1"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn leftovers() {
        let top = std::env::temp_dir().join(format!("liminal-hibernation-{}", std::process::id()));
        let system = top.join("@");
        fs::create_dir_all(system.join(ENABLED).parent().unwrap()).unwrap();
        assert_eq!(leftover(&top, &system), None);
        fs::create_dir_all(top.join(SUBVOLUME)).unwrap();
        assert_eq!(leftover(&top, &system), Some(top.join(SUBVOLUME)));
        fs::write(system.join(UNITS).join(SWAP), "").unwrap();
        assert!(leftover(&top, &system).is_some());
        std::os::unix::fs::symlink(format!("/{UNITS}/{SWAP}"), system.join(ENABLED)).unwrap();
        assert_eq!(leftover(&top, &system), None);
        fs::remove_dir_all(&top).unwrap();
    }
}
