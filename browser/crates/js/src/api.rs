//! What a host uses: the engine, its realms, classes with data of Rust, promises and modules.
//!
//! The rules in short (`examples/host.rs` follows all of them):
//! - Values are used inside `Engine::enter`. What has to live longer goes in a `Global`.
//! - A native function may use freely its arguments, the objects it creates and what `get` and `call` return.
//! - A `HostData` that keeps values of the engine tells the collector in `trace`.
use crate::ast::Source;
use crate::atoms::{atom, sym};
use crate::cx::*;
pub use crate::heap::Tracer;
use crate::heap::*;
use crate::kinds::*;
use crate::value::*;
use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct Config {
    /// Bytes of heap. Going over it stops the script with `Fatal::OutOfMemory`.
    pub memory_limit: usize,
    /// Bytes of native stack that scripts may use, counted from `Engine::enter`. The thread needs some more.
    pub stack_limit: usize,
    /// The language of the user, as `es-PE`: what `Intl` uses when a page asks for none that it knows.
    pub locale: String,
}
impl Default for Config {
    fn default() -> Self {
        Config {
            memory_limit: 2 << 30,
            stack_limit: 1 << 20,
            locale: "en-US".into(),
        }
    }
}

/// What the engine asks the host. Everything has a sensible default.
pub trait Hooks {
    /// `import(...)`. The host loads the module and calls `Cx::finish_import`, now or later.
    fn import_dynamic(&self, cx: &mut Cx, import: DynamicImport) {
        let e = cx.type_error(format!("Cannot load module '{}'", import.request.specifier));
        cx.finish_import(&import, Err(e));
    }
    /// Fills `import.meta`, for instance with `url`.
    fn import_meta(&self, _cx: &mut Cx, _module: ModuleId, _meta: Object) {}
    /// A promise was rejected and nobody listens (`handled` false), or somebody has started to listen late.
    fn rejection(&self, _cx: &mut Cx, _promise: Object, _reason: Value, _handled: bool) {}
    /// An exception that no script can catch any more, such as one thrown by a microtask.
    fn report(&self, _cx: &mut Cx, _error: Value) {}
    /// Whether `eval` and `new Function` may compile text.
    fn allow_eval(&self, _cx: &mut Cx, _source: &str) -> bool {
        true
    }
}
struct NoHooks;
impl Hooks for NoHooks {}

pub struct Engine {
    pub(crate) cx: Cx,
}

