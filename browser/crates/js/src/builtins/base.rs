//! `Object`, `Function`, `Symbol`, `Boolean` and the functions of the global object.
use super::*;
use crate::ast::FuncKind;
use crate::text::{Text, decode_wtf8};

impl Cx {
    pub(crate) fn init_base(&mut self) {
        let g = self.r().global;
        self.put_raw(
            g,
            PropKey::Str(atom::global_this),
            self.r().global_this.into(),
            WC,
        );
        for (n, v) in [
            (atom::undefined, Value::UNDEFINED),
            (atom::nan, Value::double(f64::NAN)),
            (atom::infinity, Value::double(f64::INFINITY)),
        ] {
            self.put_raw(g, PropKey::Str(n), v, 0);
        }
        let c = self.constructor("Object", 1, object, Intr::ObjectProto);
        self.set_intr(Intr::Object, c);
        self.methods(
            c,
            &[
                ("assign", 2, assign),
                ("getOwnPropertyDescriptor", 2, get_own_descriptor),
                ("getOwnPropertyDescriptors", 1, get_own_descriptors),
                ("getOwnPropertyNames", 1, get_own_names),
                ("getOwnPropertySymbols", 1, get_own_symbols),
                ("hasOwn", 2, has_own),
                ("is", 2, |cx, a| {
                    Ok(cx.same_value(a.get(0), a.get(1)).into())
                }),
                ("preventExtensions", 1, prevent_extensions),
                ("seal", 1, |cx, a| set_integrity(cx, a.get(0), false)),
                ("create", 2, create),
                ("defineProperties", 2, |cx, a| {
                    let Some(o) = a.get(0).as_object() else {
                        return Err(cx.type_error("Object.defineProperties called on non-object"));
                    };
                    define_all(cx, o, a.get(1))
                }),
                ("defineProperty", 3, define_property),
                ("freeze", 1, |cx, a| set_integrity(cx, a.get(0), true)),
                ("getPrototypeOf", 1, |cx, a| {
                    let o = cx.to_object(a.get(0))?;
                    Ok(cx.get_prototype_of(o)?.map_or(Value::NULL, Into::into))
                }),
                ("setPrototypeOf", 2, set_prototype_of),
                ("isExtensible", 1, |cx, a| match a.get(0).as_object() {
                    Some(o) => Ok(cx.is_extensible(o)?.into()),
                    None => Ok(Value::FALSE),
                }),
                ("isFrozen", 1, |cx, a| test_integrity(cx, a.get(0), true)),
                ("isSealed", 1, |cx, a| test_integrity(cx, a.get(0), false)),
                ("keys", 1, |cx, a| {
                    own_enumerable(cx, a.get(0), IterItem::Keys)
                }),
                ("entries", 1, |cx, a| {
                    own_enumerable(cx, a.get(0), IterItem::Entries)
                }),
                ("values", 1, |cx, a| {
                    own_enumerable(cx, a.get(0), IterItem::Values)
                }),
                ("fromEntries", 1, from_entries),
                ("groupBy", 2, group_by),
            ],
        );
        let p = self.intr(Intr::ObjectProto);
        self.methods(
            p,
            &[
                ("__defineGetter__", 2, |cx, a| define_legacy(cx, a, false)),
                ("__defineSetter__", 2, |cx, a| define_legacy(cx, a, true)),
                ("hasOwnProperty", 1, |cx, a| {
                    let k = cx.to_key(a.get(0))?;
                    let o = cx.to_object(a.this)?;
                    cx.has_own(o, k).map(Value::from)
                }),
                ("__lookupGetter__", 1, |cx, a| lookup_legacy(cx, a, false)),
                ("__lookupSetter__", 1, |cx, a| lookup_legacy(cx, a, true)),
                ("isPrototypeOf", 1, is_prototype_of),
                ("propertyIsEnumerable", 1, |cx, a| {
                    let k = cx.to_key(a.get(0))?;
                    let o = cx.to_object(a.this)?;
                    Ok(cx
                        .get_own_property(o, k)?
                        .is_some_and(|d| d.enumerable == Some(true))
                        .into())
                }),
            ],
        );
        let f = self.method(p, "toString", 0, object_to_string);
        self.set_intr(Intr::ObjectToString, f);
        self.methods(
            p,
            &[
                ("valueOf", 0, |cx, a| cx.to_object(a.this).map(Into::into)),
                ("toLocaleString", 0, |cx, a| {
                    cx.invoke(a.this, PropKey::Str(atom::to_string), &[])
                }),
            ],
        );
        self.accessor(p, "__proto__", get_proto, Some(set_proto));

        // Function.
        let c = self.constructor("Function", 1, function, Intr::FunctionProto);
        self.set_intr(Intr::Function, c);
        let p = self.intr(Intr::FunctionProto);
        self.methods(
            p,
            &[
                ("apply", 2, |cx, a| {
                    cx.need_function(a.this)?;
                    let v = a.get(1);
                    let args = if v.is_nullish() {
                        vec![]
                    } else {
                        cx.list_from(v)?
                    };
                    cx.call(a.this, a.get(0), &args)
                }),
                ("bind", 1, bind),
                ("call", 1, |cx, a| {
                    cx.need_function(a.this)?;
                    cx.call(a.this, a.get(0), a.rest(1))
                }),
                ("toString", 0, function_to_string),
            ],
        );
        for (name, flags) in [("call", FORWARD), ("apply", FORWARD | APPLY)] {
            let k = self.key(name);
            if let Some((l, _)) = self.find(p, k)
                && let Some(f) = self.load(p, l).as_object()
            {
                self.om(f).flags |= flags;
            }
        }
        let name = self.str_const("[Symbol.hasInstance]");
        let f = self.native(
            name,
            1,
            |cx, a| Ok(cx.has_instance(a.this, a.get(0))?.into()),
            0,
        );
        self.put_raw(p, PropKey::Sym(sym::has_instance), f.into(), 0);
        self.set_intr(Intr::HasInstance, f);
        let t = self.native(atom::empty.into(), 0, |cx, a| {
            // Old code asks a sloppy function who called it: nobody it may know.
            if let Kind::Closure(c) = cx.kind_of(a.this)
                && c.func.func().kind == FuncKind::Normal
                && !c.func.func().strict
                && !c.func.func().is_async
                && !c.func.func().generator
                && a.is_empty()
            {
                return Ok(Value::UNDEFINED);
            }
            Err(cx.type_error("'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them"))
        }, 0);
        for k in [atom::length, atom::name] {
            let v = self.get(t, PropKey::Str(k)).unwrap_or_default();
            self.put_raw(t, PropKey::Str(k), v, 0);
        }
        self.om(t).flags &= !EXTENSIBLE;
        self.set_intr(Intr::ThrowTypeError, t);
        for k in ["caller", "arguments"] {
            let k = self.key(k);
            self.put_accessor(p, k, t.into(), t.into(), C);
        }
        for (name, i, own, prefix) in [
            (
                "GeneratorFunction",
                Intr::GeneratorFunctionProto,
                Some(Intr::GeneratorProto),
                generator_function as NativeFn,
            ),
            (
                "AsyncGeneratorFunction",
                Intr::AsyncGeneratorFunctionProto,
                Some(Intr::AsyncGeneratorProto),
                async_generator_function,
            ),
            (
                "AsyncFunction",
                Intr::AsyncFunctionProto,
                None,
                async_function,
            ),
        ] {
            let proto = self.new_object_with_proto(Some(p));
            self.set_intr(i, proto);
            let ctor = self.hidden_constructor(name, 1, prefix, i);
            self.put_raw(proto, PropKey::Str(atom::constructor), ctor.into(), C);
            self.change_proto(ctor, Some(c));
            self.tag(proto, name);
            if let Some(g) = own {
                let g = self.intr(g);
                self.put_raw(proto, PropKey::Str(atom::prototype), g.into(), C);
                self.put_raw(g, PropKey::Str(atom::constructor), proto.into(), C);
            }
        }

        // Symbol.
        let c = self.constructor("Symbol", 0, symbol, Intr::SymbolProto);
        self.set_intr(Intr::Symbol, c);
        for (i, t) in sym::TEXTS.iter().enumerate() {
            let Some(name) = t.strip_prefix("Symbol.") else {
                continue;
            };
            let k = self.key(name);
            self.put_raw(c, k, Symbol::from_index(i as u32 + 1).into(), 0);
        }
        self.methods(c, &[("for", 1, symbol_for), ("keyFor", 1, symbol_key_for)]);
        let p = self.intr(Intr::SymbolProto);
        self.methods(
            p,
            &[
                ("toString", 0, |cx, a| {
                    let s = this_symbol(cx, a)?;
                    let d = cx.heap.syms[s].desc.unwrap_or(atom::empty);
                    let (l, r) = (cx.string("Symbol("), Heap::char_str(b')'));
                    let s = cx.concat(l, d)?;
                    Ok(cx.concat(s, r)?.into())
                }),
                ("valueOf", 0, |cx, a| this_symbol(cx, a).map(Into::into)),
            ],
        );
        self.getters(
            p,
            &[("description", |cx, a| {
                let s = this_symbol(cx, a)?;
                Ok(cx.heap.syms[s].desc.into())
            })],
        );
        let name = self.str_const("[Symbol.toPrimitive]");
        let f = self.native(name, 1, |cx, a| this_symbol(cx, a).map(Into::into), 0);
        self.put_raw(p, PropKey::Sym(sym::to_primitive), f.into(), C);
        self.tag(p, "Symbol");

        // Boolean.
        let p = self.intr(Intr::BooleanProto);
        self.om(p).kind = Kind::Primitive(Value::FALSE);
        self.constructor(
            "Boolean",
            1,
            |cx, a| {
                let b = Value::bool(cx.truthy(a.get(0)));
                if !a.is_construct() {
                    return Ok(b);
                }
                cx.create(a, Intr::BooleanProto, Kind::Primitive(b))
                    .map(Into::into)
            },
            Intr::BooleanProto,
        );
        self.methods(
            p,
            &[
                ("toString", 0, |cx, a| {
                    Ok(if this_bool(cx, a)? {
                        atom::true_
                    } else {
                        atom::false_
                    }
                    .into())
                }),
                ("valueOf", 0, |cx, a| this_bool(cx, a).map(Into::into)),
            ],
        );

        // Functions of the global object.
        let f = self.method(g, "eval", 1, |cx, a| cx.indirect_eval(a.get(0)));
        self.set_intr(Intr::Eval, f);
        self.methods(
            g,
            &[
                ("decodeURI", 1, |cx, a| decode(cx, a, b";/?:@&=+$,#")),
                ("decodeURIComponent", 1, |cx, a| decode(cx, a, b"")),
                ("encodeURI", 1, |cx, a| {
                    encode(cx, a, b";/?:@&=+$,#-_.!~*'()")
                }),
                ("encodeURIComponent", 1, |cx, a| encode(cx, a, b"-_.!~*'()")),
                ("escape", 1, escape),
                ("unescape", 1, unescape),
            ],
        );
    }
    /// A string of the library as a value.
    pub(crate) fn str_const(&mut self, s: &str) -> Value {
        self.heap.intern(s).into()
    }
}

