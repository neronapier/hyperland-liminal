//! `Cx`: everything a script or a native function can reach. It is the engine once somebody has entered it.
use crate::api::{ClassInfo, Hooks};
use crate::ast::Ast;
use crate::atoms::atom;
use crate::heap::*;
use crate::kinds::*;
use crate::small::{Items, Slots};
use crate::text::Text;
use crate::value::*;
use crate::vm::Frame;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// A global object with its own copy of the standard library.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RealmId(pub(crate) u32);

macro_rules! intrinsics {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub(crate) enum Intr { $($name),* }
        pub(crate) const INTRINSICS: usize = [$(Intr::$name),*].len();
    };
}
intrinsics! {
    ObjectProto, FunctionProto, ArrayProto, StringProto, NumberProto, BooleanProto, SymbolProto, BigIntProto,
    ErrorProto, TypeErrorProto, RangeErrorProto, SyntaxErrorProto, ReferenceErrorProto, EvalErrorProto,
    UriErrorProto, AggregateErrorProto, SuppressedErrorProto, IteratorProto, AsyncIteratorProto, ArrayIteratorProto,
    MapIteratorProto, SetIteratorProto, StringIteratorProto, RegExpStringIteratorProto, IteratorHelperProto,
    WrapForIteratorProto, AsyncFromSyncProto, GeneratorProto, AsyncGeneratorProto, GeneratorFunctionProto,
    AsyncGeneratorFunctionProto, AsyncFunctionProto, PromiseProto, RegExpProto, DateProto, MapProto, SetProto,
    WeakMapProto, WeakSetProto, WeakRefProto, FinalizerProto, BufferProto, SharedBufferProto, DataViewProto,
    TypedProto, I8Proto, U8Proto, U8CProto, I16Proto, U16Proto, I32Proto, U32Proto, F16Proto, F32Proto, F64Proto,
    I64Proto, U64Proto, DisposerProto, AsyncDisposerProto, NumberFormatProto, DateTimeFormatProto, CollatorProto,
    PluralRulesProto, ListFormatProto, RelativeTimeFormatProto, LocaleProto, SegmenterProto, SegmentsProto,
    SegmentIteratorProto, InstantProto, PlainDateProto, PlainTimeProto, PlainDateTimeProto, ZonedDateTimeProto,
    PlainYearMonthProto, PlainMonthDayProto, DurationProto,
    Object, Function, Array, Promise, RegExp, Map, Set, Buffer, SharedBuffer, Typed, Symbol, Iterator,
    I8, U8, U8C, I16, U16, I32, U32, F16, F32, F64, I64, U64,
    HasInstance, ThrowTypeError, ArrayValues, ArrayIteratorNext, MapIteratorNext, SetIteratorNext, GeneratorNext, PromiseThen,
    PromiseResolve, Eval, ObjectToString, ArrayToString, RegExpExec, MapSet, SetAdd, StringIteratorNext, RegExpSnapshot,
    MapEntries, SetValues, StringIterator,
}

pub(crate) struct Realm {
    pub global: Object,
    /// What `this` is at the top of a script: the host may put a proxy of the global there.
    pub global_this: Object,
    pub intr: Vec<Object>,
    pub lex: FxMap<Str, u32>,
    /// Value and whether it is constant.
    pub lex_vals: Vec<(Value, bool)>,
    pub classes: Vec<Option<(Object, Object)>>,
    /// Shape of a plain object, an array, a function with `prototype`, one without, and an iterator result.
    pub shapes: [ShapeId; 5],
    pub alive: bool,
    /// The last match, for `RegExp.$1` and company.
    pub last_match: Option<(Text, Vec<Option<(u32, u32)>>)>,
    pub math_seed: u64,
}

pub(crate) enum Job {
    Reaction {
        reaction: Reaction,
        ok: bool,
        value: Value,
    },
    Thenable {
        promise: Object,
        thenable: Value,
        then: Value,
    },
    Call(Value, Vec<Value>),
    Native(Box<dyn FnOnce(&mut Cx) -> JsResult<()>>),
    Finalize(Object),
}

