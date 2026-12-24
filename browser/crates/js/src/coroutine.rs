//! Generators, async functions, iterators, `for in` and `using`.
use crate::atoms::{atom, sym};
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::text::Text;
use crate::value::*;
use crate::vm::Flow;

/// What a generator gives when it stops.
pub(crate) enum Step {
    Yield(Value),
    /// The result object of an inner iterator.
    Raw(Value),
    Done(Value),
}

impl Cx {
    pub(crate) fn gen_mut(&mut self, g: Object) -> Option<&mut GenData> {
        match &mut self.om(g).kind {
            Kind::Generator(d) => Some(d),
            _ => None,
        }
    }
    fn set_state(&mut self, g: Object, s: GenState) {
        if let Some(d) = self.gen_mut(g) {
            d.state = s;
        }
    }
    /// The object for the generator whose frame is the last one.
    pub(crate) fn new_generator(&mut self) -> JsResult {
        let Some(f) = self.frames.last() else {
            return Ok(Value::UNDEFINED);
        };
        let (callee, func) = (f.callee, f.code.func.clone());
        let (kind, proto) = match callee {
            Some(c) => {
                let p =
                    self.proto_from(c, func.generator_proto().unwrap_or(Intr::GeneratorProto))?;
                let is_async = func.func().is_async;
                (
                    if is_async {
                        GenKind::AsyncGen(Default::default())
                    } else {
                        GenKind::Sync
                    },
                    Some(p),
                )
            }
            None => (GenKind::Module(func.module.unwrap_or(0)), None),
        };
        let d = GenData {
            state: GenState::Start,
            saved: None,
            kind,
        };
        Ok(self.new_kind(proto, Kind::Generator(Box::new(d)), 0).into())
    }
    /// Goes on with a synchronous generator.
    pub(crate) fn gen_step(&mut self, g: Object, how: Resume, v: Value) -> JsResult<Step> {
        let state = match self.kind(g) {
            Kind::Generator(d) if matches!(d.kind, GenKind::Sync) => d.state,
            _ => {
                let d = self.describe(g.into());
                return Err(
                    self.type_error(format!("next method called on incompatible receiver {d}"))
                );
            }
        };
        match (state, how) {
            (GenState::Running, _) => return Err(self.type_error("Generator is already running")),
            (GenState::Start, Resume::Throw | Resume::Return) => {
                self.set_state(g, GenState::Done);
                if let Some(d) = self.gen_mut(g) {
                    d.saved = None;
                }
                return if how == Resume::Throw {
                    Err(Error::Throw(v))
                } else {
                    Ok(Step::Done(v))
                };
            }
            (GenState::Done | GenState::Draining, _) => {
                return match how {
                    Resume::Next => Ok(Step::Done(Value::UNDEFINED)),
                    Resume::Return => Ok(Step::Done(v)),
                    Resume::Throw => Err(Error::Throw(v)),
                };
            }
            _ => {}
        }
        match self.resume(g, how, v) {
            Ok(Flow::Yield(v)) => {
                self.root(v);
                Ok(Step::Yield(v))
            }
            Ok(Flow::YieldStar(v)) => {
                self.root(v);
                Ok(Step::Raw(v))
            }
            Ok(Flow::Return(v) | Flow::Await(v)) => {
                self.root(v);
                self.set_state(g, GenState::Done);
                Ok(Step::Done(v))
            }
            Err(e) => {
                self.set_state(g, GenState::Done);
                Err(e)
            }
        }
    }

