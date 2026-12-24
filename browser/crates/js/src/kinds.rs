//! What an object is, besides its properties.
use crate::api::{ClassId, HostData};
use crate::bytecode::{Code, FuncProto};
use crate::cx::{Args, Cx, RealmId};
use crate::heap::{FxMap, FxSet, Tracer};
use crate::value::*;
use crate::vm::Frame;
use std::rc::Rc;

pub type NativeFn = fn(&mut Cx, &Args) -> JsResult;
pub type RustFn = Rc<dyn Fn(&mut Cx, &Args) -> JsResult>;

pub enum Kind {
    Vacant,
    Ordinary,
    /// Its length.
    Array(u32),
    Closure(Box<Closure>),
    Native(Box<Native>),
    Bound(Box<Bound>),
    /// `new Number(1)` and the like.
    Primitive(Value),
    Date(f64),
    Error(Box<Trace>),
    RegExp(Box<RegExpData>),
    Map(Box<MapData>),
    Set(Box<MapData>),
    WeakMap(Box<FxMap<Value, Value>>),
    WeakSet(Box<FxMap<Value, Value>>),
    WeakRef(Value),
    Finalizer(Box<Finalizer>),
    Buffer(Box<Buffer>),
    Typed(Box<View>),
    DataView(Box<View>),
    Promise(Box<PromiseData>),
    Proxy(Box<ProxyData>),
    Generator(Box<GenData>),
    Arguments(Option<Box<MappedArgs>>),
    Namespace(u32),
    ForIn(Box<ForIn>),
    Iter(Box<Iter>),
    Helper(Box<Helper>),
    Disposer(Box<Disposer>),
    RawJson,
    Intl(Box<crate::builtins::intl::Data>),
    Temporal(Box<crate::builtins::Temporal>),
    Host(Box<HostObject>),
}

pub struct Closure {
    pub func: Rc<FuncProto>,
    pub env: Option<EnvId>,
    pub home: Option<Object>,
    pub realm: RealmId,
    /// For a class: the function that defines the fields of each instance.
    pub fields: Option<Object>,
}
/// What the interpreter does by itself, in the usual cases, instead of calling a native function.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quick {
    No,
    CharCodeAt,
    CharAt,
    FromCharCode,
    Push,
    Floor,
    Abs,
    Max,
    Min,
    IsArray,
    HasOwn,
}
pub struct Native {
    pub f: NativeFn,
    pub quick: Quick,
    pub rust: Option<RustFn>,
    pub captures: Vec<Value>,
    pub realm: RealmId,
}
pub struct Bound {
    pub target: Object,
    pub this: Value,
    pub args: Vec<Value>,
}
/// Where an error was created.
#[derive(Clone, Default)]
pub struct Trace(pub Vec<(Rc<Code>, u32)>);
pub struct RegExpData {
    pub source: Str,
    pub flags: Str,
    pub program: Rc<crate::regexp::Program>,
    pub realm: RealmId,
    /// Created by the `RegExp` of its realm and not by a subclass, for the legacy static properties.
    pub legacy: bool,
}

