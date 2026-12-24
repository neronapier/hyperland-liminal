//! The kernel from before the last change, which starts by itself while there is no other that is known to work.
//!
//! For a good part of an update there is no kernel in `/boot`: its package takes the old one away before bringing the new one,
//! and making its image takes a while. A hook of pacman calls `begin` before that, whoever has called pacman, and another one
//! calls `end` when it is all in place. In between, the boot menu starts what was kept: the kernel and its image, in
//! `/boot/liminal/anterior`, and its modules (with those of NVIDIA), as other names of the same files, in `STORE`.
//! It stays in the menu until someone has got to their desktop with the new one.
//!
//! With Btrfs, updating from the window already leaves a whole copy of the system in its place. This is for all the rest.
use super::{
    STATE,
    copies::{self, Disk, KERNEL, run},
    menu, pacman, root, secure,
};
use crate::{cli::Args, hibernation, util::*};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    time::Duration,
};

/// Where the modules are: in the same disk as the originals, and out of the reach of pacman.
const STORE: &str = "/usr/lib/liminal/anterior";
const MODULES: &str = "/usr/lib/modules";
/// Inside `/boot`.
pub const SLOT: &str = "liminal/anterior";
/// In its entry of the menu, to know that it is the one that has started even if both have the same version.
pub const MARK: &str = "liminal.previous";
/// How much bigger than the previous one the new one may be.
const GROWTH: u64 = 32 << 20;
/// Names of the packages that pacman is changing, after the number of its process.
const CHANGING: &str = "/run/liminal/packages";

#[derive(Clone, Debug, PartialEq)]
pub struct Previous {
    pub version: String,
    pub options: String,
    /// The change has not ended: this one starts by itself.
    pub changing: bool,
    /// The start of the computer in which it ended. The new one is only good if it works in a later one.
    boot: String,
}

impl Previous {
    fn read(v: &Value) -> Option<Self> {
        let get = |k: &str| v[k].as_str().map(str::to_owned);
        Some(Previous {
            version: get("version").filter(|v| !v.is_empty() && !v.contains('/') && !v.starts_with('.'))?,
            options: get("options")?,
            changing: v["changing"] != false,
            boot: get("boot").unwrap_or_default(),
        })
    }

    #[cfg(test)]
    pub fn for_tests(options: &str) -> Self {
        Previous { version: "7".into(), options: options.into(), changing: true, boot: String::new() }
    }

    fn save(&self) -> Res {
        let v = json!({ "version": self.version, "options": self.options, "changing": self.changing, "boot": self.boot });
        menu::put(&Path::new(STORE).join("info.json"), &v.to_string())
    }
}

fn slot() -> PathBuf {
    Path::new("/boot").join(SLOT)
}

fn noted() -> Option<Previous> {
    Previous::read(&serde_json::from_slice(&fs::read(Path::new(STORE).join("info.json")).ok()?).ok()?)
}

/// The one that is kept, if it is whole.
pub fn previous() -> Option<Previous> {
    noted().filter(|_| copies::complete(&slot()))
}

fn text(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_default().trim().to_owned()
}

fn boot_id() -> String {
    text("/proc/sys/kernel/random/boot_id")
}

/// Whether what has started is the kernel that was kept.
fn on_previous() -> bool {
    text("/proc/cmdline").split_whitespace().any(|o| o == MARK)
}

/// The boot menus are the ones of this computer, and what is running is its usual system: not the USB, nor a folder that someone
/// has entered to repair it from outside, nor a copy of the system.
pub fn here() -> bool {
    ours()
}

fn ours() -> bool {
    let id = |p: &str| fs::metadata(p).map(|m| (m.dev(), m.ino())).ok();
    let inside = id("/proc/1/root/").is_some_and(|r| Some(r) != id("/"));
    let live = text("/proc/cmdline").split_whitespace().any(|o| o.starts_with("archiso"));
    !inside && !live && menu::any() && copies::elsewhere().is_none()
}