/// Stops the running script from any thread.
#[derive(Clone)]
pub struct InterruptHandle(Arc<AtomicBool>);
impl InterruptHandle {
    pub fn interrupt(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryUsage {
    pub bytes: usize,
    pub objects: usize,
    pub strings: usize,
    pub shapes: usize,
    pub collections: u32,
    /// The longest time that the collector has stopped everything.
    pub longest_pause: std::time::Duration,
}

impl Engine {
    pub fn new(config: Config) -> Engine {
        Engine {
            cx: Cx {
                heap: Heap::new(),
                realms: vec![],
                realm: RealmId(0),
                stack: vec![Value::UNDEFINED; 1 << 12],
                frames: vec![],
                pc: 0,
                tmp: vec![],
                roots: Rc::default(),
                jobs: Default::default(),
                kept: vec![],
                classes: vec![],
                hooks: Rc::new(NoHooks),
                modules: vec![],
                stop: Arc::default(),
                deadline: None,
                stopped_at: vec![],
                memory_limit: config.memory_limit,
                stack_limit: config.stack_limit,
                stack_base: stack_here(),
                thrown: None,
                regexps: Default::default(),
                syntax_at: None,
                joining: vec![],
                sources: 0,
                cycle: Default::default(),
                fresh: vec![],
                zones: Default::default(),
                gc_epoch: 0,
                memo: vec![crate::object::Memo::NONE; crate::object::Memo::COUNT],
                async_order: 0,
                time_zone: None,
                locale: config.locale,
            },
        }
    }
    pub fn set_hooks(&mut self, hooks: impl Hooks + 'static) {
        self.cx.hooks = Rc::new(hooks);
    }
    /// A new global object with the standard library.
    pub fn new_realm(&mut self) -> RealmId {
        self.cx.stack_base = stack_here();
        let r = self.cx.new_realm();
        self.cx.tmp.clear();
        r
    }
    /// The realm goes away once no function of it can be reached.
    pub fn drop_realm(&mut self, realm: RealmId) {
        self.cx.realms[realm.0 as usize].alive = false;
        self.cx
            .modules
            .iter_mut()
            .filter(|m| m.realm == realm)
            .for_each(|m| *m = crate::module::Module::gone(realm));
    }
    /// Works with the engine. Values do not leave: store them in a `Global`.
    pub fn enter<R>(&mut self, realm: RealmId, f: impl FnOnce(&mut Cx) -> R) -> R {
        self.cx.stack_base = stack_here();
        self.cx.realm = realm;
        let r = f(&mut self.cx);
        self.cx.tmp.clear();
        self.cx.pack_programs();
        r
    }
    pub fn interrupt_handle(&self) -> InterruptHandle {
        InterruptHandle(self.cx.stop.clone())
    }
    /// How long the next scripts may run, from now. Clears a previous interruption.
    pub fn set_time_limit(&mut self, limit: Option<Duration>) {
        self.cx.stop.store(false, Ordering::Relaxed);
        self.cx.deadline = limit.map(|l| Instant::now() + l);
    }
    pub fn collect_garbage(&mut self) {
        self.cx.collect();
    }
    /// Goes on with the collection of garbage for about that long, for the moments with nothing else to do; without one
    /// halfway, starts it. `true`: it is known now what is dead, and nothing has run since.
    pub fn collect_some_garbage(&mut self, time: Duration) -> bool {
        self.cx.collect_for(time)
    }
    /// There is a collection halfway.
    pub fn is_collecting(&self) -> bool {
        self.cx.collecting()
    }
    pub fn memory_usage(&self) -> MemoryUsage {
        let h = &self.cx.heap;
        MemoryUsage {
            bytes: h.bytes,
            objects: h.objs.live(),
            strings: h.strs.live(),
            shapes: h.shapes.live(),
            collections: h.collections,
            longest_pause: h.longest_pause,
        }
    }
}

/// A value that the collector respects until this handle and its clones are dropped.
pub struct Global {
    table: Rc<std::cell::RefCell<RootTable>>,
    at: usize,
}
impl Global {
    pub fn get(&self) -> Value {
        self.table.borrow().slots[self.at]
    }
    pub fn set(&self, v: Value) {
        self.table.borrow_mut().slots[self.at] = v;
    }
}
impl Clone for Global {
    fn clone(&self) -> Self {
        let v = self.get();
        new_global(&self.table, v)
    }
}
impl Drop for Global {
    fn drop(&mut self) {
        let mut t = self.table.borrow_mut();
        t.slots[self.at] = Value::UNDEFINED;
        t.free.push(self.at);
    }
}
fn new_global(table: &Rc<std::cell::RefCell<RootTable>>, v: Value) -> Global {
    let mut t = table.borrow_mut();
    let at = match t.free.pop() {
        Some(i) => i,
        None => {
            t.slots.push(v);
            t.slots.len() - 1
        }
    };
    t.slots[at] = v;
    Global {
        table: table.clone(),
        at,
    }
}

/// Remembers an object without keeping it alive.
///
/// This is how to give each node of a document one wrapper: a map from node to `Weak`. So that a wrapper with
/// properties added by a script does not vanish while its node is in the document, the data of the document
/// object marks in `HostData::trace` the wrappers of its connected nodes; the rest die if nobody uses them.
pub struct Weak {
    table: Rc<std::cell::RefCell<RootTable>>,
    at: usize,
}
impl Weak {
    pub fn get(&self) -> Option<Object> {
        self.table.borrow().weak[self.at].as_object()
    }
}
impl Drop for Weak {
    fn drop(&mut self) {
        let mut t = self.table.borrow_mut();
        t.weak[self.at] = Value::UNDEFINED;
        t.weak_free.push(self.at);
    }
}

// --- Classes of the host.

/// Data of Rust inside an object.
pub trait HostData: Any {
    /// Tells the collector every value kept in the data.
    fn trace(&self, _t: &mut Tracer) {}
    /// Bytes that die with the object, so that the collector knows when it is worth running.
    fn heap_size(&self) -> usize {
        0
    }
}

/// Own properties that are not stored: indices of a `NodeList`, names of a `dataset`...
/// Each method runs before looking at the ordinary properties of the object. To let the prototype or an
/// ordinary property win over a name, ask `Cx::has_ordinary` first and answer `None`.
pub trait Exotic {
    fn get_own(&self, cx: &mut Cx, obj: Object, key: PropKey) -> JsResult<Option<PropDesc>>;
    /// `Some(done)` when it has dealt with the assignment. Also runs for objects that inherit from `obj`:
    /// `receiver` is the one assigned to.
    fn set(
        &self,
        _cx: &mut Cx,
        _obj: Object,
        _key: PropKey,
        _v: Value,
        _receiver: Value,
    ) -> JsResult<Option<bool>> {
        Ok(None)
    }
    fn define(
        &self,
        _cx: &mut Cx,
        _obj: Object,
        _key: PropKey,
        _d: &PropDesc,
    ) -> JsResult<Option<bool>> {
        Ok(None)
    }
    fn delete(&self, _cx: &mut Cx, _obj: Object, _key: PropKey) -> JsResult<Option<bool>> {
        Ok(None)
    }
    /// The keys it adds. `get_own` must know them all.
    fn own_keys(&self, _cx: &mut Cx, _obj: Object) -> JsResult<Vec<PropKey>> {
        Ok(vec![])
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ClassId(pub(crate) u32);

enum MemberSpec {
    Method(PropKeySpec, u32, NativeFn),
    Accessor(PropKeySpec, NativeFn, Option<NativeFn>),
    Constant(&'static str, f64),
}
#[derive(Clone, Copy)]
enum PropKeySpec {
    Name(&'static str),
    Sym(Symbol),
}

/// Describes a class, as Web IDL does with an interface.
pub struct ClassSpec {
    name: &'static str,
    parent: Option<ClassId>,
    constructor: Option<(u32, NativeFn)>,
    members: Vec<MemberSpec>,
    statics: Vec<MemberSpec>,
    exotic: Option<Rc<dyn Exotic>>,
    html_dda: bool,
}
impl ClassSpec {
    pub fn new(name: &'static str) -> ClassSpec {
        ClassSpec {
            name,
            parent: None,
            constructor: None,
            members: vec![],
            statics: vec![],
            exotic: None,
            html_dda: false,
        }
    }
    pub fn inherits(mut self, parent: ClassId) -> Self {
        self.parent = Some(parent);
        self
    }
    /// Without it, `new` throws "Illegal constructor". The function returns the object: see `Cx::construct_host`.
    pub fn constructor(mut self, length: u32, f: NativeFn) -> Self {
        self.constructor = Some((length, f));
        self
    }
    pub fn method(mut self, name: &'static str, length: u32, f: NativeFn) -> Self {
        self.members
            .push(MemberSpec::Method(PropKeySpec::Name(name), length, f));
        self
    }
    pub fn symbol_method(mut self, name: Symbol, length: u32, f: NativeFn) -> Self {
        self.members
            .push(MemberSpec::Method(PropKeySpec::Sym(name), length, f));
        self
    }
    pub fn getter(mut self, name: &'static str, get: NativeFn) -> Self {
        self.members
            .push(MemberSpec::Accessor(PropKeySpec::Name(name), get, None));
        self
    }
    pub fn accessor(mut self, name: &'static str, get: NativeFn, set: NativeFn) -> Self {
        self.members.push(MemberSpec::Accessor(
            PropKeySpec::Name(name),
            get,
            Some(set),
        ));
        self
    }
    /// On the constructor and on the prototype, as `Node.ELEMENT_NODE`.
    pub fn constant(mut self, name: &'static str, value: f64) -> Self {
        self.members.push(MemberSpec::Constant(name, value));
        self.statics.push(MemberSpec::Constant(name, value));
        self
    }
    pub fn static_method(mut self, name: &'static str, length: u32, f: NativeFn) -> Self {
        self.statics
            .push(MemberSpec::Method(PropKeySpec::Name(name), length, f));
        self
    }
    pub fn static_getter(mut self, name: &'static str, get: NativeFn) -> Self {
        self.statics
            .push(MemberSpec::Accessor(PropKeySpec::Name(name), get, None));
        self
    }
    pub fn exotic(mut self, x: impl Exotic + 'static) -> Self {
        self.exotic = Some(Rc::new(x));
        self
    }
    /// Its objects pretend to be undefined, as `document.all`.
    pub fn looks_undefined(mut self) -> Self {
        self.html_dda = true;
        self
    }
}
pub(crate) struct ClassInfo {
    spec: ClassSpec,
    pub exotic: Option<Rc<dyn Exotic>>,
}
impl ClassInfo {
    pub fn trace(&self, _: &mut Tracer) {}
}
/// The well-known symbols, for `ClassSpec::symbol_method`.
pub mod symbols {
    pub use crate::atoms::sym::{
        async_iterator as ASYNC_ITERATOR, iterator as ITERATOR, to_primitive as TO_PRIMITIVE,
        to_string_tag as TO_STRING_TAG, unscopables as UNSCOPABLES,
    };
}

impl Cx {
    pub fn realm(&self) -> RealmId {
        self.realm
    }
    /// Another realm, for instance for a frame that a script creates.
    pub fn create_realm(&mut self) -> RealmId {
        self.new_realm()
    }
    /// Does something as if it came from another realm.
    pub fn in_realm<R>(&mut self, realm: RealmId, f: impl FnOnce(&mut Cx) -> R) -> R {
        let before = std::mem::replace(&mut self.realm, realm);
        let r = f(self);
        self.realm = before;
        r
    }
    /// The collector will run as soon as it can.
    pub fn collect_soon(&mut self) {
        if !self.collecting() {
            self.heap.threshold = 0;
        }
    }
    pub fn global(&self) -> Object {
        self.r().global
    }
    /// What scripts get as `this` and `globalThis`: for the `WindowProxy` of a page.
    pub fn set_global_this(&mut self, o: Object) {
        let r = self.realm.0 as usize;
        self.realms[r].global_this = o;
        let g = self.global();
        self.put_raw(g, PropKey::Str(atom::global_this), o.into(), WC);
    }
    pub fn global_handle(&mut self, v: impl Into<Value>) -> Global {
        new_global(&self.roots, v.into())
    }

    pub fn weak_handle(&mut self, o: Object) -> Weak {
        let mut t = self.roots.borrow_mut();
        let at = match t.weak_free.pop() {
            Some(i) => i,
            None => {
                t.weak.push(Value::UNDEFINED);
                t.weak.len() - 1
            }
        };
        t.weak[at] = o.into();
        Weak {
            table: self.roots.clone(),
            at,
        }
    }

    // --- Classes.
    /// Once per engine: every realm makes its own constructor and prototype the first time it needs them.
    pub fn define_class(&mut self, spec: ClassSpec) -> ClassId {
        let exotic = spec.exotic.clone();
        self.classes.push(Rc::new(ClassInfo { spec, exotic }));
        ClassId(self.classes.len() as u32 - 1)
    }
    fn class_objects(&mut self, id: ClassId) -> (Object, Object) {
        let r = self.realm.0 as usize;
        let at = id.0 as usize;
        if let Some(Some(c)) = self.realms[r].classes.get(at) {
            return *c;
        }
        let info = self.classes[at].clone();
        let spec = &info.spec;
        let (fproto, oproto) = match spec.parent {
            Some(p) => self.class_objects(p),
            None => (self.intr(Intr::FunctionProto), self.intr(Intr::ObjectProto)),
        };
        fn illegal(cx: &mut Cx, _: &Args) -> JsResult {
            Err(cx.type_error("Illegal constructor"))
        }
        let (len, f) = spec.constructor.unwrap_or((0, illegal));
        let name = self.heap.intern(spec.name);
        let native = Native {
            f,
            quick: Quick::No,
            rust: None,
            captures: vec![],
            realm: self.realm,
        };
        let ctor = self.native_raw(name.into(), len, native, fproto, CONSTRUCTOR);
        let proto = self.new_object_with_proto(Some(oproto));
        self.put_raw(ctor, PropKey::Str(atom::prototype), proto.into(), 0);
        self.put_raw(proto, PropKey::Str(atom::constructor), ctor.into(), WC);
        self.put_raw(proto, PropKey::Sym(sym::to_string_tag), name.into(), C);
        for (o, list) in [(proto, &spec.members), (ctor, &spec.statics)] {
            for m in list {
                self.add_member(o, m);
            }
        }
        let classes = &mut self.realms[r].classes;
        if classes.len() <= at {
            classes.resize(at + 1, None);
        }
        classes[at] = Some((ctor, proto));
        (ctor, proto)
    }
    fn add_member(&mut self, o: Object, m: &MemberSpec) {
        let key = |cx: &mut Cx, k: PropKeySpec| match k {
            PropKeySpec::Name(n) => (cx.key(n), n.to_string()),
            PropKeySpec::Sym(s) => {
                let t = cx.heap.syms[s]
                    .desc
                    .map(|d| cx.text(d).to_string())
                    .unwrap_or_default();
                (PropKey::Sym(s), format!("[{t}]"))
            }
        };
        match *m {
            MemberSpec::Method(k, len, f) => {
                let (k, name) = key(self, k);
                let f = self.new_function(&name, len, f);
                let attrs = if matches!(k, PropKey::Sym(_)) {
                    WC
                } else {
                    WEC
                };
                self.put_raw(o, k, f.into(), attrs);
            }
            MemberSpec::Accessor(k, get, set) => {
                let (k, name) = key(self, k);
                let g = self.new_function(&format!("get {name}"), 0, get).into();
                let s = set.map(|s| self.new_function(&format!("set {name}"), 1, s));
                self.put_accessor(o, k, g, s.into(), E | C);
            }
            MemberSpec::Constant(k, v) => {
                let k = self.key(k);
                self.put_raw(o, k, Value::number(v), E);
            }
        }
    }
    pub fn class_constructor(&mut self, id: ClassId) -> Object {
        self.class_objects(id).0
    }
    pub fn class_prototype(&mut self, id: ClassId) -> Object {
        self.class_objects(id).1
    }
    /// Puts the constructor in the global object under its name.
    pub fn install_class(&mut self, id: ClassId) {
        let c = self.class_constructor(id);
        let k = self.key(self.classes[id.0 as usize].clone().spec.name);
        let g = self.global();
        self.put_raw(g, k, c.into(), WC);
    }
    pub fn new_host(&mut self, class: ClassId, data: impl HostData) -> Object {
        let p = self.class_prototype(class);
        self.new_host_with_proto(class, Some(p), data)
    }
    /// For constructors: respects `new.target`, so that scripts can extend the class.
    pub fn construct_host(
        &mut self,
        args: &Args,
        class: ClassId,
        data: impl HostData,
    ) -> JsResult<Object> {
        let proto = self.prototype_for(args, class)?;
        Ok(self.new_host_with_proto(class, Some(proto), data))
    }
    /// The prototype that `new.target` asks for. A TypeError if the constructor was called without `new`.
    pub fn prototype_for(&mut self, args: &Args, class: ClassId) -> JsResult<Object> {
        let Some(nt) = args.new_target.as_object() else {
            let n = self.classes[class.0 as usize].spec.name;
            return Err(self.type_error(format!(
                "Failed to construct '{n}': Please use the 'new' operator"
            )));
        };
        let p = self.get(nt, PropKey::Str(atom::prototype))?;
        match p.as_object() {
            Some(p) => Ok(p),
            None => {
                let here = self.realm;
                self.realm = self.realm_of(nt)?;
                let p = self.class_prototype(class);
                self.realm = here;
                Ok(p)
            }
        }
    }
    pub fn new_host_with_proto(
        &mut self,
        class: ClassId,
        proto: Option<Object>,
        data: impl HostData,
    ) -> Object {
        let info = &self.classes[class.0 as usize];
        let mut flags = if info.exotic.is_some() { EXOTIC } else { 0 };
        if info.spec.html_dda {
            flags |= HTMLDDA | CALLABLE;
        }
        self.new_kind(
            proto,
            Kind::Host(Box::new(HostObject {
                class,
                data: Box::new(data),
            })),
            flags,
        )
    }
    /// Turns the global object into an object of a class of the host, such as `Window`.
    pub fn set_global_class(&mut self, class: ClassId, data: impl HostData) {
        let g = self.global();
        let p = self.class_prototype(class);
        self.change_proto(g, Some(p));
        let exotic = self.classes[class.0 as usize].exotic.is_some();
        let c = self.om(g);
        c.kind = Kind::Host(Box::new(HostObject {
            class,
            data: Box::new(data),
        }));
        c.flags |= if exotic { EXOTIC } else { 0 };
    }
    /// The data of an object of the host, if it is of type `T`.
    pub fn host<T: HostData>(&self, v: impl Into<Value>) -> Option<&T> {
        match self.kind_of(v.into()) {
            Kind::Host(h) => (h.data.as_ref() as &dyn Any).downcast_ref(),
            _ => None,
        }
    }
    pub fn host_mut<T: HostData>(&mut self, v: impl Into<Value>) -> Option<&mut T> {
        match &mut self.om(v.into().as_object()?).kind {
            Kind::Host(h) => (h.data.as_mut() as &mut dyn Any).downcast_mut(),
            _ => None,
        }
    }
    pub fn host_class(&self, v: impl Into<Value>) -> Option<ClassId> {
        match self.kind_of(v.into()) {
            Kind::Host(h) => Some(h.class),
            _ => None,
        }
    }
    /// Whether the class of an object is `class` or descends from it.
    pub fn is_instance(&self, v: impl Into<Value>, class: ClassId) -> bool {
        let mut c = self.host_class(v);
        while let Some(x) = c {
            if x == class {
                return true;
            }
            c = self.classes[x.0 as usize].spec.parent;
        }
        false
    }
    /// Whether the object, or optionally its prototypes, has an ordinary property. Runs no script.
    pub fn has_ordinary(&self, o: Object, key: PropKey, inherited: bool) -> bool {
        let mut cur = Some(o);
        while let Some(x) = cur {
            if self.find(x, key).is_some() {
                return true;
            }
            cur = self.proto_of(x).filter(|_| inherited);
        }
        false
    }
    /// A plain method on any object, not enumerable.
    pub fn define_function(&mut self, o: Object, name: &str, len: u32, f: NativeFn) {
        let k = self.key(name);
        let f = self.new_function(name, len, f);
        self.put_raw(o, k, f.into(), WC);
    }
    pub fn define_accessor(&mut self, o: Object, name: &str, get: NativeFn, set: Option<NativeFn>) {
        let k = self.key(name);
        let g = self.new_function(&format!("get {name}"), 0, get).into();
        let s = set.map(|s| self.new_function(&format!("set {name}"), 1, s));
        self.put_accessor(o, k, g, s.into(), E | C);
    }
    /// A data property, enumerable and free to change, without running setters.
    pub fn define_value(&mut self, o: Object, name: &str, v: impl Into<Value>) {
        self.put(o, name, v);
    }

    // --- Scripts.
    /// Runs a script at the top of the realm. `name` and `first_line` appear in errors.
    pub fn eval_script(&mut self, source: &str, name: &str, first_line: u32) -> JsResult {
        let src = Source {
            name: name.into(),
            text: source.as_bytes().to_vec(),
            first_line,
            base: None,
        };
        let r = self.run_script(Rc::new(src));
        if let Ok(v) = r {
            self.root(v);
        }
        r
    }
    pub fn eval(&mut self, source: &str) -> JsResult {
        self.eval_script(source, "<eval>", 1)
    }

    /// Where the last script that took too long was, the innermost call first.
    pub fn stopped_at(&self) -> &[StackFrame] {
        &self.stopped_at
    }

    // --- Microtasks.
    /// Runs microtasks until none is left. Stops only if the script is interrupted.
    pub fn run_jobs(&mut self) -> Result<(), Fatal> {
        while let Some(j) = self.jobs.pop_front() {
            let n = self.tmp.len();
            let realm = self.realm;
            let r = self.run_job(j);
            self.realm = realm;
            self.kept.clear();
            match r {
                Ok(()) => {}
                Err(Error::Fatal(f)) => return Err(f),
                Err(Error::Throw(e)) => {
                    self.root(e);
                    self.hooks.clone().report(self, e);
                }
            }
            self.tmp.truncate(n);
        }
        Ok(())
    }
    /// How long what is running may still take, from now: after waiting for the person, for example.
    pub fn restart_time(&mut self, limit: Duration) {
        self.deadline = Some(Instant::now() + limit);
    }
    pub fn has_jobs(&self) -> bool {
        !self.jobs.is_empty()
    }
    /// Forgets what is pending: for a page that goes away.
    pub fn clear_jobs(&mut self) {
        self.jobs.clear();
    }
    pub fn queue_microtask(&mut self, f: impl FnOnce(&mut Cx) -> JsResult<()> + 'static) {
        self.jobs.push_back(Job::Native(Box::new(f)));
    }
    pub fn queue_call(&mut self, f: Value, args: &[Value]) {
        self.jobs.push_back(Job::Call(f, args.to_vec()));
    }

    // --- Promises.
    pub fn promise_state(&self, p: impl Into<Value>) -> Option<PromiseState> {
        match self.kind_of(p.into()) {
            Kind::Promise(p) => Some(p.state),
            _ => None,
        }
    }
    /// Calls `f` in a microtask when `v` settles; a value that is not a promise counts as already fulfilled.
    /// Returns the promise of what `f` returns. As with `new_closure`, `f` keeps values only as `Global`.
    pub fn promise_then(
        &mut self,
        v: Value,
        f: impl Fn(&mut Cx, Result<Value, Value>) -> JsResult + 'static,
    ) -> JsResult<Object> {
        let p = self.promise_resolve_value(v)?;
        let out = self.new_promise();
        let cap = Capability {
            promise: out.into(),
            resolve: Value::UNDEFINED,
            reject: Value::UNDEFINED,
        };
        let h = Handler::Rust(Rc::new(f));
        self.perform_then(
            p,
            Reaction {
                cap: Some(cap),
                ok: h.clone(),
                err: h,
            },
        );
        Ok(out)
    }

    // --- Binary data.
    pub fn new_array_buffer(&mut self, bytes: Vec<u8>) -> Object {
        self.new_intr(
            Intr::BufferProto,
            Kind::Buffer(Box::new(Buffer {
                bytes,
                ..Default::default()
            })),
        )
    }
    /// A typed array over a whole new buffer.
    pub fn new_typed_array(&mut self, ty: ElemType, bytes: Vec<u8>) -> Object {
        let len = bytes.len() / ty.size();
        let buffer = self.new_array_buffer(bytes);
        self.new_intr(
            ty.proto(),
            Kind::Typed(Box::new(View {
                ty,
                buffer,
                offset: 0,
                len: Some(len),
            })),
        )
        .also_exotic(self)
    }
    /// The bytes of an `ArrayBuffer`, or the part that a typed array or a `DataView` shows.
    pub fn bytes(&self, v: impl Into<Value>) -> Option<&[u8]> {
        let v = v.into();
        let (b, r) = self.byte_range(v)?;
        match self.kind(b) {
            Kind::Buffer(b) => b.bytes.get(r),
            _ => None,
        }
    }
    pub fn bytes_mut(&mut self, v: impl Into<Value>) -> Option<&mut [u8]> {
        let v = v.into();
        let (b, r) = self.byte_range(v)?;
        match &mut self.om(b).kind {
            Kind::Buffer(b) => b.bytes.get_mut(r),
            _ => None,
        }
    }
    fn byte_range(&self, v: Value) -> Option<(Object, std::ops::Range<usize>)> {
        match self.kind_of(v) {
            Kind::Buffer(b) => Some((v.as_object()?, 0..b.bytes.len())),
            Kind::Typed(t) => {
                let n = self.typed_len(v.as_object()?)?;
                Some((t.buffer, t.offset..t.offset + n * t.ty.size()))
            }
            Kind::DataView(t) => {
                let Kind::Buffer(b) = self.kind(t.buffer) else {
                    return None;
                };
                let end = t.len.map_or(b.bytes.len(), |n| t.offset + n);
                Some((t.buffer, t.offset..end))
            }
            _ => None,
        }
    }
    /// Takes the bytes and leaves the buffer detached, as a transfer does.
    pub fn detach_buffer(&mut self, o: Object) -> Option<Vec<u8>> {
        match &mut self.om(o).kind {
            Kind::Buffer(b) if !b.shared && !b.detached => {
                b.detached = true;
                b.max = b.max.map(|_| 0);
                Some(std::mem::take(&mut b.bytes))
            }
            _ => None,
        }
    }
    /// What an object is, for a structured clone or a console.
    pub fn class_name(&self, o: Object) -> &'static str {
        match self.kind(o) {
            Kind::Array(_) => "Array",
            Kind::Closure(_) | Kind::Native(_) | Kind::Bound(_) => "Function",
            Kind::Primitive(v) => match v.kind() {
                ValueKind::String(_) => "String",
                ValueKind::Number(_) => "Number",
                ValueKind::Bool(_) => "Boolean",
                ValueKind::Symbol(_) => "Symbol",
                _ => "BigInt",
            },
            Kind::Date(_) => "Date",
            Kind::Error(_) => "Error",
            Kind::RegExp(_) => "RegExp",
            Kind::Map(_) => "Map",
            Kind::Set(_) => "Set",
            Kind::WeakMap(_) => "WeakMap",
            Kind::WeakSet(_) => "WeakSet",
            Kind::Buffer(b) if b.shared => "SharedArrayBuffer",
            Kind::Buffer(_) => "ArrayBuffer",
            Kind::Typed(t) => t.ty.name(),
            Kind::DataView(_) => "DataView",
            Kind::Promise(_) => "Promise",
            Kind::Proxy(_) => "Proxy",
            Kind::Host(h) => self.classes[h.class.0 as usize].spec.name,
            _ => "Object",
        }
    }
    /// The entries of a `Map`, or the values of a `Set` twice each.
    pub fn collection_entries(&self, o: Object) -> Vec<(Value, Value)> {
        match self.kind(o) {
            Kind::Map(m) => m
                .entries
                .iter()
                .filter(|e| !e.0.is_hole())
                .copied()
                .collect(),
            Kind::Set(m) => m
                .entries
                .iter()
                .filter(|e| !e.0.is_hole())
                .map(|e| (e.0, e.0))
                .collect(),
            _ => vec![],
        }
    }
    /// The primitive inside `new Number(1)` or the like, or the time of a `Date`.
    pub fn inner_value(&self, o: Object) -> Option<Value> {
        match self.kind(o) {
            Kind::Primitive(v) => Some(*v),
            Kind::Date(t) => Some(Value::number(*t)),
            _ => None,
        }
    }

    // --- Exceptions.
    pub fn exception_info(&mut self, error: Value) -> ExceptionInfo {
        let mut trace = Trace::default();
        let mut message = String::new();
        let mut name = String::new();
        if let Some(o) = error.as_object() {
            if let Kind::Error(t) = self.kind(o) {
                trace = (**t).clone();
            }
            // Through data properties only: reporting an error must not run scripts.
            for (k, to) in [(atom::name, &mut name), (atom::message, &mut message)] {
                let mut cur = Some(o);
                while let Some(x) = cur {
                    if let Some((l, _)) = self.find(x, PropKey::Str(k)) {
                        let v = self.load(x, l);
                        if v.as_pair().is_none() && !v.is_object() && v.as_symbol().is_none() {
                            *to = self.to_rust_string(v).unwrap_or_default();
                        }
                        break;
                    }
                    cur = self.proto_of(x);
                }
            }
            if name.is_empty() {
                // `throw new Mine()`: the name of the class says more than nothing.
                let mut cur = Some(o);
                while let Some(x) = cur {
                    if let Some((l, _)) = self.find(x, PropKey::Str(atom::constructor)) {
                        if let Some(f) = self
                            .load(x, l)
                            .as_object()
                            .filter(|&f| self.is_callable(f.into()))
                        {
                            name = self.function_name(f);
                        }
                        break;
                    }
                    cur = self.proto_of(x);
                }
                if name == "Object" {
                    name.clear();
                }
            }
            if !self.is_error(o) && name.is_empty() && message.is_empty() {
                message = self.describe(error);
            }
        } else {
            message = match error.as_string() {
                Some(s) => self.text(s).to_string(),
                None => self.describe(error),
            };
        }
        if trace.0.is_empty()
            && let Some((v, t)) = &self.thrown
            && *v == error
        {
            trace = t.clone();
        }
        let mut stack = self.resolve_trace(&trace);
        if let Some((v, file, line, column)) = &self.syntax_at
            && *v == error
        {
            // First where the text is wrong, and then who asked for it to be compiled.
            stack.insert(
                0,
                StackFrame {
                    function: String::new(),
                    file: file.clone(),
                    line: *line,
                    column: *column,
                },
            );
        }
        ExceptionInfo {
            name,
            message,
            stack,
        }
    }
    pub(crate) fn is_error(&self, o: Object) -> bool {
        matches!(self.kind(o), Kind::Error(_))
    }
    pub(crate) fn resolve_trace(&mut self, t: &Trace) -> Vec<StackFrame> {
        t.0.iter()
            .map(|(f, pc)| {
                let (file, line, column) = f.position(*pc);
                let name = f
                    .func
                    .name
                    .map(|n| self.text(n).to_string())
                    .unwrap_or_default();
                StackFrame {
                    function: name,
                    file,
                    line,
                    column,
                }
            })
            .collect()
    }
}

trait AlsoExotic {
    fn also_exotic(self, cx: &mut Cx) -> Self;
}
impl AlsoExotic for Object {
    fn also_exotic(self, cx: &mut Cx) -> Self {
        cx.om(self).flags |= EXOTIC;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StackFrame {
    /// Empty for anonymous functions and the top of a script.
    pub function: String,
    pub file: String,
    pub line: u32,
    pub column: u32,
}
#[derive(Clone, Debug, Default)]
pub struct ExceptionInfo {
    /// Empty when what was thrown is not an error.
    pub name: String,
    pub message: String,
    /// The innermost call first.
    pub stack: Vec<StackFrame>,
}
impl std::fmt::Display for ExceptionInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.name.is_empty(), self.message.is_empty()) {
            (true, _) => write!(f, "{}", self.message)?,
            (_, true) => write!(f, "{}", self.name)?,
            _ => write!(f, "{}: {}", self.name, self.message)?,
        }
        for s in &self.stack {
            let n = if s.function.is_empty() {
                "<anonymous>"
            } else {
                &s.function
            };
            write!(f, "\n    at {n} ({}:{}:{})", s.file, s.line, s.column)?;
        }
        Ok(())
    }
}

// --- Modules.

/// A module of this engine. It lives until its realm is dropped.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ModuleId(pub(crate) u32);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModuleRequest {
    pub specifier: String,
    /// `with { type: "json" }`.
    pub attributes: Vec<(String, String)>,
}
pub struct DynamicImport {
    /// The name of the script or module that asks.
    pub referrer: String,
    pub request: ModuleRequest,
    pub promise: Global,
}

/// Reads the time zone of the system. For a process that is going to lose access to files: without it, every date
/// would be in UTC. The other zones are read from `/usr/share/zoneinfo` when a page names them.
pub fn load_time_zone() {
    crate::builtins::date::TimeZone::system();
}

/// Milliseconds since 1970 as the clock on the wall shows them, for whoever draws dates outside of a page.
pub fn local_now() -> f64 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let zone = crate::builtins::date::TimeZone::system();
    (t + zone.offset(t.div_euclid(1000)) as i64 * 1000) as f64
}
