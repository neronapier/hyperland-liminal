//! Secure Boot with keys of this computer: everything that starts it is signed, or covered by something that is.
//!
//! What the firmware checks is only the signature of the first program, so each boot loader has to check the rest by itself:
//!
//! - Limine: the hash of its menu goes inside its own file, which is what is signed, and the menu has the hash of each kernel and
//!   image. A folder with both replaces the previous one at once: there is no moment with one of each.
//! - systemd-boot: it checks nothing but signatures, and an image next to a kernel has none. So kernel, image and options go
//!   together in a signed file (UKI). A kernel alone is never signed: it would start with the image of anyone.
//! - GRUB: menu, theme and modules inside the signed file. It starts the kernels through the firmware, which wants their
//!   signature, so they are joined as with systemd-boot; and it wants one of its own next to each file that it reads.
//!
//! The menus that `menu` writes are the originals, in `FOLDER`, out of the reach of whoever can only write in the EFI partition.
//! Each change of the menu, of a kernel or of a boot loader calls `seal`, that makes the signed ones from them. What has changed
//! while the computer was off is never signed. The keys are in the disk of the system: without encryption, whoever takes the disk
//! has them.
use super::{copies, copies::Disk, copies::run, kernel, menu, root};
use crate::util::*;
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::CString,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// In the system that starts, which is not always the one in use.
const FOLDER: &str = "var/lib/liminal/arranque";
/// For whoever has no permissions: how things are.
pub const SHOWN: &str = "/run/liminal/arranque.json";
/// What was not as it was left when the computer started. It also says that it has been looked at.
const CHANGED: &str = "/run/liminal/arranque-cambios.json";
const LOCK: &str = "/run/liminal/arranque.lock";
const CONFIG: &str = "/run/liminal/arranque-sbctl.yaml";
const VARS: &str = "/sys/firmware/efi/efivars";
const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
const DATABASE: &str = "db-d719b2cb-3d3a-4596-a3bc-dad00e67656f";
/// Name of the link in the folder of mkinitcpio, that calls it after making an image.
pub const LINK: &str = "liminal-firmar";

const LIMINE: &str = "/usr/share/limine/BOOTX64.EFI";
const STUB: &str = "/usr/lib/systemd/boot/efi/linuxx64.efi.stub";
const SYSTEMD: &str = "usr/lib/systemd/boot/efi/systemd-bootx64.efi";
const SYSTEMD_OWN: &str = "/boot/EFI/systemd/systemd-bootx64.efi";
const FALLBACK: &str = "/boot/EFI/BOOT/BOOTX64.EFI";
const ENTRIES: &str = "/boot/loader/entries";
/// The signed kernels of systemd-boot.
const IMAGES: &str = "/boot/EFI/liminal";
const GRUB_FILES: &str = "/usr/lib/grub/x86_64-efi";
const HOOKS: &str = "etc/pacman.d/hooks";
const GRUB_HOOK: &str = "91-liminal-grub.hook";
const GRUB_COPY_HOOK: &str = "92-liminal-grub-loader.hook";
const FWUPD: &str = "usr/lib/fwupd/efi/fwupdx64.efi";
const FWUPD_CONFIG: &str = "/etc/fwupd/fwupd.conf";
/// Left free in the EFI partition.
const SPARE: u64 = 16 << 20;

fn say(es: &str, en: &str) -> String {
    if menu::spanish() { es.into() } else { en.into() }
}

fn variable(name: &str) -> Option<Vec<u8>> {
    // Four bytes of attributes go first.
    fs::read(Path::new(VARS).join(name)).ok().filter(|v| v.len() > 4).map(|v| v[4..].to_vec())
}

fn flag(name: &str) -> Option<bool> {
    Some(variable(&format!("{name}-{GLOBAL}"))?[0] == 1)
}

