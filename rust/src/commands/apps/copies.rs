//! Copies of the system to go back to: a btrfs snapshot of `@`, and the kernel that goes with it when it is in another partition.
//!
//! Everything is in `/@liminal/<id>/` of the disk, outside of the system itself: `root` (the snapshot) and `info.json`.
//! `@home`, `@log` and `@pkg` are other subvolumes, so neither making a copy nor going back to one touches them.
use super::{RUN, STATE, kernel, menu, secure};
use crate::{hibernation, util::*};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ffi::CString,
    fs,
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const FOLDER: &str = "@liminal";
/// The kernels of the copies, inside `/boot`.
pub const KERNELS: &str = "liminal/copias";
pub const KERNEL: [&str; 2] = ["vmlinuz-linux", "initramfs-linux.img"];
/// How many are kept: those of updates apart, so that installing a few programs does not remove them.
const KEEP: [usize; 2] = [3, 3];
/// Left free in `/boot`: a new kernel is written before the old one is removed.
const SPARE: u64 = 96 << 20;

pub fn run(program: &str, args: &[&str]) -> Res<String> {
    let mut c = Command::new(program);
    c.args(args).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let done = run_for(Duration::from_secs(600), &mut c)?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned());
    }
    Err(format!("{program}: {}", String::from_utf8_lossy(&done.stderr).trim()))
}

pub struct Place {
    pub device: String,
    /// The subvolume in use, `/@` unless the computer has started from a copy.
    pub subvolume: String,
}

/// A line of mountinfo: the folder of the disk that is mounted, the type and the device.
fn mounted(table: &str, at: &str) -> Option<(String, String, String)> {
    // The last one is the one that is seen.
    table.lines().rev().find_map(|l| {
        let (left, right) = l.split_once(" - ")?;
        let mut left = left.split(' ').skip(3);
        let root = left.next()?;
        if left.next()? != at {
            return None;
        }
        let mut right = right.split(' ');
        Some((root.to_owned(), right.next()?.to_owned(), right.next()?.to_owned()))
    })
}

pub fn mount_of(at: &str) -> Option<(String, String, String)> {
    mounted(&fs::read_to_string("/proc/self/mountinfo").ok()?, at)
}

/// Where the copies go, or why there can't be any: the name of the file system, or `layout`.
pub fn place() -> Result<Place, String> {
    let (root, kind, device) = mount_of("/").ok_or("?")?;
    if kind != "btrfs" {
        return Err(kind);
    }
    if root != "/@" && !root.starts_with(&format!("/{FOLDER}/")) {
        return Err("layout".into());
    }
    Ok(Place { device, subvolume: root })
}

/// Whether what is running is not the system that will start next time: a copy chosen in the boot menu, or the system
/// that has just been replaced by one.
pub fn elsewhere() -> Option<&'static str> {
    let p = place().ok()?;
    if p.subvolume == "/@" {
        return None;
    }
    let started = fs::read_to_string("/proc/cmdline").is_ok_and(|c| c.contains(&format!("subvol={FOLDER}/")));
    Some(if started && !Path::new(RUN).join("restored").exists() { "copy" } else { "restored" })
}

/// Identifier of the copy that the computer has started from.
pub fn running() -> Option<String> {
    let p = place().ok()?;
    p.subvolume.strip_prefix(&format!("/{FOLDER}/"))?.split('/').next().map(str::to_owned)
}

pub fn valid(id: &str) -> bool {
    id.len() == 15 && id.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() })
}

#[derive(Clone, Debug)]
pub struct Copy {
    pub id: String,
    pub time: u64,
    /// `update`, `install`, `remove` or `restore`.
    pub reason: String,
    pub packages: Vec<String>,
    /// Version of the kernel, and the folder of `/boot` where it is; empty if it is in the copy itself or did not fit.
    pub kernel: String,
    pub boot: String,
    /// What removing only this one would free.
    pub size: u64,
}

impl Copy {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "time": self.time, "reason": self.reason, "packages": self.packages, "kernel": self.kernel, "boot": self.boot, "size": self.size })
    }

    fn read(id: &str, v: &Value) -> Self {
        let get = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let names = v["packages"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned));
        Copy {
            id: id.into(),
            time: v["time"].as_u64().unwrap_or(0),
            reason: get("reason"),
            packages: names.collect(),
            kernel: get("kernel"),
            boot: get("boot"),
            size: v["size"].as_u64().unwrap_or(0),
        }
    }
}

