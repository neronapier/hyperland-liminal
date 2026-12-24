//! `Number`, `Math` and `BigInt`.
use super::*;
use crate::bigint::BigInt;
use crate::convert::{digits, number_to_radix, number_to_string, trim};

impl Cx {
    pub(crate) fn init_number(&mut self) {
        let g = self.r().global;
        let p = self.intr(Intr::NumberProto);
        self.om(p).kind = Kind::Primitive(Value::int(0));
        let c = self.constructor("Number", 1, number, Intr::NumberProto);
        for (name, v) in [
            ("MAX_SAFE_INTEGER", 9007199254740991.0),
            ("MIN_SAFE_INTEGER", -9007199254740991.0),
            ("MAX_VALUE", f64::MAX),
            ("MIN_VALUE", 5e-324),
            ("EPSILON", f64::EPSILON),
            ("POSITIVE_INFINITY", f64::INFINITY),
            ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
            ("NaN", f64::NAN),
        ] {
            let k = self.key(name);
            self.put_raw(c, k, Value::number(v), 0);
        }
        fn whole(v: Value) -> Option<f64> {
            v.as_number().filter(|f| f.is_finite() && f.trunc() == *f)
        }
        self.methods(
            c,
            &[
                ("isFinite", 1, |_, a| {
                    Ok(a.get(0).as_number().is_some_and(f64::is_finite).into())
                }),
                ("isInteger", 1, |_, a| Ok(whole(a.get(0)).is_some().into())),
                ("isNaN", 1, |_, a| {
                    Ok(a.get(0).as_number().is_some_and(f64::is_nan).into())
                }),
                ("isSafeInteger", 1, |_, a| {
                    Ok(whole(a.get(0))
                        .is_some_and(|f| f.abs() <= 9007199254740991.0)
                        .into())
                }),
            ],
        );
        for (name, n, f) in [
            ("parseFloat", 1, parse_float as NativeFn),
            ("parseInt", 2, parse_int),
        ] {
            let f = self.method(g, name, n, f);
            let k = self.key(name);
            self.put_raw(c, k, f.into(), WC);
        }
        self.methods(
            g,
            &[
                ("isFinite", 1, |cx, a| {
                    Ok(cx.to_number(a.get(0))?.is_finite().into())
                }),
                ("isNaN", 1, |cx, a| {
                    Ok(cx.to_number(a.get(0))?.is_nan().into())
                }),
            ],
        );
        self.methods(
            p,
            &[
                ("toString", 1, |cx, a| {
                    let f = this_number(cx, a)?;
                    let r = if a.get(0).is_undefined() {
                        10.0
                    } else {
                        cx.to_integer(a.get(0))?
                    };
                    if !(2.0..=36.0).contains(&r) {
                        return Err(cx.range_error("toString() radix must be between 2 and 36"));
                    }
                    if r == 10.0 {
                        return Ok(cx.number_str(f).into());
                    }
                    Ok(cx.str_value(&number_to_radix(f, r as u32)))
                }),
                ("valueOf", 0, |cx, a| this_number(cx, a).map(Value::number)),
                ("toLocaleString", 0, |cx, a| {
                    let f = this_number(cx, a)?;
                    super::intl::number_locale(cx, Value::number(f), a)
                }),
                ("toFixed", 1, |cx, a| {
                    let f = this_number(cx, a)?;
                    let n = cx.to_integer(a.get(0))?;
                    if !(0.0..=100.0).contains(&n) {
                        return Err(
                            cx.range_error("toFixed() digits argument must be between 0 and 100")
                        );
                    }
                    if !f.is_finite() || f.abs() >= 1e21 {
                        return Ok(cx.number_str(f).into());
                    }
                    Ok(cx.str_value(&to_fixed(f, n as usize)))
                }),
                ("toExponential", 1, to_exponential),
                ("toPrecision", 1, to_precision),
            ],
        );

        // Math.
        let m = self.namespace("Math");
        for (name, v) in [
            ("E", std::f64::consts::E),
            ("LN10", std::f64::consts::LN_10),
            ("LN2", std::f64::consts::LN_2),
            ("LOG10E", std::f64::consts::LOG10_E),
            ("LOG2E", std::f64::consts::LOG2_E),
            ("PI", std::f64::consts::PI),
            ("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
            ("SQRT2", std::f64::consts::SQRT_2),
        ] {
            let k = self.key(name);
            self.put_raw(m, k, Value::double(v), 0);
        }
        macro_rules! unary {
            ($($name:literal = $f:expr),* $(,)?) => {
                self.methods(m, &[$(($name, 1, |cx, a| {
                    let f: fn(f64) -> f64 = $f;
                    Ok(Value::number(f(cx.to_number(a.get(0))?)))
                })),*]);
            };
        }
        unary! {
            "acos" = f64::acos, "acosh" = f64::acosh, "asin" = f64::asin, "asinh" = asinh, "atan" = f64::atan,
            "atanh" = |x| if x == 0.0 { x } else { x.abs().atanh().copysign(x) }, "cbrt" = f64::cbrt, "ceil" = f64::ceil,
            "cos" = f64::cos, "cosh" = f64::cosh, "exp" = f64::exp, "expm1" = f64::exp_m1,
            "fround" = |x| x as f32 as f64, "log" = f64::ln, "log1p" = f64::ln_1p, "log10" = f64::log10,
            "log2" = f64::log2, "sin" = f64::sin, "sinh" = f64::sinh, "sqrt" = f64::sqrt, "tan" = f64::tan,
            "tanh" = f64::tanh, "f16round" = |x| super::typed::from_half(super::typed::to_half(x)),
            "sign" = |x| if x == 0.0 || x.is_nan() { x } else { x.signum() },
        }
        self.methods(
            m,
            &[
                ("abs", 1, |cx, a| match a.get(0).as_int() {
                    Some(i) if i != i32::MIN => Ok(Value::int(i.abs())),
                    _ => Ok(Value::number(cx.to_number(a.get(0))?.abs())),
                }),
                ("floor", 1, |cx, a| match a.get(0).as_int() {
                    Some(_) => Ok(a.get(0)),
                    None => Ok(Value::number(cx.to_number(a.get(0))?.floor())),
                }),
                ("trunc", 1, |cx, a| {
                    Ok(Value::number(cx.to_number(a.get(0))?.trunc()))
                }),
                ("round", 1, |cx, a| {
                    let f = cx.to_number(a.get(0))?;
                    // `floor(x + 0.5)` is wrong just below one half.
                    let r = f.floor();
                    let r = if f - r >= 0.5 { r + 1.0 } else { r };
                    Ok(Value::number(if r == 0.0 && f.is_sign_negative() {
                        -0.0
                    } else {
                        r
                    }))
                }),
                ("atan2", 2, |cx, a| {
                    let y = cx.to_number(a.get(0))?;
                    Ok(Value::number(y.atan2(cx.to_number(a.get(1))?)))
                }),
                ("pow", 2, |cx, a| {
                    let x = cx.to_number(a.get(0))?;
                    let y = cx.to_number(a.get(1))?;
                    Ok(Value::number(crate::vm::pow(x, y)))
                }),
                ("imul", 2, |cx, a| {
                    let x = cx.to_int32(a.get(0))?;
                    Ok(Value::int(x.wrapping_mul(cx.to_int32(a.get(1))?)))
                }),
                ("clz32", 1, |cx, a| {
                    Ok(Value::from(cx.to_uint32(a.get(0))?.leading_zeros()))
                }),
                ("max", 2, |cx, a| extreme(cx, a, true)),
                ("min", 2, |cx, a| extreme(cx, a, false)),
                ("hypot", 2, hypot),
                ("random", 0, random),
                ("sumPrecise", 1, sum_precise),
            ],
        );

        // BigInt.
        let c = self.constructor("BigInt", 1, |cx, a| {
            if a.is_construct() {
                return Err(cx.type_error("BigInt is not a constructor"));
            }
            let v = cx.to_primitive(a.get(0), crate::convert::Hint::Number)?;
            if let Some(f) = v.as_number() {
                if !f.is_finite() || f.trunc() != f {
                    let s = number_to_string(f);
                    return Err(cx.range_error(format!(
                        "The number {s} cannot be converted to a BigInt because it is not an integer"
                    )));
                }
                return Ok(cx.new_big(BigInt::from_f64(f)));
            }
            let b = cx.to_bigint(v)?;
            Ok(cx.new_big((*b).clone()))
        }, Intr::BigIntProto);
        self.methods(
            c,
            &[
                ("asIntN", 2, |cx, a| wrap(cx, a, true)),
                ("asUintN", 2, |cx, a| wrap(cx, a, false)),
            ],
        );
        let p = self.intr(Intr::BigIntProto);
        self.methods(
            p,
            &[
                ("toString", 0, |cx, a| {
                    let v = this_bigint(cx, a)?;
                    let r = if a.get(0).is_undefined() {
                        10.0
                    } else {
                        cx.to_integer(a.get(0))?
                    };
                    if !(2.0..=36.0).contains(&r) {
                        return Err(cx.range_error("toString() radix must be between 2 and 36"));
                    }
                    let s = cx.big(v).to_radix(r as u32);
                    Ok(cx.str_value(&s))
                }),
                ("valueOf", 0, |cx, a| this_bigint(cx, a).map(Into::into)),
                ("toLocaleString", 0, |cx, a| {
                    let v = this_bigint(cx, a)?;
                    super::intl::number_locale(cx, v.into(), a)
                }),
            ],
        );
        self.tag(p, "BigInt");
    }
}
fn number(cx: &mut Cx, a: &Args) -> JsResult {
    let v = if a.is_empty() {
        Value::int(0)
    } else {
        let n = cx.to_numeric(a.get(0))?;
        match n.as_bigint() {
            Some(b) => Value::number(cx.big(b).to_f64()),
            None => n,
        }
    };
    if !a.is_construct() {
        return Ok(v);
    }
    cx.create(a, Intr::NumberProto, Kind::Primitive(v))
        .map(Into::into)
}
pub(crate) fn this_number(cx: &mut Cx, a: &Args) -> JsResult<f64> {
    if let Some(f) = a.this.as_number() {
        return Ok(f);
    }
    if let Kind::Primitive(v) = cx.kind_of(a.this)
        && let Some(f) = v.as_number()
    {
        return Ok(f);
    }
    Err(cx.wrong_this(a, "Number"))
}
pub(crate) fn this_bigint(cx: &mut Cx, a: &Args) -> JsResult<BigIntId> {
    if let Some(b) = a.this.as_bigint() {
        return Ok(b);
    }
    if let Kind::Primitive(v) = cx.kind_of(a.this)
        && let Some(b) = v.as_bigint()
    {
        return Ok(b);
    }
    Err(cx.wrong_this(a, "BigInt"))
}
fn wrap(cx: &mut Cx, a: &Args, signed: bool) -> JsResult {
    let bits = cx.to_index(a.get(0))?;
    let b = cx.to_bigint(a.get(1))?;
    match b.wrap(bits as usize, signed) {
        Some(b) => Ok(cx.new_big(b)),
        None => Err(cx.range_error("Maximum BigInt size exceeded")),
    }
}
fn parse_float(cx: &mut Cx, a: &Args) -> JsResult {
    if a.get(0).is_int() {
        return Ok(a.get(0));
    }
    let t = cx.to_text(a.get(0))?;
    let (from, _) = trim(&t, true, false);
    let c = |i: usize| t.get(i).filter(|&c| c < 128).map_or(0, |c| c as u8);
    let mut i = from;
    let neg = c(i) == b'-';
    if matches!(c(i), b'-' | b'+') {
        i += 1;
    }
    if "Infinity".bytes().enumerate().all(|(k, x)| c(i + k) == x) {
        return Ok(Value::double(if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }));
    }
    let start = i;
    while c(i).is_ascii_digit() {
        i += 1;
    }
    let mut any = i > start;
    if c(i) == b'.' && (any || c(i + 1).is_ascii_digit()) {
        i += 1;
        while c(i).is_ascii_digit() {
            i += 1;
            any = true;
        }
    }
    if !any {
        return Ok(Value::double(f64::NAN));
    }
    if c(i) | 32 == b'e' {
        let k = i + 1 + matches!(c(i + 1), b'-' | b'+') as usize;
        if c(k).is_ascii_digit() {
            i = k;
            while c(i).is_ascii_digit() {
                i += 1;
            }
        }
    }
    Ok(Value::number(
        t.slice(from, i).to_string().parse().unwrap_or(f64::NAN),
    ))
}
fn parse_int(cx: &mut Cx, a: &Args) -> JsResult {
    if a.get(0).is_int() && a.get(1).is_undefined() {
        return Ok(a.get(0));
    }
    let t = cx.to_text(a.get(0))?;
    let mut radix = cx.to_int32(a.get(1))?;
    let (mut i, _) = trim(&t, true, false);
    let c = |i: usize| t.get(i).filter(|&c| c < 128).map_or(0, |c| c as u8);
    let neg = c(i) == b'-';
    if matches!(c(i), b'-' | b'+') {
        i += 1;
    }
    let mut prefix = true;
    if radix != 0 {
        if !(2..=36).contains(&radix) {
            return Ok(Value::double(f64::NAN));
        }
        prefix = radix == 16;
    } else {
        radix = 10;
    }
    if prefix && c(i) == b'0' && c(i + 1) | 32 == b'x' {
        i += 2;
        radix = 16;
    }
    let start = i;
    while (c(i) as char).is_digit(radix as u32) {
        i += 1;
    }
    if i == start {
        return Ok(Value::double(f64::NAN));
    }
    let s = t.slice(start, i).to_string();
    let v = crate::convert::parse_radix(s.as_bytes(), radix as u32).unwrap_or(f64::NAN);
    Ok(Value::number(if neg { -v } else { v }))
}