/// `on`, `off`, `setup` (the firmware waits for new keys) or `none` (it does not know what this is).
pub fn firmware() -> &'static str {
    match (flag("SecureBoot"), flag("SetupMode")) {
        (None, _) => "none",
        (Some(true), _) => "on",
        (_, Some(true)) => "setup",
        _ => "off",
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn text(path: &Path) -> Res<String> {
    fs::read_to_string(path).map_err(|e| fail(path, e))
}

/// BLAKE2b, the one that Limine uses.
fn b2(path: &Path) -> Res<String> {
    let line = run("b2sum", &["--", &path.to_string_lossy()])?;
    // It begins with a bar if the name has odd characters.
    let hash: String = line.trim_start_matches('\\').chars().take(128).collect();
    let right = hash.len() == 128 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    if right { Ok(hash) } else { Err(format!("b2sum: {}", path.display())) }
}

fn mark(text: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, text.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn with(path: &Path, end: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(end);
    p.into()
}

fn gone(path: &Path) {
    let _ = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
}

fn settle() -> Res {
    run("sync", &["-f", "/boot"]).map(drop)
}

/// The last word of the order of a hook.
fn hook_word(root: &Path, name: &str) -> Option<String> {
    let all = fs::read_to_string(root.join(HOOKS).join(name)).ok()?;
    let order = all.lines().find_map(|l| l.strip_prefix("Exec = "))?;
    order.split_whitespace().last().map(str::to_owned)
}

/// The value that follows an option in the order of a hook.
fn hook_option(root: &Path, name: &str, option: &str) -> Option<String> {
    let all = fs::read_to_string(root.join(HOOKS).join(name)).ok()?;
    let order = all.lines().find_map(|l| l.strip_prefix("Exec = "))?;
    let mut words = order.split_whitespace().skip_while(|w| *w != option);
    words.nth(1).map(str::to_owned)
}

/// Boards that are known not to check anything, or to do it wrong.
fn quirks() -> Value {
    let all = run("/usr/bin/sbctl", &["status", "--json"]).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    all.map_or_else(|| json!([]), |v| v["firmware_quirks"].clone())
}

/// Which boot loader there is, its file and its menu. The hooks that the installer left say where things are.
fn found() -> Option<(&'static str, String, String)> {
    let root = Path::new("/");
    let is = |p: &str| Path::new(p).is_file();
    if let Some(app) = hook_word(root, "90-liminal-limine.hook").filter(|a| a.starts_with("/boot/") && is(a)) {
        let conf = if app == FALLBACK { "/boot/limine.conf".into() } else { "/boot/EFI/liminal/limine.conf".to_owned() };
        return is(&conf).then_some(("limine", app, conf));
    }
    if let Some(folder) = hook_option(root, GRUB_HOOK, "--efi-directory").filter(|f| f.starts_with('/')) {
        let app = hook_word(root, GRUB_COPY_HOOK).unwrap_or_else(|| format!("{folder}/EFI/liminal/grubx64.efi"));
        return is("/boot/grub/grub.cfg").then_some(("grub", app, "/boot/grub/grub.cfg".into()));
    }
    let own = Path::new(ENTRIES).join("liminal.conf").is_file() && is(SYSTEMD_OWN);
    own.then(|| ("systemd-boot", SYSTEMD_OWN.into(), ENTRIES.into()))
}

/// What is signed, and how it was left.
struct Chain {
    /// The system that starts next time.
    system: PathBuf,
    /// Its folder of keys, menus and notes.
    dir: PathBuf,
    disk: Option<Disk>,
    info: Value,
    /// Hash of each file that takes part, by its path.
    files: BTreeMap<String, String>,
    /// From what each file that is made here was made.
    made: BTreeMap<String, String>,
    /// The files without which the computer does not start by itself.
    main: Vec<String>,
    /// What must not be signed, and whether it is known.
    changed: Option<HashSet<String>>,
}

/// Where the system that starts is, and the disk that has had to be mounted to get there.
fn place() -> Res<(PathBuf, Option<Disk>)> {
    match copies::place() {
        Ok(p) if p.subvolume != "/@" => {
            let disk = Disk::open()?;
            Ok((disk.system(), Some(disk)))
        }
        _ => Ok(("/".into(), None)),
    }
}

/// Whether the menus of this computer are signed. Only root knows it.
pub fn active() -> bool {
    place().is_ok_and(|(system, _)| system.join(FOLDER).join("info.json").is_file())
}

/// Where the menus are written, if they are signed: `limine.conf` or the folder of the entries.
pub fn source(loader: &str) -> Option<PathBuf> {
    let c = Chain::open().ok()??;
    let name = if loader == "limine" { "limine.conf" } else { "entries" };
    (c.info["loader"] == loader).then(|| c.dir.join(name))
}

/// How many times what a kernel takes in `/boot`: those that need it joined with its image also have it apart.
pub fn times() -> u64 {
    if matches!(Chain::open(), Ok(Some(c)) if c.info["loader"] != "limine") { 2 } else { 1 }
}

impl Chain {
    /// None if nothing is signed here.
    fn open() -> Res<Option<Self>> {
        let (system, disk) = place()?;
        let dir = system.join(FOLDER);
        let Some(info) = read_json(&dir.join("info.json")) else { return Ok(None) };
        let notes = read_json(&dir.join("notes.json")).unwrap_or_default();
        // GRUB sees the whole disk, not the system that is mounted.
        let whole = disk.is_none() && info["loader"] == "grub" && !copies::separate_boot() && copies::place().is_ok();
        let disk = if whole { Some(Disk::open()?) } else { disk };
        let map = |k: &str| -> BTreeMap<String, String> {
            let all = notes[k].as_object().cloned().unwrap_or_default();
            all.into_iter().filter_map(|(k, v)| Some((k, v.as_str()?.to_owned()))).collect()
        };
        let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect();
        let changed = read_json(Path::new(CHANGED))
            .map(|v| v.as_object().into_iter().flatten().filter_map(|(_, h)| h.as_str().map(str::to_owned)).collect());
        let (files, made, main) = (map("files"), map("made"), list(&notes["main"]));
        Ok(Some(Chain { system, dir, disk, info, files, made, main, changed }))
    }

    fn save(&self) -> Res {
        let v = json!({ "files": self.files, "made": self.made, "main": self.main });
        menu::put(&self.dir.join("notes.json"), &v.to_string())
    }

    fn word(&self, k: &str) -> &str {
        self.info[k].as_str().unwrap_or_default()
    }

    fn app(&self) -> PathBuf {
        self.word("app").into()
    }

    /// What is signed goes in the EFI partition. Without it, everything would be written in the folder where it should be.
    fn mounted(&self) -> Res {
        let inside = |f: &&str| self.app().starts_with(f);
        let folder = ["/boot/efi", "/efi", "/boot"].into_iter().find(inside).ok_or_else(|| self.word("app").to_owned())?;
        if copies::mount_of(folder).is_some() {
            return Ok(());
        }
        Err(format!("{folder}: {}", say("no está montada la partición de arranque", "the boot partition is not mounted")))
    }

    /// Once each time the computer starts, before anything changes: what is not as it was left.
    fn look(&mut self) -> Res {
        if self.changed.is_some() {
            return Ok(());
        }
        let mut all = Map::new();
        // One of these in the place of another is a change of ours that the power cut short.
        let known: HashSet<&String> = self.files.values().collect();
        for path in self.files.keys() {
            if let Some(now) = Path::new(path).is_file().then(|| b2(Path::new(path))).transpose()?.filter(|n| !known.contains(n))
            {
                all.insert(path.clone(), now.into());
            }
        }
        write(Path::new(CHANGED), Value::from(all.clone()).to_string())?;
        self.changed = Some(all.values().filter_map(|v| v.as_str().map(str::to_owned)).collect());
        Ok(())
    }

    /// The hash of something that can be signed: it was already, or it has been made since the computer is on.
    fn trusted(&mut self, path: &Path, fresh: &mut BTreeMap<String, String>) -> Res<String> {
        let name = path.to_string_lossy().into_owned();
        if let Some(h) = fresh.get(&name) {
            return Ok(h.clone());
        }
        self.look()?;
        let hash = b2(path)?;
        if self.changed.as_ref().is_some_and(|c| c.contains(&hash)) {
            return Err(format!(
                "{name}: {}",
                say("ha cambiado con el equipo apagado", "it has changed while the computer was off")
            ));
        }
        fresh.insert(name, hash.clone());
        Ok(hash)
    }

    fn sbctl(&self, args: &[&str]) -> Res<String> {
        let own = self.dir.join("sbctl").to_string_lossy().into_owned();
        let program = if Path::new("/usr/bin/sbctl").is_file() { "/usr/bin/sbctl" } else { &own };
        tool(program, &self.dir, args)
    }

    /// Signs a file where nobody looks for it yet. In our folder, because sbctl shuts itself out of the rest of the disk.
    fn sign(&self, file: &Path) -> Res {
        let own = self.dir.join("firmando.efi");
        let at = own.to_string_lossy();
        copies::replace(file, &own)?;
        let done = self.sbctl(&["sign", &at]).and_then(|_| self.sbctl(&["verify", "--json", &at])).and_then(|answer| {
            // It ends well also when it is not signed.
            let all: Value = serde_json::from_str(&answer).map_err(|e| format!("sbctl: {e}"))?;
            let signed = all.as_array().is_some_and(|a| a.len() == 1 && a[0]["is_signed"] == 1);
            let bad = || format!("{}: {}", file.display(), say("no ha quedado firmado", "it was not signed"));
            if signed { copies::replace(&own, file) } else { Err(bad()) }
        });
        gone(&own);
        done
    }

    /// Makes the signed menus again. What is already right is not touched.
    fn seal(&mut self) -> Res {
        self.look()?;
        self.keep_tool();
        let mut fresh = BTreeMap::new();
        let main = match self.word("loader") {
            "limine" => self.limine(&mut fresh)?,
            "systemd-boot" => self.systemd(&mut fresh)?,
            "grub" => self.grub(&mut fresh)?,
            l => return Err(l.to_owned()),
        };
        self.files = fresh;
        self.main = main.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        self.save()?;
        settle()?;
        if let Err(e) = self.firmware_updates() {
            eprintln!("{e}");
        }
        self.verify()
    }

    /// A copy of the system from before this was turned on does not have it, and could not be signed when it takes the place of
    /// the usual one.
    fn keep_tool(&self) {
        let (from, to) = (Path::new("/usr/bin/sbctl"), self.dir.join("sbctl"));
        let id = |p: &Path| fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()));
        if from.is_file() && id(from) != id(&to) {
            let _ = run("cp", &["--preserve=mode,timestamps", &from.to_string_lossy(), &to.to_string_lossy()]);
        }
    }

    /// Whether the computer is going to start by itself with what there is now.
    fn verify(&self) -> Res {
        let bad = |p: &str| format!("{p}: {}", say("no está firmado", "it is not signed"));
        if self.main.is_empty() {
            return Err(bad(self.word("app")));
        }
        for p in self.main.iter().chain([&self.word("app").to_owned()]) {
            let known = self.files.get(p).ok_or_else(|| bad(p))?;
            if b2(Path::new(p)).ok().as_ref() != Some(known) {
                return Err(bad(p));
            }
        }
        Ok(())
    }

    fn limine(&mut self, fresh: &mut BTreeMap<String, String>) -> Res<Vec<PathBuf>> {
        let source = text(&self.dir.join("limine.conf"))?;
        let mut problem = None;
        let mut hash = |p: &str| {
            self.trusted(&Path::new("/boot").join(p.trim_start_matches('/')), fresh)
                .inspect_err(|e| problem = Some(e.clone()))
                .ok()
        };
        let new = limine_sealed(&source, &mut hash);
        let main: Vec<PathBuf> =
            limine_main(&source).iter().map(|p| Path::new("/boot").join(p.trim_start_matches('/'))).collect();
        if let Some(e) = problem {
            // The others can be missing: whoever chooses them is told so by Limine.
            eprintln!("{e}");
        }
        let app = self.app();
        let folder = app.parent().ok_or("EFI")?.to_owned();
        let key = mark(&format!("{new}{}", b2(Path::new(LIMINE))?));
        let (app_name, conf) = (self.word("app").to_owned(), folder.join("limine.conf"));
        let right = |c: &Self| {
            let same = |p: &Path| b2(p).ok().as_ref() == c.files.get(&*p.to_string_lossy());
            c.made.get(&app_name) == Some(&key) && same(&app) && same(&conf)
        };
        if !right(self) {
            let next = with(&folder, ".nuevo");
            gone(&next);
            for d in [&next, &folder] {
                fs::create_dir_all(d).map_err(|e| fail(d, e))?;
            }
            for f in fs::read_dir(&folder).into_iter().flatten().flatten() {
                if f.path() != app && f.path() != conf && f.path().is_file() {
                    copies::replace(&f.path(), &next.join(f.file_name()))?;
                }
            }
            let file = next.join(app.file_name().ok_or("EFI")?);
            copies::replace(Path::new(LIMINE), &file)?;
            menu::put(&next.join("limine.conf"), &new)?;
            run("limine", &["enroll-config", &file.to_string_lossy(), &b2(&next.join("limine.conf"))?])?;
            self.sign(&file)?;
            settle()?;
            swap(&next, &folder)?;
            settle()?;
            gone(&next);
            self.made.insert(app_name.clone(), key);
        }
        fresh.insert(app_name, b2(&app)?);
        fresh.insert(conf.to_string_lossy().into_owned(), b2(&conf)?);
        Ok(main.into_iter().chain([conf]).collect())
    }

    /// Only adds and replaces: the entry that the menu chooses has to exist before being chosen.
    fn systemd_entries(&mut self, fresh: &mut BTreeMap<String, String>) -> Res<Vec<String>> {
        let stub = b2(Path::new(STUB))?;
        let chosen = chosen_entry();
        let folder = self.dir.join("entries");
        let mut all: Vec<(String, String)> = vec![];
        for f in fs::read_dir(&folder).map_err(|e| fail(&folder, e))?.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if let Some(id) = name.strip_suffix(".conf") {
                all.push((id.to_owned(), text(&f.path())?));
            }
        }
        // The usual ones first, and the newest copies before the others, in case they do not all fit.
        all.sort_by_key(|(id, _)| (id.starts_with("liminal-copia-"), std::cmp::Reverse(id.clone())));
        let mut kept = vec![];
        for (id, entry) in all {
            let get =
                |k: &str| entry.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(' ')).unwrap_or_default().trim().to_owned();
            let (linux, initrd, options) = (get("linux"), get("initrd"), get("options"));
            if linux.is_empty() {
                // The shell of UEFI, that looks for Windows in other disks: signed, it would start anything.
                continue;
            }
            let options = quiet_console(&options);
            let image = Path::new(IMAGES).join(format!("{id}.efi"));
            let made = self.image(&image, [&linux, &initrd], &options, &stub, fresh);
            if let Err(e) = made {
                let needed = chosen == id || id == "liminal" || id == "liminal-anterior";
                // For a good part of an update there is no kernel, and another one is chosen.
                let missing = chosen != id && !Path::new("/boot").join(linux.trim_start_matches('/')).is_file();
                if needed && !missing {
                    return Err(e);
                }
                eprintln!("{e}");
                continue;
            }
            // The note tells the installer whose this partition is.
            let (title, sort) = (get("title"), get("sort-key"));
            let shown = format!("title {title}\nsort-key {sort}\nefi /EFI/liminal/{id}.efi\n# {options}\n");
            let file = Path::new(ENTRIES).join(format!("{id}.conf"));
            if !fs::read_to_string(&file).is_ok_and(|old| old == shown) {
                menu::put(&file, &shown)?;
            }
            kept.push(id);
        }
        Ok(kept)
    }

    /// Kernel, image and options in a single signed file.
    fn image(&mut self, to: &Path, from: [&str; 2], options: &str, stub: &str, fresh: &mut BTreeMap<String, String>) -> Res {
        let from = from.map(|p| Path::new("/boot").join(p.trim_start_matches('/')));
        let mut parts = BTreeMap::new();
        let key = [self.trusted(&from[0], &mut parts)?, self.trusted(&from[1], &mut parts)?];
        let key = mark(&format!("{key:?}{options}{stub}"));
        fresh.extend(parts);
        let name = to.to_string_lossy().into_owned();
        if self.made.get(&name) == Some(&key)
            && let Some(old) = self.files.get(&name).filter(|h| b2(to).ok().as_ref() == Some(h))
        {
            fresh.insert(name, old.clone());
            return Ok(());
        }
        let need = size(&from) + SPARE;
        if copies::free(Path::new("/boot")) < need && !self.make_room(to, need) {
            return Err(no_room());
        }
        let hash = self.assemble(to, &from, options)?;
        self.made.insert(name.clone(), key);
        fresh.insert(name, hash);
        Ok(())
    }

    fn assemble(&self, to: &Path, from: &[PathBuf], options: &str) -> Res<String> {
        let read = |p: &Path| fs::read(p).map_err(|e| fail(p, e));
        let (kernel, mut initrd) = (read(&from[0])?, vec![]);
        for f in &from[1..] {
            // One after another, each one where a number can begin.
            initrd.resize(initrd.len().next_multiple_of(4), 0);
            initrd.extend(read(f)?);
        }
        let release = fs::read("/etc/os-release").unwrap_or_default();
        let uname = uname(&kernel).unwrap_or_default();
        let sections: [(&str, &[u8]); 5] = [
            (".osrel", &release),
            (".uname", uname.as_bytes()),
            (".cmdline", options.as_bytes()),
            (".initrd", &initrd),
            (".linux", &kernel),
        ];
        let whole = join(read(Path::new(STUB))?, &sections)?;
        let dir = to.parent().unwrap_or(to);
        fs::create_dir_all(dir).map_err(|e| fail(dir, e))?;
        let next = with(to, ".nuevo");
        let done = fs::write(&next, whole).map_err(|e| fail(&next, e)).and_then(|()| self.sign(&next));
        let done = done.and_then(|()| run("sync", &["-f", &next.to_string_lossy()])).and_then(|_| b2(&next));
        let done = done.and_then(|h| fs::rename(&next, to).map(|()| h).map_err(|e| fail(to, e)));
        done.inspect_err(|_| gone(&next))
    }

    /// The oldest copies of the system stay out of the menu. They can still be used from the window.
    fn make_room(&self, except: &Path, need: u64) -> bool {
        let files = fs::read_dir(IMAGES).into_iter().flatten().flatten().map(|f| f.path());
        let is = |p: &PathBuf| p != except && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("liminal-copia-"));
        let mut old: Vec<PathBuf> = files.filter(is).collect();
        old.sort();
        // Never the one that starts by itself, which is the newest.
        let chosen = Path::new(IMAGES).join(format!("{}.efi", chosen_entry()));
        for p in old.iter().filter(|p| **p != chosen) {
            if copies::free(Path::new("/boot")) >= need {
                break;
            }
            if let Some(id) = p.file_stem() {
                gone(&Path::new(ENTRIES).join(format!("{}.conf", id.to_string_lossy())));
            }
            gone(p);
        }
        copies::free(Path::new("/boot")) >= need
    }

    fn systemd(&mut self, fresh: &mut BTreeMap<String, String>) -> Res<Vec<PathBuf>> {
        let ids = self.systemd_entries(fresh)?;
        // `bootctl update`, that runs when the computer starts, prefers this one.
        let own = self.system.join(SYSTEMD);
        let signed = with(&own, ".signed");
        self.signed_copy(&own, &signed)?;
        for to in [SYSTEMD_OWN, FALLBACK].map(Path::new).iter().filter(|p| p.is_file() || **p == self.app()) {
            // In a shared partition the other one can be of another system.
            let ours = *to == Path::new(SYSTEMD_OWN) || fs::read(to).is_ok_and(|b| has(&b, b"systemd-boot"));
            if ours && b2(to).ok() != Some(b2(&signed)?) {
                copies::replace(&signed, to)?;
            }
            if ours {
                fresh.insert(to.to_string_lossy().into_owned(), b2(to)?);
            }
        }
        for f in fs::read_dir(ENTRIES).into_iter().flatten().flatten().map(|f| f.path()) {
            let id = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if !ids.contains(&id) && (id.starts_with("liminal") || id == "windows") {
                gone(&f);
            }
        }
        for f in fs::read_dir(IMAGES).into_iter().flatten().flatten().map(|f| f.path()) {
            let id = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let leftover = f.extension().is_some_and(|e| e == "nuevo");
            if leftover || id.starts_with("liminal") && f.extension().is_some_and(|e| e == "efi") && !ids.contains(&id) {
                self.made.remove(&*f.to_string_lossy());
                gone(&f);
            }
        }
        Ok(vec![Path::new(IMAGES).join(format!("{}.efi", chosen_entry()))])
    }

    /// A signed file next to one that a package brings.
    fn signed_copy(&mut self, from: &Path, to: &Path) -> Res {
        let (name, key) = (to.to_string_lossy().into_owned(), b2(from)?);
        if self.made.get(&name) == Some(&key) && to.is_file() {
            return Ok(());
        }
        let next = with(to, ".nuevo");
        fs::copy(from, &next).map_err(|e| fail(&next, e))?;
        self.sign(&next).and_then(|()| fs::rename(&next, to).map_err(|e| fail(to, e))).inspect_err(|_| gone(&next))?;
        self.made.insert(name, key);
        Ok(())
    }

    /// The program that writes the firmware of the board when restarting is another one that the firmware has to accept.
    fn firmware_updates(&mut self) -> Res {
        let own = self.system.join(FWUPD);
        if !own.is_file() {
            return Ok(());
        }
        self.signed_copy(&own, &with(&own, ".signed"))?;
        self.save()?;
        let conf = self.system.join(FWUPD_CONFIG.trim_start_matches('/'));
        let old = text(&conf)?;
        match without_shim(&old) {
            new if new != old => write(&conf, new),
            _ => Ok(()),
        }
    }

    /// The path of a kernel as GRUB sees it.
    fn seen_by_grub(&self, path: &str) -> PathBuf {
        let top = if copies::separate_boot() { Path::new("/boot") } else { self.disk.as_ref().map_or(Path::new("/"), Disk::top) };
        top.join(path.trim_start_matches('/'))
    }

    /// Where the signed kernels go, as GRUB sees it. Out of the system, that is replaced whole when going back to a copy.
    fn grub_images(&self) -> &'static str {
        match (copies::separate_boot(), &self.disk) {
            (true, _) => "/liminal/firmado",
            (false, Some(_)) => "/@liminal/arranque",
            (false, None) => "/boot/liminal/firmado",
        }
    }

    /// Its name says what it has: the menu in use goes on finding the ones it knows while the new one is made.
    fn grub_image(
        &mut self,
        linux: &str,
        initrd: &[String],
        options: &str,
        stub: &str,
        fresh: &mut BTreeMap<String, String>,
    ) -> Res<String> {
        let from: Vec<PathBuf> =
            [linux].into_iter().chain(initrd.iter().map(String::as_str)).map(|p| self.seen_by_grub(p)).collect();
        let (mut parts, mut key) = (BTreeMap::new(), vec![]);
        for f in &from {
            key.push(self.trusted(f, &mut parts)?);
        }
        let options = quiet_console(options);
        let key = mark(&format!("{key:?}{options}{stub}"));
        let seen = format!("{}/{}.efi", self.grub_images(), &key[..32]);
        let file = self.seen_by_grub(&seen);
        let signature = with(&file, ".sig");
        let names = [&file, &signature].map(|p| p.to_string_lossy().into_owned());
        let same = |p: &String| self.files.get(p).is_some_and(|h| b2(Path::new(p)).ok().as_ref() == Some(h));
        if fresh.contains_key(&names[0]) {
            return Ok(seen);
        }
        if !names.iter().all(same) {
            let at = self.seen_by_grub("/");
            if copies::free(&at) < size(&from) + SPARE {
                return Err(no_room());
            }
            self.assemble(&file, &from, &options)?;
            let next = with(&file, ".sig.nuevo");
            self.gpg(&["--digest-algo", "SHA256", "--output", &next.to_string_lossy(), "--detach-sign", &names[0]])?;
            fs::rename(&next, &signature).map_err(|e| fail(&signature, e))?;
        }
        fresh.extend(parts);
        for n in names {
            let hash = b2(Path::new(&n))?;
            fresh.insert(n, hash);
        }
        Ok(seen)
    }

    fn gpg(&self, args: &[&str]) -> Res<String> {
        let home = self.dir.join("gnupg").to_string_lossy().into_owned();
        run(
            "gpg",
            &[&["--homedir", &home, "--batch", "--yes", "--no-tty", "--pinentry-mode", "loopback", "--passphrase", ""], args]
                .concat(),
        )
    }

    fn grub(&mut self, fresh: &mut BTreeMap<String, String>) -> Res<Vec<PathBuf>> {
        let folder = if copies::separate_boot() { PathBuf::from("/boot/grub") } else { self.system.join("boot/grub") };
        let more = fs::read_to_string(folder.join("liminal-copias.cfg")).unwrap_or_default();
        let menu = grub_joined(&text(&folder.join("grub.cfg"))?, &more);
        let stub = b2(Path::new(STUB))?;
        let mut problem = None;
        let mut image = |linux: &str, initrd: &[String], options: &str| {
            let made = self.grub_image(linux, initrd, options, &stub, fresh);
            made.inspect_err(|e| {
                eprintln!("{e}");
                problem.get_or_insert_with(|| e.clone());
            })
            .ok()
        };
        let (menu, made) = grub_sealed(&menu, &mut image);
        let rescue = more.lines().any(|l| l.starts_with("set default="));
        let main = made.iter().find(|(header, _)| !rescue || header.contains(RESCUE)).map(|(_, path)| self.seen_by_grub(path));
        let Some(main) = main else { return Err(problem.unwrap_or_else(|| "grub.cfg".into())) };
        run("sync", &["-f", &self.seen_by_grub("/").to_string_lossy()])?;
        self.grub_loader(&menu, &folder, fresh)?;
        // Only now nobody names the others.
        let images = self.seen_by_grub(self.grub_images());
        for f in fs::read_dir(images).into_iter().flatten().flatten().map(|f| f.path()) {
            if !fresh.contains_key(&*f.to_string_lossy()) {
                gone(&f);
            }
        }
        // It stays behind after signing, and would keep busy the disk of whoever does this from a USB.
        let _ = run("gpgconf", &["--homedir", &self.dir.join("gnupg").to_string_lossy(), "--kill", "all"]);
        Ok(vec![with(&main, ".sig"), main])
    }

    fn grub_loader(&mut self, menu: &str, folder: &Path, fresh: &mut BTreeMap<String, String>) -> Res {
        let (app, name) = (self.app(), self.word("app").to_owned());
        let mut key = menu.to_owned();
        for f in ["kernel.img", "normal.mod", "moddep.lst"] {
            key += &b2(&Path::new(GRUB_FILES).join(f))?;
        }
        let themes = folder.join("themes/liminal");
        let mut look: Vec<PathBuf> =
            fs::read_dir(&themes).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.is_file()).collect();
        look.sort();
        for f in &look {
            key += &b2(f)?;
        }
        let key = mark(&key);
        let right =
            self.made.get(&name) == Some(&key) && self.files.get(&name).is_some_and(|h| b2(&app).ok().as_ref() == Some(h));
        if !right {
            let work = self.dir.join("grub");
            gone(&work);
            menu::put(&work.join("grub.cfg"), menu)?;
            let out = work.join("grubx64.efi").to_string_lossy().into_owned();
            let public = self.dir.join("grub.pub").to_string_lossy().into_owned();
            let fixed =
                ["-O", "x86_64-efi", "-d", GRUB_FILES, "--disable-shim-lock", "--compress=xz", "--themes=", "--fonts=unicode"];
            let mut args: Vec<String> = fixed.map(str::to_owned).to_vec();
            let language = menu.lines().find_map(|l| l.trim().strip_prefix("set lang=")).unwrap_or_default();
            let there = Path::new("/usr/share/locale").join(language).join("LC_MESSAGES/grub.mo").is_file();
            args.push(format!("--locales={}", if there { language } else { "" }));
            args.extend([format!("--pubkey={public}"), format!("--modules={GRUB_FIRST}"), "-o".into(), out.clone()]);
            args.push(format!("boot/grub/grub.cfg={}", work.join("grub.cfg").display()));
            for f in &look {
                let base = f.file_name().unwrap_or_default().to_string_lossy();
                args.push(format!("boot/grub/themes/liminal/{base}={}", f.display()));
            }
            run("grub-mkstandalone", &args.iter().map(String::as_str).collect::<Vec<_>>())?;
            self.sign(Path::new(&out))?;
            copies::replace(Path::new(&out), &app)?;
            run("sync", &["-f", &app.to_string_lossy()])?;
            gone(&work);
            self.made.insert(name.clone(), key);
        }
        // An update of GRUB would write its own over ours, which is the one that starts in a shared partition.
        let hook = self.system.join(HOOKS).join(GRUB_HOOK);
        if let Ok(old) = text(&hook) {
            let new = with_order(&old, &format!("/usr/bin/{LIMINAL}"));
            if new != old {
                write(&hook, new)?;
            }
        }
        fresh.insert(name, b2(&app)?);
        Ok(())
    }
}