/// Whoever changes the copies or the boot menu: two at a time would undo what the other has done, and in the middle of an
/// update that is a computer that does not start.
pub fn turn() -> Res<fs::File> {
    let path = Path::new(RUN).join("copies.lock");
    fs::create_dir_all(RUN).map_err(|e| fail(Path::new(RUN), e))?;
    let turn = super::root::private_lock(&path).map_err(|e| fail(&path, e))?;
    turn.lock().map_err(|e| fail(&path, e))?;
    Ok(turn)
}

/// The same, without waiting: None if someone has it.
pub fn try_turn() -> Res<Option<fs::File>> {
    let path = Path::new(RUN).join("copies.lock");
    fs::create_dir_all(RUN).map_err(|e| fail(Path::new(RUN), e))?;
    let turn = super::root::private_lock(&path).map_err(|e| fail(&path, e))?;
    Ok(turn.try_lock().is_ok().then_some(turn))
}

/// The whole disk, mounted only for this process.
pub struct Disk {
    top: PathBuf,
    current: String,
}

impl Disk {
    pub fn open() -> Res<Self> {
        let p = place().map_err(|e| format!("este disco no permite copias ({e})"))?;
        let top = Path::new(RUN).join("disk");
        fs::create_dir_all(&top).map_err(|e| fail(&top, e))?;
        let at = top.to_string_lossy();
        if mount_of(&at).is_none() {
            run("mount", &["-t", "btrfs", "-o", "subvolid=5,noatime", &p.device, &at])?;
        }
        let disk = Disk { top, current: p.subvolume };
        fs::create_dir_all(disk.folder()).map_err(|e| fail(&disk.folder(), e))?;
        Ok(disk)
    }

    pub fn top(&self) -> &Path {
        &self.top
    }

    /// The one that starts next time.
    pub fn system(&self) -> PathBuf {
        self.top.join("@")
    }

    fn folder(&self) -> PathBuf {
        self.top.join(FOLDER)
    }

    pub fn root(&self, id: &str) -> PathBuf {
        self.folder().join(id).join("root")
    }

    fn save(&self, c: &Copy) -> Res {
        write(&self.folder().join(&c.id).join("info.json"), c.json().to_string())
    }

