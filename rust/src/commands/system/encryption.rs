//! The password of the encrypted disk and its recovery key. `liminal-admin` changes them; here, asking for it and saving the key
//! in a USB drive.
use super::{admin, admin_with, qr};
use crate::{
    cli::{Args, Command, opt},
    commands::files::drives,
    luks,
    util::*,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system encryption",
        about: "Si el disco del sistema está cifrado y si hay clave de recuperación, en JSON",
        run: |_| status(),
        ..Command::BASE
    },
    Command {
        name: "system encryption password",
        about: "Cambia la contraseña del disco: {current, new} por la entrada estándar",
        run: |_| password(),
        ..Command::BASE
    },
    Command {
        name: "system encryption recovery",
        about: "Crea otra clave de recuperación: lee {current}, escribe {key} y, si lee «keep», anula la anterior",
        run: |_| recovery(),
        ..Command::BASE
    },
    Command {
        name: "system encryption qr",
        about: "Código QR del texto que lee por la entrada estándar",
        needs: &["qrencode"],
        run: |_| answer(&json!({ "rows": qr(stdin_text()?.trim())? })),
        ..Command::BASE
    },
    Command {
        name: "system encryption drives",
        about: "Memorias USB en las que se puede guardar la clave, en JSON",
        options: OTHER,
        run: |a| answer(&json!(usable(&a)?)),
        ..Command::BASE
    },
    Command {
        name: "system encryption save",
        args: "<memoria>",
        about: "Guarda en una de ellas la clave de recuperación: {key, computer} por la entrada estándar",
        options: OTHER,
        run: save,
        ..Command::BASE
    },
];

/// Also for the log of an installation, which is kept in the same way.
pub const OTHER: &[crate::cli::Opt] = &[opt(&["--not"], "<disco>", "disco que se está cifrando, que no vale")];

fn status() -> Res<i32> {
    // Without a password that is asked at startup there is nothing to change, and no reason to ask as root.
    if luks::system().is_none() {
        return answer(&json!({ "encrypted": false }));
    }
    let v: Value = serde_json::from_str(&admin(&["disk-status"])?).map_err(|e| format!("liminal-admin: {e}"))?;
    answer(&v)
}

fn password() -> Res<i32> {
    // It works out several keys, each one slow on purpose.
    println!("{}", admin_with(&["disk-password"], &stdin_text()?, Duration::from_secs(900))?);
    Ok(0)
}

/// It takes our place: the window talks with it directly, and closing it is the way of cancelling.
fn recovery() -> Res<i32> {
    Err(format!("pkexec: {}", std::process::Command::new("pkexec").args([super::ADMIN, "disk-recovery"]).exec()))
}

/// The whole disks under a device: `dm-0` is in `vda2`, and that one is part of `vda`.
fn disks(sys: &Path, name: &str, out: &mut HashSet<String>) {
    let below: Vec<_> = fs::read_dir(sys.join(name).join("slaves")).into_iter().flatten().flatten().collect();
    for b in &below {
        disks(sys, &b.file_name().to_string_lossy(), out);
    }
    if !below.is_empty() {
        return;
    }
    let real = fs::canonicalize(sys.join(name)).unwrap_or_default();
    let whole = if real.join("partition").exists() { real.parent() } else { Some(real.as_path()) };
    out.extend(whole.and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()));
}

fn name_of(device: &str) -> Option<String> {
    Some(fs::canonicalize(device).ok()?.file_name()?.to_string_lossy().into_owned())
}

/// USB drives and cards, without those that hold any part of the system: a key kept there would be locked with what it opens, or
/// next to it.
fn usable(a: &Args) -> Res<Vec<Value>> {
    let sys = Path::new("/sys/class/block");
    let mut own = HashSet::new();
    let system = ["/", "/boot", "/efi", "/boot/efi", "/home", "/var/log"].iter().filter_map(|at| luks::mounted(at));
    for name in system.chain(a.value("--not").map(str::to_owned)).filter_map(|d| name_of(&d)) {
        disks(sys, &name, &mut own);
    }
    let bus = zbus::blocking::Connection::system().map_err(|e| format!("no hay conexión con el sistema (D-Bus): {e}"))?;
    let free = |v: &Value| {
        let name = v["id"].as_str().and_then(|i| i.rsplit('/').next()).unwrap_or_default();
        let mut its = HashSet::new();
        disks(sys, name, &mut its);
        let writable = v["locked"] == false && v["readonly"] == false && v["icon"] != "album";
        v["removable"] == true && writable && !its.is_empty() && its.is_disjoint(&own)
    };
    Ok(drives::list(Some(&bus)).into_iter().filter(free).collect())
}