/// How `menu` calls the entry that starts by itself after a cut.
const RESCUE: &str = "liminal-rescate";

fn size(files: &[PathBuf]) -> u64 {
    files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum()
}

fn no_room() -> String {
    format!("/boot: {}", say("no queda sitio para el núcleo firmado", "there is no room for the signed kernel"))
}

/// The loader of systemd adds the serial ports that it finds, and with them the password of the disk is asked for in a text
/// console. Not if some console is already chosen.
fn quiet_console(options: &str) -> String {
    let console = if options.contains("console=") { "" } else { " console=tty0" };
    format!("{}{console}", options.trim())
}

/// What a hook calls to sign everything again.
const LIMINAL: &str = "liminal root-secure seal";
/// What GRUB needs before being able to read its own modules.
const GRUB_FIRST: &str = "part_gpt part_msdos fat ext2 btrfs xfs f2fs memdisk tar pgp gcry_rsa gcry_sha256 gcry_sha512";

fn tool(program: &str, dir: &Path, args: &[&str]) -> Res<String> {
    let at = |f: &str| dir.join(f).display().to_string();
    let conf = format!(
        "---\nlandlock: true\nkeydir: {}\nguid: {}\nfiles_db: {}\nbundles_db: {}\n",
        at("keys"),
        at("GUID"),
        at("files.json"),
        at("bundles.json")
    );
    // Not the usual place: the hooks of sbctl would sign kernels alone.
    write(Path::new(CONFIG), conf)?;
    run(program, &[&["--config", CONFIG], args].concat())
}

