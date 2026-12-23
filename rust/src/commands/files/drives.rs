//! Disks and USB sticks, through UDisks2.
use super::{disk, uri};
use crate::util::Res;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, Proxy},
    zvariant::{OwnedObjectPath, OwnedValue},
};

const SERVICE: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FS: &str = "org.freedesktop.UDisks2.Filesystem";
const CRYPT: &str = "org.freedesktop.UDisks2.Encrypted";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const PARTITION: &str = "org.freedesktop.UDisks2.Partition";

type Props = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;
type Options = HashMap<&'static str, zbus::zvariant::Value<'static>>;

fn text(p: &Props, k: &str) -> String {
    let Some(v) = p.get(k) else { return String::new() };
    if let Ok(s) = v.downcast_ref::<&str>() {
        return s.to_owned();
    }
    v.downcast_ref::<zbus::zvariant::ObjectPath>().map(|o| o.to_string()).unwrap_or_default()
}

fn on(p: &Props, k: &str) -> bool {
    p.get(k).and_then(|v| v.downcast_ref::<bool>().ok()).unwrap_or(false)
}

fn number(p: &Props, k: &str) -> u64 {
    p.get(k).and_then(|v| v.downcast_ref::<u64>().ok()).unwrap_or(0)
}

/// UDisks gives addresses as bytes that end in zero.
fn mounts(p: &Props) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let list = p.get("MountPoints").and_then(|v| v.try_clone().ok()).and_then(|v| Vec::<Vec<u8>>::try_from(v).ok());
    let path = |mut b: Vec<u8>| {
        b.retain(|c| *c != 0);
        PathBuf::from(std::ffi::OsString::from_vec(b))
    };
    list.unwrap_or_default().into_iter().map(path).collect()
}

fn objects(c: &Connection) -> zbus::Result<Objects> {
    let p = Proxy::new(c, SERVICE, ROOT, "org.freedesktop.DBus.ObjectManager")?;
    p.call("GetManagedObjects", &())
}

/// The one of the system, which is always there.
fn system() -> Value {
    let s = disk::space(Path::new("/")).unwrap_or_default();
    json!({ "id": "", "system": true, "uri": "file:///", "free": s.free, "total": s.total })
}

/// The USB stick that this session runs from, with all its partitions, and the image inside it: taking them
/// out would leave the computer without a system.
fn installer(all: &Objects) -> HashSet<String> {
    let mut out = HashSet::new();
    for (path, faces) in all {
        if faces.get(FS).map(mounts).unwrap_or_default().iter().any(|m| m.starts_with("/run/archiso")) {
            let drive = faces.get(BLOCK).map(|b| text(b, "Drive")).unwrap_or_default();
            // Images have no drive, only «/».
            out.extend([path.to_string()].into_iter().chain((drive.len() > 1).then_some(drive)));
        }
    }
    out
}

pub fn list(c: Option<&Connection>) -> Vec<Value> {
    let objects = c.and_then(|c| objects(c).ok()).unwrap_or_default();
    let installer = installer(&objects);
    let mut v: Vec<(bool, String, Value)> = vec![];
    for (path, faces) in &objects {
        let Some(block) = faces.get(BLOCK) else { continue };
        if installer.contains(path.as_str()) || installer.contains(&text(block, "Drive")) {
            continue;
        }
        let drive = objects.iter().find(|(p, _)| p.as_str() == text(block, "Drive")).and_then(|(_, f)| f.get(DRIVE));
        let locked = faces.contains_key(CRYPT);
        let opened = |f: &HashMap<String, Props>| f.get(BLOCK).is_some_and(|b| text(b, "CryptoBackingDevice") == path.as_str());
        if on(block, "HintIgnore") || !faces.contains_key(FS) && !locked || locked && objects.values().any(opened) {
            continue;
        }
        let at = faces.get(FS).map(mounts).unwrap_or_default();
        const SYSTEM: [&str; 7] = ["/", "/home", "/boot", "/efi", "/usr", "/var", "/nix"];
        if at.iter().any(|m| SYSTEM.iter().any(|s| m == Path::new(s)) || m.starts_with("/boot") || m.starts_with("/snap")) {
            continue;
        }
        // The one the computer starts from, which nobody should touch.
        let kind = faces.get(PARTITION).map(|p| text(p, "Type").to_lowercase()).unwrap_or_default();
        if at.is_empty() && (kind.starts_with("c12a7328") || kind.starts_with("de94bba4")) {
            continue;
        }
        let bus = drive.map(|d| text(d, "ConnectionBus")).unwrap_or_default();
        let is = |k: &str| drive.is_some_and(|d| on(d, k));
        let removable = is("Removable") || is("MediaRemovable") || bus == "usb" || bus == "sdio";
        let media = drive.map(|d| text(d, "Media")).unwrap_or_default();
        let icon = match () {
            () if locked => "lock",
            () if media.starts_with("optical") => "album",
            () if media.starts_with("flash") || bus == "sdio" => "sd_card",
            () if removable => "usb",
            () => "hard_drive",
        };
        let model = drive.map(|d| format!("{} {}", text(d, "Vendor"), text(d, "Model"))).unwrap_or_default();
        let name = [text(block, "IdLabel"), text(block, "HintName")].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
        let space = at.first().and_then(|m| disk::space(m)).unwrap_or_default();
        let item = json!({
            "id": path.as_str(), "name": name, "model": model.trim(), "size": number(block, "Size"),
            "uri": at.first().map(|m| uri::of(m)), "free": space.free, "total": space.total, "icon": icon, "locked": locked,
            "removable": removable, "readonly": on(block, "ReadOnly"), "type": text(block, "IdType"),
        });
        v.push((!removable, path.to_string(), item));
    }
    v.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    std::iter::once(system()).chain(v.into_iter().map(|x| x.2)).collect()
}

