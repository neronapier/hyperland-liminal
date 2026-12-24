//! Buffers of bytes and the arrays over them.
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
    pub(crate) fn typed_key(&mut self, _k: PropKey) -> Option<Option<usize>> {
        None
    }
    pub(crate) fn typed_get(&mut self, _o: Object, _i: usize) -> Option<Value> {
        None
    }
    pub(crate) fn typed_mutable(&self, _o: Object) -> bool {
        true
    }
    pub(crate) fn typed_set(&mut self, _o: Object, _i: usize, _v: Value) -> JsResult<()> {
        Ok(())
    }
    pub(crate) fn typed_convert(&mut self, _o: Object, _v: Value) -> JsResult<()> {
        Ok(())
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
