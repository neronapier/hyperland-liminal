//! Buffers of bytes and the arrays over them.
use crate::bigint::BigInt;
use crate::cx::*;
use crate::kinds::*;
use crate::value::*;
impl ElemType {
    pub const fn size(self) -> usize {
        match self {
            ElemType::I8 | ElemType::U8 | ElemType::U8C => 1,
            ElemType::I16 | ElemType::U16 | ElemType::F16 => 2,
            ElemType::I32 | ElemType::U32 | ElemType::F32 => 4,
            _ => 8,
        }
    }
    pub(crate) fn proto(self) -> Intr {
        use Intr::*;
        [
            I8Proto, U8Proto, U8CProto, I16Proto, U16Proto, I32Proto, U32Proto, F16Proto, F32Proto,
            F64Proto, I64Proto, U64Proto,
        ][self as usize]
    }
    pub fn name(self) -> &'static str {
        [
            "Int8Array",
            "Uint8Array",
            "Uint8ClampedArray",
            "Int16Array",
            "Uint16Array",
            "Int32Array",
            "Uint32Array",
            "Float16Array",
            "Float32Array",
            "Float64Array",
            "BigInt64Array",
            "BigUint64Array",
        ][self as usize]
    }
}
impl Cx {
    /// If a key is numeric for a typed array: the index, or nothing when it cannot be one.
    pub(crate) fn typed_key(&mut self, k: PropKey) -> Option<Option<usize>> {
        match k {
            PropKey::Index(i) => Some(Some(i as usize)),
            PropKey::Sym(_) => None,
            PropKey::Str(s) => {
                let t = self.heap.text(s);
                let c = t.get(0)?;
                // Only what begins like a number can be the text of one.
                if !(c == b'-' as u16
                    || c == b'I' as u16
                    || c == b'N' as u16
                    || (48..58).contains(&c))
                {
                    return None;
                }
                let t = t.to_string();
                if t == "-0" {
                    return Some(None);
                }
                let f = crate::convert::text_to_number(&t.as_str().into());
                if crate::convert::number_to_string(f) != t {
                    return None;
                }
                Some((f >= 0.0 && f.fract() == 0.0 && f < 9e15).then_some(f as usize))
            }
        }
    }
    pub(crate) fn typed_get(&mut self, o: Object, i: usize) -> Option<Value> {
        let Kind::Typed(t) = self.kind(o) else {
            return None;
        };
        let t = **t;
        self.typed_read_big(&t, i)
    }
    /// The element of a view that is not of big integers.
    #[inline]
    pub(crate) fn typed_read(&self, t: &View, i: usize) -> Option<Value> {
        let n = t.ty.size();
        let at = i.checked_mul(n)?;
        if at + n > self.view_len(t)? {
            return None;
        }
        let Kind::Buffer(b) = self.kind(t.buffer) else {
            return None;
        };
        decode(t.ty, b.bytes.get(t.offset + at..t.offset + at + n)?)
    }
    pub(crate) fn typed_read_big(&mut self, t: &View, i: usize) -> Option<Value> {
        if !matches!(t.ty, ElemType::I64 | ElemType::U64) {
            return self.typed_read(t, i);
        }
        let at = i.checked_mul(8)?;
        if at + 8 > self.view_len(t)? {
            return None;
        }
        let Kind::Buffer(b) = self.kind(t.buffer) else {
            return None;
        };
        let raw = b
            .bytes
            .get(t.offset + at..t.offset + at + 8)?
            .try_into()
            .map(u64::from_le_bytes)
            .ok()?;
        Some(self.raw_value(t.ty, raw))
    }
    /// The value of some little-endian bytes.
    pub(crate) fn raw_value(&mut self, ty: ElemType, raw: u64) -> Value {
        match ty {
            ElemType::I64 => self.new_big(BigInt::from_i64(raw as i64)),
            ElemType::U64 => self.new_big(BigInt::from_u64(raw)),
            _ => decode(ty, &raw.to_le_bytes()[..ty.size()]).unwrap_or_default(),
        }
    }
    pub(crate) fn typed_mutable(&self, o: Object) -> bool {
        match self.kind(o) {
            Kind::Typed(t) | Kind::DataView(t) => {
                !matches!(self.kind(t.buffer), Kind::Buffer(b) if b.immutable)
            }
            _ => true,
        }
    }
    /// Converts a value to the bytes of an element.
    #[inline]
    pub(crate) fn typed_encode(&mut self, ty: ElemType, v: Value) -> JsResult<u64> {
        if matches!(ty, ElemType::I64 | ElemType::U64) {
            return Ok(self.to_bigint(v)?.low_u64());
        }
        if let Some(i) = v.as_int() {
            match ty {
                ElemType::I8
                | ElemType::U8
                | ElemType::I16
                | ElemType::U16
                | ElemType::I32
                | ElemType::U32 => {
                    return Ok(i as u32 as u64);
                }
                ElemType::U8C => return Ok(i.clamp(0, 255) as u64),
                _ => {}
            }
        }
        let f = self.to_number(v)?;
        Ok(match ty {
            ElemType::F64 => f.to_bits(),
            ElemType::F32 => (f as f32).to_bits() as u64,
            ElemType::F16 => to_half(f) as u64,
            ElemType::U8C => f.round_ties_even().clamp(0.0, 255.0) as u64,
            _ => crate::convert::f64_to_i32(f) as u32 as u64,
        })
    }
    /// Out of range it does nothing.
    #[inline]
    pub(crate) fn typed_write(&mut self, t: &View, i: usize, raw: u64) {
        let n = t.ty.size();
        let Some(at) = i.checked_mul(n) else { return };
        if self.view_len(t).is_none_or(|len| at + n > len) {
            return;
        }
        if let Kind::Buffer(b) = &mut self.om(t.buffer).kind
            && let Some(to) = b.bytes.get_mut(t.offset + at..t.offset + at + n)
        {
            match n {
                1 => to[0] = raw as u8,
                2 => to.copy_from_slice(&(raw as u16).to_le_bytes()),
                4 => to.copy_from_slice(&(raw as u32).to_le_bytes()),
                _ => to.copy_from_slice(&raw.to_le_bytes()),
            }
        }
    }
    pub(crate) fn typed_set(&mut self, o: Object, i: usize, v: Value) -> JsResult<()> {
        let Kind::Typed(t) = self.kind(o) else {
            return Ok(());
        };
        let t = **t;
        let raw = self.typed_encode(t.ty, v)?;
        self.typed_write(&t, i, raw);
        Ok(())
    }
    /// Only the conversion, which may throw.
    pub(crate) fn typed_convert(&mut self, o: Object, v: Value) -> JsResult<()> {
        let Kind::Typed(t) = self.kind(o) else {
            return Ok(());
        };
        let ty = t.ty;
        self.typed_encode(ty, v).map(|_| ())
    }
    /// In elements; `None` if the buffer is detached or too short.
    pub(crate) fn typed_len(&self, o: Object) -> Option<usize> {
        let Kind::Typed(t) = self.kind(o) else {
            return None;
        };
        self.view_len(t).map(|n| n / t.ty.size())
    }
    /// In bytes.
    pub(crate) fn view_len(&self, t: &View) -> Option<usize> {
        let Kind::Buffer(b) = self.kind(t.buffer) else {
            return None;
        };
        if b.detached || t.offset > b.bytes.len() {
            return None;
        }
        let left = b.bytes.len() - t.offset;
        match t.len {
            Some(n) => Some(n * t.ty.size()).filter(|&n| n <= left),
            None => Some(left / t.ty.size() * t.ty.size()),
        }
    }
}

