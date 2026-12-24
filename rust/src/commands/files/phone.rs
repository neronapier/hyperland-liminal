//! Phones and cameras connected by cable, which speak MTP.
//!
//! gvfs shows them as folders, but almost no phone lets a file be written little by little, which is what a folder
//! needs. That is why files come and go whole, with `gio copy`, and get their final name from the start.
use super::{gvfs, remote, uri};
use crate::util::Res;
use serde_json::{Value, json};
use std::{
    fs, io,
    io::Read,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

#[derive(Debug, PartialEq)]
struct Phone {
    /// How gvfs calls it.
    id: String,
    name: String,
}

/// `E:ID_MODEL_ENC=Pixel\x208` and the like, of the database of udev.
fn read(data: &str) -> Option<Phone> {
    let field = |k: &str| data.lines().find_map(|l| l.strip_prefix("E:")?.strip_prefix(k)?.strip_prefix('=')).unwrap_or_default();
    let id = field("ID_SERIAL").to_owned();
    if id.is_empty() || field("ID_MTP_DEVICE") != "1" {
        return None;
    }
    let clean = |k: &str| decode(field(k)).split_whitespace().collect::<Vec<_>>().join(" ");
    let name = [clean("ID_MODEL_ENC"), clean("ID_MODEL_FROM_DATABASE"), clean("ID_MODEL")].into_iter().find(|n| !n.is_empty());
    Some(Phone { id, name: name.unwrap_or_default() })
}

fn decode(text: &str) -> String {
    let (b, mut out, mut i) = (text.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = text.get(i + 2..i + 4).filter(|_| b[i..].starts_with(b"\\x")).and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 4 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// udev marks them with a link in `/dev`.
fn connected() -> Vec<Phone> {
    let links = fs::read_dir("/dev").into_iter().flatten().flatten();
    let links = links.filter(|e| e.file_name().to_string_lossy().starts_with(MARK)).map(|e| e.path());
    let mut list: Vec<Phone> = links
        .filter_map(|p| {
            let m = fs::metadata(p).ok().filter(|m| m.file_type().is_char_device())?;
            let (major, minor) = (libc::major(m.rdev()), libc::minor(m.rdev()));
            read(&fs::read_to_string(format!("/run/udev/data/c{major}:{minor}")).ok()?)
        })
        .collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

const MARK: &str = "libmtp-";

pub fn list(mounts: &[gvfs::Mount]) -> Vec<Value> {
    let at = |p: &Phone| mounts.iter().find(|m| m.kind == "mtp" && m.field("host") == p.id).map(|m| uri::of(&m.path));
    connected().iter().map(|p| json!({ "id": p.id, "name": p.name, "uri": at(p) })).collect()
}

/// Calls `f` when one is plugged in or out.
pub fn watch(f: impl Fn()) -> io::Result<()> {
    // SAFETY: a new descriptor and a constant text.
    let fd = unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC);
        if fd < 0 || libc::inotify_add_watch(fd, c"/dev".as_ptr(), libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_TO) < 0 {
            return Err(io::Error::last_os_error());
        }
        <fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd)
    };
    let mut buf = [0; 8192];
    loop {
        let n = (&fd).read(&mut buf)?;
        if buf[..n].windows(MARK.len()).any(|w| w == MARK.as_bytes()) {
            // udev writes down what it is right after making the link.
            std::thread::sleep(Duration::from_millis(400));
            f();
        }
    }
}

pub enum Opened {
    At(PathBuf),
    /// It shows nothing: its screen is locked, or it only charges.
    Locked,
}

pub fn open(id: &str) -> Res<Opened> {
    if !connected().iter().any(|p| p.id == id) {
        return Err("el móvil ya no está conectado".into());
    }
    let c = gvfs::session()?;
    let find = || gvfs::mounts(&c).into_iter().find(|m| m.kind == "mtp" && m.field("host") == id);
    if find().is_none() && gvfs::mount(&[("type", "mtp"), ("host", id)], gvfs::Login::default()).is_err() {
        // Without permission from its screen, not even this works.
        return Ok(Opened::Locked);
    }
    let m = find().ok_or("el móvil no responde")?;
    let mut inside: Vec<PathBuf> = fs::read_dir(&m.path).into_iter().flatten().flatten().map(|e| e.path()).collect();
    match inside.len() {
        0 => {
            // Next time it has to be asked again, not remembered as empty.
            let _ = m.unmount(true);
            Ok(Opened::Locked)
        }
        // With only one memory, choosing it every time is of no use.
        1 => Ok(Opened::At(inside.remove(0))),
        _ => Ok(Opened::At(m.path)),
    }
}

pub fn eject(id: &str, force: bool) -> Result<(), gvfs::Trouble> {
    let c = gvfs::session().map_err(gvfs::Trouble::Other)?;
    match gvfs::mounts(&c).into_iter().find(|m| m.kind == "mtp" && m.field("host") == id) {
        Some(m) => m.unmount(force),
        None => Ok(()),
    }
}

/// Copies a whole file from a phone or to a phone, where `to` must not exist. `tell` gets the bytes that have gone,
/// and stops the copy by returning false.
pub fn copy(from: &Path, to: &Path, mut tell: impl FnMut(u64) -> bool) -> io::Result<bool> {
    let mut c = Command::new("gio");
    // In English, its progress has always the same shape.
    c.args(["copy", "--progress", "--"]).arg(from).arg(to).env("LC_ALL", "C.UTF-8");
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (tx, rx) = std::sync::mpsc::channel();
    let out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let (mut line, mut buf) = (vec![], [0; 512]);
        let Some(mut out) = out else { return };
        while let Ok(n) = out.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b != b'\r' && b != b'\n' {
                    line.push(b);
                    continue;
                }
                if let Some(n) = moved(&String::from_utf8_lossy(&line)) {
                    let _ = tx.send(n);
                }
                line.clear();
            }
        }
    });
    let mut last = 0;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        last = rx.recv_timeout(Duration::from_millis(50)).unwrap_or(last);
        if !tell(last) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(to);
            return Ok(false);
        }
    };
    let _ = reader.join();
    if status.success() {
        return Ok(true);
    }
    let mut e = String::new();
    let _ = child.stderr.take().map(|s| s.take(4096).read_to_string(&mut e));
    let _ = fs::remove_file(to);
    let low = e.to_lowercase();
    Err(match () {
        () if low.contains("no space") || low.contains("storage full") || low.contains("store_full") => {
            io::Error::from_raw_os_error(libc::ENOSPC)
        }
        () if remote::is_lost(from) || remote::is_lost(to) => io::Error::from_raw_os_error(libc::ENOTCONN),
        _ => io::Error::from_raw_os_error(libc::EIO),
    })
}

/// `Transferred 10.5 MB out of 62.9 MB (10.5 MB/s)`
fn moved(line: &str) -> Option<u64> {
    let mut words = line.trim().strip_prefix("Transferred ")?.split_whitespace();
    let n: f64 = words.next()?.replace(',', "").parse().ok()?;
    let unit = match words.next()? {
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => 1.0,
    };
    Some((n * unit) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_connected() {
        let data = "S:libmtp-1-1\nE:ID_SERIAL=Marca_Modelo_9-0000:00\nE:ID_MODEL_ENC=Tel\\xc3\\xa9fono\\x20de\\x20prueba\\x20\nE:ID_MTP_DEVICE=1\n";
        assert_eq!(read(data), Some(Phone { id: "Marca_Modelo_9-0000:00".into(), name: "Teléfono de prueba".into() }));
        assert_eq!(read("E:ID_SERIAL=Raton\n"), None);
    }

    #[test]
    fn how_much_has_gone() {
        assert_eq!(moved("Transferred 10.5 MB out of 62.9 MB (10.5 MB/s)"), Some(10_500_000));
        assert_eq!(moved("Transferred 62 bytes out of 62 bytes (62 bytes/s)"), Some(62));
        assert_eq!(moved("otra cosa"), None);
    }
}
