//! Promises and the queue of microtasks.
use crate::atoms::atom;
use crate::cx::*;
use crate::kinds::*;
use crate::value::*;

impl Cx {
    pub(crate) fn init_promise(&mut self) {
        let c = self.constructor("Promise", 1, promise, Intr::PromiseProto);
        self.set_intr(Intr::Promise, c);
        self.add_species(c);
        self.methods(
            c,
            &[
                ("all", 1, |cx, a| combinator(cx, a, Combine::All, false)),
                ("allKeyed", 1, |cx, a| combinator(cx, a, Combine::All, true)),
                ("allSettled", 1, |cx, a| {
                    combinator(cx, a, Combine::AllSettled, false)
                }),
                ("allSettledKeyed", 1, |cx, a| {
                    combinator(cx, a, Combine::AllSettled, true)
                }),
                ("any", 1, |cx, a| combinator(cx, a, Combine::Any, false)),
                ("race", 1, |cx, a| combinator(cx, a, Combine::Race, false)),
                ("reject", 1, |cx, a| {
                    let c = cx.new_capability(a.this)?;
                    cx.call(c.reject, Value::UNDEFINED, &[a.get(0)])?;
                    Ok(c.promise)
                }),
                ("withResolvers", 0, |cx, a| {
                    let c = cx.new_capability(a.this)?;
                    let r = cx.new_object();
                    for (k, v) in [
                        (atom::promise, c.promise),
                        (atom::resolve, c.resolve),
                        (atom::reject, c.reject),
                    ] {
                        cx.put_raw(r, PropKey::Str(k), v, WEC);
                    }
                    Ok(r.into())
                }),
                ("try", 1, |cx, a| {
                    if !a.this.is_object() {
                        return Err(cx.type_error("Promise.try called on non-object"));
                    }
                    match cx.call(a.get(0), Value::UNDEFINED, a.rest(1)) {
                        Ok(v) => {
                            cx.root(v);
                            cx.promise_resolve(a.this, v)
                        }
                        Err(Error::Throw(e)) => {
                            cx.root(e);
                            let c = cx.new_capability(a.this)?;
                            cx.call(c.reject, Value::UNDEFINED, &[e])?;
                            Ok(c.promise)
                        }
                        Err(e) => Err(e),
                    }
                }),
            ],
        );
        let f = self.method(c, "resolve", 1, |cx, a| {
            if !a.this.is_object() {
                return Err(cx.type_error("PromiseResolve called on non-object"));
            }
            cx.promise_resolve(a.this, a.get(0))
        });
        self.set_intr(Intr::PromiseResolve, f);
        let p = self.intr(Intr::PromiseProto);
        let f = self.method(p, "then", 2, then);
        self.set_intr(Intr::PromiseThen, f);
        self.methods(
            p,
            &[
                ("catch", 1, |cx, a| {
                    cx.invoke(
                        a.this,
                        PropKey::Str(atom::then),
                        &[Value::UNDEFINED, a.get(0)],
                    )
                }),
                ("finally", 1, finally),
            ],
        );
        self.tag(p, "Promise");
    }
    /// NewPromiseCapability.
    pub(crate) fn new_capability(&mut self, c: Value) -> JsResult<Capability> {
        if c == self.intr(Intr::Promise).into() {
            let p = self.new_promise();
            let (resolve, reject) = self.resolving_functions(p);
            return Ok(Capability {
                promise: p.into(),
                resolve,
                reject,
            });
        }
        if !self.is_constructor(c) {
            let d = self.describe(c);
            return Err(self.type_error(format!("{d} is not a constructor")));
        }
        let keep = self.new_array(vec![Value::UNDEFINED, Value::UNDEFINED]);
        let f = self.new_function_with(
            "",
            2,
            |cx, a| {
                let Some(keep) = cx.capture(a, 0).as_object() else {
                    return Ok(Value::UNDEFINED);
                };
                for i in 0..2 {
                    if !cx.item(keep, i)?.is_undefined() {
                        return Err(cx.type_error("The promise executor has already been called"));
                    }
                }
                cx.put_raw(keep, PropKey::Index(0), a.get(0), WEC);
                cx.put_raw(keep, PropKey::Index(1), a.get(1), WEC);
                Ok(Value::UNDEFINED)
            },
            vec![keep.into()],
        );
        let promise = self.construct(c, &[f.into()])?;
        let (resolve, reject) = (self.item(keep, 0)?, self.item(keep, 1)?);
        self.need_function(resolve)?;
        self.need_function(reject)?;
        Ok(Capability {
            promise,
            resolve,
            reject,
        })
    }
    pub(crate) fn promise_resolve(&mut self, c: Value, v: Value) -> JsResult {
        if let Kind::Promise(_) = self.kind_of(v) {
            let d = self.get_v(v, PropKey::Str(atom::constructor))?;
            if self.same_value(c, d) {
                return Ok(v);
            }
        }
        let cap = self.new_capability(c)?;
        self.call(cap.resolve, Value::UNDEFINED, &[v])?;
        Ok(cap.promise)
    }

