//! Promises and the queue of microtasks.
use crate::atoms::atom;
use crate::cx::*;
use crate::kinds::*;
use crate::value::*;

impl Cx {
    pub(crate) fn init_promise(&mut self) {}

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
                    [c.promise, c.resolve, c.reject].map(|v| self.root(v));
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
                [promise.into(), thenable, then].map(|v: Value| self.root(v));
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
