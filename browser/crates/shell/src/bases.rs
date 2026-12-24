//! The databases of the pages (`indexedDB`). Each origin has a thread of its own that keeps them, so that neither the
//! window nor another origin waits for it. In memory there are the keys; the values stay in the file.
//!
//! The file only grows, one transaction after another: one that was left half written when the power went out is not
//! there. When there is too much that is no longer of use, it is written again.
use crate::{service::lock, store::make_folder};
use lb_page::{
    data::{Index, News, Order, Range, Row, Scan, Store, Work},
    protocol::ToPage,
    wire,
    wire::{Blob, Wire},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    fs::{File, OpenOptions},
    io,
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};

/// Of one origin.
const MAX_ORIGIN: usize = 128 << 20;
/// Of all of them, in the disk.
const MAX_DISK: u64 = 2 << 30;
/// What they take in memory among all: the keys, what is not in the disk yet and what is never going to be.
const MAX_MEMORY: usize = 256 << 20;
/// What pages have asked for and nobody has looked at yet.
const MAX_QUEUED: usize = 128 << 20;
const MAX_ANSWER: usize = 8 << 20;
const MAX_KEY: usize = 64 << 10;
const MAX_NAME: usize = 1 << 10;
const MAX_BASES: usize = 100;
const MAX_STORES: usize = 1000;
/// Connections and transactions of one database at the same time.
const MAX_OPEN: usize = 5000;
/// What each entry takes besides its bytes, more or less.
const ENTRY: usize = 100;
const HEAD: &[u8] = b"liminal-base 1\n";

type Key = Arc<[u8]>;
type Reply = Arc<dyn Fn(ToPage) + Send + Sync>;

static MEMORY: AtomicUsize = AtomicUsize::new(0);

/// A piece of the memory of all. It is given back when it goes.
#[derive(Debug)]
struct Weight(usize);
impl Weight {
    fn new(n: usize) -> Option<Self> {
        let w = Self(n);
        (MEMORY.fetch_add(n, Ordering::Relaxed) + n <= MAX_MEMORY).then_some(w)
    }
}
impl Drop for Weight {
    fn drop(&mut self) {
        MEMORY.fetch_sub(self.0, Ordering::Relaxed);
    }
}

#[derive(Debug)]
enum Value {
    Memory(Blob, #[allow(dead_code)] Weight),
    File(u64, u32),
}

#[derive(Debug)]
struct Record {
    value: Value,
    entries: Vec<(String, Key)>,
    #[allow(dead_code)]
    weight: Weight,
    size: usize,
}

#[derive(Debug)]
struct Shelf {
    path: String,
    numbers: bool,
    next: u64,
    records: BTreeMap<Key, Record>,
    indexes: BTreeMap<String, Indexed>,
    size: usize,
}

#[derive(Debug)]
struct Indexed {
    about: Index,
    all: BTreeSet<(Key, Key)>,
}

impl Shelf {
    fn new(path: String, numbers: bool) -> Self {
        Self {
            path,
            numbers,
            next: 1,
            records: BTreeMap::new(),
            indexes: BTreeMap::new(),
            size: 0,
        }
    }

    /// Changes one and gives the one that there was.
    fn set(&mut self, key: &Key, new: Option<Record>) -> Option<Record> {
        let old = self.records.remove(key);
        if let Some(o) = &old {
            self.size -= o.size;
            for (name, k) in &o.entries {
                if let Some(i) = self.indexes.get_mut(name) {
                    i.all.remove(&(k.clone(), key.clone()));
                }
            }
        }
        if let Some(n) = new {
            self.size += n.size;
            for (name, k) in &n.entries {
                if let Some(i) = self.indexes.get_mut(name) {
                    i.all.insert((k.clone(), key.clone()));
                }
            }
            self.records.insert(key.clone(), n);
        }
        old
    }