/// Insertion ordered. Deleted entries stay as holes until the collector, which knows every iterator that is
/// half way through, closes them up.
#[derive(Default)]
pub struct MapData {
    pub entries: Vec<(Value, Value)>,
    /// Every entry before this one is a hole.
    pub first: usize,
    /// From the normalised key: strings by their interned form, numbers by value.
    pub index: FxMap<Value, u32>,
}
impl MapData {
    pub fn live(&self) -> usize {
        self.index.len()
    }
    pub fn get(&self, k: Value) -> Option<Value> {
        self.index.get(&k).map(|&i| self.entries[i as usize].1)
    }
    pub fn insert(&mut self, norm: Value, key: Value, v: Value) {
        match self.index.entry(norm) {
            std::collections::hash_map::Entry::Occupied(e) => self.entries[*e.get() as usize].1 = v,
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(self.entries.len() as u32);
                self.entries.push((key, v));
            }
        }
    }
    pub fn remove(&mut self, k: Value) -> bool {
        let Some(i) = self.index.remove(&k) else {
            return false;
        };
        self.entries[i as usize] = (Value::HOLE, Value::UNDEFINED);
        while self.entries.get(self.first).is_some_and(|e| e.0.is_hole()) {
            self.first += 1;
        }
        true
    }
    pub fn clear(&mut self) {
        self.index.clear();
        self.entries[self.first..].fill((Value::HOLE, Value::UNDEFINED));
        self.first = self.entries.len();
    }
}
pub struct Finalizer {
    pub callback: Value,
    /// Target, held value, token.
    pub entries: Vec<(Value, Value, Value)>,
    pub dead: Vec<Value>,
}
#[derive(Default)]
pub struct Buffer {
    pub bytes: Vec<u8>,
    pub max: Option<usize>,
    pub detached: bool,
    pub shared: bool,
    pub immutable: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ElemType {
    I8,
    U8,
    U8C,
    I16,
    U16,
    I32,
    U32,
    F16,
    F32,
    F64,
    I64,
    U64,
}
#[derive(Clone, Copy)]
pub struct View {
    pub ty: ElemType,
    pub buffer: Object,
    pub offset: usize,
    /// In elements for an array, in bytes for a `DataView`; `None` when it follows the end of the buffer.
    pub len: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PromiseState {
    Pending,
    Fulfilled(Value),
    Rejected(Value),
}
#[derive(Clone, Copy)]
pub struct Capability {
    pub promise: Value,
    pub resolve: Value,
    pub reject: Value,
}
#[derive(Clone)]
pub enum Handler {
    Default,
    Call(Value),
    /// Continues an async function.
    Resume(Object),
    Rust(Rc<dyn Fn(&mut Cx, Result<Value, Value>) -> JsResult>),
}
#[derive(Clone)]
pub struct Reaction {
    pub cap: Option<Capability>,
    pub ok: Handler,
    pub err: Handler,
}
impl Reaction {
    pub fn trace(&self, t: &mut Tracer) {
        if let Some(c) = &self.cap {
            t.values(&[c.promise, c.resolve, c.reject]);
        }
        for h in [&self.ok, &self.err] {
            match h {
                Handler::Call(v) => t.value(*v),
                Handler::Resume(o) => t.object(*o),
                _ => {}
            }
        }
    }
}
pub struct PromiseData {
    pub state: PromiseState,
    pub reactions: Vec<Reaction>,
    pub handled: bool,
}
pub struct ProxyData {
    /// `None` once revoked.
    pub inner: Option<(Object, Object)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GenState {
    Start,
    Suspended,
    Running,
    /// An async generator waiting for the value of a `return` once finished.
    Draining,
    Done,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Resume {
    Next,
    Throw,
    Return,
}
pub enum GenKind {
    Sync,
    /// An async function and its promise.
    Async(Object),
    AsyncGen(std::collections::VecDeque<(Resume, Value, Capability)>),
    /// The body of a module with top-level `await`.
    Module(u32),
}
pub struct GenData {
    pub state: GenState,
    pub saved: Option<(Frame, Vec<Value>)>,
    pub kind: GenKind,
}
pub struct MappedArgs {
    pub env: EnvId,
    /// For each argument, the slot of its parameter.
    pub slots: Vec<Option<u32>>,
}
pub struct ForIn {
    pub object: Option<Object>,
    pub keys: Vec<PropKey>,
    pub at: usize,
    pub seen: FxSet<PropKey>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum IterKind {
    Array,
    Map,
    Set,
    String,
    RegExp,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum IterItem {
    Keys,
    Values,
    Entries,
}
pub struct Iter {
    pub kind: IterKind,
    pub item: IterItem,
    /// `HOLE` once finished.
    pub target: Value,
    pub at: usize,
    pub text: Value,
    pub global: bool,
    pub unicode: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HelperKind {
    Map,
    Filter,
    Take,
    Drop,
    FlatMap,
    Concat,
    Zip,
    Chunks,
    Windows,
    /// `Iterator.from` over an object that does not inherit from `Iterator`.
    Wrap,
    /// The async view of a sync iterator.
    AsyncFromSync,
}
pub struct Helper {
    pub kind: HelperKind,
    pub iter: Value,
    pub next: Value,
    pub func: Value,
    pub inner: Option<(Value, Value)>,
    pub count: f64,
    pub limit: f64,
    pub list: Vec<Value>,
    pub running: bool,
    pub started: bool,
    pub done: bool,
}
#[derive(Default)]
pub struct Disposer {
    /// Value, method, and whether its result is awaited.
    pub stack: Vec<(Value, Value, bool)>,
    pub disposed: bool,
    pub is_async: bool,
}
pub struct HostObject {
    pub class: ClassId,
    pub data: Box<dyn HostData>,
}

impl Kind {
    /// Whether the collector has work to do on it after marking.
    pub fn is_weak(&self) -> bool {
        matches!(
            self,
            Kind::WeakMap(_)
                | Kind::WeakSet(_)
                | Kind::WeakRef(_)
                | Kind::Finalizer(_)
                | Kind::Iter(_)
                | Kind::Map(_)
                | Kind::Set(_)
        )
    }
    pub fn trace(&self, t: &mut Tracer) {
        match self {
            Kind::Closure(c) => {
                t.func(&c.func);
                t.value(Value::env(c.env));
                t.value(c.home.into());
                t.value(c.fields.into());
                t.realms.push(c.realm.0);
            }
            Kind::Native(n) => {
                t.values(&n.captures);
                t.realms.push(n.realm.0);
            }
            Kind::Bound(b) => {
                t.object(b.target);
                t.value(b.this);
                t.values(&b.args);
            }
            Kind::Primitive(v) => t.value(*v),
            Kind::Error(s) => s.0.iter().for_each(|f| t.code(&f.0)),
            Kind::RegExp(r) => {
                t.values(&[r.source.into(), r.flags.into()]);
            }
            Kind::Map(m) | Kind::Set(m) => {
                for (k, v) in &m.entries {
                    t.value(*k);
                    t.value(*v);
                }
                m.index.keys().for_each(|k| t.value(*k));
            }
            Kind::Finalizer(f) => {
                t.value(f.callback);
                f.entries.iter().for_each(|e| t.value(e.1));
                t.values(&f.dead);
            }
            Kind::Typed(v) | Kind::DataView(v) => t.object(v.buffer),
            Kind::Promise(p) => {
                if let PromiseState::Fulfilled(v) | PromiseState::Rejected(v) = p.state {
                    t.value(v);
                }
                p.reactions.iter().for_each(|r| r.trace(t));
            }
            Kind::Proxy(p) => {
                if let Some((a, b)) = p.inner {
                    t.object(a);
                    t.object(b);
                }
            }
            Kind::Generator(g) => {
                if let Some((f, regs)) = &g.saved {
                    f.trace(t);
                    t.values(regs);
                }
                match &g.kind {
                    GenKind::Async(p) => t.object(*p),
                    GenKind::AsyncGen(q) => q
                        .iter()
                        .for_each(|(_, v, c)| t.values(&[*v, c.promise, c.resolve, c.reject])),
                    _ => {}
                }
            }
            Kind::Arguments(Some(a)) => t.value(Value::env(Some(a.env))),
            Kind::ForIn(f) => {
                t.value(f.object.into());
                for k in f.keys.iter().chain(&f.seen) {
                    match *k {
                        PropKey::Str(s) => t.value(s.into()),
                        PropKey::Sym(s) => t.value(s.into()),
                        PropKey::Index(_) => {}
                    }
                }
            }
            Kind::Iter(i) => t.values(&[i.target, i.text]),
            Kind::Helper(h) => {
                t.values(&[h.iter, h.next, h.func]);
                t.values(&h.list);
                if let Some((a, b)) = h.inner {
                    t.values(&[a, b]);
                }
            }
            Kind::Intl(d) => t.value(d.bound),
            Kind::Disposer(d) => d.stack.iter().for_each(|e| t.values(&[e.0, e.1])),
            Kind::Host(h) => h.data.trace(t),
            _ => {}
        }
    }
    pub fn heap_size(&self) -> usize {
        match self {
            Kind::Closure(_) => 48,
            Kind::Native(n) => 64 + n.captures.capacity() * 8,
            Kind::Bound(b) => 48 + b.args.capacity() * 8,
            Kind::Error(s) => 24 + s.0.capacity() * 16,
            Kind::RegExp(_) => 48,
            Kind::Map(m) | Kind::Set(m) => 64 + m.entries.capacity() * 16 + m.index.capacity() * 18,
            Kind::WeakMap(m) | Kind::WeakSet(m) => 32 + m.capacity() * 18,
            Kind::Finalizer(f) => 64 + f.entries.capacity() * 24,
            Kind::Buffer(b) => 64 + b.bytes.capacity(),
            Kind::Typed(_) | Kind::DataView(_) => 40,
            Kind::Promise(p) => 56 + p.reactions.capacity() * std::mem::size_of::<Reaction>(),
            Kind::Generator(g) => 200 + g.saved.as_ref().map_or(0, |s| s.1.capacity() * 8),
            Kind::ForIn(f) => 96 + f.keys.capacity() * 8 + f.seen.capacity() * 10,
            Kind::Iter(_) => 48,
            Kind::Intl(_) => 256,
            Kind::Temporal(_) => 96,
            Kind::Helper(_) => 128,
            Kind::Disposer(d) => 32 + d.stack.capacity() * 24,
            Kind::Host(h) => 24 + h.data.heap_size(),
            _ => 0,
        }
    }
}
