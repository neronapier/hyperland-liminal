//! `ArrayBuffer`, `SharedArrayBuffer`, `DataView` and `Atomics`.
use super::*;

pub(super) const TYPES: [ElemType; 12] = [
    ElemType::I8,
    ElemType::U8,
    ElemType::U8C,
    ElemType::I16,
    ElemType::U16,
    ElemType::I32,
    ElemType::U32,
    ElemType::F16,
    ElemType::F32,
    ElemType::F64,
    ElemType::I64,
    ElemType::U64,
];

impl Cx {
    pub(crate) fn init_buffer(&mut self) {
        // ArrayBuffer.
        let c = self.constructor(
            "ArrayBuffer",
            1,
            |cx, a| construct(cx, a, false),
            Intr::BufferProto,
        );
        self.set_intr(Intr::Buffer, c);
        self.add_species(c);
        self.method(c, "isView", 1, |cx, a| {
            Ok(matches!(cx.kind_of(a.get(0)), Kind::Typed(_) | Kind::DataView(_)).into())
        });
        let p = self.intr(Intr::BufferProto);
        self.methods(
            p,
            &[
                ("resize", 1, |cx, a| {
                    let o = this(cx, a, false)?;
                    let Some(max) = buf(cx, o).max else {
                        return Err(cx.type_error("The ArrayBuffer is not resizable"));
                    };
                    let n = cx.to_index(a.get(0))?;
                    alive(cx, o)?;
                    resize(cx, o, n, max)
                }),
                ("slice", 2, |cx, a| slice(cx, a, false, false)),
                ("sliceToImmutable", 2, |cx, a| slice(cx, a, false, true)),
                ("transfer", 0, |cx, a| transfer(cx, a, true, false)),
                ("transferToFixedLength", 0, |cx, a| {
                    transfer(cx, a, false, false)
                }),
                ("transferToImmutable", 0, |cx, a| {
                    transfer(cx, a, false, true)
                }),
            ],
        );
        self.getters(
            p,
            &[
                ("byteLength", |cx, a| {
                    this(cx, a, false).map(|o| Value::from(buf(cx, o).bytes.len()))
                }),
                ("maxByteLength", |cx, a| {
                    let o = this(cx, a, false)?;
                    let b = buf(cx, o);
                    Ok(Value::from(if b.detached {
                        0
                    } else {
                        b.max.unwrap_or(b.bytes.len())
                    }))
                }),
                ("resizable", |cx, a| {
                    this(cx, a, false).map(|o| buf(cx, o).max.is_some().into())
                }),
                ("detached", |cx, a| {
                    this(cx, a, false).map(|o| buf(cx, o).detached.into())
                }),
                ("immutable", |cx, a| {
                    this(cx, a, false).map(|o| buf(cx, o).immutable.into())
                }),
            ],
        );
        self.tag(p, "ArrayBuffer");

        // SharedArrayBuffer.
        let c = self.constructor(
            "SharedArrayBuffer",
            1,
            |cx, a| construct(cx, a, true),
            Intr::SharedBufferProto,
        );
        self.set_intr(Intr::SharedBuffer, c);
        self.add_species(c);
        let p = self.intr(Intr::SharedBufferProto);
        self.methods(
            p,
            &[
                ("grow", 1, |cx, a| {
                    let o = this(cx, a, true)?;
                    let Some(max) = buf(cx, o).max else {
                        return Err(cx.type_error("The buffer is not growable"));
                    };
                    let n = cx.to_index(a.get(0))?;
                    if n < buf(cx, o).bytes.len() as u64 {
                        return Err(cx.range_error("A SharedArrayBuffer cannot shrink"));
                    }
                    resize(cx, o, n, max)
                }),
                ("slice", 2, |cx, a| slice(cx, a, true, false)),
            ],
        );
        self.getters(
            p,
            &[
                ("byteLength", |cx, a| {
                    this(cx, a, true).map(|o| Value::from(buf(cx, o).bytes.len()))
                }),
                ("maxByteLength", |cx, a| {
                    let o = this(cx, a, true)?;
                    let b = buf(cx, o);
                    Ok(Value::from(b.max.unwrap_or(b.bytes.len())))
                }),
                ("growable", |cx, a| {
                    this(cx, a, true).map(|o| buf(cx, o).max.is_some().into())
                }),
            ],
        );
        self.tag(p, "SharedArrayBuffer");
        self.init_data_view();
        self.init_atomics();
    }
    fn init_data_view(&mut self) {
        self.constructor("DataView", 1, data_view, Intr::DataViewProto);
        let p = self.intr(Intr::DataViewProto);
        self.getters(
            p,
            &[
                ("buffer", |cx, a| this_view(cx, a).map(|v| v.buffer.into())),
                ("byteLength", |cx, a| {
                    let v = this_view(cx, a)?;
                    Ok(Value::from(cx.view_len(&v).unwrap_or(0)))
                }),
                ("byteOffset", |cx, a| {
                    let v = this_view(cx, a)?;
                    let n = cx.view_len(&v);
                    Ok(Value::from(n.map_or(0, |_| v.offset)))
                }),
            ],
        );
        macro_rules! rw {
            ($($i:literal $get:literal $set:literal),* $(,)?) => {
                self.methods(p, &[$(
                    ($get, 1, |cx, a| read_view(cx, a, TYPES[$i])),
                    ($set, 2, |cx, a| write_view(cx, a, TYPES[$i])),
                )*]);
            };
        }
        rw! {
            0 "getInt8" "setInt8", 1 "getUint8" "setUint8", 3 "getInt16" "setInt16", 4 "getUint16" "setUint16",
            5 "getInt32" "setInt32", 6 "getUint32" "setUint32", 7 "getFloat16" "setFloat16",
            8 "getFloat32" "setFloat32", 9 "getFloat64" "setFloat64", 10 "getBigInt64" "setBigInt64",
            11 "getBigUint64" "setBigUint64",
        }
        self.tag(p, "DataView");
    }
    fn init_atomics(&mut self) {
        let o = self.namespace("Atomics");
        self.methods(
            o,
            &[
                ("add", 3, |cx, a| modify(cx, a, |x, y| x.wrapping_add(y))),
                ("and", 3, |cx, a| modify(cx, a, |x, y| x & y)),
                ("exchange", 3, |cx, a| modify(cx, a, |_, y| y)),
                ("or", 3, |cx, a| modify(cx, a, |x, y| x | y)),
                ("sub", 3, |cx, a| modify(cx, a, |x, y| x.wrapping_sub(y))),
                ("xor", 3, |cx, a| modify(cx, a, |x, y| x ^ y)),
                ("compareExchange", 4, |cx, a| {
                    let (o, v) = integer_array(cx, a, false, true)?;
                    let i = atomic_index(cx, o, a.get(1))?;
                    let mask = u64::MAX >> (64 - v.ty.size() * 8);
                    let expected = cx.typed_encode(v.ty, a.get(2))? & mask;
                    let new = cx.typed_encode(v.ty, a.get(3))?;
                    still(cx, o, i)?;
                    let old = raw(cx, &v, i);
                    if old == expected {
                        cx.typed_write(&v, i, new);
                    }
                    Ok(cx.raw_value(v.ty, old))
                }),
                ("isLockFree", 1, |cx, a| {
                    let n = cx.to_integer(a.get(0))?;
                    Ok([1.0, 2.0, 4.0, 8.0].contains(&n).into())
                }),
                ("load", 2, |cx, a| {
                    let (o, v) = integer_array(cx, a, false, false)?;
                    let i = atomic_index(cx, o, a.get(1))?;
                    still(cx, o, i)?;
                    let old = raw(cx, &v, i);
                    Ok(cx.raw_value(v.ty, old))
                }),
                ("store", 3, |cx, a| {
                    let (o, v) = integer_array(cx, a, false, true)?;
                    let i = atomic_index(cx, o, a.get(1))?;
                    let n = if matches!(v.ty, ElemType::I64 | ElemType::U64) {
                        let b = cx.to_bigint(a.get(2))?;
                        cx.new_big((*b).clone())
                    } else {
                        Value::number(cx.to_integer(a.get(2))? + 0.0)
                    };
                    let new = cx.typed_encode(v.ty, n)?;
                    still(cx, o, i)?;
                    cx.typed_write(&v, i, new);
                    Ok(n)
                }),
                ("wait", 4, |cx, a| {
                    let (o, v) = integer_array(cx, a, true, false)?;
                    if !buf(cx, v.buffer).shared {
                        return Err(cx.type_error("Atomics.wait needs a shared array"));
                    }
                    atomic_index(cx, o, a.get(1))?;
                    cx.typed_encode(v.ty, a.get(2))?;
                    cx.to_number(a.get(3))?;
                    Err(cx.type_error("Atomics.wait cannot be called in this context"))
                }),
                ("notify", 3, |cx, a| {
                    let (o, _) = integer_array(cx, a, true, false)?;
                    atomic_index(cx, o, a.get(1))?;
                    if !a.get(2).is_undefined() {
                        cx.to_integer(a.get(2))?;
                    }
                    // Nobody can be waiting: `wait` is not allowed here.
                    Ok(Value::int(0))
                }),
                ("pause", 0, |cx, a| {
                    let v = a.get(0);
                    if !v.is_undefined()
                        && v.as_number()
                            .is_none_or(|f| !f.is_finite() || f.trunc() != f)
                    {
                        return Err(
                            cx.type_error("The argument of Atomics.pause must be an integer")
                        );
                    }
                    Ok(Value::UNDEFINED)
                }),
            ],
        );
    }
    /// A buffer full of zeros.
    pub(super) fn alloc_bytes(&mut self, n: u64) -> JsResult<Vec<u8>> {
        if n > 1 << 33 {
            return Err(self.range_error("Array buffer allocation failed"));
        }
        self.reserve(n as usize)?;
        Ok(vec![0; n as usize])
    }
}

