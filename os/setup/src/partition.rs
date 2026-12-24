//! Writes in the disk what `layout` worked out, and mounts it.
use crate::{
    Res, boot,
    disks::{self, Disk, Table},
    layout::{Layout, Slot, Use},
    probe,
    sys::{Job, check_cancel, cmd, firm, log},
    ui::{Percent, gib, progress, t},
};
use std::{fs, os::unix::fs::OpenOptionsExt};

pub const ROOT: &str = "/run/liminal-setup/root";
pub const WORK: &str = "/run/liminal-setup/work";
/// Subvolumes and where they go. The snapshots of `/` then leave out logs and downloaded packages.
const VOLUMES: [(&str, &str); 4] = [("@", "/"), ("@home", "/home"), ("@log", "/var/log"), ("@pkg", "/var/cache/pacman/pkg")];

pub fn sector(disk: &str) -> Res<u64> {
    let s = cmd("blockdev", &["--getss", disk])?.trim().parse::<u64>().map_err(|e| format!("blockdev: {e}"))?;
    if s.is_power_of_two() && (512..=65536).contains(&s) { Ok(s) } else { Err(format!("blockdev: sector {s}")) }
}

/// That it is still the disk that was planned for, down to its last partition, and that nobody is using it.
fn still(d: &Disk) -> Res {
    let changed = || {
        t(
            &format!("{} ha cambiado desde que lo elegiste. No se ha escrito nada; vuelve a empezar.", d.path),
            &format!("{} has changed since you chose it. Nothing has been written; start again.", d.path),
        )
    };
    let now = disks::quick()?.into_iter().find(|n| n.path == d.path).ok_or_else(changed)?;
    let content = |d: &Disk| d.parts.iter().map(|p| (p.path.clone(), p.start, p.size, p.fs.clone())).collect::<Vec<_>>();
    if (&now.id, &now.serial, &now.model, now.size, &now.layout.text) != (&d.id, &d.serial, &d.model, d.size, &d.layout.text)
        || !now.blocked.is_empty()
        || content(&now) != content(d)
    {
        return Err(changed());
    }
    // The kernel refuses this if any of its partitions is mounted, even where this program can't see it.
    fs::OpenOptions::new().read(true).custom_flags(libc::O_EXCL).open(&d.path).map(drop).map_err(|e| {
        t(
            &format!("{} está en uso ({e}). No se ha escrito nada.", d.path),
            &format!("{} is in use ({e}). Nothing has been written.", d.path),
        )
    })
}

fn busy(e: &str) -> bool {
    e.contains("in use") || e.contains("busy")
}

/// The system looks at the partitions for a moment whenever something changes in the disk, and nothing can be done meanwhile.
fn waiting(what: impl Fn() -> Res) -> Res {
    for _ in 0..15 {
        firm("udevadm", &["settle", "--timeout=30"])?;
        match what() {
            Err(e) if busy(&e) => std::thread::sleep(std::time::Duration::from_secs(1)),
            done => return done,
        }
    }
    what()
}

/// Has the kernel read the table again, which it only does if nobody has any of the partitions open.
fn reread(disk: &str) -> Res {
    waiting(|| firm("blockdev", &["--rereadpt", disk]).map(drop))?;
    firm("udevadm", &["settle", "--timeout=30"]).map(drop)
}

