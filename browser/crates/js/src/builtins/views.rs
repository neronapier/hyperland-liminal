//! The constructors and the methods of typed arrays.
use super::array;
use super::buffer::{TYPES, buf};
use super::*;
use std::cmp::Ordering;

impl Cx {
    pub(crate) fn init_typed(&mut self) {
        let p = self.intr(Intr::TypedProto);
        let name = self.heap.intern("TypedArray").into();
        let c = self.native(
            name,
            0,
            |cx, _| Err(cx.type_error("Abstract class TypedArray not directly constructable")),
            CONSTRUCTOR,
        );
        self.put_raw(c, PropKey::Str(atom::prototype), p.into(), 0);
        self.put_raw(p, PropKey::Str(atom::constructor), c.into(), WC);
        self.set_intr(Intr::Typed, c);
        self.add_species(c);
        self.methods(c, &[("from", 1, from), ("of", 0, of)]);
        self.methods(
            p,
            &[
                ("at", 1, |cx, a| {
                    let (o, n) = valid(cx, a.this, false)?;
                    let i = cx.to_integer(a.get(0))?;
                    let i = if i < 0.0 { i + n as f64 } else { i };
                    Ok(if i < 0.0 || i >= n as f64 {
                        None
                    } else {
                        cx.typed_get(o, i as usize)
                    }
                    .unwrap_or_default())
                }),
                ("copyWithin", 2, copy_within),
                ("entries", 0, |cx, a| iterator(cx, a, IterItem::Entries)),
                ("keys", 0, |cx, a| iterator(cx, a, IterItem::Keys)),
                ("every", 1, |cx, a| over(cx, a, array::every)),
                ("some", 1, |cx, a| over(cx, a, array::some)),
                ("fill", 1, fill),
                ("filter", 1, filter),
                ("find", 1, |cx, a| {
                    over(cx, a, |cx, a| array::find(cx, a, false, false))
                }),
                ("findIndex", 1, |cx, a| {
                    over(cx, a, |cx, a| array::find(cx, a, false, true))
                }),
                ("findLast", 1, |cx, a| {
                    over(cx, a, |cx, a| array::find(cx, a, true, false))
                }),
                ("findLastIndex", 1, |cx, a| {
                    over(cx, a, |cx, a| array::find(cx, a, true, true))
                }),
                ("forEach", 1, |cx, a| over(cx, a, array::for_each)),
                ("includes", 1, |cx, a| over(cx, a, array::includes)),
                ("indexOf", 1, |cx, a| over(cx, a, array::index_of)),
                ("lastIndexOf", 1, |cx, a| over(cx, a, array::last_index_of)),
                ("reduce", 1, |cx, a| {
                    over(cx, a, |cx, a| array::reduce(cx, a, false))
                }),
                ("reduceRight", 1, |cx, a| {
                    over(cx, a, |cx, a| array::reduce(cx, a, true))
                }),
                ("join", 1, |cx, a| {
                    let (o, n) = valid(cx, a.this, false)?;
                    let sep = if a.get(0).is_undefined() {
                        ",".into()
                    } else {
                        cx.to_text(a.get(0))?
                    };
                    array::join(cx, o, n as u64, sep, None)
                }),
                ("toLocaleString", 0, |cx, a| {
                    let (o, n) = valid(cx, a.this, false)?;
                    array::join(cx, o, n as u64, ",".into(), Some([a.get(0), a.get(1)]))
                }),
                ("map", 1, map),
                ("reverse", 0, |cx, a| {
                    let (o, n) = valid(cx, a.this, true)?;
                    for i in 0..n / 2 {
                        cx.poll()?;
                        swap(cx, o, i, n - 1 - i);
                    }
                    Ok(o.into())
                }),
                ("set", 1, set),
                ("slice", 2, slice),
                ("sort", 1, |cx, a| {
                    compare_fn(cx, a.get(0))?;
                    let (o, n) = valid(cx, a.this, true)?;
                    let v = sorted(cx, o, n, a.get(0))?;
                    let view = view(cx, o);
                    for (i, raw) in v.into_iter().enumerate() {
                        cx.typed_write(&view, i, raw);
                    }
                    Ok(o.into())
                }),
                ("subarray", 2, subarray),
                ("toReversed", 0, |cx, a| {
                    let (o, n) = valid(cx, a.this, false)?;
                    let ty = view(cx, o).ty;
                    let r = make(cx, ty, n as u64)?;
                    let from = view(cx, o);
                    let to = view(cx, r);
                    for i in 0..n {
                        let raw = raw(cx, &from, n - 1 - i);
                        cx.typed_write(&to, i, raw);
                    }
                    Ok(r.into())
                }),
                ("toSorted", 1, |cx, a| {
                    compare_fn(cx, a.get(0))?;
                    let (o, n) = valid(cx, a.this, false)?;
                    let ty = view(cx, o).ty;
                    let r = make(cx, ty, n as u64)?;
                    let v = sorted(cx, o, n, a.get(0))?;
                    let to = view(cx, r);
                    for (i, raw) in v.into_iter().enumerate() {
                        cx.typed_write(&to, i, raw);
                    }
                    Ok(r.into())
                }),
                ("with", 2, |cx, a| {
                    let (o, n) = valid(cx, a.this, false)?;
                    let i = cx.to_integer(a.get(0))?;
                    let i = if i < 0.0 { i + n as f64 } else { i };
                    let from = view(cx, o);
                    let v = cx.typed_encode(from.ty, a.get(1))?;
                    if i < 0.0 || i >= cx.typed_len(o).unwrap_or(0) as f64 {
                        return Err(cx.range_error("Invalid typed array index"));
                    }
                    let r = make(cx, from.ty, n as u64)?;
                    let to = view(cx, r);
                    for k in 0..n {
                        let raw = if k as f64 == i {
                            v
                        } else if k < cx.typed_len(o).unwrap_or(0) {
                            raw(cx, &from, k)
                        } else {
                            // Converting the value has shortened the buffer: there is nothing here.
                            cx.typed_encode(from.ty, Value::UNDEFINED)?
                        };
                        cx.typed_write(&to, k, raw);
                    }
                    Ok(r.into())
                }),
            ],
        );
        let f = self.method(p, "values", 0, |cx, a| iterator(cx, a, IterItem::Values));
        self.put_raw(p, PropKey::Sym(sym::iterator), f.into(), WC);
        let f = self.intr(Intr::ArrayToString);
        self.put_raw(p, PropKey::Str(atom::to_string), f.into(), WC);
        self.getters(
            p,
            &[
                ("buffer", |cx, a| this(cx, a).map(|(_, v)| v.buffer.into())),
                ("byteLength", |cx, a| {
                    let (o, v) = this(cx, a)?;
                    Ok(Value::from(cx.typed_len(o).unwrap_or(0) * v.ty.size()))
                }),
                ("byteOffset", |cx, a| {
                    let (o, v) = this(cx, a)?;
                    Ok(Value::from(cx.typed_len(o).map_or(0, |_| v.offset)))
                }),
                ("length", |cx, a| {
                    let (o, _) = this(cx, a)?;
                    Ok(Value::from(cx.typed_len(o).unwrap_or(0)))
                }),
                ("@@toStringTag", |cx, a| match cx.kind_of(a.this) {
                    Kind::Typed(v) => {
                        let n = v.ty.name();
                        Ok(cx.heap.intern(n).into())
                    }
                    _ => Ok(Value::UNDEFINED),
                }),
            ],
        );
        const MAKE: [NativeFn; 12] = [
            |cx, a| construct(cx, a, TYPES[0]),
            |cx, a| construct(cx, a, TYPES[1]),
            |cx, a| construct(cx, a, TYPES[2]),
            |cx, a| construct(cx, a, TYPES[3]),
            |cx, a| construct(cx, a, TYPES[4]),
            |cx, a| construct(cx, a, TYPES[5]),
            |cx, a| construct(cx, a, TYPES[6]),
            |cx, a| construct(cx, a, TYPES[7]),
            |cx, a| construct(cx, a, TYPES[8]),
            |cx, a| construct(cx, a, TYPES[9]),
            |cx, a| construct(cx, a, TYPES[10]),
            |cx, a| construct(cx, a, TYPES[11]),
        ];
        for (ty, make) in TYPES.into_iter().zip(MAKE) {
            let q = self.intr(ty.proto());
            self.change_proto(q, Some(p));
            let f = self.constructor(ty.name(), 3, make, ty.proto());
            self.change_proto(f, Some(c));
            self.set_intr(ctor(ty), f);
            let k = self.key("BYTES_PER_ELEMENT");
            self.put_raw(f, k, Value::from(ty.size()), 0);
            self.put_raw(q, k, Value::from(ty.size()), 0);
        }
        self.init_base64();
    }
    fn init_base64(&mut self) {
        let c = self.intr(Intr::U8);
        self.methods(
            c,
            &[
                ("fromBase64", 1, |cx, a| {
                    let t = need_string(cx, a.get(0))?;
                    let (url, last) = decode_options(cx, a.get(1))?;
                    let (_, bytes, e) = from_base64(cx, &t, url, last, usize::MAX);
                    e.map_or_else(|| Ok(cx.new_typed_array(ElemType::U8, bytes).into()), Err)
                }),
                ("fromHex", 1, |cx, a| {
                    let t = need_string(cx, a.get(0))?;
                    let (_, bytes, e) = from_hex(cx, &t, usize::MAX);
                    e.map_or_else(|| Ok(cx.new_typed_array(ElemType::U8, bytes).into()), Err)
                }),
            ],
        );
        let p = self.intr(Intr::U8Proto);
        self.methods(
            p,
            &[
                ("setFromBase64", 1, |cx, a| {
                    let o = this_u8(cx, a, true)?;
                    let t = need_string(cx, a.get(0))?;
                    let (url, last) = decode_options(cx, a.get(1))?;
                    let n = u8_len(cx, o)?;
                    let r = from_base64(cx, &t, url, last, n);
                    put_bytes(cx, o, r)
                }),
                ("setFromHex", 1, |cx, a| {
                    let o = this_u8(cx, a, true)?;
                    let t = need_string(cx, a.get(0))?;
                    let n = u8_len(cx, o)?;
                    let r = from_hex(cx, &t, n);
                    put_bytes(cx, o, r)
                }),
                ("toBase64", 0, |cx, a| {
                    let o = this_u8(cx, a, false)?;
                    let opts = options(cx, a.get(0))?;
                    let url = alphabet(cx, opts)?;
                    let mut bare = false;
                    if opts.is_object() {
                        let k = cx.key("omitPadding");
                        let v = cx.get_v(opts, k)?;
                        bare = cx.truthy(v);
                    }
                    u8_len(cx, o)?;
                    let b = cx.bytes(o).unwrap_or_default().to_vec();
                    cx.reserve(b.len() * 2)?;
                    let table: &[u8; 64] = if url { URL } else { STANDARD };
                    let mut out = Vec::with_capacity(b.len().div_ceil(3) * 4);
                    for c in b.chunks(3) {
                        let n =
                            c.iter().fold(0u32, |n, &b| n << 8 | b as u32) << (8 * (3 - c.len()));
                        for i in 0..4 {
                            if i <= c.len() {
                                out.push(table[(n >> (18 - 6 * i) & 63) as usize]);
                            } else if !bare {
                                out.push(b'=');
                            }
                        }
                    }
                    Ok(cx.text_value(crate::text::Text::L(out.into())))
                }),
                ("toHex", 0, |cx, a| {
                    let o = this_u8(cx, a, false)?;
                    u8_len(cx, o)?;
                    let b = cx.bytes(o).unwrap_or_default().to_vec();
                    cx.reserve(b.len() * 2)?;
                    let hex = b"0123456789abcdef";
                    let out: Vec<u8> = b
                        .iter()
                        .flat_map(|&b| [hex[b as usize >> 4], hex[b as usize & 15]])
                        .collect();
                    Ok(cx.text_value(crate::text::Text::L(out.into())))
                }),
            ],
        );
    }
}
fn ctor(ty: ElemType) -> Intr {
    use Intr::*;
    [I8, U8, U8C, I16, U16, I32, U32, F16, F32, F64, I64, U64][ty as usize]
}
fn is_big(ty: ElemType) -> bool {
    matches!(ty, ElemType::I64 | ElemType::U64)
}
fn this(cx: &mut Cx, a: &Args) -> JsResult<(Object, View)> {
    match (a.this.as_object(), cx.kind_of(a.this)) {
        (Some(o), Kind::Typed(v)) => Ok((o, **v)),
        _ => Err(cx.wrong_this(a, "TypedArray")),
    }
}
/// ValidateTypedArray, with the length.
fn valid(cx: &mut Cx, v: Value, write: bool) -> JsResult<(Object, usize)> {
    let Some(o) = v
        .as_object()
        .filter(|&o| matches!(cx.kind(o), Kind::Typed(_)))
    else {
        let d = cx.describe(v);
        return Err(cx.type_error(format!("{d} is not a typed array")));
    };
    if write && !cx.typed_mutable(o) {
        return Err(cx.type_error("The ArrayBuffer is immutable"));
    }
    match cx.typed_len(o) {
        Some(n) => Ok((o, n)),
        None => Err(cx.type_error("The typed array is detached or out of bounds")),
    }
}
/// Uses the method of arrays, with the length of this one.
fn over(cx: &mut Cx, a: &Args, f: NativeFn) -> JsResult {
    valid(cx, a.this, false)?;
    let a = Args {
        typed: true,
        ..a.clone()
    };
    f(cx, &a)
}
fn view(cx: &Cx, o: Object) -> View {
    match cx.kind(o) {
        Kind::Typed(v) => **v,
        _ => View {
            ty: ElemType::U8,
            buffer: o,
            offset: 0,
            len: Some(0),
        },
    }
}
fn raw(cx: &Cx, v: &View, i: usize) -> u64 {
    let n = v.ty.size();
    let at = v.offset + i * n;
    let mut out = [0u8; 8];
    if cx.view_len(v).is_some_and(|len| i * n + n <= len)
        && let Some(b) = buf(cx, v.buffer).bytes.get(at..at + n)
    {
        out[..n].copy_from_slice(b);
    }
    u64::from_le_bytes(out)
}
fn swap(cx: &mut Cx, o: Object, i: usize, j: usize) {
    let v = view(cx, o);
    let (a, b) = (raw(cx, &v, i), raw(cx, &v, j));
    cx.typed_write(&v, i, b);
    cx.typed_write(&v, j, a);
}
fn iterator(cx: &mut Cx, a: &Args, item: IterItem) -> JsResult {
    let (o, _) = valid(cx, a.this, false)?;
    Ok(cx.new_iter(IterKind::Array, item, o.into()).into())
}