    /// The oldest first. A folder without `info.json` is one that was not finished, or not completely removed.
    pub fn list(&self) -> Vec<Copy> {
        let dir = fs::read_dir(self.folder()).into_iter().flatten().flatten();
        let mut all: Vec<Copy> = dir
            .filter_map(|f| {
                let id = f.file_name().into_string().ok().filter(|i| valid(i))?;
                let text = fs::read(f.path().join("info.json")).ok()?;
                let copy = Copy::read(&id, &serde_json::from_slice(&text).ok()?);
                self.root(&id).join("etc").is_dir().then_some(copy)
            })
            .collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    fn new_id(&self) -> String {
        let mut id = now("%Y%m%d-%H%M%S");
        while self.folder().join(&id).exists() {
            std::thread::sleep(Duration::from_millis(300));
            id = now("%Y%m%d-%H%M%S");
        }
        id
    }

    /// The system as it is now. Shorter than a second: nothing is really copied, except the kernel if it is in another partition.
    pub fn make(&self, reason: &str, packages: &[String]) -> Res<Copy> {
        // Only what has reached the disk is in the copy.
        run("sync", &["-f", "/"])?;
        self.sweep();
        let id = self.new_id();
        let dir = self.folder().join(&id);
        fs::create_dir(&dir).map_err(|e| fail(&dir, e))?;
        let make = || -> Res<Copy> {
            let from = self.top.join("@");
            run("btrfs", &["subvolume", "snapshot", &from.to_string_lossy(), &self.root(&id).to_string_lossy()])?;
            let copy = self.describe(&id, reason, packages)?;
            self.save(&copy)?;
            Ok(copy)
        };
        let copy = make().inspect_err(|_| self.forget(&id))?;
        self.finish()?;
        Ok(copy)
    }

    fn describe(&self, id: &str, reason: &str, packages: &[String]) -> Res<Copy> {
        Ok(Copy {
            id: id.into(),
            time: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            reason: reason.into(),
            packages: packages.iter().take(40).cloned().collect(),
            kernel: modules(&self.root(id)).unwrap_or_default(),
            boot: self.keep_kernel(&self.root(id))?,
            size: 0,
        })
    }

    /// What was being changed in the system when it was cut, seen also from a copy.
    pub fn cut(&self) -> Option<Value> {
        let file = self.top.join("@").join(STATE.trim_start_matches('/')).join("pending.json");
        serde_json::from_slice(&fs::read(file).ok()?).ok()
    }

    fn menu(&self) -> Res {
        let cut = self.cut();
        menu::write_all(&self.list(), cut.as_ref().and_then(|c| c["copy"].as_str()), &self.grub(), &self.top.join("@"))
    }

    /// Where GRUB reads its menu when it starts, which is not always in the system in use.
    fn grub(&self) -> PathBuf {
        if separate_boot() { "/boot/grub".into() } else { self.top.join("@/boot/grub") }
    }

    /// Before and after changing the system: in between, what starts by itself is the copy.
    pub fn menu_now(&self) -> Res {
        self.menu()?;
        self.settle()
    }

    /// The boot loader does not read the journal: it only sees what has been completely written.
    fn settle(&self) -> Res {
        run("sync", &["-f", &self.top.to_string_lossy()])?;
        if separate_boot() {
            run("sync", &["-f", "/boot"])?;
        }
        Ok(())
    }

    /// Removes what is too old and writes the boot menu again.
    pub fn finish(&self) -> Res {
        self.prune(u64::MAX);
        self.menu()?;
        self.settle()
    }

    /// Keeps the kernel of `/boot` next to the copy, if it is the one of its modules. Those of copies with the same kernel are shared.
    fn keep_kernel(&self, root: &Path) -> Res<String> {
        if !separate_boot() {
            return Ok(String::new());
        }
        let boot = Path::new("/boot");
        let files = KERNEL.map(|f| boot.join(f));
        if !files.iter().all(|f| fs::metadata(f).is_ok_and(|m| m.len() > 1 << 20)) || !matches(&files[0], root) {
            return Ok(String::new());
        }
        let name = digest(&files)?[..16].to_owned();
        let to = boot.join(KERNELS).join(&name);
        if complete(&to) {
            return Ok(name);
        }
        let size: u64 = files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum();
        self.room_in_boot(size);
        if free(boot) < size + SPARE {
            return Ok(String::new());
        }
        fs::create_dir_all(&to).map_err(|e| fail(&to, e))?;
        for (from, f) in files.iter().zip(KERNEL) {
            replace(from, &to.join(f)).inspect_err(|_| drop(fs::remove_dir_all(&to)))?;
        }
        // Written last: without it, the folder is not whole.
        write(&to.join("ok"), "").map(|()| name)
    }

    /// In a small EFI partition, the oldest copies stay without a kernel of their own. They can still be used from the window.
    pub fn room_in_boot(&self, size: u64) {
        for mut c in self.list() {
            if free(Path::new("/boot")) >= size + SPARE {
                return;
            }
            if !c.boot.is_empty() {
                c.boot.clear();
                let _ = self.save(&c);
                self.sweep_kernels();
            }
        }
    }

    fn sweep_kernels(&self) {
        let used: Vec<String> = self.list().into_iter().map(|c| c.boot).collect();
        for f in fs::read_dir(Path::new("/boot").join(KERNELS)).into_iter().flatten().flatten() {
            if !used.iter().any(|u| f.file_name() == u.as_str()) {
                let _ = fs::remove_dir_all(f.path());
            }
        }
    }

    /// Leftovers of something that was cut halfway.
    fn sweep(&self) {
        let known = self.list();
        for f in fs::read_dir(self.folder()).into_iter().flatten().flatten() {
            let id = f.file_name().to_string_lossy().into_owned();
            if valid(&id) && !known.iter().any(|c| c.id == id) {
                self.forget(&id);
            }
        }
        self.sweep_kernels();
        if let Some(_turn) = hibernation_turn() {
            hibernation::sweep_settings(&self.top.join("@"));
        }
        // Gigabytes that nobody would see: hibernation was being turned on when it was cut, or a copy from before was restored.
        if let (Some(_turn), Some(old)) = (hibernation_turn(), hibernation::leftover(&self.top, &self.top.join("@"))) {
            let _ = run("btrfs", &["subvolume", "delete", &old.to_string_lossy()]);
        }
    }

    /// Never the one in use.
    fn forget(&self, id: &str) {
        if self.current.starts_with(&format!("/{FOLDER}/{id}/")) {
            return;
        }
        let dir = self.folder().join(id);
        let root = self.root(id);
        // Snapshots have none inside, so these come from a system that was replaced and could not be moved to the new one. Only
        // the empty ones, that systemd creates by itself, can go; the others hold data that is nowhere else.
        for inner in nested(&self.top, &format!("{FOLDER}/{id}/root")) {
            if fs::remove_dir(self.top.join(inner)).is_err() {
                return;
            }
        }
        // First, so that half a copy is never offered.
        let _ = fs::remove_file(dir.join("info.json"));
        if root.exists() {
            let _ = run("btrfs", &["subvolume", "delete", &root.to_string_lossy()]);
        }
        let _ = fs::remove_dir(&dir);
    }

    pub fn remove(&self, id: &str) -> Res {
        self.forget(id);
        self.sweep_kernels();
        if self.root(id).exists() {
            return Err("esta copia está en uso o contiene datos que no están en otro sitio".into());
        }
        self.finish()
    }

    /// `most`: bytes that all the copies together may take.
    fn prune(&self, most: u64) {
        let mut all = self.list();
        for (updates, keep) in [(true, KEEP[0]), (false, KEEP[1])] {
            let ids: Vec<String> = all.iter().filter(|c| (c.reason == "update") == updates).map(|c| c.id.clone()).collect();
            for id in &ids[..ids.len().saturating_sub(keep)] {
                self.forget(id);
                all.retain(|c| c.id != *id);
            }
        }
        // The last one always stays: it is the way back from what has just been done.
        let mut total: u64 = if most == u64::MAX { 0 } else { all.iter().map(|c| c.size).sum() };
        while all.len() > 1 && (total > most || free(&self.top) < 2 << 30) {
            let old = all.remove(0);
            total = total.saturating_sub(old.size);
            self.forget(&old.id);
        }
        self.sweep_kernels();
    }

    /// Works out what each copy takes, removes the oldest ones if it is too much, and leaves the list where the window reads it.
    pub fn refresh(&self) -> Res {
        let first = turn()?;
        self.sweep();
        // What there is, at once; the sizes take a few seconds, or minutes in an old disk, and nobody has to wait for them.
        self.publish()?;
        drop(first);
        let sizes = self.measure();
        let _turn = turn()?;
        for mut c in self.list() {
            if let Some(size) = sizes.get(&c.id) {
                c.size = *size;
                let _ = self.save(&c);
            }
        }
        self.prune(limit(&self.top));
        // If it cannot be, the menu stays as it is: the copy goes on starting by itself.
        self.complete_restore()?;
        kernel::mend_extras();
        self.menu()?;
        self.publish()
    }

    pub fn publish(&self) -> Res {
        let all: Vec<Value> = self.list().iter().rev().map(Copy::json).collect();
        write(
            &Path::new(RUN).join("copies.json"),
            json!({ "copies": all, "limit": limit(&self.top), "cut": self.cut() }).to_string(),
        )
    }

    /// Adds up the files that are no longer in the system. The inode and the date of its last change tell whether a file is
    /// the same one, and this only needs its metadata; with compression, the real figure is somewhat smaller.
    fn measure(&self) -> HashMap<String, u64> {
        let all = self.list();
        if all.is_empty() {
            return HashMap::new();
        }
        let mut now = HashSet::new();
        walk(&self.top.join("@"), &mut |k, _| _ = now.insert(k));
        // The newest copy that has each file, which is the one that keeps it.
        let mut owner: HashMap<(u64, i64, i64), (usize, u64)> = HashMap::new();
        for (i, c) in all.iter().enumerate() {
            walk(&self.root(&c.id), &mut |k, size| {
                if !now.contains(&k) {
                    owner.insert(k, (i, size));
                }
            });
        }
        let mut sizes = vec![0; all.len()];
        owner.into_values().for_each(|(i, size)| sizes[i] += size);
        all.into_iter().map(|c| c.id).zip(sizes).collect()
    }

    /// The power went off while going back to a copy, between the change of the system and that of its kernel.
    fn complete_restore(&self) -> Res {
        let mark = unfinished(&self.system());
        let Ok(boot) = fs::read_to_string(&mark) else { return Ok(()) };
        let kept = Path::new("/boot").join(KERNELS).join(boot.trim());
        if !boot.trim().bytes().all(|b| b.is_ascii_alphanumeric()) || boot.trim().is_empty() || !complete(&kept) {
            return Err(format!("{}: falta el núcleo de la copia", kept.display()));
        }
        for f in KERNEL {
            replace(&kept.join(f), &Path::new("/boot").join(f))?;
        }
        self.settle()?;
        fs::remove_file(&mark).map_err(|e| fail(&mark, e))
    }

    /// Puts a copy in the place of the system. What there was becomes another copy, so this can also be undone.
    /// Unless it was half changed: that is of no use to anyone. Returns whether it is kept.
    pub fn restore(&self, id: &str, step: &mut dyn FnMut(f64)) -> Res<bool> {
        let broken = self.cut().is_some();
        let copy = self.list().into_iter().find(|c| c.id == id).ok_or("esa copia ya no existe")?;
        let kept = Path::new("/boot").join(KERNELS).join(&copy.boot);
        let has_kernel = !copy.boot.is_empty() && complete(&kept);
        let new = self.new_id();
        let dir = self.folder().join(&new);
        fs::create_dir(&dir).map_err(|e| fail(&dir, e))?;
        let system = self.top.join("@");
        let next = self.root(&new);
        let mut prepare = || -> Res<Copy> {
            run("btrfs", &["subvolume", "snapshot", &self.root(id).to_string_lossy(), &next.to_string_lossy()])?;
            for f in ["var/lib/pacman/db.lck", &format!("{}/pending.json", STATE.trim_start_matches('/'))] {
                let _ = fs::remove_file(next.join(f));
            }
            step(0.2);
            if separate_boot() && !has_kernel {
                rebuild(&next)?;
            }
            // The modules have to be of the version of the loader, which stays as it is in the EFI partition.
            let (menu, to) = (self.grub(), next.join("boot/grub"));
            if !separate_boot() && menu.is_dir() {
                let _ = fs::remove_dir_all(&to);
                run("cp", &["-a", "--reflink=auto", "-T", &menu.to_string_lossy(), &to.to_string_lossy()])?;
            }
            // The keys of the computer and what is signed are of the computer, not of each copy.
            secure::carry(&system, &next)?;
            step(0.6);
            let mut old = self.describe(&new, "restore", &[])?;
            // `describe` has looked at what is going to be the system; the copy will hold the current one.
            old.kernel = modules(&system).unwrap_or_default();
            old.boot = self.keep_kernel(&system)?;
            // Making room for it may have removed the kernel that was going to be used.
            if has_kernel && !complete(&kept) {
                return Err("no queda sitio en la partición de arranque".into());
            }
            Ok(old)
        };
        let mut old = prepare().inspect_err(|_| self.forget(&new))?;
        old.time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(old.time, |d| d.as_secs());
        step(0.8);
        // Before the change: without this file, a cut would leave the previous system to be swept away.
        self.save(&old)?;
        run("sync", &["-f", &self.top.to_string_lossy()])?;
        if has_kernel {
            // While the kernel of `/boot` changes, it is not the one of the system, nor what is signed: this same copy starts by
            // itself, and then `complete_restore` ends it.
            let ready = write(&unfinished(&next), &copy.boot)
                .and_then(|()| menu::write_all(&self.list(), Some(id), &self.grub(), &system))
                .and_then(|()| secure::carry(&system, &next))
                .and_then(|()| self.settle());
            if let Err(e) = ready {
                self.forget(&new);
                let _ = self.menu();
                return Err(e);
            }
        }
        exchange(&next, &system).map_err(|e| {
            self.forget(&new);
            format!("no se ha podido cambiar el sistema: {e}")
        })?;
        // From here on the copy is the system.
        if separate_boot() {
            let from = if has_kernel { kept } else { next_kernel(&system) };
            for f in KERNEL {
                replace(&from.join(f), &Path::new("/boot").join(f))?;
            }
            let _ = fs::remove_dir_all(next_kernel(&system));
            self.settle()?;
            let _ = fs::remove_file(unfinished(&system));
        }
        kernel::forget_slot();
        // Containers, virtual machines…: in a snapshot, a subvolume inside another is an empty folder.
        for inner in nested(&self.top, &format!("{FOLDER}/{new}/root")) {
            if let Some(rest) = inner.strip_prefix(&format!("{FOLDER}/{new}/root/")) {
                let _ = bring(&self.top, &inner, &format!("@/{rest}"));
            }
        }
        step(0.9);
        write(&Path::new(RUN).join("restored"), id)?;
        if broken {
            let _ = fs::remove_file(dir.join("info.json"));
            // If it is the one in use, it is swept away at the next start.
            if self.current != "/@" {
                self.forget(&new);
            }
        }
        self.finish()?;
        Ok(!broken)
    }
}

/// In a system that has just taken the place of another one: where the kernel that it lacks is.
fn unfinished(system: &Path) -> PathBuf {
    system.join(STATE.trim_start_matches('/')).join("restoring")
}

fn hibernation_turn() -> Option<fs::File> {
    let lock = super::root::private_lock(Path::new(hibernation::LOCK)).ok()?;
    lock.try_lock().ok().map(|()| lock)
}

/// The same leftovers when the disk has no copies.
pub fn sweep_hibernation() {
    if let Some(_turn) = hibernation_turn().filter(|_| !hibernation::configured(Path::new("/"))) {
        let _ = fs::remove_file(hibernation::FILE);
        hibernation::sweep_settings(Path::new("/"));
    }
}

/// 10 % of the disk, between 4 and 20 GiB.
fn limit(top: &Path) -> u64 {
    (space(top).0 / 10).clamp(4 << 30, 20 << 30)
}

/// Size and free space, in bytes.
pub fn space(at: &Path) -> (u64, u64) {
    let Ok(path) = CString::new(at.as_os_str().as_encoded_bytes()) else { return (0, 0) };
    // SAFETY: `s` is written by statvfs, whose result is checked before reading it.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 {
            return (0, 0);
        }
        (s.f_blocks * s.f_frsize, s.f_bavail * s.f_frsize)
    }
}

