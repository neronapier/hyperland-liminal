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
    PluralRulesProto, ListFormatProto, DisplayNamesProto, RelativeTimeFormatProto, LocaleProto, SegmenterProto, SegmentsProto,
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
    pub(crate) cycle: crate::gc::Cycle,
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
        self.stop_if_told()?;
        // A native function that creates without end: the collector cannot run inside it.
        if self.heap.bytes > self.memory_limit + (self.memory_limit >> 3) {
            return Err(self.range_error("Out of memory"));
        }
        Ok(())
    }
    pub(crate) fn stop_if_told(&mut self) -> JsResult<()> {
        if self.stop.load(Ordering::Relaxed) || self.deadline.is_some_and(|d| Instant::now() >= d) {
            if let Error::Throw(e) = self.type_error("") {
                self.stopped_at = self.exception_info(e).stack;
            }
            return Err(Error::Fatal(Fatal::Interrupted));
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
