//! `org.freedesktop.impl.portal.FileChooser`: the dialog to open and save files of every program.
//!
//! D-Bus starts this service when a program asks for a file. The dialog is drawn by `elegir.qml`, which connects to a
//! socket of ours, and both exchange one JSON object per line. Whatever happens to it, the program gets an answer: if it
//! can't start, another portal attends to the request; if it dies half way, it is as if it had been cancelled.
use super::{apps, disk::soon, uri};
use crate::util::*;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, mpsc},
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::{Message, Type as Kind},
    names::UniqueName,
    zvariant::{DeserializeDict, OwnedObjectPath, SerializeDict, Structure, Type},
};

const NAME: &str = "org.freedesktop.impl.portal.desktop.liminal";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
/// Those that attend if our window can't, in order.
const RESERVE: [&str; 2] = ["org.freedesktop.impl.portal.desktop.kde", "org.freedesktop.impl.portal.desktop.gtk"];
/// How long a disk may take to answer.
const DISK: Duration = Duration::from_secs(2);
/// How long the window may take to start. In a slow computer that has just been turned on, several seconds.
const START: Duration = Duration::from_secs(20);
/// How long it is kept afterwards: whoever attaches one file usually attaches another.
const KEEP: Duration = Duration::from_secs(60);
/// Programs whose last folder is remembered.
const REMEMBERED: usize = 60;

type Filter = (String, Vec<(u32, String)>);
/// Its identifier, its name, what can be chosen (nothing: yes or no) and the initial value.
type Choice = (String, String, Vec<(String, String)>, String);

#[derive(DeserializeDict, Type, Default)]
#[zvariant(signature = "dict")]
struct Options {
    accept_label: Option<String>,
    multiple: Option<bool>,
    directory: Option<bool>,
    filters: Option<Vec<Filter>>,
    current_filter: Option<Filter>,
    choices: Option<Vec<Choice>>,
    current_name: Option<String>,
    current_folder: Option<Vec<u8>>,
    current_file: Option<Vec<u8>>,
    files: Option<Vec<Vec<u8>>>,
}

#[derive(SerializeDict, Type, Default)]
#[zvariant(signature = "dict")]
struct Results {
    uris: Option<Vec<String>>,
    current_filter: Option<Filter>,
    choices: Option<Vec<(String, String)>>,
    writable: Option<bool>,
}

/// What is heard about a request.
enum Said {
    Shown,
    Answer(Value),
    /// The window has died.
    Gone,
    /// The program no longer wants it.
    Unwanted,
}

enum Outcome {
    Answer(Value),
    Cancelled,
    /// Our window has not even appeared.
    Nobody,
}

