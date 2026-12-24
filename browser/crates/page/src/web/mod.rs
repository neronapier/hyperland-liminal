//! What a page's scripts see: the classes of the web, over the objects of `lb-js`.
use crate::{
    input::Pointer,
    popup::Popup,
    wire::Blob,
    world::{Run, World},
};
use lb_css::Selector;
use lb_dom::NodeId;
use lb_gfx::Point;
use lb_js::{
    ClassId, Config, Cx, DynamicImport, Engine, Error as Thrown, Global, Hooks, ModuleId, Object,
    Value, Weak,
};
use lb_net::{Error, Head};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    hash::{BuildHasher, RandomState},
    rc::Rc,
    time::{Duration, Instant},
};

pub mod animation;
pub mod base;
pub mod blobs;
pub mod canvas;
pub mod change;
pub mod core;
pub mod document;
pub mod elements;
pub mod event;
pub mod far;
pub mod feed;
pub mod internals;
pub mod lists;
pub mod measure;
pub mod modules;
pub mod net;
pub mod node;
pub mod observer;
pub mod packed;
pub mod range;
pub mod socket;
pub mod source;
pub mod stream;
pub mod style;
pub mod subtle;
pub mod transfer;
pub mod window;
pub mod worker;

/// A script that does not end is stopped: the page would never answer again.
pub const TIME_LIMIT: Duration = Duration::from_secs(10);
/// What the scripts of a page may keep. Going over it stops them, and only them.
pub const MEMORY_LIMIT: usize = 512 << 20;
/// How often the timers of a page that nobody sees run.
const HIDDEN: Duration = Duration::from_secs(1);

pub struct Timer {
    pub call: Global,
    pub args: Global,
    pub every: Option<Duration>,
    /// How many timers it is inside of.
    pub depth: u32,
}

type Task = Box<dyn FnOnce(&mut Cx, &Rc<World>)>;
type Done = Box<dyn FnOnce(&mut Cx, &Rc<World>, Result<(Head, feed::Came), Error>)>;
/// What observers saw the last time: which layout, how far it was scrolled and how many they were.
type Measured = ((u64, Point, f32, usize), usize);

/// What the page keeps apart from its document.
pub struct Web {
    pub worker: worker::Own,
    pub files: crate::files::Files,
    pub pointer: RefCell<Pointer>,
    pub popup: RefCell<Option<Popup>>,
    /// Scripts made by script with `async = false`.
    pub in_order: RefCell<HashSet<NodeId>>,
    pub classes: RefCell<HashMap<&'static str, ClassId>>,
    pub born: Instant,
    /// When the document was read, when it said so, when it finished saying so, and when all was loaded.
    pub steps: Cell<[f64; 4]>,
    /// How many functions of the page are running, one inside another.
    pub depth: Cell<u32>,
    /// It has gone over its memory.
    pub spent: Cell<bool>,
    pub reporting: Cell<bool>,
    /// The event of a script that is being sent as if the person had done it.
    pub made: RefCell<Option<Global>>,
    heard: RefCell<HashSet<String>>,

    pub wrappers: RefCell<HashMap<NodeId, Weak>>,
    /// Trees that the last collection of the engine has found someone in.
    pub reached: RefCell<HashSet<NodeId>>,
    /// Turns that the collection for the nodes has been going on.
    pub waited: Cell<u32>,
    pub selectors: RefCell<HashMap<String, Rc<Selector>>>,
    pub names: RefCell<(u64, Vec<(String, NodeId)>)>,
    pub shadows_taken: RefCell<HashSet<NodeId>>,
    pub popovers: RefCell<HashSet<NodeId>>,
    pub modals: RefCell<Vec<NodeId>>,
    pub referrer: RefCell<String>,

    pub animations: RefCell<Vec<animation::Given>>,
    pub custom: RefCell<HashMap<String, change::Definition>>,
    pub upgraded: RefCell<HashSet<NodeId>>,
    pub building: RefCell<Vec<Option<NodeId>>>,
    pub nested: Cell<u32>,
    pub looked: Cell<u64>,
    pub waiting_custom: RefCell<Vec<(String, Global)>>,