/// What a native function receives.
#[derive(Clone, Debug)]
pub struct Args {
    pub this: Value,
    /// Undefined unless the function was called with `new`.
    pub new_target: Value,
    /// The native function itself.
    pub callee: Object,
    pub(crate) few: [Value; 4],
    pub(crate) len: u32,
    pub(crate) many: Vec<Value>,
    /// A method of typed arrays is using the one of arrays.
    pub(crate) typed: bool,
}
impl Args {
    pub(crate) fn new(callee: Object, this: Value, args: &[Value], new_target: Value) -> Args {
        let mut few = [Value::UNDEFINED; 4];
        let mut many = vec![];
        if args.len() <= 4 {
            few[..args.len()].copy_from_slice(args);
        } else {
            many = args.to_vec();
        }
        Args {
            this,
            new_target,
            callee,
            few,
            len: args.len() as u32,
            many,
            typed: false,
        }
    }
    /// The argument at `i`, or undefined.
    #[inline]
    pub fn get(&self, i: usize) -> Value {
        self.slice().get(i).copied().unwrap_or_default()
    }
    #[inline]
    pub fn slice(&self) -> &[Value] {
        if self.len <= 4 {
            &self.few[..self.len as usize]
        } else {
            &self.many
        }
    }
    pub fn rest(&self, from: usize) -> &[Value] {
        self.slice().get(from..).unwrap_or_default()
    }
    pub fn len(&self) -> usize {
        self.len as usize
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn is_construct(&self) -> bool {
        !self.new_target.is_undefined()
    }
}

#[derive(Default)]
pub(crate) struct RootTable {
    pub slots: Vec<Value>,
    pub free: Vec<usize>,
    /// These do not keep anything alive: the collector clears them.
    pub weak: Vec<Value>,
    pub weak_free: Vec<usize>,
}

pub struct Cx {
    pub(crate) heap: Heap,
    pub(crate) realms: Vec<Realm>,
    pub(crate) realm: RealmId,
    pub(crate) stack: Vec<Value>,
    pub(crate) frames: Vec<Frame>,
    /// The instruction of the last frame that may fail or call.
    pub(crate) pc: u32,
    pub(crate) tmp: Vec<Value>,
    pub(crate) roots: Rc<RefCell<RootTable>>,
    pub(crate) jobs: VecDeque<Job>,
    pub(crate) kept: Vec<Value>,
    pub(crate) classes: Vec<Rc<ClassInfo>>,
    pub(crate) hooks: Rc<dyn Hooks>,
    pub(crate) modules: Vec<crate::module::Module>,
    pub(crate) stop: Arc<AtomicBool>,
    /// Where the last script that took too long was, the innermost call first.
    pub(crate) stopped_at: Vec<crate::StackFrame>,
    pub(crate) deadline: Option<Instant>,
    pub(crate) memory_limit: usize,
    pub(crate) stack_limit: usize,
    pub(crate) stack_base: usize,
    /// Where the exception on its way was thrown, for those that are not errors.
    pub(crate) thrown: Option<(Value, Trace)>,
    /// The last syntax error, and where it is: file, line and column.
    pub(crate) syntax_at: Option<(Value, String, u32, u32)>,
    /// The arrays whose text is being made, to notice those that contain themselves.
    pub(crate) joining: Vec<Object>,
    /// The last expressions compiled, by the hash of their text.
    pub(crate) regexps: FxMap<u64, (Text, Text, Rc<crate::regexp::Program>)>,
    pub(crate) sources: u32,
    /// Programs that take as much as when they were read. `pack_programs` empties it.
    pub(crate) fresh: Vec<std::rc::Weak<Ast>>,
    /// The time zones that have been used, by their name.
    pub(crate) zones: FxMap<String, Rc<crate::builtins::date::TimeZone>>,
    pub(crate) gc_epoch: u32,
    pub(crate) memo: Vec<crate::object::Memo>,
    pub(crate) async_order: u64,
    pub(crate) locale: String,
    pub(crate) time_zone: Option<Rc<crate::builtins::date::TimeZone>>,
}

pub(crate) const MAX_FRAMES: usize = 9_000;
pub(crate) const MAX_STACK: usize = 1 << 20;
/// As in other engines: 2^29 - 24 units.
pub(crate) const MAX_STRING: usize = (1 << 29) - 24;

/// The address of the native stack, as a number: it is only compared.
#[inline(never)]
pub(crate) fn stack_here() -> usize {
    let x = 0u8;
    std::hint::black_box(&x) as *const u8 as usize
}

impl Cx {
    // --- Heap shortcuts.
    #[inline(always)]
    pub(crate) fn o(&self, o: Object) -> &ObjCell {
        &self.heap.objs[o]
    }
    #[inline(always)]
    pub(crate) fn om(&mut self, o: Object) -> &mut ObjCell {
        &mut self.heap.objs[o]
    }
    #[inline(always)]
    pub(crate) fn kind(&self, o: Object) -> &Kind {
        &self.heap.objs[o].kind
    }
    pub(crate) fn kind_of(&self, v: Value) -> &Kind {
        v.as_object().map_or(&Kind::Vacant, |o| self.kind(o))
    }
    #[inline(always)]
    pub(crate) fn r(&self) -> &Realm {
        &self.realms[self.realm.0 as usize]
    }
    #[inline(always)]
    pub(crate) fn intr(&self, i: Intr) -> Object {
        self.r().intr[i as usize]
    }
    /// Keeps `v` alive until the native function that is running, or the enclosing `scope`, ends.
    #[inline]
    pub fn root(&mut self, v: impl Into<Value>) {
        let v = v.into();
        if v.is_cell() {
            self.tmp.push(v);
        }
    }
    /// Forgets on leaving the temporary roots made inside. For long loops that call scripts.
    pub fn scope<R>(&mut self, f: impl FnOnce(&mut Cx) -> R) -> R {
        let n = self.tmp.len();
        let r = f(self);
        self.tmp.truncate(n);
        r
    }