/// Calls `f` after every change, once things have calmed down.
pub fn watch(c: &Connection, f: impl Fn()) -> zbus::Result<()> {
    let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(SERVICE)?.path_namespace(ROOT)?.build();
    let signals = MessageIterator::for_match_rule(rule, c, Some(256))?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for _ in signals {
            if tx.send(()).is_err() {
                break;
            }
        }
    });
    while rx.recv().is_ok() {
        while rx.recv_timeout(Duration::from_millis(150)).is_ok() {}
        f();
    }
    Ok(())
}

pub fn act(c: &Connection, what: &str, id: &str, password: &str) -> Res<Option<PathBuf>> {
    let all = objects(c).map_err(|e| explain(&e, None))?;
    let (path, faces) = all.iter().find(|(p, _)| p.as_str() == id).ok_or("ese disco ya no está conectado")?;
    match what {
        "mount" => mount(c, path).map(Some),
        "unlock" => {
            let p = Proxy::new(c, SERVICE, path, CRYPT).map_err(|e| explain(&e, None))?;
            let open: OwnedObjectPath = p.call("Unlock", &(password, Options::new())).map_err(|e| explain(&e, None))?;
            mount(c, &open).map(Some)
        }
        "unmount" => unmount(c, path, faces).map(|()| None),
        "eject" => eject(c, &all, faces).map(|()| None),
        _ => Err(format!("orden desconocida: {what}")),
    }
}

fn mount(c: &Connection, path: &OwnedObjectPath) -> Res<PathBuf> {
    // After unlocking it, it takes a moment to be recognised.
    for left in (0..20).rev() {
        let p = Proxy::new(c, SERVICE, path, FS).map_err(|e| explain(&e, None))?;
        match p.call::<_, _, String>("Mount", &(Options::new(),)) {
            Ok(at) => return Ok(at.into()),
            Err(e) if error_name(&e).ends_with("AlreadyMounted") => {
                let all = objects(c).map_err(|e| explain(&e, None))?;
                let at = all.get(path).and_then(|f| f.get(FS)).map(mounts).and_then(|m| m.into_iter().next());
                return at.ok_or_else(|| "no se sabe dónde está montado".into());
            }
            Err(e) if left > 0 && error_name(&e).ends_with("UnknownMethod") => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(explain(&e, None)),
        }
    }
    Err("el disco no responde".into())
}

fn unmount(c: &Connection, path: &OwnedObjectPath, faces: &HashMap<String, Props>) -> Res {
    let at = faces.get(FS).map(mounts).unwrap_or_default();
    let p = Proxy::new(c, SERVICE, path, FS).map_err(|e| explain(&e, None))?;
    for m in &at {
        let done: zbus::Result<()> = p.call("Unmount", &(Options::new(),));
        done.map_err(|e| explain(&e, Some(m)))?;
    }
    Ok(())
}