    // --- Async functions.
    /// Runs the last frame, of an async function, up to its first `await`. Gives its promise.
    pub(crate) fn start_async(&mut self) -> JsResult {
        let p = self.new_promise();
        let d = GenData {
            state: GenState::Running,
            saved: None,
            kind: GenKind::Async(p),
        };
        let g = self.new_kind(None, Kind::Generator(Box::new(d)), 0);
        if let Some(f) = self.frames.last_mut() {
            f.coroutine = Some(g);
        }
        let r = self.run(None);
        self.after_async(g, r)?;
        Ok(p.into())
    }
    /// Waits for `v` on behalf of `g`. An error looking at `v` is thrown inside.
    fn await_value(&mut self, g: Object, v: Value) -> JsResult<Option<Error>> {
        self.root(v);
        match self.promise_resolve_value(v) {
            Ok(p) => {
                self.set_state(g, GenState::Running);
                self.perform_then(
                    p,
                    Reaction {
                        cap: None,
                        ok: Handler::Resume(g),
                        err: Handler::Resume(g),
                    },
                );
                Ok(None)
            }
            Err(e @ Error::Throw(_)) => Ok(Some(e)),
            Err(e) => Err(e),
        }
    }
    fn after_async(&mut self, g: Object, mut r: JsResult<Flow>) -> JsResult<()> {
        loop {
            if let Ok(Flow::Await(v)) = r {
                match self.await_value(g, v)? {
                    None => return Ok(()),
                    Some(Error::Throw(e)) => {
                        r = self.resume(g, Resume::Throw, e);
                        continue;
                    }
                    Some(e) => return Err(e),
                }
            }
            break;
        }
        let kind = match self.kind(g) {
            Kind::Generator(d) => match &d.kind {
                GenKind::Async(p) => Ok(*p),
                GenKind::Module(m) => Err(Some(*m)),
                _ => Err(None),
            },
            _ => return Ok(()),
        };
        if let Err(e @ Error::Fatal(_)) = r {
            return Err(e);
        }
        match kind {
            Ok(p) => {
                self.set_state(g, GenState::Done);
                match r {
                    Ok(Flow::Return(v)) => {
                        self.root(v);
                        self.resolve_promise(p, v)
                    }
                    Err(e) => self.reject_with(p, e),
                    _ => {}
                }
                Ok(())
            }
            Err(Some(m)) => {
                self.set_state(g, GenState::Done);
                self.module_finished(m, r.map(|_| ()))
            }
            Err(None) => {
                self.async_gen_result(g, r)?;
                self.async_gen_drain(g)
            }
        }
    }
    /// What an async function was waiting for has arrived.
    pub(crate) fn resume_async(&mut self, g: Object, ok: bool, v: Value) -> JsResult<()> {
        let Kind::Generator(d) = self.kind(g) else {
            return Ok(());
        };
        if d.state == GenState::Draining {
            self.set_state(g, GenState::Done);
            let r = if ok {
                Ok(Flow::Return(v))
            } else {
                Err(Error::Throw(v))
            };
            self.async_gen_result(g, r)?;
            return self.async_gen_drain(g);
        }
        let r = self.resume(g, if ok { Resume::Next } else { Resume::Throw }, v);
        self.after_async(g, r)
    }
    /// Answers the first request of an async generator.
    fn async_gen_result(&mut self, g: Object, r: JsResult<Flow>) -> JsResult<()> {
        let state = if let Ok(Flow::Yield(_) | Flow::YieldStar(_)) = r {
            GenState::Suspended
        } else {
            GenState::Done
        };
        self.set_state(g, state);
        let cap = match self.gen_mut(g) {
            Some(GenData {
                kind: GenKind::AsyncGen(q),
                ..
            }) => q.pop_front(),
            _ => None,
        };
        let Some((_, _, cap)) = cap else {
            return Ok(());
        };
        let Some(p) = cap.promise.as_object() else {
            return Ok(());
        };
        self.root(p);
        match r {
            Ok(Flow::Yield(v) | Flow::YieldStar(v)) => {
                self.root(v);
                let v = self.iter_result(v, false);
                self.resolve_promise(p, v);
            }
            Ok(Flow::Return(v) | Flow::Await(v)) => {
                self.root(v);
                let v = self.iter_result(v, true);
                self.resolve_promise(p, v);
            }
            Err(Error::Throw(e)) => self.reject_promise(p, e),
            Err(e) => return Err(e),
        }
        Ok(())
    }
    /// Attends to the requests that can be.
    fn async_gen_drain(&mut self, g: Object) -> JsResult<()> {
        loop {
            let Kind::Generator(d) = self.kind(g) else {
                return Ok(());
            };
            let GenKind::AsyncGen(q) = &d.kind else {
                return Ok(());
            };
            let Some(&(how, v, _)) = q.front() else {
                return Ok(());
            };
            match d.state {
                GenState::Running | GenState::Draining => return Ok(()),
                GenState::Start if how != Resume::Next => {
                    if let Some(d) = self.gen_mut(g) {
                        d.state = GenState::Done;
                        d.saved = None;
                    }
                }
                GenState::Done => match how {
                    Resume::Next => self.async_gen_result(g, Ok(Flow::Return(Value::UNDEFINED)))?,
                    Resume::Throw => self.async_gen_result(g, Err(Error::Throw(v)))?,
                    Resume::Return => match self.await_value(g, v)? {
                        None => {
                            self.set_state(g, GenState::Draining);
                            return Ok(());
                        }
                        Some(e) => self.async_gen_result(g, Err(e))?,
                    },
                },
                _ => {
                    let mut r = self.resume(g, how, v);
                    while let Ok(Flow::Await(v)) = r {
                        match self.await_value(g, v)? {
                            None => return Ok(()),
                            Some(Error::Throw(e)) => r = self.resume(g, Resume::Throw, e),
                            Some(e) => return Err(e),
                        }
                    }
                    self.async_gen_result(g, r)?;
                }
            }
        }
    }
    /// `next`, `throw` or `return` of an async generator.
    pub(crate) fn async_gen_request(&mut self, g: Value, how: Resume, v: Value) -> JsResult {
        let p = self.new_promise();
        let cap = Capability {
            promise: p.into(),
            resolve: Value::UNDEFINED,
            reject: Value::UNDEFINED,
        };
        let q = match g.as_object().and_then(|g| self.gen_mut(g)) {
            Some(GenData {
                kind: GenKind::AsyncGen(q),
                ..
            }) => Some(q),
            _ => None,
        };
        match (q, g.as_object()) {
            (Some(q), Some(g)) => {
                q.push_back((how, v, cap));
                self.async_gen_drain(g)?;
            }
            _ => {
                let e = self
                    .type_error("next method called on something that is not an async generator");
                self.reject_with(p, e);
            }
        }
        Ok(p.into())
    }