/// The entry that systemd-boot starts by itself.
fn chosen_entry() -> String {
    let all = fs::read_to_string("/boot/loader/loader.conf").unwrap_or_default();
    let name = all.lines().find_map(|l| l.strip_prefix("default ")).unwrap_or("liminal.conf").trim();
    name.strip_suffix(".conf").unwrap_or(name).to_owned()
}

fn has(all: &[u8], part: &[u8]) -> bool {
    !part.is_empty() && all.windows(part.len()).any(|w| w == part)
}

/// Swaps two folders of the EFI partition at once.
fn swap(a: &Path, b: &Path) -> Res {
    let name = |p: &Path| CString::new(p.as_os_str().as_encoded_bytes()).map_err(|e| fail(p, e));
    let (from, to) = (name(a)?, name(b)?);
    // SAFETY: both paths are valid strings while the call lasts.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_EXCHANGE) };
    if r == 0 { Ok(()) } else { Err(fail(b, io::Error::last_os_error())) }
}

/// The options of Limine that name a file.
const LIMINE_FILES: [&str; 6] = ["path", "kernel_path", "module_path", "dtb_path", "wallpaper", "term_font"];

fn limine_file(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    if !LIMINE_FILES.contains(&key.trim()) {
        return None;
    }
    let path = value.trim().strip_prefix("boot():")?;
    Some((&line[..line.len() - value.trim_start().len()], path.split('#').next().unwrap_or(path)))
}

