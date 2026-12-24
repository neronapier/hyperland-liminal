//! Iterators, their helpers and generators.
use super::*;
use crate::coroutine::Step;

impl Cx {
    pub(crate) fn init_iterator(&mut self) {
        let p = self.intr(Intr::IteratorProto);
        let c = self.constructor(
            "Iterator",
            0,
            |cx, a| {
                if !a.is_construct() || a.new_target == a.callee.into() {
                    return Err(cx.type_error("Abstract class Iterator not directly constructable"));
                }
                cx.create(a, Intr::IteratorProto, Kind::Ordinary)
                    .map(Into::into)
            },
            Intr::IteratorProto,
        );
        self.set_intr(Intr::Iterator, c);
        self.methods(
            c,
            &[
                ("from", 1, from),
                ("concat", 0, concat),
                ("zip", 1, zip),
                ("zipKeyed", 1, zip_keyed),
            ],
        );
        self.methods(
            p,
            &[
                ("@@iterator", 0, this_value),
                ("map", 1, |cx, a| with_function(cx, a, HelperKind::Map)),
                ("filter", 1, |cx, a| {
                    with_function(cx, a, HelperKind::Filter)
                }),
                ("flatMap", 1, |cx, a| {
                    with_function(cx, a, HelperKind::FlatMap)
                }),
                ("take", 1, |cx, a| with_limit(cx, a, HelperKind::Take)),
                ("drop", 1, |cx, a| with_limit(cx, a, HelperKind::Drop)),
                ("chunks", 1, |cx, a| with_size(cx, a, HelperKind::Chunks)),
                ("windows", 1, |cx, a| with_size(cx, a, HelperKind::Windows)),
                ("includes", 1, includes),
                ("join", 1, join),
                ("reduce", 1, reduce),
                ("toArray", 0, |cx, a| {
                    let it = this_iter(cx, a)?;
                    let r = cx.new_array(vec![]);
                    let (it, next) = cx.direct_iterator(it)?;
                    cx.iterate_direct(it, next, &mut |cx, v| {
                        cx.push_raw(r, v);
                        Ok(true)
                    })?;
                    Ok(r.into())
                }),
                ("forEach", 1, |cx, a| {
                    walk(cx, a, &mut |_, _, _| Ok(None))?;
                    Ok(Value::UNDEFINED)
                }),
                ("some", 1, |cx, a| {
                    let r = walk(cx, a, &mut |cx, _, r| {
                        Ok(cx.truthy(r).then_some(Value::TRUE))
                    })?;
                    Ok(r.unwrap_or(Value::FALSE))
                }),
                ("every", 1, |cx, a| {
                    let r = walk(cx, a, &mut |cx, _, r| {
                        Ok((!cx.truthy(r)).then_some(Value::FALSE))
                    })?;
                    Ok(r.unwrap_or(Value::TRUE))
                }),
                ("find", 1, |cx, a| {
                    let r = walk(cx, a, &mut |cx, v, r| Ok(cx.truthy(r).then_some(v)))?;
                    Ok(r.unwrap_or_default())
                }),
                ("@@dispose", 0, |cx, a| {
                    if let Some(m) = cx.get_method(a.this, PropKey::Str(atom::return_))? {
                        cx.call(m, a.this, &[])?;
                    }
                    Ok(Value::UNDEFINED)
                }),
            ],
        );
        // Not plain data, so that a subclass may assign to them.
        self.accessor(
            p,
            "@@toStringTag",
            |cx, _| Ok(cx.str_value("Iterator")),
            Some(|cx, a| weird_set(cx, a, PropKey::Sym(sym::to_string_tag))),
        );
        self.accessor(
            p,
            "constructor",
            |cx, _| Ok(cx.intr(Intr::Iterator).into()),
            Some(|cx, a| weird_set(cx, a, PropKey::Str(atom::constructor))),
        );

        let ap = self.intr(Intr::AsyncIteratorProto);
        self.methods(
            ap,
            &[
                ("@@asyncIterator", 0, this_value),
                ("@@asyncDispose", 0, async_dispose),
            ],
        );

        for (i, next, class) in [
            (
                Intr::ArrayIteratorProto,
                Some(Intr::ArrayIteratorNext),
                "Array Iterator",
            ),
            (
                Intr::MapIteratorProto,
                Some(Intr::MapIteratorNext),
                "Map Iterator",
            ),
            (
                Intr::SetIteratorProto,
                Some(Intr::SetIteratorNext),
                "Set Iterator",
            ),
            (
                Intr::StringIteratorProto,
                Some(Intr::StringIteratorNext),
                "String Iterator",
            ),
            (
                Intr::RegExpStringIteratorProto,
                None,
                "RegExp String Iterator",
            ),
        ] {
            let q = self.new_object_with_proto(Some(p));
            self.set_intr(i, q);
            let f: NativeFn = match i {
                Intr::ArrayIteratorProto => |cx, a| iter_next(cx, a, IterKind::Array),
                Intr::MapIteratorProto => |cx, a| iter_next(cx, a, IterKind::Map),
                Intr::SetIteratorProto => |cx, a| iter_next(cx, a, IterKind::Set),
                Intr::StringIteratorProto => |cx, a| iter_next(cx, a, IterKind::String),
                _ => |cx, a| cx.regexp_iter_next(a),
            };
            let f = self.method(q, "next", 0, f);
            if let Some(n) = next {
                self.set_intr(n, f);
            }
            self.tag(q, class);
        }
        let q = self.new_object_with_proto(Some(p));
        self.set_intr(Intr::IteratorHelperProto, q);
        self.methods(q, &[("next", 0, helper_next), ("return", 0, helper_return)]);
        self.tag(q, "Iterator Helper");
        let q = self.new_object_with_proto(Some(p));
        self.set_intr(Intr::WrapForIteratorProto, q);
        self.methods(q, &[("next", 0, wrap_next), ("return", 0, wrap_return)]);
        let q = self.new_object_with_proto(Some(ap));
        self.set_intr(Intr::AsyncFromSyncProto, q);
        self.methods(
            q,
            &[
                ("next", 1, |cx, a| from_sync(cx, a, Resume::Next)),
                ("return", 1, |cx, a| from_sync(cx, a, Resume::Return)),
                ("throw", 1, |cx, a| from_sync(cx, a, Resume::Throw)),
            ],
        );

        // Generators. Their prototypes already exist: the functions of generators point to them.
        let g = self.intr(Intr::GeneratorProto);
        self.change_proto(g, Some(p));
        let f = self.method(g, "next", 1, |cx, a| generator(cx, a, Resume::Next));
        self.set_intr(Intr::GeneratorNext, f);
        self.methods(
            g,
            &[
                ("return", 1, |cx, a| generator(cx, a, Resume::Return)),
                ("throw", 1, |cx, a| generator(cx, a, Resume::Throw)),
            ],
        );
        self.tag(g, "Generator");
        let g = self.intr(Intr::AsyncGeneratorProto);
        self.change_proto(g, Some(ap));
        self.methods(
            g,
            &[
                ("next", 1, |cx, a| {
                    cx.async_gen_request(a.this, Resume::Next, a.get(0))
                }),
                ("return", 1, |cx, a| {
                    cx.async_gen_request(a.this, Resume::Return, a.get(0))
                }),
                ("throw", 1, |cx, a| {
                    cx.async_gen_request(a.this, Resume::Throw, a.get(0))
                }),
            ],
        );
        self.tag(g, "AsyncGenerator");
    }
    fn helper(&mut self, o: Object) -> Option<&mut Helper> {
        match &mut self.om(o).kind {
            Kind::Helper(h) => Some(h),
            _ => None,
        }
    }
}