fn object(cx: &mut Cx, a: &Args) -> JsResult {
    if a.is_construct() && a.new_target != a.callee.into() {
        return cx
            .create(a, Intr::ObjectProto, Kind::Ordinary)
            .map(Into::into);
    }
    if a.get(0).is_nullish() {
        return Ok(cx.new_object().into());
    }
    cx.to_object(a.get(0)).map(Into::into)
}
impl Cx {
    pub(crate) fn keys_array(&mut self, keys: Vec<PropKey>) -> JsResult {
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            self.poll()?;
            out.push(self.key_value(k));
        }
        Ok(self.new_array(out).into())
    }
}
fn assign(cx: &mut Cx, a: &Args) -> JsResult {
    let to = cx.to_object(a.get(0))?;
    cx.root(to);
    for &v in a.rest(1) {
        if v.is_nullish() {
            continue;
        }
        let from = cx.to_object(v)?;
        cx.root(from);
        for k in cx.own_keys(from)? {
            if cx.is_enumerable(from, k)? {
                let n = cx.tmp.len();
                let v = cx.get(from, k)?;
                cx.set(to, k, v)?;
                cx.tmp.truncate(n);
            }
        }
    }
    Ok(to.into())
}
fn get_own_descriptor(cx: &mut Cx, a: &Args) -> JsResult {
    let o = cx.to_object(a.get(0))?;
    let k = cx.to_key(a.get(1))?;
    Ok(match cx.get_own_property(o, k)? {
        Some(d) => cx.from_descriptor(&d),
        None => Value::UNDEFINED,
    })
}
fn get_own_descriptors(cx: &mut Cx, a: &Args) -> JsResult {
    let o = cx.to_object(a.get(0))?;
    let r = cx.new_object();
    for k in cx.own_keys(o)? {
        cx.poll()?;
        if let Some(d) = cx.get_own_property(o, k)? {
            let d = cx.from_descriptor(&d);
            cx.create_data(r, k, d)?;
        }
    }
    Ok(r.into())
}
fn keys_of(cx: &mut Cx, v: Value, symbols: bool) -> JsResult {
    let o = cx.to_object(v)?;
    let mut out = vec![];
    for k in cx.own_keys(o)? {
        cx.poll()?;
        if matches!(k, PropKey::Sym(_)) == symbols {
            out.push(cx.key_value(k));
        }
    }
    Ok(cx.new_array(out).into())
}
fn get_own_names(cx: &mut Cx, a: &Args) -> JsResult {
    keys_of(cx, a.get(0), false)
}
fn get_own_symbols(cx: &mut Cx, a: &Args) -> JsResult {
    keys_of(cx, a.get(0), true)
}
fn has_own(cx: &mut Cx, a: &Args) -> JsResult {
    let o = cx.to_object(a.get(0))?;
    let k = cx.to_key(a.get(1))?;
    cx.has_own(o, k).map(Value::from)
}
fn prevent_extensions(cx: &mut Cx, a: &Args) -> JsResult {
    if let Some(o) = a.get(0).as_object()
        && !cx.prevent_extensions(o)?
    {
        return Err(cx.type_error("Cannot prevent extensions"));
    }
    Ok(a.get(0))
}
fn set_integrity(cx: &mut Cx, v: Value, frozen: bool) -> JsResult {
    let Some(o) = v.as_object() else { return Ok(v) };
    if !cx.prevent_extensions(o)? {
        return Err(cx.type_error("Cannot prevent extensions"));
    }
    for k in cx.own_keys(o)? {
        cx.poll()?;
        let mut d = PropDesc {
            configurable: Some(false),
            ..Default::default()
        };
        if frozen {
            let Some(own) = cx.get_own_property(o, k)? else {
                continue;
            };
            if !own.is_accessor() {
                d.writable = Some(false);
            }
        }
        cx.define_or_throw(o, k, d)?;
    }
    Ok(v)
}
fn test_integrity(cx: &mut Cx, v: Value, frozen: bool) -> JsResult {
    let Some(o) = v.as_object() else {
        return Ok(Value::TRUE);
    };
    if cx.is_extensible(o)? {
        return Ok(Value::FALSE);
    }
    for k in cx.own_keys(o)? {
        cx.poll()?;
        if let Some(d) = cx.get_own_property(o, k)?
            && (d.configurable == Some(true) || frozen && d.is_data() && d.writable == Some(true))
        {
            return Ok(Value::FALSE);
        }
    }
    Ok(Value::TRUE)
}
fn create(cx: &mut Cx, a: &Args) -> JsResult {
    let p = a.get(0);
    if !p.is_object() && !p.is_null() {
        let d = cx.describe(p);
        return Err(cx.type_error(format!(
            "Object prototype may only be an Object or null: {d}"
        )));
    }
    let o = cx.new_object_with_proto(p.as_object());
    if a.get(1).is_undefined() {
        return Ok(o.into());
    }
    define_all(cx, o, a.get(1))
}
fn define_all(cx: &mut Cx, o: Object, props: Value) -> JsResult {
    let p = cx.to_object(props)?;
    cx.root(p);
    let mut all = vec![];
    for k in cx.own_keys(p)? {
        cx.poll()?;
        if cx
            .get_own_property(p, k)?
            .is_some_and(|d| d.enumerable == Some(true))
        {
            let v = cx.get(p, k)?;
            all.push((k, cx.to_descriptor(v)?));
        }
    }
    for (k, d) in all {
        cx.define_or_throw(o, k, d)?;
    }
    Ok(o.into())
}
fn define_property(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(o) = a.get(0).as_object() else {
        return Err(cx.type_error("Object.defineProperty called on non-object"));
    };
    let k = cx.to_key(a.get(1))?;
    let d = cx.to_descriptor(a.get(2))?;
    cx.define_or_throw(o, k, d)?;
    Ok(o.into())
}
fn set_prototype_of(cx: &mut Cx, a: &Args) -> JsResult {
    let (v, p) = (a.get(0), a.get(1));
    if v.is_nullish() {
        return Err(cx.type_error("Object.setPrototypeOf called on null or undefined"));
    }
    if !p.is_object() && !p.is_null() {
        let d = cx.describe(p);
        return Err(cx.type_error(format!(
            "Object prototype may only be an Object or null: {d}"
        )));
    }
    if let Some(o) = v.as_object()
        && !cx.set_prototype_of(o, p.as_object())?
    {
        return Err(cx.type_error(
            "Cannot set the prototype: the object is not extensible or it would make a cycle",
        ));
    }
    Ok(v)
}
fn own_enumerable(cx: &mut Cx, v: Value, item: IterItem) -> JsResult {
    let o = cx.to_object(v)?;
    cx.root(o);
    let mut out = vec![];
    for k in cx.own_keys(o)? {
        cx.poll()?;
        if matches!(k, PropKey::Sym(_)) {
            continue;
        }
        let on = if cx.has_flag(o, EXOTIC) {
            cx.get_own_property(o, k)?
                .is_some_and(|d| d.enumerable == Some(true))
        } else {
            cx.find(o, k).is_some_and(|(_, a)| a & E != 0)
        };
        if !on {
            continue;
        }
        out.push(match item {
            IterItem::Keys => cx.key_value(k),
            IterItem::Values => cx.get(o, k)?,
            IterItem::Entries => {
                let v = cx.get(o, k)?;
                let k = cx.key_value(k);
                cx.new_array(vec![k, v]).into()
            }
        });
        cx.root(out[out.len() - 1]);
    }
    Ok(cx.new_array(out).into())
}
/// The two halves of an entry.
pub(crate) fn entry(cx: &mut Cx, e: Value) -> JsResult<(Value, Value)> {
    let Some(o) = e.as_object() else {
        let d = cx.describe(e);
        return Err(cx.type_error(format!("Iterator value {d} is not an entry object")));
    };
    Ok((cx.get(o, PropKey::Index(0))?, cx.get(o, PropKey::Index(1))?))
}
fn from_entries(cx: &mut Cx, a: &Args) -> JsResult {
    if a.get(0).is_nullish() {
        let d = cx.describe(a.get(0));
        return Err(cx.type_error(format!("{d} is not iterable")));
    }
    let o = cx.new_object();
    cx.iterate(a.get(0), |cx, e| {
        let (k, v) = entry(cx, e)?;
        let k = cx.to_key(k)?;
        cx.create_data(o, k, v)?;
        Ok(true)
    })?;
    Ok(o.into())
}
/// Groups of `Object.groupBy` and `Map.groupBy`, in order.
pub(crate) fn groups(cx: &mut Cx, a: &Args, keys: bool) -> JsResult<Vec<(Value, Object)>> {
    if a.get(0).is_nullish() {
        let d = cx.describe(a.get(0));
        return Err(cx.type_error(format!("{d} is not iterable")));
    }
    cx.need_function(a.get(1))?;
    let mut index: FxMap<Value, usize> = FxMap::default();
    let mut out: Vec<(Value, Object)> = vec![];
    let mut i = 0usize;
    let keep = cx.new_array(vec![]);
    cx.iterate(a.get(0), |cx, v| {
        let k = cx.call(a.get(1), Value::UNDEFINED, &[v, Value::from(i)])?;
        i += 1;
        let k = if keys {
            let k = cx.to_key(k)?;
            cx.key_value(k)
        } else if k.as_number() == Some(0.0) {
            Value::int(0)
        } else {
            k
        };
        let norm = cx.map_key(k);
        let at = match index.get(&norm) {
            Some(&at) => at,
            None => {
                let g = cx.new_array(vec![]);
                for v in [k, norm, g.into()] {
                    cx.push_raw(keep, v);
                }
                out.push((k, g));
                index.insert(norm, out.len() - 1);
                out.len() - 1
            }
        };
        cx.push_raw(out[at].1, v);
        Ok(true)
    })?;
    Ok(out)
}
fn group_by(cx: &mut Cx, a: &Args) -> JsResult {
    let all = groups(cx, a, true)?;
    let o = cx.new_object_with_proto(None);
    for (k, g) in all {
        let k = cx.to_key(k)?;
        cx.create_data(o, k, g.into())?;
    }
    Ok(o.into())
}
fn define_legacy(cx: &mut Cx, a: &Args, set: bool) -> JsResult {
    let o = cx.to_object(a.this)?;
    cx.need_function(a.get(1))?;
    let mut d = PropDesc {
        enumerable: Some(true),
        configurable: Some(true),
        ..Default::default()
    };
    if set {
        d.set = Some(a.get(1))
    } else {
        d.get = Some(a.get(1))
    }
    let k = cx.to_key(a.get(0))?;
    cx.define_or_throw(o, k, d)?;
    Ok(Value::UNDEFINED)
}
fn lookup_legacy(cx: &mut Cx, a: &Args, set: bool) -> JsResult {
    let mut o = cx.to_object(a.this)?;
    let k = cx.to_key(a.get(0))?;
    loop {
        if let Some(d) = cx.get_own_property(o, k)? {
            return Ok(if set { d.set } else { d.get }.unwrap_or_default());
        }
        match cx.get_prototype_of(o)? {
            Some(p) => o = p,
            None => return Ok(Value::UNDEFINED),
        }
        cx.poll()?;
    }
}
fn is_prototype_of(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(mut v) = a.get(0).as_object() else {
        return Ok(Value::FALSE);
    };
    let o = cx.to_object(a.this)?;
    while let Some(p) = cx.get_prototype_of(v)? {
        if p == o {
            return Ok(Value::TRUE);
        }
        cx.poll()?;
        v = p;
    }
    Ok(Value::FALSE)
}
fn object_to_string(cx: &mut Cx, a: &Args) -> JsResult {
    if a.this.is_undefined() {
        return Ok(cx.str_value("[object Undefined]"));
    }
    if a.this.is_null() {
        return Ok(cx.str_value("[object Null]"));
    }
    let o = cx.to_object(a.this)?;
    let base = if is_array(cx, o.into())? {
        "Array"
    } else {
        match cx.kind(o) {
            Kind::Arguments(_) => "Arguments",
            Kind::Error(_) => "Error",
            Kind::Date(_) => "Date",
            Kind::RegExp(_) => "RegExp",
            Kind::Primitive(v) if v.is_string() => "String",
            Kind::Primitive(v) if v.is_number() => "Number",
            Kind::Primitive(v) if v.as_bool().is_some() => "Boolean",
            _ if cx.has_flag(o, CALLABLE) => "Function",
            _ => "Object",
        }
    };
    let t = cx.get(o, PropKey::Sym(sym::to_string_tag))?;
    let t = match t.as_string() {
        Some(t) => t,
        None => cx.string(base),
    };
    let (l, r) = (cx.string("[object "), Heap::char_str(b']'));
    let s = cx.concat(l, t)?;
    Ok(cx.concat(s, r)?.into())
}
/// IsArray: sees through proxies.
pub(crate) fn is_array(cx: &mut Cx, v: Value) -> JsResult<bool> {
    let Some(mut o) = v.as_object() else {
        return Ok(false);
    };
    loop {
        match cx.kind(o) {
            Kind::Array(_) => return Ok(true),
            Kind::Proxy(p) => match p.inner {
                Some((t, _)) => o = t,
                None => {
                    return Err(
                        cx.type_error("Cannot perform 'IsArray' on a proxy that has been revoked")
                    );
                }
            },
            _ => return Ok(false),
        }
    }
}
fn get_proto(cx: &mut Cx, a: &Args) -> JsResult {
    let o = cx.to_object(a.this)?;
    Ok(cx.get_prototype_of(o)?.map_or(Value::NULL, Into::into))
}
fn set_proto(cx: &mut Cx, a: &Args) -> JsResult {
    let (v, p) = (a.this, a.get(0));
    if v.is_nullish() {
        return Err(cx.type_error("Object.prototype.__proto__ called on null or undefined"));
    }
    if let Some(o) = v.as_object()
        && (p.is_object() || p.is_null())
        && !cx.set_prototype_of(o, p.as_object())?
    {
        return Err(cx.type_error(
            "Cannot set the prototype: the object is not extensible or it would make a cycle",
        ));
    }
    Ok(Value::UNDEFINED)
}