/// `f * 10^n` as an exact integer rounded half up, in decimal.
fn scaled(f: f64, n: i32) -> String {
    let bits = f.abs().to_bits();
    let e = (bits >> 52) as i32;
    let m = bits & ((1 << 52) - 1) | if e > 0 { 1 << 52 } else { 0 };
    let e = e.max(1) - 1075;
    // m * 2^e * 10^n = num / den.
    let mut num = BigInt::from_u64(m);
    let mut den = BigInt::from_u64(1);
    let ten = BigInt::from_u64(10)
        .pow(&BigInt::from_u64(n.unsigned_abs() as u64))
        .unwrap_or_default();
    let two = |k: i32| {
        BigInt::from_u64(1)
            .shift(&BigInt::from_u64(k as u64), true)
            .unwrap_or_default()
    };
    if n >= 0 {
        num = num.mul(&ten).unwrap_or_default();
    } else {
        den = ten;
    }
    if e >= 0 {
        num = num.mul(&two(e)).unwrap_or_default();
    } else {
        den = den.mul(&two(-e)).unwrap_or_default();
    }
    let twice = num.add(&num).add(&den);
    twice
        .divrem(&den.add(&den))
        .unwrap_or_default()
        .0
        .to_radix(10)
}
pub(crate) fn to_fixed(f: f64, n: usize) -> String {
    let mut s = scaled(f, n as i32);
    if n > 0 {
        while s.len() <= n {
            s.insert(0, '0');
        }
        s.insert(s.len() - n, '.');
    }
    if f < 0.0 {
        s.insert(0, '-');
    }
    s
}
/// `n` significant digits, and the exponent of the first one.
fn significant(f: f64, n: usize) -> (String, i32) {
    if f == 0.0 {
        return ("0".repeat(n), 0);
    }
    let (shortest, e) = digits(f.abs());
    let mut e = e - 1;
    if matches!(shortest[..], [b'1' | 1]) {
        // What is written 1e-21 may be a little less, and begin with nines.
        let s = scaled(f, n as i32 - e);
        if s.len() == n {
            return (s, e - 1);
        }
    }
    let mut s = scaled(f, n as i32 - 1 - e);
    if s.len() > n {
        // Rounding has added a digit.
        e += 1;
        s = scaled(f, n as i32 - 1 - e);
    }
    (s, e)
}
fn exponential(s: &str, e: i32) -> String {
    let (a, b) = s.split_at(1);
    let dot = if b.is_empty() { "" } else { "." };
    let sign = if e < 0 { '-' } else { '+' };
    format!("{a}{dot}{b}e{sign}{}", e.abs())
}
fn to_exponential(cx: &mut Cx, a: &Args) -> JsResult {
    let f = this_number(cx, a)?;
    let n = cx.to_integer(a.get(0))?;
    if !f.is_finite() {
        return Ok(cx.number_str(f).into());
    }
    if !(0.0..=100.0).contains(&n) {
        return Err(cx.range_error("toExponential() argument must be between 0 and 100"));
    }
    let (s, e) = if a.get(0).is_undefined() {
        if f == 0.0 {
            ("0".to_string(), 0)
        } else {
            let (d, e) = digits(f.abs());
            (d.iter().map(|&c| c as char).collect(), e - 1)
        }
    } else {
        significant(f, n as usize + 1)
    };
    let s = if f < 0.0 { "-" } else { "" }.to_string() + &exponential(&s, e);
    Ok(cx.str_value(&s))
}
fn to_precision(cx: &mut Cx, a: &Args) -> JsResult {
    let f = this_number(cx, a)?;
    if a.get(0).is_undefined() {
        return Ok(cx.number_str(f).into());
    }
    let n = cx.to_integer(a.get(0))?;
    if !f.is_finite() {
        return Ok(cx.number_str(f).into());
    }
    if !(1.0..=100.0).contains(&n) {
        return Err(cx.range_error("toPrecision() argument must be between 1 and 100"));
    }
    let n = n as usize;
    let (mut s, e) = significant(f, n);
    if e < -6 || e >= n as i32 {
        s = exponential(&s, e);
    } else if e >= 0 {
        if (e as usize) + 1 < n {
            s.insert(e as usize + 1, '.');
        }
    } else {
        s = format!("0.{}{s}", "0".repeat(-(e + 1) as usize));
    }
    if f < 0.0 {
        s.insert(0, '-');
    }
    Ok(cx.str_value(&s))
}
fn asinh(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        x
    } else {
        x.asinh()
    }
}
fn extreme(cx: &mut Cx, a: &Args, max: bool) -> JsResult {
    if let (2, Some(x), Some(y)) = (a.len(), a.get(0).as_int(), a.get(1).as_int()) {
        return Ok(Value::int(if max { x.max(y) } else { x.min(y) }));
    }
    let mut r = if max {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    };
    for &v in a.slice() {
        let f = cx.to_number(v)?;
        if f.is_nan() || r.is_nan() {
            r = f64::NAN;
        } else if f == 0.0 && r == 0.0 {
            if f.is_sign_negative() != max {
                r = f;
            }
        } else if (f > r) == max && f != r {
            r = f;
        }
    }
    Ok(Value::number(r))
}
fn hypot(cx: &mut Cx, a: &Args) -> JsResult {
    let mut all = vec![];
    for &v in a.slice() {
        all.push(cx.to_number(v)?.abs());
    }
    if all.iter().any(|f| f.is_infinite()) {
        return Ok(Value::double(f64::INFINITY));
    }
    let max = all.iter().copied().fold(0.0, |a: f64, b| {
        if b.is_nan() || a.is_nan() {
            f64::NAN
        } else {
            a.max(b)
        }
    });
    if max == 0.0 || max.is_nan() {
        return Ok(Value::number(max));
    }
    let (mut sum, mut lost) = (0.0, 0.0);
    for f in all {
        let x = f / max;
        let y = x * x - lost;
        let t = sum + y;
        lost = (t - sum) - y;
        sum = t;
    }
    Ok(Value::number(f64::sqrt(sum) * max))
}
fn random(cx: &mut Cx, _: &Args) -> JsResult {
    let r = cx.r_mut();
    if r.math_seed == 0 {
        // The hasher of the standard library brings its own randomness.
        use std::hash::{BuildHasher, Hasher};
        r.math_seed = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
            | 1;
    }
    let mut x = r.math_seed;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    r.math_seed = x;
    Ok(Value::number(
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64,
    ))
}
/// The exact sum, in fixed point: 2^-1074 is the unit.
fn sum_precise(cx: &mut Cx, a: &Args) -> JsResult {
    if a.get(0).is_nullish() {
        let d = cx.describe(a.get(0));
        return Err(cx.type_error(format!("{d} is not iterable")));
    }
    let (mut special, mut only_zero) = (0.0f64, true);
    let mut infinite = false;
    let mut total = BigInt::default();
    // Whole numbers that fit go through here, which is quicker.
    let mut small = 0i64;
    let mut count = 0u64;
    cx.iterate(a.get(0), |cx, v| {
        let Some(f) = v.as_number() else {
            let d = cx.describe(v);
            return Err(cx.type_error(format!("{d} is not a number")));
        };
        count += 1;
        only_zero &= f == 0.0 && f.is_sign_negative();
        if !f.is_finite() {
            special = if infinite { special + f } else { f };
            infinite = true;
        } else if f.trunc() == f && f.abs() < 1e15 && small.abs() < 1 << 62 {
            small += f as i64;
        } else {
            total = total.add(&fixed(f));
        }
        Ok(true)
    })?;
    if infinite {
        return Ok(Value::number(special));
    }
    if only_zero {
        return Ok(Value::double(-0.0));
    }
    let unit = BigInt::from_u64(1074);
    total = total.add(
        &BigInt::from_i64(small)
            .shift(&unit, true)
            .unwrap_or_default(),
    );
    // Down to 2^k in two steps: `to_f64` rounds once, and the scale is exact unless it is subnormal.
    let bits = total.bits() as i64;
    if bits <= 1000 {
        let f = total.to_f64();
        // Below 2^-1022 the sum already has all its bits.
        return Ok(Value::number(f * 2f64.powi(-537) * 2f64.powi(-537)));
    }
    let drop = bits - 70;
    let mut top = total
        .shift(&BigInt::from_u64(drop as u64), false)
        .unwrap_or_default();
    let back = top
        .shift(&BigInt::from_u64(drop as u64), true)
        .unwrap_or_default();
    if back != total && top.low_u64() & 1 == 0 {
        top = top.add(&BigInt::from_u64(1));
    }
    let f = top.to_f64();
    let e = (drop - 1074) as i32;
    Ok(Value::number(f * 2f64.powi(e / 2) * 2f64.powi(e - e / 2)))
}
fn fixed(f: f64) -> BigInt {
    let bits = f.abs().to_bits();
    let e = bits >> 52;
    let m = bits & ((1 << 52) - 1) | if e > 0 { 1 << 52 } else { 0 };
    let b = BigInt::from_u64(m)
        .shift(&BigInt::from_u64(e.max(1) - 1), true)
        .unwrap_or_default();
    if f < 0.0 { b.neg() } else { b }
}