enum Waiting {
    Window(u64, mpsc::Sender<Said>),
    Reserve(&'static str),
}

#[derive(Default)]
struct Link {
    child: Option<Child>,
    stream: Option<UnixStream>,
    /// Which connection it is: the end of the previous one does not matter to the new one.
    turn: u64,
}

struct Portal {
    bus: Connection,
    socket: PathBuf,
    link: Mutex<Link>,
    linked: Condvar,
    waiting: Mutex<HashMap<String, Waiting>>,
    next: Mutex<u64>,
    last: Mutex<Instant>,
    /// The dialogs that are already in their place, by their address in Hyprland.
    placed: Mutex<HashSet<String>>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// D-Bus starts it when a program asks, and it ends with its window when nobody has asked for a while.
pub fn run() -> Res<i32> {
    let wrong = |e: zbus::Error| format!("D-Bus: {e}");
    let bus = Connection::session().map_err(wrong)?;
    // Before having the name, so that no call is lost
    let calls = MessageIterator::from(&bus);
    let socket = runtime_file(&format!("elegir-{}.sock", std::process::id()));
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).map_err(|e| fail(&socket, e))?;
    let me = Arc::new(Portal {
        bus,
        socket,
        link: Default::default(),
        linked: Condvar::new(),
        waiting: Default::default(),
        next: Default::default(),
        last: Mutex::new(Instant::now()),
        placed: Default::default(),
    });
    let other = me.clone();
    std::thread::spawn(move || listener.incoming().flatten().for_each(|s| other.connect(s)));
    let other = me.clone();
    std::thread::spawn(move || {
        calls.flatten().for_each(|m| other.attend(m));
        // Without D-Bus nobody can ask nor be answered.
        other.finish();
        std::process::exit(0);
    });
    loop {
        me.bus.request_name(NAME).map_err(wrong)?;
        while !me.idle() {
            std::thread::sleep(Duration::from_secs(2));
        }
        // Whoever calls from now on starts another one; whoever called just before is still attended to here.
        me.bus.release_name(NAME).map_err(wrong)?;
        std::thread::sleep(Duration::from_millis(300));
        if me.idle() {
            break;
        }
    }
    me.finish();
    Ok(0)
}

/// `:1.42` from `/org/freedesktop/portal/desktop/request/1_42/token`: who has asked, although the call comes from the portal.
fn sender(handle: &str) -> Option<String> {
    let who = handle.strip_prefix("/org/freedesktop/portal/desktop/request/")?.split('/').next()?;
    Some(format!(":{}", who.replace('_', ".")))
}

fn parent_of(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(") ")?.1.split(' ').nth(1)?.parse().ok()
}

/// The window of the program: that of its process or of the one that started it and, of a sandbox, where the process says
/// nothing, that of its class. Of several, the last one used.
fn window_of(windows: &Value, pid: Option<u32>, app: &str) -> Option<Value> {
    let best = |fits: &dyn Fn(&Value) -> bool| {
        let all = items(windows).filter(|w| w["mapped"] != false && fits(w));
        all.min_by_key(|w| w["focusHistoryID"].as_i64().unwrap_or(i64::MAX)).cloned()
    };
    let line = std::iter::successors(pid, |p| parent_of(*p).filter(|p| *p > 1)).take(12);
    for p in line {
        if let Some(w) = best(&|w| w["pid"].as_u64() == Some(p.into())) {
            return Some(w);
        }
    }
    let is = |w: &Value, k: &str| w[k].as_str().is_some_and(|c| !app.is_empty() && c.eq_ignore_ascii_case(app));
    best(&|w| is(w, "class") || is(w, "initialClass"))
}

fn pair(v: &Value) -> Option<(i64, i64)> {
    Some((v[0].as_i64()?, v[1].as_i64()?))
}

/// Position and size.
type Place = ((i64, i64), (i64, i64));

/// Where a window of this size is in the middle of that one, without leaving its screen, and its size if it has to be
/// smaller to fit: it was given that of the screen where it was opened, which may not be this one.
fn middle(parent: &Value, monitor: &Value, (w, h): (i64, i64)) -> Option<Place> {
    let ((px, py), (pw, ph)) = (pair(&parent["at"])?, pair(&parent["size"])?);
    let scale = monitor["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
    let side = |k: &str| monitor[k].as_f64().map(|n| (n / scale) as i64);
    let (mut mw, mut mh) = (side("width")?, side("height")?);
    if monitor["transform"].as_i64().unwrap_or(0) % 2 == 1 {
        (mw, mh) = (mh, mw);
    }
    let edge = |i: usize| monitor["reserved"][i].as_i64().unwrap_or(0) + 8;
    let (w, h) = (w.min(mw - edge(0) - edge(2)), h.min(mh - edge(1) - edge(3)));
    let (left, top) = (monitor["x"].as_i64()? + edge(0), monitor["y"].as_i64()? + edge(1));
    let (right, bottom) = (monitor["x"].as_i64()? + mw - edge(2) - w, monitor["y"].as_i64()? + mh - edge(3) - h);
    Some((((px + (pw - w) / 2).min(right).max(left), (py + (ph - h) / 2).min(bottom).max(top)), (w, h)))
}

/// The label of a button of GTK: `_Abrir` marks its shortcut key.
fn label(text: &str) -> String {
    text.replace("__", "\u{0}").replace('_', "").replace('\u{0}', "_")
}

/// One line, and not endless: it is written by the program that asks.
fn short(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// Paths come as bytes that end in zero.
fn path(bytes: &[u8]) -> Option<PathBuf> {
    let bytes = bytes.strip_suffix(b"\0").unwrap_or(bytes);
    let p = PathBuf::from(OsString::from_vec(bytes.to_vec()));
    (p.is_absolute() && !bytes.contains(&0)).then(|| uri::clean(&p))
}

/// The folder, or the nearest one that exists.
fn existing(p: PathBuf) -> PathBuf {
    p.ancestors().find(|a| a.is_dir()).unwrap_or(Path::new("/")).into()
}

fn memory() -> PathBuf {
    state().join("liminal/chooser.json")
}

fn filter_json(f: &Filter) -> Value {
    let of = |kind: u32| f.1.iter().filter(|p| p.0 == kind).map(|p| p.1.as_str()).collect::<Vec<_>>();
    let name = if f.0.trim().is_empty() { of(0).join(", ") } else { short(&f.0) };
    json!({ "name": name, "globs": of(0), "types": of(1) })
}

/// The filters that are offered and which is the first one. One that is not in the list is used alone.
fn filters(o: &Options) -> (Vec<Filter>, usize) {
    let mut all = o.filters.clone().unwrap_or_default();
    match &o.current_filter {
        Some(f) if all.is_empty() => {
            all.push(f.clone());
            (all, 0)
        }
        Some(f) => {
            let at = all.iter().position(|a| a == f).unwrap_or(0);
            (all, at)
        }
        None => (all, 0),
    }
}

impl Portal {
    fn idle(&self) -> bool {
        held(&self.waiting).is_empty() && held(&self.last).elapsed() > KEEP
    }

    fn finish(&self) {
        let _ = fs::remove_file(&self.socket);
        if let Some(mut c) = held(&self.link).child.take() {
            signal(c.id() as i32, libc::SIGTERM);
            let _ = c.wait();
        }
    }

    /// A call of D-Bus.
    fn attend(self: &Arc<Self>, m: Message) {
        if m.message_type() != Kind::MethodCall {
            return;
        }
        let h = m.header();
        let (interface, member) = (h.interface().map(|i| i.as_str()).unwrap_or_default(), h.member().map(|i| i.as_str()));
        let sent = match (interface, member.unwrap_or_default()) {
            (CHOOSER, "OpenFile" | "SaveFile" | "SaveFiles") => {
                *held(&self.last) = Instant::now();
                let (me, m) = (self.clone(), m.clone());
                std::thread::spawn(move || {
                    if let Err(e) = me.choose(&m) {
                        eprintln!("liminal: {e}");
                    }
                    *held(&me.last) = Instant::now();
                });
                return;
            }
            (REQUEST, "Close") => {
                self.close(h.path().map(|p| p.as_str()).unwrap_or_default());
                self.bus.reply(&h, &())
            }
            ("org.freedesktop.DBus.Peer", "Ping") => self.bus.reply(&h, &()),
            ("org.freedesktop.DBus.Properties", "GetAll") => self.bus.reply(&h, &HashMap::<String, zbus::zvariant::Value>::new()),
            _ => self.bus.reply_error(&h, "org.freedesktop.DBus.Error.UnknownMethod", &"no existe"),
        };
        if let Err(e) = sent {
            eprintln!("liminal: D-Bus: {e}");
        }
    }

    fn close(&self, handle: &str) {
        let reserve = match held(&self.waiting).get(handle) {
            Some(Waiting::Window(id, say)) => {
                let _ = say.send(Said::Unwanted);
                Err(*id)
            }
            Some(Waiting::Reserve(name)) => Ok(*name),
            None => return,
        };
        match reserve {
            Ok(name) => drop(self.bus.call_method(Some(name), handle, Some(REQUEST), "Close", &())),
            Err(id) => drop(self.tell(&json!({ "do": "close", "id": id }))),
        }
    }

    fn choose(&self, m: &Message) -> Res {
        let wrong = |e: zbus::Error| format!("D-Bus: {e}");
        let h = m.header();
        let member = h.member().map(|i| i.as_str()).unwrap_or_default();
        let body = m.body();
        let (handle, app, _, title, o) = match body.deserialize::<(OwnedObjectPath, String, String, String, Options)>() {
            Ok(b) => b,
            Err(e) => {
                let _ = self.bus.reply_error(&h, "org.freedesktop.DBus.Error.InvalidArgs", &e.to_string());
                return Err(format!("petición no válida: {e}"));
            }
        };
        let (filters, filter) = filters(&o);
        let (question, who) = self.question(member, handle.as_str(), &app, &title, &o, &filters, filter);
        let outcome = self.ask(handle.as_str(), question);
        let mut whole = false;
        let (code, results) = match outcome {
            Outcome::Nobody => return self.reserve(m, handle.as_str(), member),
            Outcome::Cancelled => (1, Results::default()),
            Outcome::Answer(v) => {
                whole = o.directory == Some(true) && member == "OpenFile";
                let member = member.to_owned();
                match soon(DISK, move || results(&v, &member, &o, filters)).flatten() {
                    Some(r) => (0, r),
                    None => (1, Results::default()),
                }
            }
        };
        if let Some(first) = results.uris.iter().flatten().next().and_then(|u| uri::path(u)) {
            remember(&who, if whole { &first } else { first.parent().unwrap_or(Path::new("/")) });
        }
        self.bus.reply(&h, &(code as u32, results)).map_err(wrong)
    }

    /// What the window has to know, and the name under which the last folder of this program is kept.
    #[allow(clippy::too_many_arguments)]
    fn question(
        &self,
        member: &str,
        handle: &str,
        app: &str,
        title: &str,
        o: &Options,
        filters: &[Filter],
        filter: usize,
    ) -> (Value, String) {
        let bus = DBusProxy::new(&self.bus).ok();
        let pid = sender(handle).and_then(|s| {
            let who = UniqueName::try_from(s).ok()?;
            bus?.get_connection_unix_process_id(who.into()).ok()
        });
        let parent = window_of(&hyprland("clients"), pid, app);
        let class = parent.as_ref().and_then(|w| w["class"].as_str()).unwrap_or_default();
        let who = if app.is_empty() { class } else { app };
        let kind = match member {
            "SaveFile" => "save",
            "SaveFiles" => "folder",
            _ if o.directory == Some(true) => "folder",
            _ => "open",
        };
        let file = o.current_file.as_deref().and_then(path).filter(|_| member == "SaveFile");
        let asked = file.as_ref().and_then(|f| f.parent().map(Path::to_path_buf));
        let asked = asked.or_else(|| o.current_folder.as_deref().and_then(path));
        let last = || read_json(&memory())?[who]["folder"].as_str().and_then(uri::path);
        let start = asked.or_else(last).unwrap_or_else(super::disk::home);
        let there = file.clone();
        let (start, there) =
            soon(DISK, move || (existing(start), there.filter(|f| f.exists()))).unwrap_or_else(|| (super::disk::home(), None));
        let name = file.as_ref().map(|f| uri::name(f)).or_else(|| o.current_name.clone());
        let choices: Vec<Value> = o
            .choices
            .iter()
            .flatten()
            .map(|(id, name, options, value)| {
                let options: Vec<Value> =
                    options.iter().map(|(id, name)| json!({ "id": id, "name": short(&label(name)) })).collect();
                json!({ "id": id, "name": short(&label(name)), "options": options, "value": value })
            })
            .collect();
        let v = json!({
            "do": "pick", "kind": kind, "title": short(title), "accept": o.accept_label.as_deref().map(|l| short(&label(l))),
            "multiple": o.multiple == Some(true) && member == "OpenFile", "start": uri::of(&start),
            "select": there.iter().map(|f| uri::of(f)).collect::<Vec<_>>(),
            "name": name.unwrap_or_default(), "filters": filters.iter().map(filter_json).collect::<Vec<_>>(), "filter": filter,
            "choices": choices, "program": program(who), "parent": parent.as_ref().map(|w| w["address"].clone()),
        });
        (v, who.to_owned())
    }

    /// Shows the dialog and waits for what the user says, however long it takes.
    fn ask(&self, handle: &str, mut question: Value) -> Outcome {
        let mut outcome = Outcome::Nobody;
        // The window may be closing just when it is asked: then another one is started.
        for _ in 0..2 {
            let (say, hear) = mpsc::channel();
            let id = {
                let mut n = held(&self.next);
                *n += 1;
                *n
            };
            question["id"] = id.into();
            held(&self.waiting).insert(handle.into(), Waiting::Window(id, say));
            if let Err(e) = self.start().and_then(|()| self.tell(&question)) {
                eprintln!("liminal: {e}");
                break;
            }
            match hear.recv_timeout(START) {
                Ok(Said::Shown) => {
                    self.place(question["parent"].as_str());
                    outcome = match hear.recv() {
                        Ok(Said::Answer(v)) => Outcome::Answer(v),
                        _ => Outcome::Cancelled,
                    };
                    break;
                }
                Ok(Said::Gone) => continue,
                Ok(_) => {
                    outcome = Outcome::Cancelled;
                    break;
                }
                Err(_) => {
                    eprintln!("liminal: la ventana para elegir archivos no responde");
                    if let Some(c) = &held(&self.link).child {
                        signal(c.id() as i32, libc::SIGKILL);
                    }
                    break;
                }
            }
        }
        held(&self.waiting).remove(handle);
        outcome
    }

    /// Takes the dialog that has just appeared to the window that asked for it: Hyprland leaves it in the middle of the
    /// screen, and it may be about a window of one side or of another workspace.
    fn place(&self, parent: Option<&str>) {
        let Some(pid) = held(&self.link).child.as_ref().map(Child::id) else { return };
        for _ in 0..40 {
            let all = hyprland("clients");
            let new = |w: &&Value| w["pid"].as_u64() == Some(pid.into()) && w["mapped"] != false;
            let mine = items(&all).filter(new).find(|w| w["address"].as_str().is_some_and(|a| !held(&self.placed).contains(a)));
            let Some(mine) = mine else {
                std::thread::sleep(Duration::from_millis(25));
                continue;
            };
            let address = mine["address"].as_str().unwrap_or_default();
            held(&self.placed).insert(address.into());
            let Some(parent) = items(&all).find(|w| parent.is_some() && w["address"].as_str() == parent) else { return };
            let order = |what: &str, how: String| {
                quiet("hyprctl", &["dispatch", &format!("hl.dsp.window.{what}({{ {how}, window = \"address:{address}\" }})")])
            };
            let space = parent["workspace"]["id"].as_i64().filter(|id| *id > 0 && mine["workspace"]["id"].as_i64() != Some(*id));
            if let Some(id) = space {
                order("move", format!("workspace = {id}, follow = false"));
            }
            let monitors = monitors();
            let monitor = monitors.iter().find(|m| m["id"] == parent["monitor"]);
            let (Some(size), Some(at)) = (pair(&mine["size"]), pair(&mine["at"])) else { return };
            let Some(((x, y), (w, h))) = monitor.and_then(|m| middle(parent, m, size)) else { return };
            if (w, h) != size {
                order("resize", format!("x = {w}, y = {h}, \"exact\""));
            }
            if (w, h) != size || (at.0 - x).abs().max((at.1 - y).abs()) > 24 {
                order("move", format!("x = {x}, y = {y}"));
            }
            return;
        }
    }

    /// Another portal shows its own dialog.
    fn reserve(&self, m: &Message, handle: &str, member: &str) -> Res {
        let h = m.header();
        let body = m.body();
        let args: Structure = body.deserialize().map_err(|e| format!("D-Bus: {e}"))?;
        for name in RESERVE {
            held(&self.waiting).insert(handle.into(), Waiting::Reserve(name));
            let answer = self.bus.call_method(Some(name), OBJECT, Some(CHOOSER), member, &args);
            held(&self.waiting).remove(handle);
            match answer {
                Ok(a) => {
                    let body = a.body();
                    let said: Structure = body.deserialize().map_err(|e| format!("D-Bus: {e}"))?;
                    return self.bus.reply(&h, &said).map_err(|e| format!("D-Bus: {e}"));
                }
                Err(e) => eprintln!("liminal: {name}: {e}"),
            }
        }
        self.bus.reply(&h, &(2u32, Results::default())).map_err(|e| format!("D-Bus: {e}"))
    }

    /// Makes sure that the window is there and listening.
    fn start(&self) -> Res {
        let mut link = held(&self.link);
        if link.stream.is_some() {
            return Ok(());
        }
        if let Some(mut c) = link.child.take() {
            signal(c.id() as i32, libc::SIGKILL);
            let _ = c.wait();
        }
        let file = shell_dir().join("elegir.qml");
        if !file.is_file() {
            return Err(format!("no existe {}", file.display()));
        }
        let mut c = Command::new("qs");
        c.args(["-n", "-p"]).arg(&file).env("LIMINAL_PICKER", &self.socket).env("QT_IMAGEIO_MAXALLOC", "1536").process_group(0);
        // Nothing of the theme of KDE is seen in it, and loading it is part of what the user waits for
        c.env("QT_QPA_PLATFORMTHEME", "");
        let c = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        link.child = Some(c.map_err(|e| format!("qs: {e}"))?);
        let since = Instant::now();
        while link.stream.is_none() {
            let dead = link.child.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)));
            if dead || since.elapsed() > START {
                return Err("no se pudo abrir la ventana para elegir archivos".into());
            }
            link = self.linked.wait_timeout(link, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
        }
        Ok(())
    }

    fn tell(&self, v: &Value) -> Res {
        let link = held(&self.link);
        let mut s = link.stream.as_ref().ok_or("la ventana para elegir archivos se ha cerrado")?;
        s.write_all(format!("{v}\n").as_bytes()).map_err(|e| e.to_string())
    }

    /// The window has connected.
    fn connect(self: &Arc<Self>, s: UnixStream) {
        // A window that does not read must not stop the others.
        let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
        let Ok(reader) = s.try_clone() else { return };
        let turn = {
            let mut link = held(&self.link);
            link.turn += 1;
            link.stream = Some(s);
            link.turn
        };
        self.linked.notify_all();
        let me = self.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                me.hear(v);
            }
            {
                let mut link = held(&me.link);
                if link.turn != turn {
                    return;
                }
                link.stream = None;
            }
            for w in held(&me.waiting).values() {
                if let Waiting::Window(_, say) = w {
                    let _ = say.send(Said::Gone);
                }
            }
        });
    }

    fn hear(&self, v: Value) {
        let waiting = held(&self.waiting);
        let of = waiting.values().find_map(|w| match w {
            Waiting::Window(id, say) if v["id"].as_u64() == Some(*id) => Some(say),
            _ => None,
        });
        if let Some(say) = of {
            let _ = say.send(if v["ev"] == "shown" { Said::Shown } else { Said::Answer(v) });
        }
    }
}