    pub fn new_promise(&mut self) -> Object {
        let data = PromiseData {
            state: PromiseState::Pending,
            reactions: vec![],
            handled: false,
        };
        self.new_intr(Intr::PromiseProto, Kind::Promise(Box::new(data)))
    }
    /// Settles a promise made by `new_promise` as the function `resolve` would. Later calls do nothing.
    pub fn resolve_promise(&mut self, p: Object, v: Value) {
        if v == p.into() {
            let e = self.type_error("Chaining cycle detected for promise #<Promise>");
            return self.reject_with(p, e);
        }
        let Some(o) = v.as_object() else {
            return self.settle(p, PromiseState::Fulfilled(v));
        };
        match self.get(o, PropKey::Str(atom::then)) {
            Err(e) => self.reject_with(p, e),
            Ok(then) if self.is_callable(then) => self.jobs.push_back(Job::Thenable {
                promise: p,
                thenable: v,
                then,
            }),
            Ok(_) => self.settle(p, PromiseState::Fulfilled(v)),
        }
    }
    pub fn reject_promise(&mut self, p: Object, reason: Value) {
        self.settle(p, PromiseState::Rejected(reason));
    }
    /// Rejects with an exception. A fatal error rejects nothing: it stops the script again by itself.
    pub fn reject_with(&mut self, p: Object, e: Error) {
        if let Error::Throw(e) = e {
            self.reject_promise(p, e);
        }
    }
    fn settle(&mut self, p: Object, state: PromiseState) {
        let Kind::Promise(d) = &mut self.om(p).kind else {
            return;
        };
        if d.state != PromiseState::Pending {
            return;
        }
        d.state = state;
        let handled = d.handled;
        let reactions = std::mem::take(&mut d.reactions);
        let (ok, value) = match state {
            PromiseState::Rejected(v) => (false, v),
            PromiseState::Fulfilled(v) => (true, v),
            PromiseState::Pending => return,
        };
        for reaction in reactions {
            self.jobs.push_back(Job::Reaction {
                reaction,
                ok,
                value,
            });
        }
        if !ok && !handled {
            self.hooks.clone().rejection(self, p, value, false);
        }
    }
    pub(crate) fn perform_then(&mut self, p: Object, reaction: Reaction) {
        let Kind::Promise(d) = &mut self.om(p).kind else {
            return;
        };
        let was = std::mem::replace(&mut d.handled, true);
        match d.state {
            PromiseState::Pending => {
                d.reactions.push(reaction);
            }
            PromiseState::Fulfilled(value) => self.jobs.push_back(Job::Reaction {
                reaction,
                ok: true,
                value,
            }),
            PromiseState::Rejected(value) => {
                self.jobs.push_back(Job::Reaction {
                    reaction,
                    ok: false,
                    value,
                });
                if !was {
                    self.hooks.clone().rejection(self, p, value, true);
                }
            }
        }
    }
    /// PromiseResolve with the intrinsic constructor.
    pub(crate) fn promise_resolve_value(&mut self, v: Value) -> JsResult<Object> {
        if let Some(o) = v.as_object()
            && matches!(self.kind(o), Kind::Promise(_))
        {
            let c = self.get(o, PropKey::Str(atom::constructor))?;
            if c == self.intr(Intr::Promise).into() {
                return Ok(o);
            }
        }
        let p = self.new_promise();
        self.resolve_promise(p, v);
        Ok(p)
    }
    /// The pair of functions that settle a promise, of which only the first call counts.
    pub(crate) fn resolving_functions(&mut self, p: Object) -> (Value, Value) {
        fn run(cx: &mut Cx, args: &Args) -> JsResult {
            let Some(state) = cx.capture(args, 1).as_object() else {
                return Ok(Value::UNDEFINED);
            };
            let Some(p) = cx.capture(args, 0).as_object() else {
                return Ok(Value::UNDEFINED);
            };
            let Kind::Primitive(done) = &mut cx.om(state).kind else {
                return Ok(Value::UNDEFINED);
            };
            if std::mem::replace(done, Value::TRUE) == Value::TRUE {
                return Ok(Value::UNDEFINED);
            }
            if cx.capture(args, 2) == Value::TRUE {
                cx.resolve_promise(p, args.get(0));
            } else {
                cx.reject_promise(p, args.get(0));
            }
            Ok(Value::UNDEFINED)
        }
        let state = self.new_kind(None, Kind::Primitive(Value::FALSE), 0).into();
        let a = self.new_function_with("", 1, run, vec![p.into(), state, Value::TRUE]);
        let b = self.new_function_with("", 1, run, vec![p.into(), state, Value::FALSE]);
        (a.into(), b.into())
    }
    fn settle_cap(&mut self, c: &Capability, ok: bool, v: Value) -> JsResult<()> {
        let f = if ok { c.resolve } else { c.reject };
        if !f.is_undefined() {
            return self.call(f, Value::UNDEFINED, &[v]).map(|_| ());
        }
        if let Some(p) = c.promise.as_object() {
            if ok {
                self.resolve_promise(p, v);
            } else {
                self.reject_promise(p, v);
            }
        }
        Ok(())
    }
    pub(crate) fn run_job(&mut self, job: Job) -> JsResult<()> {
        match job {
            Job::Reaction {
                reaction,
                ok,
                value,
            } => {
                self.root(value);
                if let Some(c) = &reaction.cap {
                    for v in [c.promise, c.resolve, c.reject] {
                        self.root(v);
                    }
                }
                let r = match if ok { &reaction.ok } else { &reaction.err } {
                    Handler::Default if ok => Ok(value),
                    Handler::Default => Err(Error::Throw(value)),
                    Handler::Call(f) => {
                        if let Some(o) = f.as_object() {
                            self.realm = self.realm_of(o).unwrap_or(self.realm);
                        }
                        self.root(*f);
                        self.call(*f, Value::UNDEFINED, &[value])
                    }
                    Handler::Resume(g) => {
                        self.root(*g);
                        return self.resume_async(*g, ok, value);
                    }
                    Handler::Rust(f) => f(self, if ok { Ok(value) } else { Err(value) }),
                };
                let Some(cap) = &reaction.cap else {
                    return r.map(|_| ());
                };
                match r {
                    Ok(v) => self.settle_cap(cap, true, v),
                    Err(Error::Throw(e)) => self.settle_cap(cap, false, e),
                    Err(e) => Err(e),
                }
            }
            Job::Thenable {
                promise,
                thenable,
                then,
            } => {
                self.root(promise);
                self.root(thenable);
                self.root(then);
                if let Some(o) = then.as_object() {
                    self.realm = self.realm_of(o).unwrap_or(self.realm);
                }
                let (a, b) = self.resolving_functions(promise);
                match self.call(then, thenable, &[a, b]) {
                    Ok(_) => Ok(()),
                    Err(Error::Throw(e)) => self.call(b, Value::UNDEFINED, &[e]).map(|_| ()),
                    Err(e) => Err(e),
                }
            }
            Job::Call(f, args) => {
                self.root(f);
                args.iter().for_each(|v| self.root(*v));
                self.call(f, Value::UNDEFINED, &args).map(|_| ())
            }
            Job::Native(f) => f(self),
            Job::Finalize(o) => {
                self.root(o);
                loop {
                    let Kind::Finalizer(f) = &mut self.om(o).kind else {
                        return Ok(());
                    };
                    let Some(v) = f.dead.pop() else { return Ok(()) };
                    let cb = f.callback;
                    self.root(v);
                    self.call(cb, Value::UNDEFINED, &[v])?;
                }
            }
        }
    }
}