    // --- Iterators.
    /// The iterator of a value and its `next`.
    pub(crate) fn get_iterator(&mut self, v: Value) -> JsResult<(Value, Value)> {
        let Some(m) = (match v.is_nullish() {
            true => None,
            false => self.get_method(v, PropKey::Sym(sym::iterator))?,
        }) else {
            let d = self.describe(v);
            return Err(self.type_error(format!("{d} is not iterable")));
        };
        self.iterator_from(v, m)
    }
    pub(crate) fn iterator_from(&mut self, v: Value, method: Value) -> JsResult<(Value, Value)> {
        let it = self.call(method, v, &[])?;
        if !it.is_object() {
            let d = self.describe(it);
            return Err(self.type_error(format!(
                "Result of the Symbol.iterator method {d} is not an object"
            )));
        }
        self.direct_iterator(it)
    }
    /// An iterator and its `next`, read once.
    pub(crate) fn direct_iterator(&mut self, it: Value) -> JsResult<(Value, Value)> {
        let next = self.get_v(it, PropKey::Str(atom::next))?;
        Ok((it, next))
    }
    pub(crate) fn get_async_iterator(&mut self, v: Value) -> JsResult<(Value, Value)> {
        if !v.is_nullish()
            && let Some(m) = self.get_method(v, PropKey::Sym(sym::async_iterator))?
        {
            return self.iterator_from(v, m);
        }
        let (iter, next) = self.get_iterator(v)?;
        let h = self.new_helper(
            HelperKind::AsyncFromSync,
            iter,
            next,
            Intr::AsyncFromSyncProto,
        );
        self.direct_iterator(h.into())
    }
    pub(crate) fn new_helper(
        &mut self,
        kind: HelperKind,
        iter: Value,
        next: Value,
        proto: Intr,
    ) -> Object {
        let h = Helper {
            kind,
            iter,
            next,
            func: Value::UNDEFINED,
            inner: None,
            count: 0.0,
            limit: 0.0,
            list: vec![],
            running: false,
            started: false,
            done: false,
        };
        self.new_intr(proto, Kind::Helper(Box::new(h)))
    }
    pub(crate) fn new_iter(&mut self, kind: IterKind, item: IterItem, target: Value) -> Object {
        let proto = match kind {
            IterKind::Array => Intr::ArrayIteratorProto,
            IterKind::Map => Intr::MapIteratorProto,
            IterKind::Set => Intr::SetIteratorProto,
            IterKind::String => Intr::StringIteratorProto,
            IterKind::RegExp => Intr::RegExpStringIteratorProto,
        };
        let it = Iter {
            kind,
            item,
            target,
            at: 0,
            text: Value::UNDEFINED,
            global: false,
            unicode: false,
        };
        self.new_intr(proto, Kind::Iter(Box::new(it)))
    }
    /// One step of any iterator. Those of the language do not create result objects.
    #[inline]
    pub(crate) fn iter_next(&mut self, it: Value, next: Value) -> JsResult<Option<Value>> {
        if let (Some(o), Some(n)) = (it.as_object(), next.as_object()) {
            match &self.heap.objs[o].kind {
                Kind::Iter(i) => {
                    let known = match i.kind {
                        IterKind::Array => Intr::ArrayIteratorNext,
                        IterKind::Map => Intr::MapIteratorNext,
                        IterKind::Set => Intr::SetIteratorNext,
                        _ => Intr::StringIteratorNext,
                    };
                    if i.kind != IterKind::RegExp && self.intr(known) == n {
                        return self.iter_step(o);
                    }
                }
                Kind::Generator(_) if self.intr(Intr::GeneratorNext) == n => {
                    return match self.gen_step(o, Resume::Next, Value::UNDEFINED)? {
                        Step::Yield(v) => Ok(Some(v)),
                        Step::Raw(r) => self.iter_value(r),
                        Step::Done(_) => Ok(None),
                    };
                }
                _ => {}
            }
        }
        let r = self.call(next, it, &[])?;
        if !r.is_object() {
            let d = self.describe(r);
            return Err(self.type_error(format!("Iterator result {d} is not an object")));
        }
        self.iter_value(r)
    }
    fn iter_value(&mut self, r: Value) -> JsResult<Option<Value>> {
        let done = self.get_v(r, PropKey::Str(atom::done))?;
        if self.truthy(done) {
            return Ok(None);
        }
        self.get_v(r, PropKey::Str(atom::value)).map(Some)
    }
    /// The next item of an iterator of the language.
    pub(crate) fn iter_step(&mut self, o: Object) -> JsResult<Option<Value>> {
        let Kind::Iter(i) = &self.heap.objs[o].kind else {
            return Ok(None);
        };
        let (kind, item, target, at) = (i.kind, i.item, i.target, i.at);
        if target.is_hole() {
            return Ok(None);
        }
        let mut to = at + 1;
        let found = match kind {
            IterKind::Array => {
                let Some(a) = target.as_object() else {
                    return Ok(None);
                };
                let len = match &self.heap.objs[a].kind {
                    Kind::Array(n) => *n as u64,
                    Kind::Typed(_) => match self.typed_len(a) {
                        Some(n) => n as u64,
                        None => {
                            return Err(self.type_error("Cannot iterate over a detached buffer"));
                        }
                    },
                    _ => self.length_of(a)?,
                };
                if at as u64 >= len {
                    None
                } else if item == IterItem::Keys {
                    Some((Value::from(at), Value::UNDEFINED))
                } else {
                    let direct = match &self.heap.objs[a] {
                        ObjCell {
                            elems: Elems::Dense(d),
                            flags,
                            ..
                        } if flags & EXOTIC == 0 => d.get(at).copied().filter(|v| !v.is_hole()),
                        _ => None,
                    };
                    let v = match direct {
                        Some(v) => v,
                        None => self.get_index(a, at as u64)?,
                    };
                    Some((Value::from(at), v))
                }
            }
            IterKind::Map | IterKind::Set => {
                let Some(Kind::Map(m) | Kind::Set(m)) =
                    target.as_object().map(|m| &self.heap.objs[m].kind)
                else {
                    return Ok(None);
                };
                let mut i = at.max(m.first);
                while m.entries.get(i).is_some_and(|e| e.0.is_hole()) {
                    i += 1;
                }
                to = i + 1;
                m.entries.get(i).copied()
            }
            _ => {
                let Some(s) = target.as_string() else {
                    return Ok(None);
                };
                let t = self.heap.text(s);
                if at >= t.len() {
                    None
                } else {
                    let (_, n) = t.code_point(at);
                    to = at + n;
                    let v = if n == 1 {
                        let c = t.at(at);
                        self.unit_str(c).into()
                    } else {
                        let t = t.slice(at, at + n);
                        self.text_value(t)
                    };
                    Some((v, v))
                }
            }
        };
        let Kind::Iter(i) = &mut self.om(o).kind else {
            return Ok(None);
        };
        let Some((k, v)) = found else {
            i.target = Value::HOLE;
            return Ok(None);
        };
        i.at = to;
        Ok(Some(match item {
            IterItem::Keys => k,
            IterItem::Values => v,
            IterItem::Entries => {
                self.root(v);
                self.new_array(vec![k, v]).into()
            }
        }))
    }
    pub(crate) fn close_iterator(&mut self, it: Value) -> JsResult<()> {
        let Some(m) = self.get_method(it, PropKey::Str(atom::return_))? else {
            return Ok(());
        };
        let r = self.call(m, it, &[])?;
        if !r.is_object() {
            let d = self.describe(r);
            return Err(self.type_error(format!("{d} is not an object")));
        }
        Ok(())
    }
    /// Closes an iterator because of `e`, which wins over whatever closing throws.
    pub(crate) fn close_with(&mut self, it: Value, e: Error) -> Error {
        if let Error::Throw(v) = e {
            self.root(v);
            if let Err(e @ Error::Fatal(_)) = self.close_iterator(it) {
                return e;
            }
        }
        e
    }
    /// Goes over anything iterable. `f` returns false to stop.
    pub fn iterate(
        &mut self,
        v: Value,
        mut f: impl FnMut(&mut Cx, Value) -> JsResult<bool>,
    ) -> JsResult<()> {
        let (it, next) = self.get_iterator(v)?;
        self.iterate_direct(it, next, &mut f)
    }
    pub(crate) fn iterate_direct(
        &mut self,
        it: Value,
        next: Value,
        f: &mut dyn FnMut(&mut Cx, Value) -> JsResult<bool>,
    ) -> JsResult<()> {
        loop {
            self.poll()?;
            let n = self.tmp.len();
            let Some(v) = self.iter_next(it, next)? else {
                return Ok(());
            };
            self.root(v);
            let r = f(self, v);
            self.tmp.truncate(n);
            match r {
                Ok(true) => {}
                Ok(false) => return self.close_iterator(it),
                Err(e) => return Err(self.close_with(it, e)),
            }
        }
    }
    /// The items of something iterable, in a new array.
    pub(crate) fn array_of(&mut self, v: Value) -> JsResult<Object> {
        let a = self.new_array(vec![]);
        self.spread_into(a, v)?;
        Ok(a)
    }
    /// If iterating over `v` can only give its own elements, these.
    fn plain_items(&mut self, v: Value) -> Option<Vec<Value>> {
        let o = v.as_object()?;
        let ObjCell {
            kind: Kind::Array(n),
            elems: Elems::Dense(d),
            flags,
            ..
        } = self.o(o)
        else {
            return None;
        };
        // With holes at the end, as in `Array(3)`, it is longer than what it keeps.
        if flags & EXOTIC != 0 || d.len() != *n as usize || d.iter().any(|v| v.is_hole()) {
            return None;
        }
        let p = self.proto_of(o)?;
        if p != self.intr(Intr::ArrayProto) || self.find(o, PropKey::Sym(sym::iterator)).is_some() {
            return None;
        }
        let (l, _) = self.find(p, PropKey::Sym(sym::iterator))?;
        if self.load(p, l) != self.intr(Intr::ArrayValues).into() {
            return None;
        }
        let ip = self.intr(Intr::ArrayIteratorProto);
        let (l, _) = self.find(ip, PropKey::Str(atom::next))?;
        if self.load(ip, l) != self.intr(Intr::ArrayIteratorNext).into() {
            return None;
        }
        match &self.o(o).elems {
            Elems::Dense(d) => Some(d.to_vec()),
            _ => None,
        }
    }
    pub(crate) fn spread_into(&mut self, arr: Object, v: Value) -> JsResult<()> {
        if let Some(items) = self.plain_items(v) {
            for v in items {
                self.push_raw(arr, v);
            }
            return Ok(());
        }
        self.iterate(v, |cx, v| {
            cx.push_raw(arr, v);
            Ok(true)
        })
    }

