//! Copying, moving, throwing away and deleting. Rules that hold whatever happens in between:
//!
//! - Nothing gets its final name until it is complete: files and new folders are written with a
//!   temporary name in the destination and then renamed, never on top of something.
//! - What is replaced goes to the trash can, and only when its substitute is ready.
//! - When moving between disks, the original is deleted at the very end, after the disk confirms the
//!   copy, and only the files that were copied and have not changed since.
use super::{
    disk::{self, about, why},
    network, phone, remote, trash, uri,
};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// How to undo one step. Undoing records its own steps, so it can be undone too.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Created(PathBuf),
    Moved { from: PathBuf, to: PathBuf },
    Trashed(trash::Item),
    RemovedDir(PathBuf),
    Mode(PathBuf, u32),
}

#[derive(Debug)]
pub enum Question<'a> {
    /// `to` already exists. `merge`: both are folders. `nested`: replacing it would delete the original.
    Exists {
        from: &'a Path,
        to: &'a Path,
        merge: bool,
        nested: bool,
    },
    /// Something failed with this file.
    Failed {
        path: &'a Path,
        error: String,
    },
    /// Does not fit in the trash can: delete it for good?
    NoTrash {
        path: &'a Path,
        error: String,
    },
    NoSpace {
        need: u64,
        free: u64,
    },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    Replace,
    Merge,
    Both,
    Skip,
    Retry,
    /// Go on: delete for good, or copy even if it seems not to fit.
    Go,
    Cancel,
}

pub struct Answer {
    pub choice: Choice,
    pub all: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Progress {
    /// Counting, writing what is pending…
    pub phase: &'static str,
    pub bytes: u64,
    pub total: u64,
    pub files: u64,
    pub nfiles: u64,
    pub name: String,
}

/// What the window can do to a task that runs.
#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
    paused: Mutex<bool>,
    wake: Condvar,
}

impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
        self.pause(false);
    }

    pub fn pause(&self, on: bool) {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = on;
        self.wake.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }

    pub fn is_paused(&self) -> bool {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits while it is paused.
    pub fn check(&self) -> R {
        let mut on = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        while *on && !self.is_cancelled() {
            on = self.wake.wait(on).unwrap_or_else(|e| e.into_inner());
        }
        if self.is_cancelled() { Err(Stop::Cancelled) } else { Ok(()) }
    }
}

#[derive(Debug, PartialEq)]
pub enum Stop {
    Cancelled,
    Failed(String),
}

pub type R<T = ()> = Result<T, Stop>;

type Ask<'a> = dyn FnMut(Question) -> Answer + 'a;
type Report<'a> = dyn FnMut(&Progress) + 'a;

pub struct Job<'a> {
    ctl: &'a Control,
    ask: &'a mut Ask<'a>,
    report: &'a mut Report<'a>,
    last_report: Option<Instant>,
    pub report_each: Duration,
    pub progress: Progress,
    pub steps: Vec<Step>,
    /// Where things ended, to select them.
    pub results: Vec<PathBuf>,
    pub skipped: u64,
    /// Things worth telling that did not stop the task.
    pub notes: Vec<String>,
    files_choice: Option<Choice>,
    dirs_choice: Option<Choice>,
    skip_errors: bool,
    delete_all: bool,
    /// Originals already copied to another disk, to delete at the end.
    pending: Vec<Pending>,
    /// Servers that take part.
    servers: std::collections::HashSet<std::ffi::OsString>,
}

struct Pending {
    /// Folder of the copy; None for the folder left behind when merging, which may keep things.
    copy_in: Option<PathBuf>,
    originals: Vec<Copied>,
}

/// An original as it was when it was copied.
struct Copied {
    path: PathBuf,
    dir: bool,
    id: (u64, u64),
    size: u64,
    mtime: (i64, i64),
}

impl Copied {
    fn new(path: &Path, m: &fs::Metadata) -> Self {
        Self { path: path.into(), dir: m.is_dir(), id: (m.dev(), m.ino()), size: m.size(), mtime: (m.mtime(), m.mtime_nsec()) }
    }

    fn is_same(&self) -> bool {
        // Servers don't have numbers for their files, and those that gvfs makes up change.
        let far = remote::is_remote(&self.path);
        fs::symlink_metadata(&self.path).is_ok_and(|m| {
            let same = (far || self.id == (m.dev(), m.ino())) && self.dir == m.is_dir();
            same && (self.dir || self.size == m.size() && self.mtime == (m.mtime(), m.mtime_nsec()))
        })
    }
}

/// Unfinished copy: disappears unless it gets its final name.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        if remote::is_lost(&self.0) {
            // It will be removed if the server comes back.
            return remote::leave(&self.0);
        }
        remove_quietly(&self.0);
    }
}

fn remove_quietly(p: &Path) {
    let Ok(m) = fs::symlink_metadata(p) else { return };
    if m.is_dir() {
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700));
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            remove_quietly(&e.path());
        }
        let _ = fs::remove_dir(p);
    } else {
        let _ = fs::remove_file(p);
    }
}

/// What was in the way, out of it.
enum Aside {
    Nothing,
    Trashed(trash::Item),
    /// There is no can on that disk: it waits with a temporary name.
    Renamed(PathBuf),
}

const BLOCK: usize = 1 << 20;

