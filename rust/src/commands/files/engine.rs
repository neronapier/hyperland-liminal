//! Attends to the window: each request in its own thread, so that none waits for another.
use super::{
    Out, apps, archive, clip, disk, drives, gvfs, info, list, mime, network,
    ops::{Answer, Choice, Control, Job, Progress, Question, R, Step, Stop},
    phone, pick, remote, trash, uri,
    views::{Source, Views},
};
use crate::{commands::thumbnails, util::*};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::BufRead,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, Sender},
    },
    time::{Duration, Instant},
};

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Running {
    ctl: Arc<Control>,
    flight: Option<Arc<remote::Flight>>,
    answers: Sender<(u64, Answer)>,
}

/// Something that can be undone.
struct Past {
    kind: String,
    steps: Vec<Step>,
}

struct Engine {
    out: Arc<Out>,
    views: Arc<Views>,
    jobs: Mutex<HashMap<u64, Running>>,
    ended: Condvar,
    undo: Mutex<Vec<Past>>,
    redo: Mutex<Vec<Past>>,
    /// By view, so that a window does not forget what another one waits for.
    looks: Mutex<Vec<(u64, PathBuf, String)>>,
    look: Condvar,
    bus: OnceLock<Option<zbus::blocking::Connection>>,
    /// Folders whose size is being added up. What is no longer here stops.
    measuring: Mutex<HashSet<u64>>,
    drives: Mutex<Value>,
    /// Servers, phones and what has been found in the network.
    net: Mutex<Value>,
    found: Mutex<Value>,
    /// Nobody is left to answer questions.
    alone: AtomicBool,
}

/// The biggest file that is brought from a server or a phone only to see its thumbnail.
const FAR_LOOK: u64 = 12 << 20;

/// How many things can be undone.
const PAST: usize = 50;

pub fn run() -> Res<i32> {
    // SAFETY: called before any other thread exists. The programs we start get the usual signals back.
    let set = unsafe {
        // The window may close before we finish: that must not cut a copy in half.
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    let out = Arc::new(Out);
    let me = Arc::new(Engine {
        views: Views::new(out.clone()),
        out,
        jobs: Default::default(),
        ended: Condvar::new(),
        undo: Default::default(),
        redo: Default::default(),
        looks: Default::default(),
        look: Condvar::new(),
        bus: OnceLock::new(),
        measuring: Default::default(),
        drives: Default::default(),
        net: Default::default(),
        found: Default::default(),
        alone: AtomicBool::new(false),
    });
    let other = me.clone();
    std::thread::spawn(move || {
        let mut which = 0;
        // SAFETY: both arguments are valid during the call.
        unsafe { libc::sigwait(&set, &mut which) };
        // When the session ends, what is half done is removed instead of being left there.
        held(&other.jobs).values().for_each(|j| {
            j.ctl.cancel();
            let _ = j.answers.send((0, cancel()));
        });
        other.wait(Duration::from_secs(5));
        std::process::exit(0);
    });
    // What is far has a thread of its own, or it would leave what is here without thumbnails.
    for far in [false, false, true] {
        let me = me.clone();
        std::thread::spawn(move || me.look_loop(far));
    }
    let other = me.clone();
    std::thread::spawn(move || other.watch_drives());
    me.watch_net();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<Value>(&line) {
            Ok(v) => me.attend(v),
            Err(e) => eprintln!("liminal: petición no válida: {e}"),
        }
    }
    // The window is gone: what was being copied is finished, but nobody can answer.
    me.alone.store(true, Relaxed);
    held(&me.jobs).values().for_each(|j| drop(j.answers.send((0, cancel()))));
    me.wait(Duration::from_secs(24 * 3600));
    Ok(0)
}