/// A copy of the system is already going to start if this is cut.
fn covered() -> bool {
    let Some(id) = root::pending().and_then(|p| p["copy"].as_str().map(str::to_owned)).filter(|c| !c.is_empty()) else {
        return false;
    };
    let all = Disk::open().map(|d| d.list()).unwrap_or_default();
    all.iter().any(|c| c.id == id && (!copies::separate_boot() || !c.boot.is_empty()))
}

fn current() -> [PathBuf; 2] {
    KERNEL.map(|f| Path::new("/boot").join(f))
}

fn bytes(files: &[PathBuf]) -> u64 {
    files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum()
}

/// Another kernel that someone has installed next to the usual one, such as `linux-lts`. It goes in the menu, and never starts by
/// itself.
pub struct Extra {
    pub package: String,
    pub version: String,
}

/// Those that a system has, whether they can start or not.
pub fn extras(root: &Path) -> Vec<Extra> {
    let modules = fs::read_dir(root.join("usr/lib/modules")).into_iter().flatten().flatten();
    let mut all: Vec<Extra> = modules
        .filter_map(|f| {
            let version = f.file_name().into_string().ok()?;
            let package = fs::read_to_string(f.path().join("pkgbase")).ok()?.trim().to_owned();
            let other = package != "linux" && pacman::valid(&package) && hibernation::installed(root, &version);
            other.then_some(Extra { package, version })
        })
        .collect();
    all.sort_by(|a, b| a.package.cmp(&b.package));
    all
}

/// Whether what is in `/boot` is this kernel, complete, and not the one of another version, as after going back to a copy.
pub fn starts(root: &Path, boot: &Path, e: &Extra) -> bool {
    let size = |p: PathBuf| fs::metadata(p).map(|m| m.len()).ok();
    let own = size(root.join("usr/lib/modules").join(&e.version).join("vmlinuz"));
    own.is_some()
        && own == size(boot.join(format!("vmlinuz-{}", e.package)))
        && size(boot.join(format!("initramfs-{}.img", e.package))).is_some_and(|s| s > 1 << 20)
}

/// The package of the kernel that is running.
pub fn running() -> Option<String> {
    let folder = Path::new(MODULES).join(text("/proc/sys/kernel/osrelease"));
    Some(text(&folder.join("pkgbase").to_string_lossy())).filter(|p| !p.is_empty())
}

/// After going back to a copy, `/boot` can have the other kernels of the system that there was.
pub fn mend_extras() -> bool {
    let root = Path::new("/");
    let broken: Vec<Extra> = extras(root).into_iter().filter(|e| !starts(root, Path::new("/boot"), e)).collect();
    if broken.is_empty() || !ours() || lacking(1).is_some() || Path::new("/var/lib/pacman/db.lck").exists() {
        return false;
    }
    for e in broken {
        // As if its package had just been installed.
        let file = format!("usr/lib/modules/{}/vmlinuz\n", e.version);
        let script = "/usr/share/libalpm/scripts/mkinitcpio";
        if let Err(error) = feed(Duration::from_secs(600), script, &["install"], file.as_bytes()) {
            eprintln!("{}: {error}", e.package);
        }
    }
    true
}

/// What has to be freed in `/boot` to change the kernel without being left without one, or None if there is enough. `more`: how
/// many other kernels are going to be added.
pub fn lacking(more: u64) -> Option<u64> {
    let times = secure::times();
    // Joined and signed, the new one is written before the old one goes.
    let kept = bytes(&current()) * ((u64::from(previous().is_none()) + more) * times + (times - 1));
    // Those of the copies of the system leave when their place is needed.
    let copies = if copies::place().is_ok() { root::size(&Path::new("/boot").join(copies::KERNELS)) } else { 0 };
    let free = copies::free(Path::new("/boot")) + copies;
    (kept + GROWTH).checked_sub(free).filter(|n| *n > 0)
}

fn show_menu() -> Res {
    if copies::place().is_ok() {
        return Disk::open()?.menu_now();
    }
    menu::write_all(&[], None, Path::new("/boot/grub"), Path::new("/"))?;
    settle_disks()
}

/// The boot loader does not read the journal: it only sees what has been completely written.
fn settle_disks() -> Res {
    run("sync", &["-f", MODULES])?;
    run("sync", &["-f", "/boot"]).map(drop)
}