/// Leaves the whole device ready to be unplugged: also its other partitions.
fn eject(c: &Connection, all: &Objects, faces: &HashMap<String, Props>) -> Res {
    let block = faces.get(BLOCK).ok_or("no es un disco")?;
    let drive_of = |b: &Props| {
        // What is inside an encrypted disk hangs from it.
        let back = text(b, "CryptoBackingDevice");
        let outer = all.iter().find(|(p, _)| p.as_str() == back).and_then(|(_, f)| f.get(BLOCK));
        text(outer.unwrap_or(b), "Drive")
    };
    let drive = drive_of(block);
    let ours = || all.iter().filter(|(_, f)| f.get(BLOCK).is_some_and(|b| drive_of(b) == drive));
    for (p, f) in ours() {
        unmount(c, p, f)?;
    }
    for (p, _) in ours().filter(|(_, f)| f.contains_key(CRYPT)) {
        // It fails if it was already locked.
        let _: zbus::Result<()> = Proxy::new(c, SERVICE, p, CRYPT).and_then(|p| p.call("Lock", &(Options::new(),)));
    }
    let Some((path, d)) = all.iter().find(|(p, _)| p.as_str() == drive).and_then(|(p, f)| Some((p, f.get(DRIVE)?))) else {
        return Ok(());
    };
    let method = match () {
        () if on(d, "CanPowerOff") => "PowerOff",
        () if on(d, "Ejectable") => "Eject",
        () => return Ok(()),
    };
    let p = Proxy::new(c, SERVICE, path, DRIVE).map_err(|e| explain(&e, None))?;
    p.call(method, &(Options::new(),)).map_err(|e| explain(&e, None))
}

fn error_name(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        _ => String::new(),
    }
}

/// Empty when it was the user who cancelled.
fn explain(e: &zbus::Error, at: Option<&Path>) -> String {
    let name = error_name(e);
    let detail = match e {
        zbus::Error::MethodError(_, Some(d), _) => d.clone(),
        _ => e.to_string(),
    };
    let low = detail.to_lowercase();
    match name.rsplit('.').next().unwrap_or_default() {
        "NotAuthorizedDismissed" => String::new(),
        "NotAuthorized" | "NotAuthorizedCanObtain" => "no tienes permiso para usar este disco".into(),
        "DeviceBusy" | "Failed" if low.contains("busy") => {
            let who = at.map(users).unwrap_or_default();
            let who = if who.is_empty() { "algún programa".into() } else { who.join(", ") };
            format!("no se puede quitar todavía: lo está usando {who}")
        }
        "Failed" if low.contains("passphrase") || low.contains("decrypt") || low.contains("no key") => {
            "la contraseña no es correcta".into()
        }
        "ServiceUnknown" => "falta el servicio de discos (udisks2)".into(),
        "UnknownObject" | "UnknownMethod" => "ese disco ya no está conectado".into(),
        _ if low.contains("wrong fs type") || low.contains("superblock") => {
            "no se puede leer: el disco está dañado o tiene un formato que falta por instalar".into()
        }
        _ => detail,
    }
}

/// Programs of this user with something open there.
fn users(at: &Path) -> Vec<String> {
    let mut v = vec![];
    for (pid, name, _) in crate::util::processes() {
        let p = PathBuf::from(format!("/proc/{pid}"));
        let fds = fs::read_dir(p.join("fd")).into_iter().flatten().flatten().map(|e| e.path());
        if fds.chain([p.join("cwd")]).any(|l| fs::read_link(l).is_ok_and(|t| t.starts_with(at))) && !v.contains(&name) {
            v.push(name);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{ObjectPath, Value};

    #[test]
    fn the_installer_is_hidden() {
        let path = |p: &str| ObjectPath::try_from(p.to_owned()).unwrap();
        let block = |drive: &str, at: &str| {
            let list: Vec<Vec<u8>> = (!at.is_empty()).then(|| [at.as_bytes(), &[0]].concat()).into_iter().collect();
            let own = |v: Value<'_>| v.try_to_owned().unwrap();
            HashMap::from([
                (BLOCK.into(), Props::from([("Drive".into(), own(path(drive).into()))])),
                (FS.into(), Props::from([("MountPoints".into(), own(list.into()))])),
            ])
        };
        let all: Objects = [
            ("/b/sda1", "/d/usb", "/run/archiso/bootmnt"),
            ("/b/sda2", "/d/usb", ""),
            ("/b/loop0", "/", "/run/archiso/airootfs"),
            ("/b/loop1", "/", "/run/media/alberto/imagen"),
            ("/b/sdb1", "/d/otro", ""),
        ]
        .into_iter()
        .map(|(p, d, at)| (path(p).into(), block(d, at)))
        .collect();
        let mut found: Vec<String> = installer(&all).into_iter().collect();
        found.sort();
        assert_eq!(found, ["/b/loop0", "/b/sda1", "/d/usb"]);
    }
}