fn cancel() -> Answer {
    Answer { choice: Choice::Cancel, all: false }
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

fn on(v: &Value, k: &str) -> bool {
    v[k].as_bool().unwrap_or(false)
}

fn number(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}

fn paths(v: &Value) -> Vec<PathBuf> {
    items(&v["uris"]).filter_map(Value::as_str).filter_map(uri::path).collect()
}

fn path(v: &Value, k: &str) -> Res<PathBuf> {
    uri::path(text(v, k)).ok_or_else(|| "esa dirección no es de este equipo".into())
}

/// Everything a request mentions, to know if it depends on a server.
fn far(v: &Value) -> Vec<PathBuf> {
    let one = ["uri", "to", "base", "like"].into_iter().filter_map(|k| uri::path(text(v, k)));
    let pairs = items(&v["pairs"]).filter_map(|p| uri::path(text(p, "u")));
    paths(v).into_iter().chain(one).chain(pairs).filter(|p| remote::is_remote(p)).collect()
}

fn prefs_file() -> PathBuf {
    config().join("illogical-impulse/archivos.json")
}

/// The dialog to choose files looks its own way, but the favorites are the same.
fn picker_file() -> Option<PathBuf> {
    std::env::var_os("LIMINAL_PICKER").map(|_| config().join("illogical-impulse/elegir.json"))
}

fn read_prefs() -> Option<Value> {
    let all = read_json(&prefs_file());
    let Some(own) = picker_file() else { return all };
    let mut v = read_json(&own).filter(Value::is_object).unwrap_or_else(|| json!({ "preview": true }));
    v["favorites"] = all.map(|a| a["favorites"].clone()).filter(Value::is_array).unwrap_or_else(|| json!([]));
    Some(v)
}

fn save_prefs(v: &Value) -> Res {
    let Some(own) = picker_file() else { return write_json(&prefs_file(), v) };
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        o.remove("favorites");
    }
    write_json(&own, &v)
}

impl Engine {
    fn wait(&self, limit: Duration) {
        let jobs = held(&self.jobs);
        let _ = self.ended.wait_timeout_while(jobs, limit, |j| !j.is_empty());
    }

    fn bus(&self) -> Option<&zbus::blocking::Connection> {
        self.bus.get_or_init(|| zbus::blocking::Connection::system().ok()).as_ref()
    }

    fn attend(self: &Arc<Self>, v: Value) {
        let (id, turn) = (number(&v, "view"), number(&v, "turn"));
        match text(&v, "do") {
            "open-view" => {
                let u = text(&v, "uri");
                let words = list::words(text(&v, "search"));
                let source = match uri::path(u) {
                    Some(p) if !words.is_empty() => Source::Search(p, words),
                    Some(p) => Source::Folder(p),
                    None if u.starts_with("trash:") => Source::Trash,
                    _ => Source::Recent,
                };
                self.views.open(id, turn, source, list::Sort::read(&v["sort"]));
            }
            "sort" => self.views.sort(id, list::Sort::read(&v["sort"])),
            "reload" => self.views.reread(id),
            "close-view" => {
                held(&self.looks).retain(|l| l.0 != id);
                self.views.close(id);
            }
            "look" => {
                // Only what is on the screen now: the previous list no longer matters.
                let size = text(&v, "size").to_owned();
                let mut looks = held(&self.looks);
                looks.retain(|l| l.0 != id);
                looks.extend(paths(&v).into_iter().rev().map(|p| (id, p, size.clone())));
                drop(looks);
                self.look.notify_all();
            }
            "answer" => {
                let choice = match text(&v, "choice") {
                    "replace" => Choice::Replace,
                    "merge" => Choice::Merge,
                    "both" => Choice::Both,
                    "skip" => Choice::Skip,
                    "retry" => Choice::Retry,
                    "go" => Choice::Go,
                    _ => Choice::Cancel,
                };
                if let Some(j) = held(&self.jobs).get(&number(&v, "job")) {
                    let _ = j.answers.send((number(&v, "q"), Answer { choice, all: on(&v, "all") }));
                }
            }
            "pause" => {
                if let Some(j) = held(&self.jobs).get(&number(&v, "job")) {
                    j.ctl.pause(on(&v, "on"));
                    j.flight.iter().for_each(|f| f.rest(on(&v, "on")));
                }
            }
            "cancel" => {
                if let Some(j) = held(&self.jobs).get(&number(&v, "job")) {
                    j.ctl.cancel();
                    j.flight.iter().for_each(|f| f.unwanted());
                    let _ = j.answers.send((0, cancel()));
                }
            }
            "stop-measuring" => drop(held(&self.measuring).remove(&number(&v, "measure"))),
            "job" => self.start(v),
            what => {
                if what == "measure" {
                    held(&self.measuring).insert(number(&v, "id"));
                }
                let me = self.clone();
                std::thread::spawn(move || me.answer(&v));
            }
        }
    }

