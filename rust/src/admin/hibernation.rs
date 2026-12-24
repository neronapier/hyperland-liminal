//! `hibernation on|off`: the space of the disk where the memory is kept. What it is and why, in `crate::hibernation`.
use super::{run, space::*};
use std::{
    fs,
    io::Write,
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, OpenOptionsExt},
    },
    path::Path,
};

const TOP: &str = "/run/liminal/swap-disk";
const NOTE: &str = "# Escrito por Liminal OS al activar la hibernación (Configuración, Energía).\n";

type Res<T = ()> = Result<T, String>;

fn turn() -> Res<fs::File> {
    fs::create_dir_all("/run/liminal").map_err(|e| format!("/run/liminal: {e}"))?;
    let lock = super::private_lock(LOCK).map_err(|e| format!("{LOCK}: {e}"))?;
    lock.try_lock().map_err(|_| "busy")?;
    Ok(lock)
}

fn systemctl(args: &[&str]) -> Res {
    run("/usr/bin/systemctl", args)
}

/// Bytes that can be written in the disk of the system.
fn free() -> Res<u64> {
    // SAFETY: the path is a valid string and `s` is written by the call, whose result is checked.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c"/".as_ptr(), &mut s) != 0 {
            return Err(format!("/: {}", std::io::Error::last_os_error()));
        }
        Ok(s.f_bavail * s.f_frsize)
    }
}

pub fn on() -> Res {
    let place = place()?;
    let _turn = turn()?;
    if active() {
        return smaller_zram();
    }
    let size = needed(memory().ok_or("/proc/meminfo")?);
    clear(&place)?;
    if !fits(size, free()?) {
        return Err("space".into());
    }
    create(&place, size).inspect_err(|_| {
        let _ = clear(&place);
    })
}

pub fn off() -> Res {
    let place = place()?;
    let _turn = turn()?;
    clear(&place)?;
    suspend_only()
}

/// Minutes suspended before hibernating, or `never`.
pub fn after(what: &str) -> Res {
    if what == "never" {
        return suspend_only();
    }
    let minutes = what.parse().ok().filter(|m| (5..=1440).contains(m)).ok_or("el tiempo va de 5 minutos a 24 horas")?;
    if !active() {
        return Err("activa antes la hibernación".into());
    }
    let folder = Path::new(AFTER).parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    super::write(AFTER, &format!("{NOTE}{}", after_text(minutes)))?;
    lid_again()
}

fn suspend_only() -> Res {
    if !Path::new(AFTER).exists() {
        return Ok(());
    }
    gone(fs::remove_file(AFTER), AFTER)?;
    lid_again()
}

/// If closing the lid suspends, as it does by itself, it has to follow what has been chosen here.
fn lid_again() -> Res {
    let lid = fs::read_to_string(super::LID).unwrap_or_default();
    let other = ["lock", "ignore"].iter().any(|a| lid.lines().any(|l| l.trim() == format!("HandleLidSwitch={a}")));
    if other { Ok(()) } else { super::lid("suspend") }
}

fn create(place: &Place, size: u64) -> Res {
    if place.kind == "btrfs" {
        whole_disk(place, |top| run("/usr/bin/btrfs", &["--quiet", "subvolume", "create", &format!("{top}/{SUBVOLUME}")]))?;
        folder()?;
        let id = uuid(&place.device)?;
        let text = format!(
            "{NOTE}[Unit]\nDescription=Disk space for hibernation\n\n[Mount]\nWhat=/dev/disk/by-uuid/{id}\nWhere={FOLDER}\nType=btrfs\nOptions=subvol=/{SUBVOLUME},noatime,nosuid,nodev,noexec\n"
        );
        super::write(&unit(MOUNT), &text)?;
        systemctl(&["daemon-reload"])?;
        systemctl(&["start", MOUNT])?;
        fs::set_permissions(FOLDER, std::os::unix::fs::PermissionsExt::from_mode(0o700)).map_err(|e| format!("{FOLDER}: {e}"))?;
        // Without copies on write or holes, which swap does not admit.
        run("/usr/bin/btrfs", &["--quiet", "filesystem", "mkswapfile", "--size", &size.to_string(), FILE])?;
    } else {
        folder()?;
        reserve(size).map_err(|e| format!("{FILE}: {e}"))?;
        run("/usr/bin/mkswap", &["--quiet", FILE])?;
    }
    smaller_zram()?;
    // After zram, that has 100, and before any other.
    let text = format!(
        "{NOTE}[Unit]\nDescription=Disk space for hibernation\n\n[Swap]\nWhat={FILE}\nPriority=1\n\n[Install]\nWantedBy=swap.target\n"
    );
    super::write(&unit(SWAP), &text)?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["--quiet", "enable", SWAP])?;
    systemctl(&["start", SWAP])?;
    if active() { Ok(()) } else { Err("el sistema no ha aceptado el archivo de intercambio".into()) }
}