fn save(a: Args) -> Res<i32> {
    let asked = stdin_json().map_err(|_| "entrada no válida")?;
    let key = asked["key"].as_str().filter(|k| !k.is_empty()).ok_or("falta la clave")?;
    let computer = asked["computer"].as_str().unwrap_or_default();
    in_drive(&a, |at| write_key(at, key, computer))
}

/// Opens the USB drive that was chosen, among the usable ones, for `write`, which says the name of the file it leaves there.
pub fn in_drive(a: &Args, write: impl FnOnce(&Path) -> Res<String>) -> Res<i32> {
    let id = &a.rest[0];
    let drive =
        usable(a)?.into_iter().find(|d| d["id"] == id.as_str()).ok_or_else(|| tr("That USB drive is no longer connected"))?;
    let bus = zbus::blocking::Connection::system().map_err(|e| format!("no hay conexión con el sistema (D-Bus): {e}"))?;
    let at = drives::act(&bus, "mount", id, "")?.ok_or("no se sabe dónde está montada la memoria")?;
    let done = write(&at);
    // It is left as it was: if nobody was using it, it can be taken out at once.
    let ours = drive["uri"].is_null();
    let out = ours && drives::act(&bus, "unmount", id, "").is_ok();
    let file = done?;
    let name = ["name", "model"].iter().find_map(|k| drive[k].as_str().filter(|n| !n.is_empty())).unwrap_or("USB");
    answer(&json!({ "name": name, "file": file, "out": out }))
}

fn write_key(at: &Path, key: &str, computer: &str) -> Res<String> {
    let text = [
        format!("{}: {computer}", tr("Recovery key of the disk of")),
        now("%Y-%m-%d"),
        String::new(),
        key.to_owned(),
        String::new(),
        tr("If you forget the password of the disk, write this key in its place, dashes included, when the computer starts."),
        tr("Whoever has it can open the disk: keep it away from the computer."),
        String::new(),
    ];
    let name: String = computer.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
    let base = format!("{} {name}", tr("Recovery key")).trim().to_owned();
    write_new(at, &base, &text.join("\r\n"), &tr("The USB drive did not keep the key properly"))
        .and_then(|file| file.ok_or_else(|| tr("There are already too many keys on that USB drive")))
}

/// Never over another one: it can be of another computer. `None` if there is no name left.
pub fn write_new(at: &Path, base: &str, text: &str, bad: &str) -> Res<Option<String>> {
    for n in 1..100 {
        let file = if n == 1 { format!("{base}.txt") } else { format!("{base} ({n}).txt") };
        let path: PathBuf = at.join(&file);
        match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(why(&e)),
            Ok(mut f) => {
                // Read back, and the folder also reaches the drive: it will be taken out right after this.
                let written = f.write_all(text.as_bytes()).and_then(|()| f.sync_all());
                let whole = written.and_then(|()| fs::File::open(at)?.sync_all()).and_then(|()| fs::read(&path));
                return match whole {
                    Ok(b) if b == text.as_bytes() => Ok(Some(file)),
                    other => {
                        let _ = fs::remove_file(&path);
                        Err(other.err().map_or(bad.to_owned(), |e| why(&e)))
                    }
                };
            }
        }
    }
    Ok(None)
}

fn why(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::StorageFull => tr("There is no space left on that USB drive"),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
            tr("That USB drive cannot be written to")
        }
        _ => format!("{}: {e}", tr("It could not be saved")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_never_replaces_another() {
        let dir = std::env::temp_dir().join(format!("liminal-clave-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let first = write_key(&dir, "cbdefghi-jklnrtuv", "equipo/../ñ-1").unwrap();
        let second = write_key(&dir, "otra", "equipo/../ñ-1").unwrap();
        assert!(first.ends_with("equipo-1.txt") && second.ends_with("equipo-1 (2).txt"), "{first} {second}");
        assert!(fs::read_to_string(dir.join(&first)).unwrap().contains("\r\ncbdefghi-jklnrtuv\r\n"));
        assert!(write_key(&dir.join("no existe"), "x", "y").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn which_disk_is_under_each_thing() {
        let sys = std::env::temp_dir().join(format!("liminal-discos-{}", std::process::id()));
        fs::create_dir_all(sys.join("vda/vda2")).unwrap();
        fs::write(sys.join("vda/vda2/partition"), "2").unwrap();
        fs::create_dir_all(sys.join("dm-0/slaves/vda2")).unwrap();
        fs::create_dir_all(sys.join("sdb")).unwrap();
        std::os::unix::fs::symlink(sys.join("vda/vda2"), sys.join("vda2")).unwrap();
        for (name, disk) in [("dm-0", "vda"), ("vda2", "vda"), ("vda", "vda"), ("sdb", "sdb")] {
            let mut out = HashSet::new();
            disks(&sys, name, &mut out);
            assert_eq!(out.into_iter().collect::<Vec<_>>(), [disk], "{name}");
        }
        fs::remove_dir_all(&sys).unwrap();
    }
}