    /// Questions with one answer, which carries the same `id`.
    fn answer(&self, v: &Value) {
        let _flight = remote::enter(&far(v));
        let r = self.ask(v);
        let mut o = match r {
            Ok(Value::Null) => json!({}),
            Ok(o) => o,
            Err(e) => json!({ "error": readable(&e) }),
        };
        o["ev"] = "reply".into();
        o["id"] = v["id"].clone();
        self.out.send(o);
    }

    fn ask(&self, v: &Value) -> Res<Value> {
        let what = text(v, "do");
        match what {
            "hello" => return Ok(self.hello()),
            "pick" => return pick::check(v),
            "places" => return Ok(places(v)),
            "prefs" => return save_prefs(&v["prefs"]).map(|()| Value::Null),
            "resolve" => return info::resolve(text(v, "text"), &path(v, "base").unwrap_or_else(|_| home())),
            "complete" => {
                let base = path(v, "base").unwrap_or_else(|_| home());
                return Ok(json!({ "items": info::complete(text(v, "text"), &base) }));
            }
            "info" => {
                let list = paths(v);
                return Ok(match &list[..] {
                    [one] => info::of(one).ok_or("ya no existe")?,
                    _ => json!({ "many": list.len() }),
                });
            }
            "more" => {
                let p = path(v, "uri")?;
                let mut o = info::more(&p, &info::type_of(&p));
                o["thumb"] = thumbnails::thumbnail(&p, "x-large").ok().flatten().map(|t| uri::of(&t)).into();
                return Ok(o);
            }
            "measure" => {
                let id = number(v, "id");
                info::measure(&paths(v), |b, f, d, end| {
                    self.out.send(json!({ "ev": "measured", "id": id, "bytes": b, "files": f, "dirs": d, "done": end }));
                    held(&self.measuring).contains(&id) && !self.alone.load(Relaxed)
                });
                held(&self.measuring).remove(&id);
            }
            "programs" => return Ok(info::programs(&apps::Apps::load(), &paths(v))),
            "open" => return self.open(v),
            "set-default" => apps::set_default(text(v, "mime"), text(v, "app"))?,
            "terminal" => apps::terminal(&path(v, "uri")?, &[])?,
            "run" => {
                let p = path(v, "uri")?;
                apps::spawn(&mut Command::new(&p), p.parent().unwrap_or(Path::new("/")))
                    .map_err(|e| format!("«{}»: {e}", uri::name(&p)))?;
            }
            "wallpaper" => {
                let p = path(v, "uri")?;
                let me = std::env::current_exe().map_err(|e| e.to_string())?;
                apps::spawn(Command::new(me).args(["wallpaper", "--image", info::as_text(&p)?]), &home())?;
            }
            "copy" => {
                let list: Vec<String> = items(&v["uris"]).filter_map(Value::as_str).map(str::to_owned).collect();
                clip::set(&list, on(v, "cut"))?;
            }
            // What the menu of a folder has to know when it opens.
            "clip" => {
                let f = clip::files();
                let some = f.is_some();
                let (list, cut) = f.map(|f| (f.paths, f.cut)).unwrap_or_default();
                let picture = !some && clip::picture().is_some();
                return Ok(
                    json!({ "uris": list.iter().map(|p| uri::of(p)).collect::<Vec<_>>(), "cut": cut, "picture": picture, "templates": templates() }),
                );
            }
            // While somebody looks at the list of the network
            "discover" => {
                let found = Value::from(network::discover());
                *held(&self.found) = found.clone();
                return Ok(json!({ "found": found }));
            }
            "connect" => {
                let r = network::connect(v);
                self.send_net();
                return r;
            }
            "disconnect" => return self.disconnect(v),
            "forget-server" => {
                let r = network::forget(text(v, "server"));
                self.send_net();
                r?;
            }
            "phone" => {
                let r = phone::open(text(v, "phone"));
                self.send_net();
                return Ok(match r? {
                    phone::Opened::At(p) => json!({ "uri": uri::of(&p) }),
                    phone::Opened::Locked => json!({ "locked": true }),
                });
            }
            "drives" => {
                let c = self.bus().ok_or("no se puede hablar con el servicio de discos")?;
                let at = drives::act(c, text(v, "what"), text(v, "drive"), text(v, "password"))?;
                self.send_drives();
                return Ok(json!({ "uri": at.map(|p| uri::of(&p)) }));
            }
            _ => return Err(format!("orden desconocida: {what}")),
        }
        Ok(Value::Null)
    }

