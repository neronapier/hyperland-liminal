//! The virtual machine.
use crate::bytecode::*;
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::value::*;
use std::rc::Rc;

/// A call in progress.
pub struct Frame {
    pub code: Rc<Code>,
    pub pc: u32,
    pub base: u32,
    pub env: Option<EnvId>,
    pub callee: Option<Object>,
    pub new_target: Value,
    /// Where the caller wants the result.
    pub to: R,
    pub flags: u8,
    pub realm: RealmId,
    pub args: Vec<Value>,
}
impl Frame {
    pub fn trace(&self, t: &mut Tracer) {
        t.code(&self.code.func);
        t.value(Value::env(self.env));
        t.value(self.callee.into());
        t.value(self.new_target);
        t.values(&self.args);
        t.realms.push(self.realm.0);
    }
}

impl Cx {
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
    fn call_with(&mut self, f: Value, this: Value, args: &[Value], new_target: Value) -> JsResult {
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
            _ => {
                let d = self.describe(f);
                Err(self.type_error(format!("{d} is not a function")))
            }
        }
    }
    pub(crate) fn call_native(&mut self, f: NativeFn, realm: RealmId, args: &Args) -> JsResult {
        let n = self.tmp.len();
        self.tmp.push(args.this);
        self.tmp.push(args.callee.into());
        self.tmp.extend_from_slice(args.slice());
        let here = std::mem::replace(&mut self.realm, realm);
        let r = f(self, args);
        self.realm = here;
        self.tmp.truncate(n);
        r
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
    pub(crate) fn resume_async(&mut self, _g: Object, _ok: bool, _v: Value) -> JsResult<()> {
        Ok(())
    }
}
