//! `Array`.
use super::base::is_array;
use super::*;
use crate::small::Items;
use crate::text::Text;
use std::cmp::Ordering;

const MAX_SAFE: u64 = (1 << 53) - 1;

impl Cx {
    pub(crate) fn init_array(&mut self) {
        let old = self.intr(Intr::ArrayProto);
        self.om(old).kind = Kind::Array(0);
        let shape = self.heap.root_shape(Some(old));
        self.r_mut().shapes[1] = shape;
        let c = self.constructor("Array", 1, array, Intr::ArrayProto);
        self.set_intr(Intr::Array, c);
        self.add_species(c);
        self.methods(
            c,
            &[
                ("isArray", 1, |cx, a| Ok(is_array(cx, a.get(0))?.into())),
                ("from", 1, from),
                ("fromAsync", 1, from_async),
                ("of", 0, of),
            ],
        );
        let p = old;
        self.methods(
            p,
            &[
                ("at", 1, at),
                ("concat", 1, concat),
                ("copyWithin", 2, copy_within),
                ("fill", 1, fill),
                ("find", 1, |cx, a| find(cx, a, false, false)),
                ("findIndex", 1, |cx, a| find(cx, a, false, true)),
                ("findLast", 1, |cx, a| find(cx, a, true, false)),
                ("findLastIndex", 1, |cx, a| find(cx, a, true, true)),
                ("lastIndexOf", 1, last_index_of),
                ("pop", 0, pop),
                ("push", 1, push),
                ("reverse", 0, reverse),
                ("shift", 0, shift),
                ("unshift", 1, unshift),
                ("slice", 2, slice),
                ("sort", 1, sort),
                ("splice", 2, splice),
                ("includes", 1, includes),
                ("indexOf", 1, index_of),
                ("join", 1, |cx, a| {
                    let o = this(cx, a)?;
                    let sep = a.get(0);
                    let n = cx.length_of(o)?;
                    let sep = if sep.is_undefined() {
                        ",".into()
                    } else {
                        cx.to_text(sep)?
                    };
                    join(cx, o, n, sep, None)
                }),
                ("keys", 0, |cx, a| iterator(cx, a, IterItem::Keys)),
                ("entries", 0, |cx, a| iterator(cx, a, IterItem::Entries)),
                ("forEach", 1, for_each),
                ("filter", 1, filter),
                ("flat", 0, flat),
                ("flatMap", 1, flat_map),
                ("map", 1, map),
                ("every", 1, every),
                ("some", 1, some),
                ("reduce", 1, |cx, a| reduce(cx, a, false)),
                ("reduceRight", 1, |cx, a| reduce(cx, a, true)),
                ("toReversed", 0, to_reversed),
                ("toSorted", 1, to_sorted),
                ("toSpliced", 2, to_spliced),
                ("with", 2, with),
                ("toLocaleString", 0, |cx, a| {
                    let o = this(cx, a)?;
                    let n = cx.length_of(o)?;
                    join(cx, o, n, ",".into(), Some([a.get(0), a.get(1)]))
                }),
            ],
        );
        let f = self.method(p, "toString", 0, to_string);
        self.set_intr(Intr::ArrayToString, f);
        let f = self.method(p, "values", 0, |cx, a| iterator(cx, a, IterItem::Values));
        self.set_intr(Intr::ArrayValues, f);
        self.put_raw(p, PropKey::Sym(sym::iterator), f.into(), WC);
        let u = self.new_object_with_proto(None);
        for n in [
            "at",
            "copyWithin",
            "entries",
            "fill",
            "find",
            "findIndex",
            "findLast",
            "findLastIndex",
            "flat",
            "flatMap",
            "includes",
            "keys",
            "toReversed",
            "toSorted",
            "toSpliced",
            "values",
        ] {
            self.put(u, n, true);
        }
        self.put_raw(p, PropKey::Sym(sym::unscopables), u.into(), C);
    }