    timers: RefCell<BTreeMap<(Instant, usize), Timer>>,
    last_id: Cell<usize>,
    pub timer_depth: Cell<u32>,
    ran: Cell<Option<Instant>>,
    tasks: RefCell<VecDeque<Task>>,
    /// The windows of other documents that have been given to a script.
    pub canvases: RefCell<HashMap<NodeId, Rc<RefCell<canvas::Context>>>>,
    pub(crate) words: RefCell<Option<canvas::Words>>,
    pub peers: RefCell<Vec<(std::rc::Weak<World>, Global)>>,
    pub frames: RefCell<Vec<(usize, Global)>>,
    /// Whose `scroll` event is still to be told.
    pub scrolled: RefCell<HashSet<Option<NodeId>>>,
    pub media: RefCell<Vec<(Global, String, bool)>>,

    pub observers: RefCell<Vec<Global>>,
    /// How many of them want changes, and how many want sizes.
    pub watching: Cell<usize>,
    pub measuring: Cell<usize>,
    pub told: Cell<bool>,
    pub measured: Cell<Option<Measured>>,
    again: Cell<bool>,

    pub history: RefCell<Option<Global>>,
    pub entries: Cell<usize>,
    pub local: RefCell<Option<window::Items>>,
    pub images: RefCell<Vec<(String, Global)>>,
    pub tickets: RefCell<HashMap<u64, (u64, Done)>>,
    pub feeds: RefCell<HashMap<u64, feed::Feed>>,
    pub windows: far::Windows,
    pub bases: base::Bases,
    pub sockets: RefCell<HashMap<u64, Global>>,
    /// What gives the functions of `streams.js`.
    pub streams: RefCell<Option<Global>>,
    pub signals: RefCell<Vec<(Global, u64, Global)>>,
    /// Promises that nobody listens to, until the turn ends.
    rejected: RefCell<Vec<(Global, Global)>>,
    pub modules: RefCell<modules::Modules>,
}

impl Default for Web {
    fn default() -> Self {
        Self {
            steps: Cell::default(),
            worker: worker::Own::default(),
            files: Default::default(),
            born: Instant::now(),
            pointer: RefCell::default(),
            popup: RefCell::default(),
            in_order: RefCell::default(),
            classes: RefCell::default(),
            depth: Cell::default(),
            spent: Cell::default(),
            reporting: Cell::default(),
            made: RefCell::default(),
            heard: RefCell::default(),
            wrappers: RefCell::default(),
            reached: RefCell::default(),
            waited: Cell::default(),
            selectors: RefCell::default(),
            names: RefCell::new((u64::MAX, vec![])),
            shadows_taken: RefCell::default(),
            popovers: RefCell::default(),
            modals: RefCell::default(),
            referrer: RefCell::default(),
            animations: RefCell::default(),
            custom: RefCell::default(),
            upgraded: RefCell::default(),
            building: RefCell::default(),
            nested: Cell::default(),
            looked: Cell::default(),
            waiting_custom: RefCell::default(),
            timers: RefCell::default(),
            last_id: Cell::default(),
            timer_depth: Cell::default(),
            ran: Cell::default(),
            tasks: RefCell::default(),
            canvases: RefCell::default(),
            words: RefCell::default(),
            peers: RefCell::default(),
            frames: RefCell::default(),
            scrolled: RefCell::default(),
            media: RefCell::default(),
            observers: RefCell::default(),
            watching: Cell::default(),
            measuring: Cell::default(),
            told: Cell::default(),
            measured: Cell::default(),
            again: Cell::default(),
            history: RefCell::default(),
            entries: Cell::new(1),
            local: RefCell::default(),
            images: RefCell::default(),
            tickets: RefCell::default(),
            feeds: RefCell::default(),
            windows: Default::default(),
            bases: Default::default(),
            sockets: RefCell::default(),
            streams: RefCell::default(),
            signals: RefCell::default(),
            rejected: RefCell::default(),
            modules: RefCell::default(),
        }
    }
}

/// Not for secrets. The keys of the standard library come from the system.
pub fn random() -> u64 {
    RandomState::new().hash_one(0)
}