/// From here on the disk changes.
pub fn apply(l: &Layout) -> Res {
    let d = &l.disk;
    let script = l.script()?;
    log(&format!("Tabla de {} antes:\n{}\nTabla nueva:\n{script}", d.path, d.layout.text));
    still(d)?;
    reread(&d.path).map_err(|e| {
        if !busy(&e) {
            return e;
        }
        t(
            &format!(
                "Otro programa está usando {}. No se ha escrito nada. Ciérralo, o reinicia el equipo, y vuelve a intentarlo.",
                d.path
            ),
            &format!(
                "Another program is using {}. Nothing has been written. Close it, or restart the computer, and try again.",
                d.path
            ),
        )
    })?;
    check_cancel()?;
    for s in &l.slots {
        if s.shrunk().is_some() {
            shrink(s)?;
        }
    }
    if l.fresh {
        // Without this, what a previous system left could be found again in the new partitions.
        for p in &l.deleted {
            firm("wipefs", &["-af", &p.path])?;
        }
        firm("wipefs", &["-af", &d.path])?;
    } else if l.slots.len() == d.layout.rows.len()
        && l.slots.iter().zip(&d.layout.rows).all(|(s, r)| s.rest == r.rest && s.size == r.size)
    {
        // Only existing partitions are used, as they are.
        return Ok(());
    } else {
        if Table::read(&d.path)?.text != d.layout.text {
            return Err(t(
                "La tabla de particiones ha cambiado; no se modifica.",
                "The partition table has changed; it is not modified.",
            ));
        }
    }
    let write = |script: &str| {
        let args = ["--lock=yes", "--wipe", "never", "--wipe-partitions", "never", &d.path];
        // It refuses, before writing anything, while anyone has a partition open.
        waiting(|| Job::new("sfdisk", &args).input(script).firm().run().map(drop))?;
        firm("udevadm", &["settle", "--timeout=30"])
    };
    // If someone opened a partition meanwhile, the table is written but the kernel goes on with the old one.
    let result = write(&script).and_then(|_| verify(l).or_else(|_| reread(&d.path).and_then(|()| verify(l))));
    if let Err(e) = result {
        if !l.fresh {
            // Nothing has been formatted yet: with the old table everything is where it was.
            let back = write(&d.layout.text);
            log(&format!("Se devuelve la tabla anterior: {back:?}"));
        }
        return Err(e);
    }
    Ok(())
}

/// Compares the disk and the kernel's idea of it with the plan, before formatting anything.
fn verify(l: &Layout) -> Res {
    let bad = |p: &str| {
        t(
            &format!("la tabla de particiones no ha quedado como se esperaba ({p}); no se ha formateado nada"),
            &format!("the partition table is not as expected ({p}); nothing has been formatted"),
        )
    };
    let now = Table::read(&l.disk.path)?;
    if now.rows.len() != l.slots.len() {
        return Err(bad(&l.disk.path));
    }
    for s in &l.slots {
        let row = now.rows.iter().find(|r| r.path == s.path).ok_or_else(|| bad(&s.path))?;
        let size: u64 = cmd("blockdev", &["--getsize64", &s.path])?.trim().parse().unwrap_or(0);
        // In sectors of 512, whatever those of the disk are.
        let start = fs::read_to_string(format!("/sys/class/block/{}/start", s.path.trim_start_matches("/dev/")));
        let start = start.ok().and_then(|n| n.trim().parse::<u64>().ok()).map(|n| n * 512);
        if (row.start, row.size, row.field("uuid").to_uppercase()) != (s.start, s.size, s.uuid().to_uppercase())
            || (start, size) != (Some(s.start), s.size)
        {
            return Err(bad(&s.path));
        }
    }
    Ok(())
}