    /// Whether another record has already that key in an index that does not repeat them.
    fn clashes(&self, name: &str, k: &Key, main: &Key) -> bool {
        self.indexes.get(name).is_some_and(|i| {
            i.about.unique
                && i.all
                    .range((k.clone(), Key::from([]))..)
                    .take_while(|e| e.0 == *k)
                    .any(|e| e.1 != *main)
        })
    }
}

/// How to leave it as it was.
enum Undo {
    Record(String, Key, Option<Record>),
    Shelf(String, Option<Shelf>),
    Index(String, String, Option<Indexed>),
    Next(String, u64),
}

/// What will have to be written.
enum Step {
    Put(String, Key),
    Remove(String, Key),
    Clear(String),
    Next(String),
    Work(Work),
}

wire! {
    /// What is in the file. A transaction is a list of them.
    #[derive(Debug)]
    pub enum Change {
        Name { name: String },
        Version { version: u64 },
        Put { store: String, key: Blob, entries: Vec<(String, Blob)>, value: Blob },
        Remove { store: String, key: Blob },
        Clear { store: String },
        Next { store: String, next: u64 },
        Work { work: Work },
    }
}

struct Transaction {
    who: Who,
    id: u64,
    stores: Vec<String>,
    write: bool,
    /// It changes the version, and this was the one before.
    from: Option<u64>,
    queue: VecDeque<(u64, Work)>,
    commit: bool,
    undo: Vec<Undo>,
    steps: Vec<Step>,
}

impl Transaction {
    fn meets(&self, o: &Self) -> bool {
        let both = || self.stores.iter().any(|s| o.stores.contains(s));
        self.from.is_some() || o.from.is_some() || (self.write || o.write) && both()
    }
}

/// Whoever speaks: its document, and the number that this one gives to the connection.
type Who = (u64, u64);

struct Wait {
    who: Who,
    /// `Err`: to delete it.
    version: Result<Option<u64>, ()>,
    /// Those that have been told and have not said that they have heard.
    told: Option<Vec<Who>>,
}

#[derive(Default)]
struct Base {
    version: u64,
    shelves: BTreeMap<String, Shelf>,
    file: Option<(PathBuf, File)>,
    size: u64,
    /// `true`: it closes when it finishes what it has begun.
    open: Vec<(Who, bool)>,
    waits: VecDeque<Wait>,
    running: Vec<Transaction>,
}

/// The same for bytes that only have to be told apart from those of a cut.
fn sum(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn key(b: &Blob) -> Key {
    Key::from(&b.0[..])
}
fn blob(k: &[u8]) -> Blob {
    Blob(Arc::new(k.to_vec()))
}
/// The first one that goes after `k`.
fn after(k: &[u8]) -> Key {
    [k, &[0]].concat().into()
}
/// From where to where, the second one out.
fn limits(r: &Range) -> (Key, Option<Key>) {
    let edge = |b: &Blob, over: bool| if over { after(&b.0) } else { key(b) };
    (
        r.low
            .as_ref()
            .map_or(Key::from([]), |b| edge(b, r.low_open)),
        r.high.as_ref().map(|b| edge(b, !r.high_open)),
    )
}

/// A key that is a number, as `web/base.rs` writes them.
fn number_key(n: u64) -> Key {
    let bits = (n as f64).to_bits() | 1 << 63;
    [&[lb_page::data::NUMBER][..], &bits.to_be_bytes()]
        .concat()
        .into()
}
fn number_of(k: &[u8]) -> Option<f64> {
    let b: [u8; 8] = k.strip_prefix(&[lb_page::data::NUMBER])?.try_into().ok()?;
    let bits = u64::from_be_bytes(b);
    (bits >> 63 == 1).then(|| f64::from_bits(bits & !(1 << 63)))
}

const LAST: u64 = 1 << 53;

impl Base {
    fn live(&self) -> usize {
        self.shelves.values().map(|s| s.size).sum()
    }

    fn describe(&self) -> Vec<Store> {
        let about = |(name, s): (&String, &Shelf)| Store {
            name: name.clone(),
            path: s.path.clone(),
            numbers: s.numbers,
            indexes: s.indexes.values().map(|i| i.about.clone()).collect(),
        };
        self.shelves.iter().map(about).collect()
    }

    fn read(&self, v: &Value) -> io::Result<Blob> {
        match (v, &self.file) {
            (Value::Memory(b, _), _) => Ok(b.clone()),
            (Value::File(at, n), Some((_, f))) => {
                let mut b = vec![0; *n as usize];
                f.read_exact_at(&mut b, *at)?;
                Ok(Blob(b.into()))
            }
            _ => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// Does one thing. `Err` is the name of the error that the page sees.
    fn work(
        &mut self,
        t: &mut Transaction,
        id: u64,
        w: Work,
        room: usize,
    ) -> Result<News, &'static str> {
        const GONE: &str = "NotFoundError";
        const FULL: &str = "QuotaExceededError";
        let (changes, big) = match &w {
            Work::Scan { .. } | Work::Count { .. } => (false, false),
            Work::Put { .. } | Work::Remove { .. } => (true, false),
            _ => (true, true),
        };
        let its = match &w {
            Work::Put { store, .. }
            | Work::Scan { store, .. }
            | Work::Count { store, .. }
            | Work::Remove { store, .. }
            | Work::NewIndex { store, .. }
            | Work::DropIndex { store, .. }
            | Work::Fill { store, .. } => Some(store.clone()),
            Work::NewStore { .. } | Work::DropStore { .. } => None,
        };
        let allowed = |s: &String| t.from.is_some() || t.stores.contains(s);
        if changes && !t.write || big && t.from.is_none() || !its.as_ref().is_none_or(allowed) {
            return Err("InvalidStateError");
        }
        let done = Ok(News::Done { request: id });
        let live = self.live();
        let shelf = match &its {
            Some(s) => Some(self.shelves.get_mut(s).ok_or(GONE)?),
            None => None,
        };
        let Some(shelf) = shelf else {
            match w {
                Work::NewStore { store } => {
                    let long = store.name.len() > MAX_NAME || store.path.len() > MAX_KEY;
                    if self.shelves.contains_key(&store.name) {
                        return Err("ConstraintError");
                    }
                    if long || self.shelves.len() >= MAX_STORES {
                        return Err(FULL);
                    }
                    let new = Shelf::new(store.path.clone(), store.numbers);
                    self.shelves.insert(store.name.clone(), new);
                    t.undo.push(Undo::Shelf(store.name.clone(), None));
                    t.steps.push(Step::Work(Work::NewStore { store }));
                }
                Work::DropStore { name } => {
                    let old = self.shelves.remove(&name).ok_or(GONE)?;
                    t.undo.push(Undo::Shelf(name.clone(), Some(old)));
                    t.steps.push(Step::Work(Work::DropStore { name }));
                }
                _ => {}
            }
            return done;
        };
        match w {
            Work::Put {
                store,
                key: given,
                value,
                entries,
                add,
            } => {
                let main = match &given {
                    Some(k) => key(k),
                    None if !shelf.numbers || shelf.next > LAST => return Err("ConstraintError"),
                    None => number_key(shelf.next),
                };
                if add && shelf.records.contains_key(&main) {
                    return Err("ConstraintError");
                }
                let entries: Vec<(String, Key)> = entries
                    .into_iter()
                    .filter(|e| shelf.indexes.contains_key(&e.0))
                    .map(|(n, k)| {
                        (
                            n,
                            if k.0.is_empty() {
                                main.clone()
                            } else {
                                key(&k)
                            },
                        )
                    })
                    .collect();
                if entries.iter().any(|(n, k)| shelf.clashes(n, k, &main)) {
                    return Err("ConstraintError");
                }
                let around: usize = entries.iter().map(|e| e.1.len() + ENTRY).sum();
                let around = around + main.len() + ENTRY;
                if entries.iter().any(|e| e.1.len() > MAX_KEY) || main.len() > MAX_KEY {
                    return Err("DataError");
                }
                let size = value.0.len() + around;
                let before = shelf.records.get(&main).map_or(0, |r| r.size);
                if live + size > room + before {
                    return Err(FULL);
                }
                let held = Weight::new(value.0.len()).ok_or(FULL)?;
                let new = Record {
                    weight: Weight::new(around).ok_or(FULL)?,
                    value: Value::Memory(value, held),
                    entries,
                    size,
                };
                if shelf.numbers
                    && let Some(n) = number_of(&main).filter(|n| *n >= shelf.next as f64)
                {
                    t.undo.push(Undo::Next(store.clone(), shelf.next));
                    t.steps.push(Step::Next(store.clone()));
                    shelf.next = n.min(LAST as f64) as u64 + 1;
                }
                let old = shelf.set(&main, Some(new));
                t.undo.push(Undo::Record(store.clone(), main.clone(), old));
                t.steps.push(Step::Put(store, main.clone()));
                return Ok(News::Key {
                    request: id,
                    key: blob(&main),
                });
            }
            Work::Remove { store, range } => {
                if range == Range::default() {
                    let mut empty = Shelf::new(shelf.path.clone(), shelf.numbers);
                    empty.next = shelf.next;
                    for (n, i) in &shelf.indexes {
                        let about = i.about.clone();
                        let all = BTreeSet::new();
                        empty.indexes.insert(n.clone(), Indexed { about, all });
                    }
                    let old = std::mem::replace(shelf, empty);
                    t.undo.push(Undo::Shelf(store.clone(), Some(old)));
                    t.steps.push(Step::Clear(store));
                    return done;
                }
                let (low, high) = limits(&range);
                let all: Vec<Key> = shelf
                    .records
                    .range(low..)
                    .map(|r| r.0)
                    .take_while(|k| high.as_ref().is_none_or(|h| *k < h))
                    .cloned()
                    .collect();
                for k in all {
                    let old = shelf.set(&k, None);
                    t.undo.push(Undo::Record(store.clone(), k.clone(), old));
                    t.steps.push(Step::Remove(store.clone(), k));
                }
            }
            Work::Count { index, range, .. } => {
                let (low, high) = limits(&range);
                let inside = |k: &Key| high.as_ref().is_none_or(|h| k < h);
                let count = match index {
                    None => shelf
                        .records
                        .range(low..)
                        .take_while(|r| inside(r.0))
                        .count(),
                    Some(i) => {
                        let i = shelf.indexes.get(&i).ok_or(GONE)?;
                        i.all
                            .range((low, Key::from([]))..)
                            .take_while(|e| inside(&e.0))
                            .count()
                    }
                };
                return Ok(News::Count {
                    request: id,
                    count: count as u64,
                });
            }
            Work::Scan { store, scan } => {
                let shelf = self.shelves.get(&store).ok_or(GONE)?;
                let mut found = look(shelf, &scan).ok_or(GONE)?;
                let (mut rows, mut size, mut more) = (vec![], 0, false);
                for (k, main) in found.by_ref() {
                    let Some(r) = shelf.records.get(&main) else {
                        continue;
                    };
                    let value = match scan.values {
                        true => Some(self.read(&r.value).map_err(|_| "UnknownError")?),
                        false => None,
                    };
                    size += k.len() + main.len() + value.as_ref().map_or(0, |v| v.0.len()) + 32;
                    rows.push(Row {
                        key: blob(&k),
                        main: scan.index.as_ref().map(|_| blob(&main)),
                        value,
                    });
                    if size > MAX_ANSWER {
                        more = true;
                        break;
                    }
                }
                let more = more && found.next().is_some();
                return Ok(News::Rows {
                    request: id,
                    rows,
                    more,
                });
            }
            Work::NewIndex { store, index } => {
                if shelf.indexes.contains_key(&index.name) {
                    return Err("ConstraintError");
                }
                let long = index.name.len() > MAX_NAME || index.path.len() > MAX_KEY;
                if long || shelf.indexes.len() >= MAX_STORES {
                    return Err(FULL);
                }
                let new = Indexed {
                    about: index.clone(),
                    all: BTreeSet::new(),
                };
                shelf.indexes.insert(index.name.clone(), new);
                (t.undo).push(Undo::Index(store.clone(), index.name.clone(), None));
                t.steps.push(Step::Work(Work::NewIndex { store, index }));
            }
            Work::DropIndex { store, name } => {
                let old = shelf.indexes.remove(&name).ok_or(GONE)?;
                (t.undo).push(Undo::Index(store.clone(), name.clone(), Some(old)));
                t.steps.push(Step::Work(Work::DropIndex { store, name }));
            }
            Work::Fill {
                store,
                index,
                entries,
            } => {
                let all: usize = entries.iter().map(|e| e.0.0.len() + ENTRY).sum();
                if live + all > room {
                    return Err(FULL);
                }
                for (k, main) in &entries {
                    let (k, main) = (key(k), key(main));
                    if k.len() > MAX_KEY {
                        return Err("DataError");
                    }
                    if shelf.clashes(&index, &k, &main) {
                        return Err("ConstraintError");
                    }
                    fill(shelf, &index, k, &main).ok_or(FULL)?;
                }
                t.steps.push(Step::Work(Work::Fill {
                    store,
                    index,
                    entries,
                }));
            }
            Work::NewStore { .. } | Work::DropStore { .. } => {}
        }
        done
    }

    fn undo(&mut self, t: &mut Transaction) {
        for u in t.undo.drain(..).rev() {
            match u {
                Undo::Record(s, k, old) => {
                    if let Some(s) = self.shelves.get_mut(&s) {
                        s.set(&k, old);
                    }
                }
                Undo::Shelf(n, Some(old)) => drop(self.shelves.insert(n, old)),
                Undo::Shelf(n, None) => drop(self.shelves.remove(&n)),
                Undo::Index(s, n, old) => {
                    if let Some(s) = self.shelves.get_mut(&s) {
                        match old {
                            Some(old) => drop(s.indexes.insert(n, old)),
                            None => drop(s.indexes.remove(&n)),
                        }
                    }
                }
                Undo::Next(s, old) => {
                    if let Some(s) = self.shelves.get_mut(&s) {
                        s.next = old;
                    }
                }
            }
        }
        if let Some(v) = t.from {
            self.version = v;
        }
    }

    /// What a transaction has changed, as it is now.
    fn changes(&self, t: &mut Transaction) -> io::Result<Vec<Change>> {
        let mut out = vec![];
        if t.from.is_some() {
            out.push(Change::Version {
                version: self.version,
            });
        }
        for s in std::mem::take(&mut t.steps) {
            out.push(match s {
                Step::Put(store, k) => {
                    let r = self.shelves.get(&store).and_then(|s| s.records.get(&k));
                    // It has been deleted later.
                    let Some(r) = r else { continue };
                    self.put(store, &k, r)?
                }
                Step::Remove(store, k) => Change::Remove {
                    store,
                    key: blob(&k),
                },
                Step::Clear(store) => Change::Clear { store },
                Step::Next(store) => {
                    let Some(next) = self.shelves.get(&store).map(|s| s.next) else {
                        continue;
                    };
                    Change::Next { store, next }
                }
                Step::Work(work) => Change::Work { work },
            });
        }
        Ok(out)
    }

    fn put(&self, store: String, k: &Key, r: &Record) -> io::Result<Change> {
        let entries = r.entries.iter().map(|e| (e.0.clone(), blob(&e.1)));
        Ok(Change::Put {
            store,
            key: blob(k),
            entries: entries.collect(),
            value: self.read(&r.value)?,
        })
    }

    /// Writes one transaction at the end, and from then on its values are read from there.
    fn append(&mut self, changes: &[Change]) -> io::Result<()> {
        let Some((_, f)) = &self.file else {
            return Ok(());
        };
        let mut out = vec![0; 12];
        let mut places = vec![];
        for c in changes {
            c.put(&mut out);
            // The value goes the last.
            if let Change::Put {
                store,
                key: k,
                value,
                ..
            } = c
            {
                let n = value.0.len();
                places.push((store, key(k), self.size + (out.len() - n) as u64, n as u32));
            }
        }
        let n = u32::try_from(out.len() - 12).map_err(|_| io::ErrorKind::FileTooLarge)?;
        out[..4].copy_from_slice(&n.to_le_bytes());
        let s = sum(&out[12..]);
        out[4..12].copy_from_slice(&s.to_le_bytes());
        if let Err(e) = f.write_all_at(&out, self.size) {
            let _ = f.set_len(self.size);
            return Err(e);
        }
        self.size += out.len() as u64;
        for (store, k, at, n) in places {
            let r = self.shelves.get_mut(store);
            if let Some(r) = r.and_then(|s| s.records.get_mut(&k)) {
                r.value = Value::File(at, n);
            }
        }
        Ok(())
    }

    fn save(&mut self, t: &mut Transaction) -> io::Result<()> {
        if !t.write || self.file.is_none() {
            return Ok(());
        }
        let changes = self.changes(t)?;
        if changes.is_empty() {
            return Ok(());
        }
        self.append(&changes)
    }

    /// Leaves in the file only what is still of use.
    fn tidy(&mut self, name: &str) -> io::Result<()> {
        let Some((path, _)) = &self.file else {
            return Ok(());
        };
        if self.size < 2 * self.live() as u64 + (4 << 20) || !self.running.is_empty() {
            return Ok(());
        }
        let (path, new) = (path.clone(), path.with_extension("nuevo"));
        let _ = std::fs::remove_file(&new);
        let f = create(&new)?;
        let mut out = Self {
            version: self.version,
            size: HEAD.len() as u64,
            file: Some((new.clone(), f)),
            ..Self::default()
        };
        out.append(&[
            Change::Name { name: name.into() },
            Change::Version {
                version: self.version,
            },
        ])?;
        for store in self.describe() {
            let name = store.name.clone();
            out.append(&[Change::Work {
                work: Work::NewStore { store },
            }])?;
            let Some(s) = self.shelves.get(&name) else {
                continue;
            };
            let (mut some, mut size) = (vec![], 0);
            let next = Change::Next {
                store: name.clone(),
                next: s.next,
            };
            some.push(next);
            for (k, r) in &s.records {
                size += r.size;
                some.push(self.put(name.clone(), k, r)?);
                if size > MAX_ANSWER {
                    out.append(&some)?;
                    (some, size) = (vec![], 0);
                }
            }
            out.append(&some)?;
        }
        if let Some((_, f)) = &out.file {
            f.sync_all()?;
        }
        std::fs::rename(&new, &path)?;
        // It reads it as if it had just begun: so what is in memory is what there is.
        let whole = load(&path)?;
        (self.shelves, self.file, self.size) = (whole.1.shelves, whole.1.file, whole.1.size);
        Ok(())
    }

    fn replay(&mut self, c: Change, at: u64) -> io::Result<()> {
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let full = || io::Error::from(io::ErrorKind::OutOfMemory);
        match c {
            Change::Name { .. } => {}
            Change::Version { version } => self.version = version,
            Change::Put {
                store,
                key: k,
                entries,
                value,
            } => {
                let s = self.shelves.get_mut(&store).ok_or_else(bad)?;
                let k = key(&k);
                let entries: Vec<_> = entries.iter().map(|e| (e.0.clone(), key(&e.1))).collect();
                let around: usize = entries.iter().map(|e| e.1.len() + ENTRY).sum();
                let around = around + k.len() + ENTRY;
                let new = Record {
                    weight: Weight::new(around).ok_or_else(full)?,
                    size: value.0.len() + around,
                    value: Value::File(at, value.0.len() as u32),
                    entries,
                };
                s.set(&k, Some(new));
            }
            Change::Remove { store, key: k } => {
                let s = self.shelves.get_mut(&store).ok_or_else(bad)?;
                s.set(&key(&k), None);
            }
            Change::Clear { store } => {
                let s = self.shelves.get_mut(&store).ok_or_else(bad)?;
                s.records.clear();
                s.indexes.values_mut().for_each(|i| i.all.clear());
                s.size = 0;
            }
            Change::Next { store, next } => {
                self.shelves.get_mut(&store).ok_or_else(bad)?.next = next;
            }
            Change::Work { work } => match work {
                Work::NewStore { store } => {
                    let mut s = Shelf::new(store.path, store.numbers);
                    for about in store.indexes {
                        let all = BTreeSet::new();
                        s.indexes.insert(about.name.clone(), Indexed { about, all });
                    }
                    self.shelves.insert(store.name, s);
                }
                Work::DropStore { name } => drop(self.shelves.remove(&name)),
                Work::NewIndex { store, index } => {
                    let s = self.shelves.get_mut(&store).ok_or_else(bad)?;
                    let all = BTreeSet::new();
                    let about = index.clone();
                    s.indexes.insert(index.name, Indexed { about, all });
                }
                Work::DropIndex { store, name } => {
                    let s = self.shelves.get_mut(&store).ok_or_else(bad)?;
                    s.indexes.remove(&name);
                }
                Work::Fill {
                    store,
                    index,
                    entries,
                } => {
                    let s = self.shelves.get_mut(&store).ok_or_else(bad)?;
                    for (k, main) in &entries {
                        fill(s, &index, key(k), &key(main)).ok_or_else(full)?;
                    }
                }
                _ => return Err(bad()),
            },
        }
        Ok(())
    }
}

/// An entry of an index for a record that was there before it. `None`: there is no memory.
fn fill(s: &mut Shelf, index: &str, k: Key, main: &Key) -> Option<()> {
    let (Some(r), Some(i)) = (s.records.get_mut(main), s.indexes.get_mut(index)) else {
        return Some(());
    };
    let more = k.len() + ENTRY;
    let weight = Weight::new(more)?;
    r.weight.0 += weight.0;
    std::mem::forget(weight);
    r.size += more;
    s.size += more;
    i.all.insert((k.clone(), main.clone()));
    r.entries.push((index.into(), k));
    Some(())
}

/// The keys that a search finds: the one of the index and the one of the record.
fn look<'a>(s: &'a Shelf, q: &Scan) -> Option<Box<dyn Iterator<Item = (Key, Key)> + 'a>> {
    let (mut low, mut high) = {
        let (l, h) = limits(&q.range);
        ((l, Key::from([])), h.map(|h| (h, Key::from([]))))
    };
    let none = Key::from([]);
    if let Some((k, main)) = &q.after {
        // Without an index, the first one is the one that counts.
        let edge = match (&q.index, q.unique, q.back) {
            (None, _, false) => (after(&k.0), none),
            (None, _, true) | (_, true, true) => (key(k), none),
            (_, true, false) => (after(&k.0), none),
            (_, _, false) => (key(k), after(&main.0)),
            (_, _, true) => (key(k), key(main)),
        };
        if q.back {
            high = Some(high.map_or(edge.clone(), |h| h.min(edge)));
        } else {
            low = low.max(edge);
        }
    }
    let empty = high.as_ref().is_some_and(|h| *h <= low);
    let limit = q.limit as usize;
    let skip = q.skip as usize;
    let found: Box<dyn Iterator<Item = (Key, Key)>> = if empty {
        Box::new(std::iter::empty())
    } else {
        use std::ops::Bound::{Excluded, Included, Unbounded};
        match &q.index {
            None => {
                let to = high.map_or(Unbounded, |h| Excluded(h.0));
                let r =
                    (s.records.range((Included(low.0), to))).map(|r| (r.0.clone(), r.0.clone()));
                if q.back {
                    Box::new(r.rev())
                } else {
                    Box::new(r)
                }
            }
            Some(i) => {
                let all = &s.indexes.get(i)?.all;
                let r = all.range((Included(low), high.map_or(Unbounded, Excluded)));
                match (q.back, q.unique) {
                    (false, false) => Box::new(r.cloned()),
                    (true, false) => Box::new(r.rev().cloned()),
                    (back, true) => {
                        let mut last: Option<Key> = None;
                        let mut new = move |k: &Key| {
                            let is = last.as_ref() != Some(k);
                            if is {
                                last = Some(k.clone());
                            }
                            is
                        };
                        if back {
                            // Of those that have the same key, always the first one.
                            Box::new(r.rev().filter(move |e| new(&e.0)).filter_map(|e| {
                                all.range((e.0.clone(), Key::from([]))..).next().cloned()
                            }))
                        } else {
                            Box::new(r.filter(move |e| new(&e.0)).cloned())
                        }
                    }
                }
            }
        }
    };
    Some(Box::new(found.skip(skip).take(limit)))
}

fn create(path: &Path) -> io::Result<File> {
    if let Some(f) = path.parent() {
        make_folder(f)?;
    }
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all_at(HEAD, 0)?;
    Ok(f)
}

/// Its name and what it has. What there is after something that is not whole is lost.
fn load(path: &Path) -> io::Result<(String, Base)> {
    let f = OpenOptions::new().read(true).write(true).open(path)?;
    let end = f.metadata()?.len();
    let (mut b, mut name) = (Base::default(), None);
    let mut head = vec![0; HEAD.len()];
    f.read_exact_at(&mut head, 0)?;
    if head != HEAD {
        return Err(io::ErrorKind::InvalidData.into());
    }
    b.size = HEAD.len() as u64;
    loop {
        let mut head = [0; 12];
        if f.read_exact_at(&mut head, b.size).is_err() {
            break;
        }
        let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let start = b.size + 12;
        if start + u64::from(n) > end {
            break;
        }
        let mut data = vec![0; n as usize];
        f.read_exact_at(&mut data, start)?;
        if sum(&data).to_le_bytes() != head[4..] {
            break;
        }
        let mut rest = &data[..];
        while !rest.is_empty() {
            let c = Change::take(&mut rest).ok_or(io::ErrorKind::InvalidData)?;
            let at = start + (data.len() - rest.len()) as u64;
            let at = match &c {
                Change::Put { value, .. } => at - value.0.len() as u64,
                Change::Name { name: n } => {
                    name.get_or_insert_with(|| n.clone());
                    at
                }
                _ => at,
            };
            b.replay(c, at)?;
        }
        b.size = start + u64::from(n);
    }
    if b.size < end {
        f.set_len(b.size)?;
    }
    b.file = Some((path.into(), f));
    Ok((name.ok_or(io::ErrorKind::InvalidData)?, b))
}

// --- The thread of an origin.

enum Call {
    Sit(u64, Reply),
    Order(u64, u64, Order, usize),
    Leave(u64),
    Wipe,
}

struct Room {
    folder: Option<PathBuf>,
    bases: BTreeMap<String, Base>,
    seats: HashMap<u64, Reply>,
    /// In which one each connection is.
    of: HashMap<Who, String>,
    disk: Arc<AtomicU64>,
    /// There is something in the disk that cannot be read now: better not to write another one with its name.
    shut: bool,
}

impl Room {
    fn new(folder: Option<PathBuf>, disk: Arc<AtomicU64>) -> Self {
        let (mut bases, mut shut) = (BTreeMap::new(), false);
        for f in folder.iter().filter_map(|f| f.read_dir().ok()).flatten() {
            let Ok(path) = f.map(|f| f.path()) else {
                continue;
            };
            if path.extension().is_none_or(|e| e != "base") {
                continue;
            }
            match load(&path) {
                Ok((name, b)) => drop(bases.insert(name, b)),
                Err(e) => {
                    eprintln!("liminal-browser: no se pudo leer una base de datos: {e}");
                    // One that is not understood is not going to be tomorrow either.
                    let lost = matches!(
                        e.kind(),
                        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                    );
                    shut |= !lost || std::fs::remove_file(&path).is_err();
                }
            }
        }
        Self {
            folder,
            bases,
            seats: HashMap::new(),
            of: HashMap::new(),
            disk,
            shut,
        }
    }

