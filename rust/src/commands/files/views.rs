//! The folders that are open in the window, always up to date.
//!
//! Each file has a number that doesn't change while its folder is open. The window keeps the files by
//! number, so sorting or filtering twenty thousand of them only sends a list of numbers.
use super::{
    Out, disk,
    list::{self, Entry, Sort},
    mime, remote, trash, uri,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    Folder(PathBuf),
    Trash,
    Recent,
    Search(PathBuf, Vec<String>),
}

struct View {
    /// Changes with each folder: what arrives late from the previous one is discarded.
    turn: u64,
    source: Source,
    entries: Vec<Entry>,
    next: u32,
    sort: Sort,
    ready: bool,
}

pub struct Views {
    out: Arc<Out>,
    views: Mutex<HashMap<u64, View>>,
    types: Mutex<HashSet<String>>,
    notify: i32,
    watched: Mutex<HashMap<i32, Vec<u64>>>,
}

/// How much is sent in each line: the window reads one without missing a frame.
const CHUNK: usize = 1000;
const FIRST: usize = 300;
/// A search with more results than this is of no use to anyone.
const MOST_FOUND: usize = 5000;

const EVENTS: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_CLOSE_WRITE
    | libc::IN_MODIFY
    | libc::IN_ATTRIB
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF
    | libc::IN_ONLYDIR;

impl Views {
    pub fn new(out: Arc<Out>) -> Arc<Self> {
        // SAFETY: it only creates a descriptor.
        let notify = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        let me =
            Arc::new(Self { out, views: Default::default(), types: Default::default(), notify, watched: Default::default() });
        if notify >= 0 {
            let other = me.clone();
            std::thread::spawn(move || other.watch());
        }
        me
    }

    fn views(&self) -> MutexGuard<'_, HashMap<u64, View>> {
        self.views.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Opens a folder in a view, in its own thread: a network disk may take long.
    pub fn open(self: &Arc<Self>, id: u64, turn: u64, source: Source, sort: Sort) {
        self.forget(id);
        let view = View { turn, source: source.clone(), entries: vec![], next: 0, sort, ready: false };
        self.views().insert(id, view);
        let me = self.clone();
        std::thread::spawn(move || {
            let result = me.fill(id, turn, &source);
            me.finish(id, turn, result);
        });
    }

    pub fn close(&self, id: u64) {
        self.forget(id);
        self.views().remove(&id);
    }

    fn is_current(&self, id: u64, turn: u64) -> bool {
        self.views().get(&id).is_some_and(|v| v.turn == turn)
    }

    fn fill(&self, id: u64, turn: u64, source: &Source) -> Result<(), String> {
        let start = Instant::now();
        let mut pause = Duration::from_millis(200);
        let mut batch: Vec<Entry> = vec![];
        let mut found = 0;
        let mut flush = |batch: &mut Vec<Entry>, last: bool| -> bool {
            let mut views = self.views();
            let Some(v) = views.get_mut(&id).filter(|v| v.turn == turn) else { return false };
            for mut e in batch.drain(..) {
                e.id = v.next;
                v.next += 1;
                v.entries.push(e);
            }
            // Whoever waits sees something; whoever doesn't, sees it once and in order.
            if !last && start.elapsed() > pause {
                pause = start.elapsed() + Duration::from_millis(400);
                let from = found;
                found = v.entries.len();
                self.send_rows(id, turn, &v.entries[from..]);
                self.send_order(id, v);
            }
            if last {
                let rows = &v.entries[found..];
                let place: HashMap<u32, usize> = v.sort.apply(&v.entries).into_iter().enumerate().map(|(i, e)| (e, i)).collect();
                let mut rows: Vec<&Entry> = rows.iter().collect();
                rows.sort_by_key(|e| place.get(&e.id).copied().unwrap_or(usize::MAX));
                let (first, rest) = rows.split_at(rows.len().min(FIRST));
                self.send_refs(id, turn, first);
                self.send_order(id, v);
                rest.chunks(CHUNK).for_each(|c| self.send_refs(id, turn, c));
                v.ready = true;
            }
            true
        };
        let mut last = Instant::now();
        let mut add = |batch: &mut Vec<Entry>, e: Entry, flush: &mut dyn FnMut(&mut Vec<Entry>, bool) -> bool| {
            batch.push(e);
            if last.elapsed() < Duration::from_millis(50) {
                return true;
            }
            last = Instant::now();
            flush(batch, false)
        };
        match source {
            Source::Folder(dir) => {
                let flight = remote::enter([dir]);
                if remote::is_remote(dir) {
                    // Where one is, at once; the rest, when the server answers.
                    self.out.send(json!({ "ev": "folder", "view": id, "turn": turn, "head": list::place(dir) }));
                }
                self.out.send(json!({ "ev": "folder", "view": id, "turn": turn, "head": list::header(dir) }));
                // Before reading it, so that nothing is lost in between.
                self.follow(id, dir);
                list::read(dir, |e| {
                    flight.alive();
                    add(&mut batch, e, &mut flush)
                })
                .map_err(|e| remote::why(dir, &e))?;
            }
            Source::Trash => {
                for d in trash::folders() {
                    self.follow(id, &d);
                }
                batch = trash::list().into_iter().filter_map(|i| Entry::from_trash(i).ok()).collect();
            }
            Source::Recent => batch = list::recent(),
            Source::Search(dir, words) => {
                let hidden = self.views().get(&id).is_some_and(|v| v.sort.hidden);
                let mut total = 0;
                let each = |e| {
                    total += 1;
                    add(&mut batch, e, &mut flush) && total < MOST_FOUND
                };
                let flight = remote::enter([dir]);
                let going = || {
                    flight.alive();
                    self.is_current(id, turn)
                };
                list::search(dir, words, hidden, each, going);
            }
        }
        flush(&mut batch, true);
        Ok(())
    }