    fn hello(&self) -> Value {
        let dirs = disk::soon(Duration::from_secs(1), info::user_dirs).unwrap_or_default();
        let dirs: Vec<Value> =
            dirs.into_iter().map(|(k, p)| json!({ "key": k, "uri": uri::of(&p), "name": uri::name(&p) })).collect();
        json!({
            "home": uri::of(&home()), "dirs": dirs, "prefs": read_prefs(), "formats": archive::FORMATS,
            "trash": trash::is_full(), "drives": held(&self.drives).clone(), "net": held(&self.net).clone(),
        })
    }

    /// Servers and phones. `busy` has the programs that are using it.
    fn disconnect(&self, v: &Value) -> Res<Value> {
        let force = on(v, "force");
        let r = match text(v, "phone") {
            "" => network::disconnect(text(v, "server"), force),
            id => phone::eject(id, force),
        };
        self.send_net();
        match r {
            Ok(()) => Ok(Value::Null),
            Err(gvfs::Trouble::Busy(pids)) => {
                let mut who: Vec<String> = processes().into_iter().filter(|p| pids.contains(&p.0)).map(|p| p.1).collect();
                for own in who.iter_mut().filter(|n| ["liminal", "gio"].contains(&n.as_str())) {
                    *own = "Archivos".into();
                }
                who.sort();
                who.dedup();
                Ok(json!({ "busy": who }))
            }
            Err(gvfs::Trouble::Other(e)) => Err(e),
            Err(_) => Err("no se ha podido desconectar".into()),
        }
    }

    fn open(&self, v: &Value) -> Res<Value> {
        let all = apps::Apps::load();
        let files = paths(v);
        let mut groups: Vec<(String, Vec<PathBuf>)> = vec![];
        for f in files {
            fs::metadata(&f).map_err(|e| disk::about(&f, &e))?;
            let t = info::type_of(&f);
            let app = match text(v, "app") {
                "" => all.for_type(&t).first().map(|a| a.id.clone()),
                id => Some(id.to_owned()),
            };
            let Some(app) = app else {
                return Ok(
                    json!({ "choose": true, "error": readable(&format!("ningún programa abre los archivos de tipo «{}»", mime::describe(&t))) }),
                );
            };
            let _ = list::remember(&f, &t);
            match groups.iter_mut().find(|g| g.0 == app) {
                Some(g) => g.1.push(f),
                None => groups.push((app, vec![f])),
            }
        }
        groups.iter().try_for_each(|(app, files)| all.open(app, files))?;
        Ok(Value::Null)
    }

    /// Tells the window if something has changed.
    fn send_net(&self) {
        let mounts = gvfs::session().map(|c| gvfs::mounts(&c)).unwrap_or_default();
        let new = json!({ "servers": network::list(&mounts), "phones": phone::list(&mounts) });
        let mut old = held(&self.net);
        if *old != new {
            *old = new.clone();
            self.out.send(json!({ "ev": "net", "net": new }));
        }
    }