// --- Creation.
fn bytes_for(cx: &mut Cx, ty: ElemType, n: u64) -> JsResult<Vec<u8>> {
    if n > 1 << 33 {
        return Err(cx.range_error("Invalid typed array length"));
    }
    cx.alloc_bytes(n * ty.size() as u64)
}
fn make(cx: &mut Cx, ty: ElemType, n: u64) -> JsResult<Object> {
    let b = bytes_for(cx, ty, n)?;
    Ok(cx.new_typed_array(ty, b))
}
fn finish(cx: &mut Cx, o: Object, view: View) {
    cx.om(o).kind = Kind::Typed(Box::new(view));
    cx.om(o).flags |= EXOTIC;
}
fn construct(cx: &mut Cx, a: &Args, ty: ElemType) -> JsResult {
    cx.need_new(a, ty.name())?;
    let first = a.get(0);
    let new = |cx: &mut Cx, o: Object, n: u64| -> JsResult<View> {
        let b = bytes_for(cx, ty, n)?;
        let buffer = cx.new_array_buffer(b);
        let v = View {
            ty,
            buffer,
            offset: 0,
            len: Some(n as usize),
        };
        finish(cx, o, v);
        Ok(v)
    };
    let Some(src) = first.as_object() else {
        let n = cx.to_index(first)?;
        let o = cx.create(a, ty.proto(), Kind::Ordinary)?;
        new(cx, o, n)?;
        return Ok(o.into());
    };
    let o = cx.create(a, ty.proto(), Kind::Ordinary)?;
    match cx.kind(src) {
        Kind::Typed(from) => {
            let from = **from;
            let (_, n) = valid(cx, first, false)?;
            if is_big(ty) != is_big(from.ty) {
                return Err(cx.type_error("Cannot mix BigInt and other types"));
            }
            let to = new(cx, o, n as u64)?;
            copy(cx, &from, &to, 0, n)?;
        }
        Kind::Buffer(_) => {
            let size = ty.size() as u64;
            let offset = cx.to_index(a.get(1))?;
            if offset % size != 0 {
                return Err(cx.range_error(format!(
                    "start offset of {} should be a multiple of {size}",
                    ty.name()
                )));
            }
            let len = if a.get(2).is_undefined() {
                None
            } else {
                Some(cx.to_index(a.get(2))?)
            };
            let b = buf(cx, src);
            let (total, detached, resizable) = (b.bytes.len() as u64, b.detached, b.max.is_some());
            if detached {
                return Err(cx.type_error("Cannot perform Construct on a detached ArrayBuffer"));
            }
            let len = match len {
                None if resizable => {
                    if offset > total {
                        return Err(
                            cx.range_error("Start offset is outside the bounds of the buffer")
                        );
                    }
                    None
                }
                None => {
                    if total % size != 0 {
                        let e = format!(
                            "byte length of {} should be a multiple of {size}",
                            ty.name()
                        );
                        return Err(cx.range_error(e));
                    }
                    if offset > total {
                        return Err(
                            cx.range_error("Start offset is outside the bounds of the buffer")
                        );
                    }
                    Some((total - offset) / size)
                }
                Some(n) => {
                    if n.saturating_mul(size).saturating_add(offset) > total {
                        return Err(cx.range_error(format!("Invalid typed array length: {n}")));
                    }
                    Some(n)
                }
            };
            finish(
                cx,
                o,
                View {
                    ty,
                    buffer: src,
                    offset: offset as usize,
                    len: len.map(|n| n as usize),
                },
            );
        }
        _ => {
            let (list, n) = match cx.get_method(first, PropKey::Sym(sym::iterator))? {
                Some(m) => {
                    let l = list_of(cx, first, m)?;
                    let n = cx.length_of(l)?;
                    (l, n)
                }
                None => (src, cx.length_of(src)?),
            };
            let to = new(cx, o, n)?;
            for i in 0..n {
                cx.poll()?;
                let top = cx.tmp.len();
                let v = cx.item(list, i)?;
                let raw = cx.typed_encode(ty, v)?;
                cx.typed_write(&to, i as usize, raw);
                cx.tmp.truncate(top);
            }
        }
    }
    Ok(o.into())
}
fn list_of(cx: &mut Cx, v: Value, method: Value) -> JsResult<Object> {
    let l = cx.new_array(vec![]);
    let (it, next) = cx.iterator_from(v, method)?;
    cx.iterate_direct(it, next, &mut |cx, v| {
        cx.push_raw(l, v);
        Ok(true)
    })?;
    Ok(l)
}
/// Copies `n` elements, from the first one, to the position `at`.
fn copy(cx: &mut Cx, from: &View, to: &View, at: usize, n: usize) -> JsResult<()> {
    let same =
        from.ty == to.ty || from.ty.size() == 1 && to.ty.size() == 1 && to.ty != ElemType::U8C;
    if same {
        let size = from.ty.size();
        let bytes = buf(cx, from.buffer)
            .bytes
            .get(from.offset..from.offset + n * size)
            .map(<[u8]>::to_vec);
        let start = to.offset + at * size;
        if let (Some(b), Kind::Buffer(t)) = (bytes, &mut cx.om(to.buffer).kind)
            && let Some(to) = t.bytes.get_mut(start..start + b.len())
        {
            to.copy_from_slice(&b);
        }
        return Ok(());
    }
    // Through a copy, because both may be over the same bytes.
    let raws: Vec<u64> = (0..n).map(|i| raw(cx, from, i)).collect();
    for (i, r) in raws.into_iter().enumerate() {
        cx.poll()?;
        let r = if is_big(from.ty) {
            r
        } else {
            let v = cx.raw_value(from.ty, r);
            cx.typed_encode(to.ty, v)?
        };
        cx.typed_write(to, at + i, r);
    }
    Ok(())
}
/// TypedArrayCreateFromCtor.
fn create(cx: &mut Cx, c: Value, args: &[Value], write: bool) -> JsResult<Object> {
    let r = cx.construct(c, args)?;
    let (o, n) = valid(cx, r, write)?;
    if let [v] = args
        && let Some(want) = v.as_number()
        && (n as f64) < want
    {
        return Err(cx.type_error("The constructor returned a typed array that is too small"));
    }
    Ok(o)
}
fn like(cx: &mut Cx, o: Object, args: &[Value], write: bool) -> JsResult<Object> {
    let ty = view(cx, o).ty;
    let c = cx.species(o, ctor(ty))?;
    let r = create(cx, c, args, write)?;
    if is_big(view(cx, r).ty) != is_big(ty) {
        return Err(cx.type_error("Cannot mix BigInt and other types"));
    }
    Ok(r)
}
fn need_ctor(cx: &mut Cx, a: &Args) -> JsResult<()> {
    if cx.is_constructor(a.this) {
        return Ok(());
    }
    let d = cx.describe(a.this);
    Err(cx.type_error(format!("{d} is not a constructor")))
}
fn put(cx: &mut Cx, o: Object, i: u64, v: Value) -> JsResult<()> {
    let k = cx.index_key(i);
    cx.set(o, k, v)
}
fn of(cx: &mut Cx, a: &Args) -> JsResult {
    need_ctor(cx, a)?;
    let o = create(cx, a.this, &[Value::from(a.len())], true)?;
    for (i, &v) in a.slice().iter().enumerate() {
        put(cx, o, i as u64, v)?;
    }
    Ok(o.into())
}
fn from(cx: &mut Cx, a: &Args) -> JsResult {
    need_ctor(cx, a)?;
    let f = a.get(1);
    if !f.is_undefined() {
        cx.need_function(f)?;
    }
    let (list, n) = match cx.get_method(a.get(0), PropKey::Sym(sym::iterator))? {
        Some(m) => {
            let l = list_of(cx, a.get(0), m)?;
            let n = cx.length_of(l)?;
            (l, n)
        }
        None => {
            let o = cx.to_object(a.get(0))?;
            cx.root(o);
            (o, cx.length_of(o)?)
        }
    };
    let o = create(cx, a.this, &[Value::number(n as f64)], true)?;
    for i in 0..n {
        cx.poll()?;
        let top = cx.tmp.len();
        let mut v = cx.item(list, i)?;
        if !f.is_undefined() {
            v = cx.call(f, a.get(2), &[v, Value::number(i as f64)])?;
        }
        put(cx, o, i, v)?;
        cx.tmp.truncate(top);
    }
    Ok(o.into())
}