    fn finish(&self, id: u64, turn: u64, result: Result<(), String>) {
        if !self.is_current(id, turn) {
            return;
        }
        let error = result.err();
        if error.is_some() {
            self.forget(id);
        }
        self.out.send(json!({ "ev": "listed", "view": id, "turn": turn, "error": error.as_deref().map(crate::util::readable) }));
    }

    fn send_rows(&self, id: u64, turn: u64, rows: &[Entry]) {
        for c in rows.chunks(CHUNK) {
            self.send_refs(id, turn, &c.iter().collect::<Vec<_>>());
        }
    }

    fn send_refs(&self, id: u64, turn: u64, rows: &[&Entry]) {
        if rows.is_empty() {
            return;
        }
        self.send_types(rows.iter().map(|e| e.mime.clone()));
        let rows: Vec<Value> = rows.iter().map(|e| e.json()).collect();
        self.out.send(json!({ "ev": "rows", "view": id, "turn": turn, "rows": rows }));
    }

    pub fn send_types(&self, types: impl Iterator<Item = String>) {
        let new = mime::news(types, &mut self.types.lock().unwrap_or_else(|e| e.into_inner()));
        if !new.is_empty() {
            self.out.send(json!({ "ev": "types", "types": new }));
        }
    }

    fn send_order(&self, id: u64, v: &View) {
        self.out
            .send(json!({ "ev": "order", "view": id, "turn": v.turn, "ids": v.sort.apply(&v.entries), "all": v.entries.len() }));
    }

    pub fn sort(&self, id: u64, sort: Sort) {
        if let Some(v) = self.views().get_mut(&id) {
            v.sort = sort;
            self.send_order(id, v);
        }
    }

    /// Reads again what doesn't warn when it changes.
    pub fn refresh_trash(self: &Arc<Self>) {
        let list: Vec<_> = self.views().iter().filter(|(_, v)| v.source == Source::Trash).map(|(i, _)| *i).collect();
        for id in list {
            self.reread(id);
        }
    }

