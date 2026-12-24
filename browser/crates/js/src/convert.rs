//! Conversions between types, comparisons, and numbers as text.
use crate::atoms::{atom, sym};
use crate::bigint::BigInt;
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::text::Text;
use crate::value::*;
use std::cmp::Ordering;

#[derive(Clone, Copy, PartialEq)]
pub enum Hint {
    Default,
    Number,
    String,
}

pub(crate) fn is_space(c: u32) -> bool {
    matches!(c, 9..=13 | 32 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF)
}
pub(crate) fn trim(t: &Text, start: bool, end: bool) -> (usize, usize) {
    let (mut a, mut b) = (0, t.len());
    while start && a < b && is_space(t.at(a) as u32) {
        a += 1;
    }
    while end && b > a && is_space(t.at(b - 1) as u32) {
        b -= 1;
    }
    (a, b)
}

/// The shortest decimal digits that give back `f`, and the position of the point. `f` is finite and positive.
pub(crate) fn digits(f: f64) -> (Vec<u8>, i32) {
    let s = format!("{f:e}");
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    (
        m.bytes().filter(u8::is_ascii_digit).collect(),
        e.parse::<i32>().unwrap_or(0) + 1,
    )
}
pub(crate) fn number_to_string(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f == 0.0 {
        return "0".into();
    }
    if f.is_infinite() {
        return if f > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if f.trunc() == f && f.abs() < 1e15 {
        return (f as i64).to_string();
    }
    if (1e-6..1e21).contains(&f.abs()) {
        let s = f.to_string();
        let decimals = s.split_once('.').map_or(0, |(_, d)| d.len());
        // With fewer digits there is nothing in the middle: it would be further than the next number.
        if s.len() < 16 || s.trim_end_matches('0').len() < 16 {
            return s;
        }
        return even(f, decimals).unwrap_or(s);
    }
    let s = format!("{f:e}");
    if s.contains("e-") {
        s
    } else {
        s.replace('e', "e+")
    }
}
/// When `f` is just in the middle of the two shortest texts, Rust takes the one further from zero, and browsers the
/// even one.
fn even(f: f64, decimals: usize) -> Option<String> {
    // In the middle, `f` has just one more digit: few numbers have so few.
    if (f * 2f64.powi(decimals as i32 + 1)).fract() != 0.0 {
        return None;
    }
    let s = if decimals > 0 {
        format!("{f:.decimals$}")
    } else {
        let (d, n) = digits(f.abs());
        let exact = format!("{f:.*e}", d.len() - 1);
        let mut s = exact.split_once('e')?.0.replace('.', "");
        s.extend(std::iter::repeat_n('0', (n as usize).checked_sub(d.len())?));
        s
    };
    (s.parse() == Ok(f)).then_some(s)
}
pub(crate) fn number_to_radix(f: f64, radix: u32) -> String {
    if !f.is_finite() || radix == 10 {
        return number_to_string(f);
    }
    let digit = |d: u32| char::from_digit(d, radix).unwrap_or('0');
    let v = f.abs();
    let (mut int, mut frac) = (v.floor(), v - v.floor());
    let r = radix as f64;
    // Digits until what is left is below the precision of the number, as V8 does.
    let mut delta = 0.5 * (f64::from_bits(v.to_bits() + 1) - v);
    delta = delta.max(f64::from_bits(1));
    let mut tail: Vec<u32> = vec![];
    if frac >= delta {
        loop {
            frac *= r;
            delta *= r;
            let d = frac as u32;
            tail.push(d);
            frac -= d as f64;
            if (frac > 0.5 || frac == 0.5 && d & 1 == 1) && frac + delta > 1.0 {
                loop {
                    match tail.pop() {
                        None => {
                            int += 1.0;
                            break;
                        }
                        Some(d) if d + 1 < radix => {
                            tail.push(d + 1);
                            break;
                        }
                        _ => {}
                    }
                }
                break;
            }
            if frac < delta {
                break;
            }
        }
    }
    let mut s = BigInt::from_f64(int).to_radix(radix);
    if !tail.is_empty() {
        s.push('.');
        s.extend(tail.iter().map(|&d| digit(d)));
    }
    if f < 0.0 { format!("-{s}") } else { s }
}
pub(crate) fn parse_decimal(s: &str) -> Option<f64> {
    let ok = s
        .bytes()
        .all(|c| matches!(c, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'));
    if ok { s.parse().ok() } else { None }
}
/// Digits of any length in a base that is not ten, correctly rounded.
pub(crate) fn parse_radix(s: &[u8], radix: u32) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    if s.len() <= 10 {
        let mut n = 0u64;
        for &c in s {
            n = n * radix as u64 + (c as char).to_digit(radix)? as u64;
        }
        return Some(n as f64);
    }
    let s = s
        .iter()
        .position(|&c| c != b'0')
        .map_or(&s[s.len() - 1..], |i| &s[i..]);
    if s.len() > 1100 {
        return s
            .iter()
            .all(|&c| (c as char).is_digit(radix))
            .then_some(f64::INFINITY);
    }
    BigInt::parse(s, radix).map(|b| b.to_f64())
}
pub(crate) fn text_to_number(t: &Text) -> f64 {
    let (a, b) = trim(t, true, true);
    if a == b {
        return 0.0;
    }
    let t = t.slice(a, b);
    let Some(s) = t.as_ascii() else {
        return f64::NAN;
    };
    let b = s.as_bytes();
    if b.len() > 2 && b[0] == b'0' {
        let radix = match b[1] | 32 {
            b'x' => 16,
            b'o' => 8,
            b'b' => 2,
            _ => 0,
        };
        if radix != 0 {
            return parse_radix(&b[2..], radix).unwrap_or(f64::NAN);
        }
    }
    match s {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => parse_decimal(s).unwrap_or(f64::NAN),
    }
}
pub(crate) fn text_to_bigint(t: &Text) -> Option<BigInt> {
    let (a, b) = trim(t, true, true);
    let t = t.slice(a, b);
    let b = t.as_ascii()?.as_bytes();
    match b {
        [] => Some(BigInt::default()),
        [b'0', b'x' | b'X', r @ ..] => BigInt::parse(r, 16),
        [b'0', b'o' | b'O', r @ ..] => BigInt::parse(r, 8),
        [b'0', b'b' | b'B', r @ ..] => BigInt::parse(r, 2),
        [b'-', r @ ..] => BigInt::parse(r, 10).map(|b| b.neg()),
        [b'+', r @ ..] => BigInt::parse(r, 10),
        r => BigInt::parse(r, 10),
    }
}
#[inline]
pub(crate) fn f64_to_i32(f: f64) -> i32 {
    let i = f as i32;
    if i as f64 == f {
        return i;
    }
    if !f.is_finite() {
        return 0;
    }
    if f.abs() < 9e18 {
        return f as i64 as i32;
    }
    let m = f.trunc() % 4294967296.0;
    m as i64 as i32
}

impl Cx {
    #[inline]
    pub fn truthy(&self, v: Value) -> bool {
        if v == Value::TRUE {
            return true;
        }
        if v == Value::FALSE {
            return false;
        }
        match v.kind() {
            ValueKind::Undefined | ValueKind::Null => false,
            ValueKind::Bool(b) => b,
            ValueKind::Number(n) => n != 0.0 && !n.is_nan(),
            ValueKind::String(s) => self.heap.strs[s].len > 0,
            ValueKind::BigInt(b) => !self.big(b).is_zero(),
            ValueKind::Symbol(_) => true,
            ValueKind::Object(o) => !self.has_flag(o, HTMLDDA),
        }
    }
    #[inline]
    pub fn is_callable(&self, v: Value) -> bool {
        v.as_object().is_some_and(|o| self.has_flag(o, CALLABLE))
    }
    pub fn is_constructor(&self, v: Value) -> bool {
        v.as_object().is_some_and(|o| self.has_flag(o, CONSTRUCTOR))
    }
    pub fn to_primitive(&mut self, v: Value, hint: Hint) -> JsResult {
        let Some(o) = v.as_object() else { return Ok(v) };
        if let Some(f) = self.get_method(v, PropKey::Sym(sym::to_primitive))? {
            let h = match hint {
                Hint::Default => atom::default,
                Hint::Number => atom::number,
                Hint::String => atom::string,
            };
            let r = self.call(f, v, &[h.into()])?;
            if r.is_object() {
                return Err(self.type_error("Cannot convert object to primitive value"));
            }
            return Ok(r);
        }
        let order = if hint == Hint::String {
            [atom::to_string, atom::value_of]
        } else {
            [atom::value_of, atom::to_string]
        };
        for k in order {
            let f = self.get(o, PropKey::Str(k))?;
            if self.is_callable(f) {
                let r = self.call(f, v, &[])?;
                if !r.is_object() {
                    return Ok(r);
                }
            }
        }
        Err(self.type_error("Cannot convert object to primitive value"))
    }
    pub fn to_numeric(&mut self, v: Value) -> JsResult {
        if v.is_number() {
            return Ok(v);
        }
        let p = self.to_primitive(v, Hint::Number)?;
        if p.as_bigint().is_some() {
            Ok(p)
        } else {
            self.to_number(p).map(Value::number)
        }
    }
    #[inline]
    pub fn to_number(&mut self, v: Value) -> JsResult<f64> {
        match v.as_number() {
            Some(n) => Ok(n),
            None => self.to_number_slow(v),
        }
    }
    fn to_number_slow(&mut self, v: Value) -> JsResult<f64> {
        Ok(match v.kind() {
            ValueKind::Number(n) => n,
            ValueKind::Undefined => f64::NAN,
            ValueKind::Null | ValueKind::Bool(false) => 0.0,
            ValueKind::Bool(true) => 1.0,
            ValueKind::String(s) => text_to_number(self.heap.text(s)),
            ValueKind::Symbol(_) => {
                return Err(self.type_error("Cannot convert a Symbol value to a number"));
            }
            ValueKind::BigInt(_) => {
                return Err(self.type_error("Cannot convert a BigInt value to a number"));
            }
            ValueKind::Object(_) => {
                let p = self.to_primitive(v, Hint::Number)?;
                self.to_number_slow(p)?
            }
        })
    }
    pub fn to_integer(&mut self, v: Value) -> JsResult<f64> {
        let n = self.to_number(v)?;
        Ok(if n.is_nan() { 0.0 } else { n.trunc() + 0.0 })
    }
    #[inline]
    pub fn to_int32(&mut self, v: Value) -> JsResult<i32> {
        match v.as_int() {
            Some(i) => Ok(i),
            None => self.to_number(v).map(f64_to_i32),
        }
    }
    pub fn to_uint32(&mut self, v: Value) -> JsResult<u32> {
        self.to_int32(v).map(|i| i as u32)
    }
    pub fn to_length(&mut self, v: Value) -> JsResult<u64> {
        Ok(self.to_integer(v)?.clamp(0.0, 9007199254740991.0) as u64)
    }
    pub(crate) fn to_index(&mut self, v: Value) -> JsResult<u64> {
        let n = self.to_integer(v)?;
        if !(0.0..=9007199254740991.0).contains(&n) {
            return Err(
                self.range_error("Invalid index: it must be an integer between 0 and 2^53 - 1")
            );
        }
        Ok(n as u64)
    }
    /// A relative position like the ones of `slice`, from the end when negative.
    pub(crate) fn to_relative(&mut self, v: Value, len: u64, default: u64) -> JsResult<u64> {
        if v.is_undefined() {
            return Ok(default);
        }
        let n = self.to_integer(v)?;
        Ok(if n < 0.0 {
            (len as f64 + n).max(0.0) as u64
        } else {
            n.min(len as f64) as u64
        })
    }
    pub(crate) fn number_str(&mut self, f: f64) -> Str {
        let i = f as i32;
        if (0..10).contains(&i) && i as f64 == f {
            return Heap::char_str(b'0' + i as u8);
        }
        self.string(&number_to_string(f))
    }
    #[inline]
    pub fn to_string(&mut self, v: Value) -> JsResult<Str> {
        match v.as_string() {
            Some(s) => Ok(s),
            None => self.to_string_slow(v),
        }
    }
    fn to_string_slow(&mut self, v: Value) -> JsResult<Str> {
        let s = match v.kind() {
            ValueKind::String(s) => s,
            ValueKind::Undefined => atom::undefined,
            ValueKind::Null => atom::null,
            ValueKind::Bool(true) => atom::true_,
            ValueKind::Bool(false) => atom::false_,
            ValueKind::Number(n) => self.number_str(n),
            ValueKind::BigInt(b) => {
                let s = self.big(b).to_radix(10);
                self.string(&s)
            }
            ValueKind::Symbol(_) => {
                return Err(self.type_error("Cannot convert a Symbol value to a string"));
            }
            ValueKind::Object(_) => {
                let p = self.to_primitive(v, Hint::String)?;
                self.to_string_slow(p)?
            }
        };
        self.root(s);
        Ok(s)
    }
    pub fn to_text(&mut self, v: Value) -> JsResult<Text> {
        let s = self.to_string(v)?;
        Ok(self.text(s))
    }
    /// The value as a string of Rust, with U+FFFD for lone surrogates.
    pub fn to_rust_string(&mut self, v: Value) -> JsResult<String> {
        Ok(self.to_text(v)?.to_string())
    }
    #[inline]
    pub fn to_key(&mut self, v: Value) -> JsResult<PropKey> {
        if let Some(i) = v.as_int()
            && i >= 0
        {
            return Ok(PropKey::Index(i as u32));
        }
        self.to_key_slow(v)
    }
    fn to_key_slow(&mut self, v: Value) -> JsResult<PropKey> {
        if let Some(s) = v.as_string() {
            return Ok(self.key_of_str(s));
        }
        if let Some(s) = v.as_symbol() {
            return Ok(PropKey::Sym(s));
        }
        let p = self.to_primitive(v, Hint::String)?;
        if let Some(s) = p.as_symbol() {
            return Ok(PropKey::Sym(s));
        }
        let s = self.to_string(p)?;
        let k = self.key_of_str(s);
        if let PropKey::Str(s) = k {
            self.root(s);
        }
        Ok(k)
    }
    pub fn to_object(&mut self, v: Value) -> JsResult<Object> {
        let p = match v.kind() {
            ValueKind::Object(o) => return Ok(o),
            ValueKind::Undefined | ValueKind::Null => {
                return Err(self.type_error("Cannot convert undefined or null to object"));
            }
            _ => self.primitive_proto(v),
        };
        let flags = if v.is_string() { EXOTIC } else { 0 };
        Ok(self.new_kind(p, Kind::Primitive(v), flags))
    }
    pub(crate) fn to_bigint(&mut self, v: Value) -> JsResult<std::rc::Rc<BigInt>> {
        let p = self.to_primitive(v, Hint::Number)?;
        Ok(match p.kind() {
            ValueKind::BigInt(b) => self.big(b),
            ValueKind::Bool(b) => BigInt::from_u64(b as u64).into(),
            ValueKind::String(s) => match text_to_bigint(self.heap.text(s)) {
                Some(b) => b.into(),
                None => return Err(self.syntax_error("Cannot convert the string to a BigInt")),
            },
            _ => {
                let d = self.describe(p);
                return Err(self.type_error(format!("Cannot convert {d} to a BigInt")));
            }
        })
    }

    // --- Comparisons.
    #[inline(never)]
    pub fn strict_equals(&mut self, a: Value, b: Value) -> bool {
        if a == b {
            return a != Value::NAN;
        }
        if let (Some(x), Some(y)) = (a.as_number(), b.as_number()) {
            return x == y;
        }
        if let (Some(x), Some(y)) = (a.as_string(), b.as_string()) {
            return self.heap.str_eq(x, y);
        }
        if let (Some(x), Some(y)) = (a.as_bigint(), b.as_bigint()) {
            return self.heap.bigs[x] == self.heap.bigs[y];
        }
        false
    }
    pub fn same_value_zero(&mut self, a: Value, b: Value) -> bool {
        a == b || self.strict_equals(a, b)
    }
    pub fn same_value(&mut self, a: Value, b: Value) -> bool {
        match (a.as_number(), b.as_number()) {
            (Some(x), Some(y)) => {
                x == y && x.is_sign_negative() == y.is_sign_negative() || x.is_nan() && y.is_nan()
            }
            _ => self.same_value_zero(a, b),
        }
    }
    #[inline(never)]
    pub fn loose_equals(&mut self, a: Value, b: Value) -> JsResult<bool> {
        use ValueKind::*;
        Ok(match (a.kind(), b.kind()) {
            (Undefined | Null, Undefined | Null) => true,
            (Undefined | Null, Object(o)) | (Object(o), Undefined | Null) => {
                self.has_flag(o, HTMLDDA)
            }
            (Undefined | Null, _) | (_, Undefined | Null) => false,
            (Number(x), Number(y)) => x == y,
            (Number(x), String(s)) | (String(s), Number(x)) => {
                x == text_to_number(self.heap.text(s))
            }
            (BigInt(x), String(s)) | (String(s), BigInt(x)) => {
                text_to_bigint(self.heap.text(s)).is_some_and(|y| *self.big(x) == y)
            }
            (Bool(x), Bool(y)) => x == y,
            (Bool(x), _) => self.loose_equals(Value::int(x as i32), b)?,
            (_, Bool(y)) => self.loose_equals(a, Value::int(y as i32))?,
            (Object(_), Object(_)) => a == b,
            (Object(_), _) => {
                let p = self.to_primitive(a, Hint::Default)?;
                self.loose_equals(p, b)?
            }
            (_, Object(_)) => {
                let p = self.to_primitive(b, Hint::Default)?;
                self.loose_equals(a, p)?
            }
            (BigInt(x), Number(y)) | (Number(y), BigInt(x)) => {
                self.big(x).cmp_f64(y) == Some(Ordering::Equal)
            }
            _ => self.strict_equals(a, b),
        })
    }
    /// `None` when some operand is not a number.
    #[inline(never)]
    pub(crate) fn compare(&mut self, a: Value, b: Value) -> JsResult<Option<Ordering>> {
        let a = self.to_primitive(a, Hint::Number)?;
        let b = self.to_primitive(b, Hint::Number)?;
        if let (Some(x), Some(y)) = (a.as_string(), b.as_string()) {
            let x = self.text(x);
            return Ok(Some(x.cmp(self.heap.text(y))));
        }
        if let (Some(x), Some(y)) = (a.as_bigint(), b.as_string()) {
            return Ok(text_to_bigint(self.heap.text(y)).map(|y| self.big(x).as_ref().cmp(&y)));
        }
        if let (Some(x), Some(y)) = (a.as_string(), b.as_bigint()) {
            return Ok(text_to_bigint(self.heap.text(x)).map(|x| x.cmp(&self.big(y))));
        }
        let a = self.to_numeric(a)?;
        let b = self.to_numeric(b)?;
        Ok(match (a.kind(), b.kind()) {
            (ValueKind::BigInt(x), ValueKind::BigInt(y)) => Some(self.big(x).cmp(&self.big(y))),
            (ValueKind::BigInt(x), ValueKind::Number(y)) => self.big(x).cmp_f64(y),
            (ValueKind::Number(x), ValueKind::BigInt(y)) => {
                self.big(y).cmp_f64(x).map(Ordering::reverse)
            }
            (ValueKind::Number(x), ValueKind::Number(y)) => x.partial_cmp(&y),
            _ => None,
        })
    }
    pub fn type_of(&self, v: Value) -> Str {
        match v.kind() {
            ValueKind::Undefined => atom::undefined,
            ValueKind::Null => atom::object,
            ValueKind::Bool(_) => atom::boolean,
            ValueKind::Number(_) => atom::number,
            ValueKind::String(_) => atom::string,
            ValueKind::Symbol(_) => atom::symbol,
            ValueKind::BigInt(_) => atom::bigint,
            ValueKind::Object(o) if self.has_flag(o, HTMLDDA) => atom::undefined,
            ValueKind::Object(o) if self.has_flag(o, CALLABLE) => atom::function,
            ValueKind::Object(_) => atom::object,
        }
    }
    /// Something short to put in a message, without running any script.
    pub fn describe(&mut self, v: Value) -> String {
        match v.kind() {
            ValueKind::String(s) => {
                let t = self.text(s);
                if t.len() > 60 {
                    format!("\"{}…\"", t.slice(0, 60))
                } else {
                    format!("\"{t}\"")
                }
            }
            ValueKind::Symbol(s) => self.key_text(PropKey::Sym(s)),
            ValueKind::Object(o) => match self.kind(o) {
                Kind::Array(_) => "[object Array]".into(),
                _ if self.has_flag(o, CALLABLE) => {
                    let n = self.function_name(o);
                    if n.is_empty() {
                        "function".into()
                    } else {
                        format!("function {n}")
                    }
                }
                _ => "#<Object>".into(),
            },
            ValueKind::BigInt(b) => self.big(b).to_radix(10),
            _ => self
                .to_string(v)
                .map(|s| self.text(s).to_string())
                .unwrap_or_default(),
        }
    }
    /// Its own `name`, if it is a plain string.
    pub(crate) fn function_name(&mut self, o: Object) -> String {
        match self.find(o, PropKey::Str(atom::name)) {
            Some((l, _)) => match self.load(o, l).as_string() {
                Some(s) => self.text(s).to_string(),
                None => String::new(),
            },
            None => String::new(),
        }
    }
    /// The key of a value in a `Map`: strings by their interned form, numbers by value.
    pub(crate) fn map_key(&mut self, v: Value) -> Value {
        if let Some(n) = v.as_number() {
            return if n == 0.0 {
                Value::ZERO
            } else {
                Value::number(n)
            };
        }
        if let Some(s) = v.as_string() {
            return self.heap.atomize(s).into();
        }
        if let Some(b) = v.as_bigint() {
            // The digits under a mark that no string key can have: an internal pair is never a value of a script.
            let s = format!("\u{1}bigint {}", self.big(b).to_radix(16));
            let s = self.heap.intern(&s);
            return Value(Value::from(s).0 ^ BIG_MARK);
        }
        v
    }
}
const BIG_MARK: u64 = 1 << 40;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_as_text() {
        for (f, s) in [
            (1e21, "1e+21"),
            (123456789012345680000.0, "123456789012345680000"),
            (1e-7, "1e-7"),
            (0.000001, "0.000001"),
            (-1.5, "-1.5"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
        ] {
            assert_eq!(number_to_string(f), s);
        }
        assert_eq!(number_to_radix(255.5, 16), "ff.8");
        assert_eq!(
            number_to_radix(0.1, 2),
            "0.0001100110011001100110011001100110011001100110011001101"
        );
        assert_eq!(text_to_number(&" 0x1F ".into()), 31.0);
        assert!(text_to_number(&"1_0".into()).is_nan() && text_to_number(&"inf".into()).is_nan());
        assert_eq!(f64_to_i32(4294967295.0), -1);
        assert_eq!(f64_to_i32(1e20), 1661992960);
    }
}