    fn run(&mut self, calls: &Receiver<Call>, queued: &AtomicUsize) {
        while let Ok(c) = calls.recv() {
            match c {
                Call::Sit(seat, reply) => drop(self.seats.insert(seat, reply)),
                Call::Order(seat, conn, order, size) => {
                    self.order((seat, conn), order);
                    queued.fetch_sub(size, Ordering::Relaxed);
                }
                Call::Leave(seat) => {
                    self.seats.remove(&seat);
                    let its: Vec<Who> = self.of.keys().filter(|w| w.0 == seat).copied().collect();
                    its.into_iter().for_each(|w| self.quit(w));
                }
                Call::Wipe => self.wipe(),
            }
        }
        let names: Vec<String> = self.bases.keys().cloned().collect();
        for n in names {
            self.tidy(&n);
        }
    }

    fn say(&self, who: Who, news: News) {
        if let Some(reply) = self.seats.get(&who.0) {
            reply(ToPage::Data { conn: who.1, news });
        }
    }
    fn fail(&self, who: Who, error: &str) {
        self.say(who, failed(who.1, error));
    }

    fn order(&mut self, who: Who, order: Order) {
        match order {
            Order::Open { .. } | Order::Delete { .. } if self.of.contains_key(&who) => {
                return self.fail(who, "InvalidStateError");
            }
            Order::Open { ref name, version } => self.want(who, name.clone(), Ok(version)),
            Order::Delete { ref name } => self.want(who, name.clone(), Err(())),
            Order::List => {
                let all = self.bases.iter().filter(|b| b.1.version > 0);
                let all = all.map(|(n, b)| (n.clone(), b.version)).collect();
                return self.say(who, News::Names { all });
            }
            Order::Quit => return self.quit(who),
            Order::Heard | Order::Close | Order::Begin { .. } | Order::Do { .. } => {}
            Order::Commit { .. } | Order::Abort { .. } => {}
        }
        let Some(name) = self.of.get(&who).cloned() else {
            return;
        };
        let Some(b) = self.bases.get_mut(&name) else {
            return;
        };
        let mine = |t: &&mut Transaction, id: u64| t.who == who && t.id == id && !t.commit;
        match order {
            Order::Begin { tx, stores, write } => {
                let known = b.running.iter().any(|t| t.who == who && t.id == tx);
                let open = b.open.contains(&(who, false));
                if known || !open || b.running.len() >= MAX_OPEN {
                    return self.say(who, finished(tx, Some("UnknownError")));
                }
                b.running.push(Transaction {
                    who,
                    id: tx,
                    stores,
                    write,
                    from: None,
                    queue: VecDeque::new(),
                    commit: false,
                    undo: vec![],
                    steps: vec![],
                });
            }
            Order::Do { tx, request, work } => match b.running.iter_mut().find(|t| mine(t, tx)) {
                Some(t) => t.queue.push_back((request, work)),
                None => return self.say(who, failed(request, "TransactionInactiveError")),
            },
            Order::Commit { tx } => {
                if let Some(t) = b.running.iter_mut().find(|t| mine(t, tx)) {
                    t.commit = true;
                }
            }
            Order::Abort { tx } => {
                let at = b.running.iter().position(|t| t.who == who && t.id == tx);
                if let Some(at) = at {
                    let mut t = b.running.remove(at);
                    b.undo(&mut t);
                    self.ended(&name, &t, Some("AbortError"));
                }
            }
            Order::Close => {
                let its = b.open.iter_mut().filter(|o| o.0 == who);
                its.for_each(|o| o.1 = true);
            }
            Order::Heard => {
                if let Some(w) = b.waits.front_mut()
                    && let Some(told) = &mut w.told
                    && told.contains(&who)
                {
                    told.retain(|t| *t != who);
                    let still = told.is_empty() && b.open.iter().any(|o| !o.1);
                    let (to, old, new) = (w.who, b.version, goal(w, b.version));
                    if still {
                        self.say(to, News::Blocked { old, new });
                    }
                }
            }
            _ => {}
        }
        self.turn(&name);
    }