    fn follow(&self, id: u64, dir: &Path) {
        let Ok(p) = disk::c(dir) else { return };
        // SAFETY: the string ends in zero and the descriptor is ours.
        let wd = unsafe { libc::inotify_add_watch(self.notify, p.as_ptr(), EVENTS) };
        if wd >= 0 {
            let mut w = self.watched.lock().unwrap_or_else(|e| e.into_inner());
            let ids = w.entry(wd).or_default();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }

    fn forget(&self, id: u64) {
        let mut w = self.watched.lock().unwrap_or_else(|e| e.into_inner());
        w.retain(|wd, ids| {
            ids.retain(|i| *i != id);
            if ids.is_empty() {
                // SAFETY: the descriptor is ours; if the folder no longer exists, it only fails.
                unsafe { libc::inotify_rm_watch(self.notify, *wd) };
            }
            !ids.is_empty()
        });
    }

    fn watch(self: Arc<Self>) {
        let mut changes: HashMap<u64, Change> = HashMap::new();
        let mut since: Option<Instant> = None;
        loop {
            let mut fd = libc::pollfd { fd: self.notify, events: libc::POLLIN, revents: 0 };
            // Grouped: extracting an archive makes thousands of changes.
            let wait = since.map_or(-1, |s| if s.elapsed() > Duration::from_millis(400) { 0 } else { 80 });
            // SAFETY: `fd` is valid for the only entry announced.
            let n = unsafe { libc::poll(&mut fd, 1, wait) };
            if n > 0 && wait != 0 {
                self.read_events(&mut changes);
                since.get_or_insert_with(Instant::now);
                continue;
            }
            since = None;
            for (id, c) in changes.drain() {
                self.apply(id, c);
            }
        }
    }

    fn read_events(&self, changes: &mut HashMap<u64, Change>) {
        const HEAD: usize = size_of::<libc::inotify_event>();
        let mut buf = [0u8; 65536];
        // SAFETY: the buffer is given with its size.
        let n = unsafe { libc::read(self.notify, buf.as_mut_ptr().cast(), buf.len()) };
        let mut data = &buf[..n.max(0) as usize];
        while data.len() >= HEAD {
            // SAFETY: there are enough bytes, and it is read without assuming that they are aligned.
            let e: libc::inotify_event = unsafe { std::ptr::read_unaligned(data.as_ptr().cast()) };
            let end = (HEAD + e.len as usize).min(data.len());
            let name = data[HEAD..end].split(|&b| b == 0).next().unwrap_or_default();
            let watched = self.watched.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<u64> = match e.mask & libc::IN_Q_OVERFLOW {
                0 => watched.get(&e.wd).cloned().unwrap_or_default(),
                _ => watched.values().flatten().copied().collect(),
            };
            drop(watched);
            for id in ids {
                let c = changes.entry(id).or_default();
                c.all |= e.mask & libc::IN_Q_OVERFLOW != 0;
                c.gone |= e.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_UNMOUNT) != 0;
                if !name.is_empty() {
                    c.names.insert(OsStr::from_bytes(name).to_owned());
                }
            }
            data = &data[end..];
        }
    }

    fn apply(self: &Arc<Self>, id: u64, c: Change) {
        let Some((source, turn, ready)) = self.views().get(&id).map(|v| (v.source.clone(), v.turn, v.ready)) else { return };
        let dir = match source {
            Source::Folder(d) => d,
            Source::Trash => return self.reread(id),
            _ => return,
        };
        // From here on the disk is asked, and a server may not answer: never while the others wait for the views, nor in
        // the thread that listens to the changes of all of them.
        if remote::is_remote(&dir) {
            let me = self.clone();
            std::thread::spawn(move || me.change(id, turn, ready, &dir, c));
        } else {
            self.change(id, turn, ready, &dir, c);
        }
    }