    /// The items of an array when they are all there, in one piece, and nothing watches it.
    pub(crate) fn packed(&self, o: Object) -> Option<&Items> {
        let ObjCell {
            kind: Kind::Array(n),
            elems: Elems::Dense(d),
            flags,
            ..
        } = self.o(o)
        else {
            return None;
        };
        (flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) == EXTENSIBLE
            && d.len() == *n as usize
            && !d.iter().any(|v| v.is_hole()))
        .then_some(d)
    }
    /// The same, with holes perhaps, which nothing in the prototypes fills: they move and are copied as the rest.
    fn dense(&self, o: Object) -> Option<&Items> {
        let ObjCell {
            kind: Kind::Array(n),
            elems: Elems::Dense(d),
            flags,
            ..
        } = self.o(o)
        else {
            return None;
        };
        (flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) == EXTENSIBLE
            && d.len() == *n as usize
            && self.plain_protos(o))
        .then_some(d)
    }
    /// To change it. The caller keeps the length right with `packed_len`.
    fn dense_mut(&mut self, o: Object) -> Option<&mut Items> {
        self.dense(o)?;
        match &mut self.om(o).elems {
            Elems::Dense(d) => Some(d),
            _ => None,
        }
    }
    fn packed_len(&mut self, o: Object) {
        if let ObjCell {
            kind: Kind::Array(n),
            elems: Elems::Dense(d),
            ..
        } = self.om(o)
        {
            *n = d.len() as u32;
        }
    }
    #[inline]
    pub(crate) fn item(&mut self, o: Object, i: u64) -> JsResult {
        if let ObjCell {
            elems: Elems::Dense(d),
            flags,
            ..
        } = self.o(o)
            && flags & EXOTIC == 0
            && let Some(v) = d.get(i as usize)
            && !v.is_hole()
        {
            return Ok(*v);
        }
        self.get_index(o, i)
    }
    /// The item, or nothing if it does not exist.
    fn item_if(&mut self, o: Object, i: u64) -> JsResult<Option<Value>> {
        if let ObjCell {
            elems: Elems::Dense(d),
            flags,
            ..
        } = self.o(o)
            && flags & EXOTIC == 0
            && let Some(v) = d.get(i as usize)
            && !v.is_hole()
        {
            return Ok(Some(*v));
        }
        let k = self.index_key(i);
        if !self.has_property(o, k)? {
            return Ok(None);
        }
        self.get(o, k).map(Some)
    }
    /// How many items a method goes over: those of a typed array do not ask for `length`.
    fn count(&mut self, a: &Args, o: Object) -> JsResult<u64> {
        if a.typed {
            Ok(self.typed_len(o).unwrap_or(0) as u64)
        } else {
            self.length_of(o)
        }
    }
    fn put_item(&mut self, o: Object, i: u64, v: Value) -> JsResult<()> {
        let k = self.index_key(i);
        self.set(o, k, v)
    }
    fn delete_item(&mut self, o: Object, i: u64) -> JsResult<()> {
        let k = self.index_key(i);
        if self.delete_property(o, k)? {
            return Ok(());
        }
        Err(self.type_error(format!("Cannot delete property '{i}' of an object")))
    }
    fn put_length(&mut self, o: Object, n: u64) -> JsResult<()> {
        self.set(o, PropKey::Str(atom::length), Value::number(n as f64))
    }
    fn array_with_length(&mut self, n: u64) -> JsResult<Object> {
        if n > u32::MAX as u64 {
            return Err(self.range_error("Invalid array length"));
        }
        let a = self.new_array(vec![]);
        self.set_array_length(a, n as u32);
        Ok(a)
    }
    /// ArraySpeciesCreate. The second value: whether it is a plain new array.
    fn array_like(&mut self, o: Object, n: u64) -> JsResult<(Object, bool)> {
        let mut c = Value::UNDEFINED;
        if is_array(self, o.into())? {
            c = self.get(o, PropKey::Str(atom::constructor))?;
            if let Some(f) = c.as_object() {
                if self.is_constructor(c) {
                    let r = self.realm_of(f)?;
                    if r != self.realm
                        && self.realms[r.0 as usize].intr.get(Intr::Array as usize) == Some(&f)
                    {
                        c = Value::UNDEFINED;
                    }
                }
                if c.is_object() {
                    c = self.get(f, PropKey::Sym(sym::species))?;
                    if c.is_null() {
                        c = Value::UNDEFINED;
                    }
                }
            }
        }
        if c.is_undefined() || c == self.intr(Intr::Array).into() {
            return Ok((self.array_with_length(n)?, true));
        }
        if !self.is_constructor(c) {
            return Err(self.type_error("Symbol.species is not a constructor"));
        }
        let r = self.construct(c, &[Value::number(n as f64)])?;
        r.as_object()
            .map(|o| (o, false))
            .ok_or(Error::Fatal(Fatal::Interrupted))
    }
    /// The comparison of `sort` with the function of a script.
    pub(crate) fn sort_by_function(&mut self, v: &mut [Value], f: Value) -> JsResult<()> {
        // Always asked in this order, like other engines: there are functions that only say one of the two.
        tim_sort(v, &mut |later, before| {
            let n = self.tmp.len();
            let r = self.call(f, Value::UNDEFINED, &[later, before])?;
            let r = match r.as_int() {
                Some(i) => i as f64,
                None => self.to_number(r)?,
            };
            self.tmp.truncate(n);
            Ok(r < 0.0)
        })
    }
}

/// Whether the first one, which comes later in the list, has to go before the second one.
type Before<'a> = dyn FnMut(Value, Value) -> JsResult<bool> + 'a;

