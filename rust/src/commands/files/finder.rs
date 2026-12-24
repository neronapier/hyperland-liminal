//! Finds files of the home folder by their name while the user is still writing it, for the launcher.
//!
//! Nothing stays running nor watches the disk: the names are read when somebody starts to search, are kept in memory
//! while the search goes on, and everything goes away with the process shortly after. Reading them again takes less than
//! what a daemon would have cost during the whole day.
use super::{disk, list, list::fold};
use crate::util::*;
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    ffi::OsString,
    fs,
    io::{BufRead, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Without questions for this long, it ends.
const REST: Duration = Duration::from_secs(45);
/// What is known is good for this long; then it is read again, answering meanwhile with the old.
const FRESH: Duration = Duration::from_secs(20);
/// While the disk is still being read, how often what appears is shown.
const NEWS: Duration = Duration::from_millis(250);
/// So that a home with an absurd number of files does not eat the memory: about 300 MB.
const MOST: usize = 4_000_000;

/// A file or a folder. The name and its version without accents nor capitals go together in `names`; the second one
/// only if it is different, which is what makes two hundred thousand fit in a few megabytes.
struct Item {
    folder: u32,
    at: u32,
    len: u16,
    folded: u16,
}

struct Folder {
    parent: u32,
    at: u32,
    len: u16,
    depth: u16,
}

#[derive(Default)]
struct Names {
    root: PathBuf,
    folders: Vec<Folder>,
    items: Vec<Item>,
    names: Vec<u8>,
}

impl Names {
    fn new(root: &Path) -> Self {
        Self { root: root.into(), folders: vec![Folder { parent: 0, at: 0, len: 0, depth: 0 }], ..Self::default() }
    }

    fn keep(&mut self, name: &[u8]) -> Option<(u32, u16)> {
        let at = u32::try_from(self.names.len()).ok()?;
        self.names.extend_from_slice(name);
        Some((at, name.len() as u16))
    }

    /// Returns the number of the folder, if it is one.
    fn add(&mut self, folder: u32, name: &[u8], dir: bool) -> Option<u32> {
        if self.items.len() >= MOST {
            return None;
        }
        let (at, len) = self.keep(name)?;
        let shown = String::from_utf8_lossy(name);
        let folded = fold(&shown);
        let folded = if folded.as_bytes() == name { 0 } else { self.keep(folded.as_bytes())?.1 };
        self.items.push(Item { folder, at, len, folded });
        if !dir {
            return None;
        }
        let depth = self.folders[folder as usize].depth.saturating_add(1);
        self.folders.push(Folder { parent: folder, at, len, depth });
        Some(self.folders.len() as u32 - 1)
    }

    fn name(&self, at: u32, len: u16) -> &[u8] {
        &self.names[at as usize..at as usize + len as usize]
    }

    fn folded(&self, i: &Item) -> &[u8] {
        if i.folded == 0 { self.name(i.at, i.len) } else { self.name(i.at + i.len as u32, i.folded) }
    }

    fn path(&self, i: &Item) -> PathBuf {
        let mut parts = vec![self.name(i.at, i.len)];
        let mut at = i.folder;
        while at != 0 {
            let f = &self.folders[at as usize];
            parts.push(self.name(f.at, f.len));
            at = f.parent;
        }
        let mut path = self.root.clone();
        path.extend(parts.iter().rev().map(|p| std::ffi::OsStr::from_bytes(p)));
        path
    }

    /// The best ones: first what is called like that, then what starts like that, then what has a word that starts like
    /// that; among equals, the least buried and the most recent.
    fn find(&self, words: &[String], max: usize) -> Vec<list::Entry> {
        /// Of these it is worth asking the disk for the date.
        const CLOSE: usize = 60;
        let mut best: Vec<(u32, u32)> = vec![];
        if words.is_empty() {
            return vec![];
        }
        for (n, i) in self.items.iter().enumerate() {
            let Some(rank) = rank(self.folded(i), words) else { continue };
            let depth = self.folders[i.folder as usize].depth.min(0xFFFF);
            best.push((rank << 16 | depth as u32, n as u32));
        }
        if best.len() > CLOSE {
            best.select_nth_unstable(CLOSE);
            best.truncate(CLOSE);
        }
        // Some may have disappeared since they were read.
        let mut found: Vec<(u32, list::Entry)> = best
            .iter()
            .filter_map(|(rank, n)| Some((*rank, list::Entry::from_path(self.path(&self.items[*n as usize])).ok()?)))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.mtime.cmp(&a.1.mtime)).then_with(|| a.1.path.cmp(&b.1.path)));
        found.truncate(max);
        found
            .into_iter()
            .map(|(_, mut e)| {
                e.place = true;
                e
            })
            .collect()
    }
}