/// The menu with the hash of each file. One that cannot be trusted gets one that nothing has.
fn limine_sealed(source: &str, hash: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let line = |l: &str| match limine_file(l) {
        Some((start, path)) => format!("{start}boot():{path}#{}\n", hash(path).unwrap_or_else(|| "0".repeat(128))),
        None => format!("{l}\n"),
    };
    source.lines().map(line).collect()
}

/// The files of the entry that starts by itself, which is always the first one.
fn limine_main(source: &str) -> Vec<String> {
    let entry = source.lines().skip_while(|l| !l.starts_with('/')).skip(1).take_while(|l| !l.starts_with('/'));
    entry.filter_map(limine_file).map(|(_, p)| p.to_owned()).collect()
}

/// The list of copies, inside the menu that asks for it.
fn grub_joined(menu: &str, more: &str) -> String {
    let mut out = String::new();
    let mut lines = menu.lines();
    while let Some(l) = lines.next() {
        if l.trim_start().starts_with("if ") && l.contains("/liminal-copias.cfg") {
            lines.by_ref().find(|l| l.trim() == "fi");
            out += more;
        } else {
            out += l;
        }
        out.push('\n');
    }
    out
}

/// From a kernel, its images and its options, the signed file as GRUB sees it.
type Joiner<'a> = &'a mut dyn FnMut(&str, &[String], &str) -> Option<String>;

/// Nobody can change the menu while it is shown, nor open its console: with it, signatures would stop being looked at.
/// Each kernel becomes the signed file that `image` answers, and an entry without it does not go in the menu, nor those of other
/// systems, whose programs GRUB would not accept. Also returns the entries with their file.
fn grub_sealed(menu: &str, image: Joiner) -> (String, Vec<(String, String)>) {
    /// Something between braces, that is dropped whole if it is an entry that starts nothing.
    #[derive(Default)]
    struct Block {
        header: String,
        text: String,
        linux: Option<(String, String)>,
        initrd: Vec<String>,
        foreign: bool,
        entries: usize,
    }
    let (mut stack, mut made) = (vec![Block::default()], vec![]);
    for l in menu.lines() {
        let start = l.trim_start();
        let depth = stack.len();
        let Some(top) = stack.last_mut() else { break };
        if depth > 1 && l.trim() == "}" {
            let Some(b) = stack.pop() else { break };
            let mut whole = format!("{}\n{}", b.header, b.text);
            let mut good = !b.foreign;
            let entry = b.header.trim_start().starts_with("menuentry ");
            if let Some((linux, options)) = b.linux.filter(|_| entry) {
                match image(&linux, &b.initrd, &options) {
                    Some(path) => {
                        whole += &format!("    chainloader {path}\n");
                        made.push((b.header.clone(), path));
                    }
                    None => good = false,
                }
            }
            good &= entry || b.entries > 0 || !b.header.trim_start().starts_with("submenu ");
            if let Some(parent) = stack.last_mut().filter(|_| good) {
                parent.text += &format!("{whole}{l}\n");
                parent.entries += 1;
            }
            continue;
        }
        if l.trim_end().ends_with('{') {
            let opens = ["menuentry ", "submenu "].iter().any(|w| start.starts_with(w)) && !l.contains("--unrestricted");
            let header =
                if opens { format!("{} --unrestricted {{", l.trim_end().trim_end_matches('{').trim_end()) } else { l.to_owned() };
            stack.push(Block { header, ..Block::default() });
            continue;
        }
        let (word, rest) = start.split_once(char::is_whitespace).unwrap_or((start, ""));
        match word {
            "linux" if depth > 1 => {
                let (path, options) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
                top.linux = Some((path.to_owned(), options.split_whitespace().collect::<Vec<_>>().join(" ")));
            }
            "initrd" if depth > 1 => top.initrd = rest.split_whitespace().map(str::to_owned).collect(),
            _ => {
                top.foreign |= depth > 1 && word == "chainloader";
                // The theme goes inside the signed file.
                match (l.find("($root)"), l.find("/grub/themes/")) {
                    (Some(a), Some(b)) if a < b => top.text += &format!("{}(memdisk)/boot{}\n", &l[..a], &l[b..]),
                    _ => top.text += &format!("{l}\n"),
                }
            }
        }
    }
    let body: String =
        stack.into_iter().map(|b| if b.header.is_empty() { b.text } else { format!("{}\n{}", b.header, b.text) }).collect();
    // A user that does not exist: no password is good.
    (format!("set superusers=\"liminal\"\nexport superusers\n{body}"), made)
}

/// The same hook with another order.
fn with_order(hook: &str, order: &str) -> String {
    hook.lines().map(|l| if l.starts_with("Exec = ") { format!("Exec = {order}\n") } else { format!("{l}\n") }).collect()
}