/// The file system first: the partition is only cut when nothing is left in what is taken from it.
fn shrink(s: &Slot) -> Res {
    let (device, size) = (s.path.as_str(), s.size.to_string());
    log(&format!("{device} se encoge a {} ({size} bytes)", gib(s.size)));
    let failed = |e: String| {
        t(
            &format!("No se ha podido encoger {device}; la partición conserva su tamaño. {e}"),
            &format!("{device} could not be shrunk; the partition keeps its size. {e}"),
        )
    };
    // A failing disk accepts what is written and only says at the end that it could not keep it.
    let halfway = |e: String| {
        t(
            &format!(
                "No se ha podido terminar de encoger {device}, y puede haber quedado dañada. No se ha tocado nada más. Antes de usarla, repárala: en Windows, con «chkdsk /f». {e}"
            ),
            &format!(
                "{device} could not be shrunk to the end, and it may be damaged. Nothing else has been touched. Before using it, repair it: in Windows, with “chkdsk /f”. {e}"
            ),
        )
    };
    match s.old.as_ref().map_or("", |o| o.fs.as_str()) {
        "ntfs" => {
            cmd("ntfsresize", &["--no-action", "--no-progress-bar", "--size", &size, device]).map_err(failed)?;
            let mut percent = Percent::default();
            let mut read = |text: &str| percent.feed(text);
            // It asks for confirmation. With --force it would also skip its own checks.
            Job::new("ntfsresize", &["--size", &size, device]).input("y\n").on_text(&mut read).firm().run().map_err(halfway)?;
        }
        "ext2" | "ext3" | "ext4" => {
            // It ends with 1 if it corrected something, which is also fine.
            let check = firm("sh", &["-c", "e2fsck -f -p \"$1\" || [ $? -eq 1 ]", "sh", device]);
            check.map_err(failed)?;
            firm("resize2fs", &[device, &format!("{}K", s.size / 1024)]).map_err(halfway)?;
            firm("sh", &["-c", "e2fsck -f -p \"$1\" || [ $? -eq 1 ]", "sh", device]).map_err(halfway)?;
        }
        "btrfs" => {
            let id = probe::btrfs_id(device)?.ok_or_else(|| failed(String::new()))?;
            fs::create_dir_all(WORK).map_err(|e| failed(e.to_string()))?;
            firm("mount", &["-t", "btrfs", "-o", "subvolid=5,skip_balance,nosuid,nodev,noexec", device, WORK]).map_err(failed)?;
            let done = firm("btrfs", &["filesystem", "resize", &format!("{id}:{size}"), WORK]);
            let closed = firm("umount", &[WORK]);
            done.and(closed).map_err(failed)?;
        }
        f => return Err(failed(f.to_owned())),
    }
    firm("udevadm", &["settle", "--timeout=30"]).map(drop)
}

/// A partition of the new system, open and with its file system.
pub struct Volume {
    /// What is mounted: with encryption, not the partition.
    pub device: String,
    pub partition: String,
    pub used: Use,
    /// Name of the open encrypted volume, or empty.
    pub mapper: String,
}

fn mapper(mount: &str) -> String {
    match mount {
        "/" => "liminal-root".into(),
        m => format!("liminal{}", if m.starts_with('/') { m.replace('/', "-") } else { format!("-{m}") }),
    }
}

/// Formats what has to be formatted. The first is `/`, and the others are after the folder that contains them.
pub fn format(l: &Layout, password: &str) -> Res<Vec<Volume>> {
    let mut v = vec![];
    // What there was at the same place of the disk before could pass for the content of a new partition.
    for (s, _) in l.uses().filter(|(_, u)| u.format) {
        cmd("wipefs", &["-af", &s.path])?;
    }
    // The boot partition first: from then on, whoever starts the disk is told that the installation did not end.
    let boot = |s: &Slot| l.esp().is_some_and(|(e, _)| e.path == s.path);
    let mut uses: Vec<_> = l.uses().enumerate().collect();
    uses.sort_by_key(|(_, (s, _))| !boot(s));
    let all = uses.len() as f64;
    for (done, (i, (s, used))) in uses.into_iter().enumerate() {
        let mut volume = Volume { device: s.path.clone(), partition: s.path.clone(), used: used.clone(), mapper: String::new() };
        if used.format {
            if used.encrypt {
                volume.mapper = if used.mount.is_empty() { format!("liminal-{i}") } else { mapper(&used.mount) };
                encrypt(&mut volume, password)?;
            }
            make(used, &volume.device)?;
            if boot(s) {
                boot::warn_unfinished(&volume.device)?;
            }
        }
        v.push(volume);
        progress(0.1 + 0.6 * (done + 1) as f64 / all);
    }
    cmd("udevadm", &["settle", "--timeout=30"])?;
    v.sort_by_key(|v| (!v.used.mount.starts_with('/'), v.used.mount.trim_end_matches('/').matches('/').count()));
    Ok(v)
}

fn encrypt(v: &mut Volume, password: &str) -> Res {
    let format = ["luksFormat", "--type", "luks2", "--batch-mode", "--label", "liminal-luks", "--key-file", "-", &v.partition];
    Job::new("cryptsetup", &format).input(password).run()?;
    // Trims reveal how much space is free, but without them an SSD wears out sooner.
    let open = ["open", "--allow-discards", "--persistent", "--key-file", "-", &v.partition, &v.mapper];
    Job::new("cryptsetup", &open).input(password).run()?;
    v.device = format!("/dev/mapper/{}", v.mapper);
    Ok(())
}