impl Web {
    fn next_id(&self) -> usize {
        self.last_id.set(self.last_id.get() + 1);
        self.last_id.get()
    }
    pub fn next_ticket(&self) -> u64 {
        self.next_id() as u64
    }
    pub fn add_timer(&self, after: Duration, t: Timer) -> usize {
        let id = self.next_id();
        self.timers
            .borrow_mut()
            .insert((Instant::now() + after, id), t);
        id
    }
    pub fn drop_timer(&self, id: usize) {
        self.timers.borrow_mut().retain(|k, _| k.1 != id);
    }
    pub fn add_frame(&self, f: Global) -> usize {
        let id = self.next_id();
        self.frames.borrow_mut().push((id, f));
        id
    }
    /// After what is being done now, but before any timer.
    pub fn later(&self, f: impl FnOnce(&mut Cx, &Rc<World>) + 'static) {
        self.tasks.borrow_mut().push_back(Box::new(f));
    }
    pub fn step(&self, which: usize) {
        let mut all = self.steps.get();
        all[which] = self.now();
        self.steps.set(all);
    }
    pub fn hears(&self, name: &str) {
        if !self.is_heard(name) {
            self.heard.borrow_mut().insert(name.into());
        }
    }
    pub fn is_heard(&self, name: &str) -> bool {
        self.heard.borrow().contains(name)
    }
    pub fn wrapper(&self, n: NodeId) -> Option<Object> {
        self.wrappers.borrow().get(&n).and_then(Weak::get)
    }
    pub fn history_state(&self, _: &mut Cx) -> Value {
        self.history
            .borrow()
            .as_ref()
            .map_or(Value::NULL, Global::get)
    }

    pub fn next_timer(&self, visible: bool) -> Option<Instant> {
        if !self.tasks.borrow().is_empty() {
            return Some(Instant::now());
        }
        let t = self.timers.borrow().keys().next().map(|k| k.0)?;
        Some(match self.ran.get() {
            Some(r) if !visible => t.max(r + HIDDEN),
            _ => t,
        })
    }
    pub fn wants_frame(&self) -> bool {
        self.again.get() || !self.frames.borrow().is_empty() || !self.scrolled.borrow().is_empty()
    }

    /// Everything that keeps values of the engine alive.
    fn forget(&self) {
        let Self {
            peers,
            canvases,
            words,
            made,
            windows,
            bases,
            sockets,
            streams,
            wrappers,
            custom,
            waiting_custom,
            timers,
            tasks,
            frames,
            media,
            observers,
            history,
            images,
            tickets,
            signals,
            rejected,
            modules,
            classes,
            heard,
            selectors,
            watching,
            measuring,
            ..
        } = self;
        *made.borrow_mut() = None;
        *streams.borrow_mut() = None;
        sockets.borrow_mut().clear();
        windows.forget();
        bases.forget();
        feed::forget(self);
        *history.borrow_mut() = None;
        wrappers.borrow_mut().clear();
        custom.borrow_mut().clear();
        waiting_custom.borrow_mut().clear();
        timers.borrow_mut().clear();
        frames.borrow_mut().clear();
        media.borrow_mut().clear();
        observers.borrow_mut().clear();
        images.borrow_mut().clear();
        signals.borrow_mut().clear();
        rejected.borrow_mut().clear();
        classes.borrow_mut().clear();
        heard.borrow_mut().clear();
        selectors.borrow_mut().clear();
        *modules.borrow_mut() = modules::Modules::default();
        // What they hold may ask for these same lists when it goes.
        let peers = std::mem::take(&mut *peers.borrow_mut());
        drop((
            peers,
            std::mem::take(&mut *canvases.borrow_mut()),
            words.borrow_mut().take(),
        ));
        let gone = (
            std::mem::take(&mut *tasks.borrow_mut()),
            std::mem::take(&mut *tickets.borrow_mut()),
        );
        drop(gone);
        watching.set(0);
        measuring.set(0);
    }
}