/// How many of the first ones say yes, when those that do are together. Cheap if they are few.
fn gallop(n: usize, says: &mut dyn FnMut(usize) -> JsResult<bool>) -> JsResult<usize> {
    let (mut lo, mut step) = (0, 1);
    while lo + step <= n && says(lo + step - 1)? {
        lo += step;
        step *= 2;
    }
    let mut hi = (lo + step - 1).min(n);
    while lo < hi {
        let m = lo + (hi - lo) / 2;
        if says(m)? {
            lo = m + 1;
        } else {
            hi = m;
        }
    }
    Ok(lo)
}
/// The stable sort of Tim Peters, whose comparison may throw or make no sense: it uses what is already in order.
fn tim_sort(v: &mut [Value], before: &mut Before) -> JsResult<()> {
    let mut least = v.len();
    let mut odd = 0;
    while least >= 64 {
        odd |= least & 1;
        least /= 2;
    }
    least += odd;
    // Where the pieces in order start.
    let mut runs: Vec<usize> = vec![];
    let mut at = 0;
    while at < v.len() {
        let rest = &mut v[at..];
        let mut n = 1;
        if rest.len() > 1 {
            let down = before(rest[1], rest[0])?;
            n = 2;
            while n < rest.len() && before(rest[n], rest[n - 1])? == down {
                n += 1;
            }
            if down {
                rest[..n].reverse();
            }
        }
        for i in n..least.min(rest.len()) {
            let x = rest[i];
            let (mut lo, mut hi) = (0, i);
            while lo < hi {
                let m = lo + (hi - lo) / 2;
                if before(x, rest[m])? {
                    hi = m;
                } else {
                    lo = m + 1;
                }
            }
            rest[lo..=i].rotate_right(1);
            n = i + 1;
        }
        runs.push(at);
        at += n;
        // Pieces of similar sizes are joined.
        while let [.., b, c] = runs[..] {
            let last = at - c;
            let a = runs.len().checked_sub(3).map(|i| b - runs[i]);
            let older = runs.len().checked_sub(4).map(|i| runs[i + 1] - runs[i]);
            let small = a.is_some_and(|a| a <= c - b + last);
            if small && a.is_some_and(|a| a < last) {
                merge(v, runs[runs.len() - 3], b, c, before)?;
                runs.remove(runs.len() - 2);
            } else if small
                || c - b <= last
                || older.is_some_and(|o| a.is_some_and(|a| o <= a + c - b))
            {
                merge(v, b, c, at, before)?;
                runs.pop();
            } else {
                break;
            }
        }
    }
    while let [.., b, c] = runs[..] {
        merge(v, b, c, v.len(), before)?;
        runs.pop();
    }
    Ok(())
}
/// Joins two pieces in order that are together.
fn merge(
    v: &mut [Value],
    from: usize,
    mid: usize,
    end: usize,
    before: &mut Before,
) -> JsResult<()> {
    // What is already in its place.
    let first = v[mid];
    let from = from + gallop(mid - from, &mut |i| Ok(!before(first, v[from + i])?))?;
    if from == mid {
        return Ok(());
    }
    let last = v[mid - 1];
    let end = end - gallop(end - mid, &mut |i| Ok(!before(v[end - 1 - i], last)?))?;
    let left = v[from..mid].to_vec();
    let (mut i, mut j, mut to) = (0, mid, from);
    // How many in a row of one side make it worth looking further at once.
    let mut enough = 7;
    'all: while i < left.len() && j < end {
        let (mut a, mut b) = (0, 0);
        while a < enough && b < enough {
            if before(v[j], left[i])? {
                v[to] = v[j];
                j += 1;
                (a, b) = (0, b + 1);
            } else {
                v[to] = left[i];
                i += 1;
                (a, b) = (a + 1, 0);
            }
            to += 1;
            if i == left.len() || j == end {
                break 'all;
            }
        }
        loop {
            let y = v[j];
            let n = gallop(left.len() - i, &mut |k| Ok(!before(y, left[i + k])?))?;
            v[to..to + n].copy_from_slice(&left[i..i + n]);
            (i, to) = (i + n, to + n);
            if i == left.len() {
                break 'all;
            }
            let x = left[i];
            let m = gallop(end - j, &mut |k| before(v[j + k], x))?;
            v.copy_within(j..j + m, to);
            (j, to) = (j + m, to + m);
            if j == end {
                break 'all;
            }
            if n < 7 && m < 7 {
                enough += 2;
                break;
            }
            enough = (enough - 1).max(1);
        }
    }
    v[to..to + left.len() - i].copy_from_slice(&left[i..]);
    Ok(())
}

fn sort_items(cx: &mut Cx, mut v: Vec<Value>, f: Value) -> JsResult<Vec<Value>> {
    let all = v.len();
    v.retain(|x| !x.is_undefined());
    let undefined = all - v.len();
    // While comparing, the script may take them out of the array.
    let keep = v.clone();
    cx.new_array(keep);
    if !f.is_undefined() {
        cx.sort_by_function(&mut v, f)?;
    } else {
        let mut keys: Vec<(Text, Value)> = Vec::with_capacity(v.len());
        for &x in &v {
            let n = cx.tmp.len();
            keys.push((cx.to_text(x)?, x));
            cx.tmp.truncate(n);
        }
        keys.sort_by(|a, b| a.0.cmp(&b.0));
        v = keys.into_iter().map(|k| k.1).collect();
    }
    v.resize(v.len() + undefined, Value::UNDEFINED);
    Ok(v)
}

