//! Makes a system that is already installed start again: its kernel, the image that starts it, its boot loader and its entry in the
//! firmware. Also goes back to a copy of the system.
//!
//! Nothing is ever formatted, and neither partitions nor `/home` are touched: `/home` is not even mounted. `look` only reads, and
//! what `run` writes is made whole next to what there was before taking its place, so it can be cut and repeated.
mod check;

use crate::{
    Res,
    boot::{self, Menu},
    data,
    disks::{self, Disk, ESP_TYPE, MIB, Part, ROOTS},
    install, luks,
    partition::{self, ROOT, Volume, WORK, uuid},
    probe, signing,
    sys::{self, Job, LOG, ask, cmd, firm, log, replace},
    ui::{phase, progress, say, set_language, t, warn, warnings},
};
use check::Report;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

/// The same name as in the installed system: its menus and what GRUB finds out by itself depend on it.
const MAPPER: &str = "liminal-root";
/// Everything of the system but what is of its users.
const NEEDED: [&str; 10] = [
    "/usr",
    "/boot",
    "/efi",
    "/boot/efi",
    "/var",
    "/var/lib",
    "/var/log",
    "/var/cache",
    "/var/cache/pacman",
    "/var/cache/pacman/pkg",
];
const BOOTS: [&str; 3] = ["/boot", "/efi", "/boot/efi"];
/// Where the installed system keeps its keys and its menus, if it signs them.
const SIGNED: &str = "var/lib/liminal/arranque";
/// The copies of the system, from the top of the disk.
const COPIES: &str = "@liminal";
/// Their kernels, inside `/boot`.
const KEPT: &str = "liminal/copias";
/// Where systemd notes that the memory of the computer is in the disk.
const HIBERNATED: &str = "/sys/firmware/efi/efivars/HibernateLocation-8cf2644b-4b0b-428f-9387-6d876050dc67";
/// Left free in `/boot` for an image whose size is not known yet.
const IMAGE: u64 = 160 * MIB;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Request {
    /// Partition of the system and its identifier, as `find` gave them.
    root: String,
    id: String,
    /// Password of the disk, or its recovery key.
    password: String,
    /// The copy to go back to; empty to go on with the system there is.
    copy: String,
}

fn at(path: &str) -> PathBuf {
    Path::new(ROOT).join(path.trim_start_matches('/'))
}

fn text(path: &str) -> String {
    probe::small_text(&at(path)).unwrap_or_default()
}

/// Somebody has it mounted or open. The system looks at the disks for a moment when they appear, and that does not count.
fn in_use(device: &str) -> bool {
    !(0..5).any(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        let busy = fs::OpenOptions::new().read(true).custom_flags(libc::O_EXCL).open(device);
        !busy.is_err_and(|e| e.raw_os_error() == Some(libc::EBUSY))
    })
}

/// Seconds since 1970 of the last time that a system was on: these files are written while it is.
fn last_used(root: &Path) -> i64 {
    let files = ["var/lib/systemd/timesync/clock", "var/lib/systemd/random-seed", "etc/machine-id"];
    files.iter().filter_map(|f| fs::metadata(root.join(f)).ok()).map(|m| m.mtime()).max().unwrap_or(0)
}

fn is_ours(root: &Path, name: &str) -> bool {
    name.starts_with(boot::NAME) || root.join("usr/bin/liminal").exists()
}

/// The systems that there are, and the encrypted disks where there could be one. It opens none of these, and writes nothing.
pub fn find(lang: &str) -> Res<Value> {
    set_language(lang);
    install::prepare()?;
    let disks = disks::quick()?;
    let mut found: Vec<(u8, Value)> = vec![];
    for d in &disks {
        for p in &d.parts {
            let luks = p.fs == "crypto_LUKS";
            if !luks && !ROOTS.contains(&p.fs.as_str()) {
                continue;
            }
            let mut v = json!({
                "root": p.path, "id": p.uuid, "size": p.size, "disk": d.path, "model": d.model, "removable": d.removable,
                "locked": luks, "busy": in_use(&p.path), "name": boot::NAME, "computer": "", "last": 0, "broken": false, "unfinished": false,
            });
            if luks {
                let ours = p.label == "liminal-luks";
                if !ours {
                    v["name"] = t("Disco cifrado", "Encrypted disk").into();
                }
                found.push((if ours { 1 } else { 2 }, v));
                continue;
            }
            let Ok(m) = probe::Mounted::new(&p.path, &p.fs) else {
                // Only if there is some reason to think that it is one of ours.
                if v["busy"] == true || p.label == "liminal" {
                    v["broken"] = (v["busy"] != true).into();
                    found.push((3, v));
                }
                continue;
            };
            let name = probe::os_name(&m.0);
            let root = if m.0.join("@/etc").is_dir() { m.0.join("@") } else { m.0.clone() };
            if !is_ours(&root, &name) {
                continue;
            }
            v["computer"] = short(&probe::small_text(&root.join("etc/hostname")).unwrap_or_default()).into();
            v["last"] = last_used(&root).into();
            v["unfinished"] = root.join(boot::UNFINISHED).is_file().into();
            found.push((0, v));
        }
    }
    found.sort_by_key(|(order, v)| (*order, std::cmp::Reverse(v["last"].as_i64())));
    Ok(json!({ "systems": found.into_iter().map(|(_, v)| v).collect::<Vec<_>>() }))
}

/// Someone else's text, that will be shown.
fn short(text: &str) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(60).collect()
}