/// Before the kernel, its image or its modules change. If it fails, nothing must be changed.
pub fn begin() -> Res {
    if !ours() || covered() {
        return Ok(());
    }
    prove()?;
    let files = current();
    // What was being written when it was cut. Nobody else is making an image now.
    let _ = fs::remove_file(files[1].with_extension("img.tmp"));
    let kept = match previous() {
        // The one in `/boot` has not proven that it works yet, and this one has.
        Some(p) => Previous { changing: true, ..p },
        None => {
            // Without a good one there is nothing to keep.
            if !whole() {
                return Ok(());
            }
            keep(&files).inspect_err(|_| drop(clear()))?
        }
    };
    note_change()?;
    kept.save()?;
    settle_disks()?;
    show_menu()
}

fn keep(files: &[PathBuf]) -> Res<Previous> {
    clear()?;
    if let Some(n) = lacking(0) {
        let mib = n.div_ceil(1 << 20);
        return Err(if menu::spanish() {
            format!(
                "No hay sitio en /boot para conservar el núcleo actual mientras se cambia: libera {mib} MiB. No se ha cambiado nada."
            )
        } else {
            format!("There is no room in /boot to keep the current kernel while it changes: free {mib} MiB. Nothing has changed.")
        });
    }
    let size = bytes(files) * secure::times();
    if copies::free(Path::new("/boot")) < size + GROWTH && copies::place().is_ok() {
        Disk::open()?.room_in_boot(size);
    }
    let version = copies::modules(Path::new("/")).ok_or("no se encuentran los módulos del núcleo")?;
    // What only serves to build others is not needed to start.
    link(&Path::new(MODULES).join(&version), &Path::new(STORE).join("modules"), false, &["build", "source", "vmlinuz"])
        .map_err(|e| format!("{STORE}: {e}"))?;
    for (from, name) in files.iter().zip(KERNEL) {
        copies::replace(from, &slot().join(name))?;
    }
    write(&slot().join("ok"), "")?;
    let options = menu::previous_options(&text("/proc/cmdline"));
    Ok(Previous { version, options, changing: true, boot: String::new() })
}

/// If the computer is turned off halfway, Programs offers to finish it. It already knows when it is the one that is working.
fn note_change() -> Res {
    if root::pending().is_some() {
        return Ok(());
    }
    // SAFETY: it has no conditions.
    let parent = unsafe { libc::getppid() }.to_string();
    let list = text(CHANGING);
    let mut lines = list.lines();
    let mut names: Vec<&str> = if lines.next() == Some(&parent) { lines.collect() } else { vec![] };
    if names.is_empty() {
        names.push("linux");
    }
    let deps = pacman::ask(Path::new(pacman::SYSTEM), &["-Qdq"]).unwrap_or_default();
    let deps: HashSet<&str> = deps.lines().collect();
    let deps: Vec<&&str> = names.iter().filter(|n| deps.contains(**n)).collect();
    let v = json!({ "kind": "update", "packages": names, "deps": deps, "copy": "", "update": true, "hand": true });
    menu::put(&Path::new(STATE).join("pending.json"), &v.to_string())
}

/// The kernel and the image of `/boot` are complete, and of the modules that there are.
pub fn whole() -> bool {
    let [kernel, image] = current();
    let Some(version) = copies::modules(Path::new("/")) else { return false };
    let inside = || run("lsinitcpio", &[&image.to_string_lossy()]);
    copies::matches(&kernel, Path::new("/")) && inside().is_ok_and(|l| l.contains(&format!("usr/lib/modules/{version}/")))
}

/// When everything is in its place again. If it is not, the previous one goes on starting by itself.
pub fn end() -> Res {
    if !ours() {
        return Ok(());
    }
    if let Some(p) = previous() {
        if !whole() {
            return Err(if menu::spanish() {
                "El núcleo de /boot no está completo: el equipo arrancará con el anterior.".into()
            } else {
                "The kernel in /boot is not complete: the computer will start with the previous one.".into()
            });
        }
        settle_disks()?;
        Previous { changing: false, boot: boot_id(), ..p }.save()?;
        show_menu()?;
    } else if menu::any() {
        // Another kernel may have come or gone.
        show_menu()?;
    }
    // Only a convenience until the restart: the new kernel is already in its place. Not for whoever uses pacman by hand, who may
    // want to put the old one back at once and would find those files in the way.
    if root::pending().is_some_and(|p| p["hand"] != true)
        && let Err(e) = keep_running()
    {
        eprintln!("{e}");
    }
    if root::pending().is_some_and(|p| p["hand"] == true) {
        let _ = fs::remove_file(Path::new(STATE).join("pending.json"));
    }
    Ok(())
}