const GONE: &str = "The ArrayBuffer is detached";
static EMPTY: Buffer = Buffer {
    bytes: vec![],
    max: None,
    detached: true,
    shared: false,
    immutable: false,
};
pub(super) fn buf(cx: &Cx, o: Object) -> &Buffer {
    match cx.kind(o) {
        Kind::Buffer(b) => b,
        _ => &EMPTY,
    }
}
fn buf_mut(cx: &mut Cx, o: Object) -> Option<&mut Buffer> {
    match &mut cx.om(o).kind {
        Kind::Buffer(b) => Some(b),
        _ => None,
    }
}
fn this(cx: &mut Cx, a: &Args, shared: bool) -> JsResult<Object> {
    match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Buffer(b) if b.shared == shared) => Ok(o),
        _ => Err(cx.wrong_this(
            a,
            if shared {
                "SharedArrayBuffer"
            } else {
                "ArrayBuffer"
            },
        )),
    }
}
fn alive(cx: &mut Cx, o: Object) -> JsResult<()> {
    if buf(cx, o).detached {
        Err(cx.type_error(GONE))
    } else {
        Ok(())
    }
}
fn construct(cx: &mut Cx, a: &Args, shared: bool) -> JsResult {
    cx.need_new(
        a,
        if shared {
            "SharedArrayBuffer"
        } else {
            "ArrayBuffer"
        },
    )?;
    let n = cx.to_index(a.get(0))?;
    let mut max = None;
    if a.get(1).is_object() {
        let m = cx.get_v(a.get(1), PropKey::Str(atom::max_byte_length))?;
        if !m.is_undefined() {
            max = Some(cx.to_index(m)?);
        }
    }
    let proto = if shared {
        Intr::SharedBufferProto
    } else {
        Intr::BufferProto
    };
    if max.is_some_and(|m| n > m) {
        return Err(cx.range_error("Invalid array buffer max length"));
    }
    let o = cx.create(a, proto, Kind::Ordinary)?;
    if max.is_some_and(|m| m > 1 << 33) {
        return Err(cx.range_error("Array buffer allocation failed"));
    }
    let bytes = cx.alloc_bytes(n)?;
    cx.heap.bytes += bytes.len();
    let max = max.map(|m| m as usize);
    cx.om(o).kind = Kind::Buffer(Box::new(Buffer {
        bytes,
        max,
        shared,
        ..Default::default()
    }));
    Ok(o.into())
}
fn resize(cx: &mut Cx, o: Object, n: u64, max: usize) -> JsResult {
    if n > max as u64 {
        return Err(cx.range_error("The new length is over the maximum"));
    }
    let more = (n as usize).saturating_sub(buf(cx, o).bytes.len());
    cx.reserve(more)?;
    cx.heap.bytes += more;
    if let Some(b) = buf_mut(cx, o) {
        b.bytes.resize(n as usize, 0);
    }
    Ok(Value::UNDEFINED)
}
fn slice(cx: &mut Cx, a: &Args, shared: bool, immutable: bool) -> JsResult {
    let o = this(cx, a, shared)?;
    alive(cx, o)?;
    let n = buf(cx, o).bytes.len() as u64;
    let from = cx.to_relative(a.get(0), n, 0)?;
    let to = cx.to_relative(a.get(1), n, n)?.max(from);
    if immutable {
        alive(cx, o)?;
        let Some(bytes) = buf(cx, o)
            .bytes
            .get(from as usize..to as usize)
            .map(<[u8]>::to_vec)
        else {
            return Err(cx.range_error("The buffer has shrunk"));
        };
        let b = Buffer {
            bytes,
            immutable,
            ..Default::default()
        };
        return Ok(cx
            .new_intr(Intr::BufferProto, Kind::Buffer(Box::new(b)))
            .into());
    }
    let c = cx.species(
        o,
        if shared {
            Intr::SharedBuffer
        } else {
            Intr::Buffer
        },
    )?;
    let r = cx.construct(c, &[Value::number((to - from) as f64)])?;
    let r = match r.as_object() {
        Some(r) if matches!(cx.kind(r), Kind::Buffer(b) if b.shared == shared) => r,
        _ => return Err(cx.type_error("The species constructor did not return a buffer")),
    };
    alive(cx, r)?;
    if r == o {
        return Err(cx.type_error("The species constructor returned the same buffer"));
    }
    if (buf(cx, r).bytes.len() as u64) < to - from {
        return Err(cx.type_error("The species constructor returned a buffer that is too small"));
    }
    if buf(cx, r).immutable {
        return Err(cx.type_error("The species constructor returned an immutable buffer"));
    }
    alive(cx, o)?;
    let b = &buf(cx, o).bytes;
    let part = b[(from as usize).min(b.len())..(to as usize).min(b.len())].to_vec();
    if let Some(b) = buf_mut(cx, r) {
        b.bytes[..part.len()].copy_from_slice(&part);
    }
    Ok(r.into())
}
fn transfer(cx: &mut Cx, a: &Args, keep: bool, immutable: bool) -> JsResult {
    let o = this(cx, a, false)?;
    let n = if a.get(0).is_undefined() {
        buf(cx, o).bytes.len() as u64
    } else {
        cx.to_index(a.get(0))?
    };
    alive(cx, o)?;
    if buf(cx, o).immutable {
        return Err(cx.type_error("An immutable ArrayBuffer cannot be transferred"));
    }
    let max = buf(cx, o).max.filter(|_| keep);
    if max.is_some_and(|m| n > m as u64) || n > 1 << 33 {
        return Err(cx.range_error("Invalid array buffer length"));
    }
    let more = (n as usize).saturating_sub(buf(cx, o).bytes.len());
    cx.reserve(more)?;
    let mut bytes = cx.detach_buffer(o).unwrap_or_default();
    bytes.resize(n as usize, 0);
    let b = Buffer {
        bytes,
        max,
        immutable,
        ..Default::default()
    };
    Ok(cx
        .new_intr(Intr::BufferProto, Kind::Buffer(Box::new(b)))
        .into())
}