/// A line of fstab.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    spec: String,
    at: String,
    fs: String,
    options: String,
}

fn table(text: &str) -> Vec<Entry> {
    let one = |l: &str| {
        let mut w = l.split_whitespace();
        let (spec, at, fs) = (w.next()?, w.next()?, w.next()?);
        let options = w.next().unwrap_or("defaults");
        (!spec.starts_with('#')).then(|| Entry {
            spec: spec.into(),
            at: at.replace("\\040", " "),
            fs: fs.into(),
            options: options.into(),
        })
    };
    text.lines().filter_map(one).collect()
}

/// The system, mounted in `ROOT`.
struct Open {
    disks: Vec<Disk>,
    /// Its disk, inside `disks`.
    disk: usize,
    part: Part,
    /// What is mounted: with encryption, not the partition.
    device: String,
    fs: String,
    /// Of its file system.
    id: String,
    table: Vec<Entry>,
    /// The EFI partition and the folder where it goes, if there is one.
    esp: Option<(Part, String)>,
    /// It is not the one that the system says, which is not there any more.
    adopted: bool,
    /// Why it could not be mounted.
    esp_error: String,
}

impl Open {
    fn disk(&self) -> &Disk {
        &self.disks[self.disk]
    }

    fn luks(&self) -> bool {
        self.device != self.part.path
    }

    /// The identifier of a partition, as the firmware writes it.
    fn partition_id(&self, path: &str) -> String {
        let row = self.disks.iter().flat_map(|d| &d.layout.rows).find(|r| r.path == path);
        row.map(|r| r.field("uuid").to_lowercase()).unwrap_or_default()
    }

    /// The disk that has a partition.
    fn disk_of(&self, path: &str) -> &str {
        self.disks.iter().find(|d| d.parts.iter().any(|p| p.path == path)).map_or("", |d| &d.path)
    }

    /// The partition that a line of fstab names. With two equal disks, the one in the disk of the system.
    fn part_of(&self, spec: &str) -> Option<&Part> {
        let own = std::iter::once(self.disk()).chain(&self.disks);
        let mut all = own.flat_map(|d| d.parts.iter().map(move |p| (d, p))).filter(|(_, p)| !p.path.is_empty());
        let (kind, id) = spec.split_once('=').unwrap_or(("", spec));
        let id = id.trim_matches('"');
        all.find(|(d, p)| match kind {
            "UUID" => p.uuid.eq_ignore_ascii_case(id),
            "LABEL" => p.label == id,
            "PARTUUID" => {
                d.layout.rows.iter().any(|r| r.path == p.path && !id.is_empty() && r.field("uuid").eq_ignore_ascii_case(id))
            }
            _ => fs::canonicalize(id).is_ok_and(|d| d == Path::new(&p.path)),
        })
        .map(|(_, p)| p)
    }

    fn volume(&self) -> Volume {
        let used = crate::layout::Use { fs: self.fs.clone(), mount: "/".into(), encrypt: self.luks(), ..Default::default() };
        Volume {
            device: self.device.clone(),
            partition: self.part.path.clone(),
            used,
            mapper: if self.luks() { MAPPER.into() } else { String::new() },
        }
    }

    /// What the kernel has to be told when the menu that said it is lost.
    fn options(&self) -> Res<String> {
        boot::options(&[self.volume()], boot::inside_exists("usr/bin/plymouth"))
    }
}

fn changed() -> String {
    t(
        "Los discos han cambiado desde que lo elegiste. Vuelve a buscar los sistemas.",
        "The disks have changed since you chose it. Look for the systems again.",
    )
}

/// `write`: to repair it; if not, everything is only for reading and not even journals are replayed.
fn open(r: &Request, write: bool) -> Res<Open> {
    let disks = disks::quick()?;
    let place = disks.iter().enumerate().find_map(|(i, d)| Some((i, d.parts.iter().find(|p| p.path == r.root)?.clone())));
    let (disk, part) = place.filter(|(_, p)| !r.id.is_empty() && p.uuid == r.id).ok_or_else(changed)?;
    if in_use(&part.path) {
        return Err(t(
            "Ese disco está abierto en otro programa. Expúlsalo en Archivos y vuelve a intentarlo.",
            "That disk is open in another program. Eject it in Files and try again.",
        ));
    }
    let mut device = part.path.clone();
    if part.fs == "crypto_LUKS" {
        unlock(&part.path, MAPPER, &r.password, write)?;
        device = format!("/dev/mapper/{MAPPER}");
    }
    let kind = ask("blkid", &["-c", "/dev/null", "-s", "TYPE", "-o", "value", &device]).unwrap_or_default().trim().to_owned();
    let nothing = || {
        t(
            "En ese disco no hay ningún Liminal OS. Si tienes otro cifrado, prueba con él.",
            "There is no Liminal OS on that disk. If you have another encrypted one, try it.",
        )
    };
    if !ROOTS.contains(&kind.as_str()) {
        return Err(nothing());
    }
    let id = uuid(&device)?;
    if write {
        forget_memory(&id)?;
    }
    let none = Entry { spec: String::new(), at: "/".into(), fs: String::new(), options: String::new() };
    let mut o =
        Open { disks, disk, part, device, fs: kind, id, table: vec![], esp: None, adopted: false, esp_error: String::new() };
    mount(&o.device, &o.fs, &none, write).map_err(|e| {
        log(&e);
        t(
            "El sistema de archivos del disco está dañado y no se puede abrir. No se ha cambiado nada. Si tus archivos te importan, no sigas usando ese disco y pide ayuda para recuperarlos.",
            "The file system of the disk is damaged and cannot be opened. Nothing has been changed. If your files matter to you, stop using that disk and ask for help to recover them.",
        )
    })?;
    if !is_ours(Path::new(ROOT), &probe::os_name(Path::new(ROOT))) {
        return Err(nothing());
    }
    if at(boot::UNFINISHED).is_file() {
        return Err(t(
            "La instalación de ese sistema no terminó, así que no hay nada que reparar. Instálalo otra vez.",
            "The installation of that system did not finish, so there is nothing to repair. Install it again.",
        ));
    }
    mount_rest(&mut o, &r.password, write)?;
    Ok(o)
}