    fn want(&mut self, who: Who, name: String, version: Result<Option<u64>, ()>) {
        if self.shut {
            return self.fail(who, "UnknownError");
        }
        let new = !self.bases.contains_key(&name);
        let waiting: usize = self
            .bases
            .values()
            .map(|b| b.waits.len() + b.open.len())
            .sum();
        if new && self.bases.len() >= MAX_BASES || name.len() > MAX_NAME || waiting >= MAX_OPEN {
            return self.fail(who, "QuotaExceededError");
        }
        self.of.insert(who, name.clone());
        let b = self.bases.entry(name).or_default();
        b.waits.push_back(Wait {
            who,
            version,
            told: None,
        });
    }

    /// Whoever it was is not there any more.
    fn quit(&mut self, who: Who) {
        let Some(name) = self.of.remove(&who) else {
            return;
        };
        let Some(b) = self.bases.get_mut(&name) else {
            return;
        };
        while let Some(i) = b.running.iter().position(|t| t.who == who) {
            let mut t = b.running.remove(i);
            b.undo(&mut t);
        }
        b.open.retain(|o| o.0 != who);
        b.waits.retain(|w| w.who != who);
        self.turn(&name);
    }

    /// A transaction has gone, well or badly.
    fn ended(&mut self, name: &str, t: &Transaction, error: Option<&str>) {
        if t.from.is_some()
            && error.is_some()
            && let Some(b) = self.bases.get_mut(name)
        {
            // Whoever wanted to change it is left without it.
            b.open.retain(|o| o.0 != t.who);
            self.of.remove(&t.who);
        }
        self.say(t.who, finished(t.id, error));
    }