    fn watch_net(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || {
            me.send_net();
            if let Err(e) = gvfs::watch(|| me.send_net()) {
                eprintln!("liminal: servidores: {e}");
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = phone::watch(|| me.send_net()) {
                eprintln!("liminal: móviles: {e}");
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            remote::watch(|mount| {
                me.out.send(json!({ "ev": "lost", "host": remote::host_of(&mount.to_string_lossy()) }));
                me.send_net();
            });
        });
    }

    fn look_loop(&self, far: bool) {
        let mut failed: HashSet<(PathBuf, i64)> = HashSet::new();
        loop {
            let mut list = held(&self.looks);
            let (_, path, size) = loop {
                match list.iter().rposition(|l| remote::is_remote(&l.1) == far) {
                    Some(i) => break list.remove(i),
                    None => list = self.look.wait(list).unwrap_or_else(|e| e.into_inner()),
                }
            };
            drop(list);
            let _flight = remote::enter([&path]);
            let Ok(m) = fs::metadata(&path) else { continue };
            let mut o = json!({ "ev": "look", "u": uri::of(&path) });
            if far && (m.is_dir() || m.len() > FAR_LOOK) {
                // Going to fetch it would take longer than it is worth.
                continue;
            }
            if m.is_dir() {
                o["count"] = self.views.count(&path).into();
                self.out.send(o);
                continue;
            }
            if mime::database().by_name(&uri::name(&path)).is_none() && m.is_file() {
                let t = mime::sniff(&path);
                self.views.send_types(std::iter::once(t.to_owned()));
                (o["m"], o["k"]) = (t.into(), mime::kind(t).into());
            }
            let when = (path.clone(), std::os::unix::fs::MetadataExt::mtime(&m));
            if !failed.contains(&when) {
                match thumbnails::thumbnail(&path, &size) {
                    Ok(t) => o["thumb"] = t.map(|t| uri::of(&t)).into(),
                    Err(_) => drop(failed.insert(when)),
                }
            }
            self.out.send(o);
        }
    }

    fn send_drives(&self) {
        let new = Value::from(drives::list(self.bus()));
        let mut old = held(&self.drives);
        if *old != new {
            *old = new.clone();
            self.out.send(json!({ "ev": "drives", "drives": new }));
        }
    }

    fn watch_drives(self: Arc<Self>) {
        self.send_drives();
        let other = self.clone();
        // Free space changes without anyone telling.
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(20));
                other.send_drives();
            }
        });
        if let Some(c) = self.bus()
            && let Err(e) = drives::watch(c, || self.send_drives())
        {
            eprintln!("liminal: discos: {e}");
        }
    }

    fn start(self: &Arc<Self>, v: Value) {
        let job = number(&v, "job");
        let (tx, rx) = mpsc::channel();
        let ctl = Arc::new(Control::default());
        held(&self.jobs).insert(job, Running { ctl: ctl.clone(), flight: None, answers: tx });
        let me = self.clone();
        // Folders inside folders are walked with recursion.
        let thread = std::thread::Builder::new().stack_size(32 << 20).spawn(move || {
            let all = if text(&v, "kind") == "paste" { clip::files().map(|f| f.paths).unwrap_or_default() } else { vec![] };
            let flight = Arc::new(remote::enter(far(&v).iter().chain(&all)));
            held(&me.jobs).entry(job).and_modify(|j| j.flight = Some(flight.clone()));
            let mut q = 0;
            let mut ask = |question: Question| {
                if me.alone.load(Relaxed) {
                    return cancel();
                }
                q += 1;
                let mut o = describe(&question);
                (o["ev"], o["job"], o["q"]) = ("ask".into(), job.into(), q.into());
                me.out.send(o);
                flight.rest(true);
                let answer = loop {
                    match rx.recv() {
                        Ok((n, a)) if n == q || n == 0 => break a,
                        Ok(_) => {}
                        Err(_) => break cancel(),
                    }
                };
                flight.rest(false);
                answer
            };
            let mut speed = Speed::default();
            let mut report = |p: &Progress| {
                flight.alive();
                let mut o = json!({
                    "ev": "progress", "job": job, "phase": p.phase, "bytes": p.bytes, "total": p.total,
                    "files": p.files, "nfiles": p.nfiles, "name": p.name,
                });
                if let Some((s, left)) = speed.of(p) {
                    (o["speed"], o["left"]) = (s.into(), left.into());
                }
                me.out.send(o);
            };
            let mut j = Job::new(&ctl, &mut ask, &mut report);
            let result = me.work(&mut j, &v);
            let (steps, results) = (std::mem::take(&mut j.steps), std::mem::take(&mut j.results));
            let (notes, skipped, files) = (std::mem::take(&mut j.notes), j.skipped, j.progress.nfiles);
            let mut near: HashSet<PathBuf> = paths(&v).into_iter().chain(path(&v, "to")).collect();
            near.extend(items(&v["pairs"]).filter_map(|p| uri::path(text(p, "u"))));
            near.extend(results.iter().cloned());
            near.extend(near.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).collect::<Vec<_>>());
            me.views.touch(&near, if text(&v, "kind") == "rename" { &results } else { &[] });
            me.end(&v, result, steps, json!({
                "results": results.iter().map(|p| uri::of(p)).collect::<Vec<_>>(), "notes": notes, "skipped": skipped, "files": files,
            }));
        });
        if thread.is_err() {
            held(&self.jobs).remove(&job);
            self.out.send(json!({ "ev": "done", "job": job, "state": "failed", "error": readable("no queda memoria") }));
        }
    }

    fn work(&self, j: &mut Job, v: &Value) -> R {
        let fail = Stop::Failed;
        let list = paths(v);
        let to = || path(v, "to").map_err(Stop::Failed);
        match text(v, "kind") {
            "copy" => j.transfer(&list, &to()?, false),
            "move" => j.transfer(&list, &to()?, true),
            // As in other systems: within the same disk things are moved, and to another they are copied.
            "drop" => {
                use std::os::unix::fs::MetadataExt;
                // Servers all look like the same disk.
                let (to, dev) = (to()?, |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), remote::mount_name(p))));
                let here = fs::metadata(&to).ok().map(|m| (m.dev(), remote::mount_name(&to)));
                j.transfer(&list, &to, list.iter().all(|p| dev(p) == here))
            }
            "paste" => self.paste(j, &to()?),
            "duplicate" => {
                let pairs: Vec<_> = list.iter().map(|p| (p.clone(), p.clone())).collect();
                j.transfer_to(&pairs, false, "copia")
            }
            "link" => {
                let to = to()?;
                list.iter().try_for_each(|p| j.link(p, &to))
            }
            "trash" => j.trash(&list),
            "delete" => j.delete(&list),
            "empty" => j.delete(&trash::list().into_iter().map(|i| i.file).collect::<Vec<_>>()),
            "restore" => j.restore(&list),
            "rename" => {
                let pairs = items(&v["pairs"]).filter_map(|p| Some((uri::path(text(p, "u"))?, text(p, "n").to_owned())));
                j.rename(&pairs.collect::<Vec<_>>())
            }
            "mkdir" => j.create(&to()?.join(disk::check_name(text(v, "name")).map_err(fail)?), None, true),
            "mkfile" => {
                let like = uri::path(text(v, "like"));
                j.create(&to()?.join(disk::check_name(text(v, "name")).map_err(fail)?), like.as_deref(), false)
            }
            "compress" => archive::compress(j, &list, &to()?, text(v, "name"), text(v, "format")),
            "extract" => {
                let to = to()?;
                list.iter().try_for_each(|f| archive::extract(j, f, &to, text(v, "password")))
            }
            "chmod" => j.chmod(&list, number(v, "set") as u32, number(v, "clear") as u32, on(v, "inside")),
            k @ ("undo" | "redo") => {
                let from = if k == "undo" { &self.undo } else { &self.redo };
                let Some(past) = held(from).pop() else { return Err(fail("no hay nada que deshacer".into())) };
                let done = j.undo(&past.steps);
                if done.is_err() && j.steps.is_empty() {
                    held(from).push(past);
                }
                done
            }
            k => Err(fail(format!("orden desconocida: {k}"))),
        }
    }

    fn paste(&self, j: &mut Job, to: &Path) -> R {
        if let Some(f) = clip::files() {
            j.transfer(&f.paths, to, f.cut)?;
            if f.cut {
                clip::clear_if(&f.paths);
            }
            return Ok(());
        }
        let Some(data) = clip::picture() else {
            return Err(Stop::Failed("no hay archivos en el portapapeles".into()));
        };
        let failed = |e| Stop::Failed(disk::about(to, &e));
        if remote::is_phone(to) {
            let near = runtime_file(&format!("liminal-pegado-{}.png", std::process::id()));
            let done = fs::write(&near, data).map_err(failed);
            let at = disk::free_name(&to.join(format!("Imagen {}.png", now("%Y-%m-%d %H.%M.%S"))), false, "");
            let done = done.and_then(|()| j.send_to_phone(&near, at));
            let _ = fs::remove_file(near);
            return done;
        }
        super::ops::with_temporary(to, |temp| {
            fs::write(temp, data).map_err(failed)?;
            j.publish(temp, to.join(format!("Imagen {}.png", now("%Y-%m-%d %H.%M.%S"))), false)
        })
    }

    fn end(&self, v: &Value, result: R, steps: Vec<Step>, mut o: Value) {
        let kind = text(v, "kind");
        // What was done until it was cancelled can also be undone.
        o["changed"] = (!steps.is_empty()).into();
        if !steps.is_empty() {
            let past = Past { kind: v["past"].as_str().unwrap_or(kind).to_owned(), steps };
            let to = if kind == "undo" { &self.redo } else { &self.undo };
            if !matches!(kind, "undo" | "redo") {
                held(&self.redo).clear();
            }
            let mut to = held(to);
            to.push(past);
            if to.len() > PAST {
                to.remove(0);
            }
        }
        let state = match &result {
            Ok(()) => "ok",
            Err(Stop::Cancelled) => "cancelled",
            Err(Stop::Failed(e)) => {
                o["error"] = readable(e).into();
                "failed"
            }
        };
        let last = |l: &Mutex<Vec<Past>>| held(l).last().map(|p| p.kind.clone());
        (o["undo"], o["redo"]) = (last(&self.undo).into(), last(&self.redo).into());
        (o["ev"], o["job"], o["kind"], o["state"]) = ("done".into(), v["job"].clone(), kind.into(), state.into());
        o["trash"] = trash::is_full().into();
        self.out.send(o);
        self.views.refresh_trash();
        self.send_drives();
        held(&self.jobs).remove(&number(v, "job"));
        self.ended.notify_all();
    }
}

