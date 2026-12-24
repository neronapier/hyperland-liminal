//! The virtual machine. Calls between functions of scripts do not use the native stack.
use crate::analyze::VarKind;
use crate::ast::FuncKind;
use crate::atoms::{atom, sym};
use crate::bytecode::*;
use crate::convert::{Hint, f64_to_i32};
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::object::{ABSENT, Loc, Memo};
use crate::small::Slots;
use crate::value::*;
use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

/// A call in progress.
pub struct Frame {
    pub code: Rc<Code>,
    /// The instruction that called, or that suspended the function.
    pub pc: u32,
    pub base: u32,
    pub env: Option<EnvId>,
    pub callee: Option<Object>,
    pub new_target: Value,
    /// Where the caller wants the result.
    pub to: R,
    /// Called from Rust: `run` gives the result back.
    pub entry: bool,
    pub realm: RealmId,
    /// The generator or async function that this is the body of.
    pub coroutine: Option<Object>,
    /// All the arguments, if the function looks at them as a list.
    pub args: Option<Box<Vec<Value>>>,
}
impl Frame {
    fn args(&self) -> &[Value] {
        self.args.as_ref().map_or(&[], |a| a)
    }
    pub fn trace(&self, t: &mut Tracer) {
        t.code(&self.code);
        t.value(Value::env(self.env));
        t.value(self.callee.into());
        t.value(self.new_target);
        t.value(self.coroutine.into());
        t.values(self.args());
        t.realms.push(self.realm.0);
    }
}

/// Why `run` has given back the control.
#[derive(Clone, Copy, Debug)]
pub enum Flow {
    Return(Value),
    Await(Value),
    Yield(Value),
    /// What an inner iterator gave, to pass on as it is.
    YieldStar(Value),
}

/// How the loop goes on after `step_slow`.
enum Next {
    On,
    Jump(i32),
    /// The frame is over: a result for the one that called.
    Give(R, Value),
    Flow(Flow),
}