pub fn free(at: &Path) -> u64 {
    space(at).1
}

pub fn separate_boot() -> bool {
    mount_of("/boot").is_some()
}

/// Swaps two folders at once: there is no moment without a system.
fn exchange(a: &Path, b: &Path) -> io::Result<()> {
    let [a, b] = [a, b].map(|p| CString::new(p.as_os_str().as_encoded_bytes()));
    let (a, b) = (a?, b?);
    // SAFETY: both paths are valid strings while the call lasts.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_EXCHANGE) };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Moves a folder to the place of another one that is empty or does not exist, both from the top of the disk.
///
/// Anyone can create subvolumes in the folders that are everybody's, and leave in the copy a link with the name of one of the
/// folders of the way: no link is followed, or they could put their own files among those of the system.
fn bring(top: &Path, from: &str, to: &str) -> io::Result<()> {
    let split = |p: &str| -> io::Result<(String, CString)> {
        let (dir, name) = p.rsplit_once('/').ok_or(io::ErrorKind::InvalidInput)?;
        Ok((dir.to_owned(), CString::new(name)?))
    };
    let ((from, old), (to, new)) = (split(from)?, split(to)?);
    let (from, to) = (inside(top, &from, false)?, inside(top, &to, true)?);
    // SAFETY: the descriptors are open and the names are valid strings while the calls last.
    let r = unsafe {
        libc::unlinkat(to.as_raw_fd(), new.as_ptr(), libc::AT_REMOVEDIR);
        libc::renameat2(from.as_raw_fd(), old.as_ptr(), to.as_raw_fd(), new.as_ptr(), libc::RENAME_NOREPLACE)
    };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// A folder under another one, without following links. `make`: creates those that are missing.
fn inside(top: &Path, path: &str, make: bool) -> io::Result<fs::File> {
    let open = |o: &mut fs::OpenOptions, p: &Path| o.read(true).open(p);
    let mut at = open(fs::OpenOptions::new().custom_flags(libc::O_DIRECTORY), top)?;
    for part in path.split('/').filter(|p| !p.is_empty()) {
        if part == ".." {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let name = CString::new(part)?;
        // SAFETY: `at` is open and the name is a valid string; the descriptor that is returned is only ours.
        at = unsafe {
            if make {
                libc::mkdirat(at.as_raw_fd(), name.as_ptr(), 0o755);
            }
            let fd = libc::openat(at.as_raw_fd(), name.as_ptr(), libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            fs::File::from_raw_fd(fd)
        };
    }
    Ok(at)
}

/// Copies through a temporary file of the same folder.
pub fn replace(from: &Path, to: &Path) -> Res {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| fail(dir, e))?;
    }
    let tmp = to.with_extension("nuevo");
    let done = fs::copy(from, &tmp).and_then(|_| fs::File::open(&tmp)?.sync_all()).and_then(|()| fs::rename(&tmp, to));
    done.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        fail(to, e)
    })
}