fn make(u: &Use, device: &str) -> Res {
    let upper = u.label.to_uppercase();
    let (program, options, flag, label): (_, &[&str], _, _) = match u.fs.as_str() {
        "btrfs" => ("mkfs.btrfs", &["-f"], "-L", &u.label),
        "ext4" => ("mkfs.ext4", &["-F", "-q"], "-L", &u.label),
        "ext3" => ("mkfs.ext3", &["-F", "-q"], "-L", &u.label),
        "ext2" => ("mkfs.ext2", &["-F", "-q"], "-L", &u.label),
        "xfs" => ("mkfs.xfs", &["-f"], "-L", &u.label),
        "f2fs" => ("mkfs.f2fs", &["-f"], "-l", &u.label),
        "fat32" => ("mkfs.fat", &["-F", "32"], "-n", &upper),
        "swap" => ("mkswap", &[], "-L", &u.label),
        f => return Err(t(&format!("no se puede crear {f}"), &format!("{f} can't be created"))),
    };
    let mut args = options.to_vec();
    if !label.is_empty() {
        args.extend([flag, label]);
    }
    args.push(device);
    // Some cards and USB drives take very long to discard what they had. It can be cancelled.
    Job::new(program, &args).unlimited().run().map(drop)
}

/// One line of fstab: folder, options and order of revision.
struct Line {
    at: String,
    options: String,
    check: u8,
}

fn lines(v: &Volume, all: &[Volume]) -> Vec<Line> {
    let line = |options: &str, check| vec![Line { at: v.used.mount.clone(), options: options.into(), check }];
    let main = v.used.mount == "/";
    match v.used.fs.as_str() {
        "btrfs" if main => {
            let own = |at: &str| at == "/" || !all.iter().any(|o| o.used.mount == at);
            let volumes = VOLUMES.iter().filter(|(_, at)| own(at));
            volumes
                .map(|(name, at)| Line {
                    at: at.to_string(),
                    options: format!("noatime,compress=zstd:1,subvol=/{name}"),
                    check: 0,
                })
                .collect()
        }
        "btrfs" => line("noatime,compress=zstd:1", 0),
        "xfs" => line("noatime", 0),
        "f2fs" => line("noatime", if main { 1 } else { 2 }),
        "ext2" | "ext3" | "ext4" => line("noatime", if main { 1 } else { 2 }),
        // The kernel and the loader: only for the administrator.
        "fat32" if v.used.mount.starts_with("/boot") || v.used.mount == "/efi" => line("umask=0077", 2),
        "fat32" => line("umask=0022,utf8", 2),
        "swap" => vec![Line { at: "none".into(), options: "defaults".into(), check: 0 }],
        // Something that was already there and is not essential must not stop the computer from starting.
        _ => line("nofail", 0),
    }
}

fn kind(fs: &str) -> &str {
    match fs {
        "fat32" => "vfat",
        "ntfs" => "ntfs3",
        f => f,
    }
}

pub fn mount(volumes: &[Volume]) -> Res {
    fs::create_dir_all(ROOT).map_err(|e| format!("{ROOT}: {e}"))?;
    for v in volumes.iter().filter(|v| v.used.mount.starts_with('/')) {
        let mut create = v.used.mount == "/" && v.used.fs == "btrfs";
        for l in lines(v, volumes) {
            if create {
                cmd("mount", &["-t", "btrfs", &v.device, ROOT])?;
                for (name, _) in VOLUMES {
                    cmd("btrfs", &["subvolume", "create", &format!("{ROOT}/{name}")])?;
                }
                cmd("umount", &[ROOT])?;
                create = false;
            }
            cmd("mount", &["--mkdir", "-t", kind(&v.used.fs), "-o", &l.options, &v.device, &format!("{ROOT}{}", l.at)])?;
        }
    }
    Ok(())
}

pub fn uuid(device: &str) -> Res<String> {
    let id = cmd("blkid", &["-c", "/dev/null", "-s", "UUID", "-o", "value", device])?.trim().to_owned();
    if id.is_empty() { Err(format!("{device}: UUID?")) } else { Ok(id) }
}

