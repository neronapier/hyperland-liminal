//! Secure Boot with keys of the computer itself, created while installing.
//!
//! `liminal` does it inside the new system, as in Settings: here is only when. The computer has to be able to start whatever
//! happens, so first it is installed as always, then what starts it is signed, which changes nothing for a board that does not
//! look at signatures, and only when all of it is right does the board receive the keys.
//!
//! They are created in the disk of the new system, never in the USB, and what is written in the log are only orders.
use crate::{
    Res,
    data::{self, Firmware},
    layout::Layout,
    partition::ROOT,
    sys::{Job, log},
    ui::{progress, t, warn},
};
use std::{path::Path, time::Duration};

const TOOL: &str = "usr/bin/sbctl";
/// Where `liminal` keeps the keys and what it signs.
const FOLDER: &str = "/var/lib/liminal/arranque";

/// Whether it can be offered: the board waits for keys, and the image brings the program that signs.
pub fn possible() -> bool {
    data::firmware() == Firmware::Setup && Path::new("/").join(TOOL).is_file()
}

/// Before touching anything.
pub fn check(l: &Layout) -> Res {
    if !possible() {
        return Err(t(
            "la placa ya no acepta claves nuevas de arranque seguro: ponla en «Setup Mode» o instala sin firmar el arranque",
            "the board no longer accepts new Secure Boot keys: put it in “Setup Mode”, or install without signing the startup",
        ));
    }
    place(l)
}

/// With an encrypted system, the keys can't be left where anyone reads them.
fn place(l: &Layout) -> Res {
    let encrypted = |at: &str| l.at(at).map(|(_, u)| u.encrypt);
    let place = Path::new(FOLDER).ancestors().filter_map(Path::to_str).find_map(|p| Some((p, encrypted(p)?)));
    if let Some((at, false)) = place
        && encrypted("/") == Some(true)
    {
        return Err(t(
            &format!(
                "las claves del arranque seguro quedarían sin cifrar en {at}: cífrala también, o instala sin firmar el arranque"
            ),
            &format!(
                "the Secure Boot keys would be left unencrypted in {at}: encrypt it too, or install without signing the startup"
            ),
        ));
    }
    Ok(())
}

/// Order of `liminal` in the system that is mounted in `ROOT`. Not even cancelling stops it halfway, but it can't wait for ever.
fn order(chroot: &str, what: &str) -> Res {
    let limit = Duration::from_secs(300);
    Job::new(chroot, &[ROOT, "liminal", "root-secure", what]).firm().limit(limit).run().map(drop)
}

/// The system is complete and starts without this: nothing here is a reason to say that the installation has failed. Returns
/// whether the board has kept the keys.
pub fn install() -> bool {
    if let Err(e) = order("arch-chroot", "prepare") {
        log(&e);
        warn(t(
            "Liminal OS está instalado, pero no se ha podido firmar el arranque. Funciona igual con Secure Boot desactivado. Puedes repetirlo en Configuración › Firmware › Arranque seguro.",
            "Liminal OS is installed, but the startup could not be signed. It works the same with Secure Boot off. You can try again in Settings › Firmware › Secure Boot.",
        ));
        return false;
    }
    progress(0.8);
    if let Err(e) = order("arch-chroot", "enroll") {
        log(&e);
        warn(t(
            "Liminal OS está instalado y firmado, pero la placa no ha guardado las claves. Deja Secure Boot desactivado. Puedes repetirlo en Configuración › Firmware › Arranque seguro.",
            "Liminal OS is installed and signed, but the board has not kept the keys. Leave Secure Boot off. You can try again in Settings › Firmware › Secure Boot.",
        ));
        return false;
    }
    true
}

/// Whether the system mounted in `ROOT` signs its startup. Then its menus are not the ones in the boot partition but the ones
/// that `liminal` keeps, and what is changed there by hand has to go through `again`.
pub fn signed() -> bool {
    Path::new(ROOT).join(FOLDER.trim_start_matches('/')).join("info.json").is_file()
}

/// After repairing the system mounted in `ROOT`, with its boot partition in its place: signs again its kernels, its menu and its
/// boot loader, and puts this one back if it is missing. With systemd-boot, the copy of `EFI/BOOT` is only signed if it is
/// there: `bootctl install` goes before. Nothing happens if the system does not sign its startup. Whoever repairs has already
/// mounted what it needs, with the options of the system and not those of the USB in `/proc/cmdline`.
pub fn again() -> Res {
    if signed() { order("chroot", "again") } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{answers::tests::sample, disks::tests::windows};
    use serde_json::json;

    #[test]
    fn keys_in_the_encrypted_part() {
        const G: u64 = 1 << 30;
        let part = |start: u64, size: u64, fs: &str, mount: &str, encrypt: bool| json!({"op":"create","start":start * G,"size":size * G,"fs":fs,"mount":mount,"encrypt":encrypt});
        let safe = |root: bool, var: bool| {
            let parts = json!([{"op":"table"}, part(0, 1, "fat32", "/boot", false), part(1, 25, "ext4", "/", root), part(26, 30, "ext4", "/var", var)]);
            let key = if root || var { "clave ficticia 26" } else { "" };
            place(&Layout::build(&sample(json!({"mode":"manual","manual":parts,"encrypt":key})), &windows()).unwrap()).is_ok()
        };
        assert!(safe(false, false) && safe(true, true) && !safe(true, false));
        assert!(place(&Layout::build(&sample(json!({"encrypt":"clave ficticia 26"})), &windows()).unwrap()).is_ok());
    }
}