    // --- Strings.
    pub fn string(&mut self, s: &str) -> Str {
        self.heap.text_str(s.into())
    }
    pub fn string_from_units(&mut self, u: &[u16]) -> Str {
        self.heap.text_str(Text::from_units(u))
    }
    /// How long a string may be. The bytes of one in UTF-16 are half of the limit of memory at most.
    #[inline]
    pub(crate) fn max_string(&self) -> usize {
        MAX_STRING.min(self.memory_limit / 4)
    }
    #[inline]
    pub(crate) fn concat(&mut self, a: Str, b: Str) -> JsResult<Str> {
        if self.heap.strs[a].len as usize + self.heap.strs[b].len as usize > self.max_string() {
            return Err(self.range_error("Invalid string length"));
        }
        Ok(self.heap.concat(a, b))
    }
    pub(crate) fn text_value(&mut self, t: Text) -> Value {
        self.heap.text_str(t).into()
    }
    pub(crate) fn str_value(&mut self, s: &str) -> Value {
        self.string(s).into()
    }
    pub fn text(&mut self, s: Str) -> Text {
        self.heap.text(s).clone()
    }
    /// The interned string, which works as a key.
    pub fn intern(&mut self, s: &str) -> Str {
        self.heap.intern(s)
    }
    pub(crate) fn unit_str(&mut self, c: u16) -> Str {
        if c < 256 {
            Heap::char_str(c as u8)
        } else {
            self.heap.alloc_text(Text::U([c].as_slice().into()))
        }
    }
    pub fn key(&mut self, s: &str) -> PropKey {
        let s = self.heap.intern(s);
        self.key_of_str(s)
    }
    pub fn key_of_str(&mut self, s: Str) -> PropKey {
        if self.heap.strs[s].len <= 10 {
            let t = self.heap.text(s);
            if let Some(i) = array_index(t) {
                return PropKey::Index(i);
            }
        }
        PropKey::Str(self.heap.atomize(s))
    }
    /// The key as a string or symbol value.
    pub fn key_value(&mut self, k: PropKey) -> Value {
        match k {
            PropKey::Str(s) => s.into(),
            PropKey::Sym(s) => s.into(),
            PropKey::Index(i) => self.string(&i.to_string()).into(),
        }
    }
    pub(crate) fn key_text(&mut self, k: PropKey) -> String {
        match k {
            PropKey::Str(s) => self.text(s).to_string(),
            PropKey::Index(i) => i.to_string(),
            PropKey::Sym(s) => {
                let d = self.heap.syms[s].desc;
                let private = self.heap.syms[s].kind == SymKind::Private;
                let d = d.map(|d| self.text(d).to_string()).unwrap_or_default();
                if private { d } else { format!("Symbol({d})") }
            }
        }
    }
    pub fn new_symbol(&mut self, description: Option<&str>) -> Symbol {
        let desc = description.map(|d| self.string(d));
        self.heap.syms.alloc(SymCell {
            desc,
            kind: SymKind::Normal,
        })
    }
    pub(crate) fn is_private(&self, s: Symbol) -> bool {
        self.heap.syms[s].kind == SymKind::Private
    }
    pub(crate) fn big(&self, b: BigIntId) -> Rc<crate::bigint::BigInt> {
        self.heap.bigs[b].clone().unwrap_or_default()
    }
    pub(crate) fn new_big(&mut self, b: crate::bigint::BigInt) -> Value {
        self.heap.bytes += b.bytes();
        self.heap.bigs.alloc(Some(Rc::new(b))).into()
    }