pub fn fstab(volumes: &[Volume], uuid: impl Fn(&str) -> Res<String>) -> Res<String> {
    let mut s = String::from("# <dispositivo> <carpeta> <tipo> <opciones> <copia> <revisión>\n");
    for v in volumes.iter().filter(|v| !v.used.mount.is_empty()) {
        let id = uuid(&v.device)?;
        for l in lines(v, volumes) {
            s += &format!("UUID={id} {} {} {} 0 {}\n", l.at, kind(&v.used.fs), l.options, l.check);
        }
    }
    Ok(s)
}

/// The encrypted ones besides `/`, that the start of the system opens with the same password.
pub fn crypttab(volumes: &[Volume], uuid: impl Fn(&str) -> Res<String>) -> Res<String> {
    let others = volumes.iter().filter(|v| !v.mapper.is_empty() && v.used.mount != "/" && !v.used.mount.is_empty());
    others.map(|v| Ok(format!("{} UUID={} none luks,discard,tries=0\n", v.mapper, uuid(&v.partition)?))).collect()
}

/// Leaves nothing mounted, whatever has happened before. What was opened with a password goes on open.
pub fn leave() -> Res {
    // Services that some package left running inside.
    for p in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let inside = fs::read_link(p.path().join("root")).is_ok_and(|r| r.starts_with(ROOT));
        if let (true, Some(pid @ 2..)) = (inside, p.file_name().to_str().and_then(|n| n.parse::<libc::pid_t>().ok())) {
            // SAFETY: kill(2) on a process whose root is the new system.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
    let mut result = Ok(());
    for at in [ROOT, WORK] {
        while fs::read_to_string("/proc/self/mountinfo").is_ok_and(|m| m.lines().any(|l| l.split(' ').nth(4) == Some(at))) {
            if let Err(e) = firm("umount", &["-R", at]).or_else(|_| {
                std::thread::sleep(std::time::Duration::from_secs(1));
                firm("umount", &["-R", at])
            }) {
                result = Err(e);
                break;
            }
        }
    }
    result
}

/// Leaves nothing mounted or open, whatever has happened before.
pub fn close() -> Res {
    let mut result = leave();
    for m in fs::read_dir("/dev/mapper").into_iter().flatten().flatten() {
        let name = m.file_name().to_string_lossy().into_owned();
        if name.starts_with("liminal-") {
            result = result.and(firm("cryptsetup", &["close", &name]).map(drop));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(mount: &str, fs: &str, mapper: &str) -> Volume {
        let used = Use { mount: mount.into(), fs: fs.into(), encrypt: !mapper.is_empty(), format: true, label: String::new() };
        Volume { device: format!("dev{mount}"), partition: format!("part{mount}"), used, mapper: mapper.into() }
    }

    #[test]
    fn tables() {
        let id = |d: &str| Ok(d.to_uppercase());
        let t = fstab(&[volume("/", "btrfs", ""), volume("/boot", "fat32", "")], id).unwrap();
        assert!(
            t.contains("UUID=DEV/ / btrfs noatime,compress=zstd:1,subvol=/@ 0 0\n")
                && t.contains("UUID=DEV/BOOT /boot vfat umask=0077 0 2\n")
        );
        assert_eq!(t.lines().count(), 6);
        // With a partition for /home, there is no subvolume for it.
        let v = [
            volume("/", "btrfs", "liminal-root"),
            volume("/home", "ext4", "liminal-home"),
            volume("swap", "swap", ""),
            volume("", "ext4", ""),
        ];
        let t = fstab(&v, id).unwrap();
        assert!(
            !t.contains("@home") && t.contains("DEV/HOME /home ext4 noatime 0 2\n") && t.contains(" none swap defaults 0 0\n")
        );
        assert_eq!(crypttab(&v, id).unwrap(), "liminal-home UUID=PART/HOME none luks,discard,tries=0\n");
        assert_eq!(
            (mapper("/"), mapper("/mnt/a"), mapper("swap")),
            ("liminal-root".into(), "liminal-mnt-a".into(), "liminal-swap".into())
        );
        assert!(fstab(&[volume("/", "f2fs", "")], id).unwrap().contains(" / f2fs noatime 0 1\n"));
    }
}