fn function(cx: &mut Cx, a: &Args) -> JsResult {
    cx.dynamic_function(a, "function", Intr::FunctionProto)
}
fn generator_function(cx: &mut Cx, a: &Args) -> JsResult {
    cx.dynamic_function(a, "function*", Intr::GeneratorFunctionProto)
}
fn async_generator_function(cx: &mut Cx, a: &Args) -> JsResult {
    cx.dynamic_function(a, "async function*", Intr::AsyncGeneratorFunctionProto)
}
fn async_function(cx: &mut Cx, a: &Args) -> JsResult {
    cx.dynamic_function(a, "async function", Intr::AsyncFunctionProto)
}
fn bind(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_function(a.this)?;
    let Some(target) = a.this.as_object() else {
        return Ok(Value::UNDEFINED);
    };
    let args = a.rest(1).to_vec();
    let n = args.len() as f64;
    let proto = cx.get_prototype_of(target)?;
    let flags = CALLABLE
        | if cx.has_flag(target, CONSTRUCTOR) {
            CONSTRUCTOR
        } else {
            0
        };
    let b = Bound {
        target,
        this: a.get(0),
        args,
    };
    let f = cx.new_kind(proto, Kind::Bound(Box::new(b)), flags);
    let mut len = 0.0;
    if cx
        .get_own_property(target, PropKey::Str(atom::length))?
        .is_some()
    {
        let l = cx.get(target, PropKey::Str(atom::length))?;
        if l.is_number() {
            len = (cx.to_integer(l)? - n).max(0.0);
        }
    }
    cx.add_prop(f, PropKey::Str(atom::length), Value::number(len), C);
    let name = cx
        .get(target, PropKey::Str(atom::name))?
        .as_string()
        .unwrap_or(atom::empty);
    let p = cx.string("bound ");
    let name = cx.concat(p, name)?;
    cx.add_prop(f, PropKey::Str(atom::name), name.into(), C);
    Ok(f.into())
}
fn function_to_string(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(o) = a.this.as_object().filter(|&o| cx.has_flag(o, CALLABLE)) else {
        return Err(cx.wrong_this(a, "Function"));
    };
    if let Kind::Closure(c) = cx.kind(o) {
        let f = c.func.func();
        let text = &c.func.ast.source.text;
        if f.kind != FuncKind::Top {
            let t = wtf8_text(
                text.get(f.start as usize..f.end as usize)
                    .unwrap_or_default(),
            );
            return Ok(cx.text_value(t));
        }
    }
    let n = match cx.find(o, PropKey::Str(atom::name)) {
        Some((l, 0..=7)) => cx
            .load(o, l)
            .as_string()
            .map(|s| cx.text(s).to_string())
            .unwrap_or_default(),
        _ => String::new(),
    };
    // It has to look like a method or an accessor of the language.
    let word = n
        .strip_prefix("get ")
        .or(n.strip_prefix("set "))
        .unwrap_or(&n);
    let fine = word.starts_with("[Symbol.")
        || word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    let n = if fine { n } else { String::new() };
    Ok(cx.str_value(&format!("function {n}() {{ [native code] }}")))
}
pub(crate) fn wtf8_text(s: &[u8]) -> Text {
    if s.is_ascii() {
        return Text::L(s.into());
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let (c, n) = decode_wtf8(s, i);
        crate::text::push_code_point(&mut out, c);
        i += n.max(1);
    }
    Text::from_units(&out)
}