/// Tells fwupd that here there is no shim to start its program with.
fn without_shim(conf: &str) -> String {
    const KEY: &str = "DisableShimForSecureBoot=true";
    if conf.lines().any(|l| l.trim().starts_with("DisableShimForSecureBoot=")) {
        return conf.to_owned();
    }
    match conf.find("[uefi_capsule]\n") {
        Some(i) => {
            let at = i + "[uefi_capsule]\n".len();
            format!("{}{KEY}\n{}", &conf[..at], &conf[at..])
        }
        None => format!("{}\n\n[uefi_capsule]\n{KEY}\n", conf.trim_end()),
    }
}

/// The version that a kernel says it is.
fn uname(kernel: &[u8]) -> Option<String> {
    let word = |at: usize| Some(usize::from(u16::from_le_bytes(kernel.get(at..at + 2)?.try_into().ok()?)));
    let at = word(0x20e).filter(|n| *n > 0)? + 0x200;
    let text: Vec<u8> = kernel.get(at..)?.iter().take(128).take_while(|b| **b > b' ').copied().collect();
    String::from_utf8(text).ok()
}

/// Adds sections to a Windows executable, which is what the programs of the firmware are.
fn join(mut stub: Vec<u8>, sections: &[(&str, &[u8])]) -> Res<Vec<u8>> {
    let odd = || "el programa de arranque de systemd tiene un formato que no se conoce".to_owned();
    let get = |b: &[u8], at: usize| b.get(at..at + 4).and_then(|s| s.try_into().ok()).map(u32::from_le_bytes).ok_or_else(odd);
    let pe = get(&stub, 0x3c)? as usize;
    if stub.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err(odd());
    }
    let short = |b: &[u8], at: usize| get(b, at).map(|n| n & 0xffff);
    let count = short(&stub, pe + 6)? as usize;
    let optional = pe + 24;
    let table = optional + short(&stub, pe + 20)? as usize;
    let (align, file_align) = (get(&stub, optional + 32)?, get(&stub, optional + 36)?);
    let headers = get(&stub, optional + 60)? as usize;
    if !align.is_power_of_two() || !file_align.is_power_of_two() || table + (count + sections.len()) * 40 > headers {
        return Err(odd());
    }
    let mut next = 0;
    for i in 0..count {
        let at = table + i * 40;
        next = next.max(get(&stub, at + 12)?.checked_add(get(&stub, at + 8)?.max(get(&stub, at + 16)?)).ok_or_else(odd)?);
    }
    let up = |n: u32, to: u32| n.checked_next_multiple_of(to).ok_or_else(odd);
    let mut added = 0;
    for (i, (name, data)) in sections.iter().enumerate() {
        let size = u32::try_from(data.len()).map_err(|_| odd())?;
        let start = up(u32::try_from(stub.len()).map_err(|_| odd())?, file_align)?;
        let raw = up(size, file_align)?;
        next = up(next, align)?;
        let mut head = [0; 40];
        head[..name.len()].copy_from_slice(name.as_bytes());
        // The kernel is run where it is; the rest is only read.
        let kind: u32 = if *name == ".linux" { 0x6000_0020 } else { 0x4000_0040 };
        for (at, n) in [(8, size), (12, next), (16, raw), (20, start), (36, kind)] {
            head[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        let at = table + (count + i) * 40;
        stub[at..at + 40].copy_from_slice(&head);
        stub.resize(start as usize, 0);
        stub.extend_from_slice(data);
        stub.resize((start + raw) as usize, 0);
        next = next.checked_add(size).ok_or_else(odd)?;
        added += raw;
    }
    let total = u16::try_from(count + sections.len()).map_err(|_| odd())?;
    stub[pe + 6..pe + 8].copy_from_slice(&total.to_le_bytes());
    let data = get(&stub, optional + 8)?.wrapping_add(added);
    for (at, n) in [(8, data), (56, up(next, align)?), (64, 0)] {
        stub[optional + at..optional + at + 4].copy_from_slice(&n.to_le_bytes());
    }
    Ok(stub)
}

fn turn() -> Res<fs::File> {
    let lock = root::private_lock(Path::new(LOCK)).map_err(|e| fail(Path::new(LOCK), e))?;
    lock.lock().map_err(|e| fail(Path::new(LOCK), e))?;
    Ok(lock)
}

/// Whether the firmware has our keys. It goes on in setup mode if it took some of them and not the last one, which is the one
/// that closes it.
fn enrolled(dir: &Path) -> bool {
    if firmware() == "setup" {
        return false;
    }
    let pem = fs::read_to_string(dir.join("keys/db/db.pem")).unwrap_or_default();
    let body: String = pem.lines().filter(|l| !l.starts_with('-')).collect();
    let key = BASE64_STANDARD.decode(body).unwrap_or_default();
    !key.is_empty() && variable(DATABASE).is_some_and(|all| has(&all, &key))
}

/// Tells the interface how things are.
fn publish(problem: Option<&str>) {
    let chain = Chain::open().ok().flatten();
    let changed = read_json(Path::new(CHANGED)).and_then(|v| Some(v.as_object()?.keys().cloned().collect::<Vec<_>>()));
    let v = json!({
        "loader": found().map(|f| f.0).or_else(|| ["limine", "systemd-boot", "grub"].into_iter().find(|l| chain.as_ref().is_some_and(|c| c.word("loader") == *l))),
        "quirks": quirks(),
        "active": chain.is_some(),
        "enrolled": chain.as_ref().is_some_and(|c| enrolled(&c.dir)),
        "problem": problem,
        "changed": changed.unwrap_or_default(),
    });
    if let Err(e) = write(Path::new(SHOWN), v.to_string()) {
        eprintln!("{e}");
    }
}

/// After any change of the menus, the kernels or the boot loaders. Nothing happens where nothing is signed.
pub fn seal() -> Res {
    if !active() {
        return Ok(());
    }
    let _turn = turn()?;
    let Some(mut c) = Chain::open()? else { return Ok(()) };
    let done = c.seal();
    publish(done.as_ref().err().map(String::as_str));
    done.map_err(|e| format!("{}: {e}", say("arranque seguro", "secure boot")))
}

/// Before the menu of systemd-boot chooses one of them.
pub fn seal_entries() -> Res {
    if !active() {
        return Ok(());
    }
    let _turn = turn()?;
    let Some(mut c) = Chain::open()? else { return Ok(()) };
    let mut fresh = BTreeMap::new();
    c.systemd_entries(&mut fresh)?;
    c.files.extend(fresh);
    c.save()
}

/// What mkinitcpio has just made is no longer what someone may have left there, nor a kernel that is the one of the system.
fn vouch(made: &[String]) -> Res {
    // From a USB nobody has looked yet, and doing it later would take what has just been made for something foreign.
    if let Some(mut c) = Chain::open()? {
        c.look()?;
    }
    let Some(Value::Object(mut all)) = read_json(Path::new(CHANGED)) else { return Ok(()) };
    if all.is_empty() {
        return Ok(());
    }
    let modules = fs::read_dir("/usr/lib/modules").into_iter().flatten().flatten().map(|d| d.path().join("vmlinuz"));
    let ours: HashSet<String> = modules.filter(|k| k.is_file()).filter_map(|k| b2(&k).ok()).collect();
    all.retain(|path, _| !made.contains(path) && !b2(Path::new(path)).is_ok_and(|now| ours.contains(&now)));
    write(Path::new(CHANGED), Value::from(all).to_string())
}

/// Whether the computer would start, for whoever is going to say that a change has ended.
pub fn check() -> Res {
    let Some(c) = Chain::open()? else { return Ok(()) };
    let done = c.verify();
    publish(done.as_ref().err().map(String::as_str));
    done
}

/// Each time the computer starts.
pub fn start() {
    let looked = || -> Res {
        if active() {
            let _turn = turn()?;
            if let Some(mut c) = Chain::open()? {
                c.look()?;
            }
        }
        check()
    };
    if let Err(e) = looked() {
        eprintln!("{e}");
    }
    if !active() {
        publish(None);
    }
}

/// What a copy of the system needs before taking the place of the one there is, which has all this newer.
pub fn carry(from: &Path, to: &Path) -> Res {
    let (old, new) = (from.join(FOLDER), to.join(FOLDER));
    gone(&new);
    if old.join("info.json").is_file() {
        fs::create_dir_all(new.parent().unwrap_or(to)).map_err(|e| fail(&new, e))?;
        run("cp", &["-a", "-T", &old.to_string_lossy(), &new.to_string_lossy()])?;
    }
    Ok(())
}

/// Creates the keys and signs what there is. The computer starts the same with Secure Boot off.
fn prepare() -> Res {
    if firmware() == "none" {
        return Err("unsupported".into());
    }
    if copies::elsewhere().is_some() {
        return Err("elsewhere".into());
    }
    if root::busy() || root::pending().is_some() {
        return Err("busy".into());
    }
    let dir = Path::new("/").join(FOLDER);
    if dir.join("info.json").is_file() {
        return again();
    }
    let (loader, app, conf) = found().ok_or("loader")?;
    if !Path::new("/usr/bin/sbctl").is_file() {
        return Err("sbctl".into());
    }
    if !kernel::whole() {
        return Err("kernel".into());
    }
    let _ = fs::create_dir_all(&dir);
    fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).map_err(|e| fail(&dir, e))?;
    if !dir.join("keys/db/db.pem").is_file() {
        gone(&dir.join("keys"));
        tool("/usr/bin/sbctl", &dir, &["create-keys"])?;
    }
    match loader {
        "limine" => copies::replace(Path::new(&conf), &dir.join("limine.conf"))?,
        "systemd-boot" => {
            for f in fs::read_dir(&conf).map_err(|e| fail(Path::new(&conf), e))?.flatten() {
                copies::replace(&f.path(), &dir.join("entries").join(f.file_name()))?;
            }
        }
        _ => grub_key(&dir)?,
    }
    let hook = fs::read_to_string(Path::new("/").join(HOOKS).join(GRUB_HOOK)).unwrap_or_default();
    let info = json!({ "loader": loader, "app": app, "conf": conf, "hook": hook });
    gone(&dir.join("notes.json"));
    menu::put(&dir.join("info.json"), &info.to_string())?;
    seal().inspect_err(|_| {
        // Nothing has been replaced by halves, but what there was goes on being what is used.
        if let Err(e) = undo() {
            eprintln!("{e}");
        }
    })?;
    if loader == "limine" && app == FALLBACK {
        // Nobody reads it any more.
        gone(Path::new(&conf));
    }
    run("sync", &["-f", "/"]).map(drop)
}