/// SetterThatIgnoresPrototypeProperties.
fn weird_set(cx: &mut Cx, a: &Args, key: PropKey) -> JsResult {
    let Some(o) = a.this.as_object() else {
        return Err(cx.type_error("The receiver is not an object"));
    };
    if o == cx.intr(Intr::IteratorProto) {
        return Err(cx.type_error("Cannot assign to this property of Iterator.prototype"));
    }
    if cx.get_own_property(o, key)?.is_none() {
        cx.create_data_or_throw(o, key, a.get(0))?;
    } else {
        cx.set(o, key, a.get(0))?;
    }
    Ok(Value::UNDEFINED)
}
fn async_dispose(cx: &mut Cx, a: &Args) -> JsResult {
    let p = cx.new_promise();
    let r = (|| {
        let Some(m) = cx.get_method(a.this, PropKey::Str(atom::return_))? else {
            return Ok(None);
        };
        let r = cx.call(m, a.this, &[])?;
        cx.promise_resolve_value(r).map(Some)
    })();
    match r {
        Ok(None) => cx.resolve_promise(p, Value::UNDEFINED),
        Ok(Some(q)) => {
            let done = cx.new_function("", 1, nothing);
            let cap = Capability {
                promise: p.into(),
                resolve: Value::UNDEFINED,
                reject: Value::UNDEFINED,
            };
            cx.perform_then(
                q,
                Reaction {
                    cap: Some(cap),
                    ok: Handler::Call(done.into()),
                    err: Handler::Default,
                },
            );
        }
        Err(e @ Error::Fatal(_)) => return Err(e),
        Err(e) => cx.reject_with(p, e),
    }
    Ok(p.into())
}
fn iter_next(cx: &mut Cx, a: &Args, kind: IterKind) -> JsResult {
    let o = match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Iter(i) if i.kind == kind) => o,
        _ => return Err(cx.wrong_this(a, "Iterator")),
    };
    let r = cx.iter_step(o)?;
    Ok(cx.iter_result(r.unwrap_or_default(), r.is_none()))
}
fn generator(cx: &mut Cx, a: &Args, how: Resume) -> JsResult {
    let g = match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Generator(_)) => o,
        _ => return Err(cx.wrong_this(a, "Generator")),
    };
    Ok(match cx.gen_step(g, how, a.get(0))? {
        Step::Yield(v) => cx.iter_result(v, false),
        Step::Raw(v) => v,
        Step::Done(v) => cx.iter_result(v, true),
    })
}