fn unlock(device: &str, name: &str, password: &str, write: bool) -> Res {
    if password.is_empty() {
        return Err(t("Falta la contraseña del disco.", "The password of the disk is missing."));
    }
    let mut args = vec!["open", "--key-file", "-"];
    if !write {
        args.push("--readonly");
    }
    args.extend([device, name]);
    // The recovery key, however it has been typed.
    let done = Job::new("cryptsetup", &args).input(&luks::tidy(password)).run();
    done.map(drop).map_err(|e| {
        if e.contains("No key available") {
            return t(
                "La contraseña no abre el disco. También vale la clave de recuperación.",
                "The password does not open the disk. The recovery key also works.",
            );
        }
        e
    })
}

/// A hibernated system goes on with what it had in memory. If its disk changes meanwhile, that ruins it.
fn forget_memory(id: &str) -> Res {
    if !hibernated(id) {
        return Ok(());
    }
    log("El sistema estaba hibernado: se descarta su memoria");
    // The kernel protects the variables that it does not know.
    let _ = cmd("chattr", &["-i", HIBERNATED]);
    fs::remove_file(HIBERNATED).map_err(|e| {
        let what = t(
            "El sistema está hibernado y no se puede descartar lo que guardó; no se ha cambiado nada.",
            "The system is hibernated and what it kept cannot be discarded; nothing has been changed.",
        );
        format!("{what} {e}")
    })
}

fn hibernated(id: &str) -> bool {
    let bytes = fs::read(HIBERNATED).unwrap_or_default();
    // Four bytes of attributes, and then text of 16 bits.
    let text: String = bytes.get(4..).unwrap_or_default().iter().filter(|b| **b != 0).map(|b| char::from(*b)).collect();
    !id.is_empty() && text.to_lowercase().contains(&id.to_lowercase())
}

/// Mounts one of its partitions in its place.
fn mount(device: &str, fs: &str, e: &Entry, write: bool) -> Res {
    let to = at(&e.at);
    let to = to.to_string_lossy();
    let to = to.trim_end_matches('/');
    let mut options: Vec<&str> = e.options.split(',').filter(|o| o.starts_with("subvol")).collect();
    if e.at == "/" && fs == "btrfs" {
        options.push("subvol=/@");
    }
    let kind = match fs {
        "fat32" => "vfat",
        f => f,
    };
    if write {
        // The same check as when it starts. It says that it failed also when it has corrected something; if it is not enough,
        // mounting it says so.
        let check = match kind {
            "vfat" => Some(("fsck.fat", ["-a", device])),
            "ext4" => Some(("e2fsck", ["-p", device])),
            _ => None,
        };
        if let Some((program, args)) = check
            && let Err(e) = firm(program, &args)
        {
            log(&e);
        }
        options.push(if kind == "vfat" { "umask=0077" } else { "noatime" });
    } else {
        options.extend(probe::untouched(if kind == "vfat" { "fat32" } else { kind }).unwrap_or("ro").split(','));
    }
    let done = cmd("mount", &["--mkdir", "-t", kind, "-o", &options.join(","), device, to]).map(drop);
    // Two of the same disk have to agree in this.
    if done.is_err() && !write && kind == "btrfs" && e.at != "/" {
        return cmd("mount", &["-t", kind, "-o", &format!("ro,{}", options[0]), device, to]).map(drop);
    }
    done
}

/// The rest of its partitions, except the ones of its users.
fn mount_rest(o: &mut Open, password: &str, write: bool) -> Res {
    o.table = table(&text("etc/fstab"));
    let locked: Vec<(String, String)> = text("etc/crypttab")
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_whitespace().next().zip(l.split_whitespace().nth(1)).map(|(a, b)| (a.to_owned(), b.to_owned())))
        .collect();
    let mut wanted: Vec<Entry> = o.table.iter().filter(|e| NEEDED.contains(&e.at.as_str())).cloned().collect();
    wanted.sort_by_key(|e| e.at.matches('/').count());
    for e in wanted {
        let boots = BOOTS.contains(&e.at.as_str()) && e.fs == "vfat";
        let own = format!("UUID={}", o.id);
        if e.spec.eq_ignore_ascii_case(&own) {
            mount(&o.device, &o.fs, &e, write)?;
            continue;
        }
        let name = format!("liminal{}", e.at.replace('/', "-"));
        let inner = locked.iter().find(|(n, _)| *n == name).and_then(|(_, spec)| Some(o.part_of(spec)?.path.clone()));
        if let Some(device) = inner {
            if !Path::new("/dev/mapper").join(&name).exists() {
                unlock(&device, &name, password, write)?;
            }
            mount(&format!("/dev/mapper/{name}"), &e.fs, &e, write)?;
            continue;
        }
        let there = o.part_of(&e.spec).cloned();
        let part = there.or_else(|| boots.then(|| spare_boot(o)).flatten().inspect(|_| o.adopted = true));
        match part {
            Some(p) => match mount(&p.path, &p.fs, &e, write) {
                Err(why) if boots => (o.esp, o.esp_error) = (Some((p, e.at.clone())), why),
                Err(why) if e.at == "/usr" => return Err(why),
                Err(why) => log(&why),
                Ok(()) if boots => o.esp = Some((p, e.at.clone())),
                Ok(()) => {}
            },
            None => log(&format!("{}: no está {}", e.at, e.spec)),
        }
    }
    if o.table.is_empty()
        && let Some(p) = spare_boot(o)
    {
        // Nobody says where it goes: as the installer does it.
        let e = Entry { spec: String::new(), at: "/boot".into(), fs: "vfat".into(), options: String::new() };
        mount(&p.path, &p.fs, &e, write)?;
        (o.esp, o.adopted) = (Some((p, e.at)), true);
    }
    Ok(())
}