impl<'a> Job<'a> {
    pub fn new(ctl: &'a Control, ask: &'a mut Ask<'a>, report: &'a mut Report<'a>) -> Self {
        Self {
            ctl,
            ask,
            report,
            last_report: None,
            report_each: Duration::from_millis(100),
            progress: Progress::default(),
            steps: vec![],
            results: vec![],
            skipped: 0,
            notes: vec![],
            files_choice: None,
            dirs_choice: None,
            skip_errors: false,
            delete_all: false,
            pending: vec![],
            servers: Default::default(),
        }
    }

    /// The error of `path`, or that of the server where it was going, which is what matters if it is gone.
    fn why(&self, path: &Path, e: &io::Error) -> String {
        let now = if self.servers.is_empty() { Default::default() } else { remote::present() };
        match self.servers.iter().find(|s| !now.contains(*s)) {
            Some(s) => remote::why(&remote::base().join(s), e),
            None => remote::why(path, e),
        }
    }

    fn uses<'p>(&mut self, paths: impl IntoIterator<Item = &'p Path>) {
        self.servers.extend(paths.into_iter().filter_map(remote::mount_name));
    }

    /// Before trying again: the servers that were lost are connected again.
    fn revive(&mut self) -> Result<(), String> {
        self.servers.iter().try_for_each(|s| network::revive(s))?;
        if !self.servers.is_empty() {
            remote::clean(remove_quietly);
        }
        Ok(())
    }

    fn tell(&mut self, now: bool) {
        if now || self.last_report.is_none_or(|t| t.elapsed() >= self.report_each) {
            self.last_report = Some(Instant::now());
            (self.report)(&self.progress);
        }
    }

    pub fn phase(&mut self, phase: &'static str) {
        self.progress.phase = phase;
        self.tell(true);
    }

    fn on(&mut self, p: &Path) {
        self.progress.name = uri::name(p);
        self.tell(false);
    }

    /// True to try again, false to leave it out.
    fn problem(&mut self, path: &Path, error: String) -> R<bool> {
        if self.skip_errors {
            self.skip(path, &error);
            return Ok(false);
        }
        self.tell(true);
        let a = (self.ask)(Question::Failed { path, error: error.clone() });
        match a.choice {
            Choice::Retry => Ok(true),
            Choice::Skip => {
                self.skip_errors = a.all;
                self.skip(path, &error);
                Ok(false)
            }
            _ => Err(Stop::Cancelled),
        }
    }

    pub fn skip(&mut self, path: &Path, error: &str) {
        self.skipped += 1;
        if self.notes.len() < 100 {
            self.notes.push(format!("«{}»: {error}", uri::name(path)));
        }
    }

    /// Repeats `f` until it works or the user gives up on it.
    fn attempt<T>(&mut self, path: &Path, mut f: impl FnMut(&mut Self) -> Result<T, Fault>) -> R<Option<T>> {
        loop {
            match f(self) {
                Ok(v) => return Ok(Some(v)),
                Err(Fault::Stop(s)) => return Err(s),
                Err(Fault::Io(e)) => {
                    self.ctl.check()?;
                    let mut error = self.why(path, &e);
                    loop {
                        if !self.problem(path, error)? {
                            return Ok(None);
                        }
                        match self.revive() {
                            Ok(()) => break,
                            Err(e) => error = e,
                        }
                    }
                }
            }
        }
    }

    /// Counts what there is to copy.
    fn count(&mut self, p: &Path) -> R {
        self.ctl.check()?;
        let Ok(m) = fs::symlink_metadata(p) else { return Ok(()) };
        if m.is_dir() {
            for e in fs::read_dir(p).into_iter().flatten().flatten() {
                self.count(&e.path())?;
            }
        } else {
            self.progress.nfiles += 1;
            self.progress.total += if m.is_file() { m.size() } else { 0 };
            self.tell(false);
        }
        Ok(())
    }

    /// Copies or moves `sources` into the folder `to`.
    pub fn transfer(&mut self, sources: &[PathBuf], to: &Path, mv: bool) -> R {
        let to = fs::canonicalize(to).map_err(|e| Stop::Failed(about(to, &e)))?;
        if !to.is_dir() {
            return Err(Stop::Failed(format!("«{}»: no es una carpeta", uri::name(&to))));
        }
        let mut pairs = vec![];
        for s in sources {
            let Some(name) = s.file_name() else { return Err(Stop::Failed("no se puede copiar el disco entero".into())) };
            pairs.push((s.clone(), to.join(name)));
        }
        self.transfer_to(&pairs, mv, "copia")
    }

    /// Same, with the exact destination of each one.
    pub fn transfer_to(&mut self, pairs: &[(PathBuf, PathBuf)], mv: bool, mark: &str) -> R {
        self.uses(pairs.iter().flat_map(|(a, b)| [&**a, &**b]));
        let guard = disk::Guard::new();
        // Before touching anything, so that a mistake doesn't leave the work half done.
        for (from, to) in pairs {
            let m = fs::symlink_metadata(from).map_err(|e| Stop::Failed(about(from, &e)))?;
            let parent = to.parent().unwrap_or(Path::new("/"));
            if m.is_dir() && disk::inside(parent, from) {
                let what = if mv { "mover" } else { "copiar" };
                return Err(Stop::Failed(format!("«{}»: una carpeta no se puede {what} dentro de sí misma", uri::name(from))));
            }
            if mv {
                guard.check(from).map_err(Stop::Failed)?;
            }
        }
        let dev = |p: &Path| disk::volume(p).ok();
        let mut need: std::collections::HashMap<_, (u64, PathBuf)> = Default::default();
        self.phase("count");
        for (from, to) in pairs {
            let parent = to.parent().unwrap_or(Path::new("/"));
            let other = dev(from) != dev(parent);
            if mv && !other {
                self.progress.nfiles += 1;
                continue;
            }
            let before = self.progress.total;
            self.count(from)?;
            // On the same disk, Btrfs and XFS copy without taking up space.
            if other && let Some(d) = dev(parent) {
                need.entry(d).or_insert((0, parent.into())).0 += self.progress.total - before;
            }
        }
        for (need, dir) in need.into_values() {
            let Some(space) = disk::space(&dir).filter(|s| s.total > 0 && s.free < need) else { continue };
            self.tell(true); // How much there is, while it waits
            if (self.ask)(Question::NoSpace { need, free: space.free }).choice != Choice::Go {
                return Err(Stop::Cancelled);
            }
        }
        self.phase("work");
        let done = pairs.iter().try_for_each(|(from, to)| {
            self.ctl.check()?;
            self.on(from);
            if from == to {
                if !mv {
                    let is_dir = fs::symlink_metadata(from).is_ok_and(|m| m.is_dir());
                    let free = disk::free_name(to, is_dir, mark);
                    return self.place(from, free, false, true);
                }
                self.results.push(to.clone());
                return Ok(());
            }
            self.place(from, to.clone(), mv, true)
        });
        // Also after cancelling: what already has its copy in place finishes moving.
        let finished = self.delete_moved();
        done.and(finished)
    }

    fn conflict(&mut self, from: &Path, to: &Path, merge: bool) -> R<Choice> {
        let nested = disk::inside(from, to) || from == to;
        let known = if merge { self.dirs_choice } else { self.files_choice };
        let choice = match known.filter(|_| !nested) {
            Some(c) => c,
            None => {
                self.tell(true);
                let a = (self.ask)(Question::Exists { from, to, merge, nested });
                if a.all {
                    *(if merge { &mut self.dirs_choice } else { &mut self.files_choice }) = Some(a.choice);
                    // «Omitir» and «conservar ambos» mean the same for everything.
                    if matches!(a.choice, Choice::Skip | Choice::Both) {
                        self.files_choice.get_or_insert(a.choice);
                        self.dirs_choice.get_or_insert(a.choice);
                    }
                }
                a.choice
            }
        };
        match choice {
            Choice::Merge if !merge => Ok(Choice::Skip),
            Choice::Replace | Choice::Merge if nested => {
                Err(Stop::Failed(format!("«{}»: reemplazarlo borraría el original", uri::name(to))))
            }
            Choice::Replace | Choice::Merge | Choice::Both | Choice::Skip => Ok(choice),
            _ => Err(Stop::Cancelled),
        }
    }

    /// Puts `from` in `to`, asking if it is taken. `top`: the user chose it, not something inside.
    fn place(&mut self, from: &Path, mut to: PathBuf, mv: bool, top: bool) -> R {
        let Some(meta) = self.attempt(from, |_| Ok(fs::symlink_metadata(from)?))? else { return Ok(()) };
        let parent = to.parent().unwrap_or(Path::new("/")).to_path_buf();
        let volume = |dev, p: &Path| (dev, remote::mount_name(p));
        let mut same_disk = mv && fs::metadata(&parent).is_ok_and(|m| volume(m.dev(), &parent) == volume(meta.dev(), from));
        let mut copy: Option<(Temp, Vec<Copied>, bool)> = None;
        loop {
            self.ctl.check()?;
            let mut replace = false;
            if let Ok(old) = fs::symlink_metadata(&to) {
                match self.conflict(from, &to, meta.is_dir() && old.is_dir())? {
                    Choice::Merge => return self.merge(from, &to, mv, top),
                    Choice::Both => {
                        to = disk::free_name(&to, meta.is_dir(), "");
                        continue;
                    }
                    Choice::Replace => {
                        if let Err(e) = disk::Guard::new().check(&to) {
                            return Err(Stop::Failed(e));
                        }
                        replace = true;
                    }
                    _ => {
                        self.skipped += 1;
                        self.leave_out(&meta);
                        return Ok(());
                    }
                }
            }
            // Phones neither let things be renamed nor have a can: what goes there does it with its final name.
            if !same_disk && remote::is_phone(&parent) {
                if replace {
                    self.delete_one(&to)?;
                    self.progress.files = self.progress.files.saturating_sub(1);
                }
                let mut list = vec![];
                let before = self.skipped;
                let mut temp = Temp(to.clone());
                if !self.copy(from, &to, &mut list)? {
                    return Ok(());
                }
                // It is complete: it stays.
                temp.0 = PathBuf::new();
                self.steps.push(Step::Created(to.clone()));
                if mv && self.skipped == before {
                    self.pending.push(Pending { copy_in: Some(parent), originals: list });
                }
                if top {
                    self.results.push(to);
                }
                return Ok(());
            }
            if !same_disk && copy.is_none() {
                let mut list = vec![];
                let temp = Temp(disk::temporary(&parent));
                let before = self.skipped;
                if !self.copy(from, &temp.0, &mut list)? {
                    return Ok(());
                }
                copy = Some((temp, list, self.skipped == before));
                // It took a while: look again at what there is in the destination.
                if !replace {
                    continue;
                }
            }
            let ready = copy.as_ref().map_or(from, |c| &c.0.0);
            let put = (|| {
                let aside = if replace { set_aside(&to)? } else { Aside::Nothing };
                match disk::rename_new(ready, &to) {
                    Ok(()) => Ok(aside),
                    Err(e) => {
                        put_back(aside, &to);
                        Err(e)
                    }
                }
            })();
            match put {
                Ok(aside) => {
                    match aside {
                        Aside::Nothing => {}
                        Aside::Trashed(i) => self.steps.push(Step::Trashed(i)),
                        Aside::Renamed(p) => remove_quietly(&p),
                    }
                    match copy {
                        // The temporary has just got its final name: there is nothing left to remove.
                        Some((_, list, whole)) if mv => {
                            self.steps.push(Step::Moved { from: from.into(), to: to.clone() });
                            if whole {
                                self.pending.push(Pending { copy_in: Some(parent), originals: list });
                            } else {
                                let name = uri::name(from);
                                self.notes.push(format!("{name}: el original se conserva porque no se copió entero"));
                                self.steps.pop();
                                self.steps.push(Step::Created(to.clone()));
                            }
                        }
                        Some(_) => self.steps.push(Step::Created(to.clone())),
                        None => {
                            self.progress.files += 1;
                            self.steps.push(Step::Moved { from: from.into(), to: to.clone() });
                        }
                    }
                    if top {
                        self.results.push(to);
                    }
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) if same_disk && disk::is_cross_device(&e) => {
                    // Btrfs subvolumes and folders mounted twice look like the same disk.
                    same_disk = false;
                    let (bytes, files) = (self.progress.total, self.progress.nfiles);
                    self.count(from)?;
                    debug_assert!(self.progress.total >= bytes && self.progress.nfiles >= files);
                }
                Err(e) => {
                    let error = self.why(from, &e);
                    if !self.problem(from, error)? {
                        return Ok(());
                    }
                    if let Err(e) = self.revive()
                        && !self.problem(from, e)?
                    {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Something that is not going to be copied no longer counts for the total.
    fn leave_out(&mut self, m: &fs::Metadata) {
        if m.is_file() {
            self.progress.total = self.progress.total.saturating_sub(m.size()).max(self.progress.bytes);
        }
        self.progress.files += u64::from(!m.is_dir());
    }

    /// Puts the contents of `from` in the folder `to`, which already exists.
    fn merge(&mut self, from: &Path, to: &Path, mv: bool, top: bool) -> R {
        let read = |_: &mut Self| Ok(fs::read_dir(from)?.collect::<io::Result<Vec<_>>>()?);
        let Some(entries) = self.attempt(from, read)? else { return Ok(()) };
        for e in entries {
            self.on(&e.path());
            self.place(&e.path(), to.join(e.file_name()), mv, false)?;
        }
        if top {
            self.results.push(to.into());
        }
        if mv {
            if fs::remove_dir(from).is_ok() {
                self.steps.push(Step::RemovedDir(from.into()));
            } else if let Ok(m) = fs::symlink_metadata(from) {
                // It still holds what is on its way to another disk.
                self.pending.push(Pending { copy_in: None, originals: vec![Copied::new(from, &m)] });
            }
        }
        Ok(())
    }

    /// False if the user decided to leave it out.
    fn copy(&mut self, from: &Path, to: &Path, list: &mut Vec<Copied>) -> R<bool> {
        self.ctl.check()?;
        let Some(m) = self.attempt(from, |_| Ok(fs::symlink_metadata(from)?))? else { return Ok(false) };
        let kind = m.file_type();
        if kind.is_dir() {
            let made = self.attempt(from, |_| {
                fs::DirBuilder::new().mode(0o700).create(to)?;
                Ok(())
            });
            if made?.is_none() {
                return Ok(false);
            }
            list.push(Copied::new(from, &m));
            let read = |_: &mut Self| Ok(fs::read_dir(from)?.collect::<io::Result<Vec<_>>>()?);
            for e in self.attempt(from, read)?.unwrap_or_default() {
                self.copy(&e.path(), &to.join(e.file_name()), list)?;
            }
            keep_attributes(from, to, &m);
            return Ok(true);
        }
        self.on(from);
        let start = self.progress.bytes;
        let done = self.attempt(from, |job| {
            job.progress.bytes = start;
            if remote::is_remote(to) {
                // Half of it may have stayed there when the connection was lost.
                let _ = fs::remove_file(to);
            }
            let done = if kind.is_file() {
                job.copy_file(from, to, &m)
            } else if kind.is_symlink() {
                fs::read_link(from).and_then(|l| std::os::unix::fs::symlink(l, to)).map_err(Fault::Io)
            } else if kind.is_fifo() {
                let mode = m.mode() & 0o777;
                // SAFETY: the string ends in zero and outlives the call.
                let r = unsafe { libc::mkfifo(disk::c(to)?.as_ptr(), mode) };
                if r == 0 { Ok(()) } else { Err(Fault::Io(io::Error::last_os_error())) }
            } else {
                Err(Fault::Io(io::Error::from_raw_os_error(libc::EOPNOTSUPP)))
            };
            if done.is_err() {
                let _ = fs::remove_file(to);
            }
            done
        })?;
        self.progress.files += 1;
        if done.is_none() {
            self.leave_out(&m);
            self.progress.files -= 1;
            return Ok(false);
        }
        self.progress.bytes = start + if kind.is_file() { m.size() } else { 0 };
        keep_attributes(from, to, &m);
        list.push(Copied::new(from, &m));
        self.tell(false);
        Ok(true)
    }

    /// Whole, by another program.
    fn copy_phone(&mut self, from: &Path, to: &Path, size: u64) -> Result<(), Fault> {
        let start = self.progress.bytes;
        let ctl = self.ctl;
        let whole = phone::copy(from, to, |n| {
            self.progress.bytes = start + n.min(size);
            self.tell(false);
            !ctl.is_cancelled()
        })?;
        if whole { Ok(()) } else { Err(Fault::Stop(Stop::Cancelled)) }
    }

    /// Something made here, for a phone.
    pub fn send_to_phone(&mut self, near: &Path, at: PathBuf) -> R {
        self.copy_phone(near, &at, 0).map_err(|e| match e {
            Fault::Io(e) => Stop::Failed(about(&at, &e)),
            Fault::Stop(s) => s,
        })?;
        self.steps.push(Step::Created(at.clone()));
        self.results.push(at);
        Ok(())
    }

    fn copy_file(&mut self, from: &Path, to: &Path, meta: &fs::Metadata) -> Result<(), Fault> {
        if remote::is_phone(from) || remote::is_phone(to) {
            return self.copy_phone(from, to, meta.size());
        }
        // Without waiting: it could have just become a pipe.
        let mut src = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(from)?;
        if !src.metadata()?.is_file() {
            return Err(Fault::Io(io::Error::from_raw_os_error(libc::EOPNOTSUPP)));
        }
        let mut dst = File::options().write(true).create_new(true).mode(0o600).open(to)?;
        // SAFETY: both descriptors are open, and FICLONE only takes the second one.
        if unsafe { libc::ioctl(dst.as_raw_fd(), libc::FICLONE as _, src.as_raw_fd()) } == 0 {
            return Ok(());
        }
        let start = self.progress.bytes;
        let size = src.metadata()?.len();
        let mut buf = vec![0u8; BLOCK];
        let mut at = 0u64;
        loop {
            // Holes are not read nor written, so a virtual disk doesn't grow.
            // SAFETY: the descriptor is open. If the disk doesn't know about holes, there are none.
            let data = unsafe { libc::lseek(src.as_raw_fd(), at as i64, libc::SEEK_DATA) };
            if data < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ENXIO) {
                // Only a hole until the end; what was added since then, too.
                at = at.max(size);
                break;
            }
            if data > at as i64 {
                at = data as u64;
            }
            src.seek(SeekFrom::Start(at))?;
            dst.seek(SeekFrom::Start(at))?;
            // SAFETY: as above.
            let hole = unsafe { libc::lseek(src.as_raw_fd(), at as i64, libc::SEEK_HOLE) };
            src.seek(SeekFrom::Start(at))?;
            let end = if hole > at as i64 { hole as u64 } else { u64::MAX };
            let mut finished = false;
            while at < end {
                self.ctl.check().map_err(Fault::Stop)?;
                let want = (end - at).min(BLOCK as u64) as usize;
                let n = match src.read(&mut buf[..want]) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    r => r?,
                };
                if n == 0 {
                    finished = true;
                    break;
                }
                dst.write_all(&buf[..n])?;
                at += n as u64;
                // Without this, memory fills first and the progress lies.
                if at / (16 << 20) != (at - n as u64) / (16 << 20) {
                    // SAFETY: the descriptor is open; it is only a hint.
                    unsafe { libc::sync_file_range(dst.as_raw_fd(), 0, 0, libc::SYNC_FILE_RANGE_WRITE) };
                }
                self.progress.bytes = start + at.min(meta.size());
                self.tell(false);
            }
            if finished {
                break;
            }
        }
        // A server does not know about lengths, but what was written is already all there is.
        match dst.set_len(at) {
            Err(_) if remote::is_remote(to) => {}
            r => r?,
        }
        close(dst)?;
        if remote::is_remote(to) && fs::symlink_metadata(to)?.len() != at {
            return Err(Fault::Io(io::Error::from_raw_os_error(libc::EIO)));
        }
        Ok(())
    }

    /// Deletes the originals of what was moved to another disk.
    fn delete_moved(&mut self) -> R {
        let lists = std::mem::take(&mut self.pending);
        if lists.is_empty() {
            return Ok(());
        }
        self.phase("flush");
        let mut flushed = std::collections::HashSet::new();
        for dir in lists.iter().filter_map(|l| l.copy_in.as_ref()) {
            let done = fs::metadata(dir).and_then(|m| if flushed.insert(m.dev()) { disk::flush(dir) } else { Ok(()) });
            if let Err(e) = done {
                return Err(Stop::Failed(format!("el disco no confirma la copia ({}); los originales se conservan", why(&e))));
            }
        }
        for Pending { copy_in, originals: list } in lists {
            let Some(_) = copy_in else {
                for c in list.iter().filter(|c| fs::remove_dir(&c.path).is_ok()) {
                    self.steps.push(Step::RemovedDir(c.path.clone()));
                }
                continue;
            };
            let mut kept = None;
            for c in list.iter().rev() {
                let done = if !c.is_same() {
                    if !disk::exists(&c.path) {
                        continue;
                    }
                    Err("cambió mientras se copiaba".to_owned())
                } else if c.dir {
                    fs::remove_dir(&c.path).map_err(|e| why(&e))
                } else {
                    fs::remove_file(&c.path).map_err(|e| why(&e))
                };
                if let Err(e) = done {
                    kept.get_or_insert((c.path.clone(), e));
                }
            }
            if let Some((p, e)) = kept {
                let dir = list.last().is_some_and(|c| c.dir && c.path == p);
                let e = if dir { "la carpeta aún tiene cosas dentro".into() } else { e };
                self.notes.push(format!("«{}»: está copiado, pero el original se conserva: {e}", uri::name(&p)));
            }
        }
        Ok(())
    }

    pub fn trash(&mut self, paths: &[PathBuf]) -> R {
        let guard = disk::Guard::new();
        paths.iter().try_for_each(|p| guard.check(p)).map_err(Stop::Failed)?;
        self.progress.nfiles = paths.len() as u64;
        self.phase("work");
        for p in paths {
            self.ctl.check()?;
            self.on(p);
            match trash::put(p) {
                Ok(i) => self.steps.push(Step::Trashed(i)),
                Err(e) if e.kind() == io::ErrorKind::NotFound && !disk::exists(p) => self.skip(p, "ya no existe"),
                Err(_) if self.delete_all => self.delete_one(p)?,
                Err(e) => {
                    self.tell(true);
                    let a = (self.ask)(Question::NoTrash { path: p, error: why(&e) });
                    match a.choice {
                        Choice::Go => {
                            self.delete_all = a.all;
                            self.delete_one(p)?;
                        }
                        Choice::Skip => self.skipped += 1,
                        _ => return Err(Stop::Cancelled),
                    }
                }
            }
            self.progress.files += 1;
        }
        Ok(())
    }

    /// Deletes for good. The window has already asked.
    pub fn delete(&mut self, paths: &[PathBuf]) -> R {
        let guard = disk::Guard::new();
        paths.iter().try_for_each(|p| guard.check(p)).map_err(Stop::Failed)?;
        self.uses(paths.iter().map(|p| &**p));
        self.phase("count");
        for p in paths {
            self.count(p)?;
        }
        self.progress.total = 0;
        self.phase("work");
        for p in paths {
            let item = trash::item(p);
            self.delete_one(p)?;
            if let Some(i) = item {
                trash::forget(&i);
            }
        }
        Ok(())
    }

    fn delete_one(&mut self, p: &Path) -> R {
        self.ctl.check()?;
        self.on(p);
        let Ok(m) = fs::symlink_metadata(p) else { return Ok(()) };
        if !m.is_dir() {
            self.attempt(p, |_| match fs::remove_file(p) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Fault::Io(e)),
                _ => Ok(()),
            })?;
            self.progress.files += 1;
            return Ok(());
        }
        let skipped = self.skipped;
        let read = |_: &mut Self| {
            let read = || fs::read_dir(p)?.collect::<io::Result<Vec<_>>>();
            let mut list = read();
            // A folder of ours without write permission, such as those of some package caches.
            if m.mode() & 0o700 != 0o700 && m.uid() == disk::uid() {
                fs::set_permissions(p, fs::Permissions::from_mode(m.mode() & 0o777 | 0o700))?;
                list = read();
            }
            Ok(list?)
        };
        let Some(entries) = self.attempt(p, read)? else { return Ok(()) };
        for e in entries {
            self.delete_one(&e.path())?;
        }
        if self.skipped == skipped {
            self.attempt(p, |_| Ok(fs::remove_dir(p)?))?;
        }
        Ok(())
    }

    /// Takes things out of the trash can, to where they were.
    pub fn restore(&mut self, files: &[PathBuf]) -> R {
        let mut items = vec![];
        for f in files {
            let i = trash::item(f).ok_or_else(|| Stop::Failed(format!("«{}»: ya no está en la papelera", uri::name(f))))?;
            let Some(from) = i.from.clone() else {
                let name = uri::name(f);
                return Err(Stop::Failed(format!("{name}: no se sabe dónde estaba; arrástralo a una carpeta")));
            };
            items.push((i, from));
        }
        self.progress.nfiles = items.len() as u64;
        self.phase("work");
        for (i, from) in items {
            self.ctl.check()?;
            self.on(&from);
            if let Some(d) = from.parent()
                && self.attempt(d, |_| Ok(fs::create_dir_all(d)?))?.is_none()
            {
                continue;
            }
            let steps = self.steps.len();
            self.place(&i.file, from, true, true)?;
            // Undoing this means throwing it away again, not taking it to the inside of the can.
            for s in &mut self.steps[steps..] {
                if let Step::Moved { to, .. } = s {
                    *s = Step::Created(to.clone());
                }
            }
            self.delete_moved()?;
            trash::forget(&i);
        }
        Ok(())
    }

    /// Renames without moving. The names may swap with each other.
    pub fn rename(&mut self, pairs: &[(PathBuf, String)]) -> R {
        let mut plan = vec![];
        let guard = disk::Guard::new();
        for (from, name) in pairs {
            let name = disk::check_name(name).map_err(Stop::Failed)?;
            guard.check(from).map_err(Stop::Failed)?;
            fs::symlink_metadata(from).map_err(|e| Stop::Failed(about(from, &e)))?;
            let to = from.with_file_name(name);
            if to != *from {
                plan.push((from.clone(), to));
            }
            self.results.push(from.with_file_name(name));
        }
        let mut seen = std::collections::HashSet::new();
        let olds: std::collections::HashSet<_> = plan.iter().map(|p| p.0.clone()).collect();
        for (from, to) in &plan {
            let taken = Stop::Failed(format!("ya existe algo llamado «{}»", uri::name(to)));
            // On FAT, `foto` and `Foto` are the same file, which may still change its name.
            let same = |a: &Path, b: &Path| {
                let id = |p| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
                id(a) == id(b) && a.file_name().map(|n| n.to_ascii_lowercase()) == b.file_name().map(|n| n.to_ascii_lowercase())
            };
            if !seen.insert(to) || disk::exists(to) && !olds.contains(to) && !same(from, to) {
                return Err(taken);
            }
        }
        self.progress.nfiles = plan.len() as u64;
        self.phase("work");
        // If there are names to swap, everything goes first through a temporary one.
        let swap = plan.iter().any(|(_, to)| disk::exists(to));
        let mut done: Vec<(PathBuf, PathBuf)> = vec![];
        let mut run = || -> io::Result<()> {
            let mut from: Vec<PathBuf> = plan.iter().map(|p| p.0.clone()).collect();
            if swap {
                for f in &mut from {
                    let tmp = disk::temporary(f.parent().unwrap_or(Path::new("/")));
                    disk::rename_new(f, &tmp)?;
                    done.push((std::mem::replace(f, tmp.clone()), tmp));
                }
            }
            for (f, (_, to)) in from.into_iter().zip(&plan) {
                disk::rename_new(&f, to)?;
                done.push((f, to.clone()));
            }
            Ok(())
        };
        if let Err(e) = run() {
            // All or nothing.
            for (from, to) in done.iter().rev() {
                let _ = disk::rename_new(to, from);
            }
            let far = plan.first().filter(|p| remote::is_remote(&p.0));
            return Err(Stop::Failed(format!(
                "no se pudo cambiar el nombre: {}",
                far.map_or_else(|| why(&e), |p| remote::why(&p.0, &e))
            )));
        }
        self.steps.extend(plan.into_iter().map(|(from, to)| Step::Moved { from, to }));
        Ok(())
    }

    /// Leaves everything as it was before these steps.
    pub fn undo(&mut self, steps: &[Step]) -> R {
        // Consecutive moves go together, or names that were swapped could not go back.
        let is_rename = |s: &Step| matches!(s, Step::Moved { from, to } if from.parent() == to.parent());
        if steps.len() > 1 && steps.iter().all(is_rename) {
            let back = |s: &Step| match s {
                Step::Moved { from, to } => Some((to.clone(), from.file_name()?.to_str()?.to_owned())),
                _ => None,
            };
            if let Some(pairs) = steps.iter().map(back).collect::<Option<Vec<_>>>() {
                return self.rename(&pairs);
            }
        }
        for s in steps.iter().rev() {
            self.ctl.check()?;
            match s {
                Step::Created(p) => {
                    if disk::exists(p) {
                        self.trash(std::slice::from_ref(p))?;
                    }
                }
                Step::Moved { from, to } => {
                    if let Some(d) = from.parent() {
                        self.attempt(d, |_| Ok(fs::create_dir_all(d)?))?;
                    }
                    self.transfer_to(&[(to.clone(), from.clone())], true, "")?;
                }
                Step::Trashed(i) => self.restore(std::slice::from_ref(&i.file))?,
                Step::RemovedDir(p) => {
                    self.attempt(p, |_| Ok(fs::create_dir_all(p)?))?;
                    self.steps.push(Step::Created(p.clone()));
                }
                Step::Mode(p, mode) => {
                    let old = fs::metadata(p).map(|m| m.mode()).unwrap_or(*mode);
                    self.attempt(p, |_| Ok(fs::set_permissions(p, fs::Permissions::from_mode(mode & 0o7777))?))?;
                    self.steps.push(Step::Mode(p.clone(), old));
                }
            }
        }
        Ok(())
    }

    /// New folder, or new file with the contents of `like`.
    pub fn create(&mut self, at: &Path, like: Option<&Path>, dir: bool) -> R {
        let at = disk::free_name(at, dir, "");
        let parent = at.parent().unwrap_or(Path::new("/")).to_path_buf();
        if !dir && remote::is_phone(&at) {
            let near = crate::util::runtime_file(&format!("liminal-nuevo-{}", std::process::id()));
            let data =
                like.map_or(Ok(vec![]), fs::read).and_then(|d| fs::write(&near, d)).map_err(|e| Stop::Failed(about(&at, &e)));
            let done = data.and_then(|()| self.send_to_phone(&near, at));
            let _ = fs::remove_file(near);
            return done;
        }
        let done = if dir {
            fs::create_dir(&at)
        } else if let Some(like) = like {
            let temp = Temp(disk::temporary(&parent));
            fs::copy(like, &temp.0).and_then(|_| disk::rename_new(&temp.0, &at))
        } else {
            File::options().write(true).create_new(true).open(&at).map(drop)
        };
        done.map_err(|e| Stop::Failed(format!("no se pudo crear «{}»: {}", uri::name(&at), remote::why(&at, &e))))?;
        self.steps.push(Step::Created(at.clone()));
        self.results.push(at);
        Ok(())
    }

    /// Symbolic link to `p` in the folder `to`.
    pub fn link(&mut self, p: &Path, to: &Path) -> R {
        let name = p.file_name().ok_or_else(|| Stop::Failed("no se puede enlazar".into()))?;
        let at = disk::free_name(&to.join(name), p.is_dir(), "enlace");
        std::os::unix::fs::symlink(p, &at).map_err(|e| Stop::Failed(about(&at, &e)))?;
        self.steps.push(Step::Created(at.clone()));
        self.results.push(at);
        Ok(())
    }

    /// Changes permissions: sets the bits of `set` and removes those of `clear`.
    pub fn chmod(&mut self, paths: &[PathBuf], set: u32, clear: u32, inside: bool) -> R {
        self.phase("work");
        paths.iter().try_for_each(|p| self.chmod_one(p, set, clear, inside))
    }

    fn chmod_one(&mut self, p: &Path, set: u32, clear: u32, inside: bool) -> R {
        self.ctl.check()?;
        self.on(p);
        // Changing a link would change what it leads to, which may be anywhere.
        let Some(m) = self.attempt(p, |_| Ok(fs::symlink_metadata(p)?))? else { return Ok(()) };
        if m.is_symlink() {
            return Ok(());
        }
        let (mut new, old) = (m.mode() & 0o7777 & !clear | set, m.mode() & 0o7777);
        if m.is_dir() {
            // Without «execute», a folder that can be read can't be entered.
            new = new & !0o111 | (new & 0o444) >> 2;
        }
        if inside && m.is_file() {
            new = new & !0o111 | old & 0o111;
        }
        if new != old {
            let done = self.attempt(p, |_| Ok(fs::set_permissions(p, fs::Permissions::from_mode(new))?))?;
            if done.is_some() {
                self.steps.push(Step::Mode(p.into(), old));
            }
        }
        if inside && m.is_dir() {
            for e in fs::read_dir(p).into_iter().flatten().flatten() {
                self.chmod_one(&e.path(), set, clear, true)?;
            }
        }
        Ok(())
    }

    /// For the archives, which are written by another program.
    pub fn set_progress(&mut self, bytes: u64, total: u64) {
        (self.progress.bytes, self.progress.total) = (bytes.min(total), total);
        self.tell(false);
    }

    pub fn control(&self) -> &'a Control {
        self.ctl
    }

    /// Gives a finished temporary its final name, or another if it is taken.
    pub fn publish(&mut self, temp: &Path, mut at: PathBuf, dir: bool) -> R {
        loop {
            at = disk::free_name(&at, dir, "");
            match disk::rename_new(temp, &at) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(Stop::Failed(about(&at, &e))),
                Ok(()) => break,
            }
        }
        self.steps.push(Step::Created(at.clone()));
        self.results.push(at);
        Ok(())
    }
}