fn this(cx: &mut Cx, a: &Args) -> JsResult<Object> {
    let o = cx.to_object(a.this)?;
    cx.root(o);
    Ok(o)
}
fn array(cx: &mut Cx, a: &Args) -> JsResult {
    let nt = a.new_target.as_object().unwrap_or(a.callee);
    let proto = if nt == a.callee {
        cx.intr(Intr::ArrayProto)
    } else {
        cx.proto_from(nt, Intr::ArrayProto)?
    };
    let o = if a.len() == 1 && a.get(0).is_number() {
        let f = a.get(0).as_number().unwrap_or(-1.0);
        if f as u32 as f64 != f {
            return Err(cx.range_error("Invalid array length"));
        }
        cx.array_with_length(f as u64)?
    } else {
        cx.new_array(a.slice().to_vec())
    };
    if proto != cx.intr(Intr::ArrayProto) {
        cx.change_proto(o, Some(proto));
    }
    Ok(o.into())
}
fn construct_or_array(cx: &mut Cx, c: Value, n: Option<u64>) -> JsResult<Object> {
    if !cx.is_constructor(c) || c == cx.intr(Intr::Array).into() {
        return cx.array_with_length(n.unwrap_or(0));
    }
    let r = match n {
        Some(n) => cx.construct(c, &[Value::number(n as f64)])?,
        None => cx.construct(c, &[])?,
    };
    cx.to_object(r)
}
fn from(cx: &mut Cx, a: &Args) -> JsResult {
    let (items, f, t) = (a.get(0), a.get(1), a.get(2));
    let mapping = !f.is_undefined();
    if mapping {
        cx.need_function(f)?;
    }
    if items.is_nullish() {
        let d = cx.describe(items);
        return Err(cx.type_error(format!("{d} is not iterable")));
    }
    if let Some(m) = cx.get_method(items, PropKey::Sym(sym::iterator))? {
        let r = construct_or_array(cx, a.this, None)?;
        let (it, next) = cx.iterator_from(items, m)?;
        let mut i = 0u64;
        cx.iterate_direct(it, next, &mut |cx, v| {
            let v = if mapping {
                cx.call(f, t, &[v, Value::number(i as f64)])?
            } else {
                v
            };
            let k = cx.index_key(i);
            cx.create_data_or_throw(r, k, v)?;
            i += 1;
            Ok(true)
        })?;
        cx.put_length(r, i)?;
        return Ok(r.into());
    }
    let o = cx.to_object(items)?;
    cx.root(o);
    let n = cx.length_of(o)?;
    let r = construct_or_array(cx, a.this, Some(n))?;
    for i in 0..n {
        cx.poll()?;
        let top = cx.tmp.len();
        let mut v = cx.item(o, i)?;
        if mapping {
            v = cx.call(f, t, &[v, Value::number(i as f64)])?;
        }
        let k = cx.index_key(i);
        cx.create_data_or_throw(r, k, v)?;
        cx.tmp.truncate(top);
    }
    cx.put_length(r, n)?;
    Ok(r.into())
}
/// The body of `fromAsync`, which is the simplest way to write it: with its own language.
const FROM_ASYNC: &str = "(async function fromAsync(C, items, f, t, isCtor, asyncIt, syncIt, define, TypeError, call, isObj) {
  'use strict';
  if (f !== undefined && typeof f !== 'function') throw new TypeError(String(f) + ' is not a function');
  let m = items[asyncIt], sync = false;
  if (m === undefined || m === null) { m = items[syncIt]; sync = true; }
  let i = 0, r;
  if (m !== undefined && m !== null) {
    if (typeof m !== 'function') throw new TypeError('the iterator method is not a function');
    r = isCtor(C) ? new C() : [];
    const it = { __proto__: null, [asyncIt]: sync ? undefined : () => call(m, items), [syncIt]: () => call(m, items) };
    for await (const x of it) {
      let v = x;
      if (f !== undefined) v = await call(f, t, v, i);
      define(r, i, v);
      i++;
    }
  } else {
    const o = isObj(items);
    const n = call(define, null, o);
    r = isCtor(C) ? new C(n) : define(n);
    for (; i < n; i++) {
      let v = await o[i];
      if (f !== undefined) v = await call(f, t, v, i);
      define(r, i, v);
    }
  }
  r.length = i;
  return r;
})";
fn from_async(cx: &mut Cx, a: &Args) -> JsResult {
    let src = crate::ast::Source {
        name: "fromAsync".into(),
        text: FROM_ASYNC.into(),
        first_line: 1,
        base: None,
    };
    let src = std::rc::Rc::new(src);
    let f = cx.parse(&src, crate::ast::Goal::Function, &Default::default())?;
    let f = cx.run_code(f, None)?;
    let is_ctor = cx.new_function("", 1, |cx, a| Ok(cx.is_constructor(a.get(0)).into()));
    // One argument: the length of an object, or an array of that length. Three: defines an item.
    let define = cx.new_function("", 3, |cx, a| {
        let Some(o) = a.get(0).as_object() else {
            let n = a.get(0).as_number().unwrap_or(0.0) as u64;
            return cx.array_with_length(n).map(Into::into);
        };
        if a.len() == 1 {
            return Ok(Value::number(cx.length_of(o)? as f64));
        }
        let k = cx.to_key(a.get(1))?;
        cx.create_data_or_throw(o, k, a.get(2))?;
        Ok(Value::UNDEFINED)
    });
    let call = cx.new_function("", 2, |cx, a| cx.call(a.get(0), a.get(1), a.rest(2)));
    let to_obj = cx.new_function("", 1, |cx, a| cx.to_object(a.get(0)).map(Into::into));
    let te = cx.intr(Intr::TypeErrorProto);
    let te = cx.get(te, PropKey::Str(atom::constructor))?;
    let args = [
        a.this,
        a.get(0),
        a.get(1),
        a.get(2),
        is_ctor.into(),
        sym::async_iterator.into(),
        sym::iterator.into(),
        define.into(),
        te,
        call.into(),
        to_obj.into(),
    ];
    cx.call(f, Value::UNDEFINED, &args)
}
fn of(cx: &mut Cx, a: &Args) -> JsResult {
    let r = construct_or_array(cx, a.this, Some(a.len() as u64))?;
    for (i, &v) in a.slice().iter().enumerate() {
        cx.create_data_or_throw(r, PropKey::Index(i as u32), v)?;
    }
    cx.put_length(r, a.len() as u64)?;
    Ok(r.into())
}
fn iterator(cx: &mut Cx, a: &Args, item: IterItem) -> JsResult {
    let o = this(cx, a)?;
    Ok(cx.new_iter(IterKind::Array, item, o.into()).into())
}
fn at(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)? as f64;
    let i = cx.to_integer(a.get(0))?;
    let i = if i < 0.0 { n + i } else { i };
    if i < 0.0 || i >= n {
        return Ok(Value::UNDEFINED);
    }
    cx.item(o, i as u64)
}
fn concat(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let (r, plain) = cx.array_like(o, 0)?;
    let mut n = 0u64;
    for k in 0..=a.len() {
        let v = if k == 0 { o.into() } else { a.get(k - 1) };
        let spread = match v.as_object() {
            None => None,
            Some(x) => {
                let s = cx.get(x, PropKey::Sym(sym::is_concat_spreadable))?;
                let on = if s.is_undefined() {
                    is_array(cx, v)?
                } else {
                    cx.truthy(s)
                };
                on.then_some(x)
            }
        };
        let Some(x) = spread else {
            if n >= MAX_SAFE {
                return Err(cx.type_error("The array is too large"));
            }
            let k = cx.index_key(n);
            cx.create_data_or_throw(r, k, v)?;
            n += 1;
            continue;
        };
        let len = cx.length_of(x)?;
        if n + len > MAX_SAFE {
            return Err(cx.type_error("The array is too large"));
        }
        if plain
            && let Some(d) = cx.dense(x)
            && cx.dense(r).is_some_and(|d| d.len() as u64 == n)
        {
            let d = d.clone();
            cx.reserve(d.len() * 8)?;
            cx.heap.bytes += d.len() * 8;
            if let Some(to) = cx.dense_mut(r) {
                to.vec().extend_from_slice(&d);
            }
            cx.packed_len(r);
            n += len;
            continue;
        }
        for i in 0..len {
            cx.poll()?;
            let top = cx.tmp.len();
            if let Some(v) = cx.item_if(x, i)? {
                let k = cx.index_key(n + i);
                cx.create_data_or_throw(r, k, v)?;
            }
            cx.tmp.truncate(top);
        }
        n += len;
    }
    cx.put_length(r, n)?;
    Ok(r.into())
}
fn copy_within(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let to = cx.to_relative(a.get(0), n, 0)?;
    let from = cx.to_relative(a.get(1), n, 0)?;
    let end = cx.to_relative(a.get(2), n, n)?;
    let count = end.saturating_sub(from).min(n - to);
    for i in 0..count {
        cx.poll()?;
        let i = if from < to && to < from + count {
            count - 1 - i
        } else {
            i
        };
        let top = cx.tmp.len();
        match cx.item_if(o, from + i)? {
            Some(v) => cx.put_item(o, to + i, v)?,
            None => cx.delete_item(o, to + i)?,
        }
        cx.tmp.truncate(top);
    }
    Ok(o.into())
}
fn fill(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let from = cx.to_relative(a.get(1), n, 0)?;
    let end = cx.to_relative(a.get(2), n, n)?;
    // `new Array(n).fill(x)`: the elements do not exist yet.
    if from == 0
        && end == n
        && let ObjCell {
            kind: Kind::Array(k),
            elems: Elems::Dense(d),
            flags,
            ..
        } = cx.o(o)
        && *k as u64 == n
        && flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) == EXTENSIBLE
        && d.iter().all(|v| v.is_hole())
        && cx.plain_protos(o)
    {
        cx.reserve(n as usize * 8)?;
        cx.heap.bytes += n as usize * 8;
        cx.om(o).elems = Elems::Dense(vec![a.get(0); n as usize].into());
        return Ok(o.into());
    }
    for i in from..end {
        cx.poll()?;
        cx.put_item(o, i, a.get(0))?;
    }
    Ok(o.into())
}
pub(super) fn find(cx: &mut Cx, a: &Args, back: bool, index: bool) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.count(a, o)?;
    cx.need_function(a.get(0))?;
    for i in 0..n {
        cx.poll()?;
        let i = if back { n - 1 - i } else { i };
        let top = cx.tmp.len();
        let v = cx.item(o, i)?;
        cx.root(v);
        let at = Value::number(i as f64);
        let r = cx.call(a.get(0), a.get(1), &[v, at, o.into()])?;
        if cx.truthy(r) {
            return Ok(if index { at } else { v });
        }
        cx.tmp.truncate(top);
    }
    Ok(if index {
        Value::int(-1)
    } else {
        Value::UNDEFINED
    })
}
pub(super) fn index_of(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.count(a, o)?;
    if n == 0 {
        return Ok(Value::int(-1));
    }
    let from = cx.to_relative(a.get(1), n, 0)?;
    let x = a.get(0);
    if !x.is_string()
        && x.as_bigint().is_none()
        && let Some(d) = cx.dense(o)
    {
        // Numbers may be written in two ways; the rest are equal if they are the same.
        let rest = d.iter().skip(from as usize);
        let found = match x.as_number() {
            Some(f) => rest.into_iter().position(|v| v.as_number() == Some(f)),
            None => rest.into_iter().position(|v| *v == x),
        };
        return Ok(found.map_or(Value::int(-1), |i| Value::from(from as usize + i)));
    }
    for i in from..n {
        cx.poll()?;
        if let Some(v) = cx.item_if(o, i)?
            && cx.strict_equals(v, a.get(0))
        {
            return Ok(Value::number(i as f64));
        }
    }
    Ok(Value::int(-1))
}
pub(super) fn last_index_of(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.count(a, o)?;
    if n == 0 {
        return Ok(Value::int(-1));
    }
    let from = if a.len() > 1 {
        cx.to_integer(a.get(1))?
    } else {
        n as f64 - 1.0
    };
    let from = if from >= 0.0 {
        from.min(n as f64 - 1.0)
    } else {
        n as f64 + from
    };
    if from < 0.0 {
        return Ok(Value::int(-1));
    }
    for i in (0..=from as u64).rev() {
        cx.poll()?;
        if let Some(v) = cx.item_if(o, i)?
            && cx.strict_equals(v, a.get(0))
        {
            return Ok(Value::number(i as f64));
        }
    }
    Ok(Value::int(-1))
}
pub(super) fn includes(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.count(a, o)?;
    if n == 0 {
        return Ok(Value::FALSE);
    }
    let from = cx.to_relative(a.get(1), n, 0)?;
    for i in from..n {
        cx.poll()?;
        let v = cx.item(o, i)?;
        if cx.same_value_zero(v, a.get(0)) {
            return Ok(Value::TRUE);
        }
    }
    Ok(Value::FALSE)
}
fn pop(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    if let ObjCell {
        kind: Kind::Array(n),
        elems: Elems::Dense(d),
        flags,
        ..
    } = cx.om(o)
        && *flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) == EXTENSIBLE
        && d.len() == *n as usize
        && d.last().is_some_and(|v| !v.is_hole())
        && let Some(v) = d.pop()
    {
        *n -= 1;
        return Ok(v);
    }
    let n = cx.length_of(o)?;
    if n == 0 {
        cx.put_length(o, 0)?;
        return Ok(Value::UNDEFINED);
    }
    let v = cx.item(o, n - 1)?;
    cx.root(v);
    cx.delete_item(o, n - 1)?;
    cx.put_length(o, n - 1)?;
    Ok(v)
}
fn push(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    if let ObjCell {
        kind: Kind::Array(n),
        elems: Elems::Dense(d),
        flags,
        ..
    } = cx.o(o)
        && flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) == EXTENSIBLE
        && d.len() == *n as usize
        && (*n as usize) < (1 << 31)
        && cx.plain_protos(o)
    {
        for &v in a.slice() {
            cx.push_raw(o, v);
        }
        if let Kind::Array(n) = cx.kind(o) {
            return Ok(Value::from(*n));
        }
    }
    let n = cx.length_of(o)?;
    if n + a.len() as u64 > MAX_SAFE {
        return Err(cx.type_error("Pushing elements would exceed the maximum length"));
    }
    for (i, &v) in a.slice().iter().enumerate() {
        cx.put_item(o, n + i as u64, v)?;
    }
    let n = n + a.len() as u64;
    cx.put_length(o, n)?;
    Ok(Value::number(n as f64))
}
fn reverse(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    if let Some(d) = cx.dense_mut(o) {
        d.reverse();
        return Ok(o.into());
    }
    let n = cx.length_of(o)?;
    for i in 0..n / 2 {
        cx.poll()?;
        let top = cx.tmp.len();
        let j = n - 1 - i;
        let x = cx.item_if(o, i)?;
        cx.root(x.unwrap_or_default());
        let y = cx.item_if(o, j)?;
        cx.root(y.unwrap_or_default());
        match (x, y) {
            (Some(x), Some(y)) => {
                cx.put_item(o, i, y)?;
                cx.put_item(o, j, x)?;
            }
            (None, Some(y)) => {
                cx.put_item(o, i, y)?;
                cx.delete_item(o, j)?;
            }
            (Some(x), None) => {
                cx.delete_item(o, i)?;
                cx.put_item(o, j, x)?;
            }
            _ => {}
        }
        cx.tmp.truncate(top);
    }
    Ok(o.into())
}
/// Moves the items from `from` on, up to `n`, to `to`.
fn move_items(cx: &mut Cx, o: Object, from: u64, to: u64, n: u64) -> JsResult<()> {
    let count = n - from;
    for i in 0..count {
        cx.poll()?;
        let i = if from < to { count - 1 - i } else { i };
        let top = cx.tmp.len();
        match cx.item_if(o, from + i)? {
            Some(v) => cx.put_item(o, to + i, v)?,
            None => cx.delete_item(o, to + i)?,
        }
        cx.tmp.truncate(top);
    }
    Ok(())
}
fn shift(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    // Without looking for holes, which would cost as much as the rest: they move like the others.
    if cx.plain_protos(o)
        && let ObjCell {
            kind: Kind::Array(n),
            elems: Elems::Dense(d),
            flags,
            ..
        } = cx.om(o)
        && *flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) == EXTENSIBLE
        && d.len() == *n as usize
        && !d.is_empty()
    {
        *n -= 1;
        let v = d.pop_front().unwrap_or_default();
        return Ok(if v.is_hole() { Value::UNDEFINED } else { v });
    }
    let n = cx.length_of(o)?;
    if n == 0 {
        cx.put_length(o, 0)?;
        return Ok(Value::UNDEFINED);
    }
    let v = cx.item(o, 0)?;
    cx.root(v);
    move_items(cx, o, 1, 0, n)?;
    cx.delete_item(o, n - 1)?;
    cx.put_length(o, n - 1)?;
    Ok(v)
}
fn unshift(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let extra = a.len();
    if cx.dense(o).is_some() {
        cx.heap.bytes += extra * 8;
        if let Some(d) = cx.dense_mut(o) {
            d.vec().splice(0..0, a.slice().iter().copied());
        }
        cx.packed_len(o);
        return Ok(Value::number(cx.length_of(o)? as f64));
    }
    let n = cx.length_of(o)?;
    if extra > 0 {
        if n + extra as u64 > MAX_SAFE {
            return Err(cx.type_error("The array is too large"));
        }
        move_items(cx, o, 0, extra as u64, n)?;
        for (i, &v) in a.slice().iter().enumerate() {
            cx.put_item(o, i as u64, v)?;
        }
    }
    let n = n + extra as u64;
    cx.put_length(o, n)?;
    Ok(Value::number(n as f64))
}
fn slice(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let from = cx.to_relative(a.get(0), n, 0)?;
    let end = cx.to_relative(a.get(1), n, n)?.max(from);
    let (r, plain) = cx.array_like(o, end - from)?;
    if plain
        && let Some(d) = cx
            .dense(o)
            .and_then(|d| d[..].get(from as usize..end as usize))
    {
        let d = d.to_vec();
        cx.heap.bytes += d.len() * 8;
        cx.om(r).elems = Elems::Dense(d.into());
        cx.packed_len(r);
        return Ok(r.into());
    }
    for i in from..end {
        cx.poll()?;
        let top = cx.tmp.len();
        if let Some(v) = cx.item_if(o, i)? {
            let k = cx.index_key(i - from);
            cx.create_data_or_throw(r, k, v)?;
        }
        cx.tmp.truncate(top);
    }
    cx.put_length(r, end - from)?;
    Ok(r.into())
}
fn need_comparer(cx: &mut Cx, f: Value) -> JsResult<()> {
    if f.is_undefined() || cx.is_callable(f) {
        return Ok(());
    }
    Err(cx.type_error("The comparison function must be either a function or undefined"))
}
fn sort(cx: &mut Cx, a: &Args) -> JsResult {
    need_comparer(cx, a.get(0))?;
    let o = this(cx, a)?;
    if let Some(d) = cx.packed(o) {
        let v = d.to_vec();
        let count = v.len();
        if count < 2 {
            return Ok(o.into());
        }
        let v = sort_items(cx, v, a.get(0))?;
        if let Some(d) = cx.dense_mut(o)
            && d.len() == count
        {
            *d = v.into();
            return Ok(o.into());
        }
        for (i, v) in v.into_iter().enumerate() {
            cx.put_item(o, i as u64, v)?;
        }
        return Ok(o.into());
    }
    let n = cx.length_of(o)?;
    if n < 2 {
        return Ok(o.into());
    }
    let mut v = vec![];
    for i in 0..n {
        cx.poll()?;
        if let Some(x) = cx.item_if(o, i)? {
            cx.root(x);
            v.push(x);
        }
    }
    let v = sort_items(cx, v, a.get(0))?;
    let count = v.len() as u64;
    for (i, v) in v.into_iter().enumerate() {
        cx.put_item(o, i as u64, v)?;
    }
    for i in count..n {
        cx.poll()?;
        cx.delete_item(o, i)?;
    }
    Ok(o.into())
}
/// Where `splice` starts and how many items it takes away.
fn splice_range(cx: &mut Cx, a: &Args, n: u64) -> JsResult<(u64, u64)> {
    let from = cx.to_relative(a.get(0), n, 0)?;
    let count = match a.len() {
        0 => 0,
        1 => n - from,
        _ => cx.to_integer(a.get(1))?.clamp(0.0, (n - from) as f64) as u64,
    };
    Ok((from, count))
}
fn splice(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let (from, count) = splice_range(cx, a, n)?;
    let new = a.rest(2);
    let after = n - count + new.len() as u64;
    if after > MAX_SAFE {
        return Err(cx.type_error("The array is too large"));
    }
    let (r, plain) = cx.array_like(o, count)?;
    if plain && cx.dense(o).is_some_and(|d| d.len() as u64 == n) {
        cx.heap.bytes += (count as usize + new.len()) * 8;
        if let Some(d) = cx.dense_mut(o) {
            let out: Vec<Value> = d
                .vec()
                .splice(from as usize..(from + count) as usize, new.iter().copied())
                .collect();
            cx.om(r).elems = Elems::Dense(out.into());
        }
        cx.packed_len(o);
        cx.packed_len(r);
        return Ok(r.into());
    }
    for i in 0..count {
        cx.poll()?;
        let top = cx.tmp.len();
        if let Some(v) = cx.item_if(o, from + i)? {
            let k = cx.index_key(i);
            cx.create_data_or_throw(r, k, v)?;
        }
        cx.tmp.truncate(top);
    }
    cx.put_length(r, count)?;
    if new.len() as u64 != count {
        move_items(cx, o, from + count, from + new.len() as u64, n)?;
        for i in (after..n).rev() {
            cx.poll()?;
            cx.delete_item(o, i)?;
        }
    }
    for (i, &v) in new.iter().enumerate() {
        cx.put_item(o, from + i as u64, v)?;
    }
    cx.put_length(o, after)?;
    Ok(r.into())
}
pub(super) fn join(
    cx: &mut Cx,
    o: Object,
    n: u64,
    sep: Text,
    locale: Option<[Value; 2]>,
) -> JsResult {
    // An array inside itself gives an empty text instead of never ending.
    if cx.joining.contains(&o) {
        return Ok(atom::empty.into());
    }
    if sep.len() as u64 * n.saturating_sub(1) > cx.max_string() as u64 {
        return Err(cx.range_error("Invalid string length"));
    }
    cx.check_stack()?;
    cx.joining.push(o);
    let r = join_inner(cx, o, n, sep, locale);
    cx.joining.pop();
    r
}
fn join_inner(cx: &mut Cx, o: Object, n: u64, sep: Text, locale: Option<[Value; 2]>) -> JsResult {
    let mut parts = vec![];
    let mut size = 0;
    for i in 0..n {
        cx.poll()?;
        let top = cx.tmp.len();
        let mut v = cx.item(o, i)?;
        if let Some(more) = locale
            && !v.is_nullish()
        {
            let k = cx.key("toLocaleString");
            v = cx.invoke(v, k, &more)?;
        }
        let t = if v.is_nullish() {
            "".into()
        } else {
            cx.to_text(v)?
        };
        cx.tmp.truncate(top);
        size += t.len();
        if size > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
        parts.push(t);
        if i & 0xFFFF == 0xFFFF {
            cx.reserve(parts.len() * 24 + size)?;
        }
    }
    cx.join_texts(&parts, &sep)
}
fn to_string(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let f = cx.get(o, PropKey::Str(atom::join))?;
    if cx.is_callable(f) {
        return cx.call(f, o.into(), &[]);
    }
    let f = cx.intr(Intr::ObjectToString);
    cx.call(f.into(), o.into(), &[])
}
/// Calls the function of the arguments with each existing item.
pub(super) fn each(
    cx: &mut Cx,
    a: &Args,
    o: Object,
    n: u64,
    f: &mut dyn FnMut(&mut Cx, u64, Value, Value) -> JsResult<bool>,
) -> JsResult<()> {
    for i in 0..n {
        cx.poll()?;
        let top = cx.tmp.len();
        let v = cx.item_if(o, i)?.or(a.typed.then_some(Value::UNDEFINED));
        if let Some(v) = v {
            cx.root(v);
            let r = cx.call(a.get(0), a.get(1), &[v, Value::number(i as f64), o.into()])?;
            if !f(cx, i, v, r)? {
                return Ok(());
            }
        }
        cx.tmp.truncate(top);
    }
    Ok(())
}
fn start(cx: &mut Cx, a: &Args) -> JsResult<(Object, u64)> {
    let o = this(cx, a)?;
    let n = cx.count(a, o)?;
    cx.need_function(a.get(0))?;
    Ok((o, n))
}
pub(super) fn for_each(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = start(cx, a)?;
    each(cx, a, o, n, &mut |_, _, _, _| Ok(true))?;
    Ok(Value::UNDEFINED)
}
fn map(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = start(cx, a)?;
    let (r, _) = cx.array_like(o, n)?;
    each(cx, a, o, n, &mut |cx, i, _, v| {
        let k = cx.index_key(i);
        cx.create_data_or_throw(r, k, v)?;
        Ok(true)
    })?;
    Ok(r.into())
}
fn filter(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = start(cx, a)?;
    let (r, _) = cx.array_like(o, 0)?;
    let mut to = 0;
    each(cx, a, o, n, &mut |cx, _, v, ok| {
        if cx.truthy(ok) {
            let k = cx.index_key(to);
            cx.create_data_or_throw(r, k, v)?;
            to += 1;
        }
        Ok(true)
    })?;
    Ok(r.into())
}
pub(super) fn every(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = start(cx, a)?;
    let mut all = true;
    each(cx, a, o, n, &mut |cx, _, _, r| {
        all = cx.truthy(r);
        Ok(all)
    })?;
    Ok(all.into())
}
pub(super) fn some(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = start(cx, a)?;
    let mut any = false;
    each(cx, a, o, n, &mut |cx, _, _, r| {
        any = cx.truthy(r);
        Ok(!any)
    })?;
    Ok(any.into())
}
pub(super) fn reduce(cx: &mut Cx, a: &Args, back: bool) -> JsResult {
    let (o, n) = start(cx, a)?;
    let mut acc = (a.len() > 1).then(|| a.get(1));
    // Only the last result has to stay alive.
    let bottom = cx.tmp.len();
    for i in 0..n {
        cx.poll()?;
        let i = if back { n - 1 - i } else { i };
        let Some(v) = cx.item_if(o, i)?.or(a.typed.then_some(Value::UNDEFINED)) else {
            continue;
        };
        let r = match acc {
            None => v,
            Some(acc) => {
                cx.root(v);
                cx.call(
                    a.get(0),
                    Value::UNDEFINED,
                    &[acc, v, Value::number(i as f64), o.into()],
                )?
            }
        };
        cx.tmp.truncate(bottom);
        cx.root(r);
        acc = Some(r);
    }
    match acc {
        Some(v) => Ok(v),
        None => Err(cx.type_error("Reduce of empty array with no initial value")),
    }
}
fn flatten(cx: &mut Cx, r: Object, to: &mut u64, o: Object, n: u64, depth: f64) -> JsResult<()> {
    cx.check_stack()?;
    for i in 0..n {
        cx.poll()?;
        let Some(v) = cx.item_if(o, i)? else { continue };
        let top = cx.tmp.len();
        cx.root(v);
        add_flat(cx, r, to, v, depth)?;
        cx.tmp.truncate(top);
    }
    Ok(())
}
fn add_flat(cx: &mut Cx, r: Object, to: &mut u64, v: Value, depth: f64) -> JsResult<()> {
    if depth > 0.0
        && is_array(cx, v)?
        && let Some(o) = v.as_object()
    {
        let n = cx.length_of(o)?;
        return flatten(cx, r, to, o, n, depth - 1.0);
    }
    let k = cx.index_key(*to);
    cx.create_data_or_throw(r, k, v)?;
    *to += 1;
    Ok(())
}
fn flat(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let depth = if a.get(0).is_undefined() {
        1.0
    } else {
        cx.to_integer(a.get(0))?
    };
    let (r, _) = cx.array_like(o, 0)?;
    flatten(cx, r, &mut 0, o, n, depth)?;
    Ok(r.into())
}
fn flat_map(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = start(cx, a)?;
    let (r, _) = cx.array_like(o, 0)?;
    let mut to = 0;
    each(cx, a, o, n, &mut |cx, _, _, v| {
        add_flat(cx, r, &mut to, v, 1.0)?;
        Ok(true)
    })?;
    Ok(r.into())
}
/// Every item, holes as undefined.
fn all_items(cx: &mut Cx, o: Object, n: u64) -> JsResult<Vec<Value>> {
    if n > u32::MAX as u64 {
        return Err(cx.range_error("Invalid array length"));
    }
    cx.reserve(n as usize * 8)?;
    let mut v = Vec::with_capacity((n as usize).min(1 << 16));
    for i in 0..n {
        cx.poll()?;
        let x = cx.item(o, i)?;
        cx.root(x);
        v.push(x);
    }
    Ok(v)
}
fn to_reversed(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    if n > u32::MAX as u64 {
        return Err(cx.range_error("Invalid array length"));
    }
    cx.reserve(n as usize * 8)?;
    let mut v = vec![];
    for i in (0..n).rev() {
        cx.poll()?;
        let x = cx.item(o, i)?;
        cx.root(x);
        v.push(x);
    }
    Ok(cx.new_array(v).into())
}
fn to_sorted(cx: &mut Cx, a: &Args) -> JsResult {
    need_comparer(cx, a.get(0))?;
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let v = all_items(cx, o, n)?;
    let v = sort_items(cx, v, a.get(0))?;
    Ok(cx.new_array(v).into())
}
fn to_spliced(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let (from, count) = splice_range(cx, a, n)?;
    let new = a.rest(2);
    let after = n - count + new.len() as u64;
    if after > MAX_SAFE {
        return Err(cx.type_error("The array is too large"));
    }
    if after > u32::MAX as u64 {
        return Err(cx.range_error("Invalid array length"));
    }
    cx.reserve(after as usize * 8)?;
    let mut v = all_items(cx, o, from)?;
    v.extend(new);
    for i in from + count..n {
        cx.poll()?;
        let x = cx.item(o, i)?;
        cx.root(x);
        v.push(x);
    }
    Ok(cx.new_array(v).into())
}
fn with(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this(cx, a)?;
    let n = cx.length_of(o)?;
    let i = cx.to_integer(a.get(0))?;
    let i = if i < 0.0 { n as f64 + i } else { i };
    if i < 0.0 || i >= n as f64 {
        return Err(cx.range_error("Invalid index"));
    }
    if n > u32::MAX as u64 {
        return Err(cx.range_error("Invalid array length"));
    }
    let i = i as u64;
    let mut v = all_items(cx, o, i)?;
    v.push(a.get(1));
    for k in i + 1..n {
        cx.poll()?;
        let x = cx.item(o, k)?;
        cx.root(x);
        v.push(x);
    }
    Ok(cx.new_array(v).into())
}