/// The EFI partition of its disk, when the one that the system says is not there: someone has formatted it.
fn spare_boot(o: &Open) -> Option<Part> {
    let d = o.disk();
    let efi = |p: &&Part| {
        p.fs == "fat32" && d.layout.rows.iter().any(|r| r.path == p.path && r.field("type").eq_ignore_ascii_case(ESP_TYPE))
    };
    let all: Vec<&Part> = d.parts.iter().filter(efi).collect();
    // One that starts another system is of that one, unless there is no other.
    let free: Vec<&&Part> = all.iter().filter(|p| !probe::look(&p.path, &p.fs, p.size).boots).collect();
    match (&all[..], &free[..]) {
        ([only], _) => Some((*only).clone()),
        (_, [only]) => Some((**only).clone()),
        _ => None,
    }
}

/// What is wrong with a system and what would be done. It changes nothing.
pub fn look(r: &Request) -> Res<Value> {
    install::prepare()?;
    let Some(_lock) = install::lock(false)? else { return Err(busy()) };
    partition::close()?;
    let done = open(r, false).map(|o| check::look(&o).json(&o, &copies(&o)));
    let closed = partition::close();
    let v = done.map_err(|e| blame(r, e))?;
    closed.map(|()| v)
}

fn busy() -> String {
    t("Ya hay una instalación o una reparación en marcha.", "An installation or a repair is already running.")
}

/// The disk has said that it cannot read or write, and that matters more than what failed because of it.
fn blame(r: &Request, e: String) -> String {
    let disks = disks::quick().unwrap_or_default();
    let disk = disks.iter().find(|d| d.parts.iter().any(|p| p.path == r.root));
    match disk {
        None => t("El disco se ha desconectado.", "The disk was disconnected."),
        Some(d) if check::failing(&d.path) => {
            log(&e);
            t(
                "El disco no deja leer o escribir algunas de sus partes: está fallando. Copia cuanto antes tus archivos a otro disco, desde Archivos, y no lo repares hasta tenerlos a salvo.",
                "The disk cannot read or write some of its parts: it is failing. Copy your files to another disk as soon as you can, from Files, and do not repair it until they are safe.",
            )
        }
        // What does not fit in `/boot` has already been said in another way.
        Some(_) if e.contains("space left") || e.contains("os error 28") => {
            log(&e);
            t(
                "El disco está lleno y no queda sitio para terminar la reparación. Borra algo desde Archivos y repítela.",
                "The disk is full and there is no room left to finish the repair. Delete something from Files and repeat it.",
            )
        }
        Some(_) => e,
    }
}

/// The packages that pacman keeps after installing them: it downloads them again if they are needed.
fn forget_downloads() {
    for f in fs::read_dir(at("var/cache/pacman/pkg")).into_iter().flatten().flatten().map(|f| f.path()) {
        if f.is_file() && f.to_string_lossy().contains(".pkg.tar") {
            let _ = fs::remove_file(f);
        }
    }
    // Btrfs does not give the room back until it writes it down.
    let _ = cmd("sync", &["-f", ROOT]);
}

/// A copy of the system to go back to.
struct Copy {
    id: String,
    info: Value,
}

fn valid(id: &str) -> bool {
    id.len() == 15 && id.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() })
}

/// The newest first.
fn copies(o: &Open) -> Vec<Copy> {
    if o.fs != "btrfs" || with_top(o, "ro").is_err() {
        return vec![];
    }
    let mut all: Vec<Copy> = fs::read_dir(Path::new(WORK).join(COPIES))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let id = f.file_name().into_string().ok().filter(|i| valid(i))?;
            let info = serde_json::from_str(&probe::small_text(&f.path().join("info.json"))?).ok()?;
            f.path().join("root/etc").is_dir().then_some(Copy { id, info })
        })
        .collect();
    let _ = firm("umount", &[WORK]);
    all.sort_by(|a, b| b.id.cmp(&a.id));
    all
}

/// The whole disk, in `WORK`.
fn with_top(o: &Open, how: &str) -> Res {
    cmd("mount", &["--mkdir", "-t", "btrfs", "-o", &format!("{how},subvolid=5"), &o.device, WORK]).map(drop)
}