// --- Helpers.
const MAX_SAFE: f64 = 9007199254740991.0;
fn this_iter(cx: &mut Cx, a: &Args) -> JsResult {
    if a.this.is_object() {
        Ok(a.this)
    } else {
        Err(cx.wrong_this(a, "Iterator"))
    }
}
/// Bad arguments close the iterator that would have been used.
fn close_and_fail<T>(cx: &mut Cx, it: Value, e: Error) -> JsResult<T> {
    Err(cx.close_with(it, e))
}
fn with_function(cx: &mut Cx, a: &Args, kind: HelperKind) -> JsResult {
    let it = this_iter(cx, a)?;
    if let Err(e) = cx.need_function(a.get(0)) {
        return close_and_fail(cx, it, e);
    }
    let (it, next) = cx.direct_iterator(it)?;
    let h = cx.new_helper(kind, it, next, Intr::IteratorHelperProto);
    if let Some(x) = cx.helper(h) {
        x.func = a.get(0);
    }
    Ok(h.into())
}
fn with_limit(cx: &mut Cx, a: &Args, kind: HelperKind) -> JsResult {
    let it = this_iter(cx, a)?;
    let n = match cx.to_number(a.get(0)) {
        Ok(n) if n.is_nan() || n.trunc() < 0.0 || n.is_finite() && n > MAX_SAFE => {
            let e = cx.range_error("The limit must be a non-negative number");
            return close_and_fail(cx, it, e);
        }
        Ok(n) => n.trunc(),
        Err(e) => return close_and_fail(cx, it, e),
    };
    let (it, next) = cx.direct_iterator(it)?;
    let h = cx.new_helper(kind, it, next, Intr::IteratorHelperProto);
    if let Some(x) = cx.helper(h) {
        x.limit = n;
    }
    Ok(h.into())
}
/// `chunks` and `windows`: `limit` is the size, `func` the items so far and `inner` says if the last may be short.
fn with_size(cx: &mut Cx, a: &Args, kind: HelperKind) -> JsResult {
    let it = this_iter(cx, a)?;
    let n = a.get(0).as_number();
    let wrong = match n {
        Some(n) if n.is_finite() && n.fract() == 0.0 => (!(1.0..=4294967295.0).contains(&n))
            .then(|| cx.range_error("The size must be between 1 and 4294967295")),
        _ => Some(cx.type_error("The size must be an integer")),
    };
    if let Some(e) = wrong {
        return close_and_fail(cx, it, e);
    }
    let mut partial = kind == HelperKind::Chunks;
    if kind == HelperKind::Windows && !a.get(1).is_undefined() {
        let t = if a.get(1).is_string() {
            cx.to_rust_string(a.get(1))?
        } else {
            String::new()
        };
        partial = t == "allow-partial";
        if !partial && t != "only-full" {
            let e = cx.type_error("The second argument must be 'only-full' or 'allow-partial'");
            return close_and_fail(cx, it, e);
        }
    }
    let (it, next) = cx.direct_iterator(it)?;
    let items = cx.new_array(vec![]);
    let h = cx.new_helper(kind, it, next, Intr::IteratorHelperProto);
    if let Some(x) = cx.helper(h) {
        x.limit = n.unwrap_or(1.0);
        x.func = items.into();
        x.count = if partial { 1.0 } else { 0.0 };
    }
    Ok(h.into())
}
fn group_step(cx: &mut Cx, o: Object) -> JsResult<Option<Value>> {
    loop {
        cx.poll()?;
        let Some(h) = cx.helper(o) else {
            return Ok(None);
        };
        let (it, next, size, partial, windows) = (
            h.iter,
            h.next,
            h.limit,
            h.count == 1.0,
            h.kind == HelperKind::Windows,
        );
        let Some(items) = h.func.as_object() else {
            return Ok(None);
        };
        let Some(v) = cx.iter_next(it, next)? else {
            let n = cx.length_of(items)? as f64;
            if let Some(h) = cx.helper(o) {
                h.func = Value::UNDEFINED;
            }
            return Ok((partial && n > 0.0 && n < size).then(|| items.into()));
        };
        cx.root(v);
        let full = cx.length_of(items)? as f64 >= size;
        let items = if full && windows {
            let mut all = cx.list_from(items.into())?;
            all.remove(0);
            all.push(v);
            cx.new_array(all)
        } else {
            cx.push_raw(items, v);
            items
        };
        let full = cx.length_of(items)? as f64 >= size;
        let out = if full && windows {
            let all = cx.list_from(items.into())?;
            cx.new_array(all)
        } else {
            items
        };
        let kept = if full && !windows {
            cx.new_array(vec![])
        } else {
            items
        };
        if let Some(h) = cx.helper(o) {
            h.func = kept.into();
        }
        if full {
            return Ok(Some(out.into()));
        }
    }
}
fn includes(cx: &mut Cx, a: &Args) -> JsResult {
    let it = this_iter(cx, a)?;
    let skip = if a.get(1).is_undefined() {
        Some(0.0)
    } else {
        a.get(1).as_number()
    };
    let skip = match skip {
        Some(n) if n.is_infinite() || n.fract() == 0.0 => n,
        _ => {
            let e = cx.type_error("The number of skipped elements must be an integer");
            return close_and_fail(cx, it, e);
        }
    };
    if skip < 0.0 || skip.is_finite() && skip > MAX_SAFE {
        let e = cx.range_error("The number of skipped elements is out of range");
        return close_and_fail(cx, it, e);
    }
    let (it, next) = cx.direct_iterator(it)?;
    let (mut i, mut found) = (0.0, false);
    cx.iterate_direct(it, next, &mut |cx, v| {
        if i < skip {
            i += 1.0;
        } else {
            found = cx.same_value_zero(v, a.get(0));
        }
        Ok(!found)
    })?;
    Ok(found.into())
}
fn join(cx: &mut Cx, a: &Args) -> JsResult {
    let it = this_iter(cx, a)?;
    let sep = if a.get(0).is_undefined() {
        cx.string(",")
    } else {
        match cx.to_string(a.get(0)) {
            Ok(s) => s,
            Err(e) => return close_and_fail(cx, it, e),
        }
    };
    cx.root(sep);
    let (it, next) = cx.direct_iterator(it)?;
    // An array keeps the text so far alive.
    let keep = cx.new_array(vec![atom::empty.into()]);
    let mut first = true;
    cx.iterate_direct(it, next, &mut |cx, v| {
        let mut s = cx.item(keep, 0)?.as_string().unwrap_or(atom::empty);
        if !std::mem::take(&mut first) {
            s = cx.concat(s, sep)?;
            cx.root(s);
        }
        if !v.is_nullish() {
            let t = cx.to_string(v)?;
            s = cx.concat(s, t)?;
        }
        cx.put_raw(keep, PropKey::Index(0), s.into(), WEC);
        Ok(true)
    })?;
    cx.item(keep, 0)
}
/// Calls a function with each item until `f` gives an answer.
fn walk(
    cx: &mut Cx,
    a: &Args,
    f: &mut dyn FnMut(&mut Cx, Value, Value) -> JsResult<Option<Value>>,
) -> JsResult<Option<Value>> {
    let it = this_iter(cx, a)?;
    if let Err(e) = cx.need_function(a.get(0)) {
        return close_and_fail(cx, it, e);
    }
    let (it, next) = cx.direct_iterator(it)?;
    let mut i = 0.0;
    let mut out = None;
    cx.iterate_direct(it, next, &mut |cx, v| {
        let r = cx.call(a.get(0), Value::UNDEFINED, &[v, Value::number(i)])?;
        i += 1.0;
        out = f(cx, v, r)?;
        Ok(out.is_none())
    })?;
    Ok(out)
}
fn reduce(cx: &mut Cx, a: &Args) -> JsResult {
    let it = this_iter(cx, a)?;
    if let Err(e) = cx.need_function(a.get(0)) {
        return close_and_fail(cx, it, e);
    }
    let (it, next) = cx.direct_iterator(it)?;
    // An array keeps the accumulated value alive.
    let keep = cx.new_array(vec![a.get(1)]);
    let mut i = 0.0;
    let mut empty = a.len() < 2;
    cx.iterate_direct(it, next, &mut |cx, v| {
        let acc = cx.item(keep, 0)?;
        let r = if empty {
            v
        } else {
            cx.call(a.get(0), Value::UNDEFINED, &[acc, v, Value::number(i)])?
        };
        empty = false;
        cx.put_raw(keep, PropKey::Index(0), r, WEC);
        i += 1.0;
        Ok(true)
    })?;
    if empty {
        return Err(cx.type_error("Reduce of a done iterator with no initial value"));
    }
    cx.item(keep, 0)
}
/// GetIteratorFlattenable.
fn flattenable(cx: &mut Cx, v: Value, strings: bool) -> JsResult<(Value, Value)> {
    if !v.is_object() && !(strings && v.is_string()) {
        let d = cx.describe(v);
        return Err(cx.type_error(format!("{d} is not an object")));
    }
    let it = match cx.get_method(v, PropKey::Sym(sym::iterator))? {
        Some(m) => cx.call(m, v, &[])?,
        None => v,
    };
    if !it.is_object() {
        let d = cx.describe(it);
        return Err(cx.type_error(format!("{d} is not an object")));
    }
    cx.direct_iterator(it)
}
fn from(cx: &mut Cx, a: &Args) -> JsResult {
    let (it, next) = flattenable(cx, a.get(0), true)?;
    let c = cx.intr(Intr::Iterator).into();
    if cx.has_instance(c, it)? {
        return Ok(it);
    }
    Ok(cx
        .new_helper(HelperKind::Wrap, it, next, Intr::WrapForIteratorProto)
        .into())
}
fn concat(cx: &mut Cx, a: &Args) -> JsResult {
    let mut list = vec![];
    for &v in a.slice() {
        if !v.is_object() {
            let d = cx.describe(v);
            return Err(cx.type_error(format!("{d} is not an object")));
        }
        let Some(m) = cx.get_method(v, PropKey::Sym(sym::iterator))? else {
            let d = cx.describe(v);
            return Err(cx.type_error(format!("{d} is not iterable")));
        };
        cx.root(m);
        list.extend([v, m]);
    }
    let h = cx.new_helper(
        HelperKind::Concat,
        Value::UNDEFINED,
        Value::UNDEFINED,
        Intr::IteratorHelperProto,
    );
    if let Some(x) = cx.helper(h) {
        x.list = list;
    }
    Ok(h.into())
}
/// Closes several iterators from the last one, for an error that wins over theirs or not.
fn close_all(cx: &mut Cx, its: &[Value], mut e: Option<Error>) -> JsResult<()> {
    if let Some(Error::Throw(v)) = e {
        cx.root(v);
    }
    for &it in its.iter().rev() {
        match e {
            Some(x) => e = Some(cx.close_with(it, x)),
            None => e = cx.close_iterator(it).err(),
        }
    }
    e.map_or(Ok(()), Err)
}
fn zip_options(cx: &mut Cx, a: &Args) -> JsResult<(f64, Value)> {
    let o = a.get(1);
    if !o.is_object() && !o.is_undefined() {
        return Err(cx.type_error("The options must be an object"));
    }
    let mode = if o.is_undefined() {
        o
    } else {
        cx.get_v(o, PropKey::Str(atom::mode))?
    };
    let mode = if mode.is_undefined() {
        0.0
    } else {
        let t = if mode.is_string() {
            cx.to_rust_string(mode)?
        } else {
            String::new()
        };
        match t.as_str() {
            "shortest" => 0.0,
            "longest" => 1.0,
            "strict" => 2.0,
            _ => return Err(cx.type_error("The mode must be 'shortest', 'longest' or 'strict'")),
        }
    };
    let mut padding = Value::UNDEFINED;
    if mode == 1.0 && o.is_object() {
        let k = cx.key("padding");
        padding = cx.get_v(o, k)?;
        if !padding.is_undefined() && !padding.is_object() {
            return Err(cx.type_error("The padding must be an object"));
        }
    }
    Ok((mode, padding))
}
/// The state of `zip`: `list` has for each iterator itself, its `next` and its filling; `func`, the keys.
fn make_zip(cx: &mut Cx, mode: f64, list: Vec<Value>, keys: Value) -> JsResult {
    let h = cx.new_helper(
        HelperKind::Zip,
        Value::UNDEFINED,
        Value::UNDEFINED,
        Intr::IteratorHelperProto,
    );
    if let Some(x) = cx.helper(h) {
        x.list = list;
        x.limit = mode;
        x.func = keys;
    }
    Ok(h.into())
}
fn iters(list: &[Value]) -> Vec<Value> {
    list.iter()
        .step_by(3)
        .copied()
        .filter(|v| !v.is_undefined())
        .collect()
}
fn zip(cx: &mut Cx, a: &Args) -> JsResult {
    if !a.get(0).is_object() {
        return Err(cx.type_error("The argument of Iterator.zip must be an object"));
    }
    let (mode, padding) = zip_options(cx, a)?;
    let (outer, next) = cx.get_iterator(a.get(0))?;
    let mut list: Vec<Value> = vec![];
    loop {
        let r = match cx.iter_next(outer, next) {
            Ok(None) => break,
            Ok(Some(v)) => {
                cx.root(v);
                match flattenable(cx, v, false) {
                    Ok(p) => Ok(p),
                    Err(e) => Err((e, true)),
                }
            }
            Err(e) => Err((e, false)),
        };
        match r {
            Ok((it, next)) => {
                cx.root(it);
                cx.root(next);
                list.extend([it, next, Value::UNDEFINED]);
            }
            Err((e, open)) => {
                let mut all = iters(&list);
                if open {
                    all.insert(0, outer);
                }
                close_all(cx, &all, Some(e))?;
            }
        }
    }
    if padding.is_object() {
        let all = iters(&list);
        let r = (|| {
            let (it, next) = cx.get_iterator(padding)?;
            let mut open = true;
            for i in 0..all.len() {
                if open {
                    match cx.iter_next(it, next)? {
                        Some(v) => {
                            cx.root(v);
                            list[i * 3 + 2] = v;
                        }
                        None => open = false,
                    }
                }
            }
            if open { cx.close_iterator(it) } else { Ok(()) }
        })();
        if let Err(e) = r {
            close_all(cx, &all, Some(e))?;
        }
    }
    make_zip(cx, mode, list, Value::UNDEFINED)
}
fn zip_keyed(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(o) = a.get(0).as_object() else {
        return Err(cx.type_error("The argument of Iterator.zipKeyed must be an object"));
    };
    let (mode, padding) = zip_options(cx, a)?;
    let mut list: Vec<Value> = vec![];
    let mut keys = vec![];
    for k in cx.own_keys(o)? {
        let r = (|| {
            if cx
                .get_own_property(o, k)?
                .is_none_or(|d| d.enumerable != Some(true))
            {
                return Ok(None);
            }
            let v = cx.get(o, k)?;
            if v.is_undefined() {
                return Ok(None);
            }
            flattenable(cx, v, false).map(Some)
        })();
        match r {
            Ok(None) => {}
            Ok(Some((it, next))) => {
                cx.root(it);
                cx.root(next);
                list.extend([it, next, Value::UNDEFINED]);
                let k = cx.key_value(k);
                cx.root(k);
                keys.push(k);
            }
            Err(e) => {
                let all = iters(&list);
                close_all(cx, &all, Some(e))?;
            }
        }
    }
    if padding.is_object() {
        for (i, &k) in keys.iter().enumerate() {
            let k = cx.to_key(k)?;
            match cx.get_v(padding, k) {
                Ok(v) => {
                    cx.root(v);
                    list[i * 3 + 2] = v;
                }
                Err(e) => {
                    let all = iters(&list);
                    close_all(cx, &all, Some(e))?;
                }
            }
        }
    }
    let keys = cx.new_array(keys);
    make_zip(cx, mode, list, keys.into())
}