    /// Goes on with everything that no longer has to wait.
    fn turn(&mut self, name: &str) {
        loop {
            self.work(name);
            let Some(b) = self.bases.get_mut(name) else {
                return;
            };
            let busy: Vec<Who> = b.running.iter().map(|t| t.who).collect();
            let left = |o: &(Who, bool)| !o.1 || busy.contains(&o.0);
            for o in b.open.iter().filter(|o| !left(o)) {
                self.of.remove(&o.0);
            }
            b.open.retain(left);
            if b.running.iter().any(|t| t.from.is_some()) {
                return;
            }
            let Some(w) = b.waits.front_mut() else {
                if b.version == 0 && b.open.is_empty() {
                    self.forget(name);
                } else if b.open.is_empty() {
                    self.tidy(name);
                }
                return;
            };
            let (who, old, new) = (w.who, b.version, goal(w, b.version));
            match new {
                Some(new) if new < old => {
                    b.waits.pop_front();
                    self.of.remove(&who);
                    self.fail(who, "VersionError");
                }
                Some(new) if new == old => {
                    b.waits.pop_front();
                    b.open.push((who, false));
                    let stores = b.describe();
                    self.say(
                        who,
                        News::Opened {
                            version: new,
                            stores,
                        },
                    );
                }
                _ if !b.open.is_empty() => {
                    if w.told.is_none() {
                        let all: Vec<Who> = b.open.iter().filter(|o| !o.1).map(|o| o.0).collect();
                        w.told = Some(all.clone());
                        for o in all {
                            self.say(o, News::Wanted { old, new });
                        }
                    }
                    return;
                }
                Some(new) => {
                    b.waits.pop_front();
                    b.open.push((who, false));
                    b.version = new;
                    b.running.push(Transaction {
                        who,
                        id: who.1,
                        stores: vec![],
                        write: true,
                        from: Some(old),
                        queue: VecDeque::new(),
                        commit: false,
                        undo: vec![],
                        steps: vec![],
                    });
                    let stores = b.describe();
                    self.say(who, News::Upgrade { old, new, stores });
                }
                None => {
                    b.waits.pop_front();
                    b.version = 0;
                    b.shelves.clear();
                    self.of.remove(&who);
                    self.erase(name);
                    self.say(who, News::Deleted { old });
                }
            }
        }
    }