/// Does everything again, whatever `look` has found: it does no harm to what was right, and something may not have been seen.
pub fn run(r: &Request) -> Res {
    install::prepare()?;
    sys::catch_signals();
    let mut lock = install::lock(false)?.ok_or_else(busy)?;
    install::sign(&mut lock)?;
    sys::start_log()?;
    let _awake = install::awake("Repairing");
    let done = partition::close().and_then(|()| steps(r));
    if at("var/log").is_dir() {
        let _ = fs::copy(LOG, at("var/log/liminal-reparacion.log"));
    }
    let stopped = sys::cancelled();
    sys::forget_cancel();
    let closed = partition::close();
    let _ = cmd::<&str>("sync", &[]);
    if let Err(e) = done.and(closed) {
        let e = if stopped {
            t(
                "Se ha parado la reparación. Tus archivos están como estaban; repítela para que el sistema arranque.",
                "The repair was stopped. Your files are as they were; repeat it so that the system starts.",
            )
        } else {
            blame(r, e)
        };
        say(json!({ "error": e, "log": LOG }));
        drop(lock);
        std::process::exit(1);
    }
    progress(1.0);
    say(json!({ "done": true, "warnings": warnings() }));
    Ok(())
}

fn steps(r: &Request) -> Res {
    if !r.copy.is_empty() && !valid(&r.copy) {
        return Err(changed());
    }
    let mut names = vec![t("Abriendo el sistema", "Opening the system")];
    if !r.copy.is_empty() {
        names.push(t("Volviendo a la copia", "Going back to the copy"));
    }
    names.extend([
        t("Revisando los archivos del sistema", "Checking the files of the system"),
        t("Rehaciendo el núcleo y su imagen de inicio", "Making the kernel and its startup image again"),
        t("Poniendo el gestor de arranque", "Installing the boot loader"),
        t("Comprobando que todo está en su sitio", "Checking that everything is in its place"),
    ]);
    let of = names.len();
    let mut names = names.into_iter().enumerate();
    let mut step = |span: f64| {
        if let Some((i, text)) = names.next() {
            say(json!({ "step": i + 1, "of": of, "text": text }));
        }
        phase(span);
    };
    let whole = if r.copy.is_empty() { 1.0 } else { 0.7 };

    step(10.0 * whole);
    // Before mounting anything: it looks inside the other partitions.
    let windows = boot::any_windows(&disks::quick()?);
    progress(0.5);
    let mut o = open(r, true)?;
    if !r.copy.is_empty() {
        step(30.0);
        enter(&o)?;
        restore(&r.copy)?;
        // What is mounted is what there was; the copy has taken its place.
        partition::leave()?;
        let root = Entry { spec: String::new(), at: "/".into(), fs: String::new(), options: String::new() };
        mount(&o.device, &o.fs, &root, true)?;
        (o.esp, o.adopted, o.esp_error) = (None, false, String::new());
        mount_rest(&mut o, &r.password, true)?;
    }
    if o.esp.is_none() || !o.esp_error.is_empty() {
        return Err(check::no_boot(&o));
    }

    step(10.0 * whole);
    enter(&o)?;
    let before = check::look(&o);
    if before.full {
        forget_downloads();
    }
    mend_table(&o, &before)?;
    (o.table, o.adopted) = (table(&text("etc/fstab")), false);
    mend_packages(&before)?;

    step(45.0 * whole);
    let signed = signing::signed();
    let menu = menu(&o, &before, windows)?;
    kernels(&o)?;

    step(20.0 * whole);
    let app = menu.mend(&before.loader, before.menu_good, signed.then_some(SIGNED))?;
    if signed {
        progress(0.5);
        signing::again()?;
        // What the firmware of another board does not know.
        let state: Value = serde_json::from_str(&text("run/liminal/arranque.json")).unwrap_or_default();
        if state["enrolled"] != true {
            warn(t(
                "El arranque está firmado, pero la placa de este equipo no tiene tus claves. Deja Secure Boot desactivado hasta activarlo otra vez en Configuración, Firmware.",
                "The startup is signed, but the board of this computer does not have your keys. Leave Secure Boot off until you turn it on again in Settings, Firmware.",
            ));
        }
    }
    // Complete in the disk before there is something that starts it.
    cmd::<&str>("sync", &[])?;
    let (esp, _) = o.esp.as_ref().ok_or("ESP")?;
    if !check::listed_first(&check::entries(), &o.partition_id(&esp.path), app) {
        boot::listed(o.disk_of(&esp.path), &[o.partition_id(&esp.path)], &menu, app)?;
    }

    step(5.0 * whole);
    let after = check::look(&o);
    let left: Vec<&str> = after.faults().collect();
    if !after.damaged.is_empty() {
        return Err(no_files(&after.names()));
    }
    if !left.is_empty() {
        let what =
            t("La reparación ha terminado, pero sigue habiendo fallos:", "The repair has ended, but something is still wrong:");
        return Err(format!("{what} {}", left.join(" ")));
    }
    after.notes().for_each(|n| warn(n.to_owned()));
    Ok(())
}

/// Leaves the system ready to run its own programs inside, as if it had started. Its `/run` lasts until the end: what is signed
/// needs to remember what has been made since then.
fn enter(o: &Open) -> Res {
    let to = |p: &str| at(p).to_string_lossy().into_owned();
    cmd("mount", &["--mkdir", "-t", "proc", "proc", &to("proc")])?;
    cmd("mount", &["--mkdir", "--rbind", "/sys", &to("sys")])?;
    cmd("mount", &["--mkdir", "--rbind", "/dev", &to("dev")])?;
    for p in ["run", "tmp"] {
        cmd("mount", &["--mkdir", "-t", "tmpfs", "-o", "nosuid,nodev,mode=755", "tmpfs", &to(p)])?;
    }
    // Without it, `lsblk` does not say which is the EFI partition, and sbctl refuses to sign.
    cmd("mount", &["--mkdir", "--bind", "/run/udev", &to("run/udev")])?;
    // The menus of the copies are written with the options of what has started, which here is the USB.
    let options = check::options(o, &check::loader()).map_or_else(|| o.options(), Ok)?;
    let file = to("run/liminal/cmdline");
    sys::write(Path::new(&file), &format!("{options}\n"))?;
    cmd("mount", &["--bind", &file, &to("proc/cmdline")]).map(drop)
}