/// The key with which GRUB checks what it reads. It does not know how to use those of the firmware.
fn grub_key(dir: &Path) -> Res {
    let home = dir.join("gnupg");
    if dir.join("grub.pub").is_file() {
        return Ok(());
    }
    gone(&home);
    fs::create_dir_all(&home).map_err(|e| fail(&home, e))?;
    fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).map_err(|e| fail(&home, e))?;
    let at = home.to_string_lossy().into_owned();
    let gpg = |args: &[&str]| run("gpg", &[&["--homedir", &at, "--batch", "--no-tty"], args].concat());
    gpg(&[
        "--pinentry-mode",
        "loopback",
        "--passphrase",
        "",
        "--quick-generate-key",
        "Liminal OS boot",
        "rsa3072",
        "sign",
        "never",
    ])?;
    let done = gpg(&["--output", &dir.join("grub.pub").to_string_lossy(), "--export"]);
    let _ = run("gpgconf", &["--homedir", &at, "--kill", "all"]);
    done.map(drop)
}

/// Signs again, also what has changed while the computer was off: it is made again from the system.
fn again() -> Res {
    if let Some(mut c) = Chain::open()? {
        c.look()?;
    }
    let changed = read_json(Path::new(CHANGED)).unwrap_or_default();
    let usual = |p: &String| Path::new(p).parent() == Some(Path::new("/boot"));
    if changed.as_object().is_some_and(|all| all.keys().any(usual)) || !kernel::whole() {
        kernel::remake()?;
    }
    seal()?;
    // What goes on as someone left it is still told, and is still not signed.
    if let Some(Value::Object(mut all)) = read_json(Path::new(CHANGED)) {
        all.retain(|path, hash| b2(Path::new(path)).is_ok_and(|now| *hash == now));
        write(Path::new(CHANGED), Value::from(all).to_string())?;
        publish(None);
    }
    Ok(())
}

/// Gives the firmware the keys of this computer and those of Microsoft, without which some graphics cards show nothing.
fn enroll() -> Res {
    check()?;
    let Some(c) = Chain::open()? else { return Err("prepare".into()) };
    if enrolled(&c.dir) {
        return Ok(());
    }
    if firmware() != "setup" {
        return Err("setup".into());
    }
    let keys = ["enroll-keys", "--ignore-immutable", "--microsoft"];
    // Those that the manufacturer of the board brings are also good, if it says which.
    let builtin = ["dbDefault", "KEKDefault"].iter().all(|v| variable(&format!("{v}-{GLOBAL}")).is_some());
    let done = if builtin { c.sbctl(&[&keys[..], &["--firmware-builtin=db,KEK"]].concat()) } else { Err(String::new()) };
    done.or_else(|e| {
        if !e.is_empty() {
            eprintln!("{e}");
        }
        c.sbctl(&keys)
    })?;
    let right = enrolled(&c.dir);
    publish(None);
    if right { Ok(()) } else { Err("firmware".into()) }
}

/// Leaves the menus as they were. The keys are kept: the firmware may still have them.
fn undo() -> Res {
    let dir = Path::new("/").join(FOLDER);
    let info = read_json(&dir.join("info.json")).ok_or("info.json")?;
    let get = |k: &str| info[k].as_str().unwrap_or_default();
    let app = Path::new(get("app"));
    match get("loader") {
        "limine" => {
            let (folder, conf) = (app.parent().ok_or("EFI")?, Path::new(get("conf")));
            let next = with(folder, ".nuevo");
            gone(&next);
            for f in fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|f| f.path().is_file() && f.file_name() != "limine.conf")
            {
                copies::replace(&f.path(), &next.join(f.file_name()))?;
            }
            copies::replace(Path::new(LIMINE), &next.join(app.file_name().ok_or("EFI")?))?;
            // The menu next to its program is read before any other.
            let to = if conf.parent() == Some(folder) { next.join("limine.conf") } else { conf.to_owned() };
            copies::replace(&dir.join("limine.conf"), &to)?;
            settle()?;
            swap(&next, folder)?;
            settle()?;
            gone(&next);
        }
        "systemd-boot" => {
            for f in fs::read_dir(dir.join("entries")).into_iter().flatten().flatten() {
                copies::replace(&f.path(), &Path::new(ENTRIES).join(f.file_name()))?;
            }
            let own = Path::new("/").join(SYSTEMD);
            for to in [SYSTEMD_OWN, FALLBACK].map(Path::new) {
                if to.is_file() && b2(to).ok() == b2(&with(&own, ".signed")).ok() {
                    copies::replace(&own, to)?;
                }
            }
            settle()?;
            // The next version would not be used while it is there.
            gone(&with(&own, ".signed"));
            for f in fs::read_dir(IMAGES).into_iter().flatten().flatten().map(|f| f.path()) {
                let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if name.starts_with("liminal") && (name.ends_with(".efi") || name.ends_with(".nuevo")) {
                    gone(&f);
                }
            }
        }
        _ => {
            let hook = get("hook");
            let images = Chain::open()?.map(|c| (c.seen_by_grub(c.grub_images()), c));
            write(&Path::new("/").join(HOOKS).join(GRUB_HOOK), hook)?;
            let order = hook.lines().find_map(|l| l.strip_prefix("Exec = ")).unwrap_or_default();
            let words: Vec<&str> = order.split_whitespace().collect();
            let own = words
                .iter()
                .position(|w| *w == "--efi-directory")
                .and_then(|i| words.get(i + 1))
                .ok_or("91-liminal-grub.hook")?;
            run("grub-install", &words[1..])?;
            let made = Path::new(own).join("EFI/liminal/grubx64.efi");
            if made != app {
                copies::replace(&made, app)?;
            }
            settle()?;
            if let Some((dir, _disk)) = images {
                gone(&dir);
            }
        }
    }
    gone(&with(&Path::new("/").join(FWUPD), ".signed"));
    for f in ["info.json", "notes.json", "limine.conf", "entries", "sbctl"] {
        gone(&dir.join(f));
    }
    publish(None);
    run("sync", &["-f", "/"]).and_then(|_| settle())
}

fn off() -> Res {
    if !active() {
        return Ok(());
    }
    // Without its signatures, the computer would not start.
    if firmware() == "on" {
        return Err("on".into());
    }
    if copies::elsewhere().is_some() {
        return Err("elsewhere".into());
    }
    let _turn = turn()?;
    undo()
}