    // --- `for in`.
    pub(crate) fn for_in_start(&mut self, v: Value) -> JsResult {
        let (object, keys) = if v.is_nullish() {
            (None, vec![])
        } else {
            let o = self.to_object(v)?;
            self.root(o);
            (Some(o), self.own_keys(o)?)
        };
        let f = ForIn {
            object,
            keys,
            at: 0,
            seen: FxSet::default(),
        };
        Ok(self.new_kind(None, Kind::ForIn(Box::new(f)), 0).into())
    }
    /// Whether nothing in the prototypes would come out in a `for`…`in`: the usual.
    fn protos_say_nothing(&self, o: Object) -> bool {
        let mut o = o;
        loop {
            let c = self.o(o);
            if c.flags & EXOTIC != 0 {
                return false;
            }
            let Some(p) = self.proto_of(o) else {
                return true;
            };
            let c = self.o(p);
            let s = &self.heap.shapes[c.shape];
            let mut props = self.heap.tables[s.table]
                .props
                .iter()
                .take(s.count as usize);
            if !matches!(&c.elems, Elems::Dense(d) if d.is_empty()) || props.any(|p| p.1 & E != 0) {
                return false;
            }
            o = p;
        }
    }
    pub(crate) fn for_in_next(&mut self, it: Value) -> JsResult<Option<Value>> {
        let Some(it) = it.as_object() else {
            return Ok(None);
        };
        loop {
            let Kind::ForIn(f) = &mut self.heap.objs[it].kind else {
                return Ok(None);
            };
            let Some(o) = f.object else { return Ok(None) };
            if let Some(&k) = f.keys.get(f.at) {
                f.at += 1;
                if matches!(k, PropKey::Sym(_)) || f.seen.contains(&k) {
                    continue;
                }
                let enumerable = if self.has_flag(o, EXOTIC) {
                    self.get_own_property(o, k)?.and_then(|d| d.enumerable)
                } else {
                    self.find(o, k).map(|(_, a)| a & E != 0)
                };
                match enumerable {
                    Some(true) => return Ok(Some(self.key_value(k))),
                    _ => continue,
                }
            }
            if self.protos_say_nothing(o) {
                if let Kind::ForIn(f) = &mut self.heap.objs[it].kind {
                    f.object = None;
                }
                return Ok(None);
            }
            let next = self.get_prototype_of(o)?;
            let keys = match next {
                Some(p) => self.own_keys(p)?,
                None => vec![],
            };
            self.poll()?;
            let Kind::ForIn(f) = &mut self.heap.objs[it].kind else {
                return Ok(None);
            };
            let old = std::mem::replace(&mut f.keys, keys);
            if next.is_some() {
                f.seen.extend(old);
            }
            f.at = 0;
            f.object = next;
        }
    }