impl Cx {
    // --- Calls from Rust.
    /// Calls a function. The result stays alive as `root` says.
    pub fn call(&mut self, f: Value, this: Value, args: &[Value]) -> JsResult {
        let r = self.call_with(f, this, args, Value::UNDEFINED)?;
        self.root(r);
        Ok(r)
    }
    /// `new f(...args)`.
    pub fn construct(&mut self, f: Value, args: &[Value]) -> JsResult {
        self.construct_as(f, args, f)
    }
    pub(crate) fn construct_as(&mut self, f: Value, args: &[Value], new_target: Value) -> JsResult {
        if !self.is_constructor(f) {
            let d = self.describe(f);
            return Err(self.type_error(format!("{d} is not a constructor")));
        }
        let r = self.call_with(f, Value::UNDEFINED, args, new_target)?;
        self.root(r);
        Ok(r)
    }
    fn stack_top(&self) -> usize {
        self.frames
            .last()
            .map_or(0, |f| f.base as usize + f.code.regs as usize)
    }
    pub(crate) fn call_with(
        &mut self,
        f: Value,
        this: Value,
        args: &[Value],
        new_target: Value,
    ) -> JsResult {
        self.check_stack()?;
        let Some(o) = f.as_object() else {
            let d = self.describe(f);
            return Err(self.type_error(format!("{d} is not a function")));
        };
        match self.kind(o) {
            Kind::Native(n) => {
                let (f, realm) = (n.f, n.realm);
                self.call_native(f, realm, &Args::new(o, this, args, new_target))
            }
            Kind::Closure(_) => {
                let at = self.stack_top();
                self.grow(at + args.len() + 2)?;
                self.stack[at] = this;
                self.stack[at + 1..at + 1 + args.len()].copy_from_slice(args);
                self.call_closure(o, at, args.len(), new_target)
            }
            Kind::Bound(b) => {
                let (target, this) = (b.target, b.this);
                let all = [b.args.as_slice(), args].concat();
                let nt = if new_target == f {
                    target.into()
                } else {
                    new_target
                };
                self.call_with(target.into(), this, &all, nt)
            }
            Kind::Proxy(p) => {
                let inner = p.inner;
                self.call_proxy(o, inner, this, args, new_target)
            }
            Kind::Host(_) if self.has_flag(o, HTMLDDA) => Ok(Value::NULL),
            _ => {
                let d = self.describe(f);
                Err(self.type_error(format!("{d} is not a function")))
            }
        }
    }
    fn call_proxy(
        &mut self,
        o: Object,
        inner: Option<(Object, Object)>,
        this: Value,
        args: &[Value],
        new_target: Value,
    ) -> JsResult {
        let Some((target, handler)) = inner else {
            return Err(self.type_error("Cannot perform 'apply' on a proxy that has been revoked"));
        };
        if !self.has_flag(o, CALLABLE) {
            return Err(self.type_error("proxy is not a function"));
        }
        self.root(target);
        self.root(handler);
        let name = if new_target.is_undefined() {
            atom::apply
        } else {
            atom::construct
        };
        let trap = self.get_method(handler.into(), PropKey::Str(name))?;
        let Some(trap) = trap else {
            return if new_target.is_undefined() {
                self.call(target.into(), this, args)
            } else {
                self.construct_as(target.into(), args, new_target)
            };
        };
        let list = self.new_array(args.to_vec());
        if new_target.is_undefined() {
            return self.call(trap, handler.into(), &[target.into(), this, list.into()]);
        }
        let r = self.call(
            trap,
            handler.into(),
            &[target.into(), list.into(), new_target],
        )?;
        if !r.is_object() {
            return Err(self.type_error("proxy [[Construct]] must return an object"));
        }
        Ok(r)
    }
    pub(crate) fn call_native(&mut self, f: NativeFn, realm: RealmId, args: &Args) -> JsResult {
        let n = self.tmp.len();
        self.tmp.push(args.this);
        self.tmp.push(args.callee.into());
        self.tmp.push(args.new_target);
        self.tmp.extend_from_slice(args.slice());
        let here = std::mem::replace(&mut self.realm, realm);
        self.work(args.this);
        self.work(args.get(0));
        let r = f(self, args);
        self.realm = here;
        self.tmp.truncate(n);
        r
    }
    /// `this` and the arguments are already in the stack, from `at`.
    fn call_closure(&mut self, o: Object, at: usize, argc: usize, new_target: Value) -> JsResult {
        let here = self.realm;
        let pc = self.pc;
        let n = self.tmp.len();
        self.tmp.push(o.into());
        self.tmp.push(new_target);
        if let Some(f) = self.frames.last_mut() {
            f.pc = pc;
        }
        let r = self
            .enter_closure(o, at, argc, new_target, 0, true)
            .and_then(|_| {
                let Kind::Closure(c) = self.kind(o) else {
                    return Ok(Value::UNDEFINED);
                };
                if c.func.is_async {
                    return self.start_async();
                }
                match self.run(None)? {
                    Flow::Return(v) => Ok(v),
                    _ => Ok(Value::UNDEFINED),
                }
            });
        self.tmp.truncate(n);
        self.realm = here;
        self.pc = pc;
        r
    }
    #[inline]
    fn grow(&mut self, top: usize) -> JsResult<()> {
        if top <= self.stack.len() {
            return Ok(());
        }
        if top > MAX_STACK {
            return Err(self.range_error("Maximum call stack size exceeded"));
        }
        self.stack.resize(top.next_power_of_two(), Value::UNDEFINED);
        Ok(())
    }
    /// The code of a function, compiled the first time.
    fn code_of(&mut self, f: &Rc<FuncProto>) -> JsResult<Rc<Code>> {
        if let Some(c) = f.code.get() {
            return Ok(c.clone());
        }
        let c =
            crate::compiler::compile(self, f).map_err(|e| self.syntax_throw(&e, &f.ast.source))?;
        self.heap.bytes += c.size();
        Ok(f.code.get_or_init(|| c).clone())
    }
    pub(crate) fn syntax_throw(
        &mut self,
        e: &crate::lexer::SynErr,
        src: &crate::ast::Source,
    ) -> Error {
        let (line, col) = src.position(e.pos);
        let kind = if e.range {
            Intr::RangeErrorProto
        } else {
            Intr::SyntaxErrorProto
        };
        let r = self.new_error(kind, &e.msg);
        self.syntax_at = Some((r.into(), src.name.clone(), line, col));
        Error::Throw(r.into())
    }
    /// Prepares the frame of a call. `at`: where `this` is.
    #[inline]
    fn enter_closure(
        &mut self,
        o: Object,
        at: usize,
        argc: usize,
        new_target: Value,
        to: R,
        entry: bool,
    ) -> JsResult<()> {
        let Kind::Closure(c) = &self.heap.objs[o].kind else {
            return Ok(());
        };
        let (env, realm) = (c.env, c.realm);
        let code = match c.func.code.get() {
            Some(c) => c.clone(),
            None => {
                let f = c.func.clone();
                self.root(o);
                self.code_of(&f)?
            }
        };
        self.grow(at + code.regs as usize + argc + 8)?;
        if self.frames.len() >= MAX_FRAMES {
            return Err(self.range_error("Maximum call stack size exceeded"));
        }
        let args = if code.keeps_args {
            Some(Box::new(self.stack[at + 1..at + 1 + argc].to_vec()))
        } else {
            None
        };
        let vars = code.vars as usize;
        let given = argc.min(code.params as usize);
        if given + 1 < vars {
            self.stack[at + 1 + given..at + vars].fill(Value::UNDEFINED);
        }
        if code.is_class && new_target.is_undefined() {
            let n = self.function_name(o);
            return Err(self.type_error(format!(
                "Class constructor {n} cannot be invoked without 'new'"
            )));
        }
        if !new_target.is_undefined() && !code.derived {
            self.stack[at] = Value::HOLE;
        }
        self.frames.push(Frame {
            code,
            pc: u32::MAX,
            base: at as u32,
            env,
            callee: Some(o),
            new_target,
            to,
            entry,
            realm,
            coroutine: None,
            args,
        });
        self.realm = realm;
        if self.stack[at].is_hole() {
            // `new` on a base constructor creates the object now.
            let n = self.frames.len();
            match self.create_this(o, new_target) {
                Ok(v) => {
                    self.stack[at] = v;
                    // The initializers have left here the place of the caller.
                    self.frames[n - 1].pc = u32::MAX;
                }
                Err(e) => {
                    self.frames.truncate(n - 1);
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    /// A call to `f.call(…)` or `f.apply(…)`, with `call` at `at`: puts `f`, its `this` and its arguments in their
    /// places, if `f` is an ordinary function, and says how many there are.
    fn forward(&mut self, at: usize, n: usize) -> JsResult<Option<(Object, usize)>> {
        let Some(f) = self.stack[at + 1].as_object() else {
            return Ok(None);
        };
        if !matches!(self.kind(f), Kind::Closure(c) if !c.func.is_async) {
            return Ok(None);
        }
        let apply = self.stack[at]
            .as_object()
            .is_some_and(|c| self.has_flag(c, APPLY));
        let this = if n > 0 {
            self.stack[at + 2]
        } else {
            Value::UNDEFINED
        };
        if !apply {
            if n > 1 {
                self.stack.copy_within(at + 3..at + 2 + n, at + 2);
            }
            (self.stack[at], self.stack[at + 1]) = (f.into(), this);
            return Ok(Some((f, n.saturating_sub(1))));
        }
        let list = if n > 1 {
            self.stack[at + 3]
        } else {
            Value::UNDEFINED
        };
        if list.is_nullish() {
            (self.stack[at], self.stack[at + 1]) = (f.into(), this);
            return Ok(Some((f, 0)));
        }
        let Some(o) = list.as_object() else {
            return Ok(None);
        };
        let len = match self.kind(o) {
            Kind::Array(n) => *n as usize,
            Kind::Arguments(None) => match self.find(o, PropKey::Str(atom::length)) {
                Some((l, a)) if a & ACC == 0 => self.load(o, l).as_int().unwrap_or(-1) as usize,
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        if !matches!(&self.o(o).elems, Elems::Dense(d) if d.len() == len && !d.contains(&Value::HOLE))
        {
            return Ok(None);
        }
        self.grow(at + len + 8)?;
        if let Elems::Dense(d) = &self.heap.objs[o].elems {
            self.stack[at + 2..at + 2 + len].copy_from_slice(d);
        }
        (self.stack[at], self.stack[at + 1]) = (f.into(), this);
        Ok(Some((f, len)))
    }
    fn create_this(&mut self, f: Object, new_target: Value) -> JsResult {
        let nt = new_target.as_object().unwrap_or(f);
        let proto = self.proto_from(nt, Intr::ObjectProto)?;
        let now = self.heap.collections;
        let born = self.frames.last().and_then(|f| f.code.born.get());
        let shape = match born {
            Some((p, s, at)) if p == proto && at == now => s,
            _ => {
                let s = self.heap.root_shape(Some(proto));
                if let Some(f) = self.frames.last() {
                    f.code.born.set(Some((proto, s, now)));
                }
                s
            }
        };
        let o = self.alloc_obj(shape, Kind::Ordinary, 0);
        let room = self.frames.last().map_or(0, |f| f.code.made.get()) as usize;
        if room > 0 {
            self.om(o).slots.make_room(room);
            self.heap.bytes += self.o(o).slots.outside() * 8;
        }
        self.root(o);
        if self.has_fields(f) {
            self.init_fields(o, f)?;
        }
        Ok(o.into())
    }
    fn has_fields(&self, f: Object) -> bool {
        matches!(self.kind(f), Kind::Closure(c) if c.fields.is_some())
    }
    /// The usual case of some native functions, with the arguments still in the stack.
    #[inline]
    fn quick(&mut self, q: Quick, at: usize, n: usize) -> Option<Value> {
        let this = self.stack[at + 1];
        let a = if n > 0 {
            self.stack[at + 2]
        } else {
            Value::UNDEFINED
        };
        match q {
            Quick::CharCodeAt | Quick::CharAt => {
                let s = this.as_string()?;
                let i = a.as_int()? as u32;
                let c = &self.heap.strs[s];
                if i >= c.len {
                    return None;
                }
                let StrData::Flat(t) = &c.data else {
                    return None;
                };
                let u = t.at(i as usize);
                if q == Quick::CharCodeAt {
                    return Some(Value::int(u as i32));
                }
                Some(Heap::char_str(u8::try_from(u).ok()?).into())
            }
            Quick::FromCharCode => {
                let u = u8::try_from(a.as_int()?).ok()?;
                (n == 1).then(|| Heap::char_str(u).into())
            }
            Quick::Push => {
                let o = this.as_object().filter(|_| n == 1)?;
                let c = &self.heap.objs[o];
                let Kind::Array(len) = c.kind else {
                    return None;
                };
                if c.flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) != EXTENSIBLE
                    || !matches!(&c.elems, Elems::Dense(d) if d.len() == len as usize)
                    || len >= 1 << 31
                    || !self.plain_protos(o)
                {
                    return None;
                }
                self.push_raw(o, a);
                Some(Value::from(len + 1))
            }
            Quick::Floor => match a.as_int() {
                Some(_) => Some(a),
                None => a.as_number().map(|f| Value::number(f.floor())),
            },
            Quick::Abs => match a.as_int() {
                Some(i) => i.checked_abs().map(Value::int),
                None => a.as_number().map(|f| Value::number(f.abs())),
            },
            Quick::Max | Quick::Min => {
                let (x, y) = (a.as_int()?, self.stack[at + 3].as_int()?);
                (n == 2).then(|| Value::int(if q == Quick::Max { x.max(y) } else { x.min(y) }))
            }
            Quick::IsArray => {
                let o = a.as_object()?;
                match self.kind(o) {
                    Kind::Proxy(_) => None,
                    k => Some(Value::bool(matches!(k, Kind::Array(_)))),
                }
            }
            Quick::HasOwn => {
                let (o, s) = (this.as_object()?, a.as_string()?);
                let k = self.heap.strs[s]
                    .atom
                    .filter(|_| !self.has_flag(o, EXOTIC))?;
                match self.key_of_str(k) {
                    PropKey::Str(k) => Some(Value::bool(self.find(o, PropKey::Str(k)).is_some())),
                    _ => None,
                }
            }
            Quick::No => None,
        }
    }
    /// The prototype for an object made by the constructor `nt`, or the default of its realm.
    pub(crate) fn proto_from(&mut self, nt: Object, default: Intr) -> JsResult<Object> {
        if let Some((l @ Loc::Slot(_), _)) = self.find(nt, PropKey::Str(atom::prototype)) {
            let v = self.load(nt, l);
            if let Some(p) = v.as_object() {
                return Ok(p);
            }
        }
        let p = self.get(nt, PropKey::Str(atom::prototype))?;
        if let Some(p) = p.as_object() {
            return Ok(p);
        }
        let r = self.realm_of(nt)?;
        Ok(self.realms[r.0 as usize].intr[default as usize])
    }
    pub(crate) fn realm_of(&mut self, f: Object) -> JsResult<RealmId> {
        let mut o = f;
        loop {
            match self.kind(o) {
                Kind::Closure(c) => return Ok(c.realm),
                Kind::Native(n) => return Ok(n.realm),
                Kind::Bound(b) => o = b.target,
                Kind::Proxy(p) => match p.inner {
                    Some((t, _)) => o = t,
                    None => {
                        return Err(self
                            .type_error("Cannot perform 'get' on a proxy that has been revoked"));
                    }
                },
                _ => return Ok(self.realm),
            }
        }
    }
    pub(crate) fn make_closure(
        &mut self,
        func: Rc<FuncProto>,
        env: Option<EnvId>,
        home: Option<Object>,
    ) -> Object {
        let f = func.func();
        let (kind, is_async, generator, len) = (f.kind, f.is_async, f.generator, f.length);
        let name = func.name.unwrap_or(atom::empty);
        let plain = kind == FuncKind::Normal && !is_async;
        let shape = if plain && !generator {
            self.r().shapes[2]
        } else if !is_async && !generator {
            self.r().shapes[3]
        } else {
            let p = self.intr(match (is_async, generator) {
                (true, true) => Intr::AsyncGeneratorFunctionProto,
                (true, false) => Intr::AsyncFunctionProto,
                _ => Intr::GeneratorFunctionProto,
            });
            let mut s = self.heap.root_shape(Some(p));
            s = self.heap.extend_shape(s, PropKey::Str(atom::length), C);
            s = self.heap.extend_shape(s, PropKey::Str(atom::name), C);
            if generator {
                self.heap.extend_shape(s, PropKey::Str(atom::prototype), W)
            } else {
                s
            }
        };
        let flags = CALLABLE | if plain && !generator { CONSTRUCTOR } else { 0 };
        let c = Closure {
            func,
            env,
            home,
            realm: self.realm,
            fields: None,
        };
        let o = self.alloc_obj(shape, Kind::Closure(Box::new(c)), flags);
        self.heap.bytes += 24;
        let mut slots = Slots::new();
        slots.push(Value::int(len as i32));
        slots.push(name.into());
        if plain || generator {
            slots.push(Value::LAZY);
        }
        self.om(o).slots = slots;
        o
    }

    // --- The machine.
    /// Runs the last frame until it returns or stops. `raise`: an exception waiting for it at its `pc`.
    pub(crate) fn run(&mut self, mut raise: Option<Error>) -> JsResult<Flow> {
        let depth = self.frames.len();
        let tmp = self.tmp.len();
        loop {
            let r = match raise.take() {
                Some(e) => Err(e),
                None => self.exec(tmp),
            };
            let e = match r {
                Ok(f) => return Ok(f),
                Err(e) => e,
            };
            if let Error::Throw(v) = e {
                let known = matches!(&self.thrown, Some((t, _)) if *t == v);
                if !known && !matches!(self.kind_of(v), Kind::Error(_)) {
                    self.thrown = Some((v, self.capture_trace()));
                }
            }
            // Look for who handles it, from the innermost call.
            let mut first = true;
            loop {
                let Some(f) = self.frames.last() else {
                    return Err(e);
                };
                let pc = if first { self.pc } else { f.pc };
                first = false;
                let hit = match e {
                    Error::Throw(_) => f.code.handlers.iter().find(|h| h.start <= pc && pc < h.end),
                    Error::Fatal(_) => None,
                };
                if let (Some(h), Error::Throw(v)) = (hit, e) {
                    let at = f.base as usize + h.to as usize;
                    let target = h.target;
                    self.stack[at] = v;
                    if let Some(f) = self.frames.last_mut() {
                        // `exec` starts after it.
                        f.pc = target.wrapping_sub(1);
                        self.realm = f.realm;
                    }
                    break;
                }
                self.frames.pop();
                if self.frames.len() < depth {
                    return Err(e);
                }
            }
        }
    }

    /// The loop of the interpreter, from after the `pc` of the last frame.
    fn exec(&mut self, tmp: usize) -> JsResult<Flow> {
        let mut pc;
        let mut base;
        let mut env;

        macro_rules! r {
            ($x:expr) => {
                self.stack[base + $x as usize]
            };
        }
        macro_rules! jump {
            ($to:expr) => {{
                let to = $to as isize;
                pc = (pc as isize + to) as usize;
                if to < 0 {
                    self.tmp.truncate(tmp);
                    self.safe_point()?;
                }
            }};
        }
        macro_rules! arith {
            ($to:expr, $a:expr, $b:expr, $int:ident, $f:expr, $op:expr) => {{
                let (x, y) = (r!($a), r!($b));
                let v = if let (Some(i), Some(j)) = (x.as_int(), y.as_int()) {
                    match i.$int(j) {
                        Some(k) => Value::int(k),
                        None => Value::double($f(i as f64, j as f64)),
                    }
                } else if let (Some(i), Some(j)) = (x.as_number(), y.as_number()) {
                    Value::double($f(i, j))
                } else {
                    self.arith_slow($op, x, y)?
                };
                r!($to) = v;
            }};
        }
        macro_rules! bits {
            ($to:expr, $a:expr, $b:expr, $f:expr, $op:expr) => {{
                let (x, y) = (r!($a), r!($b));
                r!($to) = if let (Some(i), Some(j)) = (x.as_int(), y.as_int()) {
                    Value::int($f(i, j))
                } else if let (Some(i), Some(j)) = (x.as_number(), y.as_number()) {
                    Value::int($f(f64_to_i32(i), f64_to_i32(j)))
                } else {
                    self.arith_slow($op, x, y)?
                };
            }};
        }
        macro_rules! less {
            ($a:expr, $b:expr, $op:tt, $ord:pat) => {{
                let (x, y) = (r!($a), r!($b));
                if let (Some(i), Some(j)) = (x.as_int(), y.as_int()) {
                    i $op j
                } else if let (Some(i), Some(j)) = (x.as_number(), y.as_number()) {
                    i $op j
                } else {
                    matches!(self.compare(x, y)?, Some($ord))
                }
            }};
        }
        macro_rules! same {
            ($a:expr, $b:expr) => {{
                let (x, y) = (r!($a), r!($b));
                if x.is_int() && y.is_int() {
                    x == y
                } else {
                    self.strict_equals(x, y)
                }
            }};
        }

        'frame: loop {
            let Some(f) = self.frames.last() else {
                return Ok(Flow::Return(Value::UNDEFINED));
            };
            let code = f.code.clone();
            let ops = code.ops.as_slice();
            pc = f.pc.wrapping_add(1) as usize;
            base = f.base as usize;
            env = f.env;
            // The last frame has gone: the one that called goes on, with the result.
            macro_rules! give {
                ($to:expr, $v:expr) => {{
                    let Some(f) = self.frames.last() else {
                        return Ok(Flow::Return($v));
                    };
                    self.realm = f.realm;
                    let at = f.base as usize + $to as usize;
                    self.stack[at] = $v;
                    continue 'frame;
                }};
            }
            loop {
                let op = ops[pc];
                self.pc = pc as u32;
                pc += 1;
                match op {
                    Op::Move { to, from } => r!(to) = r!(from),
                    Op::Const { to, k } => r!(to) = code.consts[k as usize],
                    Op::Int { to, i } => r!(to) = Value::int(i),
                    Op::Undef { to } => r!(to) = Value::UNDEFINED,
                    Op::Hole { to } => r!(to) = Value::HOLE,

                    Op::Add { to, a, b } => {
                        let (x, y) = (r!(a), r!(b));
                        let v = if let (Some(i), Some(j)) = (x.as_int(), y.as_int()) {
                            match i.checked_add(j) {
                                Some(k) => Value::int(k),
                                None => Value::double(i as f64 + j as f64),
                            }
                        } else if let (Some(i), Some(j)) = (x.as_number(), y.as_number()) {
                            Value::double(i + j)
                        } else {
                            self.add(x, y)?
                        };
                        r!(to) = v;
                    }
                    Op::Sub { to, a, b } => {
                        arith!(to, a, b, checked_sub, |x: f64, y: f64| x - y, op)
                    }
                    Op::Mul { to, a, b } => {
                        let (x, y) = (r!(a), r!(b));
                        let v = if let (Some(i), Some(j)) = (x.as_int(), y.as_int()) {
                            match i.checked_mul(j) {
                                Some(k) if k != 0 => Value::int(k),
                                // Zero may be negative.
                                _ => Value::number(i as f64 * j as f64),
                            }
                        } else if let (Some(i), Some(j)) = (x.as_number(), y.as_number()) {
                            Value::double(i * j)
                        } else {
                            self.arith_slow(op, x, y)?
                        };
                        r!(to) = v;
                    }
                    Op::Div { to, a, b } => {
                        let (x, y) = (r!(a), r!(b));
                        r!(to) = match (x.as_number(), y.as_number()) {
                            (Some(i), Some(j)) => Value::number(i / j),
                            _ => self.arith_slow(op, x, y)?,
                        };
                    }
                    Op::Mod { to, a, b } => {
                        let (x, y) = (r!(a), r!(b));
                        r!(to) = match (x.as_int(), y.as_int()) {
                            (Some(i), Some(j)) if i >= 0 && j > 0 => Value::int(i % j),
                            _ => match (x.as_number(), y.as_number()) {
                                (Some(i), Some(j)) => Value::number(i % j),
                                _ => self.arith_slow(op, x, y)?,
                            },
                        };
                    }
                    Op::BitAnd { to, a, b } => bits!(to, a, b, |x: i32, y: i32| x & y, op),
                    Op::BitOr { to, a, b } => bits!(to, a, b, |x: i32, y: i32| x | y, op),
                    Op::BitXor { to, a, b } => bits!(to, a, b, |x: i32, y: i32| x ^ y, op),
                    Op::Shl { to, a, b } => {
                        bits!(to, a, b, |x: i32, y: i32| x.wrapping_shl(y as u32 & 31), op)
                    }
                    Op::Shr { to, a, b } => {
                        bits!(to, a, b, |x: i32, y: i32| x >> (y as u32 & 31), op)
                    }
                    Op::Ushr { to, a, b } => {
                        let (x, y) = (r!(a), r!(b));
                        r!(to) = match (x.as_number(), y.as_number()) {
                            (Some(i), Some(j)) => {
                                let u = (f64_to_i32(i) as u32) >> (f64_to_i32(j) as u32 & 31);
                                Value::from(u)
                            }
                            _ => self.arith_slow(op, x, y)?,
                        };
                    }
                    Op::AddInt { to, a, i } => {
                        let x = r!(a);
                        r!(to) = match x.as_int().and_then(|k| k.checked_add(i as i32)) {
                            Some(k) => Value::int(k),
                            None => match x.as_number() {
                                Some(f) => Value::double(f + i as f64),
                                None => self.add(x, Value::int(i as i32))?,
                            },
                        };
                    }
                    Op::SubInt { to, a, i } => {
                        let x = r!(a);
                        r!(to) = match x.as_int().and_then(|k| k.checked_sub(i as i32)) {
                            Some(k) => Value::int(k),
                            None => match x.as_number() {
                                Some(f) => Value::double(f - i as f64),
                                None => self.arith_slow(
                                    Op::Sub { to, a, b: a },
                                    x,
                                    Value::int(i as i32),
                                )?,
                            },
                        };
                    }
                    Op::AndInt { to, a, i } => {
                        let x = r!(a);
                        r!(to) = match x.as_int() {
                            Some(k) => Value::int(k & i as i32),
                            None => match x.as_number() {
                                Some(f) => Value::int(f64_to_i32(f) & i as i32),
                                None => self.arith_slow(
                                    Op::BitAnd { to, a, b: a },
                                    x,
                                    Value::int(i as i32),
                                )?,
                            },
                        };
                    }
                    Op::Eq { to, a, b } => {
                        let v = self.loosely(r!(a), r!(b))?;
                        r!(to) = Value::bool(v);
                    }
                    Op::Ne { to, a, b } => {
                        let v = self.loosely(r!(a), r!(b))?;
                        r!(to) = Value::bool(!v);
                    }
                    Op::StrictEq { to, a, b } => r!(to) = Value::bool(same!(a, b)),
                    Op::StrictNe { to, a, b } => r!(to) = Value::bool(!same!(a, b)),
                    Op::Lt { to, a, b } => r!(to) = Value::bool(less!(a, b, <, Ordering::Less)),
                    Op::Le { to, a, b } => {
                        r!(to) = Value::bool(less!(a, b, <=, Ordering::Less | Ordering::Equal))
                    }
                    Op::Gt { to, a, b } => r!(to) = Value::bool(less!(a, b, >, Ordering::Greater)),
                    Op::Ge { to, a, b } => {
                        r!(to) = Value::bool(less!(a, b, >=, Ordering::Greater | Ordering::Equal))
                    }
                    Op::Neg { to, a } => {
                        let x = r!(a);
                        r!(to) = match x.as_int() {
                            Some(i) if i != 0 && i != i32::MIN => Value::int(-i),
                            _ => {
                                let n = self.to_numeric(x)?;
                                match n.as_bigint() {
                                    Some(b) => {
                                        let b = self.big(b).neg();
                                        self.new_big(b)
                                    }
                                    None => Value::number(-n.as_number().unwrap_or(f64::NAN)),
                                }
                            }
                        };
                    }
                    Op::Not { to, a } => r!(to) = Value::bool(!self.truthy(r!(a))),
                    Op::Inc { to, a } => {
                        let x = r!(a);
                        r!(to) = match x.as_int().and_then(|i| i.checked_add(1)) {
                            Some(i) => Value::int(i),
                            None => self.step(x, 1.0)?,
                        };
                    }
                    Op::Dec { to, a } => {
                        let x = r!(a);
                        r!(to) = match x.as_int().and_then(|i| i.checked_sub(1)) {
                            Some(i) => Value::int(i),
                            None => self.step(x, -1.0)?,
                        };
                    }

                    Op::Jump { to } => jump!(to),
                    Op::JumpTrue { a, to } => {
                        if self.truthy(r!(a)) {
                            jump!(to);
                        }
                    }
                    Op::JumpFalse { a, to } => {
                        let x = r!(a);
                        if x == Value::FALSE || !self.truthy(x) {
                            jump!(to);
                        }
                    }
                    Op::JumpNullish { a, to } => {
                        if r!(a).is_nullish() {
                            jump!(to);
                        }
                    }
                    Op::JumpNotNullish { a, to } => {
                        if !r!(a).is_nullish() {
                            jump!(to);
                        }
                    }
                    Op::JumpUndef { a, to } => {
                        if r!(a).is_undefined() {
                            jump!(to);
                        }
                    }
                    Op::JumpNotUndef { a, to } => {
                        if !r!(a).is_undefined() {
                            jump!(to);
                        }
                    }
                    Op::JumpLt { a, b, to } => {
                        if less!(a, b, <, Ordering::Less) {
                            jump!(to);
                        }
                    }
                    Op::JumpLe { a, b, to } => {
                        if less!(a, b, <=, Ordering::Less | Ordering::Equal) {
                            jump!(to);
                        }
                    }
                    Op::JumpGt { a, b, to } => {
                        if less!(a, b, >, Ordering::Greater) {
                            jump!(to);
                        }
                    }
                    Op::JumpGe { a, b, to } => {
                        if less!(a, b, >=, Ordering::Greater | Ordering::Equal) {
                            jump!(to);
                        }
                    }
                    Op::JumpNotLt { a, b, to } => {
                        if !less!(a, b, <, Ordering::Less) {
                            jump!(to);
                        }
                    }
                    Op::JumpNotLe { a, b, to } => {
                        if !less!(a, b, <=, Ordering::Less | Ordering::Equal) {
                            jump!(to);
                        }
                    }
                    Op::JumpNotGt { a, b, to } => {
                        if !less!(a, b, >, Ordering::Greater) {
                            jump!(to);
                        }
                    }
                    Op::JumpNotGe { a, b, to } => {
                        if !less!(a, b, >=, Ordering::Greater | Ordering::Equal) {
                            jump!(to);
                        }
                    }
                    Op::JumpSame { a, b, to } => {
                        if same!(a, b) {
                            jump!(to);
                        }
                    }
                    Op::JumpNotSame { a, b, to } => {
                        if !same!(a, b) {
                            jump!(to);
                        }
                    }
                    Op::JumpIs { a, k, to } => {
                        let x = r!(a);
                        let k = code.consts[k as usize];
                        if x == k || (x.is_string() || x.is_double()) && self.strict_equals(x, k) {
                            jump!(to);
                        }
                    }
                    Op::JumpIsNot { a, k, to } => {
                        let x = r!(a);
                        let k = code.consts[k as usize];
                        if x != k && !((x.is_string() || x.is_double()) && self.strict_equals(x, k))
                        {
                            jump!(to);
                        }
                    }
                    Op::JumpNull { a, to } => {
                        let x = r!(a);
                        if x.is_nullish()
                            || x.as_object().is_some_and(|o| self.has_flag(o, HTMLDDA))
                        {
                            jump!(to);
                        }
                    }
                    Op::JumpNotNull { a, to } => {
                        let x = r!(a);
                        if !(x.is_nullish()
                            || x.as_object().is_some_and(|o| self.has_flag(o, HTMLDDA)))
                        {
                            jump!(to);
                        }
                    }
                    Op::Switch { a, table } => {
                        let mut x = r!(a);
                        if let Some(s) = x.as_string() {
                            x = self.heap.atomize(s).into();
                        } else if x.is_double() {
                            x = Value::number(x.as_number().unwrap_or(f64::NAN) + 0.0);
                        }
                        if let Some(&to) = code.tables[table as usize].get(&x) {
                            pc = to as usize;
                        }
                    }
                    Op::JumpIf { a, i, to } => {
                        if r!(a) == Value::int(i as i32) {
                            jump!(to);
                        }
                    }

                    Op::Get { to, obj, ic } => {
                        let x = r!(obj);
                        let ic = &code.ics[ic as usize];
                        r!(to) = match self.get_cached(x, ic) {
                            Some(v) => v,
                            None => self.get_ic(x, ic)?,
                        };
                    }
                    Op::GetLen { to, obj, ic } => {
                        let x = r!(obj);
                        let v = if let Some(o) = x.as_object()
                            && let Kind::Array(n) = self.heap.objs[o].kind
                        {
                            Value::from(n)
                        } else if let Some(s) = x.as_string() {
                            Value::int(self.heap.strs[s].len as i32)
                        } else {
                            let ic = &code.ics[ic as usize];
                            match self.get_cached(x, ic) {
                                Some(v) => v,
                                None => self.get_ic(x, ic)?,
                            }
                        };
                        r!(to) = v;
                    }
                    Op::Set { obj, v, ic } => {
                        let (x, v) = (r!(obj), r!(v));
                        let ic = &code.ics[ic as usize];
                        if !self.set_cached(x, v, ic) {
                            self.set_ic(x, v, ic, code.strict)?;
                        }
                    }
                    Op::Init { obj, v, ic } => {
                        let (x, v) = (r!(obj), r!(v));
                        let ic = &code.ics[ic as usize];
                        if !self.set_cached(x, v, ic)
                            && let Some(o) = x.as_object()
                        {
                            self.init_ic(o, v, ic)?;
                        }
                    }
                    Op::GetElem { to, obj, key } => {
                        let (x, k) = (r!(obj), r!(key));
                        if let (Some(o), Some(i)) = (x.as_object(), k.as_int())
                            && let ObjCell {
                                elems: Elems::Dense(d),
                                flags,
                                ..
                            } = &self.heap.objs[o]
                            && flags & EXOTIC == 0
                            && let Some(&v) = d.get(i as u32 as usize)
                            && !v.is_hole()
                        {
                            r!(to) = v;
                        } else {
                            r!(to) = self.get_elem(x, k)?;
                        }
                    }
                    Op::SetElem { obj, key, v } => {
                        let (x, k, v) = (r!(obj), r!(key), r!(v));
                        if let (Some(o), Some(i)) = (x.as_object(), k.as_int())
                            && let ObjCell {
                                elems: Elems::Dense(d),
                                flags,
                                ..
                            } = &mut self.heap.objs[o]
                            && *flags & EXOTIC == 0
                            && let Some(e) = d.get_mut(i as u32 as usize)
                            && !e.is_hole()
                        {
                            *e = v;
                        } else {
                            self.set_elem(x, k, v, code.strict)?;
                        }
                    }
                    Op::GetGlobal { to, ic } => {
                        let c = &code.ics[ic as usize];
                        r!(to) = match self.global_cached(c) {
                            Some(v) => v,
                            None => match self.get_global(c)? {
                                Some(v) => v,
                                None => {
                                    let n = self.key_text(c.get().key);
                                    return Err(self.reference_error(format!("{n} is not defined")));
                                }
                            },
                        };
                    }
                    Op::GetEnvInit { to, up, at } => {
                        let mut e = env;
                        for _ in 0..up {
                            e = e.and_then(|e| self.heap.envs[e].parent);
                        }
                        if let Some(e) = e {
                            let v = self.heap.envs[e].vals[at as usize];
                            r!(to) = v;
                            pc += !v.is_hole() as usize;
                        }
                    }
                    Op::GetEnv { to, up, at } => {
                        let mut e = env;
                        for _ in 0..up {
                            e = e.and_then(|e| self.heap.envs[e].parent);
                        }
                        if let Some(e) = e {
                            r!(to) = self.heap.envs[e].vals[at as usize];
                        }
                    }
                    Op::SetEnv { v, up, at } | Op::InitEnv { v, up, at } => {
                        let v = r!(v);
                        let mut e = env;
                        for _ in 0..up {
                            e = e.and_then(|e| self.heap.envs[e].parent);
                        }
                        if let Some(e) = e {
                            self.heap.envs[e].vals[at as usize] = v;
                        }
                    }
                    Op::CheckInit { a, k } => {
                        if r!(a).is_hole() {
                            return Err(self.not_initialised(code.consts[k as usize]));
                        }
                    }
                    Op::Call { plain, f, n, to } => {
                        let at = base + f as usize;
                        if plain {
                            self.stack[at + 1] = Value::UNDEFINED;
                        }
                        let x = self.stack[at];
                        self.tmp.truncate(tmp);
                        self.safe_point()?;
                        let Some(o) = x.as_object() else {
                            return Err(self.not_callable(x));
                        };
                        match &self.heap.objs[o].kind {
                            Kind::Closure(c) if !c.func.is_async => {
                                let top = self.frames.len() - 1;
                                self.frames[top].pc = self.pc;
                                let (first, argc) = (at + 1, n as usize);
                                if let Some(code) = c.func.code.get()
                                    && code.easy
                                    && first + code.regs as usize + argc + 8 <= self.stack.len()
                                    && top + 1 < MAX_FRAMES
                                {
                                    let vars = code.vars as usize;
                                    let given = argc.min(code.params as usize);
                                    if given + 1 < vars {
                                        self.stack[first + 1 + given..first + vars]
                                            .fill(Value::UNDEFINED);
                                    }
                                    self.realm = c.realm;
                                    // `extend` writes it in its place; `push` makes it apart and copies it.
                                    let frame = Frame {
                                        code: code.clone(),
                                        pc: u32::MAX,
                                        base: first as u32,
                                        env: c.env,
                                        callee: Some(o),
                                        new_target: Value::UNDEFINED,
                                        to,
                                        entry: false,
                                        realm: c.realm,
                                        coroutine: None,
                                        args: None,
                                    };
                                    self.frames.extend(std::iter::once(frame));
                                    continue 'frame;
                                }
                                self.enter_closure(
                                    o,
                                    at + 1,
                                    n as usize,
                                    Value::UNDEFINED,
                                    to,
                                    false,
                                )?;
                                continue 'frame;
                            }
                            Kind::Native(nf) => {
                                let (nf, realm, q) = (nf.f, nf.realm, nf.quick);
                                if q != Quick::No
                                    && let Some(v) = self.quick(q, at, n as usize)
                                {
                                    r!(to) = v;
                                    continue;
                                }
                                if self.heap.objs[o].flags & FORWARD != 0
                                    && let Some((o, argc)) = self.forward(at, n as usize)?
                                {
                                    let top = self.frames.len() - 1;
                                    self.frames[top].pc = self.pc;
                                    self.enter_closure(
                                        o,
                                        at + 1,
                                        argc,
                                        Value::UNDEFINED,
                                        to,
                                        false,
                                    )?;
                                    continue 'frame;
                                }
                                let args = Args::new(
                                    o,
                                    self.stack[at + 1],
                                    &self.stack[at + 2..at + 2 + n as usize],
                                    Value::UNDEFINED,
                                );
                                let top = self.frames.len() - 1;
                                self.frames[top].pc = self.pc;
                                r!(to) = self.call_native(nf, realm, &args)?;
                            }
                            _ => {
                                if !self.has_flag(o, CALLABLE) {
                                    return Err(self.not_callable(x));
                                }
                                let args = self.stack[at + 2..at + 2 + n as usize].to_vec();
                                let this = self.stack[at + 1];
                                let top = self.frames.len() - 1;
                                self.frames[top].pc = self.pc;
                                r!(to) = self.call_with(x, this, &args, Value::UNDEFINED)?;
                            }
                        }
                    }
                    Op::New { f, n, to } => {
                        let at = base + f as usize;
                        let x = self.stack[at];
                        self.tmp.truncate(tmp);
                        self.safe_point()?;
                        let Some(o) = x.as_object().filter(|&o| self.has_flag(o, CONSTRUCTOR))
                        else {
                            return Err(self.not_constructor(x));
                        };
                        let top = self.frames.len() - 1;
                        self.frames[top].pc = self.pc;
                        if let Kind::Closure(_) = &self.heap.objs[o].kind {
                            self.stack[at + 1] = Value::UNDEFINED;
                            self.enter_closure(o, at + 1, n as usize, x, to, false)?;
                            continue 'frame;
                        } else {
                            let args = self.stack[at + 2..at + 2 + n as usize].to_vec();
                            r!(to) = self.call_with(x, Value::UNDEFINED, &args, x)?;
                        }
                    }
                    Op::Return { a } => {
                        let mut v = r!(a);
                        let Some(f) = self.frames.last() else {
                            return Ok(Flow::Return(v));
                        };
                        let (entry, to, new) = (f.entry, f.to, !f.new_target.is_undefined());
                        self.frames.truncate(self.frames.len() - 1);
                        if new && !v.is_object() && !code.derived {
                            v = self.stack[base];
                            if let Some(o) = v.as_object() {
                                code.made.set(self.heap.objs[o].slots.len().min(64) as u16);
                            }
                        }
                        if entry {
                            return Ok(Flow::Return(v));
                        }
                        give!(to, v);
                    }
                    _ => match self.step_slow(op, &code, base, tmp)? {
                        Next::On => env = self.frames.last().and_then(|f| f.env),
                        Next::Jump(to) => jump!(to),
                        Next::Flow(f) => return Ok(f),
                        Next::Give(to, v) => give!(to, v),
                    },
                }
            }
        }
    }

    /// The instructions that are seldom run, or that do so much that one more call is nothing. They are apart so
    /// that the loop keeps its variables in registers.
    #[inline(never)]
    fn step_slow(&mut self, op: Op, code: &Rc<Code>, base: usize, tmp: usize) -> JsResult<Next> {
        macro_rules! r {
            ($x:expr) => {
                self.stack[base + $x as usize]
            };
        }
        macro_rules! jump {
            ($to:expr) => {
                return Ok(Next::Jump($to as i32))
            };
        }
        macro_rules! give {
            ($to:expr, $v:expr) => {
                return Ok(Next::Give($to, $v))
            };
        }
        match op {
            Op::Exp { to, a, b } => {
                let (x, y) = (r!(a), r!(b));
                r!(to) = self.arith_slow(op, x, y)?;
            }
            Op::In { to, a, b } => {
                let Some(o) = r!(b).as_object() else {
                    let (k, d) = (self.describe(r!(a)), self.describe(r!(b)));
                    return Err(self.type_error(format!(
                        "Cannot use 'in' operator to search for '{k}' in {d}"
                    )));
                };
                let k = self.to_key(r!(a))?;
                r!(to) = Value::bool(self.has_property(o, k)?);
            }
            Op::InstanceOf { to, a, b } => {
                let v = self.instance_of(r!(a), r!(b))?;
                r!(to) = Value::bool(v);
            }
            Op::ToNumeric { to, a } => {
                let x = r!(a);
                r!(to) = if x.is_number() {
                    x
                } else {
                    self.to_numeric(x)?
                };
            }
            Op::ToNumber { to, a } => {
                let x = r!(a);
                r!(to) = if x.is_number() {
                    x
                } else {
                    Value::number(self.to_number(x)?)
                };
            }
            Op::ToStr { to, a } => {
                let x = r!(a);
                r!(to) = if x.is_string() {
                    x
                } else {
                    self.to_string(x)?.into()
                };
            }
            Op::ToKey { to, a } => {
                let x = r!(a);
                if !(x.is_string() || x.is_int() || x.as_symbol().is_some()) {
                    let k = self.to_key(x)?;
                    r!(to) = self.key_value(k);
                } else if to != a {
                    r!(to) = x;
                }
            }
            Op::ToKeyOf { key, obj } => {
                let x = r!(key);
                if !(x.is_string() || x.is_int() || x.as_symbol().is_some()) {
                    let o = r!(obj);
                    if o.is_nullish() {
                        let d = self.describe(o);
                        return Err(self.type_error(format!("Cannot read properties of {d}")));
                    }
                    let k = self.to_key(x)?;
                    r!(key) = self.key_value(k);
                }
            }
            Op::BitNot { to, a } => {
                let x = r!(a);
                r!(to) = match x.as_int() {
                    Some(i) => Value::int(!i),
                    None => {
                        let n = self.to_numeric(x)?;
                        match n.as_bigint() {
                            Some(b) => {
                                let one = crate::bigint::BigInt::from_u64(1);
                                let b = self.big(b).neg().sub(&one);
                                self.new_big(b)
                            }
                            None => Value::int(!f64_to_i32(n.as_number().unwrap_or(0.0))),
                        }
                    }
                };
            }
            Op::Typeof { to, a } => r!(to) = self.type_of(r!(a)).into(),
            Op::InitElem { obj, key, v } => {
                let k = self.to_key(r!(key))?;
                if let Some(o) = r!(obj).as_object() {
                    self.create_data_or_throw(o, k, r!(v))?;
                }
            }
            Op::InitMethod { obj, key, v } => {
                let k = self.to_key(r!(key))?;
                if let Some(o) = r!(obj).as_object() {
                    self.define_or_throw(o, k, PropDesc::attrs(r!(v), WC))?;
                }
            }
            Op::InitAccessor { obj, key, f, flags } => {
                let k = self.to_key(r!(key))?;
                let f = Some(r!(f));
                let mut d = PropDesc {
                    enumerable: Some(flags & 2 != 0),
                    configurable: Some(true),
                    ..Default::default()
                };
                if flags & 1 == 0 {
                    d.get = f
                } else {
                    d.set = f
                }
                if let Some(o) = r!(obj).as_object() {
                    self.define_or_throw(o, k, d)?;
                }
            }
            Op::InitProto { obj, v } => {
                let v = r!(v);
                if let Some(o) = r!(obj).as_object()
                    && (v.is_object() || v.is_null())
                {
                    self.set_prototype_of(o, v.as_object())?;
                }
            }
            Op::SetName { f, key, prefix } => self.set_function_name(r!(f), r!(key), prefix)?,
            Op::SetHome { f, home } => {
                let h = r!(home).as_object();
                if let Some(f) = r!(f).as_object()
                    && let Kind::Closure(c) = &mut self.om(f).kind
                {
                    c.home = h;
                }
            }
            Op::Delete { to, obj, key } => {
                let o = self.to_object(r!(obj))?;
                let k = self.to_key(r!(key))?;
                let ok = self.delete_property(o, k)?;
                if !ok && code.strict {
                    let k = self.key_text(k);
                    let d = self.describe(o.into());
                    return Err(self.type_error(format!("Cannot delete property '{k}' of {d}")));
                }
                r!(to) = Value::bool(ok);
            }
            Op::GetSuper { to, obj, key } => {
                let this = r!(obj + 1);
                let k = self.to_key(r!(key))?;
                let Some(o) = r!(obj).as_object() else {
                    let k = self.key_text(k);
                    return Err(
                        self.type_error(format!("Cannot read properties of null (reading '{k}')"))
                    );
                };
                r!(to) = self.get_from(o, k, this)?;
            }
            Op::SetSuper { obj, key, v } => {
                let this = r!(obj + 1);
                let k = self.to_key(r!(key))?;
                let Some(o) = r!(obj).as_object() else {
                    return Err(self.type_error("Cannot set properties of null"));
                };
                if !self.set_from(o, k, r!(v), this)? && code.strict {
                    let k = self.key_text(k);
                    return Err(self.type_error(format!(
                        "Cannot assign to read only property '{k}' of object"
                    )));
                }
            }
            Op::SuperBase { to, home } => {
                let p = match r!(home).as_object() {
                    Some(h) => self.get_prototype_of(h)?,
                    None => None,
                };
                r!(to) = p.map_or(Value::NULL, Into::into);
            }
            Op::GetPrivate { to, obj, name } => r!(to) = self.get_private(r!(obj), r!(name))?,
            Op::SetPrivate { obj, name, v } => self.set_private(r!(obj), r!(name), r!(v))?,
            Op::InitPrivate { obj, name, v, kind } => {
                if let Some(o) = r!(obj).as_object() {
                    self.init_private(o, r!(name), r!(v), kind)?;
                }
            }
            Op::HasPrivate { to, obj, name } => {
                let Some(o) = r!(obj).as_object() else {
                    return Err(self.type_error("Cannot use 'in' operator to search for a private field in a value that is not an object"));
                };
                let has = r!(name)
                    .as_symbol()
                    .is_some_and(|s| self.find(o, PropKey::Sym(s)).is_some());
                r!(to) = Value::bool(has);
            }
            Op::NewPrivate { to, k } => {
                let desc = code.consts[k as usize].as_string();
                r!(to) = self
                    .heap
                    .syms
                    .alloc(SymCell {
                        desc,
                        kind: SymKind::Private,
                    })
                    .into();
            }

            Op::TypeofGlobal { to, ic } => {
                let c = &code.ics[ic as usize];
                r!(to) = match self.global_cached(c) {
                    Some(v) => v,
                    None => self.get_global(c)?.unwrap_or_default(),
                };
            }
            Op::SetGlobal { v, ic } => {
                self.set_global(&code.ics[ic as usize], r!(v), code.strict)?
            }
            Op::GlobalThis { to } => r!(to) = self.r().global_this.into(),
            Op::InitLex { v, k } => {
                if let Some(n) = code.consts[k as usize].as_string() {
                    let v = r!(v);
                    let realm = self.r_mut();
                    if let Some(&i) = realm.lex.get(&n) {
                        realm.lex_vals[i as usize].0 = v;
                    }
                }
            }
            Op::DeleteName { to, k } => {
                let n = code.consts[k as usize].as_string().unwrap_or(atom::empty);
                r!(to) = Value::bool(self.delete_name(n)?);
            }
            Op::ConstAssign => {
                return Err(self.type_error("Assignment to constant variable."));
            }
            Op::GetImport { to, i } => r!(to) = self.get_import(code.module, i)?,
            Op::PushEnv { info } => {
                let info = code.infos[info as usize].clone();
                let mut vals = Slots::new();
                vals.make_room(info.names.len());
                info.names.iter().for_each(|n| vals.push(first_value(n.1)));
                self.heap.bytes += 72 + vals.outside() * 8;
                let f = self.frames.len() - 1;
                let parent = self.frames[f].env;
                let e = self.heap.envs.alloc(Env {
                    parent,
                    vals,
                    info: Some(info),
                    obj: None,
                    live: true,
                });
                self.frames[f].env = Some(e);
            }
            Op::PopEnv => {
                let f = self.frames.len() - 1;
                self.frames[f].env = self.frames[f].env.and_then(|e| self.heap.envs[e].parent);
            }
            Op::CopyEnv => {
                let f = self.frames.len() - 1;
                if let Some(e) = self.frames[f].env {
                    let e = &self.heap.envs[e];
                    let copy = Env {
                        parent: e.parent,
                        vals: e.vals.clone(),
                        info: e.info.clone(),
                        obj: e.obj,
                        live: true,
                    };
                    self.heap.bytes += 72 + copy.vals.outside() * 8;
                    self.frames[f].env = Some(self.heap.envs.alloc(copy));
                }
            }
            Op::PushWith { obj } => {
                let o = self.to_object(r!(obj))?;
                let f = self.frames.len() - 1;
                let parent = self.frames[f].env;
                let e = Env {
                    parent,
                    vals: Slots::new(),
                    info: None,
                    obj: Some(o),
                    live: true,
                };
                self.frames[f].env = Some(self.heap.envs.alloc(e));
            }
            Op::SaveEnv { to } => r!(to) = Value::env(self.frames.last().and_then(|f| f.env)),
            Op::LoadEnv { from } => {
                let e = r!(from).as_env();
                if let Some(f) = self.frames.last_mut() {
                    f.env = e;
                }
            }
            Op::Resolve { to, k } => {
                let n = code.consts[k as usize].as_string().unwrap_or(atom::empty);
                r!(to) = self.resolve_name(n)?;
            }
            Op::GetName { to, base: b, k } => {
                let n = code.consts[k.0 as usize].as_string().unwrap_or(atom::empty);
                r!(to) = match self.get_resolved(r!(b), n, code.strict)? {
                    Some(v) => v,
                    None => {
                        let n = self.text(n);
                        return Err(self.reference_error(format!("{n} is not defined")));
                    }
                };
            }
            Op::TypeofName { to, k } => {
                let n = code.consts[k as usize].as_string().unwrap_or(atom::empty);
                let b = self.resolve_name(n)?;
                r!(to) = self.get_resolved(b, n, false)?.unwrap_or_default();
            }
            Op::PutName { base: b, v, k } => {
                let n = code.consts[k.0 as usize].as_string().unwrap_or(atom::empty);
                self.put_resolved(r!(b), n, r!(v), code.strict)?;
            }
            Op::CallName { to, k } => {
                let n = code.consts[k as usize].as_string().unwrap_or(atom::empty);
                let b = self.resolve_name(n)?;
                r!(to + 1) = b;
                let Some(v) = self.get_resolved(b, n, code.strict)? else {
                    let n = self.text(n);
                    return Err(self.reference_error(format!("{n} is not defined")));
                };
                r!(to) = v;
                // Only a `with` lends its object as `this`.
                r!(to + 1) = match b.as_object() {
                    Some(o) if o != self.r().global && self.is_with(o) => b,
                    _ => Value::UNDEFINED,
                };
            }

            Op::NewObject { to, room } => {
                let shape = self.r().shapes[0];
                let o = self.alloc_obj(shape, Kind::Ordinary, 0);
                if room > 0 {
                    self.om(o).slots.make_room(room as usize);
                    self.heap.bytes += self.o(o).slots.outside() * 8;
                }
                r!(to) = o.into();
            }
            Op::NewArray { to, cap } => {
                let shape = self.r().shapes[1];
                let o = self.alloc_obj(shape, Kind::Array(0), 0);
                if cap > 0 {
                    let cap = cap.min(1 << 16) as usize;
                    self.heap.bytes += cap * 8;
                    self.om(o).elems = Elems::Dense(Vec::with_capacity(cap).into());
                }
                r!(to) = o.into();
            }
            Op::Push { arr, v } => {
                let v = r!(v);
                if let Some(o) = r!(arr).as_object() {
                    self.push_raw(o, v);
                }
            }
            Op::PushHole { arr } => {
                if let Some(o) = r!(arr).as_object() {
                    self.push_raw(o, Value::HOLE);
                }
            }
            Op::PushAll { arr, v } => {
                if let Some(o) = r!(arr).as_object() {
                    self.spread_into(o, r!(v))?;
                }
            }
            Op::CopyProps { to, from, not } => {
                let not = if not == 0 { None } else { r!(not).as_object() };
                if let Some(o) = r!(to).as_object() {
                    self.copy_props(o, r!(from), not)?;
                }
            }
            Op::Regex { to, k } => {
                let (s, f) = (code.consts[k as usize], code.consts[k as usize + 1]);
                r!(to) = self.new_regexp(s, f)?.into();
            }
            Op::Template { to, k } => r!(to) = self.template_object(code, k as usize).into(),
            Op::Closure { to, f } => {
                let func = code.funcs[f as usize].clone();
                let env = self.frames.last().and_then(|f| f.env);
                r!(to) = self.make_closure(func, env, None).into();
            }
            Op::Class { to, f } => {
                let (c, p) = self.make_class(code.funcs[f as usize].clone(), r!(to))?;
                r!(to) = c.into();
                r!(to + 1) = p.into();
            }
            Op::SetFields { class, f } => {
                let list = r!(f).as_object();
                if let Some(c) = r!(class).as_object()
                    && let Kind::Closure(c) = &mut self.om(c).kind
                {
                    c.fields = list;
                }
            }
            Op::InitFields { obj, f } => {
                if let (Some(o), Some(f)) = (r!(obj).as_object(), r!(f).as_object())
                    && self.has_fields(f)
                {
                    self.init_fields(o, f)?;
                }
            }

            Op::CallArray { f, to } => {
                self.tmp.truncate(tmp);
                self.safe_point()?;
                let x = r!(f);
                if !self.is_callable(x) {
                    return Err(self.not_callable(x));
                }
                let args = self.list_from(r!(f + 2))?;
                let top = self.frames.len() - 1;
                self.frames[top].pc = self.pc;
                r!(to) = self.call_with(x, r!(f + 1), &args, Value::UNDEFINED)?;
            }
            Op::NewSpread { f, to } => {
                self.tmp.truncate(tmp);
                self.safe_point()?;
                let x = r!(f);
                if !self.is_constructor(x) {
                    return Err(self.not_constructor(x));
                }
                let args = self.list_from(r!(f + 2))?;
                let top = self.frames.len() - 1;
                self.frames[top].pc = self.pc;
                r!(to) = self.call_with(x, Value::UNDEFINED, &args, x)?;
            }
            Op::SuperCtor { to, a } => {
                let p = match r!(a).as_object() {
                    Some(f) => self.get_prototype_of(f)?,
                    None => None,
                };
                r!(to) = p.map_or(Value::NULL, Into::into);
            }
            Op::SuperCall { f, to } => {
                let x = r!(f);
                if !self.is_constructor(x) {
                    let d = self.describe(x);
                    return Err(self.type_error(format!(
                        "Super constructor {d} of anonymous class is not a constructor"
                    )));
                }
                let args = self.list_from(r!(f + 2))?;
                let top = self.frames.len() - 1;
                self.frames[top].pc = self.pc;
                r!(to) = self.call_with(x, Value::UNDEFINED, &args, r!(f + 1))?;
            }
            Op::BindThis { this } => {
                if !r!(this).is_hole() {
                    return Err(self.reference_error("Super constructor may only be called once"));
                }
            }
            Op::Eval { f, n, to } => {
                let x = r!(f);
                let at = base + f as usize;
                let args = self.stack[at + 2..at + 2 + n as usize].to_vec();
                let top = self.frames.len() - 1;
                self.frames[top].pc = self.pc;
                r!(to) = self.call_eval(x, r!(f + 1), &args, code.strict)?;
            }
            Op::EvalArray { f, to } => {
                let args = self.list_from(r!(f + 2))?;
                let top = self.frames.len() - 1;
                self.frames[top].pc = self.pc;
                r!(to) = self.call_eval(r!(f), r!(f + 1), &args, code.strict)?;
            }
            Op::ThisSloppy => {
                let t = r!(0);
                if t.is_nullish() {
                    r!(0) = self.r().global_this.into();
                } else if !t.is_object() {
                    r!(0) = self.to_object(t)?.into();
                }
            }
            Op::Callee { to } => r!(to) = self.frames.last().and_then(|f| f.callee).into(),
            Op::NewTarget { to } => {
                r!(to) = self
                    .frames
                    .last()
                    .map_or(Value::UNDEFINED, |f| f.new_target)
            }
            Op::Home { to } => {
                let c = self.frames.last().and_then(|f| f.callee);
                r!(to) = match c.map(|c| self.kind(c)) {
                    Some(Kind::Closure(c)) => c.home.into(),
                    _ => Value::UNDEFINED,
                };
            }
            Op::Arguments { to, mapped } => r!(to) = self.make_arguments(code, mapped).into(),
            Op::Rest { to, from } => {
                let args = self
                    .frames
                    .last()
                    .map(|f| f.args().get(from as usize..).unwrap_or_default().to_vec());
                let shape = self.r().shapes[1];
                let args = args.unwrap_or_default();
                let o = self.alloc_obj(shape, Kind::Array(args.len() as u32), 0);
                self.heap.bytes += args.len() * 8;
                self.om(o).elems = Elems::Dense(args.into());
                r!(to) = o.into();
            }
            Op::CtorReturn { a, this } => {
                let v = r!(a);
                if !v.is_object()
                    && (!v.is_undefined() || r!(this).is_hole())
                    && let Some(n) = self.frames.len().checked_sub(2)
                {
                    // The one that asked for the object gets the error.
                    self.realm = self.frames[n].realm;
                }
                if v.is_object() {
                } else if !v.is_undefined() {
                    return Err(
                        self.type_error("Derived constructors may only return object or undefined")
                    );
                } else {
                    let t = r!(this);
                    if t.is_hole() {
                        return Err(self.not_initialised(atom::p_this.into()));
                    }
                    r!(a) = t;
                }
                let v = r!(a);
                let Some(f) = self.frames.pop() else {
                    return Ok(Next::Flow(Flow::Return(v)));
                };
                if f.entry {
                    return Ok(Next::Flow(Flow::Return(v)));
                }
                give!(f.to, v);
            }
            Op::Throw { a } => {
                let v = r!(a);
                return Err(Error::Throw(v));
            }
            Op::ThrowError { type_ } => {
                return Err(match type_ {
                    1 => self.reference_error("Invalid left-hand side in assignment"),
                    2 => self.reference_error("Unsupported reference to 'super'"),
                    _ => self.type_error("The iterator does not provide a 'throw' method"),
                });
            }
            Op::CheckIterResult { a } => {
                let v = r!(a);
                if !v.is_object() {
                    let d = self.describe(v);
                    return Err(self.type_error(format!("Iterator result {d} is not an object")));
                }
            }
            Op::CheckDestruct { a } => {
                let v = r!(a);
                if v.is_nullish() {
                    let d = self.describe(v);
                    return Err(self.type_error(format!("Cannot destructure '{d}' as it is {d}.")));
                }
            }

            Op::GetIter { to, a, is_async } => {
                let v = r!(a);
                let (it, next) = if is_async {
                    self.get_async_iterator(v)?
                } else {
                    self.get_iterator(v)?
                };
                r!(to) = it;
                r!(to + 1) = next;
            }
            Op::Next { to, it, jump: j } => {
                let i = r!(it);
                if i.is_undefined() {
                    r!(to) = Value::UNDEFINED;
                    jump!(j);
                }
                self.tmp.truncate(tmp);
                match self.iter_next(i, r!(it + 1)) {
                    Ok(Some(v)) => r!(to) = v,
                    Ok(None) => {
                        r!(it) = Value::UNDEFINED;
                        r!(to) = Value::UNDEFINED;
                        jump!(j);
                    }
                    Err(e) => {
                        r!(it) = Value::UNDEFINED;
                        return Err(e);
                    }
                }
            }
            Op::NextRaw { to, it, v } => {
                let x = r!(v);
                r!(to) = self.call(
                    r!(it + 1),
                    r!(it),
                    if x.is_hole() {
                        &[]
                    } else {
                        std::slice::from_ref(&x)
                    },
                )?;
            }
            Op::CloseIter { it, quiet } => {
                let i = std::mem::replace(&mut r!(it), Value::UNDEFINED);
                if !i.is_undefined() {
                    match self.close_iterator(i) {
                        Err(e @ Error::Fatal(_)) => return Err(e),
                        Err(e) if !quiet => return Err(e),
                        _ => {}
                    }
                }
            }
            Op::IterMethod { to, it, k } => {
                let n = code.consts[k.0 as usize].as_string().unwrap_or(atom::empty);
                r!(to) = self
                    .get_method(r!(it), PropKey::Str(n))?
                    .unwrap_or_default();
            }
            Op::ForIn { to, a } => r!(to) = self.for_in_start(r!(a))?,
            Op::ForInNext { to, it, jump: j } => match self.for_in_next(r!(it))? {
                Some(v) => r!(to) = v,
                None => jump!(j),
            },

            Op::Yield { a, .. } => {
                let v = r!(a);
                self.suspend();
                return Ok(Next::Flow(Flow::Yield(v)));
            }
            Op::YieldStar { a, .. } => {
                let v = r!(a);
                self.suspend();
                return Ok(Next::Flow(Flow::YieldStar(v)));
            }
            Op::Await { a, .. } => {
                let v = r!(a);
                self.suspend();
                return Ok(Next::Flow(Flow::Await(v)));
            }
            Op::Start => {
                // The call gives the generator back; its body waits for the first `next`.
                let g = self.new_generator()?;
                let Some(f) = self.frames.last_mut() else {
                    return Ok(Next::Flow(Flow::Return(g)));
                };
                f.coroutine = g.as_object();
                let (entry, to) = (f.entry, f.to);
                f.entry = true;
                self.suspend();
                if entry {
                    return Ok(Next::Flow(Flow::Return(g)));
                }
                give!(to, g);
            }
            Op::ImportCall { to, a, opts } => r!(to) = self.import_call(code, r!(a), r!(opts))?,
            Op::ImportMeta { to } => r!(to) = self.import_meta(code.module)?,
            Op::Using { list, v, is_async } => {
                let d = self.add_resource(r!(list), r!(v), is_async)?;
                r!(list) = d;
            }
            Op::DisposeNext { list, to, jump: j } => match self.dispose_next(r!(list))? {
                Some(v) => r!(to) = v,
                None => jump!(j),
            },
            Op::DisposeError { kind, v, err } => {
                let e = r!(err);
                r!(v) = if r!(kind) == Value::int(-1) {
                    self.suppressed_error(e, r!(v))
                } else {
                    e
                };
                r!(kind) = Value::int(-1);
            }
            // The others are in the loop.
            _ => {}
        }
        Ok(Next::On)
    }

    // --- Pieces of the loop that are not hot.
    /// `==`, with the usual comparisons at hand: against `null` and between integers or objects.
    #[inline(always)]
    fn loosely(&mut self, x: Value, y: Value) -> JsResult<bool> {
        if x.is_int() && y.is_int() || x == y && !x.is_number() {
            return Ok(x == y);
        }
        if y.is_nullish()
            && let Some(o) = x.as_object()
        {
            return Ok(self.has_flag(o, HTMLDDA));
        }
        self.loose_equals(x, y)
    }
    #[inline(always)]
    fn get_cached(&self, x: Value, ic: &Cell<Ic>) -> Option<Value> {
        let i = ic.get();
        let Some(o) = x.as_object() else {
            // `next` says that it was looked for in a string: a method of `String.prototype`.
            return if x.is_string() && i.next.is_some() && i.epoch == self.heap.epoch {
                self.heap.objs[i.holder?]
                    .slots
                    .get(i.slot as usize)
                    .copied()
            } else {
                None
            };
        };
        let c = &self.heap.objs[o];
        if i.shape != Some(c.shape) {
            return None;
        }
        let v = match i.holder {
            None => *c.slots.get(i.slot as usize)?,
            Some(h) if i.epoch == self.heap.epoch => {
                *self.heap.objs[h].slots.get(i.slot as usize)?
            }
            _ => return None,
        };
        (v != Value::LAZY).then_some(v)
    }
    #[inline(always)]
    fn set_cached(&mut self, x: Value, v: Value, ic: &Cell<Ic>) -> bool {
        let Some(o) = x.as_object() else { return false };
        let i = ic.get();
        let c = &mut self.heap.objs[o];
        if i.shape != Some(c.shape) {
            return false;
        }
        match i.next {
            None => match c.slots.get_mut(i.slot as usize) {
                Some(s) => {
                    *s = v;
                    true
                }
                None => false,
            },
            Some(next) => {
                if i.epoch != self.heap.epoch
                    || c.flags & (IS_PROTO | EXTENSIBLE | EXOTIC) != EXTENSIBLE
                {
                    return false;
                }
                c.shape = next;
                self.push_slot(o, v);
                true
            }
        }
    }
    /// Whether the name of a property tells nothing special to the object, even if it is exotic.
    fn cacheable(&self, o: Object) -> bool {
        !self.has_flag(o, EXOTIC) || matches!(self.kind(o), Kind::Typed(_))
    }
    #[inline(never)]
    fn get_ic(&mut self, x: Value, ic: &Cell<Ic>) -> JsResult {
        let mut i = ic.get();
        let key = i.key;
        let o = match x.as_object() {
            Some(o) => o,
            None => match self.primitive_proto(x) {
                Some(p) if !x.is_string() || key != PropKey::Str(atom::length) => p,
                _ => return self.get_v_raw(x, key),
            },
        };
        if !x.is_object()
            && i.shape == Some(self.o(o).shape)
            && i.epoch == self.heap.epoch
            && let Some(h) = i.holder
        {
            let v = self
                .o(h)
                .slots
                .get(i.slot as usize)
                .copied()
                .unwrap_or_default();
            if v.as_pair().is_none() && v != Value::LAZY {
                return Ok(v);
            }
        }
        if x.is_object()
            && !self.has_flag(o, EXOTIC)
            && let Some(v) = self.remembered(o, key)
        {
            // Also here, or the place would come this way every time.
            let m = &self.memo[Memo::at(self.o(o).shape, key)];
            if m.slot != ABSENT {
                ic.set(Ic {
                    key,
                    shape: m.shape,
                    holder: m.holder,
                    next: None,
                    slot: m.slot,
                    epoch: m.epoch,
                });
            }
            return Ok(v);
        }
        let numeric = matches!(self.kind(o), Kind::Typed(_)) && self.typed_key(key).is_some();
        let mut cur = o;
        // `String.prototype` is itself a string, empty: only its `length` and its indices are special.
        let text = x.is_string() && matches!(key, PropKey::Str(k) if k != atom::length);
        while (self.cacheable(cur) || text && cur == o) && !numeric {
            if let Some((l, a)) = self.find(cur, key) {
                let v = self.load(cur, l);
                // What has a getter is never remembered, so that nobody has to ask.
                if let Loc::Slot(slot) = l
                    && a & ACC == 0
                {
                    let shape = self.o(o).shape;
                    self.heap.shapes[shape].cached = true;
                    i.shape = Some(shape);
                    // A primitive always goes through the holder: its own shape says nothing of it.
                    i.holder = (cur != o || !x.is_object()).then_some(cur);
                    i.slot = slot;
                    i.epoch = self.heap.epoch;
                    i.next = x.is_string().then_some(shape);
                    ic.set(i);
                    if x.is_object() && !self.has_flag(o, EXOTIC) {
                        self.remember(o, key, cur, slot);
                    }
                }
                let Some(p) = v.as_pair() else { return Ok(v) };
                let g = self.heap.pairs[p].0;
                return if g.is_undefined() {
                    Ok(g)
                } else {
                    self.call(g, x, &[])
                };
            }
            match self.proto_of(cur) {
                Some(p) => cur = p,
                None => break,
            }
        }
        self.get_from(o, key, x)
    }
    #[inline(never)]
    fn set_ic(&mut self, x: Value, v: Value, ic: &Cell<Ic>, strict: bool) -> JsResult<()> {
        let mut i = ic.get();
        let key = i.key;
        let Some(o) = x.as_object() else {
            return self.set_v(x, key, v, strict);
        };
        if self.cacheable(o) && !matches!(self.kind(o), Kind::Typed(_)) {
            let shape = self.o(o).shape;
            if let Some((Loc::Slot(slot), a)) = self.find(o, key) {
                if a & (W | ACC) == W {
                    self.heap.shapes[shape].cached = true;
                    ic.set(Ic {
                        shape: Some(shape),
                        slot,
                        next: None,
                        holder: None,
                        ..i
                    });
                    self.om(o).slots[slot as usize] = v;
                    return Ok(());
                }
            } else if self.o(o).flags & (EXTENSIBLE | IS_PROTO) == EXTENSIBLE
                && !self.heap.shapes[shape].unique
            {
                // Nobody in the chain may have something to say about the addition.
                let mut p = self.proto_of(o);
                let mut free =
                    key != PropKey::Str(atom::length) || !matches!(self.kind(o), Kind::Array(_));
                while let Some(x) = p {
                    free &= self.cacheable(x)
                        && self.find(x, key).is_none_or(|(_, a)| a & (W | ACC) == W);
                    p = self.proto_of(x);
                }
                if free {
                    self.add_prop(o, key, v, WEC);
                    let next = self.o(o).shape;
                    if !self.heap.shapes[next].unique {
                        self.heap.shapes[shape].cached = true;
                        i.epoch = self.heap.epoch;
                        ic.set(Ic {
                            shape: Some(shape),
                            next: Some(next),
                            holder: None,
                            ..i
                        });
                    }
                    return Ok(());
                }
            }
        }
        self.set_v(x, key, v, strict)
    }
    fn init_ic(&mut self, o: Object, v: Value, ic: &Cell<Ic>) -> JsResult<()> {
        let i = ic.get();
        let shape = self.o(o).shape;
        if self.find(o, i.key).is_none() && !self.heap.shapes[shape].unique {
            self.add_prop(o, i.key, v, WEC);
            let next = self.o(o).shape;
            if !self.heap.shapes[next].unique {
                let epoch = self.heap.epoch;
                ic.set(Ic {
                    shape: Some(shape),
                    next: Some(next),
                    holder: None,
                    epoch,
                    ..i
                });
            }
            return Ok(());
        }
        self.create_data_or_throw(o, i.key, v)
    }
    /// Assigns to a property of any value.
    pub(crate) fn set_v(&mut self, x: Value, key: PropKey, v: Value, strict: bool) -> JsResult<()> {
        let ok = match x.as_object() {
            Some(o) => self.set_from(o, key, v, x)?,
            None => {
                let Some(p) = self.primitive_proto(x) else {
                    let k = self.key_text(key);
                    let d = if x.is_null() { "null" } else { "undefined" };
                    return Err(
                        self.type_error(format!("Cannot set properties of {d} (setting '{k}')"))
                    );
                };
                if let (Some(s), true) = (x.as_string(), strict)
                    && let PropKey::Index(i) = key
                    && i < self.heap.strs[s].len
                {
                    false
                } else {
                    self.set_from(p, key, v, x)?
                }
            }
        };
        if !ok && strict {
            let k = self.key_text(key);
            let d = self.describe(x);
            return Err(self.type_error(format!(
                "Cannot assign to read only property '{k}' of object '{d}'"
            )));
        }
        Ok(())
    }
    #[inline(never)]
    fn get_elem(&mut self, x: Value, k: Value) -> JsResult {
        let i = match k.as_int() {
            Some(i) if i >= 0 => Some(i as u32),
            Some(_) => None,
            None => k
                .as_number()
                .filter(|f| *f as u32 as f64 == *f && *f < 4294967295.0)
                .map(|f| f as u32),
        };
        if let Some(i) = i {
            if let Some(o) = x.as_object() {
                if let Kind::Typed(t) = &self.heap.objs[o].kind {
                    if matches!(t.ty, ElemType::I64 | ElemType::U64) {
                        return Ok(self.typed_get(o, i as usize).unwrap_or_default());
                    }
                    return Ok(self.typed_read(t, i as usize).unwrap_or_default());
                }
                return self.get_from(o, PropKey::Index(i), x);
            }
            return self.get_v_raw(x, PropKey::Index(i));
        }
        if x.is_nullish() {
            let k = self.describe(k);
            let v = if x.is_null() { "null" } else { "undefined" };
            return Err(self.type_error(format!("Cannot read properties of {v} (reading {k})")));
        }
        let k = self.to_key(k)?;
        self.get_v_raw(x, k)
    }
    /// Whether nothing in the prototypes minds a new element.
    pub(crate) fn plain_protos(&self, o: Object) -> bool {
        let mut p = self.proto_of(o);
        while let Some(x) = p {
            let c = self.o(x);
            if c.flags & EXOTIC != 0 || !matches!(&c.elems, Elems::Dense(d) if d.is_empty()) {
                return false;
            }
            p = self.proto_of(x);
        }
        true
    }
    #[inline(never)]
    fn set_elem(&mut self, x: Value, k: Value, v: Value, strict: bool) -> JsResult<()> {
        if let (Some(o), Some(i)) = (x.as_object(), k.as_int())
            && i >= 0
        {
            let c = &self.heap.objs[o];
            match &c.kind {
                Kind::Typed(t) => {
                    let t = **t;
                    if self.typed_mutable(o) {
                        let raw = self.typed_encode(t.ty, v)?;
                        self.typed_write(&t, i as usize, raw);
                    } else if strict {
                        return Err(self.type_error("Cannot modify an immutable buffer"));
                    }
                    return Ok(());
                }
                Kind::Array(n)
                    if *n == i as u32
                        && c.flags & (EXTENSIBLE | LENGTH_RO | EXOTIC) == EXTENSIBLE
                        && matches!(&c.elems, Elems::Dense(d) if d.len() == i as usize)
                        && self.plain_protos(o) =>
                {
                    self.push_raw(o, v);
                    return Ok(());
                }
                _ => {}
            }
        }
        if x.is_nullish() {
            let k = self.describe(k);
            let d = if x.is_null() { "null" } else { "undefined" };
            return Err(self.type_error(format!("Cannot set properties of {d} (setting {k})")));
        }
        let k = self.to_key(k)?;
        self.set_v(x, k, v, strict)
    }
    /// Adds an element at the end of an array that nobody else has seen, or that is known to be plain.
    #[inline]
    pub(crate) fn push_raw(&mut self, o: Object, v: Value) {
        let c = &mut self.heap.objs[o];
        if let (Kind::Array(n), Elems::Dense(d)) = (&mut c.kind, &mut c.elems)
            && d.len() == *n as usize
        {
            let cap = d.capacity();
            d.push(v);
            *n += 1;
            let grown = d.capacity() - cap;
            self.heap.bytes += grown * 8;
            return;
        }
        if let Kind::Array(n) = c.kind {
            if v.is_hole() {
                c.kind = Kind::Array(n + 1);
            } else {
                self.add_prop(o, PropKey::Index(n), v, WEC);
            }
        }
    }
    #[inline(never)]
    fn step(&mut self, x: Value, by: f64) -> JsResult {
        let n = self.to_numeric(x)?;
        Ok(match n.as_bigint() {
            Some(b) => {
                let b = self.big(b).add(&crate::bigint::BigInt::from_i64(by as i64));
                self.new_big(b)
            }
            None => Value::number(n.as_number().unwrap_or(f64::NAN) + by),
        })
    }
    #[inline(never)]
    pub(crate) fn add(&mut self, a: Value, b: Value) -> JsResult {
        let (x, y) = if let (Some(x), Some(y)) = (a.as_string(), b.as_string()) {
            (x, y)
        } else {
            let a = self.to_primitive(a, Hint::Default)?;
            self.root(a);
            let b = self.to_primitive(b, Hint::Default)?;
            if !a.is_string() && !b.is_string() {
                return self.arith_slow(Op::Add { to: 0, a: 0, b: 0 }, a, b);
            }
            (self.to_string(a)?, self.to_string(b)?)
        };
        Ok(self.concat(x, y)?.into())
    }
    #[cold]
    fn arith_slow(&mut self, op: Op, a: Value, b: Value) -> JsResult {
        let a = self.to_numeric(a)?;
        self.root(a);
        let b = self.to_numeric(b)?;
        if let (Some(x), Some(y)) = (a.as_bigint(), b.as_bigint()) {
            let (x, y) = (self.big(x), self.big(y));
            let r = match op {
                Op::Add { .. } => Some(x.add(&y)),
                Op::Sub { .. } => Some(x.sub(&y)),
                Op::Mul { .. } => x.mul(&y),
                Op::Div { .. } | Op::Mod { .. } => match x.divrem(&y) {
                    Some((q, r)) => Some(if let Op::Div { .. } = op { q } else { r }),
                    None => return Err(self.range_error("Division by zero")),
                },
                Op::Exp { .. } => {
                    if y.is_neg() {
                        return Err(self.range_error("Exponent must be non-negative"));
                    }
                    x.pow(&y)
                }
                Op::BitAnd { .. } => Some(x.bitop(&y, |a, b| a & b)),
                Op::BitOr { .. } => Some(x.bitop(&y, |a, b| a | b)),
                Op::BitXor { .. } => Some(x.bitop(&y, |a, b| a ^ b)),
                Op::Shl { .. } => x.shift(&y, true),
                Op::Shr { .. } => x.shift(&y, false),
                _ => {
                    return Err(
                        self.type_error("BigInts have no unsigned right shift, use >> instead")
                    );
                }
            };
            return match r {
                Some(r) => Ok(self.new_big(r)),
                None => Err(self.range_error("Maximum BigInt size exceeded")),
            };
        }
        let (Some(x), Some(y)) = (a.as_number(), b.as_number()) else {
            return Err(
                self.type_error("Cannot mix BigInt and other types, use explicit conversions")
            );
        };
        let (i, j) = (f64_to_i32(x), f64_to_i32(y) as u32 & 31);
        Ok(match op {
            Op::Add { .. } => Value::number(x + y),
            Op::Sub { .. } => Value::number(x - y),
            Op::Mul { .. } => Value::number(x * y),
            Op::Div { .. } => Value::number(x / y),
            Op::Mod { .. } => Value::number(x % y),
            Op::Exp { .. } => Value::number(pow(x, y)),
            Op::BitAnd { .. } => Value::int(i & f64_to_i32(y)),
            Op::BitOr { .. } => Value::int(i | f64_to_i32(y)),
            Op::BitXor { .. } => Value::int(i ^ f64_to_i32(y)),
            Op::Shl { .. } => Value::int(i << j),
            Op::Shr { .. } => Value::int(i >> j),
            _ => Value::from((i as u32) >> j),
        })
    }
    pub(crate) fn instance_of(&mut self, v: Value, c: Value) -> JsResult<bool> {
        if !c.is_object() {
            return Err(self.type_error("Right-hand side of 'instanceof' is not an object"));
        }
        if let Some(f) = self.get_method(c, PropKey::Sym(sym::has_instance))? {
            if f == self.intr(Intr::HasInstance).into() {
                return self.has_instance(c, v);
            }
            let r = self.call(f, c, &[v])?;
            return Ok(self.truthy(r));
        }
        if !self.is_callable(c) {
            return Err(self.type_error("Right-hand side of 'instanceof' is not callable"));
        }
        self.has_instance(c, v)
    }
    pub(crate) fn has_instance(&mut self, c: Value, v: Value) -> JsResult<bool> {
        let Some(f) = c.as_object().filter(|_| self.is_callable(c)) else {
            return Ok(false);
        };
        if let Kind::Bound(b) = self.kind(f) {
            let t = b.target.into();
            self.check_stack()?;
            return self.instance_of(v, t);
        }
        let Some(mut o) = v.as_object() else {
            return Ok(false);
        };
        let Some(p) = self.get(f, PropKey::Str(atom::prototype))?.as_object() else {
            return Err(self.type_error("Function has non-object prototype in instanceof check"));
        };
        while let Some(x) = self.get_prototype_of(o)? {
            if x == p {
                return Ok(true);
            }
            self.poll()?;
            o = x;
        }
        Ok(false)
    }
    /// The word of the source that is being called, for messages.
    fn callee_text(&mut self) -> String {
        let Some(f) = self.frames.last() else {
            return String::new();
        };
        let c = &f.code;
        let i = c.lines.partition_point(|l| l.0 <= self.pc);
        let at = c.lines.get(i.wrapping_sub(1)).map_or(0, |l| l.1) as usize;
        let text = &c.func.ast.source.text;
        let rest = text.get(at..).unwrap_or_default();
        let end = rest
            .iter()
            .position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'.' | b'#')));
        let mut word =
            String::from_utf8_lossy(&rest[..end.unwrap_or(rest.len()).min(60)]).into_owned();
        if at > 0 && text[at - 1] == b'.' {
            let from = text[..at].iter().rposition(|c| {
                !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'.' | b'#'))
            });
            let from = from.map_or(0, |i| i + 1).max(at.saturating_sub(60));
            word = word.split('.').next().unwrap_or_default().to_string();
            word = String::from_utf8_lossy(&text[from..at]).into_owned() + &word;
        }
        word
    }
    #[cold]
    fn not_callable(&mut self, v: Value) -> Error {
        let mut w = self.callee_text();
        if w.is_empty() || w.starts_with('.') {
            w = self.describe(v);
        }
        self.type_error(format!("{w} is not a function"))
    }
    #[cold]
    fn not_constructor(&mut self, v: Value) -> Error {
        let d = self.describe(v);
        self.type_error(format!("{d} is not a constructor"))
    }
    #[cold]
    fn not_initialised(&mut self, name: Value) -> Error {
        if name == atom::p_this.into() {
            return self.reference_error(
                "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
            );
        }
        let n = name
            .as_string()
            .map(|s| self.text(s).to_string())
            .unwrap_or_default();
        self.reference_error(format!("Cannot access '{n}' before initialization"))
    }

    // --- Names.
    #[inline(always)]
    fn global_cached(&self, ic: &Cell<Ic>) -> Option<Value> {
        let i = ic.get();
        if i.epoch != self.heap.epoch {
            return None;
        }
        let r = &self.realms[self.realm.0 as usize];
        let v = if i.next.is_some() {
            r.lex_vals.get(i.slot as usize)?.0
        } else {
            let c = &self.heap.objs[r.global];
            if i.shape != Some(c.shape) {
                return None;
            }
            *c.slots.get(i.slot as usize)?
        };
        (!v.is_hole() && v.as_pair().is_none() && v != Value::LAZY).then_some(v)
    }
    /// Remembers where a global is. For one of `let` or `const`, `next` is a mark.
    #[inline(never)]
    fn get_global(&mut self, ic: &Cell<Ic>) -> JsResult<Option<Value>> {
        let i = ic.get();
        let PropKey::Str(name) = i.key else {
            return Ok(None);
        };
        let epoch = self.heap.epoch;
        if let Some(&at) = self.r().lex.get(&name) {
            let v = self.r().lex_vals[at as usize].0;
            if v.is_hole() {
                return Err(self.not_initialised(name.into()));
            }
            let mark = Some(ShapeId::from_index(1));
            ic.set(Ic {
                slot: at,
                epoch,
                next: mark,
                shape: None,
                holder: None,
                ..i
            });
            return Ok(Some(v));
        }
        let g = self.r().global;
        if !self.has_flag(g, EXOTIC)
            && let Some((Loc::Slot(slot), a)) = self.find(g, i.key)
            && a & ACC == 0
        {
            let shape = self.o(g).shape;
            self.heap.shapes[shape].cached = true;
            ic.set(Ic {
                slot,
                epoch,
                next: None,
                shape: Some(shape),
                holder: None,
                ..i
            });
            return Ok(Some(self.load(g, Loc::Slot(slot))));
        }
        if !self.has_property(g, i.key)? {
            return Ok(None);
        }
        let this = self.r().global_this.into();
        self.get_from(g, i.key, this).map(Some)
    }
    fn set_global(&mut self, ic: &Cell<Ic>, v: Value, strict: bool) -> JsResult<()> {
        let i = ic.get();
        let PropKey::Str(name) = i.key else {
            return Ok(());
        };
        if let Some(&at) = self.r().lex.get(&name) {
            let (old, constant) = self.r().lex_vals[at as usize];
            if old.is_hole() {
                return Err(self.not_initialised(name.into()));
            }
            if constant {
                return Err(self.type_error("Assignment to constant variable."));
            }
            self.r_mut().lex_vals[at as usize].0 = v;
            return Ok(());
        }
        let g = self.r().global;
        let (g, key) = (g, i.key);
        if strict && !self.has_property(g, key)? {
            let n = self.key_text(key);
            return Err(self.reference_error(format!("{n} is not defined")));
        }
        self.set_v(g.into(), key, v, strict)
    }
    fn is_with(&self, o: Object) -> bool {
        let mut e = self.frames.last().and_then(|f| f.env);
        while let Some(x) = e {
            let c = &self.heap.envs[x];
            if c.obj == Some(o) {
                return c.info.is_none();
            }
            e = c.parent;
        }
        false
    }
    /// Who has a name: an environment, an object, null for the `let` and `const` of scripts, or undefined.
    fn resolve_name(&mut self, name: Str) -> JsResult {
        let mut e = self.frames.last().and_then(|f| f.env);
        let key = self.key_of_str(name);
        while let Some(x) = e {
            let c = &self.heap.envs[x];
            e = c.parent;
            if let Some(i) = &c.info
                && i.names.iter().any(|n| n.0 == name)
            {
                return Ok(Value::env(Some(x)));
            }
            let Some(o) = c.obj else { continue };
            let internal = self.heap.text(name).at(0);
            if internal == b'%' as u16 || internal == b'#' as u16 {
                continue;
            }
            if self.heap.envs[x].info.is_some() {
                if self.find(o, key).is_some() {
                    return Ok(o.into());
                }
            } else if self.has_property(o, key)? {
                let u = self.get(o, PropKey::Sym(sym::unscopables))?;
                if let Some(u) = u.as_object() {
                    let v = self.get(u, key)?;
                    if self.truthy(v) {
                        continue;
                    }
                }
                return Ok(o.into());
            }
        }
        if self.r().lex.contains_key(&name) {
            return Ok(Value::NULL);
        }
        let g = self.r().global;
        Ok(if self.has_property(g, key)? {
            g.into()
        } else {
            Value::UNDEFINED
        })
    }
    fn get_resolved(&mut self, base: Value, name: Str, strict: bool) -> JsResult<Option<Value>> {
        if name == atom::p_this && base.is_undefined() {
            return Ok(Some(self.r().global_this.into()));
        }
        let v = if let Some(e) = base.as_env() {
            let c = &self.heap.envs[e];
            let i = c
                .info
                .as_ref()
                .and_then(|i| i.names.iter().rposition(|n| n.0 == name));
            i.map_or(Value::UNDEFINED, |i| c.vals[i])
        } else if base.is_null() {
            let r = self.r();
            r.lex
                .get(&name)
                .map_or(Value::UNDEFINED, |&i| r.lex_vals[i as usize].0)
        } else if let Some(o) = base.as_object() {
            let key = self.key_of_str(name);
            if !self.has_property(o, key)? {
                return Ok((!strict).then_some(Value::UNDEFINED));
            }
            return self.get(o, key).map(Some);
        } else {
            return Ok(None);
        };
        if v.is_hole() {
            return Err(self.not_initialised(name.into()));
        }
        Ok(Some(v))
    }
    fn put_resolved(&mut self, base: Value, name: Str, v: Value, strict: bool) -> JsResult<()> {
        if let Some(e) = base.as_env() {
            let c = &self.heap.envs[e];
            let i = c.info.as_ref().and_then(|i| {
                i.names
                    .iter()
                    .rposition(|n| n.0 == name)
                    .map(|k| (k, i.names[k].1))
            });
            let Some((i, kind)) = i else { return Ok(()) };
            if name == atom::p_this {
                if !c.vals[i].is_hole() {
                    return Err(self.reference_error("Super constructor may only be called once"));
                }
            } else if c.vals[i].is_hole() {
                return Err(self.not_initialised(name.into()));
            }
            match kind {
                VarKind::Const | VarKind::Import(_) => {
                    return Err(self.type_error("Assignment to constant variable."));
                }
                VarKind::FuncName if strict => {
                    return Err(self.type_error("Assignment to constant variable."));
                }
                VarKind::FuncName => {}
                _ => self.heap.envs[e].vals[i] = v,
            }
            return Ok(());
        }
        if base.is_null() {
            let ic = Ic {
                key: PropKey::Str(name),
                shape: None,
                holder: None,
                next: None,
                slot: 0,
                epoch: 0,
            };
            return self.set_global(&Cell::new(ic), v, strict);
        }
        let key = self.key_of_str(name);
        let Some(o) = base.as_object() else {
            if strict {
                let n = self.key_text(key);
                return Err(self.reference_error(format!("{n} is not defined")));
            }
            let g = self.r().global;
            return self.set_v(g.into(), key, v, false);
        };
        if !self.has_property(o, key)? && strict {
            let n = self.key_text(key);
            return Err(self.reference_error(format!("{n} is not defined")));
        }
        self.set_v(base, key, v, strict)
    }
    fn delete_name(&mut self, name: Str) -> JsResult<bool> {
        let base = self.resolve_name(name)?;
        let key = self.key_of_str(name);
        match base.as_object() {
            Some(o) => self.delete_property(o, key),
            None => Ok(base.is_undefined()),
        }
    }

    // --- Functions and classes.
    pub(crate) fn set_function_name(&mut self, f: Value, key: Value, prefix: u8) -> JsResult<()> {
        let Some(o) = f.as_object() else {
            return Ok(());
        };
        let mut n = match key.as_symbol() {
            Some(s) => {
                let d = self.heap.syms[s].desc.map(|d| self.text(d).to_string());
                let private = self.is_private(s);
                match d {
                    Some(d) if private => self.string(&d),
                    Some(d) => self.string(&format!("[{d}]")),
                    None => atom::empty,
                }
            }
            None => self.to_string(key)?,
        };
        if prefix > 0 {
            let p = self.string(if prefix == 1 { "get " } else { "set " });
            n = self.concat(p, n)?;
        }
        // A class with a static `name` keeps it.
        if let Some((l, a)) = self.find(o, PropKey::Str(atom::name))
            && a & ACC == 0
            && self
                .load(o, l)
                .as_string()
                .is_some_and(|s| self.heap.strs[s].len == 0)
        {
            self.store(o, l, n.into());
        }
        Ok(())
    }
    fn make_class(&mut self, func: Rc<FuncProto>, parent: Value) -> JsResult<(Object, Object)> {
        let (fproto, oproto) = if parent.is_hole() {
            (
                self.intr(Intr::FunctionProto),
                Some(self.intr(Intr::ObjectProto)),
            )
        } else if parent.is_null() {
            (self.intr(Intr::FunctionProto), None)
        } else {
            let Some(p) = parent.as_object().filter(|_| self.is_constructor(parent)) else {
                let d = self.describe(parent);
                return Err(self.type_error(format!(
                    "Class extends value {d} is not a constructor or null"
                )));
            };
            let proto = self.get(p, PropKey::Str(atom::prototype))?;
            if !proto.is_object() && !proto.is_null() {
                let d = self.describe(proto);
                return Err(self.type_error(format!(
                    "Class extends value does not have valid prototype property {d}"
                )));
            }
            (p, proto.as_object())
        };
        let proto = self.new_object_with_proto(oproto);
        let env = self.frames.last().and_then(|f| f.env);
        let mut s = self.heap.root_shape(Some(fproto));
        s = self.heap.extend_shape(s, PropKey::Str(atom::length), C);
        s = self.heap.extend_shape(s, PropKey::Str(atom::name), C);
        s = self.heap.extend_shape(s, PropKey::Str(atom::prototype), 0);
        let (len, name) = (func.func().length, func.name.unwrap_or(atom::empty));
        let c = Closure {
            func,
            env,
            home: Some(proto),
            realm: self.realm,
            fields: None,
        };
        let o = self.alloc_obj(s, Kind::Closure(Box::new(c)), CALLABLE | CONSTRUCTOR);
        self.root(o);
        self.om(o).slots = [Value::int(len as i32), name.into(), proto.into()][..].into();
        self.put_raw(proto, PropKey::Str(atom::constructor), o.into(), WC);
        Ok((o, proto))
    }
    fn init_fields(&mut self, o: Object, class: Object) -> JsResult<()> {
        let Kind::Closure(c) = self.kind(class) else {
            return Ok(());
        };
        let Some(list) = c.fields else { return Ok(()) };
        let Elems::Dense(list) = &self.o(list).elems else {
            return Ok(());
        };
        let list = list.clone();
        for f in list.as_chunks::<3>().0 {
            let kind = f[2].as_int().unwrap_or(0);
            if kind >= 4 {
                self.init_private(
                    o,
                    f[0],
                    f[1],
                    if kind == 4 { 1 } else { (kind / 8 + 1) as u8 },
                )?;
            }
        }
        for f in list.as_chunks::<3>().0 {
            let kind = f[2].as_int().unwrap_or(0);
            if kind >= 4 {
                continue;
            }
            let v = if kind & 1 != 0 {
                self.call(f[1], o.into(), &[])?
            } else {
                f[1]
            };
            if kind & 2 != 0 {
                self.set_function_name(v, f[0], 0)?;
            }
            if f[0].as_symbol().is_some_and(|s| self.is_private(s)) {
                self.init_private(o, f[0], v, 0)?;
            } else {
                let k = self.to_key(f[0])?;
                self.create_data_or_throw(o, k, v)?;
            }
        }
        Ok(())
    }
    /// `kind`: 0 field, 1 method, 2 getter, 3 setter.
    /// A call written `eval(...)`, whatever that name is now.
    fn call_eval(&mut self, f: Value, this: Value, args: &[Value], strict: bool) -> JsResult {
        if f == self.intr(Intr::Eval).into() {
            self.direct_eval(args.first().copied().unwrap_or_default(), strict)
        } else if self.is_callable(f) {
            self.call_with(f, this, args, Value::UNDEFINED)
        } else {
            Err(self.not_callable(f))
        }
    }
    fn init_private(&mut self, o: Object, name: Value, v: Value, kind: u8) -> JsResult<()> {
        let Some(s) = name.as_symbol() else {
            return Ok(());
        };
        let key = PropKey::Sym(s);
        let old = self.find(o, key);
        if old.is_none() && !self.has_flag(o, EXTENSIBLE) {
            let n = self.key_text(key);
            return Err(self.type_error(format!(
                "Cannot define private {n}: the object is not extensible"
            )));
        }
        if kind >= 2 {
            let (mut g, mut st) = (Value::UNDEFINED, Value::UNDEFINED);
            if let Some((l, _)) = old {
                match self.load(o, l).as_pair() {
                    Some(p) => (g, st) = (self.heap.pairs[p].0, self.heap.pairs[p].1),
                    None => {
                        return Err(
                            self.type_error("Cannot initialize private methods of a class twice")
                        );
                    }
                }
                if !(if kind == 2 { g } else { st }).is_undefined() {
                    return Err(self.type_error(
                        "Cannot initialize private methods of a class twice on the same object",
                    ));
                }
            }
            if kind == 2 {
                g = v
            } else {
                st = v
            }
            self.put_accessor(o, key, g, st, 0);
            return Ok(());
        }
        if old.is_some() {
            let n = self.key_text(key);
            return Err(self.type_error(format!("Cannot initialize {n} twice on the same object")));
        }
        self.add_prop(o, key, v, if kind == 0 { W } else { 0 });
        Ok(())
    }
    fn get_private(&mut self, x: Value, name: Value) -> JsResult {
        if let (Some(o), Some(s)) = (x.as_object(), name.as_symbol())
            && let Some((l, _)) = self.find(o, PropKey::Sym(s))
        {
            let v = self.load(o, l);
            let Some(p) = v.as_pair() else { return Ok(v) };
            let g = self.heap.pairs[p].0;
            if g.is_undefined() {
                let n = self.key_text(PropKey::Sym(s));
                return Err(self.type_error(format!("'{n}' was defined without a getter")));
            }
            return self.call(g, x, &[]);
        }
        let n = name
            .as_symbol()
            .map(|s| self.key_text(PropKey::Sym(s)))
            .unwrap_or_default();
        Err(self.type_error(format!(
            "Cannot read private member {n} from an object whose class did not declare it"
        )))
    }
    fn set_private(&mut self, x: Value, name: Value, v: Value) -> JsResult<()> {
        let n = name
            .as_symbol()
            .map(|s| self.key_text(PropKey::Sym(s)))
            .unwrap_or_default();
        if let (Some(o), Some(s)) = (x.as_object(), name.as_symbol())
            && let Some((l, a)) = self.find(o, PropKey::Sym(s))
        {
            if let Some(p) = self.load(o, l).as_pair() {
                let f = self.heap.pairs[p].1;
                if f.is_undefined() {
                    return Err(self.type_error(format!("'{n}' was defined without a setter")));
                }
                return self.call(f, x, &[v]).map(|_| ());
            }
            if a & W == 0 {
                return Err(self.type_error(format!("Private method '{n}' is not writable")));
            }
            self.store(o, l, v);
            return Ok(());
        }
        Err(self.type_error(format!(
            "Cannot write private member {n} to an object whose class did not declare it"
        )))
    }
    fn make_arguments(&mut self, code: &Rc<Code>, mapped: bool) -> Object {
        let (args, env, callee) = match self.frames.last() {
            Some(f) => (f.args().to_vec(), f.env, f.callee),
            None => (vec![], None, None),
        };
        let mut map = None;
        if mapped && let Some(env) = env {
            let f = code.func.func();
            let ast = &code.func.ast;
            let scope = &ast.scopes[f.scope as usize];
            let mut slots: Vec<Option<u32>> = vec![None; args.len().min(f.params.len())];
            let mut seen = vec![];
            for (i, &p) in f.params.iter().enumerate().rev() {
                if let crate::ast::Node::Ident(s) = ast.nodes[p as usize]
                    && !seen.contains(&s)
                {
                    seen.push(s);
                    if let (Some(x), Some(v)) = (slots.get_mut(i), scope.find(s)) {
                        *x = Some(scope.vars[v as usize].slot);
                    }
                }
            }
            if slots.iter().any(Option::is_some) {
                map = Some(Box::new(MappedArgs { env, slots }));
            }
        }
        let flags = if map.is_some() { EXOTIC } else { 0 };
        let proto = self.intr(Intr::ObjectProto);
        let o = self.new_kind(Some(proto), Kind::Arguments(map), flags);
        let n = args.len();
        self.heap.bytes += n * 8;
        self.om(o).elems = Elems::Dense(args.into());
        self.add_prop(o, PropKey::Str(atom::length), Value::from(n), WC);
        if mapped {
            self.add_prop(o, PropKey::Str(atom::callee), callee.into(), WC);
        }
        let values = self.intr(Intr::ArrayValues);
        self.add_prop(o, PropKey::Sym(sym::iterator), values.into(), WC);
        if !mapped {
            let t = self.intr(Intr::ThrowTypeError).into();
            self.put_accessor(o, PropKey::Str(atom::callee), t, t, 0);
        }
        o
    }
    fn template_object(&mut self, code: &Rc<Code>, k: usize) -> Object {
        let (cooked, raw, seen) = &code.templates[k];
        if let Some(o) = seen.get() {
            return o;
        }
        let r: Vec<Value> = raw.iter().map(|s| (*s).into()).collect();
        let c: Vec<Value> = cooked.iter().map(|s| (*s).into()).collect();
        let r = self.new_array(r);
        let o = self.new_array(c);
        self.freeze(r);
        self.put_raw(o, PropKey::Str(atom::raw), r.into(), 0);
        self.freeze(o);
        seen.set(Some(o));
        o
    }
    /// Freezes an ordinary object made here.
    pub(crate) fn freeze(&mut self, o: Object) {
        self.make_sparse(o)
            .values_mut()
            .for_each(|e| e.1 &= E | ACC);
        let keys: Vec<PropKey> = {
            let s = &self.heap.shapes[self.o(o).shape];
            self.heap.tables[s.table].props[..s.count as usize]
                .iter()
                .map(|p| p.0)
                .collect()
        };
        for k in keys {
            if let Some((l, a)) = self.find(o, k) {
                let v = self.load(o, l);
                self.put_raw(o, k, v, a & (E | ACC));
            }
        }
        self.om(o).flags |= LENGTH_RO;
        let _ = self.prevent_extensions(o);
    }
    pub(crate) fn copy_props(
        &mut self,
        to: Object,
        from: Value,
        not: Option<Object>,
    ) -> JsResult<()> {
        if from.is_nullish() {
            return Ok(());
        }
        let from = self.to_object(from)?;
        let mut skip = vec![];
        if let Some(n) = not {
            for v in self.list_from(n.into())? {
                skip.push(self.to_key(v)?);
            }
        }
        for k in self.own_keys(from)? {
            self.poll()?;
            if skip.contains(&k) {
                continue;
            }
            if self.is_enumerable(from, k)? {
                let v = self.get(from, k)?;
                self.create_data(to, k, v)?;
            }
        }
        Ok(())
    }

    // --- Suspending.
    /// Takes the last frame away and keeps it in its coroutine.
    fn suspend(&mut self) {
        let Some(mut f) = self.frames.pop() else {
            return;
        };
        f.pc = self.pc;
        let base = f.base as usize;
        let regs = self.stack[base..base + f.code.regs as usize].to_vec();
        self.heap.bytes += regs.len() * 8;
        if let Some(g) = f.coroutine
            && let Kind::Generator(d) = &mut self.om(g).kind
        {
            d.saved = Some((f, regs));
            if d.state != GenState::Start {
                d.state = GenState::Suspended;
            }
        }
    }
    /// Goes on with a suspended function.
    pub(crate) fn resume(&mut self, g: Object, how: Resume, v: Value) -> JsResult<Flow> {
        self.check_stack()?;
        let Kind::Generator(d) = &mut self.om(g).kind else {
            return Ok(Flow::Return(Value::UNDEFINED));
        };
        let Some((mut f, regs)) = d.saved.take() else {
            return Ok(Flow::Return(Value::UNDEFINED));
        };
        d.state = GenState::Running;
        let at = self.stack_top();
        let (here, pc) = (self.realm, self.pc);
        self.grow(at + regs.len() + 8)?;
        self.stack[at..at + regs.len()].copy_from_slice(&regs);
        f.base = at as u32;
        f.entry = true;
        self.realm = f.realm;
        self.pc = f.pc;
        let mut raise = None;
        let mode = match how {
            Resume::Next => 0,
            Resume::Throw => 1,
            Resume::Return => 2,
        };
        match f.code.ops[f.pc as usize] {
            Op::Yield { to, mode: m, .. } if how != Resume::Throw => {
                self.stack[at + to as usize] = v;
                self.stack[at + m as usize] = Value::int(mode);
            }
            Op::YieldStar { to, mode: m, .. } => {
                self.stack[at + to as usize] = v;
                self.stack[at + m as usize] = Value::int(mode);
            }
            Op::Await { to, .. } if how == Resume::Next => self.stack[at + to as usize] = v,
            _ if how == Resume::Throw => raise = Some(Error::Throw(v)),
            _ => {}
        }
        self.frames.push(f);
        let r = self.run(raise);
        self.realm = here;
        self.pc = pc;
        r
    }
}