/// In the folder of modules of a kernel that has no package any more.
pub const LENT: &str = ".liminal";

/// Pacman has taken away the modules of the kernel that is running, and until the restart no USB drive, printer or network adapter
/// that is plugged in would work. They come back from what was kept, or from the copy of the system.
fn keep_running() -> Res {
    let running = text("/proc/sys/kernel/osrelease");
    let to = Path::new(MODULES).join(&running);
    if running.is_empty() || to.join("modules.dep").exists() {
        return Ok(());
    }
    let error = |e: io::Error| fail(&to, e);
    let kept = Path::new(STORE).join("modules");
    if noted().is_some_and(|p| p.version == running) && kept.is_dir() {
        write(&to.join(LENT), "")?;
        return link(&kept, &to, false, &[]).map_err(error);
    }
    let copy = root::pending().and_then(|p| p["copy"].as_str().map(str::to_owned)).filter(|c| copies::valid(c));
    let Some(from) = copy.and_then(|c| Some(Disk::open().ok()?.root(&c).join("usr/lib/modules").join(&running))) else {
        return Ok(());
    };
    if !from.is_dir() {
        return Ok(());
    }
    write(&to.join(LENT), "")?;
    run("cp", &["-a", "--reflink=auto", "-T", &from.to_string_lossy(), &to.to_string_lossy()])?;
    // It is the one that tells the kernels that can start.
    fs::remove_file(to.join("vmlinuz")).map_err(error)
}

/// Those that were lent to a kernel that is no longer running.
pub fn sweep_lent() {
    let running = text("/proc/sys/kernel/osrelease");
    for f in fs::read_dir(MODULES).into_iter().flatten().flatten() {
        let version = f.file_name().to_string_lossy().into_owned();
        if f.path().join(LENT).is_file() && version != running && !hibernation::installed(Path::new("/"), &version) {
            let _ = fs::remove_dir_all(f.path());
        }
    }
}

/// What pacman has to write over if it brings again a kernel whose modules were lent: they belong to no package.
pub fn lent() -> Vec<String> {
    lent_in(Path::new("/"), noted().map(|p| p.version).as_deref())
}

fn lent_in(root: &Path, kept: Option<&str>) -> Vec<String> {
    let folders = fs::read_dir(root.join("usr/lib/modules")).into_iter().flatten().flatten();
    let ours = folders.filter_map(|f| {
        let version = f.file_name().into_string().ok()?;
        (f.path().join(LENT).is_file() || kept == Some(&version)).then_some(version)
    });
    ours.filter(|v| !hibernation::installed(root, v)).map(|v| format!("usr/lib/modules/{v}/*")).collect()
}

/// Someone has got to their desktop. Where there is none, it is enough with a session.
fn in_use() -> bool {
    let graphical = fs::canonicalize("/etc/systemd/system/default.target")
        .or_else(|_| fs::canonicalize("/usr/lib/systemd/system/default.target"))
        .is_ok_and(|t| t.ends_with("graphical.target"));
    let sessions = fs::read_dir("/run/systemd/sessions").into_iter().flatten().flatten();
    sessions.filter_map(|f| fs::read_to_string(f.path()).ok()).any(|s| used(&s, graphical))
}

fn used(session: &str, graphical: bool) -> bool {
    let is = |k: &str, all: &[&str]| session.lines().any(|l| l.strip_prefix(k).is_some_and(|v| all.contains(&v)));
    is("CLASS=", &["user"]) && (!graphical || is("TYPE=", &["wayland", "x11"]))
}