    // --- Objects.
    pub(crate) fn alloc_obj(&mut self, shape: ShapeId, kind: Kind, flags: u16) -> Object {
        self.heap.bytes += std::mem::size_of::<ObjCell>() + kind.heap_size();
        self.heap.objs.alloc(ObjCell {
            shape,
            flags: flags | EXTENSIBLE,
            slots: Slots::new(),
            elems: Elems::Dense(Items::new()),
            kind,
        })
    }
    pub(crate) fn new_kind(&mut self, proto: Option<Object>, kind: Kind, flags: u16) -> Object {
        let shape = self.heap.root_shape(proto);
        let o = self.alloc_obj(shape, kind, flags);
        self.root(o);
        o
    }
    pub(crate) fn new_intr(&mut self, proto: Intr, kind: Kind) -> Object {
        let p = self.intr(proto);
        self.new_kind(Some(p), kind, 0)
    }
    pub fn new_object(&mut self) -> Object {
        let shape = self.r().shapes[0];
        let o = self.alloc_obj(shape, Kind::Ordinary, 0);
        self.root(o);
        o
    }
    pub fn new_object_with_proto(&mut self, proto: Option<Object>) -> Object {
        self.new_kind(proto, Kind::Ordinary, 0)
    }
    pub fn new_array(&mut self, items: Vec<Value>) -> Object {
        let shape = self.r().shapes[1];
        self.heap.bytes += items.len() * 8;
        let o = self.alloc_obj(shape, Kind::Array(items.len() as u32), 0);
        self.om(o).elems = Elems::Dense(items.into());
        self.root(o);
        o
    }
    pub(crate) fn iter_result(&mut self, value: Value, done: bool) -> Value {
        let shape = self.r().shapes[4];
        let o = self.alloc_obj(shape, Kind::Ordinary, 0);
        self.om(o).slots = [value, Value::bool(done)][..].into();
        self.root(o);
        o.into()
    }
    pub(crate) fn native_raw(
        &mut self,
        name: Value,
        len: u32,
        n: Native,
        proto: Object,
        flags: u16,
    ) -> Object {
        let mut shape = self.heap.root_shape(Some(proto));
        shape = self.heap.extend_shape(shape, PropKey::Str(atom::length), C);
        shape = self.heap.extend_shape(shape, PropKey::Str(atom::name), C);
        let o = self.alloc_obj(shape, Kind::Native(Box::new(n)), CALLABLE | flags);
        self.om(o).slots = [Value::from(len), name][..].into();
        self.root(o);
        o
    }
    pub fn new_function(&mut self, name: &str, len: u32, f: NativeFn) -> Object {
        self.new_function_with(name, len, f, vec![])
    }
    /// A function that keeps some values, which `capture` reads. The collector knows them.
    pub fn new_function_with(
        &mut self,
        name: &str,
        len: u32,
        f: NativeFn,
        captures: Vec<Value>,
    ) -> Object {
        let name = self.heap.intern(name).into();
        let proto = self.intr(Intr::FunctionProto);
        self.native_raw(
            name,
            len,
            Native {
                f,
                quick: Quick::No,
                rust: None,
                captures,
                realm: self.realm,
            },
            proto,
            0,
        )
    }
    /// A function that keeps state of Rust. The collector cannot see inside `f`: what it keeps of the engine
    /// must be a `Global`, and a cycle through one is never freed. Prefer `new_function_with`.
    pub fn new_closure(
        &mut self,
        name: &str,
        len: u32,
        f: impl Fn(&mut Cx, &Args) -> JsResult + 'static,
    ) -> Object {
        fn run(cx: &mut Cx, args: &Args) -> JsResult {
            match cx.kind(args.callee) {
                Kind::Native(n) => match n.rust.clone() {
                    Some(f) => f(cx, args),
                    None => Ok(Value::UNDEFINED),
                },
                _ => Ok(Value::UNDEFINED),
            }
        }
        let name = self.heap.intern(name).into();
        let proto = self.intr(Intr::FunctionProto);
        let n = Native {
            f: run,
            quick: Quick::No,
            rust: Some(Rc::new(f)),
            captures: vec![],
            realm: self.realm,
        };
        self.native_raw(name, len, n, proto, 0)
    }
    pub fn capture(&self, args: &Args, i: usize) -> Value {
        match self.kind(args.callee) {
            Kind::Native(n) => n.captures.get(i).copied().unwrap_or_default(),
            _ => Value::UNDEFINED,
        }
    }
    pub(crate) fn set_capture(&mut self, args: &Args, i: usize, v: Value) {
        if let Kind::Native(n) = &mut self.om(args.callee).kind
            && let Some(c) = n.captures.get_mut(i)
        {
            *c = v;
        }
    }