/// Runs one of its programs.
fn within<'a>(program: &str, args: &[&str]) -> Job<'a> {
    let all: Vec<&str> = [&[ROOT, program], args].concat();
    Job::new("chroot", &all)
}

/// The system itself knows how to do it, without a moment with neither one nor the other. What there is becomes another copy.
fn restore(id: &str) -> Res {
    let events = at("run/liminal/apps/events");
    sys::write(&events, "")?;
    sys::write(&at("run/liminal/apps/control"), "")?;
    let last = |key: &str| -> Option<Value> {
        let all = fs::read_to_string(&events).ok()?;
        all.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|v| !v[key].is_null())
    };
    let mut tick = || {
        if let Some(p) = last("percent").and_then(|v| v["percent"].as_f64()) {
            progress(p / 100.0);
        }
    };
    let done = within("liminal", &["root-work", "restore", id]).firm().on_tick(&mut tick).run();
    match (last("done"), last("error")) {
        (Some(_), _) => Ok(()),
        (None, Some(v)) => Err(v["error"].as_str().unwrap_or_default().to_owned()),
        _ => done.and(Err(t("No se ha podido volver a la copia.", "It was not possible to go back to the copy."))),
    }
}

/// `/etc/fstab`: the boot partition, if it is another one, and that what is not connected does not stop the startup.
fn mend_table(o: &Open, before: &Report) -> Res {
    let old = text("etc/fstab");
    let new = if o.table.is_empty() {
        let mut volumes = vec![o.volume()];
        if let Some((p, at)) = &o.esp {
            let used = crate::layout::Use { fs: "fat32".into(), mount: at.clone(), ..Default::default() };
            volumes.push(Volume { device: p.path.clone(), partition: p.path.clone(), used, mapper: String::new() });
        }
        warn(t(
            "Se ha escrito de nuevo la lista de discos del sistema (fstab), solo con el sistema y su partición de arranque. Si usabas otros discos, añádelos otra vez.",
            "The list of disks of the system (fstab) has been written again, with only the system and its boot partition. If you used other disks, add them again.",
        ));
        partition::fstab(&volumes, uuid)?
    } else {
        let esp = o.esp.as_ref().filter(|_| o.adopted).map(|(p, at)| (at.as_str(), p.uuid.as_str()));
        table_with(&old, esp, &before.absent)
    };
    if new == old {
        return Ok(());
    }
    if !old.is_empty() && !at("etc/fstab.antes-de-reparar").exists() {
        replace(&at("etc/fstab.antes-de-reparar"), old.as_bytes())?;
    }
    replace(&at("etc/fstab"), new.as_bytes())
}

fn table_with(old: &str, esp: Option<(&str, &str)>, absent: &[String]) -> String {
    let line = |l: &str| {
        let words: Vec<&str> = l.split_whitespace().collect();
        let Some(e) = table(l).pop() else { return format!("{l}\n") };
        let mut words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        match esp {
            Some((at, id)) if at == e.at => words[0] = format!("UUID={id}"),
            _ if absent.contains(&e.spec) && words.len() > 3 => words[3] = format!("{},nofail", e.options),
            _ if absent.contains(&e.spec) => words.push("nofail".into()),
            _ => return format!("{l}\n"),
        }
        words.join(" ") + "\n"
    };
    old.lines().map(line).collect()
}

/// Puts back the files that are missing or damaged in the programs that the system cannot do without: only those, and from the
/// same version of the package, as if nothing had happened. Its own pacman may not even start.
fn mend_packages(before: &Report) -> Res {
    for (i, (name, files)) in before.damaged.iter().enumerate() {
        let done = package(name).and_then(|from| {
            // `[` is a program, and here it would be the start of a pattern.
            let list: String = files.iter().map(|f| f.replace('[', "\\[") + "\n").collect();
            Job::new("bsdtar", &["-xpUf", &*from.to_string_lossy(), "-C", ROOT, "-T", "/dev/stdin"]).input(&list).firm().run()
        });
        if let Err(e) = done {
            sys::check_cancel()?;
            log(&e);
        }
        progress((i + 1) as f64 / before.damaged.len() as f64);
    }
    if before.damaged.contains_key("linux")
        && let Some(k) = check::usual()
    {
        cmd("depmod", &["-b", ROOT, &k.version])?;
    }
    // Without the rest, what starts it can be repaired anyway, and at the end it is said.
    if check::usual().is_some() { Ok(()) } else { Err(no_files("linux")) }
}

fn no_files(names: &str) -> String {
    t(
        &format!(
            "No se han podido recuperar los archivos que faltan de {names}. Conecta el equipo a internet y repítelo, o vuelve a una copia anterior."
        ),
        &format!(
            "The missing files of {names} could not be recovered. Connect the computer to the Internet and repeat it, or go back to an earlier copy."
        ),
    )
}