/// Removes the previous one if the new one has already worked.
fn prove() -> Res {
    let Some(p) = noted() else {
        return if Path::new(STORE).exists() || slot().exists() { clear() } else { Ok(()) };
    };
    if p.boot == boot_id() || on_previous() || !hibernation::same_kernel() || !in_use() {
        return Ok(());
    }
    let _ = fs::remove_file(Path::new(STORE).join("info.json"));
    show_menu()?;
    clear()?;
    let left = Path::new(MODULES).join(&p.version);
    // Put there by `modules`. If a package had brought it again, it would be its own.
    if left.is_dir() && p.version != text("/proc/sys/kernel/osrelease") && !hibernation::installed(Path::new("/"), &p.version) {
        fs::remove_dir_all(&left).map_err(|e| fail(&left, e))?;
    }
    Ok(())
}

/// Only what is kept; the menu must not name it any more.
fn clear() -> Res {
    // Without its note first, so that half of it is never used.
    let _ = fs::remove_file(Path::new(STORE).join("info.json"));
    let _ = fs::remove_file(slot().join("ok"));
    for dir in [slot(), STORE.into()] {
        match fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(fail(&dir, e)),
            _ => {}
        }
    }
    Ok(())
}

/// The kernel of a copy of the system has taken the place of the one in `/boot`: this one no longer has a system.
pub fn forget_slot() {
    let _ = fs::remove_dir_all(slot());
}