// --- DataView.
fn data_view(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "DataView")?;
    let b = match a.get(0).as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Buffer(_)) => o,
        _ => {
            return Err(
                cx.type_error("First argument to DataView constructor must be an ArrayBuffer")
            );
        }
    };
    let offset = cx.to_index(a.get(1))?;
    alive(cx, b)?;
    let check = |cx: &mut Cx, len: Option<u64>| {
        let size = buf(cx, b).bytes.len() as u64;
        if offset > size {
            return Err(cx.range_error(format!(
                "Start offset {offset} is outside the bounds of the buffer"
            )));
        }
        if len.is_some_and(|n| offset + n > size) {
            return Err(cx.range_error("Invalid DataView length"));
        }
        Ok(size)
    };
    let size = check(cx, None)?;
    let len = if a.get(2).is_undefined() {
        if buf(cx, b).max.is_some() {
            None
        } else {
            Some(size - offset)
        }
    } else {
        let n = cx.to_index(a.get(2))?;
        if offset + n > size {
            return Err(cx.range_error("Invalid DataView length"));
        }
        Some(n)
    };
    let o = cx.create(a, Intr::DataViewProto, Kind::Ordinary)?;
    alive(cx, b)?;
    check(cx, len)?;
    let view = View {
        ty: ElemType::U8,
        buffer: b,
        offset: offset as usize,
        len: len.map(|n| n as usize),
    };
    cx.om(o).kind = Kind::DataView(Box::new(view));
    Ok(o.into())
}
fn this_view(cx: &mut Cx, a: &Args) -> JsResult<View> {
    match cx.kind_of(a.this) {
        Kind::DataView(v) => Ok(**v),
        _ => Err(cx.wrong_this(a, "DataView")),
    }
}
fn view_size(cx: &mut Cx, v: &View) -> JsResult<usize> {
    cx.view_len(v)
        .ok_or_else(|| cx.type_error("The buffer of the DataView is detached or too short"))
}
fn read_view(cx: &mut Cx, a: &Args, ty: ElemType) -> JsResult {
    let v = this_view(cx, a)?;
    let i = cx.to_index(a.get(0))?;
    let little = cx.truthy(a.get(1));
    let n = view_size(cx, &v)?;
    if i.saturating_add(ty.size() as u64) > n as u64 {
        return Err(cx.range_error("Offset is outside the bounds of the DataView"));
    }
    let at = v.offset + i as usize;
    let mut raw = [0u8; 8];
    let b = &buf(cx, v.buffer).bytes[at..at + ty.size()];
    raw[..b.len()].copy_from_slice(b);
    if !little {
        raw[..ty.size()].reverse();
    }
    Ok(cx.raw_value(ty, u64::from_le_bytes(raw)))
}
fn write_view(cx: &mut Cx, a: &Args, ty: ElemType) -> JsResult {
    let v = this_view(cx, a)?;
    if buf(cx, v.buffer).immutable {
        return Err(cx.type_error("The ArrayBuffer is immutable"));
    }
    let i = cx.to_index(a.get(0))?;
    let raw = cx.typed_encode(ty, a.get(1))?;
    let little = cx.truthy(a.get(2));
    let n = view_size(cx, &v)?;
    if i.saturating_add(ty.size() as u64) > n as u64 {
        return Err(cx.range_error("Offset is outside the bounds of the DataView"));
    }
    let mut raw = raw.to_le_bytes();
    if !little {
        raw[..ty.size()].reverse();
    }
    let at = v.offset + i as usize;
    if let Some(b) = buf_mut(cx, v.buffer) {
        b.bytes[at..at + ty.size()].copy_from_slice(&raw[..ty.size()]);
    }
    Ok(Value::UNDEFINED)
}