fn describe(q: &Question) -> Value {
    let file = |p: &Path| {
        let mut v = list::Entry::from_path(p.into()).map(|e| e.json()).unwrap_or_else(|_| json!({ "n": uri::name(p) }));
        v["p"] = list::short(p.parent().unwrap_or(Path::new("/"))).into();
        v
    };
    match q {
        Question::Exists { from, to, merge, nested } => {
            json!({ "what": "exists", "from": file(from), "to": file(to), "merge": merge, "nested": nested })
        }
        Question::Failed { path, error } => json!({ "what": "failed", "from": file(path), "error": readable(error) }),
        Question::NoTrash { path, error } => json!({ "what": "notrash", "from": file(path), "error": readable(error) }),
        Question::NoSpace { need, free } => json!({ "what": "nospace", "need": need, "free": free }),
    }
}

/// Favourites with their name, and whether they still exist.
/// The documents that can be made from those of the user.
fn templates() -> Vec<Value> {
    let dir = info::user_dirs().into_iter().find(|d| d.0 == "templates").map(|d| d.1);
    let files = dir.and_then(|d| fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path());
    let mut files: Vec<PathBuf> = files.filter(|p| p.is_file()).collect();
    files.sort();
    files.iter().map(|p| json!({ "uri": uri::of(p), "name": uri::name(p) })).collect()
}