fn helper_this(cx: &mut Cx, a: &Args) -> JsResult<Object> {
    match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Helper(h) if !matches!(h.kind, HelperKind::Wrap | HelperKind::AsyncFromSync)) => {
            Ok(o)
        }
        _ => Err(cx.wrong_this(a, "Iterator Helper")),
    }
}
fn helper_next(cx: &mut Cx, a: &Args) -> JsResult {
    let o = helper_this(cx, a)?;
    let Some(h) = cx.helper(o) else {
        return Ok(Value::UNDEFINED);
    };
    if h.running {
        return Err(cx.type_error("Generator is already running"));
    }
    if h.done {
        return Ok(cx.iter_result(Value::UNDEFINED, true));
    }
    h.running = true;
    h.started = true;
    let r = helper_step(cx, o);
    if let Some(h) = cx.helper(o) {
        h.running = false;
        if !matches!(r, Ok(Some(_))) {
            h.done = true;
            h.list = vec![];
            h.inner = None;
        }
    }
    let r = r?;
    Ok(cx.iter_result(r.unwrap_or_default(), r.is_none()))
}
fn helper_step(cx: &mut Cx, o: Object) -> JsResult<Option<Value>> {
    loop {
        cx.poll()?;
        let Some(h) = cx.helper(o) else {
            return Ok(None);
        };
        let (kind, it, next, f, inner, count, limit) =
            (h.kind, h.iter, h.next, h.func, h.inner, h.count, h.limit);
        match kind {
            HelperKind::Zip => return zip_step(cx, o),
            HelperKind::Chunks | HelperKind::Windows => return group_step(cx, o),
            HelperKind::Concat => {
                let Some((it, next)) = inner else {
                    let at = count as usize * 2;
                    let Some((&v, &m)) = h.list.get(at).zip(h.list.get(at + 1)) else {
                        return Ok(None);
                    };
                    h.count += 1.0;
                    let it = cx.call(m, v, &[])?;
                    if !it.is_object() {
                        return Err(cx.type_error("The iterator is not an object"));
                    }
                    let pair = cx.direct_iterator(it)?;
                    if let Some(h) = cx.helper(o) {
                        h.inner = Some(pair);
                    }
                    continue;
                };
                if let Some(v) = cx.iter_next(it, next)? {
                    return Ok(Some(v));
                }
                if let Some(h) = cx.helper(o) {
                    h.inner = None;
                }
                continue;
            }
            HelperKind::FlatMap if inner.is_some() => {
                let Some((a, b)) = inner else { continue };
                match cx.iter_next(a, b) {
                    Ok(Some(v)) => return Ok(Some(v)),
                    Ok(None) => {
                        if let Some(h) = cx.helper(o) {
                            h.inner = None;
                        }
                        continue;
                    }
                    Err(e) => return Err(cx.close_with(it, e)),
                }
            }
            HelperKind::Take => {
                if count >= limit {
                    cx.close_iterator(it)?;
                    return Ok(None);
                }
                h.count += 1.0;
                return cx.iter_next(it, next);
            }
            HelperKind::Drop => {
                if count < limit {
                    h.count += 1.0;
                    // The value of what is dropped is not even read.
                    let r = cx.call(next, it, &[])?;
                    if !r.is_object() {
                        let d = cx.describe(r);
                        return Err(cx.type_error(format!("Iterator result {d} is not an object")));
                    }
                    let done = cx.get_v(r, PropKey::Str(atom::done))?;
                    if cx.truthy(done) {
                        return Ok(None);
                    }
                    continue;
                }
                return cx.iter_next(it, next);
            }
            _ => {}
        }
        let Some(v) = cx.iter_next(it, next)? else {
            return Ok(None);
        };
        cx.root(v);
        if let Some(h) = cx.helper(o) {
            h.count += 1.0;
        }
        let r = match cx.call(f, Value::UNDEFINED, &[v, Value::number(count)]) {
            Ok(r) => r,
            Err(e) => return Err(cx.close_with(it, e)),
        };
        match kind {
            HelperKind::Map => return Ok(Some(r)),
            HelperKind::Filter => {
                if cx.truthy(r) {
                    return Ok(Some(v));
                }
            }
            _ => match flattenable(cx, r, false) {
                Ok(p) => {
                    if let Some(h) = cx.helper(o) {
                        h.inner = Some(p);
                    }
                }
                Err(e) => return Err(cx.close_with(it, e)),
            },
        }
    }
}
fn zip_step(cx: &mut Cx, o: Object) -> JsResult<Option<Value>> {
    let Some(h) = cx.helper(o) else {
        return Ok(None);
    };
    let (n, mode, keys) = (h.list.len() / 3, h.limit, h.func);
    if n == 0 {
        return Ok(None);
    }
    let mut out = vec![];
    for i in 0..n {
        let Some(h) = cx.helper(o) else {
            return Ok(None);
        };
        let (it, next, fill) = (h.list[i * 3], h.list[i * 3 + 1], h.list[i * 3 + 2]);
        if it.is_undefined() {
            out.push(fill);
            continue;
        }
        let r = cx.iter_next(it, next);
        if !matches!(r, Ok(Some(_)))
            && let Some(h) = cx.helper(o)
        {
            h.list[i * 3] = Value::UNDEFINED;
        }
        let open = |cx: &mut Cx| cx.helper(o).map(|h| iters(&h.list)).unwrap_or_default();
        match r {
            Ok(Some(v)) => {
                cx.root(v);
                out.push(v);
            }
            Err(e) => {
                let all = open(cx);
                close_all(cx, &all, Some(e))?;
            }
            Ok(None) if mode == 0.0 => {
                let all = open(cx);
                close_all(cx, &all, None)?;
                return Ok(None);
            }
            Ok(None) if mode == 1.0 => {
                if open(cx).is_empty() {
                    return Ok(None);
                }
                out.push(fill);
            }
            Ok(None) => {
                // Strict: all of them have to end at once.
                let mut wrong = i != 0;
                if !wrong {
                    for k in 1..n {
                        let Some(h) = cx.helper(o) else {
                            return Ok(None);
                        };
                        let (it, next) = (h.list[k * 3], h.list[k * 3 + 1]);
                        let r = cx.iter_next(it, next);
                        if !matches!(r, Ok(Some(_)))
                            && let Some(h) = cx.helper(o)
                        {
                            h.list[k * 3] = Value::UNDEFINED;
                        }
                        match r {
                            Ok(None) => {}
                            Ok(Some(_)) => {
                                wrong = true;
                                break;
                            }
                            Err(e) => {
                                let all = open(cx);
                                close_all(cx, &all, Some(e))?;
                            }
                        }
                    }
                }
                if wrong {
                    let e = cx.type_error("The iterators have different lengths");
                    let all = open(cx);
                    close_all(cx, &all, Some(e))?;
                }
                return Ok(None);
            }
        }
    }
    if keys.is_undefined() {
        return Ok(Some(cx.new_array(out).into()));
    }
    let r = cx.new_object_with_proto(None);
    for (k, v) in cx.list_from(keys)?.into_iter().zip(out) {
        let k = cx.to_key(k)?;
        cx.create_data(r, k, v)?;
    }
    Ok(Some(r.into()))
}
fn helper_return(cx: &mut Cx, a: &Args) -> JsResult {
    let o = helper_this(cx, a)?;
    let Some(h) = cx.helper(o) else {
        return Ok(Value::UNDEFINED);
    };
    if h.running {
        return Err(cx.type_error("Generator is already running"));
    }
    if !h.done {
        h.done = true;
        // Before its first step it is not running: it is already over.
        h.running = h.started;
        let (kind, it, inner, started) = (h.kind, h.iter, h.inner.take(), h.started);
        let list = std::mem::take(&mut h.list);
        let r = match kind {
            HelperKind::Zip => close_all(cx, &iters(&list), None),
            HelperKind::Concat => inner
                .filter(|_| started)
                .map_or(Ok(()), |i| cx.close_iterator(i.0)),
            _ => match inner.map(|i| cx.close_iterator(i.0)) {
                Some(Err(e)) => Err(cx.close_with(it, e)),
                _ => cx.close_iterator(it),
            },
        };
        if let Some(h) = cx.helper(o) {
            h.running = false;
        }
        r?;
    }
    Ok(cx.iter_result(Value::UNDEFINED, true))
}
fn wrapped(cx: &mut Cx, a: &Args) -> JsResult<(Value, Value)> {
    match cx.kind_of(a.this) {
        Kind::Helper(h) if h.kind == HelperKind::Wrap => Ok((h.iter, h.next)),
        _ => Err(cx.wrong_this(a, "Wrap For Iterator")),
    }
}
fn wrap_next(cx: &mut Cx, a: &Args) -> JsResult {
    let (it, next) = wrapped(cx, a)?;
    cx.call(next, it, &[])
}
fn wrap_return(cx: &mut Cx, a: &Args) -> JsResult {
    let (it, _) = wrapped(cx, a)?;
    match cx.get_method(it, PropKey::Str(atom::return_))? {
        Some(m) => cx.call(m, it, &[]),
        None => Ok(cx.iter_result(Value::UNDEFINED, true)),
    }
}
/// The async view of a sync iterator.
fn from_sync(cx: &mut Cx, a: &Args, how: Resume) -> JsResult {
    let p = cx.new_promise();
    let (it, next) = match cx.kind_of(a.this) {
        Kind::Helper(h) => (h.iter, h.next),
        _ => return Ok(p.into()),
    };
    let r = (|| {
        let args = if a.is_empty() {
            &[][..]
        } else {
            &a.slice()[..1]
        };
        let r = match how {
            Resume::Next => cx.call(next, it, args)?,
            Resume::Return => match cx.get_method(it, PropKey::Str(atom::return_))? {
                None => {
                    let r = cx.iter_result(a.get(0), true);
                    cx.resolve_promise(p, r);
                    return Ok(());
                }
                Some(m) => cx.call(m, it, args)?,
            },
            Resume::Throw => match cx.get_method(it, PropKey::Str(atom::throw))? {
                None => {
                    cx.close_iterator(it)?;
                    return Err(cx.type_error("The iterator does not provide a 'throw' method"));
                }
                Some(m) => cx.call(m, it, args)?,
            },
        };
        if !r.is_object() {
            let d = cx.describe(r);
            return Err(cx.type_error(format!("Iterator result {d} is not an object")));
        }
        let done = cx.get_v(r, PropKey::Str(atom::done))?;
        let done = cx.truthy(done);
        let v = cx.get_v(r, PropKey::Str(atom::value))?;
        let closes = !done && how != Resume::Return;
        let q = match cx.promise_resolve_value(v) {
            Ok(q) => q,
            Err(e) if closes => return Err(cx.close_with(it, e)),
            Err(e) => return Err(e),
        };
        let ok = cx.new_function_with(
            "",
            1,
            |cx, a| {
                let done = cx.capture(a, 0) == Value::TRUE;
                Ok(cx.iter_result(a.get(0), done))
            },
            vec![done.into()],
        );
        let err = if closes {
            let f = cx.new_function_with(
                "",
                1,
                |cx, a| {
                    let it = cx.capture(a, 0);
                    Err(cx.close_with(it, Error::Throw(a.get(0))))
                },
                vec![it],
            );
            Handler::Call(f.into())
        } else {
            Handler::Default
        };
        let cap = Capability {
            promise: p.into(),
            resolve: Value::UNDEFINED,
            reject: Value::UNDEFINED,
        };
        cx.perform_then(
            q,
            Reaction {
                cap: Some(cap),
                ok: Handler::Call(ok.into()),
                err,
            },
        );
        Ok(())
    })();
    match r {
        Err(e @ Error::Fatal(_)) => return Err(e),
        Err(e) => cx.reject_with(p, e),
        Ok(()) => {}
    }
    Ok(p.into())
}