// --- Atomics. One thread: every operation is atomic already.
fn integer_array(cx: &mut Cx, a: &Args, wait: bool, write: bool) -> JsResult<(Object, View)> {
    let (o, v) = match (a.get(0).as_object(), cx.kind_of(a.get(0))) {
        (Some(o), Kind::Typed(v)) => (o, **v),
        _ => return Err(cx.type_error("The first argument must be an integer typed array")),
    };
    let fine = match v.ty {
        ElemType::I32 | ElemType::I64 => true,
        ElemType::F16 | ElemType::F32 | ElemType::F64 | ElemType::U8C => false,
        _ => !wait,
    };
    if !fine {
        return Err(cx.type_error("The typed array is not of a type that Atomics can use"));
    }
    if write && buf(cx, v.buffer).immutable {
        return Err(cx.type_error("The ArrayBuffer is immutable"));
    }
    if cx.typed_len(o).is_none() {
        return Err(cx.type_error(GONE));
    }
    Ok((o, v))
}
/// The scripts called in between may have made the buffer smaller.
fn still(cx: &mut Cx, o: Object, i: usize) -> JsResult<()> {
    match cx.typed_len(o) {
        None => Err(cx.type_error(GONE)),
        Some(n) if i >= n => Err(cx.range_error("Invalid atomic access index")),
        _ => Ok(()),
    }
}
fn atomic_index(cx: &mut Cx, o: Object, i: Value) -> JsResult<usize> {
    let n = cx.typed_len(o).unwrap_or(0);
    let i = cx.to_index(i)?;
    if i >= n as u64 {
        return Err(cx.range_error("Invalid atomic access index"));
    }
    Ok(i as usize)
}
fn raw(cx: &Cx, v: &View, i: usize) -> u64 {
    let n = v.ty.size();
    let at = v.offset + i * n;
    let mut out = [0u8; 8];
    if let Some(b) = buf(cx, v.buffer).bytes.get(at..at + n) {
        out[..n].copy_from_slice(b);
    }
    u64::from_le_bytes(out)
}
fn modify(cx: &mut Cx, a: &Args, f: fn(u64, u64) -> u64) -> JsResult {
    let (o, v) = integer_array(cx, a, false, true)?;
    let i = atomic_index(cx, o, a.get(1))?;
    let y = cx.typed_encode(v.ty, a.get(2))?;
    still(cx, o, i)?;
    let old = raw(cx, &v, i);
    cx.typed_write(&v, i, f(old, y));
    Ok(cx.raw_value(v.ty, old))
}