fn symbol(cx: &mut Cx, a: &Args) -> JsResult {
    if a.is_construct() {
        return Err(cx.type_error("Symbol is not a constructor"));
    }
    let desc = if a.get(0).is_undefined() {
        None
    } else {
        Some(cx.to_string(a.get(0))?)
    };
    Ok(cx
        .heap
        .syms
        .alloc(SymCell {
            desc,
            kind: SymKind::Normal,
        })
        .into())
}
fn this_symbol(cx: &mut Cx, a: &Args) -> JsResult<Symbol> {
    if let Some(s) = a.this.as_symbol() {
        return Ok(s);
    }
    if let Kind::Primitive(v) = cx.kind_of(a.this)
        && let Some(s) = v.as_symbol()
    {
        return Ok(s);
    }
    Err(cx.wrong_this(a, "Symbol"))
}
fn symbol_for(cx: &mut Cx, a: &Args) -> JsResult {
    let s = cx.to_string(a.get(0))?;
    let s = cx.heap.atomize(s);
    if let Some(&v) = cx.heap.registry.get(&s) {
        return Ok(v.into());
    }
    let v = cx.heap.syms.alloc(SymCell {
        desc: Some(s),
        kind: SymKind::Registered,
    });
    cx.heap.registry.insert(s, v);
    Ok(v.into())
}
fn symbol_key_for(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(s) = a.get(0).as_symbol() else {
        let d = cx.describe(a.get(0));
        return Err(cx.type_error(format!("{d} is not a symbol")));
    };
    let c = &cx.heap.syms[s];
    Ok(if c.kind == SymKind::Registered {
        c.desc.into()
    } else {
        Value::UNDEFINED
    })
}
fn this_bool(cx: &mut Cx, a: &Args) -> JsResult<bool> {
    if let Some(b) = a.this.as_bool() {
        return Ok(b);
    }
    if let Kind::Primitive(v) = cx.kind_of(a.this)
        && let Some(b) = v.as_bool()
    {
        return Ok(b);
    }
    Err(cx.wrong_this(a, "Boolean"))
}