/// From the next start. Whoever does not use compressed memory is not given it.
fn smaller_zram() -> Res {
    if !Path::new("/sys/block/zram0").exists() {
        return Ok(());
    }
    let file = format!("/{ZRAM}");
    let folder = Path::new(&file).parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    super::write(&file, &format!("{NOTE}{ZRAM_SIZE}"))
}

/// Private, but not the one that it is in: pacman downloads its lists there as another user.
fn folder() -> Res {
    let parent = Path::new(FOLDER).parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    match fs::DirBuilder::new().mode(0o700).create(FOLDER) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(format!("{FOLDER}: {e}")),
        _ => Ok(()),
    }
}

fn unit(name: &str) -> String {
    format!("/{UNITS}/{name}")
}

/// Leaves nothing, whatever there was. If the memory does not fit without it, everything stays as it was.
fn clear(place: &Place) -> Res {
    if active() {
        // Not with systemd, which would give up after a while: reading everything back can take minutes.
        run("/usr/bin/swapoff", &[FILE]).map_err(|_| "memory")?;
    }
    if configured(Path::new("/")) {
        systemctl(&["--quiet", "disable", SWAP])?;
        let _ = systemctl(&["stop", SWAP]);
    }
    for f in [SWAP, MOUNT] {
        if f == MOUNT && Path::new(&unit(f)).exists() {
            // Its space comes back sooner this way.
            let _ = fs::remove_file(FILE);
            systemctl(&["stop", MOUNT])?;
        }
        gone(fs::remove_file(unit(f)), &unit(f))?;
    }
    gone(fs::remove_file(format!("/{ZRAM}")), ZRAM)?;
    systemctl(&["daemon-reload"])?;
    gone(fs::remove_file(FILE), FILE)?;
    let _ = fs::remove_dir(FOLDER);
    if place.kind == "btrfs" {
        whole_disk(place, |top| match leftover(Path::new(top), Path::new("/")) {
            Some(old) => run("/usr/bin/btrfs", &["--quiet", "subvolume", "delete", "--commit-after", &old.to_string_lossy()]),
            None => Ok(()),
        })?;
    }
    Ok(())
}

fn gone(done: std::io::Result<()>, what: &str) -> Res {
    match done {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{what}: {e}")),
        _ => Ok(()),
    }
}

/// With the whole disk mounted while `f` works.
fn whole_disk(place: &Place, f: impl FnOnce(&str) -> Res) -> Res {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(TOP).map_err(|e| format!("{TOP}: {e}"))?;
    run("/usr/bin/mount", &["-t", "btrfs", "-o", "subvolid=5,noatime,nosuid,nodev,noexec", &place.device, TOP])?;
    let done = f(TOP);
    let closed = run("/usr/bin/umount", &[TOP]);
    let _ = fs::remove_dir(TOP);
    done.and(closed)
}

fn uuid(device: &str) -> Res<String> {
    let o = std::process::Command::new("/usr/bin/blkid")
        .args(["-c", "/dev/null", "-s", "UUID", "-o", "value", device])
        .env_clear()
        .output()
        .map_err(|e| format!("blkid: {e}"))?;
    let id = String::from_utf8_lossy(&o.stdout).trim().to_owned();
    let right = !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    if right { Ok(id) } else { Err(format!("blkid: {device}")) }
}

/// The file with all its space from the start.
fn reserve(size: u64) -> std::io::Result<()> {
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(FILE)?;
    let length = libc::off_t::try_from(size).map_err(std::io::Error::other)?;
    // SAFETY: fallocate(2) on a descriptor that is open.
    if unsafe { libc::fallocate(f.as_raw_fd(), 0, 0, length) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    f.flush()?;
    f.sync_all()
}