#[inline]
fn decode(ty: ElemType, b: &[u8]) -> Option<Value> {
    Some(match (ty, b) {
        (ElemType::I8, &[a]) => Value::int(a as i8 as i32),
        (ElemType::U8 | ElemType::U8C, &[a]) => Value::int(a as i32),
        (ElemType::I16, &[a, b]) => Value::int(i16::from_le_bytes([a, b]) as i32),
        (ElemType::U16, &[a, b]) => Value::int(u16::from_le_bytes([a, b]) as i32),
        (ElemType::F16, &[a, b]) => Value::number(from_half(u16::from_le_bytes([a, b]))),
        (ElemType::I32, &[a, b, c, d]) => Value::int(i32::from_le_bytes([a, b, c, d])),
        (ElemType::U32, &[a, b, c, d]) => Value::from(u32::from_le_bytes([a, b, c, d])),
        (ElemType::F32, &[a, b, c, d]) => Value::number(f32::from_le_bytes([a, b, c, d]) as f64),
        (ElemType::F64, &[a, b, c, d, e, f, g, h]) => {
            Value::number(f64::from_le_bytes([a, b, c, d, e, f, g, h]))
        }
        _ => return None,
    })
}
/// Rounds to the nearest half-precision number, ties to even.
pub(crate) fn to_half(f: f64) -> u16 {
    let sign = if f.is_sign_negative() { 0x8000 } else { 0 };
    let a = f.abs();
    if f.is_nan() {
        return 0x7E00;
    }
    if a >= 65520.0 {
        return sign | 0x7C00;
    }
    if a < 6.103515625e-5 {
        // In units of the smallest one; 1024 of them are the first normal number.
        return sign | (a * 16777216.0).round_ties_even() as u16;
    }
    let e = (a.to_bits() >> 52) as i32 - 1023;
    let m = (a / 2f64.powi(e) * 1024.0).round_ties_even() as u32;
    sign | (((e + 15) as u32) * 1024 + m - 1024) as u16
}
pub(crate) fn from_half(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = ((h >> 10 & 31) as i32, (h & 1023) as f64);
    sign * match e {
        0 => m / 16777216.0,
        31 if m == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + m / 1024.0) * 2f64.powi(e - 15),
    }
}