/// `root-secure`: called by `liminal-admin`, by the hooks of pacman and by mkinitcpio.
pub fn command(what: &str, made: &[String]) -> Res<i32> {
    if !root::is_root() {
        return Err("hacen falta permisos de administrador".into());
    }
    if !Path::new(VARS).is_dir() {
        return if what == "seal" { Ok(0) } else { Err("unsupported".into()) };
    }
    fs::create_dir_all("/run/liminal").map_err(|e| fail(Path::new("/run/liminal"), e))?;
    kernel::private_mounts()?;
    if what == "seal" {
        // From a copy of the system, the files of `/usr` are not the ones that will start. Whoever has entered from a USB to
        // repair this one does need it signed.
        if !active() || copies::elsewhere().is_some() {
            return Ok(0);
        }
        if let Some(c) = Chain::open()? {
            c.mounted()?;
        }
        vouch(made)?;
        // Whoever is changing the menus calls it at the end.
        let lock = copies::try_turn()?;
        return if lock.is_some() { seal().map(|()| 0) } else { Ok(0) };
    }
    let _turn = copies::turn()?;
    match what {
        "prepare" => prepare(),
        "enroll" => enroll(),
        "off" => off(),
        // For whoever repairs a system from outside, where the change that was cut is still noted and does not matter.
        "again" => match Chain::open()? {
            Some(c) => c.mounted().and_then(|()| again()),
            None => Ok(()),
        },
        _ => Err(format!("orden desconocida: {what}")),
    }
    .map(|()| 0)
}

/// Whether turning the computer off now would leave it without starting, and why.
pub fn problem() -> Option<String> {
    let v = read_json(Path::new(SHOWN))?;
    // With the firmware not looking at signatures, Limine and GRUB still look at theirs.
    v["problem"].as_str().filter(|_| v["active"] == true).map(str::to_owned)
}

/// Time enough to type the password and to sign everything.
pub const LIMIT: Duration = Duration::from_secs(900);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_of_limine() {
        let source = "timeout: 2\nwallpaper: boot():/liminal/fondo.png\n\n/Liminal OS\n    protocol: linux\n    path: boot():/vmlinuz-linux\n    module_path: boot():/initramfs-linux.img#old\n    cmdline: root=x path: boot():/y\n\n/Windows\n    protocol: efi\n    path: guid(1):/EFI/a.efi\n";
        let mut hash = |p: &str| (p != "/vmlinuz-linux").then(|| format!("<{p}>"));
        let new = limine_sealed(source, &mut hash);
        assert!(new.contains("wallpaper: boot():/liminal/fondo.png#</liminal/fondo.png>\n"), "{new}");
        assert!(new.contains(&format!("    path: boot():/vmlinuz-linux#{}\n", "0".repeat(128))));
        assert!(new.contains("    module_path: boot():/initramfs-linux.img#</initramfs-linux.img>\n"));
        assert!(new.contains("    cmdline: root=x path: boot():/y\n") && new.contains("path: guid(1):/EFI/a.efi\n"));
        assert_eq!(limine_main(source), ["/vmlinuz-linux", "/initramfs-linux.img"]);
    }

    #[test]
    fn the_menu_of_grub() {
        let menu = "loadfont ($root)/grub/themes/liminal/a.pf2\nset theme=($root)/@/boot/grub/themes/liminal/theme.txt\nfunction f {\n  true\n}\nmenuentry 'Liminal OS' --class x $menuentry_id_option 'y' {\n\tinsmod fat\n\tlinux\t/vmlinuz-linux root=x  rw\n\tinitrd\t/amd-ucode.img /initramfs-linux.img\n}\nsubmenu \"Mas\" {\n menuentry \"b\" {\n  linux /b/vmlinuz-linux rw\n }\n}\nmenuentry \"Windows\" {\n  chainloader /EFI/x.efi\n}\nif [ -f ${config_directory}/liminal-copias.cfg ]; then\n  source ${config_directory}/liminal-copias.cfg\nfi\n# fin\n";
        let more = "menuentry \"r\" --id liminal-rescate {\n    linux /r/vmlinuz-linux x\n    initrd /r/i.img\n}\nset default=liminal-rescate\n";
        let whole = grub_joined(menu, more);
        assert!(!whole.contains("source") && whole.contains("set default=liminal-rescate\n\n# fin\n"), "{whole}");
        let mut asked = vec![];
        let mut image = |l: &str, i: &[String], o: &str| {
            asked.push(format!("{l} {i:?} {o}"));
            (!l.starts_with("/b/")).then(|| format!("/s{l}.efi"))
        };
        let (new, made) = grub_sealed(&whole, &mut image);
        assert_eq!(asked[0], "/vmlinuz-linux [\"/amd-ucode.img\", \"/initramfs-linux.img\"] root=x rw");
        assert!(new.starts_with("set superusers=\"liminal\"\n"));
        assert!(new.contains(
            "loadfont (memdisk)/boot/grub/themes/liminal/a.pf2\nset theme=(memdisk)/boot/grub/themes/liminal/theme.txt\n"
        ));
        assert!(new.contains("function f {\n  true\n}\n"));
        let entry = "menuentry 'Liminal OS' --class x $menuentry_id_option 'y' --unrestricted {\n\tinsmod fat\n    chainloader /s/vmlinuz-linux.efi\n}\n";
        assert!(new.contains(entry), "{new}");
        assert!(!new.contains("submenu") && !new.contains("Windows") && !new.contains("initrd"), "{new}");
        assert_eq!((made.len(), made[1].1.as_str(), made[1].0.contains(RESCUE)), (2, "/s/r/vmlinuz-linux.efi", true));
        assert_eq!((quiet_console(" a b "), quiet_console("console=ttyS0")), ("a b console=tty0".into(), "console=ttyS0".into()));
    }

    #[test]
    fn settings_of_fwupd() {
        let new = without_shim("[fwupd]\n# x\n");
        assert_eq!(new, "[fwupd]\n# x\n\n[uefi_capsule]\nDisableShimForSecureBoot=true\n");
        assert_eq!(without_shim(&new), new);
        assert_eq!(without_shim("[uefi_capsule]\nA=1\n"), "[uefi_capsule]\nDisableShimForSecureBoot=true\nA=1\n");
        assert_eq!(with_order("[Action]\nExec = a b\n", "c"), "[Action]\nExec = c\n");
    }

    #[test]
    fn a_kernel_inside_another_program() {
        // Header of 1 KiB with a section, and room for more.
        let mut stub = vec![0u8; 1024];
        let mut put = |at: usize, b: &[u8]| stub[at..at + b.len()].copy_from_slice(b);
        put(0x3c, &64u32.to_le_bytes());
        put(64, b"PE\0\0");
        put(70, &1u16.to_le_bytes());
        put(84, &240u16.to_le_bytes());
        put(88 + 32, &4096u32.to_le_bytes());
        put(88 + 36, &512u32.to_le_bytes());
        put(88 + 60, &1024u32.to_le_bytes());
        put(88 + 240 + 8, &10u32.to_le_bytes());
        put(88 + 240 + 12, &4096u32.to_le_bytes());
        let out = join(stub.clone(), &[(".cmdline", b"root=x"), (".linux", &[7; 600])]).unwrap();
        let get = |at: usize| u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
        let second = 88 + 240 + 40;
        assert_eq!((out[70], &out[second..second + 8]), (3, &b".cmdline"[..]));
        assert_eq!([8, 12, 16, 20].map(|o| get(second + o)), [6, 8192, 512, 1024]);
        assert_eq!([8, 12, 16, 20].map(|o| get(second + 40 + o)), [600, 12288, 1024, 1536]);
        assert_eq!((&out[1024..1030], out[1536], get(88 + 56), out.len()), (&b"root=x"[..], 7, 16384, 2560));
        let many = vec![(".x", &b"1"[..]); 30];
        assert!(join(stub, &many).is_err() && join(vec![0; 80], &[]).is_err() && join(vec![], &[]).is_err());
    }

    #[test]
    fn searching() {
        assert!(has(b"abcdef", b"cde") && !has(b"abc", b"x") && !has(b"abc", b"") && !has(b"a", b"ab"));
        assert_eq!(uname(&[0; 10]), None);
    }
}