struct FromPage;
impl Hooks for FromPage {
    fn import_dynamic(&self, cx: &mut Cx, import: DynamicImport) {
        match core::world(cx) {
            Some(w) => modules::import(cx, &w, import),
            None => {
                let e = cx.type_error("There is no page");
                cx.finish_import(&import, Err(e));
            }
        }
    }
    fn import_meta(&self, cx: &mut Cx, module: ModuleId, meta: Object) {
        let name = cx.module_name(module);
        let url = cx.string(&name);
        cx.define_value(meta, "url", url);
        let f = cx.new_closure("resolve", 1, move |cx, a| {
            let t = cx.to_rust_string(a.get(0))?;
            let to = core::world(cx).and_then(|w| modules::resolve(&w, &t, &name));
            match to {
                Some(u) => Ok(cx.string(&u.to_string()).into()),
                None => Err(cx.type_error(format!("Failed to resolve module specifier '{t}'"))),
            }
        });
        cx.define_value(meta, "resolve", f);
    }
    fn rejection(&self, cx: &mut Cx, promise: Object, reason: Value, handled: bool) {
        let Some(w) = core::world(cx) else { return };
        if handled {
            let p = Value::from(promise);
            w.web.rejected.borrow_mut().retain(|r| r.0.get() != p);
        } else {
            let r = (cx.global_handle(promise), cx.global_handle(reason));
            w.web.rejected.borrow_mut().push(r);
        }
    }
    fn report(&self, cx: &mut Cx, error: Value) {
        if let Some(w) = core::world(cx) {
            event::report(cx, &w, Thrown::Throw(error));
        }
    }
    fn allow_eval(&self, cx: &mut Cx, _: &str) -> bool {
        core::world(cx).is_none_or(|w| w.state.try_borrow().is_ok_and(|s| s.policies.allows_eval()))
    }
}

/// Tells of the promises that were rejected and that nobody has listened to by the end of the turn.
pub fn tell_rejected(cx: &mut Cx, w: &Rc<World>) {
    let all = std::mem::take(&mut *w.web.rejected.borrow_mut());
    for (p, reason) in all {
        let fields = vec![("promise", p.get()), ("reason", reason.get())];
        let go = event::simple(
            cx,
            w,
            "PromiseRejectionEvent",
            "unhandledrejection",
            fields,
            true,
        )
        .and_then(|e| event::dispatch(cx, w, event::Place::Window, e));
        match go {
            Ok(false) => {}
            Ok(true) => {
                let info = core::exception_info(cx, reason.get());
                w.state
                    .borrow()
                    .console(3, &format!("Promesa rechazada sin atender: {info}"));
            }
            Err(e) => event::report(cx, w, e),
        }
    }
}

/// What `Window` has belongs to the window itself and not to its prototype: whoever looks for `setTimeout` with
/// `getOwnPropertyDescriptor` has to find it, or believes that it is missing. Some can be replaced by assigning to them.
const OWN_MEMBERS: &str = r#"(worker => {
    const from = Window.prototype, fixed = new Set(["window", "document", "location", "top"]);
    const replaced = new Set(("self parent frames length origin screen performance visualViewport event innerWidth " +
        "innerHeight outerWidth outerHeight devicePixelRatio scrollX scrollY pageXOffset pageYOffset screenX screenY " +
        "screenLeft screenTop opener clientInformation").split(" "));
    for (const k of Object.getOwnPropertyNames(from)) {
        if (k === "constructor") continue;
        const d = Object.getOwnPropertyDescriptor(from, k);
        if (replaced.has(k)) d.set = { set(value) {
            Object.defineProperty(globalThis, k, { value, writable: true, enumerable: true, configurable: true });
        } }.set;
        if (fixed.has(k) && !worker) d.configurable = false;
        Object.defineProperty(globalThis, k, d);
        delete from[k];
    }
})"#;