// --- Methods.
fn copy_within(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = valid(cx, a.this, true)?;
    let to = cx.to_relative(a.get(0), n as u64, 0)? as usize;
    let from = cx.to_relative(a.get(1), n as u64, 0)? as usize;
    let end = cx.to_relative(a.get(2), n as u64, n as u64)? as usize;
    let count = end.saturating_sub(from).min(n - to);
    if count > 0 {
        // The conversions may have made it shorter.
        let (_, now) = valid(cx, a.this, true)?;
        let v = view(cx, o);
        let size = v.ty.size();
        let count = count.min(now.saturating_sub(from.max(to)));
        if let Kind::Buffer(b) = &mut cx.om(v.buffer).kind {
            let from = v.offset + from * size;
            b.bytes
                .copy_within(from..from + count * size, v.offset + to * size);
        }
    }
    Ok(o.into())
}
fn fill(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = valid(cx, a.this, true)?;
    let v = view(cx, o);
    let raw = cx.typed_encode(v.ty, a.get(0))?;
    let from = cx.to_relative(a.get(1), n as u64, 0)? as usize;
    let to = cx.to_relative(a.get(2), n as u64, n as u64)? as usize;
    let (_, now) = valid(cx, a.this, true)?;
    let to = to.min(now);
    let size = v.ty.size();
    if from < to
        && let Kind::Buffer(b) = &mut cx.om(v.buffer).kind
    {
        let part = &mut b.bytes[v.offset + from * size..v.offset + to * size];
        if size == 1 {
            part.fill(raw as u8);
        } else {
            part.chunks_exact_mut(size)
                .for_each(|c| c.copy_from_slice(&raw.to_le_bytes()[..size]));
        }
    }
    Ok(o.into())
}
fn filter(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = valid(cx, a.this, false)?;
    cx.need_function(a.get(0))?;
    let keep = cx.new_array(vec![]);
    let b = Args {
        typed: true,
        ..a.clone()
    };
    array::each(cx, &b, o, n as u64, &mut |cx, _, v, r| {
        if cx.truthy(r) {
            cx.push_raw(keep, v);
        }
        Ok(true)
    })?;
    let n = cx.length_of(keep)?;
    let r = like(cx, o, &[Value::number(n as f64)], true)?;
    for i in 0..n {
        let v = cx.item(keep, i)?;
        put(cx, r, i, v)?;
    }
    Ok(r.into())
}
fn map(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = valid(cx, a.this, false)?;
    cx.need_function(a.get(0))?;
    let r = like(cx, o, &[Value::from(n)], true)?;
    let b = Args {
        typed: true,
        ..a.clone()
    };
    array::each(cx, &b, o, n as u64, &mut |cx, i, _, v| {
        put(cx, r, i, v)?;
        Ok(true)
    })?;
    Ok(r.into())
}
fn set(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, to) = this(cx, a)?;
    if !cx.typed_mutable(o) {
        return Err(cx.type_error("The ArrayBuffer is immutable"));
    }
    let at = cx.to_integer(a.get(1))?;
    if at < 0.0 {
        return Err(cx.range_error("offset is out of bounds"));
    }
    let (_, len) = valid(cx, a.this, true)?;
    let src = a.get(0);
    if let Kind::Typed(from) = cx.kind_of(src) {
        let from = **from;
        let (_, n) = valid(cx, src, false)?;
        if is_big(from.ty) != is_big(to.ty) {
            return Err(cx.type_error("Cannot mix BigInt and other types"));
        }
        if at + n as f64 > len as f64 {
            return Err(cx.range_error("offset is out of bounds"));
        }
        copy(cx, &from, &to, at as usize, n)?;
        return Ok(Value::UNDEFINED);
    }
    let src = cx.to_object(src)?;
    cx.root(src);
    let n = cx.length_of(src)?;
    if at + n as f64 > len as f64 {
        return Err(cx.range_error("offset is out of bounds"));
    }
    for i in 0..n {
        cx.poll()?;
        let top = cx.tmp.len();
        let v = cx.item(src, i)?;
        cx.typed_set(o, at as usize + i as usize, v)?;
        cx.tmp.truncate(top);
    }
    Ok(Value::UNDEFINED)
}
fn slice(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, n) = valid(cx, a.this, false)?;
    let from = cx.to_relative(a.get(0), n as u64, 0)? as usize;
    let to = cx.to_relative(a.get(1), n as u64, n as u64)? as usize;
    let count = to.saturating_sub(from);
    let r = like(cx, o, &[Value::from(count)], true)?;
    if count == 0 {
        return Ok(r.into());
    }
    let (_, now) = valid(cx, a.this, false)?;
    let to = to.min(now);
    let (src, dst) = (view(cx, o), view(cx, r));
    if src.ty != dst.ty {
        for (k, i) in (from..to).enumerate() {
            let v = cx.typed_get(o, i).unwrap_or_default();
            put(cx, r, k as u64, v)?;
        }
        return Ok(r.into());
    }
    let size = src.ty.size();
    let limit = cx.view_len(&dst).unwrap_or(0);
    let same = src.buffer == dst.buffer;
    if same {
        // Byte by byte from the start, as the standard asks when both are over the same bytes.
        if let Kind::Buffer(b) = &mut cx.om(src.buffer).kind {
            for k in 0..(to.saturating_sub(from) * size).min(limit) {
                b.bytes[dst.offset + k] = b.bytes[src.offset + from * size + k];
            }
        }
    } else if from < to {
        let part =
            buf(cx, src.buffer).bytes[src.offset + from * size..src.offset + to * size].to_vec();
        let n = part.len().min(limit);
        if let Kind::Buffer(b) = &mut cx.om(dst.buffer).kind {
            b.bytes[dst.offset..dst.offset + n].copy_from_slice(&part[..n]);
        }
    }
    Ok(r.into())
}
fn subarray(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, v) = this(cx, a)?;
    let n = cx.typed_len(o).unwrap_or(0) as u64;
    let from = cx.to_relative(a.get(0), n, 0)?;
    let start = Value::number((v.offset as u64 + from * v.ty.size() as u64) as f64);
    let r = if v.len.is_none() && a.get(1).is_undefined() {
        like(cx, o, &[v.buffer.into(), start], false)?
    } else {
        let to = cx.to_relative(a.get(1), n, n)?;
        like(
            cx,
            o,
            &[
                v.buffer.into(),
                start,
                Value::number(to.saturating_sub(from) as f64),
            ],
            false,
        )?
    };
    Ok(r.into())
}
fn compare_fn(cx: &mut Cx, f: Value) -> JsResult<()> {
    if f.is_undefined() {
        Ok(())
    } else {
        cx.need_function(f)
    }
}
/// The bytes of the elements in order.
fn sorted(cx: &mut Cx, o: Object, n: usize, f: Value) -> JsResult<Vec<u64>> {
    let v = view(cx, o);
    cx.reserve(n * 16)?;
    if !f.is_undefined() {
        let mut all: Vec<Value> = (0..n)
            .map(|i| cx.typed_get(o, i).unwrap_or_default())
            .collect();
        let keep = all.clone();
        cx.new_array(keep);
        cx.sort_by_function(&mut all, f)?;
        return all.into_iter().map(|x| cx.typed_encode(v.ty, x)).collect();
    }
    let mut all: Vec<u64> = (0..n).map(|i| raw(cx, &v, i)).collect();
    match v.ty {
        ElemType::I8 => all.sort_unstable_by_key(|&x| x as i8),
        ElemType::I16 => all.sort_unstable_by_key(|&x| x as i16),
        ElemType::I32 => all.sort_unstable_by_key(|&x| x as i32),
        ElemType::I64 => all.sort_unstable_by_key(|&x| x as i64),
        ElemType::F16 | ElemType::F32 | ElemType::F64 => {
            let num = |x: u64| match v.ty {
                ElemType::F16 => super::typed::from_half(x as u16),
                ElemType::F32 => f32::from_bits(x as u32) as f64,
                _ => f64::from_bits(x),
            };
            all.sort_by(|&a, &b| {
                let (a, b) = (num(a), num(b));
                match (a.is_nan(), b.is_nan()) {
                    (false, false) => a.total_cmp(&b),
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    _ => Ordering::Less,
                }
            });
        }
        _ => all.sort_unstable(),
    }
    Ok(all)
}