/// A package in the version that the system has: the one that was downloaded then or, if it is not there, that of our
/// servers or that of the archive of Arch, which keeps them all.
fn package(name: &str) -> Res<PathBuf> {
    let (db, keys, cache) = (at("var/lib/pacman"), at("etc/pacman.d/gnupg"), at("var/cache/pacman/pkg"));
    let (db, keys, folder) = (db.to_string_lossy(), keys.to_string_lossy(), cache.to_string_lossy());
    let list = cmd("pacman", &["-b", &db, "-Q", name])?;
    let version = list.split_whitespace().nth(1).ok_or(name)?;
    let find = || {
        let all = fs::read_dir(&cache).into_iter().flatten().flatten().map(|f| f.path());
        let right = |f: &PathBuf| f.file_name().is_some_and(|n| is_package(&n.to_string_lossy(), name, version));
        all.into_iter().find(right)
    };
    if let Some(f) = find() {
        return Ok(f);
    }
    let first = name.chars().next().unwrap_or_default();
    let mut places = servers(&text(data::OWN_SERVERS.trim_start_matches('/')));
    places.push(format!("https://archive.archlinux.org/packages/{first}/{name}"));
    let urls = places.iter().flat_map(|p| ["x86_64", "any"].map(|arch| format!("{p}/{name}-{version}-{arch}.pkg.tar.zst")));
    // The signature is checked with the keys of the system; it is only downloaded.
    let get = |url: String| {
        let args = ["-r", ROOT, "-b", &db, "--gpgdir", &keys, "--cachedir", &folder, "--noconfirm", "-Uw", &url];
        Job::new("pacman", &args).limit(Duration::from_secs(900)).run()
    };
    let mut last = Err(name.to_owned());
    for url in urls {
        last = get(url);
        if let Some(f) = find() {
            return Ok(f);
        }
        sys::check_cancel()?;
    }
    last.and(Err(name.to_owned()))
}

/// `Server = https://example.org/$arch`
fn servers(list: &str) -> Vec<String> {
    let all = list.lines().filter_map(|l| l.trim().strip_prefix("Server")?.trim_start().strip_prefix('='));
    all.map(|s| s.trim().trim_end_matches('/').replace("$arch", "x86_64").replace("$repo", "liminal")).collect()
}

/// `bash-5.3.20-1-x86_64.pkg.tar.zst`
fn is_package(file: &str, name: &str, version: &str) -> bool {
    let rest = file.strip_prefix(name).and_then(|r| r.strip_prefix('-')).and_then(|r| r.strip_prefix(version));
    rest.is_some_and(|r| r.starts_with('-') && r.contains(".pkg.tar") && !r.ends_with(".sig") && !r.ends_with(".part"))
}

/// The kernels of the system in `/boot`, and their images again for this computer.
fn kernels(o: &Open) -> Res {
    let conf = "etc/mkinitcpio.conf.d/liminal.conf";
    let encrypts = text(conf).contains("sd-encrypt");
    if !at(conf).is_file() || encrypts != o.luks() {
        replace(&at(conf), boot::hooks(boot::inside_exists("usr/bin/plymouth"), o.luks()).as_bytes())?;
    }
    let all = check::kernels();
    let size = |p: PathBuf| fs::metadata(p).map_or(0, |m| m.len());
    let mut need = 32 * MIB;
    for k in &all {
        need += size(at(&format!("boot/initramfs-{}.img", k.package))).max(IMAGE) * if signing::signed() { 2 } else { 1 };
        if size(at(&format!("boot/vmlinuz-{}", k.package))) != size(k.file()) {
            need += size(k.file());
        }
    }
    make_room(o, need)?;
    for k in &all {
        let content = fs::read(k.file()).map_err(|e| format!("{}: {e}", k.file().display()))?;
        replace(&at(&format!("boot/vmlinuz-{}", k.package)), &content).map_err(no_room)?;
        if !at(&format!("etc/mkinitcpio.d/{}.preset", k.package)).is_file() {
            boot::preset(&k.package)?;
        }
    }
    progress(0.2);
    let when = || fs::metadata(at("boot/initramfs-linux.img")).and_then(|m| m.modified()).ok();
    let old = when();
    let made = within("mkinitcpio", &["-P"]).run();
    sys::check_cancel()?;
    progress(0.9);
    let Err(e) = made else { return Ok(()) };
    // It also says that it failed for some driver that does not exist, with the image already made.
    log(&e);
    if check::image(o).is_none() {
        if when() == old {
            warn(t(
                "No se ha podido rehacer la imagen de inicio; se queda la que había, que está bien.",
                "The startup image could not be made again; the one there was stays, and it is fine.",
            ));
        }
        return Ok(());
    }
    Err(if e.contains("No space left") || e.contains("No queda") { no_room(e) } else { e })
}