    // --- Errors.
    pub(crate) fn capture_trace(&self) -> Trace {
        let n = self.frames.len();
        let f = |i: usize| {
            let f = &self.frames[i];
            (f.code.clone(), if i + 1 == n { self.pc } else { f.pc })
        };
        Trace((0..n).rev().take(40).map(f).collect())
    }
    pub(crate) fn new_error(&mut self, proto: Intr, message: &str) -> Object {
        let trace = self.capture_trace();
        let o = self.new_intr(proto, Kind::Error(Box::new(trace)));
        let m = self.str_value(message);
        self.add_prop(o, PropKey::Str(atom::message), m, WC);
        o
    }
    pub(crate) fn error(&mut self, proto: Intr, message: &str) -> Error {
        Error::Throw(self.new_error(proto, message).into())
    }
    pub fn type_error(&mut self, message: impl AsRef<str>) -> Error {
        self.error(Intr::TypeErrorProto, message.as_ref())
    }
    pub fn range_error(&mut self, message: impl AsRef<str>) -> Error {
        self.error(Intr::RangeErrorProto, message.as_ref())
    }
    pub fn syntax_error(&mut self, message: impl AsRef<str>) -> Error {
        self.error(Intr::SyntaxErrorProto, message.as_ref())
    }
    pub fn reference_error(&mut self, message: impl AsRef<str>) -> Error {
        self.error(Intr::ReferenceErrorProto, message.as_ref())
    }

    // --- Limits.
    /// Fails when the native stack is almost over. Whatever recurses has to ask.
    #[inline]
    pub fn check_stack(&mut self) -> JsResult<()> {
        if self.stack_ok() {
            Ok(())
        } else {
            Err(self.range_error("Maximum call stack size exceeded"))
        }
    }
    #[inline]
    pub(crate) fn stack_ok(&self) -> bool {
        self.stack_base.abs_diff(stack_here()) < self.stack_limit
    }
    /// Whether the script has to stop: for native loops that may take long.
    #[inline]
    pub fn poll(&mut self) -> JsResult<()> {
        self.heap.fuel = self.heap.fuel.saturating_sub(1);
        if self.heap.fuel == 0 {
            return self.poll_slow();
        }
        Ok(())
    }
    #[cold]
    fn poll_slow(&mut self) -> JsResult<()> {
        self.heap.fuel = 1024;
        if self.stop.load(Ordering::Relaxed) || self.deadline.is_some_and(|d| Instant::now() >= d) {
            if let Error::Throw(e) = self.type_error("") {
                self.stopped_at = self.exception_info(e).stack;
            }
            return Err(Error::Fatal(Fatal::Interrupted));
        }
        // A native function that creates without end: the collector cannot run inside it.
        if self.heap.bytes > self.memory_limit + (self.memory_limit >> 3) {
            return Err(self.range_error("Out of memory"));
        }
        Ok(())
    }
    /// Notes that a native function is going to go through all of `v`, perhaps: time is looked at sooner.
    #[inline]
    pub(crate) fn work(&mut self, v: Value) {
        let n = if let Some(s) = v.as_string() {
            self.heap.strs[s].len as usize
        } else if let Some(o) = v.as_object() {
            let c = &self.heap.objs[o];
            let inside = match &c.kind {
                Kind::Typed(_) => 1 << 16,
                Kind::Map(m) | Kind::Set(m) => m.entries.len(),
                _ => 0,
            };
            let elems = match &c.elems {
                Elems::Dense(d) => d.len(),
                Elems::Sparse(m) => m.len(),
            };
            inside + c.slots.len() + elems
        } else if let Some(b) = v.as_bigint() {
            self.heap.bigs[b]
                .as_ref()
                .map_or(0, |b| b.bits().saturating_mul(8))
        } else {
            return;
        };
        self.heap.work(n);
    }
    /// Asks for room for a big block before creating it.
    pub(crate) fn reserve(&mut self, bytes: usize) -> JsResult<()> {
        if self.heap.bytes.saturating_add(bytes) > self.memory_limit {
            return Err(self.range_error("Out of memory: allocation is too large"));
        }
        Ok(())
    }
    /// Where the collector may run. Only the interpreter calls it.
    #[inline(always)]
    pub(crate) fn safe_point(&mut self) -> JsResult<()> {
        self.poll()?;
        if self.heap.bytes > self.heap.threshold {
            self.collect_or_fail()?;
        }
        Ok(())
    }
    #[cold]
    fn collect_or_fail(&mut self) -> JsResult<()> {
        self.collect();
        if self.heap.bytes > self.memory_limit {
            // The script may let go of something; if it insists, it is over.
            if self.heap.bytes > self.memory_limit + (self.memory_limit >> 2) {
                return Err(Error::Fatal(Fatal::OutOfMemory));
            }
            return Err(self.range_error("Out of memory"));
        }
        self.heap.threshold = self.heap.threshold.min(self.memory_limit);
        Ok(())
    }