fn define(cx: &mut Cx, w: &Rc<World>) -> Result<(), Thrown> {
    let mut t = core::Table { cx, w };
    event::classes(&mut t);
    window::classes(&mut t);
    far::classes(&mut t);
    worker::classes(&mut t);
    lists::classes(&mut t);
    style::classes(&mut t);
    measure::classes(&mut t);
    observer::classes(&mut t);
    range::classes(&mut t);
    net::classes(&mut t);
    animation::classes(&mut t);
    source::classes(&mut t);
    socket::classes(&mut t);
    canvas::classes(&mut t);
    node::classes(&mut t);
    let all: Vec<(&'static str, ClassId)> = w
        .web
        .classes
        .borrow()
        .iter()
        .map(|c| (*c.0, *c.1))
        .collect();
    for (name, id) in all {
        if !matches!(
            name,
            "WindowProperties" | "Console" | "Clipboard" | "FarLocation"
        ) {
            cx.install_class(id);
        }
    }
    let window = core::class_id(cx, w, "Window")?;
    cx.set_global_class(window, core::Obj::new(w, core::Data::Window));
    // Between the window and `EventTarget`, the elements with a name.
    let names = core::make(cx, w, "WindowProperties", core::Data::Plain)?;
    let proto = cx.class_prototype(window);
    cx.set_prototype_of(proto, Some(names))?;
    // A `DOMException` is also an `Error`.
    let id = core::class_id(cx, w, "DOMException")?;
    let (proto, global) = (cx.class_prototype(id), cx.global());
    let error = cx.get_str(global, "Error")?;
    let error = core::option(cx, error, "prototype")?;
    cx.set_prototype_of(proto, error.as_object())?;
    let console = core::make(cx, w, "Console", core::Data::Plain)?;
    cx.define_value(global, "console", console);
    style::namespace(cx);
    let worker = w.web.worker.number.get().is_some();
    let own = cx.eval_script(OWN_MEMBERS, "", 1)?;
    cx.call(own, Value::UNDEFINED, &[worker.into()])?;
    stream::define(cx, w)?;
    subtle::define(cx, w)?;
    base::define(cx, w)?;
    if worker {
        worker::strip(cx)?;
    }
    Ok(())
}

/// How long a turn may spend looking for what is dead.
const PIECE: Duration = Duration::from_millis(2);

impl World {
    pub fn start_scripts(self: &Rc<Self>, state: Option<String>) {
        let locale = if window::language() == "es" {
            "es-MX"
        } else {
            "en-US"
        };
        let mut engine = Engine::new(Config {
            memory_limit: MEMORY_LIMIT,
            stack_limit: 1 << 20,
            locale: locale.into(),
        });
        engine.set_hooks(FromPage);
        let realm = engine.new_realm();
        let made = engine.enter(realm, |cx| {
            define(cx, self).map_err(|e| match e {
                Thrown::Throw(v) => core::exception_info(cx, v).to_string(),
                Thrown::Fatal(f) => format!("{f:?}"),
            })
        });
        if let Err(e) = made {
            self.state.borrow().console(
                3,
                &format!("No se pudieron preparar los programas de la página: {e}"),
            );
            return;
        }
        *self.js.borrow_mut() = Some((engine, realm));
        self.run(|r| r.set_history_state(state));
    }

    /// Everything the scripts had is freed: the engine and what the page kept of it.
    pub fn stop_scripts(&self) {
        blobs::forget(self);
        for w in self.workers.take(true) {
            w.leave();
        }
        self.web.forget();
        let engine = self.js.borrow_mut().take();
        drop(engine);
        self.web.forget();
    }

    /// Frees the nodes that nobody can reach any more, not even a script: a little each time.
    pub fn collect(&self) {
        let wants = self.state.borrow().doc.wants_collect();
        // A script that never rests may finish every collection by itself, and then nobody is told.
        let waited = if wants { self.web.waited.get() + 1 } else { 0 };
        self.web.waited.set(waited);
        if waited > 300 {
            self.web.waited.set(0);
            return self.collect_now();
        }
        let known = match &mut *self.js.borrow_mut() {
            Some((engine, _)) if wants || engine.is_collecting() => {
                if !engine.is_collecting() {
                    self.web.reached.borrow_mut().clear();
                }
                // The rest, in the next turns: the page may be moving.
                engine.collect_some_garbage(PIECE)
            }
            Some(_) => false,
            None => true,
        };
        if known && wants {
            self.web.waited.set(0);
            self.forget_unreached();
        }
    }
    /// What the memory of the programs goes in, for the console.
    pub fn tell_memory(&self) {
        let parts = match &mut *self.js.borrow_mut() {
            Some((engine, _)) => engine.memory_report(),
            None => return,
        };
        let mb = |b: usize| format!("{:.1} MB", b as f64 / (1 << 20) as f64);
        let total = parts.iter().map(|p| p.bytes).sum();
        let mut text = format!("JavaScript: {}", mb(total));
        for p in parts.iter().filter(|p| p.bytes > 100 << 10) {
            text += &format!("; {} {}", p.name, mb(p.bytes));
        }
        self.state.borrow().console(1, &text);
    }

    pub fn collect_now(&self) {
        if let Some((engine, _)) = &mut *self.js.borrow_mut() {
            self.web.reached.borrow_mut().clear();
            engine.collect_garbage();
        }
        self.forget_unreached();
    }

    /// Right after the engine has found out what is dead, before anything else runs.
    fn forget_unreached(&self) {
        let mut held = vec![];
        if let Some((engine, realm)) = &mut *self.js.borrow_mut() {
            self.web
                .wrappers
                .borrow_mut()
                .retain(|_, o| o.get().is_some());
            held = engine.enter(*realm, |cx| observer::held(cx, self));
            held.extend(self.web.reached.borrow_mut().drain());
        }
        let l = self.loader.borrow();
        let mut s = self.state.borrow_mut();
        held.extend(l.held());
        held.extend(s.held());
        held.extend(self.web.in_order.borrow().iter());
        held.extend(self.web.modules.borrow().held());
        s.doc.collect(held);
        s.forget_dead();
        for set in [
            &self.web.in_order,
            &self.web.upgraded,
            &self.web.shadows_taken,
            &self.web.popovers,
        ] {
            set.borrow_mut().retain(|n| s.doc.is_alive(*n));
        }
        self.web.modals.borrow_mut().retain(|n| s.doc.is_alive(*n));
    }
}

impl Run<'_> {
    pub fn run_url_script(&mut self, code: &str) {
        {
            let s = self.w.state.borrow();
            if !s
                .policies
                .allows_inline(lb_net::csp::Inline::ScriptAttribute, "", code)
            {
                s.console(
                    3,
                    "La política de seguridad de la página no permite `javascript:`.",
                );
                return;
            }
        }
        self.run_script(code, "javascript:");
    }

    pub fn run_script(&mut self, code: &str, name: &str) {
        let Some(cx) = self.cx.as_mut().filter(|_| !self.w.web.spent.get()) else {
            return;
        };
        let depth = self.w.web.depth.get();
        self.w.web.depth.set(depth + 1);
        let r = cx.eval_script(code, name, 1);
        self.w.web.depth.set(depth);
        if let Err(e) = r {
            event::report(cx, &self.w, e);
        }
        event::settle(cx, &self.w);
    }

    pub fn run_module(&mut self, node: NodeId, code: &str, name: &str, external: bool) {
        if let Some(cx) = self.cx.as_mut().filter(|_| !self.w.web.spent.get()) {
            modules::start(cx, &self.w, node, code, name, external);
        }
    }

    pub fn ticket_arrived(&mut self, ticket: u64, result: Result<(Head, Blob), Error>) {
        let Some(cx) = &mut self.cx else { return };
        let f = self.w.web.tickets.borrow_mut().remove(&ticket);
        if let Some((_, f)) = f {
            f(
                cx,
                &self.w,
                result.map(|(h, b)| (h, feed::Came::Whole(b.0))),
            );
            event::settle(cx, &self.w);
        }
    }

    /// The tasks and the timers whose time has come. Those that they add wait for the next turn.
    pub fn timers(&mut self, now: Instant) {
        let Some(cx) = &mut self.cx else { return };
        let w = &self.w;
        feed::sweep(w);
        let waiting = w.web.tasks.borrow().len();
        for _ in 0..waiting {
            let Some(f) = w.web.tasks.borrow_mut().pop_front() else {
                break;
            };
            f(cx, w);
            event::settle(cx, w);
        }
        let hidden = !w.state.borrow().view.visible;
        if hidden && w.web.ran.get().is_some_and(|r| now < r + HIDDEN) {
            return;
        }
        let due: Vec<(Instant, usize)> = w
            .web
            .timers
            .borrow()
            .keys()
            .take_while(|k| k.0 <= now)
            .copied()
            .collect();
        if !due.is_empty() {
            w.web.ran.set(Some(now));
        }
        for key in due {
            // Another one may have cancelled it.
            let Some(t) = w.web.timers.borrow_mut().remove(&key) else {
                continue;
            };
            let args = cx.list_from(t.args.get()).unwrap_or_default();
            let (f, global) = (t.call.get(), cx.global());
            w.web.timer_depth.set(t.depth);
            if let Some(e) = t.every {
                w.web
                    .timers
                    .borrow_mut()
                    .insert((Instant::now() + e, key.1), t);
            }
            event::call(cx, w, f, global.into(), &args);
            w.web.timer_depth.set(0);
            if w.web.spent.get() {
                return;
            }
        }
    }

    /// Before each frame: what has moved, `requestAnimationFrame` and those who measure.
    pub fn frame_callbacks(&mut self) {
        let w = self.w.clone();
        w.web.again.set(false);
        let moved = std::mem::take(&mut *w.web.scrolled.borrow_mut());
        for n in moved {
            self.scrolled(n);
        }
        let Some(cx) = &mut self.cx else { return };
        let frames = std::mem::take(&mut *w.web.frames.borrow_mut());
        let now = Value::number(w.web.now());
        for (_, f) in frames {
            event::call(cx, &w, f.get(), Value::UNDEFINED, &[now]);
        }
        if w.web.measuring.get() > 0 {
            let before = w.web.measured.get();
            observer::measure(cx, &w);
            // Whoever was told may have changed something: another look.
            w.web.again.set(w.web.measured.get() != before);
        }
    }

    pub fn media_changed(&mut self) {
        let Some(cx) = &mut self.cx else { return };
        let w = self.w.clone();
        let all: Vec<(Global, String)> = {
            let mut m = w.web.media.borrow_mut();
            m.iter_mut()
                .filter_map(|(o, t, on)| {
                    let now = window::matches(&w, t);
                    (std::mem::replace(on, now) != now).then(|| (o.clone(), t.clone()))
                })
                .collect()
        };
        for (o, text) in all {
            let on = window::matches(&w, &text);
            let t = cx.string(&text).into();
            if let Some(o) = o.get().as_object() {
                let fields = vec![("media", t), ("matches", Value::bool(on))];
                event::tell(cx, &w, o, "MediaQueryListEvent", "change", fields);
            }
        }
    }

    pub fn set_history_state(&mut self, state: Option<String>) {
        let Some(cx) = &mut self.cx else { return };
        let v = state.and_then(|t| cx.parse_json(&t).ok());
        *self.w.web.history.borrow_mut() = v.map(|v| cx.global_handle(v));
    }

    pub fn storage_changed(&mut self, key: &Option<String>, new: &Option<String>) {
        if let Some(m) = &mut *self.w.web.local.borrow_mut() {
            match (key, new) {
                (None, _) => m.clear(),
                (Some(k), Some(v)) => {
                    m.insert(k.clone(), v.clone());
                }
                (Some(k), None) => {
                    m.remove(k);
                }
            }
        }
    }

    /// An image that `decode()` was waiting for.
    pub fn image_waits(&mut self, key: &str, ok: bool) {
        let Some(cx) = &mut self.cx else { return };
        let ready: Vec<_> = {
            let mut all = self.w.web.images.borrow_mut();
            let (now, rest) = all.drain(..).partition(|i| i.0 == key);
            *all = rest;
            now
        };
        for (_, p) in ready {
            let Some(p) = p.get().as_object() else {
                continue;
            };
            if ok {
                cx.resolve_promise(p, Value::UNDEFINED);
            } else if let Ok(e) = core::exception(
                cx,
                &self.w,
                "EncodingError",
                "The source image cannot be decoded.",
            ) {
                cx.reject_promise(p, e.into());
            }
        }
    }

    /// Something the window tells to one of its own pages.
    pub fn internal(&mut self, _text: &str) {}
}