fn places(v: &Value) -> Value {
    // A favorite of a server that does not answer must not hold up the others.
    let exists = |p: &Path| if remote::is_remote(p) { !remote::is_lost(p) } else { p.is_dir() };
    let one = |p: PathBuf| json!({ "uri": uri::of(&p), "name": uri::name(&p), "exists": exists(&p), "path": list::short(&p) });
    json!({ "places": paths(v).into_iter().map(one).collect::<Vec<_>>() })
}

/// Average of the last seconds, or the number would jump all the time.
#[derive(Default)]
struct Speed {
    samples: std::collections::VecDeque<(Instant, u64)>,
}

impl Speed {
    /// Bytes per second, and seconds left.
    fn of(&mut self, p: &Progress) -> Option<(u64, u64)> {
        let now = Instant::now();
        if self.samples.back().is_some_and(|s| p.bytes < s.1 || now - s.0 > Duration::from_secs(2)) {
            // It was paused, or a file is being repeated.
            self.samples.clear();
        }
        self.samples.push_back((now, p.bytes));
        while self.samples.front().is_some_and(|s| now - s.0 > Duration::from_secs(4)) {
            self.samples.pop_front();
        }
        let first = self.samples.front()?;
        let time = (now - first.0).as_secs_f64();
        let speed = (p.bytes - first.1) as f64 / time;
        (time > 0.5 && speed > 0.0).then(|| (speed as u64, (p.total.saturating_sub(p.bytes) as f64 / speed) as u64))
    }
}