/// What the program receives: only what has been chosen. None if it was cancelled.
fn results(v: &Value, member: &str, o: &Options, filters: Vec<Filter>) -> Option<Results> {
    let chosen: Vec<PathBuf> = items(&v["uris"]).filter_map(Value::as_str).filter_map(uri::path).collect();
    let first = chosen.first()?;
    let uris: Vec<PathBuf> = match member {
        // Several files to save in the folder, without stepping on those that are there nor on each other
        "SaveFiles" => {
            let mut out: Vec<PathBuf> = vec![];
            for name in o.files.iter().flatten() {
                let name = OsString::from_vec(name.strip_suffix(b"\0").unwrap_or(name).to_vec());
                let last = Path::new(&name).file_name().filter(|n| !n.as_bytes().contains(&0))?;
                let mut free = super::disk::free_name(&first.join(last), false, "");
                let (stem, ext) = super::disk::split(last, false);
                let mut n = 2;
                while out.contains(&free) || super::disk::exists(&free) {
                    free = first.join(OsString::from_vec([stem, format!(" ({n})").as_bytes(), ext].concat()));
                    n += 1;
                }
                out.push(free);
            }
            out
        }
        "OpenFile" if o.multiple == Some(true) => chosen,
        _ => vec![first.clone()],
    };
    let offered = o.choices.as_deref().unwrap_or_default();
    let choices =
        offered.iter().map(|(id, _, _, old)| (id.clone(), v["choices"][id].as_str().unwrap_or(old).to_owned())).collect();
    Some(Results {
        writable: (member == "OpenFile").then(|| uris.iter().all(|p| super::disk::writable(p))),
        uris: Some(uris.iter().map(|p| uri::of(p)).collect()),
        current_filter: v["filter"].as_u64().and_then(|i| filters.into_iter().nth(i as usize)),
        choices: (!offered.is_empty()).then_some(choices),
    })
}