    /// Runs the transactions that do not get in the way of an earlier one.
    fn work(&mut self, name: &str) {
        let mut i = 0;
        loop {
            let others: usize = (self.bases.iter().filter(|b| b.0 != name))
                .map(|b| b.1.live())
                .sum();
            let Some(b) = self.bases.get_mut(name) else {
                return;
            };
            if i >= b.running.len() {
                return;
            }
            if b.running[..i].iter().any(|t| t.meets(&b.running[i])) {
                i += 1;
                continue;
            }
            let mut t = b.running.remove(i);
            let mut said = vec![];
            while let Some((id, w)) = t.queue.pop_front() {
                let n = b.work(&mut t, id, w, MAX_ORIGIN.saturating_sub(others));
                said.push(n.unwrap_or_else(|e| failed(id, e)));
            }
            let who = t.who;
            if !t.commit {
                b.running.insert(i, t);
                said.into_iter().for_each(|n| self.say(who, n));
                i += 1;
                continue;
            }
            said.into_iter().for_each(|n| self.say(who, n));
            let error = self.commit(name, &mut t).err();
            self.ended(name, &t, error);
            // Someone could be waiting for it.
            i = 0;
        }
    }

    fn commit(&mut self, name: &str, t: &mut Transaction) -> Result<(), &'static str> {
        let Some(b) = self.bases.get_mut(name) else {
            return Ok(());
        };
        let before = b.size;
        if t.write && self.folder.is_some() && self.disk.load(Ordering::Relaxed) > MAX_DISK {
            b.undo(t);
            return Err("QuotaExceededError");
        }
        let done = (|| {
            if let Some(folder) = &self.folder
                && b.file.is_none()
                && t.write
            {
                let path = (1..).map(|n| folder.join(format!("{n}.base")));
                let path = path.take(10 * MAX_BASES).find(|p| !p.exists());
                let path = path.ok_or(io::ErrorKind::AlreadyExists)?;
                let f = create(&path)?;
                (b.file, b.size) = (Some((path, f)), HEAD.len() as u64);
                b.append(&[Change::Name { name: name.into() }])?;
            }
            b.save(t)
        })();
        if done.is_err() {
            b.undo(t);
            return Err("UnknownError");
        }
        self.disk
            .fetch_add(b.size.saturating_sub(before), Ordering::Relaxed);
        if b.size > 4 * b.live() as u64 + (16 << 20) {
            self.tidy(name);
        }
        Ok(())
    }

    fn tidy(&mut self, name: &str) {
        let Some(b) = self.bases.get_mut(name) else {
            return;
        };
        let before = b.size;
        if let Err(e) = b.tidy(name) {
            eprintln!("liminal-browser: no se pudo ordenar una base de datos: {e}");
        }
        let less = before.saturating_sub(b.size);
        self.disk.fetch_sub(less, Ordering::Relaxed);
    }

    fn erase(&mut self, name: &str) {
        if let Some(b) = self.bases.get_mut(name)
            && let Some((path, _)) = b.file.take()
        {
            self.disk.fetch_sub(b.size, Ordering::Relaxed);
            b.size = 0;
            if let Err(e) = std::fs::remove_file(path) {
                eprintln!("liminal-browser: no se pudo borrar una base de datos: {e}");
            }
        }
    }

    fn forget(&mut self, name: &str) {
        self.erase(name);
        self.bases.remove(name);
    }

    fn wipe(&mut self) {
        let all: Vec<Who> = self.of.keys().copied().collect();
        all.into_iter().for_each(|w| self.say(w, News::Lost));
        self.of.clear();
        let names: Vec<String> = self.bases.keys().cloned().collect();
        names.into_iter().for_each(|n| self.forget(&n));
        if let Some(f) = &self.folder {
            let _ = std::fs::remove_dir_all(f);
        }
    }
}

/// The version that it wants, if it does not want to delete it.
fn goal(w: &Wait, now: u64) -> Option<u64> {
    w.version.ok().map(|v| v.unwrap_or(now.max(1)))
}
fn failed(request: u64, error: &str) -> News {
    News::Failed {
        request,
        error: error.into(),
    }
}
fn finished(tx: u64, error: Option<&str>) -> News {
    News::Finished {
        tx,
        error: error.map(Into::into),
    }
}

// --- For the rest of the program.

/// The thread of an origin. It ends when nobody has it.
struct Door {
    calls: Sender<Call>,
    queued: Arc<AtomicUsize>,
}

/// One document that uses the databases of its origin.
pub struct Seat {
    door: Arc<Door>,
    number: u64,
}

impl Seat {
    fn new(door: Arc<Door>, reply: Reply) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let _ = door.calls.send(Call::Sit(number, reply));
        Self { door, number }
    }

    /// `false`: it asks for more than what can be kept, and it is not even looked at.
    pub fn order(&self, conn: u64, order: Order) -> bool {
        let size = 64
            + match &order {
                Order::Do { work, .. } => match work {
                    Work::Put { value, entries, .. } => {
                        value.0.len() + entries.iter().map(|e| e.1.0.len() + ENTRY).sum::<usize>()
                    }
                    Work::Fill { entries, .. } => entries
                        .iter()
                        .map(|e| e.0.0.len() + e.1.0.len() + ENTRY)
                        .sum(),
                    _ => ENTRY,
                },
                Order::Begin { stores, .. } => stores.iter().map(|s| s.len() + ENTRY).sum(),
                _ => 0,
            };
        let q = &self.door.queued;
        if q.fetch_add(size, Ordering::Relaxed) + size > MAX_QUEUED + size {
            q.fetch_sub(size, Ordering::Relaxed);
            return false;
        }
        let call = Call::Order(self.number, conn, order, size);
        self.door.calls.send(call).is_ok()
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let _ = self.door.calls.send(Call::Leave(self.number));
    }
}

/// The databases of all the origins.
pub struct Bases {
    folder: Option<PathBuf>,
    disk: Arc<AtomicU64>,
    doors: Mutex<HashMap<String, Origin>>,
}

#[derive(Default)]
struct Origin {
    door: Weak<Door>,
    /// Two threads do not write in the same files, even if one is ending.
    files: Arc<Mutex<()>>,
}

