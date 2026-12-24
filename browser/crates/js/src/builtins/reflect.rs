//! `Reflect` and `Proxy`.
use super::*;

impl Cx {
    pub(crate) fn init_reflect(&mut self) {
        let r = self.namespace("Reflect");
        self.methods(
            r,
            &[
                ("apply", 3, |cx, a| {
                    cx.need_function(a.get(0))?;
                    let args = cx.list_from(a.get(2))?;
                    cx.call(a.get(0), a.get(1), &args)
                }),
                ("construct", 2, construct),
                ("defineProperty", 3, |cx, a| {
                    let o = target(cx, a)?;
                    let k = cx.to_key(a.get(1))?;
                    let d = cx.to_descriptor(a.get(2))?;
                    Ok(cx.define_own_property(o, k, d)?.into())
                }),
                ("deleteProperty", 2, |cx, a| {
                    let o = target(cx, a)?;
                    let k = cx.to_key(a.get(1))?;
                    Ok(cx.delete_property(o, k)?.into())
                }),
                ("get", 2, |cx, a| {
                    let o = target(cx, a)?;
                    let k = cx.to_key(a.get(1))?;
                    let r = if a.len() > 2 { a.get(2) } else { o.into() };
                    cx.get_from(o, k, r)
                }),
                ("getOwnPropertyDescriptor", 2, |cx, a| {
                    let o = target(cx, a)?;
                    let k = cx.to_key(a.get(1))?;
                    Ok(match cx.get_own_property(o, k)? {
                        Some(d) => cx.from_descriptor(&d),
                        None => Value::UNDEFINED,
                    })
                }),
                ("getPrototypeOf", 1, |cx, a| {
                    let o = target(cx, a)?;
                    Ok(cx.get_prototype_of(o)?.map_or(Value::NULL, Into::into))
                }),
                ("has", 2, |cx, a| {
                    let o = target(cx, a)?;
                    let k = cx.to_key(a.get(1))?;
                    Ok(cx.has_property(o, k)?.into())
                }),
                ("isExtensible", 1, |cx, a| {
                    let o = target(cx, a)?;
                    Ok(cx.is_extensible(o)?.into())
                }),
                ("ownKeys", 1, |cx, a| {
                    let o = target(cx, a)?;
                    let keys = cx.own_keys(o)?;
                    let keys = keys.into_iter().map(|k| cx.key_value(k)).collect();
                    Ok(cx.new_array(keys).into())
                }),
                ("preventExtensions", 1, |cx, a| {
                    let o = target(cx, a)?;
                    Ok(cx.prevent_extensions(o)?.into())
                }),
                ("set", 3, |cx, a| {
                    let o = target(cx, a)?;
                    let k = cx.to_key(a.get(1))?;
                    let r = if a.len() > 3 { a.get(3) } else { o.into() };
                    Ok(cx.set_from(o, k, a.get(2), r)?.into())
                }),
                ("setPrototypeOf", 2, |cx, a| {
                    let o = target(cx, a)?;
                    let p = a.get(1);
                    if !p.is_object() && !p.is_null() {
                        return Err(cx.type_error("Object prototype may only be an Object or null"));
                    }
                    Ok(cx.set_prototype_of(o, p.as_object())?.into())
                }),
            ],
        );
        let name = self.str_const("Proxy");
        let p = self.native(name, 2, proxy, CONSTRUCTOR);
        self.method(p, "revocable", 2, revocable);
        let g = self.r().global;
        let k = self.key("Proxy");
        self.put_raw(g, k, p.into(), WC);
    }
}
fn target(cx: &mut Cx, a: &Args) -> JsResult<Object> {
    match a.get(0).as_object() {
        Some(o) => Ok(o),
        None => {
            let f = cx.function_name(a.callee);
            Err(cx.type_error(format!("Reflect.{f} called on non-object")))
        }
    }
}
fn construct(cx: &mut Cx, a: &Args) -> JsResult {
    let f = a.get(0);
    let nt = if a.len() > 2 { a.get(2) } else { f };
    for c in [f, nt] {
        if !cx.is_constructor(c) {
            let d = cx.describe(c);
            return Err(cx.type_error(format!("{d} is not a constructor")));
        }
    }
    let args = cx.list_from(a.get(1))?;
    cx.construct_as(f, &args, nt)
}
fn make(cx: &mut Cx, a: &Args) -> JsResult<Object> {
    let (Some(t), Some(h)) = (a.get(0).as_object(), a.get(1).as_object()) else {
        return Err(cx.type_error("Cannot create proxy with a non-object as target or handler"));
    };
    let flags = cx.o(t).flags & (CALLABLE | CONSTRUCTOR) | EXOTIC;
    Ok(cx.new_kind(
        None,
        Kind::Proxy(Box::new(ProxyData {
            inner: Some((t, h)),
        })),
        flags,
    ))
}
fn proxy(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Proxy")?;
    make(cx, a).map(Into::into)
}
fn revocable(cx: &mut Cx, a: &Args) -> JsResult {
    let p = make(cx, a)?;
    let revoke = cx.new_function_with(
        "",
        0,
        |cx, a| {
            let p = cx.capture(a, 0).as_object();
            cx.set_capture(a, 0, Value::NULL);
            if let Some(p) = p
                && let Kind::Proxy(d) = &mut cx.om(p).kind
            {
                d.inner = None;
            }
            Ok(Value::UNDEFINED)
        },
        vec![p.into()],
    );
    let r = cx.new_object();
    cx.put_raw(r, PropKey::Str(atom::proxy), p.into(), WEC);
    cx.put_raw(r, PropKey::Str(atom::revoke), revoke.into(), WEC);
    Ok(r.into())
}