fn promise(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Promise")?;
    if !cx.is_callable(a.get(0)) {
        let d = cx.describe(a.get(0));
        return Err(cx.type_error(format!("Promise resolver {d} is not a function")));
    }
    let data = PromiseData {
        state: PromiseState::Pending,
        reactions: vec![],
        handled: false,
    };
    let p = cx.create(a, Intr::PromiseProto, Kind::Promise(Box::new(data)))?;
    let (resolve, reject) = cx.resolving_functions(p);
    match cx.call(a.get(0), Value::UNDEFINED, &[resolve, reject]) {
        Ok(_) => {}
        Err(Error::Throw(e)) => {
            cx.call(reject, Value::UNDEFINED, &[e])?;
        }
        Err(e) => return Err(e),
    }
    Ok(p.into())
}
fn then(cx: &mut Cx, a: &Args) -> JsResult {
    let p = match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Promise(_)) => o,
        _ => return Err(cx.wrong_this(a, "Promise")),
    };
    let c = cx.species(p, Intr::Promise)?;
    // Nobody will see the functions that settle a plain promise.
    let cap = if c == cx.intr(Intr::Promise).into() {
        let p = cx.new_promise();
        Capability {
            promise: p.into(),
            resolve: Value::UNDEFINED,
            reject: Value::UNDEFINED,
        }
    } else {
        cx.new_capability(c)?
    };
    let handler = |cx: &Cx, v: Value| {
        if cx.is_callable(v) {
            Handler::Call(v)
        } else {
            Handler::Default
        }
    };
    let (ok, err) = (handler(cx, a.get(0)), handler(cx, a.get(1)));
    cx.perform_then(
        p,
        Reaction {
            cap: Some(cap),
            ok,
            err,
        },
    );
    Ok(cap.promise)
}
fn finally(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(p) = a.this.as_object() else {
        return Err(cx.wrong_this(a, "Promise"));
    };
    let c = cx.species(p, Intr::Promise)?;
    let f = a.get(0);
    let (ok, err) = if cx.is_callable(f) {
        // Captures: the function, the constructor and whether there was an error.
        let run: NativeFn = |cx, a| {
            let (f, c, failed) = (cx.capture(a, 0), cx.capture(a, 1), cx.capture(a, 2));
            let r = cx.call(f, Value::UNDEFINED, &[])?;
            let p = cx.promise_resolve(c, r)?;
            let after = cx.new_function_with(
                "",
                0,
                |cx, a| {
                    let v = cx.capture(a, 0);
                    if cx.capture(a, 1) == Value::TRUE {
                        Err(Error::Throw(v))
                    } else {
                        Ok(v)
                    }
                },
                vec![a.get(0), failed],
            );
            cx.invoke(p, PropKey::Str(atom::then), &[after.into()])
        };
        let ok = cx.new_function_with("", 1, run, vec![f, c, Value::FALSE]);
        let err = cx.new_function_with("", 1, run, vec![f, c, Value::TRUE]);
        (ok.into(), err.into())
    } else {
        (f, f)
    };
    cx.invoke(a.this, PropKey::Str(atom::then), &[ok, err])
}
#[derive(Clone, Copy, PartialEq)]
enum Combine {
    All,
    AllSettled,
    Any,
    Race,
}
fn combinator(cx: &mut Cx, a: &Args, how: Combine, keyed: bool) -> JsResult {
    let c = a.this;
    let cap = cx.new_capability(c)?;
    match combine(cx, a, how, keyed, cap) {
        Ok(v) => Ok(v),
        Err(Error::Throw(e)) => {
            cx.root(e);
            cx.call(cap.reject, Value::UNDEFINED, &[e])?;
            Ok(cap.promise)
        }
        Err(e) => Err(e),
    }
}
/// Captures of the functions of an element: whether it was called, its index, the values, how many are left,
/// what to call at the end, and what to do: 0 the value, 1 and 2 the records of `allSettled`, 3 an error of `any`.
fn element(cx: &mut Cx, a: &Args) -> JsResult {
    let (called, i, values) = (cx.capture(a, 0), cx.capture(a, 1), cx.capture(a, 2));
    let (left, end, what) = (cx.capture(a, 3), cx.capture(a, 4), cx.capture(a, 5));
    let (Some(called), Some(values), Some(left)) =
        (called.as_object(), values.as_object(), left.as_object())
    else {
        return Ok(Value::UNDEFINED);
    };
    if cx.item(called, 0)? == Value::TRUE {
        return Ok(Value::UNDEFINED);
    }
    cx.put_raw(called, PropKey::Index(0), Value::TRUE, WEC);
    let mut v = a.get(0);
    if let Some(k @ (1 | 2)) = what.as_int() {
        let o = cx.new_object();
        let (s, name) = if k == 1 {
            (atom::fulfilled, atom::value)
        } else {
            (atom::rejected, atom::reason)
        };
        cx.put_raw(o, PropKey::Str(atom::status), s.into(), WEC);
        cx.put_raw(o, PropKey::Str(name), v, WEC);
        v = o.into();
    }
    let k = cx.to_key(i)?;
    cx.put_raw(values, k, v, WEC);
    countdown(cx, left, values, end, what)
}
fn countdown(cx: &mut Cx, left: Object, values: Object, end: Value, what: Value) -> JsResult {
    let n = cx.item(left, 0)?.as_int().unwrap_or(0) - 1;
    cx.put_raw(left, PropKey::Index(0), Value::int(n), WEC);
    if n > 0 {
        return Ok(Value::UNDEFINED);
    }
    if what == Value::int(3) {
        let e = cx.new_error(Intr::AggregateErrorProto, "All promises were rejected");
        cx.put_raw(e, PropKey::Str(atom::errors), values.into(), WC);
        return cx.call(end, Value::UNDEFINED, &[e.into()]);
    }
    if let Some(keys) = cx.item(left, 1)?.as_object() {
        let r = cx.new_object_with_proto(None);
        let all = cx.list_from(values.into())?;
        for (k, v) in cx.list_from(keys.into())?.into_iter().zip(all) {
            let k = cx.to_key(k)?;
            cx.create_data(r, k, v)?;
        }
        return cx.call(end, Value::UNDEFINED, &[r.into()]);
    }
    cx.call(end, Value::UNDEFINED, &[values.into()])
}
fn combine(cx: &mut Cx, a: &Args, how: Combine, keyed: bool, cap: Capability) -> JsResult {
    let c = a.this;
    let resolve = cx.get_v(c, PropKey::Str(atom::resolve))?;
    if !cx.is_callable(resolve) {
        return Err(cx.type_error("Promise resolve or reject function is not callable"));
    }
    let values = cx.new_array(vec![]);
    let left = cx.new_array(vec![Value::int(1)]);
    let mut i = 0;
    let end = if how == Combine::Any {
        cap.reject
    } else {
        cap.resolve
    };
    let mut each = |cx: &mut Cx, v: Value| {
        let p = cx.call(resolve, c, &[v])?;
        if how == Combine::Race {
            cx.invoke(p, PropKey::Str(atom::then), &[cap.resolve, cap.reject])?;
            return Ok(true);
        }
        cx.push_raw(values, Value::UNDEFINED);
        let called = cx.new_array(vec![Value::FALSE]);
        let make = |cx: &mut Cx, what: i32| -> Value {
            let caps = vec![
                called.into(),
                Value::int(i),
                values.into(),
                left.into(),
                end,
                Value::int(what),
            ];
            cx.new_function_with("", 1, element, caps).into()
        };
        let (ok, err) = match how {
            Combine::All => (make(cx, 0), cap.reject),
            Combine::AllSettled => (make(cx, 1), make(cx, 2)),
            _ => (cap.resolve, make(cx, 3)),
        };
        let n = cx.item(left, 0)?.as_int().unwrap_or(0) + 1;
        cx.put_raw(left, PropKey::Index(0), Value::int(n), WEC);
        i += 1;
        cx.invoke(p, PropKey::Str(atom::then), &[ok, err])?;
        Ok(true)
    };
    if keyed {
        let Some(o) = a.get(0).as_object() else {
            let d = cx.describe(a.get(0));
            return Err(cx.type_error(format!("{d} is not an object")));
        };
        // Next to how many are left, the keys for the object at the end.
        let keys = cx.new_array(vec![]);
        cx.put_raw(left, PropKey::Index(1), keys.into(), WEC);
        for k in cx.own_keys(o)? {
            let top = cx.tmp.len();
            if cx
                .get_own_property(o, k)?
                .is_some_and(|d| d.enumerable == Some(true))
            {
                let v = cx.get(o, k)?;
                cx.root(v);
                let k = cx.key_value(k);
                cx.push_raw(keys, k);
                each(cx, v)?;
            }
            cx.tmp.truncate(top);
        }
    } else {
        cx.iterate(a.get(0), each)?;
    }
    if how != Combine::Race {
        let what = if how == Combine::Any {
            Value::int(3)
        } else {
            Value::int(0)
        };
        if how == Combine::Any && cx.item(left, 0)? == Value::int(1) {
            // Thrown and not called: the same for whoever looks.
            let e = cx.new_error(Intr::AggregateErrorProto, "All promises were rejected");
            cx.put_raw(e, PropKey::Str(atom::errors), values.into(), WC);
            return Err(Error::Throw(e.into()));
        }
        countdown(cx, left, values, end, what)?;
    }
    Ok(cap.promise)
}