fn no_room(e: String) -> String {
    if !e.contains("space left") && !e.contains("os error 28") {
        return e;
    }
    // What is of nobody here, for whoever has to choose what to take away.
    let own = |n: &str| {
        ["vmlinuz-", "initramfs-"].iter().any(|p| n.starts_with(p)) || ["EFI", "grub", "loader", "liminal"].contains(&n)
    };
    let mut big: Vec<(u64, String)> = fs::read_dir(at("boot"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| (f.metadata().map_or(0, |m| m.len()), f.file_name().to_string_lossy().into_owned()))
        .filter(|(size, n)| *size > 8 * MIB && !own(n))
        .collect();
    big.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
    let list = big.iter().take(3).map(|(s, n)| format!("{} ({} MiB)", short(n), s / MIB)).collect::<Vec<_>>().join(", ");
    let (es, en) = if list.is_empty() {
        (String::new(), String::new())
    } else {
        (
            format!(" Lo que más ocupa y no es del sistema: {list}."),
            format!(" What takes the most and is not of the system: {list}."),
        )
    };
    t(
        &format!(
            "No queda sitio en la partición de arranque.{es} La reparación no borra archivos tuyos: quítalos de ahí con Archivos y repítela."
        ),
        &format!(
            "There is no room left on the boot partition.{en} The repair does not delete files of yours: take them out with Files and repeat it."
        ),
    )
}

/// What cuts have left in `/boot`, and then the kernels of the oldest copies: they are still good without them, because going back
/// to one makes it again.
fn make_room(o: &Open, need: u64) -> Res {
    let folder = at("boot");
    for f in fs::read_dir(&folder).into_iter().flatten().flatten().map(|f| f.path()) {
        let name = f.to_string_lossy().into_owned();
        if f.is_file() && [".img.tmp", ".nuevo", ".cfg.liminal"].iter().any(|e| name.ends_with(e)) {
            let _ = fs::remove_file(f);
        }
    }
    let kept = folder.join(KEPT);
    if probe::free_space(&folder) >= need || !kept.is_dir() || o.fs != "btrfs" {
        return Ok(());
    }
    with_top(o, "rw")?;
    let done = || -> Res {
        let list = |id: &str| Path::new(WORK).join(COPIES).join(id).join("info.json");
        let mut ids: Vec<String> = fs::read_dir(Path::new(WORK).join(COPIES))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| f.file_name().into_string().ok().filter(|i| valid(i)))
            .collect();
        ids.sort();
        let read = |id: &str| serde_json::from_str::<Value>(&probe::small_text(&list(id))?).ok();
        for turn in 0..=ids.len() {
            let used: Vec<String> =
                ids.iter().filter_map(|id| Some(read(id)?["boot"].as_str()?.to_owned())).filter(|b| !b.is_empty()).collect();
            for f in fs::read_dir(&kept).into_iter().flatten().flatten() {
                if !used.iter().any(|u| f.file_name() == u.as_str()) {
                    let _ = fs::remove_dir_all(f.path());
                }
            }
            if probe::free_space(&folder) >= need {
                break;
            }
            if let Some(id) = ids.get(turn)
                && let Some(mut v) = read(id)
            {
                log(&format!("La copia {id} se queda sin su núcleo en /boot"));
                v["boot"] = "".into();
                replace(&list(id), v.to_string().as_bytes())?;
            }
        }
        Ok(())
    };
    let result = done();
    firm("umount", &[WORK]).and(result)
}

/// The boot loader and what its menu has to say.
fn menu(o: &Open, before: &Report, windows: Option<boot::Windows>) -> Res<Menu> {
    let (part, folder) = o.esp.as_ref().ok_or("ESP")?;
    let locale = text("etc/locale.conf");
    let language =
        locale.lines().find_map(|l| l.trim().strip_prefix("LANG=")).unwrap_or("en_US.UTF-8").trim_matches('"').to_owned();
    Ok(Menu {
        language,
        options: match check::options(o, &before.loader) {
            Some(options) => options,
            None => o.options()?,
        },
        timeout: if windows.is_some() { 3 } else { 2 },
        windows,
        esp: folder.trim_start_matches('/').to_owned(),
        esp_path: part.path.clone(),
        ours: check::alone(&before.loader, folder),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "# <dispositivo> <carpeta>\nUUID=A / btrfs noatime,subvol=/@ 0 0\nUUID=B-1 /boot vfat umask=0077 0 2\n\nUUID=C /mnt/mis\\040datos ext4 defaults 0 2\nUUID=D none swap\n";

    #[test]
    fn tables() {
        let t = table(TABLE);
        assert_eq!(t.len(), 4);
        assert_eq!((t[2].at.as_str(), t[3].options.as_str()), ("/mnt/mis datos", "defaults"));
        assert_eq!(table_with(TABLE, None, &[]), TABLE);
        let new = table_with(TABLE, Some(("/boot", "F-2")), &["UUID=C".into(), "UUID=D".into()]);
        assert!(new.contains("\nUUID=F-2 /boot vfat umask=0077 0 2\n") && new.contains("ext4 defaults,nofail 0 2\n"), "{new}");
        assert!(new.contains("UUID=A / btrfs noatime,subvol=/@ 0 0\n") && new.ends_with("UUID=D none swap nofail\n"), "{new}");
        assert!(new.contains("/mnt/mis\\040datos"));
    }

    #[test]
    fn own_servers() {
        let all =
            servers("# Server = https://no.example\nServer = https://a.example/$repo/$arch/\n\n  Server=https://b.example\n");
        assert_eq!(all, ["https://a.example/liminal/x86_64", "https://b.example"]);
    }

    #[test]
    fn packages_of_one_version() {
        let is = |f| is_package(f, "bash", "5.3.20-1");
        assert!(is("bash-5.3.20-1-x86_64.pkg.tar.zst"));
        for f in [
            "bash-5.3.20-1-x86_64.pkg.tar.zst.sig",
            "bash-5.3.20-10-x86_64.pkg.tar.zst",
            "bash-completion-5.3.20-1-any.pkg.tar.zst",
        ] {
            assert!(!is(f), "{f}");
        }
    }

    #[test]
    fn copies_have_a_date_as_their_name() {
        assert!(valid("20261224-101500"));
        for bad in ["", "20261224_101500", "../../../../etc", "20261224-10150a", "20261224-1015000"] {
            assert!(!valid(bad), "{bad}");
        }
    }
}