pub fn complete(dir: &Path) -> bool {
    dir.join("ok").is_file() && KERNEL.iter().all(|f| dir.join(f).is_file())
}

fn digest(files: &[PathBuf]) -> Res<String> {
    let mut h = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0; 1 << 20];
    for p in files {
        let mut f = fs::File::open(p).map_err(|e| fail(p, e))?;
        loop {
            match f.read(&mut buffer).map_err(|e| fail(p, e))? {
                0 => break,
                n => h.update(&buffer[..n]),
            }
        }
    }
    Ok(h.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// Folder of the modules of the package `linux`. A cut can leave there those of the one from before, which are no longer of any
/// package.
fn modules_dir(root: &Path) -> Option<PathBuf> {
    let dir = fs::read_dir(root.join("usr/lib/modules")).ok()?.flatten().map(|f| f.path());
    let ours =
        |d: &PathBuf| d.join("vmlinuz").is_file() && fs::read_to_string(d.join("pkgbase")).is_ok_and(|p| p.trim() == "linux");
    let mut all: Vec<PathBuf> = dir.filter(ours).collect();
    let owned = |d: &PathBuf| d.file_name().is_some_and(|n| hibernation::installed(root, &n.to_string_lossy()));
    let at = if all.len() > 1 { all.iter().position(owned).unwrap_or(0) } else { 0 };
    (!all.is_empty()).then(|| all.swap_remove(at))
}

pub fn modules(root: &Path) -> Option<String> {
    Some(modules_dir(root)?.file_name()?.to_string_lossy().into_owned())
}

/// Whether this kernel is the one of the modules of that system.
pub fn matches(kernel: &Path, root: &Path) -> bool {
    let Some(own) = modules_dir(root).map(|d| d.join("vmlinuz")) else { return false };
    let size = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
    size(kernel).is_some() && size(kernel) == size(&own) && digest(&[kernel.into()]).ok() == digest(&[own]).ok()
}

/// Not in a temporary folder: anyone could have left there one of their own before the copy, with links inside.
const NEXT: &str = "var/lib/liminal-kernel";

fn next_kernel(root: &Path) -> PathBuf {
    root.join(NEXT)
}

/// The kernel of a copy that did not fit in `/boot`: its modules bring it, and its image is made again.
fn rebuild(root: &Path) -> Res {
    let version = modules(root).ok_or("la copia no tiene núcleo")?;
    let to = next_kernel(root);
    let _ = fs::remove_dir_all(&to);
    fs::create_dir(&to).map_err(|e| fail(&to, e))?;
    replace(&root.join("usr/lib/modules").join(&version).join("vmlinuz"), &to.join(KERNEL[0]))?;
    let at = root.to_string_lossy();
    let mounts = ["proc", "sys", "dev"].map(|d| format!("{at}/{d}"));
    let image = format!("/{NEXT}/{}", KERNEL[1]);
    let done = ["/proc", "/sys", "/dev"]
        .iter()
        .zip(&mounts)
        .try_for_each(|(from, to)| run("mount", &["--rbind", "--make-rslave", from, to]).map(drop))
        .and_then(|()| run("chroot", &[&at, "mkinitcpio", "-k", &version, "-g", &image]));
    for m in mounts.iter().rev() {
        let _ = run("umount", &["-Rl", m]);
    }
    let made = fs::metadata(to.join(KERNEL[1])).is_ok_and(|m| m.len() > 1 << 20);
    if made { Ok(()) } else { Err(done.err().unwrap_or_else(|| "mkinitcpio no ha creado la imagen".into())) }
}

/// Subvolumes inside another one, as paths from the top of the disk.
fn nested(top: &Path, of: &str) -> Vec<String> {
    let text = run("btrfs", &["subvolume", "list", &top.to_string_lossy()]).unwrap_or_default();
    let inside = format!("{of}/");
    let paths = text.lines().filter_map(|l| l.split_once(" path ").map(|p| p.1));
    let mut v: Vec<String> = paths.filter(|p| p.starts_with(&inside)).map(str::to_owned).collect();
    // The innermost first.
    v.sort_by_key(|p| std::cmp::Reverse(p.matches('/').count()));
    v
}

fn walk(dir: &Path, f: &mut impl FnMut((u64, i64, i64), u64)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            walk(&e.path(), f);
        } else if m.is_file() && m.blocks() > 0 {
            f((m.ino(), m.ctime(), m.ctime_nsec()), m.blocks() * 512);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_things_are_mounted() {
        let t = "29 1 0:25 /@ / rw,noatime shared:1 - btrfs /dev/vda2 rw,subvol=/@\n40 29 0:25 /@home /home rw - btrfs /dev/vda2 rw\n41 29 254:1 / /boot rw - vfat /dev/vda1 rw\n";
        assert_eq!(mounted(t, "/"), Some(("/@".into(), "btrfs".into(), "/dev/vda2".into())));
        assert_eq!(mounted(t, "/boot").unwrap().1, "vfat");
        assert_eq!(mounted(t, "/efi"), None);
    }

    #[test]
    fn identifiers() {
        assert!(valid("20261222-201005"));
        for bad in ["", "..", "20261222-20100", "20261222_201005", "2026/222-201005", "20261222-2010051"] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn the_modules_of_the_package() {
        let root = std::env::temp_dir().join(format!("liminal-modules-{}", std::process::id()));
        for v in ["7.3.10-arch1-1", "7.3.9-arch1-1"] {
            write(&root.join("usr/lib/modules").join(v).join("vmlinuz"), v).unwrap();
            write(&root.join("usr/lib/modules").join(v).join("pkgbase"), "linux\n").unwrap();
        }
        for (package, v) in [("linux-7.3.10.arch1-1", "7.3.10-arch1-1"), ("linux-7.3.9.arch1-1", "7.3.9-arch1-1")] {
            let local = root.join("var/lib/pacman/local");
            let _ = fs::remove_dir_all(&local);
            write(&local.join(package).join("files"), format!("%FILES%\nusr/lib/modules/{v}/vmlinuz\n")).unwrap();
            assert_eq!(modules(&root).as_deref(), Some(v));
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn links_are_not_followed_when_bringing_folders_back() {
        let top = std::env::temp_dir().join(format!("liminal-bring-{}", std::process::id()));
        for d in ["old/var/tmp/a/hooks", "old/var/b/c", "@/etc/pacman.d", "@/var/tmp", "@/var/b/c"] {
            fs::create_dir_all(top.join(d)).unwrap();
        }
        fs::write(top.join("old/var/tmp/a/hooks/x.hook"), "").unwrap();
        std::os::unix::fs::symlink("../../etc/pacman.d", top.join("@/var/tmp/a")).unwrap();
        assert!(bring(&top, "old/var/tmp/a/hooks", "@/var/tmp/a/hooks").is_err());
        assert!(!top.join("@/etc/pacman.d/hooks").exists() && top.join("old/var/tmp/a/hooks/x.hook").exists());
        assert!(bring(&top, "old/var/tmp/a/hooks", "@/var/../etc/hooks").is_err());
        // The usual: in the place of an empty one, or where there was nothing. What has something inside stays.
        fs::write(top.join("old/var/b/c/f"), "").unwrap();
        bring(&top, "old/var/b/c", "@/var/b/c").unwrap();
        bring(&top, "old/var/tmp/a/hooks", "@/srv/new/hooks").unwrap();
        assert!(top.join("@/var/b/c/f").exists() && top.join("@/srv/new/hooks/x.hook").exists());
        assert!(bring(&top, "old/var/tmp", "@/var/b/c").is_err());
        fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn swapping_and_digests() {
        let dir = std::env::temp_dir().join(format!("liminal-copies-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        write(&a.join("x"), "1").unwrap();
        write(&b.join("x"), "2").unwrap();
        exchange(&a, &b).unwrap();
        assert_eq!(fs::read_to_string(a.join("x")).unwrap(), "2");
        assert_eq!(digest(&[b.join("x")]).unwrap(), "6b86b273ff34fce19d6b804eff5a3f5747ada4eaa22f1d49c01e52ddb7875b4b");
        assert!(exchange(&a, &dir.join("no")).is_err());
        let mut total = 0;
        walk(&dir, &mut |_, n| total += n);
        assert!(total <= 16384);
        fs::remove_dir_all(&dir).unwrap();
    }
}