// --- Base64 and hexadecimal.
const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
#[derive(Clone, Copy, PartialEq)]
enum Last {
    Loose,
    Strict,
    Stop,
}
type Decoded = (usize, Vec<u8>, Option<Error>);

fn need_string(cx: &mut Cx, v: Value) -> JsResult<crate::text::Text> {
    match v.as_string() {
        Some(s) => Ok(cx.text(s)),
        None => Err(cx.type_error("The argument must be a string")),
    }
}
fn options(cx: &mut Cx, v: Value) -> JsResult {
    if v.is_undefined() || v.is_object() {
        Ok(v)
    } else {
        Err(cx.type_error("The options must be an object"))
    }
}
fn choice(cx: &mut Cx, opts: Value, name: &str, from: &[&str]) -> JsResult<usize> {
    if opts.is_undefined() {
        return Ok(0);
    }
    let k = cx.key(name);
    let v = cx.get_v(opts, k)?;
    if v.is_undefined() {
        return Ok(0);
    }
    let t = if v.is_string() {
        cx.to_rust_string(v)?
    } else {
        String::new()
    };
    match from.iter().position(|x| *x == t) {
        Some(i) => Ok(i),
        None => Err(cx.type_error(format!("Invalid value for the option {name}"))),
    }
}
fn alphabet(cx: &mut Cx, opts: Value) -> JsResult<bool> {
    Ok(choice(cx, opts, "alphabet", &["base64", "base64url"])? == 1)
}
fn decode_options(cx: &mut Cx, v: Value) -> JsResult<(bool, Last)> {
    let opts = options(cx, v)?;
    let url = alphabet(cx, opts)?;
    let last = choice(
        cx,
        opts,
        "lastChunkHandling",
        &["loose", "strict", "stop-before-partial"],
    )?;
    Ok((url, [Last::Loose, Last::Strict, Last::Stop][last]))
}
fn this_u8(cx: &mut Cx, a: &Args, write: bool) -> JsResult<Object> {
    match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Typed(v) if v.ty == ElemType::U8) => {
            if write && !cx.typed_mutable(o) {
                return Err(cx.type_error("The ArrayBuffer is immutable"));
            }
            Ok(o)
        }
        _ => Err(cx.wrong_this(a, "Uint8Array")),
    }
}
fn u8_len(cx: &mut Cx, o: Object) -> JsResult<usize> {
    valid(cx, o.into(), false).map(|r| r.1)
}
/// How much was read, the bytes and the error, if any.
fn from_base64(cx: &mut Cx, t: &crate::text::Text, url: bool, last: Last, max: usize) -> Decoded {
    let mut out = vec![];
    if max == 0 {
        return (0, out, None);
    }
    let (mut read, mut i) = (0, 0);
    let (mut chunk, mut len) = (0u32, 0);
    let space = |c: u16| matches!(c, 9 | 10 | 12 | 13 | 32);
    let bad = |cx: &mut Cx, read, out, m: &str| (read, out, Some(cx.syntax_error(m)));
    loop {
        while t.get(i).is_some_and(space) {
            i += 1;
        }
        let Some(c) = t.get(i) else {
            if len > 0 {
                if last == Last::Stop {
                    return (read, out, None);
                }
                if last == Last::Strict || len == 1 {
                    return bad(cx, read, out, "The last chunk of base64 is incomplete");
                }
                partial(&mut out, chunk, len);
            }
            return (t.len(), out, None);
        };
        i += 1;
        if c == b'=' as u16 {
            if len < 2 {
                return bad(cx, read, out, "Unexpected padding in base64");
            }
            while t.get(i).is_some_and(space) {
                i += 1;
            }
            if len == 2 {
                if i == t.len() {
                    if last == Last::Stop {
                        return (read, out, None);
                    }
                    return bad(cx, read, out, "Incomplete padding in base64");
                }
                if t.get(i) == Some(b'=' as u16) {
                    i += 1;
                    while t.get(i).is_some_and(space) {
                        i += 1;
                    }
                } else {
                    return bad(cx, read, out, "Incomplete padding in base64");
                }
            }
            if i < t.len() {
                return bad(
                    cx,
                    read,
                    out,
                    "Unexpected characters after the padding of base64",
                );
            }
            let extra = if len == 2 { chunk & 15 } else { chunk & 3 };
            if last == Last::Strict && extra != 0 {
                return bad(cx, read, out, "The last chunk of base64 has extra bits");
            }
            partial(&mut out, chunk, len);
            return (t.len(), out, None);
        }
        let table = if url { URL } else { STANDARD };
        let Some(d) = table.iter().position(|&x| x as u16 == c) else {
            return bad(cx, read, out, "Invalid character in base64");
        };
        let left = max - out.len();
        if left == 1 && len == 2 || left == 2 && len == 3 {
            return (read, out, None);
        }
        chunk = chunk << 6 | d as u32;
        len += 1;
        if len == 4 {
            out.extend([(chunk >> 16) as u8, (chunk >> 8) as u8, chunk as u8]);
            (chunk, len, read) = (0, 0, i);
            if out.len() == max {
                return (read, out, None);
            }
        }
    }
}
fn partial(out: &mut Vec<u8>, chunk: u32, len: i32) {
    if len == 2 {
        out.push((chunk >> 4) as u8);
    } else {
        out.extend([(chunk >> 10) as u8, (chunk >> 2) as u8]);
    }
}
fn from_hex(cx: &mut Cx, t: &crate::text::Text, max: usize) -> Decoded {
    let mut out = vec![];
    if !t.len().is_multiple_of(2) {
        return (
            0,
            out,
            Some(cx.syntax_error("The length of the text in hexadecimal must be even")),
        );
    }
    let digit = |i: usize| char::from_u32(t.at(i) as u32).and_then(|c| c.to_digit(16));
    let mut i = 0;
    while i < t.len() && out.len() < max {
        let (Some(a), Some(b)) = (digit(i), digit(i + 1)) else {
            return (
                i,
                out,
                Some(cx.syntax_error("Invalid character in hexadecimal")),
            );
        };
        out.push((a * 16 + b) as u8);
        i += 2;
    }
    (i, out, None)
}
fn put_bytes(cx: &mut Cx, o: Object, (read, bytes, e): Decoded) -> JsResult {
    if let Some(to) = cx.bytes_mut(o)
        && let Some(to) = to.get_mut(..bytes.len())
    {
        to.copy_from_slice(&bytes);
    }
    if let Some(e) = e {
        return Err(e);
    }
    let r = cx.new_object();
    cx.put(r, "read", Value::from(read));
    cx.put(r, "written", Value::from(bytes.len()));
    Ok(r.into())
}