    // --- `using`.
    pub(crate) fn dispose_method(&mut self, v: Value, is_async: bool) -> JsResult<(Value, bool)> {
        if !v.is_object() {
            return Err(self.type_error(
                "The value of a using declaration must be an object, null or undefined",
            ));
        }
        let mut waits = is_async;
        let mut m = None;
        if is_async {
            m = self.get_method(v, PropKey::Sym(sym::async_dispose))?;
        }
        if m.is_none() {
            waits = false;
            m = self.get_method(v, PropKey::Sym(sym::dispose))?;
        }
        match m {
            Some(m) => Ok((m, waits)),
            None => Err(self.type_error("The value has no Symbol.dispose method")),
        }
    }
    pub(crate) fn add_resource(&mut self, list: Value, v: Value, is_async: bool) -> JsResult {
        let entry = if v.is_nullish() {
            is_async.then_some((Value::UNDEFINED, Value::UNDEFINED, true))
        } else {
            let (m, waits) = self.dispose_method(v, is_async)?;
            // The result of a synchronous method is not looked at, although something is awaited.
            Some((v, m, waits))
        };
        let o = match list.as_object() {
            Some(o) => o,
            None => self.new_kind(None, Kind::Disposer(Box::default()), 0),
        };
        if let Kind::Disposer(d) = &mut self.om(o).kind {
            d.is_async |= is_async;
            d.stack.extend(entry);
        }
        Ok(o.into())
    }
    /// Disposes of the last resource. What it returns has to be awaited if it is not undefined.
    pub(crate) fn dispose_next(&mut self, list: Value) -> JsResult<Option<Value>> {
        let Some(o) = list.as_object() else {
            return Ok(None);
        };
        let Kind::Disposer(d) = &mut self.om(o).kind else {
            return Ok(None);
        };
        let is_async = d.is_async;
        let Some((v, m, waits)) = d.stack.pop() else {
            return Ok(None);
        };
        self.root(v);
        self.root(m);
        let r = if m.is_undefined() {
            Value::UNDEFINED
        } else {
            self.call(m, v, &[])?
        };
        if !is_async {
            return Ok(Some(Value::UNDEFINED));
        }
        Ok(Some(if waits && !r.is_undefined() {
            r
        } else {
            Value::NULL
        }))
    }
    pub(crate) fn suppressed_error(&mut self, e: Value, before: Value) -> Value {
        self.root(e);
        self.root(before);
        let o = self.new_error(
            Intr::SuppressedErrorProto,
            "An error was suppressed during disposal",
        );
        self.put_raw(o, PropKey::Str(atom::error), e, WC);
        self.put_raw(o, PropKey::Str(atom::suppressed), before, WC);
        o.into()
    }
    /// A string from pieces, without going through each concatenation.
    pub(crate) fn join_texts(&mut self, parts: &[Text], sep: &Text) -> JsResult {
        let len: usize =
            parts.iter().map(Text::len).sum::<usize>() + sep.len() * parts.len().saturating_sub(1);
        if len > self.max_string() {
            return Err(self.range_error("Invalid string length"));
        }
        self.reserve(len)?;
        let wide = matches!(sep, Text::U(_)) && parts.len() > 1
            || parts.iter().any(|p| matches!(p, Text::U(_)));
        let t = if wide {
            let mut out: Vec<u16> = Vec::with_capacity(len);
            for (i, p) in parts.iter().enumerate() {
                if i > 0 {
                    out.extend(sep.units());
                }
                match p {
                    Text::L(s) => out.extend(s.iter().map(|&c| c as u16)),
                    Text::U(s) => out.extend_from_slice(s),
                }
            }
            Text::from_units(&out)
        } else {
            let mut out: Vec<u8> = Vec::with_capacity(len);
            for (i, p) in parts.iter().enumerate() {
                if i > 0
                    && let Text::L(s) = sep
                {
                    out.extend_from_slice(s);
                }
                if let Text::L(s) = p {
                    out.extend_from_slice(s);
                }
            }
            Text::L(out.into())
        };
        Ok(self.text_value(t))
    }
}