/// Gives another name to the files of a folder in another one. `over`: also to those that are there but are others.
fn link(from: &Path, to: &Path, over: bool, except: &[&str]) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for f in fs::read_dir(from)? {
        let f = f?;
        let (old, new) = (f.path(), to.join(f.file_name()));
        if except.iter().any(|e| f.file_name() == *e) {
            continue;
        }
        if f.file_type()?.is_dir() {
            link(&old, &new, over, &[])?;
            continue;
        }
        let inode = |p: &Path| fs::symlink_metadata(p).map(|m| m.ino()).ok();
        match inode(&new) {
            None => fs::hard_link(&old, &new)?,
            Some(i) if over && Some(i) != inode(&old) => {
                let mut name = f.file_name().as_bytes().to_vec();
                name.extend(b".liminal");
                let tmp = to.join(std::ffi::OsStr::from_bytes(&name));
                let _ = fs::remove_file(&tmp);
                fs::hard_link(&old, &tmp)?;
                fs::rename(&tmp, &new)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// First thing when the previous one starts: pacman has taken its modules away, or was doing it.
fn modules() -> Res {
    let running = text("/proc/sys/kernel/osrelease");
    let Some(p) = noted().filter(|p| on_previous() && p.version == running) else { return Ok(()) };
    let to = Path::new(MODULES).join(&running);
    link(&Path::new(STORE).join("modules"), &to, p.changing, &[]).map_err(|e| fail(&to, e))?;
    if !hibernation::installed(Path::new("/"), &running) {
        write(&to.join(LENT), "")?;
    }
    // Its generator has already tried, without modules, and the startup would wait a minute and a half for it.
    if Path::new("/run/systemd/generator/dev-zram0.swap").exists() {
        run("modprobe", &["zram"])?;
    }
    // The rest of the driver of NVIDIA has to be of the same version. If it is not, the desktop would not start, and with the
    // card as the firmware leaves it, or with the other one of the computer, it does.
    if let Some(module) = driver(&running).filter(|v| !whole_driver(v)) {
        eprintln!("NVIDIA {module}: el resto del controlador es de otra versión y no se carga");
        let names = ["nvidia", "nvidia_drm", "nvidia_modeset", "nvidia_uvm"];
        let all: String = names.iter().map(|n| format!("blacklist {n}\ninstall {n} /usr/bin/false\n")).collect();
        write(Path::new("/run/modprobe.d/liminal-nvidia.conf"), all)?;
    }
    Ok(())
}

fn whole_driver(version: &str) -> bool {
    Path::new("/usr/lib").join(format!("libnvidia-glcore.so.{version}")).exists()
}

/// The 580 series is built in each computer, and one day it will not be possible with a new kernel. Its package keeps nouveau
/// away, so without this the computer would be left with the picture that the firmware gives, and nothing else.
fn graphics() -> Res {
    let ready = driver(&text("/proc/sys/kernel/osrelease")).is_some_and(|v| whole_driver(&v));
    let loaded = if ready { run("modprobe", &["nvidia_drm"]) } else { Err("no está hecho para este núcleo".into()) };
    let Err(e) = loaded else { return Ok(()) };
    eprintln!("NVIDIA 580: {e}. Se usa nouveau");
    let _ = run("modprobe", &["-r", "nvidia_drm", "nvidia_modeset", "nvidia"]);
    // With the same name it hides the one of the package. For udev, when it looks at the card.
    write(Path::new("/run/modprobe.d/nvidia-580xx.conf"), "blacklist nvidia\nblacklist nvidia_drm\n")?;
    run("modprobe", &["nouveau"]).map(drop)
}

fn driver(version: &str) -> Option<String> {
    run("modinfo", &["-k", version, "-F", "version", "nvidia"]).ok().filter(|v| !v.is_empty())
}

/// The kernels of `/boot` and their images again, from what the system has.
pub fn remake() -> Res {
    let modules = Path::new(MODULES);
    let mut all: Vec<(String, String)> = extras(Path::new("/")).into_iter().map(|e| (e.package, e.version)).collect();
    all.extend(copies::modules(Path::new("/")).map(|v| ("linux".to_owned(), v)));
    for (package, version) in all {
        copies::replace(&modules.join(version).join("vmlinuz"), &Path::new("/boot").join(format!("vmlinuz-{package}")))?;
    }
    run("mkinitcpio", &["-P"]).map(drop)
}

/// The disk of the copies is mounted to look at it, and nobody else has to see it.
pub fn private_mounts() -> Res {
    // SAFETY: there is only one thread, and nothing depends on the mounts of the others.
    if unsafe { libc::unshare(libc::CLONE_NEWNS) } == 0 {
        run("mount", &["--make-rslave", "/"])?;
    }
    Ok(())
}

/// Reads the names that pacman gives to its hooks.
fn packages() -> Res {
    // SAFETY: it has no conditions.
    let parent = unsafe { libc::getppid() };
    let names: Vec<String> = stdin_text()?.lines().filter(|n| pacman::valid(n)).map(str::to_owned).collect();
    write(Path::new(CHANGING), format!("{parent}\n{}\n", names.join("\n")))
}

/// `root-kernel`: called by the hooks of pacman and by the services of the system.
pub fn command(a: &Args) -> Res<i32> {
    if !root::is_root() {
        return Err("hacen falta permisos de administrador".into());
    }
    let what = a.rest[0].as_str();
    if ["begin", "end", "prove", "menu", "loader"].contains(&what) {
        private_mounts()?;
    }
    // From the window, it already has it.
    let _turn = if ["begin", "end", "prove"].contains(&what) && !root::busy() { Some(copies::turn()?) } else { None };
    match (what, &a.rest[1..]) {
        ("packages", []) => packages(),
        ("begin", []) => begin(),
        ("end", []) => end(),
        ("modules", []) => modules(),
        ("graphics", []) => graphics(),
        // Not while something is changing.
        ("prove", []) if Path::new("/var/lib/pacman/db.lck").exists() || !ours() => Ok(()),
        ("prove", []) => prove(),
        ("menu", []) => menu::remake_grub(Path::new("/boot/grub/grub.cfg")).and_then(|()| secure::seal()),
        // The one of the package is not signed.
        ("loader", [_, _]) if secure::active() => secure::seal(),
        ("loader", [from, to]) => {
            copies::replace(Path::new(from), Path::new(to)).and_then(|()| run("sync", &["-f", to]).map(drop))
        }
        _ => Err(format!("orden desconocida: {what}")),
    }
    .map(|()| 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes() {
        let v = json!({ "version": "7.3.9-arch1-1", "options": "root=x", "changing": false, "boot": "a" });
        let p = Previous::read(&v).unwrap();
        assert!(!p.changing && p.version == "7.3.9-arch1-1");
        // In doubt, it is the good one.
        assert!(Previous::read(&json!({ "version": "7", "options": "" })).unwrap().changing);
        for bad in ["", "..", "a/b"] {
            assert_eq!(Previous::read(&json!({ "version": bad, "options": "" })), None);
        }
    }

    #[test]
    fn other_kernels() {
        let root = std::env::temp_dir().join(format!("liminal-extra-{}", std::process::id()));
        let boot = root.join("boot");
        for (package, version) in [("linux", "7.3.9-arch1-1"), ("linux-lts", "6.18.67-1-lts"), ("linux-zen", "7.3.9-zen1-1")] {
            let modules = root.join("usr/lib/modules").join(version);
            write(&modules.join("pkgbase"), format!("{package}\n")).unwrap();
            write(&modules.join("vmlinuz"), "k").unwrap();
            // The last one is what a removed package has left.
            if package != "linux-zen" {
                let files = root.join(format!("var/lib/pacman/local/{package}-1-1/files"));
                write(&files, format!("%FILES%\nusr/lib/modules/{version}/vmlinuz\n")).unwrap();
            }
        }
        let all = extras(&root);
        assert_eq!(all.iter().map(|e| e.package.as_str()).collect::<Vec<_>>(), ["linux-lts"]);
        assert!(!starts(&root, &boot, &all[0]));
        write(&boot.join("vmlinuz-linux-lts"), "k").unwrap();
        write(&boot.join("initramfs-linux-lts.img"), vec![0; (1 << 20) + 1]).unwrap();
        assert!(starts(&root, &boot, &all[0]));
        write(&boot.join("vmlinuz-linux-lts"), "another").unwrap();
        assert!(!starts(&root, &boot, &all[0]));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn lent_folders() {
        let root = std::env::temp_dir().join(format!("liminal-lent-{}", std::process::id()));
        let folder = |v: &str, f: &str| write(&root.join("usr/lib/modules").join(v).join(f), "linux").unwrap();
        for v in ["7.1", "7.2", "7.3", "7.4"] {
            folder(v, "pkgbase");
        }
        folder("7.1", LENT);
        folder("7.3", LENT);
        // This one came back with its package.
        write(&root.join("var/lib/pacman/local/linux-7.3-1/files"), "%FILES%\nusr/lib/modules/7.3/vmlinuz\n").unwrap();
        assert_eq!(lent_in(&root, None), ["usr/lib/modules/7.1/*"]);
        let mut both = lent_in(&root, Some("7.4"));
        both.sort();
        assert_eq!(both, ["usr/lib/modules/7.1/*", "usr/lib/modules/7.4/*"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sessions() {
        let desktop = "UID=1000\nCLASS=user\nTYPE=wayland\n";
        assert!(used(desktop, true) && used("CLASS=user\nTYPE=tty\n", false));
        assert!(!used("CLASS=greeter\nTYPE=wayland\n", true) && !used("CLASS=user\nTYPE=tty\n", true));
    }

    #[test]
    fn modules_come_back() {
        let dir = std::env::temp_dir().join(format!("liminal-kernel-{}", std::process::id()));
        let (own, kept) = (dir.join("own"), dir.join("kept"));
        for (f, t) in [("kernel/a.ko", "a"), ("extramodules/nvidia.ko", "1"), ("build/x", ""), ("vmlinuz", "k")] {
            write(&own.join(f), t).unwrap();
        }
        link(&own, &kept, false, &["build", "source", "vmlinuz"]).unwrap();
        assert!(!kept.join("build").exists() && !kept.join("vmlinuz").exists());
        // Pacman removes one and brings another version of the other.
        fs::remove_dir_all(own.join("kernel")).unwrap();
        write(&own.join("extramodules/nvidia.ko"), "2").unwrap();
        link(&kept, &own, false, &[]).unwrap();
        let read = |f: &str| fs::read_to_string(own.join(f)).unwrap();
        assert_eq!((read("kernel/a.ko"), read("extramodules/nvidia.ko")), ("a".into(), "2".into()));
        link(&kept, &own, true, &[]).unwrap();
        assert_eq!((read("extramodules/nvidia.ko"), read("vmlinuz")), ("1".into(), "k".into()));
        fs::remove_dir_all(&dir).unwrap();
    }
}