fn first_value(k: VarKind) -> Value {
    if k.is_lexical() || matches!(k, VarKind::Catch) {
        Value::HOLE
    } else {
        Value::UNDEFINED
    }
}

pub(crate) fn pow(x: f64, y: f64) -> f64 {
    if y.is_nan() || x.abs() == 1.0 && y.is_infinite() {
        f64::NAN
    } else {
        x.powf(y)
    }
}

impl Cx {
    /// Runs the top of a script, a module or an `eval` inside `env`.
    pub(crate) fn run_top(&mut self, func: Rc<FuncProto>, env: Option<EnvId>) -> JsResult<Flow> {
        self.check_stack()?;
        let (here, pc) = (self.realm, self.pc);
        let from = self.frames.last_mut().map(|f| {
            f.pc = pc;
            (f.callee, f.new_target)
        });
        let (callee, new_target) = if env.is_some() {
            from.unwrap_or_default()
        } else {
            Default::default()
        };
        let base = self.stack_top();
        let code = self.code_of(&func)?;
        self.grow(base + code.regs as usize + 8)?;
        if self.frames.len() >= MAX_FRAMES {
            return Err(self.range_error("Maximum call stack size exceeded"));
        }
        self.stack[base..base + code.vars as usize].fill(Value::UNDEFINED);
        let realm = self.realm;
        self.frames.push(Frame {
            code,
            pc: u32::MAX,
            base: base as u32,
            env,
            callee,
            new_target,
            to: 0,
            entry: true,
            realm,
            coroutine: None,
            args: None,
        });
        let r = self.run(None);
        self.realm = here;
        self.pc = pc;
        r
    }
}