/// None if some word is missing.
fn rank(name: &[u8], words: &[String]) -> Option<u32> {
    let mut starts = true;
    for w in words {
        let mut at = position(name, w.as_bytes())?;
        while starts && at > 0 && name[at - 1].is_ascii_alphanumeric() {
            match position(&name[at + 1..], w.as_bytes()) {
                Some(next) => at += 1 + next,
                None => starts = false,
            }
        }
    }
    let first = words[0].as_bytes();
    let stem = name.iter().rposition(|b| *b == b'.').filter(|p| *p > 0).map_or(name, |p| &name[..p]);
    Some(match () {
        () if words.len() == 1 && (name == first || stem == first) => 0,
        () if starts && name.starts_with(first) => 1,
        () if starts => 2,
        _ => 3,
    })
}

fn position(text: &[u8], word: &[u8]) -> Option<usize> {
    let (first, rest) = word.split_first()?;
    let last = text.len().checked_sub(word.len())?;
    (0..=last).find(|i| text[*i] == *first && text[i + 1..].starts_with(rest))
}

/// Folders that would never be what is looked for: what programs download or build, and what is not in this computer,
/// which could take minutes to answer.
fn is_noise(name: &[u8]) -> bool {
    name.starts_with(b".") || list::NOISE.iter().any(|n| n.as_bytes() == name)
}

/// These are left by the programs that make their folder again when it is missing.
const MADE: [&[u8]; 2] = [b"CACHEDIR.TAG", b"pyvenv.cfg"];

struct Search {
    names: Mutex<Names>,
    /// Folders to read and how many are being read.
    todo: Mutex<(VecDeque<(u32, PathBuf)>, usize)>,
    more: Condvar,
    done: AtomicBool,
    stop: AtomicBool,
    far: HashSet<PathBuf>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Search {
    /// Starts to read, with several threads: the time goes in waiting for the disk.
    fn start(root: &Path, tell: impl Fn() + Clone + Send + 'static) -> Arc<Self> {
        let me = Arc::new(Self {
            names: Mutex::new(Names::new(root)),
            todo: Mutex::new((VecDeque::from([(0, root.to_path_buf())]), 0)),
            more: Condvar::new(),
            done: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            far: disk::far_mounts(),
        });
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4)) {
            let (me, tell) = (me.clone(), tell.clone());
            std::thread::spawn(move || {
                if me.work() {
                    tell();
                }
            });
        }
        me
    }

    /// True for the one that finishes the last folder.
    fn work(&self) -> bool {
        // SAFETY: only numbers, and it is of this thread. The applications of the launcher go first.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 10) };
        loop {
            let (id, dir) = {
                let mut todo = held(&self.todo);
                loop {
                    if self.done.load(Relaxed) || self.stop.load(Relaxed) {
                        return false;
                    }
                    if let Some(next) = todo.0.pop_front() {
                        todo.1 += 1;
                        break next;
                    }
                    todo = self.more.wait(todo).unwrap_or_else(|e| e.into_inner());
                }
            };
            let inside = self.read(id, &dir);
            let mut todo = held(&self.todo);
            todo.0.extend(inside);
            todo.1 -= 1;
            let end = todo.1 == 0 && todo.0.is_empty();
            if end {
                self.done.store(true, Relaxed);
            }
            drop(todo);
            self.more.notify_all();
            if end {
                return true;
            }
        }
    }

    fn read(&self, id: u32, dir: &Path) -> Vec<(u32, PathBuf)> {
        let mut all: Vec<(OsString, bool)> = vec![];
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name();
            if id != 0 && MADE.contains(&name.as_bytes()) {
                return vec![];
            }
            if !is_noise(name.as_bytes()) && !disk::is_busy_temporary(&name) {
                all.push((name, e.file_type().is_ok_and(|t| t.is_dir())));
            }
        }
        let mut names = held(&self.names);
        let add = |(name, folder): (OsString, bool)| {
            let id = names.add(id, name.as_bytes(), folder)?;
            Some((id, dir.join(OsString::from_vec(name.into_vec()))))
        };
        all.into_iter().filter_map(add).filter(|(_, p)| !self.far.contains(p)).collect()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        self.0.more.notify_all();
    }
}

/// While somebody has it, its threads go on.
struct Held(Arc<Search>);