/// Runs `f` with a temporary that disappears whatever happens, unless it is renamed.
pub fn with_temporary<T>(dir: &Path, f: impl FnOnce(&Path) -> R<T>) -> R<T> {
    let temp = Temp(disk::temporary(dir));
    f(&temp.0)
}

/// Closes it listening to what it says: servers tell there that something could not be written.
fn close(f: File) -> io::Result<()> {
    use std::os::fd::IntoRawFd;
    // SAFETY: the descriptor is ours, and nobody else closes it.
    if unsafe { libc::close(f.into_raw_fd()) } != 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

enum Fault {
    Io(io::Error),
    Stop(Stop),
}

impl From<io::Error> for Fault {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

fn set_aside(p: &Path) -> io::Result<Aside> {
    match trash::put(p) {
        Ok(i) => Ok(Aside::Trashed(i)),
        Err(e) if e.kind() == io::ErrorKind::NotFound && !disk::exists(p) => Ok(Aside::Nothing),
        Err(_) => {
            let tmp = disk::temporary(p.parent().unwrap_or(Path::new("/")));
            disk::rename_new(p, &tmp).map(|()| Aside::Renamed(tmp))
        }
    }
}

fn put_back(a: Aside, to: &Path) {
    match a {
        Aside::Nothing => {}
        Aside::Trashed(i) => {
            if disk::rename_new(&i.file, to).is_ok() {
                trash::forget(&i);
            }
        }
        Aside::Renamed(p) => {
            let _ = disk::rename_new(&p, to);
        }
    }
}

/// Dates, permissions and extended attributes. What the destination can't keep is lost in silence, as
/// with any other program: FAT has none of them.
fn keep_attributes(from: &Path, to: &Path, m: &fs::Metadata) {
    let (Ok(a), Ok(b)) = (disk::c(from), disk::c(to)) else { return };
    let mut names = vec![0u8; 65536];
    // SAFETY: every buffer is given with its real size and the strings end in zero.
    unsafe {
        let n = libc::llistxattr(a.as_ptr(), names.as_mut_ptr().cast(), names.len());
        for name in names[..n.max(0) as usize].split(|&c| c == 0).filter(|n| !n.is_empty()) {
            let Ok(name) = std::ffi::CString::new(name) else { continue };
            let mut value = vec![0u8; 65536];
            let n = libc::lgetxattr(a.as_ptr(), name.as_ptr(), value.as_mut_ptr().cast(), value.len());
            if n >= 0 {
                libc::lsetxattr(b.as_ptr(), name.as_ptr(), value.as_ptr().cast(), n as usize, 0);
            }
        }
        if !m.is_symlink() {
            // Special bits only make sense with the same owner.
            let mask = if m.uid() == disk::uid() { 0o7777 } else { 0o777 };
            libc::chmod(b.as_ptr(), m.mode() & mask);
        }
        let times = [
            libc::timespec { tv_sec: m.atime(), tv_nsec: m.atime_nsec() },
            libc::timespec { tv_sec: m.mtime(), tv_nsec: m.mtime_nsec() },
        ];
        libc::utimensat(libc::AT_FDCWD, b.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW);
    }
}