    fn change(self: &Arc<Self>, id: u64, turn: u64, ready: bool, dir: &PathBuf, c: Change) {
        let _flight = remote::enter([dir]);
        if c.gone && !dir.is_dir() {
            self.out.send(json!({ "ev": "gone", "view": id, "turn": turn, "near": near(dir) }));
            return;
        }
        if c.all {
            return self.reread(id);
        }
        // Still reading: it will be looked at again when it ends.
        if !ready {
            let me = self.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                me.apply(id, c);
            });
            return;
        }
        let new = c.names.into_iter().filter(|n| !disk::is_busy_temporary(n)).map(|n| {
            let path = dir.join(&n);
            let e = Entry::read(path.clone(), &n).ok();
            (path, e)
        });
        let new = new.collect();
        if let Some(v) = self.views().get_mut(&id).filter(|v| v.turn == turn) {
            self.update(id, v, new);
        }
    }

    /// After a task: what the kernel does not say of the folders that are seen from outside (how many things they
    /// have) and of the files of a search. `renamed` takes in the search the place of the old name.
    pub fn touch(&self, paths: &HashSet<PathBuf>, renamed: &[PathBuf]) {
        let mut seen: Vec<(u64, u64, bool, Vec<PathBuf>)> = vec![];
        for (id, v) in self.views().iter().filter(|(_, v)| v.ready) {
            let search = match &v.source {
                Source::Folder(_) => false,
                Source::Trash => continue,
                Source::Recent | Source::Search(..) => true,
            };
            let here = v.entries.iter().filter(|e| paths.contains(&e.path)).map(|e| e.path.clone());
            seen.push((*id, v.turn, search, here.collect()));
        }
        for (id, turn, search, here) in seen {
            let read = |p: &Path| p.file_name().and_then(|n| Entry::read(p.into(), n).ok());
            let mut new: HashMap<_, _> = here.into_iter().map(|p| (p.clone(), read(&p))).collect();
            if search && new.values().any(Option::is_none) {
                new.extend(renamed.iter().map(|p| {
                    let mut e = read(p);
                    e.iter_mut().for_each(|e| e.place = true);
                    (p.clone(), e)
                }));
            }
            if let Some(v) = self.views().get_mut(&id).filter(|v| v.turn == turn) {
                self.update(id, v, new);
            }
        }
    }

    /// Puts each file as it is now; without it, it is removed.
    fn update(&self, id: u64, v: &mut View, new: HashMap<PathBuf, Option<Entry>>) {
        if new.is_empty() {
            return;
        }
        let mut gone = vec![];
        let mut rows = vec![];
        let mut new = new;
        v.entries.retain_mut(|old| match new.remove(&old.path) {
            None => true,
            Some(None) => {
                gone.push(old.id);
                false
            }
            Some(Some(mut e)) => {
                (e.id, e.place) = (old.id, old.place);
                *old = e;
                rows.push(old.clone());
                true
            }
        });
        for mut e in new.into_values().flatten() {
            e.id = v.next;
            v.next += 1;
            rows.push(e.clone());
            v.entries.push(e);
        }
        self.send_rows(id, v.turn, &rows);
        if !gone.is_empty() {
            self.out.send(json!({ "ev": "removed", "view": id, "turn": v.turn, "ids": gone }));
        }
        self.send_order(id, v);
    }

    /// Reads everything again, keeping the number of what was already there.
    pub fn reread(self: &Arc<Self>, id: u64) {
        let me = self.clone();
        std::thread::spawn(move || {
            let Some((source, turn)) = me.views().get(&id).map(|v| (v.source.clone(), v.turn)) else { return };
            let mut now = vec![];
            let _flight = if let Source::Folder(d) = &source { Some(remote::enter([d])) } else { None };
            let ok = match &source {
                Source::Folder(d) => list::read(d, |e| {
                    now.push(e);
                    true
                })
                .is_ok(),
                Source::Trash => {
                    trash::folders().iter().for_each(|d| me.follow(id, d));
                    now = trash::list().into_iter().filter_map(|i| Entry::from_trash(i).ok()).collect();
                    true
                }
                Source::Recent => {
                    now = list::recent();
                    true
                }
                Source::Search(..) => false,
            };
            let mut views = me.views();
            let Some(v) = views.get_mut(&id).filter(|v| ok && v.turn == turn && v.ready) else { return };
            let mut new: HashMap<PathBuf, Option<Entry>> = v.entries.iter().map(|e| (e.path.clone(), None)).collect();
            new.extend(now.into_iter().map(|e| (e.path.clone(), Some(e))));
            me.update(id, v, new);
        });
    }

    pub fn count(&self, dir: &Path) -> Option<usize> {
        let hidden = |e: &fs::DirEntry| e.file_name().as_bytes().starts_with(b".");
        Some(fs::read_dir(dir).ok()?.flatten().filter(|e| !hidden(e)).count())
    }
}

#[derive(Default)]
struct Change {
    names: HashSet<OsString>,
    all: bool,
    gone: bool,
}

/// The nearest folder that still exists.
fn near(p: &Path) -> String {
    uri::of(p.ancestors().find(|a| a.is_dir()).unwrap_or(Path::new("/")))
}