/// One search, waiting for everything to be read or for `limit` to pass.
pub fn once(words: &str, max: usize, limit: Duration) -> Vec<Value> {
    let (send, end) = mpsc::channel();
    let search = Held(Search::start(&home(), move || _ = send.send(())));
    let _ = end.recv_timeout(limit);
    let names = held(&search.0.names);
    names.find(&list::words(words), max).iter().map(list::Entry::json).collect()
}

enum Event {
    Line(String),
    Read,
    Closed,
}

/// Answers each line `{"q": words, "max": n}` with `{"q", "files", "more"}`; `more` if the disk is still being read, and
/// then the answer is sent again when there is something new.
pub fn serve() -> Res<i32> {
    let (send, events) = mpsc::channel();
    let lines = send.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if lines.send(Event::Line(line)).is_err() {
                return;
            }
        }
        let _ = lines.send(Event::Closed);
    });
    let start = || {
        let send = send.clone();
        (Held(Search::start(&home(), move || _ = send.send(Event::Read))), Instant::now())
    };
    // The one that answers, and the one that is being read to take its place.
    let mut now = start();
    let mut next: Option<(Held, Instant)> = None;
    let (mut asked, mut max, mut last) = (String::new(), 5, String::new());
    let mut quiet = Instant::now();
    loop {
        let reading = !now.0.0.done.load(Relaxed);
        let wait = if reading && !asked.is_empty() { NEWS } else { REST.saturating_sub(quiet.elapsed()) };
        let news = match events.recv_timeout(wait) {
            Ok(Event::Closed) => return Ok(0),
            Ok(Event::Line(line)) => {
                let v: Value = serde_json::from_str(&line).map_err(|e| format!("petición no válida: {e}"))?;
                asked = v["q"].as_str().unwrap_or_default().into();
                max = v["max"].as_u64().unwrap_or(5).min(50) as usize;
                quiet = Instant::now();
                if now.1.elapsed() > FRESH && next.is_none() && now.0.0.done.load(Relaxed) {
                    next = Some(start());
                }
                last.clear();
                true
            }
            Ok(Event::Read) => {
                if next.as_ref().is_some_and(|n| n.0.0.done.load(Relaxed))
                    && let Some(n) = next.take()
                {
                    now = n;
                }
                true
            }
            Err(_) if quiet.elapsed() >= REST => return Ok(0),
            Err(_) => reading,
        };
        if !news || asked.is_empty() {
            continue;
        }
        let more = !now.0.0.done.load(Relaxed);
        let files: Vec<Value> = held(&now.0.0.names).find(&list::words(&asked), max).iter().map(list::Entry::json).collect();
        let text = json!({ "q": asked, "files": files, "more": more }).to_string();
        if text != last {
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{text}").and_then(|()| out.flush()).is_err() {
                return Ok(0);
            }
            last = text;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(root: &Path, words: &str) -> Vec<String> {
        let (send, end) = mpsc::channel();
        let s = Held(Search::start(root, move || _ = send.send(())));
        end.recv_timeout(Duration::from_secs(10)).unwrap();
        let names = held(&s.0.names);
        let all = names.find(&list::words(words), 10);
        all.iter().map(|e| e.path.strip_prefix(root).unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn finds_by_name_and_skips_the_noise() {
        let d = super::super::tests::dir("buscador");
        for f in [
            "Informe año.pdf",
            "a/b/informe.txt",
            "a/mi informe final.odt",
            "a/desinformes.txt",
            "node_modules/informe.js",
            ".cache/informe.txt",
            "target/informe.rs",
            "target/CACHEDIR.TAG",
            "raro $HOME 'x'\nlínea.txt",
        ] {
            let p = d.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "").unwrap();
        }
        assert_eq!(found(&d, "INFORME"), ["a/b/informe.txt", "Informe año.pdf", "a/mi informe final.odt", "a/desinformes.txt"]);
        assert_eq!(found(&d, "ano infor"), ["Informe año.pdf"]);
        assert_eq!(found(&d, "linea"), ["raro $HOME 'x'\nlínea.txt"]);
        // The folder itself is found, though not what is inside.
        assert_eq!(found(&d, "target"), ["target"]);
        assert!(found(&d, "  ").is_empty() && found(&d, "nada de esto").is_empty());
    }

    #[test]
    fn ranks() {
        let r = |name: &str, w: &str| rank(name.as_bytes(), &list::words(w));
        assert_eq!(r("notas.txt", "notas"), Some(0));
        assert_eq!(r("notas viejas.txt", "notas"), Some(1));
        assert_eq!(r("mis notas.txt", "notas"), Some(2));
        assert_eq!(r("anotas y notas.txt", "notas"), Some(2));
        assert_eq!(r("anotas.txt", "notas"), Some(3));
        assert_eq!(r("a", "notas"), None);
    }
}