/// How the user knows the program.
fn program(id: &str) -> String {
    static ALL: OnceLock<apps::Apps> = OnceLock::new();
    if id.is_empty() {
        return String::new();
    }
    let all = ALL.get_or_init(apps::Apps::load);
    let known = all.get(&format!("{id}.desktop")).or_else(|| all.get(&format!("{}.desktop", id.to_lowercase())));
    known.map_or_else(|| short(id), |a| short(&a.name))
}

fn remember(who: &str, dir: &Path) {
    let _turn = lock("chooser");
    let mut v = read_json(&memory()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    let Some(all) = v.as_object_mut() else { return };
    all.insert(who.into(), json!({ "folder": uri::of(dir), "when": epoch() }));
    while all.len() > REMEMBERED {
        let Some(old) = all.iter().min_by_key(|(_, v)| v["when"].as_i64()).map(|(k, _)| k.clone()) else { break };
        all.remove(&old);
    }
    if let Err(e) = write_json(&memory(), &v) {
        eprintln!("liminal: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_asks() {
        assert_eq!(sender("/org/freedesktop/portal/desktop/request/1_42/gtk5").as_deref(), Some(":1.42"));
        assert_eq!(sender("/otra/cosa"), None);
        let me = std::process::id();
        let windows = json!([
            { "address": "0x1", "pid": 1, "class": "otro", "focusHistoryID": 0 },
            { "address": "0x2", "pid": me, "class": "a", "focusHistoryID": 5 },
            { "address": "0x3", "pid": me, "class": "a", "focusHistoryID": 2 },
            { "address": "0x4", "pid": 9, "class": "org.x.Notas", "focusHistoryID": 7 },
        ]);
        let of = |pid, app| window_of(&windows, pid, app).map(|w| w["address"].as_str().unwrap_or_default().to_owned());
        assert_eq!(of(Some(me), "").as_deref(), Some("0x3"));
        assert_eq!(of(None, "org.x.notas").as_deref(), Some("0x4"));
        assert_eq!(of(None, ""), None);
    }

    #[test]
    fn in_the_middle_of_its_window() {
        let screen =
            json!({ "x": 0, "y": 0, "width": 1600, "height": 900, "scale": 1.0, "transform": 0, "reserved": [0, 40, 0, 0] });
        let of = |x, y, w, h| json!({ "at": [x, y], "size": [w, h] });
        assert_eq!(middle(&of(6, 46, 1588, 848), &screen, (1080, 700)), Some(((260, 120), (1080, 700))));
        assert_eq!(middle(&of(805, 46, 789, 848), &screen, (1080, 700)), Some(((512, 120), (1080, 700))));
        assert_eq!(middle(&of(6, 46, 789, 848), &screen, (1080, 700)), Some(((8, 120), (1080, 700))));
        // Upright and scaled, with another screen on its left
        let screen =
            json!({ "x": 1600, "y": 0, "width": 2160, "height": 1440, "scale": 1.5, "transform": 1, "reserved": [0, 0, 0, 0] });
        assert_eq!(middle(&of(1600, 0, 960, 1440), &screen, (800, 600)), Some(((1680, 420), (800, 600))));
        assert_eq!(middle(&json!({}), &screen, (1, 1)), None);
        // From a big screen to a small one
        let screen =
            json!({ "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.5, "transform": 0, "reserved": [0, 40, 0, 0] });
        assert_eq!(middle(&of(6, 46, 1268, 668), &screen, (1080, 700)), Some(((100, 48), (1080, 664))));
    }

    #[test]
    fn what_programs_write() {
        assert_eq!(label("_Abrir a__b"), "Abrir a_b");
        assert_eq!(short("a\nb\0"), "ab");
        assert_eq!(path(b"/a/b\0"), Some("/a/b".into()));
        assert_eq!((path(b"a"), path(b"/a\0b\0"), path(b"")), (None, None, None));
        let one: Filter = ("Fotos".into(), vec![(0, "*.png".into()), (1, "image/jpeg".into())]);
        let two: Filter = ("".into(), vec![(0, "*.a".into()), (0, "*.b".into())]);
        assert_eq!(filter_json(&one), json!({ "name": "Fotos", "globs": ["*.png"], "types": ["image/jpeg"] }));
        assert_eq!(filter_json(&two)["name"], "*.a, *.b");
        let o = |all: &[&Filter], now: Option<&Filter>| Options {
            filters: Some(all.iter().map(|f| (*f).clone()).collect()),
            current_filter: now.cloned(),
            ..Default::default()
        };
        assert_eq!(filters(&o(&[&one, &two], Some(&two))).1, 1);
        assert_eq!(filters(&o(&[], Some(&two))), (vec![two.clone()], 0));
        assert_eq!(filters(&o(&[&one], Some(&two))), (vec![one.clone()], 0));
    }

    #[test]
    fn only_what_was_chosen_is_given() {
        let d = super::super::tests::dir("portal");
        fs::write(d.join("a.txt"), "").unwrap();
        let v = json!({ "uris": [uri::of(&d.join("a.txt")), uri::of(&d.join("b"))], "filter": 0, "choices": { "c": "true", "otro": "x" } });
        let mut o = Options { choices: Some(vec![("c".into(), "".into(), vec![], "false".into())]), ..Default::default() };
        let r = results(&v, "OpenFile", &o, vec![]).unwrap();
        assert_eq!(r.uris.unwrap(), [uri::of(&d.join("a.txt"))]);
        assert_eq!(r.choices.unwrap(), [("c".to_owned(), "true".to_owned())]);
        assert!(r.writable.unwrap() && r.current_filter.is_none());
        o.multiple = Some(true);
        assert_eq!(results(&v, "OpenFile", &o, vec![]).unwrap().uris.unwrap().len(), 2);
        assert!(results(&json!({ "uris": [] }), "OpenFile", &o, vec![]).is_none());
        // Names that try to leave the folder, repeated ones and those that already exist
        o.files = Some([&b"../../a.txt\0"[..], b"n\xff\0", b"n\xff"].iter().map(|b| b.to_vec()).collect());
        let r = results(&json!({ "uris": [uri::of(&d)] }), "SaveFiles", &o, vec![]).unwrap();
        let at = |n: &str| format!("{}/{n}", uri::of(&d));
        assert_eq!(r.uris.unwrap(), [at("a%20(2).txt"), at("n%FF"), at("n%FF%20(2)")]);
        fs::remove_dir_all(d).unwrap();
    }
}