impl Bases {
    pub fn new(folder: Option<PathBuf>) -> Self {
        let sizes = |f: &PathBuf| {
            let inside = f.read_dir().ok()?.flatten();
            let files = inside.filter_map(|d| d.path().read_dir().ok()).flatten();
            Some(
                files
                    .flatten()
                    .filter_map(|f| Some(f.metadata().ok()?.len()))
                    .sum(),
            )
        };
        let disk = folder.as_ref().and_then(sizes).unwrap_or(0);
        Self {
            folder,
            disk: Arc::new(disk.into()),
            doors: Mutex::default(),
        }
    }

    /// `origin`: with the name of its folder. Without it, nobody else sees them and they are not kept.
    pub fn sit(&self, origin: Option<&str>, reply: Reply) -> io::Result<Seat> {
        let Some(name) = origin else {
            return Ok(Seat::new(self.start(None, Arc::default())?, reply));
        };
        let mut all = lock(&self.doors);
        let o = all.entry(name.into()).or_default();
        let door = match o.door.upgrade() {
            Some(d) => d,
            None => {
                let folder = self.folder.as_ref().map(|f| f.join(name));
                let d = self.start(folder, o.files.clone())?;
                o.door = Arc::downgrade(&d);
                d
            }
        };
        Ok(Seat::new(door, reply))
    }

    fn start(&self, folder: Option<PathBuf>, files: Arc<Mutex<()>>) -> io::Result<Arc<Door>> {
        let (calls, rx) = channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let (q, disk) = (queued.clone(), self.disk.clone());
        std::thread::Builder::new()
            .name("bases".into())
            .spawn(move || {
                let _one = lock(&files);
                Room::new(folder, disk).run(&rx, &q);
            })?;
        Ok(Arc::new(Door { calls, queued }))
    }