    /// What has been run for the first time leaves the functions that it has not called in little space.
    pub(crate) fn pack_programs(&mut self) {
        for a in std::mem::take(&mut self.fresh) {
            if let Some(a) = a.upgrade() {
                let before = a.size();
                a.pack();
                self.heap.bytes = self
                    .heap
                    .bytes
                    .saturating_sub(before - a.size().min(before));
            }
        }
    }

    // --- Collector.
    pub(crate) fn collect(&mut self) {
        let began = Instant::now();
        self.gc_epoch += 1;
        let mut t = Tracer::default();
        self.heap.begin_mark();
        let top = self
            .frames
            .last()
            .map_or(0, |f| f.base as usize + f.code.regs as usize);
        t.values(&self.stack[..top.min(self.stack.len())]);
        self.frames.iter().for_each(|f| f.trace(&mut t));
        t.values(&self.tmp);
        t.values(&self.kept);
        t.values(&self.roots.borrow().slots);
        for (s, v) in &self.heap.registry {
            t.value((*s).into());
            t.value((*v).into());
        }
        if let Some((v, tr)) = &self.thrown {
            t.value(*v);
            tr.0.iter().for_each(|f| t.code(&f.0));
        }
        if let Some(s) = &self.syntax_at {
            t.value(s.0);
        }
        for c in &self.classes {
            c.trace(&mut t);
        }
        for j in &self.jobs {
            match j {
                Job::Reaction {
                    reaction, value, ..
                } => {
                    reaction.trace(&mut t);
                    t.value(*value);
                }
                Job::Thenable {
                    promise,
                    thenable,
                    then,
                } => {
                    t.object(*promise);
                    t.values(&[*thenable, *then]);
                }
                Job::Call(f, args) => {
                    t.value(*f);
                    t.values(args);
                }
                Job::Finalize(o) => t.object(*o),
                Job::Native(_) => {}
            }
        }
        for m in &self.modules {
            m.trace(&mut t);
        }
        let mut realms = vec![false; self.realms.len()];
        for (i, r) in self.realms.iter().enumerate() {
            if r.alive {
                t.realms.push(i as u32);
            }
        }
        let (mut weak, mut seen) = (vec![], 0);
        let mut codes = vec![];
        loop {
            self.heap.drain(&mut t, &mut weak);
            if let Some(c) = t.codes.pop() {
                if c.trace(self.gc_epoch, &mut t) {
                    codes.push(c);
                }
                continue;
            }
            if let Some(f) = t.infos.pop() {
                f.trace(self.gc_epoch, &mut t);
                continue;
            }
            if let Some(i) = t.realms.pop() {
                if !std::mem::replace(&mut realms[i as usize], true) {
                    let r = &self.realms[i as usize];
                    t.object(r.global);
                    t.object(r.global_this);
                    r.intr.iter().for_each(|o| t.object(*o));
                    r.lex.keys().for_each(|s| t.value((*s).into()));
                    r.lex_vals.iter().for_each(|v| t.value(v.0));
                    r.classes.iter().flatten().for_each(|c| {
                        t.object(c.0);
                        t.object(c.1);
                    });
                }
                continue;
            }
            // Everything strong is marked. A live key of a weak map keeps its value.
            let Some(&o) = weak.get(seen) else { break };
            seen += 1;
            if let Kind::WeakMap(m) = self.kind(o) {
                for (&k, &v) in m.iter().filter(|(_, v)| v.is_cell()) {
                    if self.heap.is_marked(k) {
                        t.value(v);
                    } else {
                        t.waiting.entry(k).or_default().push(v);
                    }
                }
            }
        }
        self.sweep_weak(&weak);
        for v in &mut self.roots.borrow_mut().weak {
            if !self.heap.is_marked(*v) {
                *v = Value::UNDEFINED;
            }
        }
        // Realm shapes are found by index and must survive an empty realm.
        for (i, r) in self.realms.iter().enumerate() {
            if realms[i] {
                for s in r.shapes {
                    self.heap.shapes.mark(s);
                    let table = self.heap.shapes[s].table;
                    self.heap.tables.mark(table);
                }
            }
        }
        self.heap.sweep(t.programs);
        for c in codes {
            c.forget_dead(&self.heap);
        }
        for (i, r) in self.realms.iter_mut().enumerate() {
            if !realms[i] {
                r.intr = vec![];
                r.lex_vals = vec![];
                r.lex.clear();
                r.classes = vec![];
                r.last_match = None;
            }
        }
        self.tmp.shrink_to(1 << 12);
        self.heap.longest_pause = self.heap.longest_pause.max(began.elapsed());
    }
    fn sweep_weak(&mut self, weak: &[Object]) {
        let mut moved: FxMap<Object, Vec<u32>> = FxMap::default();
        for &o in weak {
            if let Kind::Map(m) | Kind::Set(m) = &mut self.om(o).kind {
                let to = m.compact();
                if !to.is_empty() {
                    moved.insert(o, to);
                }
            }
        }
        for &o in weak {
            let mut kind = std::mem::replace(&mut self.om(o).kind, Kind::Vacant);
            match &mut kind {
                Kind::WeakMap(m) | Kind::WeakSet(m) => m.retain(|k, _| self.heap.is_marked(*k)),
                Kind::WeakRef(v) if !self.heap.is_marked(*v) => *v = Value::UNDEFINED,
                Kind::Finalizer(f) => {
                    let heap = &self.heap;
                    let dead = &mut f.dead;
                    let had = dead.len();
                    f.entries.retain_mut(|e| {
                        if !heap.is_marked(e.2) {
                            e.2 = Value::UNDEFINED;
                        }
                        let alive = heap.is_marked(e.0);
                        if !alive {
                            dead.push(e.1);
                        }
                        alive
                    });
                    if had == 0 && !dead.is_empty() {
                        self.jobs.push_back(Job::Finalize(o));
                    }
                }
                Kind::Iter(i) if matches!(i.kind, IterKind::Map | IterKind::Set) => {
                    if let Some(to) = i.target.as_object().and_then(|m| moved.get(&m))
                        && let Some(&to) = to.get(i.at)
                    {
                        i.at = to as usize;
                    }
                }
                _ => {}
            }
            self.om(o).kind = kind;
        }
    }
}

impl MapData {
    /// Closes the holes. Returns the new position of each entry and of the end, or nothing if it was not worth it.
    pub(crate) fn compact(&mut self) -> Vec<u32> {
        if self.entries.len() < 16 || self.live() * 2 > self.entries.len() {
            return vec![];
        }
        self.first = 0;
        let mut to = Vec::with_capacity(self.entries.len() + 1);
        let mut n = 0;
        for e in &self.entries {
            to.push(n);
            n += !e.0.is_hole() as u32;
        }
        to.push(n);
        self.entries.retain(|e| !e.0.is_hole());
        self.entries.shrink_to_fit();
        self.index.values_mut().for_each(|i| *i = to[*i as usize]);
        to
    }
}

/// The integer that `t` spells as `ToString` would, if it can be an array index.
pub(crate) fn array_index(t: &Text) -> Option<u32> {
    let Text::L(s) = t else { return None };
    if s.is_empty() || s.len() > 10 || s[0] == b'0' && s.len() > 1 {
        return None;
    }
    let mut n = 0u64;
    for &c in s.iter() {
        if !c.is_ascii_digit() {
            return None;
        }
        n = n * 10 + (c - b'0') as u64;
    }
    (n < u32::MAX as u64).then_some(n as u32)
}