fn encode(cx: &mut Cx, a: &Args, keep: &[u8]) -> JsResult {
    let t = cx.to_text(a.get(0))?;
    let mut out = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        let (c, n) = t.code_point(i);
        i += n;
        if c < 128 && ((c as u8).is_ascii_alphanumeric() || keep.contains(&(c as u8))) {
            out.push(c as u8);
            continue;
        }
        let Some(c) = char::from_u32(c) else {
            return Err(cx.error(Intr::UriErrorProto, "URI malformed"));
        };
        for b in c.encode_utf8(&mut [0; 4]).bytes() {
            out.extend([b'%', hex(b >> 4), hex(b & 15)]);
        }
        if out.len() > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
    }
    Ok(cx.text_value(Text::L(out.into())))
}
fn hex(d: u8) -> u8 {
    b"0123456789ABCDEF"[d as usize & 15]
}
fn hex_at(t: &Text, i: usize, n: usize) -> Option<u32> {
    let mut v = 0;
    for k in i..i + n {
        v = v * 16 + char::from_u32(t.get(k)? as u32)?.to_digit(16)?;
    }
    Some(v)
}
fn decode(cx: &mut Cx, a: &Args, keep: &[u8]) -> JsResult {
    let t = cx.to_text(a.get(0))?;
    let mut out: Vec<u16> = Vec::with_capacity(t.len());
    let bad = |cx: &mut Cx| Err(cx.error(Intr::UriErrorProto, "URI malformed"));
    let byte = |i: usize| {
        (t.get(i) == Some(b'%' as u16))
            .then(|| hex_at(&t, i + 1, 2))
            .flatten()
    };
    let mut i = 0;
    while i < t.len() {
        if t.at(i) != b'%' as u16 {
            out.push(t.at(i));
            i += 1;
            continue;
        }
        let start = i;
        let Some(b) = byte(i) else { return bad(cx) };
        i += 3;
        if b < 128 {
            if keep.contains(&(b as u8)) {
                out.extend((start..i).map(|k| t.at(k)));
            } else {
                out.push(b as u16);
            }
            continue;
        }
        let n = match b {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return bad(cx),
        };
        let mut raw = [b as u8, 0, 0, 0];
        for r in raw.iter_mut().take(n).skip(1) {
            let Some(b) = byte(i) else { return bad(cx) };
            *r = b as u8;
            i += 3;
        }
        match std::str::from_utf8(&raw[..n]) {
            Ok(s) => out.extend(s.encode_utf16()),
            Err(_) => return bad(cx),
        }
    }
    Ok(cx.string_from_units(&out).into())
}
fn escape(cx: &mut Cx, a: &Args) -> JsResult {
    let t = cx.to_text(a.get(0))?;
    let mut out = Vec::with_capacity(t.len());
    for c in t.units() {
        match c {
            0..=127 if (c as u8).is_ascii_alphanumeric() || b"@*_+-./".contains(&(c as u8)) => {
                out.push(c as u8)
            }
            0..=255 => out.extend([b'%', hex(c as u8 >> 4), hex(c as u8 & 15)]),
            _ => out.extend(format!("%u{c:04X}").bytes()),
        }
        if out.len() > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
    }
    Ok(cx.text_value(Text::L(out.into())))
}
fn unescape(cx: &mut Cx, a: &Args) -> JsResult {
    let t = cx.to_text(a.get(0))?;
    let mut out: Vec<u16> = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        let c = t.at(i);
        if c == b'%' as u16 {
            if t.get(i + 1) == Some(b'u' as u16)
                && let Some(v) = hex_at(&t, i + 2, 4)
            {
                out.push(v as u16);
                i += 6;
                continue;
            }
            if let Some(v) = hex_at(&t, i + 1, 2) {
                out.push(v as u16);
                i += 3;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    Ok(cx.string_from_units(&out).into())
}