    /// Deletes everything, also what is in use.
    pub fn clear(&self) -> io::Result<()> {
        let mut all = lock(&self.doors);
        let mut used = vec![];
        for (name, o) in &*all {
            if let Some(d) = o.door.upgrade() {
                let _ = d.calls.send(Call::Wipe);
                used.push(name.clone());
            } else {
                // One that was ending.
                drop(lock(&o.files));
            }
        }
        all.retain(|n, _| used.contains(n));
        let Some(folder) = self.folder.as_ref().filter(|f| f.exists()) else {
            return Ok(());
        };
        for f in folder.read_dir()?.flatten() {
            if !used.iter().any(|u| *u == *f.file_name().to_string_lossy()) {
                let files = f.path().read_dir().into_iter().flatten().flatten();
                let size = files.filter_map(|f| Some(f.metadata().ok()?.len())).sum();
                std::fs::remove_dir_all(f.path())?;
                self.disk.fetch_sub(size, Ordering::Relaxed);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    struct One {
        seat: Seat,
        rx: Receiver<ToPage>,
    }
    impl One {
        fn new(all: &Bases, origin: Option<&str>) -> Self {
            let (tx, rx) = channel();
            let tx = Mutex::new(tx);
            let seat = all.sit(origin, Arc::new(move |m| drop(lock(&tx).send(m))));
            Self {
                seat: seat.unwrap(),
                rx,
            }
        }
        fn say(&self, conn: u64, o: Order) {
            assert!(self.seat.order(conn, o));
        }
        fn next(&self) -> (u64, News) {
            let m = self.rx.recv_timeout(std::time::Duration::from_secs(10));
            match m.unwrap() {
                ToPage::Data { conn, news } => (conn, news),
                m => panic!("{m:?}"),
            }
        }
        fn work(&self, conn: u64, tx: u64, work: Work) -> News {
            self.say(
                conn,
                Order::Do {
                    tx,
                    request: 77,
                    work,
                },
            );
            self.next().1
        }
        fn open(&self, conn: u64, version: Option<u64>) -> News {
            let name = "una".into();
            self.say(conn, Order::Open { name, version });
            self.next().1
        }
        fn keys(&self, conn: u64, tx: u64, scan: Scan) -> Vec<(u8, Vec<u8>)> {
            let store = "a".into();
            let News::Rows { rows, .. } = self.work(conn, tx, Work::Scan { store, scan }) else {
                panic!()
            };
            let out = rows.iter().map(|r| {
                let main = r.main.as_ref().unwrap_or(&r.key);
                (r.key.0[0], main.0.to_vec())
            });
            out.collect()
        }
    }

    fn b(b: &[u8]) -> Blob {
        blob(b)
    }
    fn put(k: &[u8], i: &[u8], n: usize) -> Work {
        Work::Put {
            store: "a".into(),
            key: Some(b(k)),
            value: b(&vec![k[0]; n]),
            entries: vec![("i".into(), b(i))],
            add: true,
        }
    }
    fn all() -> Scan {
        Scan {
            limit: 100,
            ..Scan::default()
        }
    }
    fn store() -> Work {
        Work::NewStore {
            store: Store {
                name: "a".into(),
                path: "null".into(),
                numbers: true,
                indexes: vec![],
            },
        }
    }
    fn index(unique: bool) -> Work {
        Work::NewIndex {
            store: "a".into(),
            index: Index {
                name: "i".into(),
                path: "x".into(),
                unique,
                many: false,
            },
        }
    }
    fn begin(tx: u64, write: bool) -> Order {
        let stores = vec!["a".into()];
        Order::Begin { tx, stores, write }
    }
    fn folder(name: &str) -> PathBuf {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        let f = target.join(format!("bases-{name}"));
        let _ = std::fs::remove_dir_all(&f);
        f
    }
    /// The only file that there is, when nobody has it any more.
    fn file(all: Bases, f: &Path) -> PathBuf {
        let door = lock(&all.doors).values().next().unwrap().files.clone();
        while all
            .doors
            .lock()
            .unwrap()
            .values()
            .any(|o| o.door.strong_count() > 0)
        {}
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(lock(&door));
        let mut inside = f.join("x").read_dir().unwrap();
        let one = inside.next().unwrap().unwrap().path();
        assert!(inside.next().is_none());
        one
    }

    #[test]
    fn keeps_finds_and_undoes() {
        let f = folder("todo");
        let bases = Bases::new(Some(f.clone()));
        let o = One::new(&bases, Some("x"));
        assert!(matches!(
            o.open(1, Some(3)),
            News::Upgrade { old: 0, new: 3, .. }
        ));
        o.work(1, 1, store());
        o.work(1, 1, put(&[5], &[9], 10));
        o.work(1, 1, index(true));
        let fill = |main: u8| Work::Fill {
            store: "a".into(),
            index: "i".into(),
            entries: vec![(b(&[9]), b(&[main]))],
        };
        assert_eq!(o.work(1, 1, fill(5)), News::Done { request: 77 });
        let clash = failed(77, "ConstraintError");
        assert_eq!(o.work(1, 1, put(&[6], &[9], 1)), clash);
        assert_eq!(o.work(1, 1, put(&[5], &[8], 1)), clash);
        assert!(matches!(
            o.work(1, 1, put(&[7], &[2], 20)),
            News::Key { .. }
        ));
        o.say(1, Order::Commit { tx: 1 });
        assert_eq!(o.next().1, finished(1, None));

        // Undone, there is everything that there was.
        o.say(1, begin(2, true));
        let range = Range {
            low: Some(b(&[5])),
            high: Some(b(&[7])),
            high_open: true,
            ..Range::default()
        };
        let remove = |range| Work::Remove {
            store: "a".into(),
            range,
        };
        o.work(1, 2, remove(range));
        assert_eq!(o.keys(1, 2, all()), [(7, vec![7])]);
        o.work(1, 2, remove(Range::default()));
        o.work(1, 2, put(&[8], &[8], 1));
        assert_eq!(o.keys(1, 2, all()), [(8, vec![8])]);
        o.say(1, Order::Abort { tx: 2 });
        assert_eq!(o.next().1, finished(2, Some("AbortError")));
        o.say(1, begin(3, false));
        assert_eq!(o.keys(1, 3, all()), [(5, vec![5]), (7, vec![7])]);
        let by = |back, after| Scan {
            index: Some("i".into()),
            back,
            after,
            ..all()
        };
        assert_eq!(o.keys(1, 3, by(false, None)), [(2, vec![7]), (9, vec![5])]);
        assert_eq!(o.keys(1, 3, by(true, None)), [(9, vec![5]), (2, vec![7])]);
        let last = Some((b(&[2]), b(&[7])));
        assert_eq!(o.keys(1, 3, by(false, last.clone())), [(9, vec![5])]);
        assert_eq!(o.keys(1, 3, by(true, last)), []);
        // One that only reads does not write, nor touches what it has not asked for.
        assert_eq!(
            o.work(1, 3, put(&[1], &[1], 1)),
            failed(77, "InvalidStateError")
        );
        assert_eq!(o.work(1, 3, store()), failed(77, "InvalidStateError"));
        drop(o);

        // The next time it is there, and what was cut in the middle is not.
        let path = file(bases, &f);
        let whole = std::fs::read(&path).unwrap();
        for cut in [0, 1, 15] {
            std::fs::write(
                &path,
                [&whole[..], &whole[HEAD.len()..HEAD.len() + cut]].concat(),
            )
            .unwrap();
            let bases = Bases::new(Some(f.clone()));
            let o = One::new(&bases, Some("x"));
            let News::Opened { version, stores } = o.open(1, None) else {
                panic!()
            };
            assert_eq!((version, stores[0].indexes[0].unique), (3, true));
            o.say(1, begin(3, false));
            assert_eq!(o.keys(1, 3, all()), [(5, vec![5]), (7, vec![7])]);
            assert_eq!(o.keys(1, 3, by(false, None)), [(2, vec![7]), (9, vec![5])]);
            let one = Scan {
                values: true,
                ..all()
            };
            let one = Work::Scan {
                store: "a".into(),
                scan: one,
            };
            let News::Rows { rows, .. } = o.work(1, 3, one) else {
                panic!()
            };
            assert_eq!(rows[1].value, Some(b(&[7; 20])));
            drop(o);
            assert_eq!(std::fs::read(file(bases, &f)).unwrap(), whole);
        }
        // Any change in the file is noticed or does no harm.
        for i in 0..whole.len() {
            let mut bad = whole.clone();
            bad[i] ^= 0x41;
            std::fs::write(&path, bad).unwrap();
            let _ = load(&path);
        }
    }

    #[test]
    fn takes_turns() {
        let bases = Bases::new(None);
        let (p, q) = (One::new(&bases, Some("x")), One::new(&bases, Some("x")));
        p.open(1, None);
        p.work(1, 1, store());
        p.say(1, Order::Commit { tx: 1 });
        p.next();
        assert!(matches!(q.open(1, None), News::Opened { version: 1, .. }));
        // The one that writes goes alone.
        p.say(1, begin(5, true));
        p.work(1, 5, put(&[5], &[1], 1));
        q.say(1, begin(5, false));
        let get = Work::Count {
            store: "a".into(),
            index: None,
            range: Range::default(),
        };
        q.say(
            1,
            Order::Do {
                tx: 5,
                request: 1,
                work: get,
            },
        );
        assert!(
            q.rx.recv_timeout(std::time::Duration::from_millis(100))
                .is_err()
        );
        // And if it goes, the other one goes on, without what it had left half done.
        drop(p);
        assert_eq!(
            q.next().1,
            News::Count {
                request: 1,
                count: 0
            }
        );
        q.say(1, Order::Commit { tx: 5 });
        q.next();

        // For another version, everyone has to close.
        let r = One::new(&bases, Some("x"));
        r.say(
            9,
            Order::Open {
                name: "una".into(),
                version: Some(2),
            },
        );
        assert_eq!(
            q.next().1,
            News::Wanted {
                old: 1,
                new: Some(2)
            }
        );
        q.say(1, Order::Heard);
        assert_eq!(
            r.next(),
            (
                9,
                News::Blocked {
                    old: 1,
                    new: Some(2)
                }
            )
        );
        q.say(1, Order::Close);
        assert!(matches!(r.next().1, News::Upgrade { old: 1, new: 2, .. }));
        r.say(9, Order::Abort { tx: 9 });
        r.next();
        assert_eq!(
            r.open(10, Some(1)),
            News::Opened {
                version: 1,
                stores: vec![Store {
                    name: "a".into(),
                    path: "null".into(),
                    numbers: true,
                    indexes: vec![],
                }]
            }
        );
        assert_eq!(r.open(11, Some(1)), r.open(12, None));

        // Neither another origin nor whoever has none sees it.
        for o in [Some("y"), None] {
            let o = One::new(&bases, o);
            o.say(3, Order::List);
            assert_eq!(o.next().1, News::Names { all: vec![] });
        }
        bases.clear().unwrap();
        assert_eq!(r.next().1, News::Lost);
    }

    #[test]
    fn has_an_end() {
        let bases = Bases::new(None);
        let o = One::new(&bases, None);
        o.open(1, None);
        o.work(1, 1, store());
        let big = Work::Put {
            store: "a".into(),
            key: None,
            value: b(&vec![1; 15 << 20]),
            entries: vec![],
            add: false,
        };
        let said: Vec<News> = (0..9).map(|_| o.work(1, 1, big.clone())).collect();
        assert!(matches!(said[7], News::Key { .. }));
        assert_eq!(said[8], failed(77, "QuotaExceededError"));
        // Backwards ranges, orders for others and names that are too long.
        let range = Range {
            low: Some(b(&[9])),
            high: Some(b(&[1])),
            low_open: true,
            high_open: true,
        };
        let scan = Scan {
            range: range.clone(),
            ..all()
        };
        assert_eq!(o.keys(1, 1, scan), []);
        o.work(
            1,
            1,
            Work::Remove {
                store: "a".into(),
                range,
            },
        );
        o.say(1, Order::Commit { tx: 8 });
        o.say(4, Order::Close);
        o.say(4, begin(1, true));
        let name = "x".repeat(MAX_NAME + 1);
        o.say(
            4,
            Order::Open {
                name,
                version: None,
            },
        );
        assert_eq!(o.next(), (4, failed(4, "QuotaExceededError")));
        drop((o, said));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(MEMORY.load(Ordering::Relaxed) < 10 << 20);
    }

    #[test]
    fn the_file_does_not_grow_without_end() {
        let f = folder("crece");
        let bases = Bases::new(Some(f.clone()));
        let o = One::new(&bases, Some("x"));
        o.open(1, None);
        o.work(1, 1, store());
        o.say(1, Order::Commit { tx: 1 });
        o.next();
        for i in 0..40 {
            o.say(1, begin(100 + i, true));
            let again = Work::Put {
                store: "a".into(),
                key: Some(b(&[1])),
                value: b(&vec![i as u8; 1 << 20]),
                entries: vec![],
                add: false,
            };
            o.work(1, 100 + i, again);
            o.say(1, Order::Commit { tx: 100 + i });
            assert_eq!(o.next().1, finished(100 + i, None));
        }
        o.say(1, begin(500, false));
        let scan = Scan {
            values: true,
            ..all()
        };
        let News::Rows { rows, .. } = o.work(
            1,
            500,
            Work::Scan {
                store: "a".into(),
                scan,
            },
        ) else {
            panic!()
        };
        assert_eq!(rows[0].value, Some(b(&vec![39; 1 << 20])));
        drop(o);
        assert!(file(bases, &f).metadata().unwrap().len() < 25 << 20);
    }
}
