//! `Date`.
pub use super::zone::TimeZone;
use super::zone::{civil_from_days, days_from_civil};
use super::*;
use std::rc::Rc;

pub(crate) const DAY: f64 = 86_400_000.0;
pub(crate) const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A moment in parts: year, month from 0, day, hour, minute, second and millisecond.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    pub v: [f64; 7],
    pub weekday: usize,
}
pub(crate) fn parts(t: f64) -> Parts {
    let days = (t / DAY).floor();
    let ms = t - days * DAY;
    let (y, m, d) = civil_from_days(days as i64);
    Parts {
        v: [
            y as f64,
            (m - 1) as f64,
            d as f64,
            (ms / 3_600_000.0).floor(),
            (ms / 60_000.0).floor() % 60.0,
            (ms / 1000.0).floor() % 60.0,
            ms % 1000.0,
        ],
        weekday: (days as i64 + 4).rem_euclid(7) as usize,
    }
}
fn make_day(y: f64, m: f64, d: f64) -> f64 {
    if !(y.is_finite() && m.is_finite() && d.is_finite()) {
        return f64::NAN;
    }
    let (y, m, d) = (y.trunc(), m.trunc(), d.trunc());
    let y = y + (m / 12.0).floor();
    if y.abs() > 400_000.0 {
        return f64::NAN;
    }
    days_from_civil(y as i64, m.rem_euclid(12.0) as i64 + 1, 1) as f64 + d - 1.0
}
fn make_time(h: f64, m: f64, s: f64, ms: f64) -> f64 {
    if !(h.is_finite() && m.is_finite() && s.is_finite() && ms.is_finite()) {
        return f64::NAN;
    }
    h.trunc() * 3_600_000.0 + m.trunc() * 60_000.0 + s.trunc() * 1000.0 + ms.trunc()
}
fn make(v: [f64; 7]) -> f64 {
    let t = make_day(v[0], v[1], v[2]) * DAY + make_time(v[3], v[4], v[5], v[6]);
    if t.is_finite() { t } else { f64::NAN }
}
/// TimeClip.
pub(crate) fn clip(t: f64) -> f64 {
    if t.abs() <= 8.64e15 {
        t.trunc() + 0.0
    } else {
        f64::NAN
    }
}
fn full_year(y: f64) -> f64 {
    let i = y.trunc();
    if (0.0..=99.0).contains(&i) {
        1900.0 + i
    } else {
        y
    }
}

impl Cx {
    pub(crate) fn zone(&mut self) -> Rc<TimeZone> {
        self.time_zone
            .get_or_insert_with(|| Rc::new(TimeZone::system()))
            .clone()
    }
    pub(crate) fn local(&mut self, t: f64) -> f64 {
        if !t.is_finite() {
            return t;
        }
        t + self.zone().offset((t / 1000.0).floor() as i64) as f64 * 1000.0
    }
    fn to_utc(&mut self, t: f64) -> f64 {
        if t.is_nan() || t.abs() > 8.65e15 {
            return f64::NAN;
        }
        let s = (t / 1000.0).floor();
        self.zone().to_utc(s as i64) as f64 * 1000.0 + (t - s * 1000.0)
    }
    /// The time of a `Date`, in milliseconds.
    pub fn date_value(&self, v: Value) -> Option<f64> {
        match self.kind_of(v) {
            Kind::Date(t) => Some(*t),
            _ => None,
        }
    }
    pub fn new_date(&mut self, t: f64) -> Object {
        self.new_intr(Intr::DateProto, Kind::Date(clip(t)))
    }
    pub(crate) fn init_date(&mut self) {
        let p = self.intr(Intr::DateProto);
        let c = self.constructor("Date", 7, date, Intr::DateProto);
        self.methods(
            c,
            &[
                ("now", 0, |_, _| Ok(Value::number(now()))),
                ("parse", 1, |cx, a| {
                    let t = cx.to_rust_string(a.get(0))?;
                    Ok(Value::number(parse(cx, &t)))
                }),
                ("UTC", 7, |cx, a| {
                    let v = fields(cx, a)?;
                    Ok(Value::number(clip(make(v))))
                }),
            ],
        );
        macro_rules! getters {
            ($($name:literal $utc:literal $f:expr),* $(,)?) => {
                self.methods(p, &[$(($name, 0, |cx, a| {
                    let t = this(cx, a)?;
                    if t.is_nan() {
                        return Ok(Value::double(t));
                    }
                    let t = if $utc { t } else { cx.local(t) };
                    let f: fn(&Parts) -> f64 = $f;
                    Ok(Value::number(f(&parts(t))))
                })),*]);
            };
        }
        getters! {
            "getFullYear" false |p| p.v[0], "getUTCFullYear" true |p| p.v[0],
            "getMonth" false |p| p.v[1], "getUTCMonth" true |p| p.v[1],
            "getDate" false |p| p.v[2], "getUTCDate" true |p| p.v[2],
            "getHours" false |p| p.v[3], "getUTCHours" true |p| p.v[3],
            "getMinutes" false |p| p.v[4], "getUTCMinutes" true |p| p.v[4],
            "getSeconds" false |p| p.v[5], "getUTCSeconds" true |p| p.v[5],
            "getMilliseconds" false |p| p.v[6], "getUTCMilliseconds" true |p| p.v[6],
            "getDay" false |p| p.weekday as f64, "getUTCDay" true |p| p.weekday as f64,
            "getYear" false |p| p.v[0] - 1900.0,
        }
        macro_rules! setters {
            ($($name:literal $len:literal $utc:literal $from:literal),* $(,)?) => {
                self.methods(p, &[$(($name, $len, |cx, a| set(cx, a, $from, $len, $utc))),*]);
            };
        }
        setters! {
            "setFullYear" 3 false 0, "setUTCFullYear" 3 true 0, "setMonth" 2 false 1, "setUTCMonth" 2 true 1,
            "setDate" 1 false 2, "setUTCDate" 1 true 2, "setHours" 4 false 3, "setUTCHours" 4 true 3,
            "setMinutes" 3 false 4, "setUTCMinutes" 3 true 4, "setSeconds" 2 false 5, "setUTCSeconds" 2 true 5,
            "setMilliseconds" 1 false 6, "setUTCMilliseconds" 1 true 6,
        }
        self.methods(
            p,
            &[
                ("getTime", 0, |cx, a| this(cx, a).map(Value::number)),
                ("valueOf", 0, |cx, a| this(cx, a).map(Value::number)),
                ("getTimezoneOffset", 0, |cx, a| {
                    let t = this(cx, a)?;
                    if t.is_nan() {
                        return Ok(Value::double(t));
                    }
                    Ok(Value::number((t - cx.local(t)) / 60_000.0))
                }),
                ("setTime", 1, |cx, a| {
                    this(cx, a)?;
                    let t = cx.to_number(a.get(0))?;
                    Ok(store(cx, a, clip(t)))
                }),
                ("setYear", 1, |cx, a| {
                    let t = this(cx, a)?;
                    let y = cx.to_number(a.get(0))?;
                    if y.is_nan() {
                        return Ok(store(cx, a, f64::NAN));
                    }
                    let mut v = parts(if t.is_nan() { 0.0 } else { cx.local(t) }).v;
                    v[0] = full_year(y);
                    let t = cx.to_utc(make(v));
                    Ok(store(cx, a, clip(t)))
                }),
                ("toISOString", 0, |cx, a| {
                    let t = this(cx, a)?;
                    if t.is_nan() {
                        return Err(cx.range_error("Invalid time value"));
                    }
                    Ok(cx.str_value(&iso(t)))
                }),
                ("toJSON", 1, |cx, a| {
                    let o = cx.to_object(a.this)?;
                    cx.root(o);
                    let v = cx.to_primitive(o.into(), crate::convert::Hint::Number)?;
                    if v.as_number().is_some_and(|f| !f.is_finite()) {
                        return Ok(Value::NULL);
                    }
                    let k = cx.key("toISOString");
                    cx.invoke(o.into(), k, &[])
                }),
                ("toString", 0, |cx, a| {
                    text(cx, a, |cx, t| show(cx, t, true, true))
                }),
                ("toDateString", 0, |cx, a| {
                    text(cx, a, |cx, t| show(cx, t, true, false))
                }),
                ("toTimeString", 0, |cx, a| {
                    text(cx, a, |cx, t| show(cx, t, false, true))
                }),
                ("toLocaleString", 0, |cx, a| {
                    super::intl::date_locale(cx, a, true, true)
                }),
                ("toLocaleDateString", 0, |cx, a| {
                    super::intl::date_locale(cx, a, true, false)
                }),
                ("toLocaleTimeString", 0, |cx, a| {
                    super::intl::date_locale(cx, a, false, true)
                }),
            ],
        );
        let f = self.method(p, "toUTCString", 0, |cx, a| {
            text(cx, a, |_, t| {
                let p = parts(t);
                format!(
                    "{}, {:02} {} {} {}:{}:{} GMT",
                    &DAYS[p.weekday][..3],
                    p.v[2],
                    &MONTHS[p.v[1] as usize][..3],
                    year(p.v[0]),
                    two(p.v[3]),
                    two(p.v[4]),
                    two(p.v[5])
                )
            })
        });
        let k = self.key("toGMTString");
        self.put_raw(p, k, f.into(), WC);
        let k = self.str_const("[Symbol.toPrimitive]");
        let f = self.native(
            k,
            1,
            |cx, a| {
                let Some(o) = a.this.as_object() else {
                    return Err(
                        cx.type_error("Date.prototype[Symbol.toPrimitive] called on a non-object")
                    );
                };
                let h = if a.get(0).is_string() {
                    cx.to_rust_string(a.get(0))?
                } else {
                    String::new()
                };
                let order = match h.as_str() {
                    "string" | "default" => [atom::to_string, atom::value_of],
                    "number" => [atom::value_of, atom::to_string],
                    _ => return Err(cx.type_error("Invalid hint")),
                };
                for name in order {
                    let f = cx.get(o, PropKey::Str(name))?;
                    if cx.is_callable(f) {
                        let r = cx.call(f, a.this, &[])?;
                        if !r.is_object() {
                            return Ok(r);
                        }
                    }
                }
                Err(cx.type_error("Cannot convert object to primitive value"))
            },
            0,
        );
        self.put_raw(p, PropKey::Sym(sym::to_primitive), f.into(), C);
    }
}

pub(crate) fn now() -> f64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    t.map_or(0.0, |d| d.as_millis() as f64)
}
pub(crate) fn this(cx: &mut Cx, a: &Args) -> JsResult<f64> {
    match cx.date_value(a.this) {
        Some(t) => Ok(t),
        None => Err(cx.type_error("this is not a Date object.")),
    }
}
fn store(cx: &mut Cx, a: &Args, t: f64) -> Value {
    if let Some(o) = a.this.as_object() {
        cx.om(o).kind = Kind::Date(t);
    }
    Value::number(t)
}
/// Year, month… of the arguments, with what is missing.
fn fields(cx: &mut Cx, a: &Args) -> JsResult<[f64; 7]> {
    let mut v = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (i, &x) in a.slice().iter().take(7).enumerate() {
        v[i] = cx.to_number(x)?;
    }
    v[0] = full_year(v[0]);
    Ok(v)
}
fn date(cx: &mut Cx, a: &Args) -> JsResult {
    if !a.is_construct() {
        let s = show(cx, now(), true, true);
        return Ok(cx.str_value(&s));
    }
    let t = match a.len() {
        0 => now(),
        1 => match cx.date_value(a.get(0)) {
            Some(t) => t,
            None => {
                let v = cx.to_primitive(a.get(0), crate::convert::Hint::Default)?;
                if v.is_string() {
                    let s = cx.to_rust_string(v)?;
                    parse(cx, &s)
                } else {
                    clip(cx.to_number(v)?)
                }
            }
        },
        _ => {
            let v = fields(cx, a)?;
            clip(cx.to_utc(make(v)))
        }
    };
    cx.create(a, Intr::DateProto, Kind::Date(t)).map(Into::into)
}
fn set(cx: &mut Cx, a: &Args, from: usize, max: usize, utc: bool) -> JsResult {
    let t = this(cx, a)?;
    let mut new = [0.0; 4];
    let n = a.len().clamp(1, max);
    for (i, x) in new.iter_mut().enumerate().take(n) {
        *x = cx.to_number(a.get(i))?;
    }
    let base = if t.is_nan() {
        if from != 0 {
            return Ok(Value::double(t));
        }
        0.0
    } else if utc {
        t
    } else {
        cx.local(t)
    };
    let mut v = parts(base).v;
    v[from..from + n].copy_from_slice(&new[..n]);
    let t = make(v);
    let t = if utc { t } else { cx.to_utc(t) };
    Ok(store(cx, a, clip(t)))
}
fn two(f: f64) -> String {
    format!("{f:02}")
}
fn year(y: f64) -> String {
    if y < 0.0 {
        format!("-{:04}", -y)
    } else {
        format!("{y:04}")
    }
}
fn iso(t: f64) -> String {
    let p = parts(t);
    let y = p.v[0];
    let y = if (0.0..=9999.0).contains(&y) {
        format!("{y:04}")
    } else {
        format!("{}{:06}", if y < 0.0 { '-' } else { '+' }, y.abs())
    };
    let [_, m, d, h, min, s, ms] = p.v;
    format!("{y}-{:02}-{d:02}T{h:02}:{min:02}:{s:02}.{ms:03}Z", m + 1.0)
}
fn text(cx: &mut Cx, a: &Args, f: fn(&mut Cx, f64) -> String) -> JsResult {
    let t = this(cx, a)?;
    let s = if t.is_nan() {
        "Invalid Date".into()
    } else {
        f(cx, t)
    };
    Ok(cx.str_value(&s))
}
fn show(cx: &mut Cx, t: f64, date: bool, time: bool) -> String {
    let (offset, name) = cx.zone().at((t / 1000.0).floor() as i64);
    let p = parts(t + offset as f64 * 1000.0);
    let mut out = vec![];
    if date {
        let (d, m) = (&DAYS[p.weekday][..3], &MONTHS[p.v[1] as usize][..3]);
        out.push(format!("{d} {m} {} {}", two(p.v[2]), year(p.v[0])));
    }
    if time {
        let o = offset.abs() / 60;
        let sign = if offset < 0 { '-' } else { '+' };
        out.push(format!(
            "{}:{}:{} GMT{sign}{:02}{:02} ({name})",
            two(p.v[3]),
            two(p.v[4]),
            two(p.v[5]),
            o / 60,
            o % 60
        ));
    }
    out.join(" ")
}

fn parse(cx: &mut Cx, s: &str) -> f64 {
    let s = s.trim();
    if s.len() > 200 {
        return f64::NAN;
    }
    let (t, local) = match parse_iso(s) {
        Some(r) => r,
        None if s.starts_with("-000000") => return f64::NAN,
        None => match parse_loose(s) {
            Some(r) => r,
            None => return f64::NAN,
        },
    };
    clip(if local { cx.to_utc(t) } else { t })
}
/// The format of the standard. The second value: whether it speaks of the local time.
fn parse_iso(s: &str) -> Option<(f64, bool)> {
    let b = s.as_bytes();
    let mut i = 0;
    let digits = |i: &mut usize, n: usize| -> Option<f64> {
        let part = b.get(*i..*i + n)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        *i += n;
        Some(part.iter().fold(0.0, |v, c| v * 10.0 + (c - b'0') as f64))
    };
    let at = |i: usize, c: u8| b.get(i) == Some(&c);
    let y = if at(0, b'+') || at(0, b'-') {
        i = 1;
        let y = digits(&mut i, 6)?;
        if at(0, b'-') {
            if y == 0.0 {
                return None;
            }
            -y
        } else {
            y
        }
    } else {
        digits(&mut i, 4)?
    };
    let mut v = [y, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    if at(i, b'-') {
        i += 1;
        v[1] = digits(&mut i, 2)? - 1.0;
        if at(i, b'-') {
            i += 1;
            v[2] = digits(&mut i, 2)?;
        }
    }
    let mut local = false;
    let mut offset = 0.0;
    if at(i, b'T') || at(i, b't') || at(i, b' ') {
        i += 1;
        v[3] = digits(&mut i, 2)?;
        if !at(i, b':') {
            return None;
        }
        i += 1;
        v[4] = digits(&mut i, 2)?;
        if at(i, b':') {
            i += 1;
            v[5] = digits(&mut i, 2)?;
            if at(i, b'.') || at(i, b',') {
                i += 1;
                let start = i;
                let mut unit = 100.0;
                while b.get(i).is_some_and(u8::is_ascii_digit) {
                    if i - start < 3 {
                        v[6] += (b[i] - b'0') as f64 * unit;
                        unit /= 10.0;
                    }
                    i += 1;
                }
                if i == start {
                    return None;
                }
            }
        }
        if at(i, b'Z') || at(i, b'z') {
            i += 1;
        } else if at(i, b'+') || at(i, b'-') {
            let sign = if at(i, b'-') { -1.0 } else { 1.0 };
            i += 1;
            let h = digits(&mut i, 2)?;
            if at(i, b':') {
                i += 1;
            }
            let m = digits(&mut i, 2)?;
            if h > 23.0 || m > 59.0 {
                return None;
            }
            offset = sign * (h * 60.0 + m) * 60_000.0;
        } else {
            local = true;
        }
    }
    let [y, m, d, h, min, s, ms] = v;
    let days = make_day(y, m + 1.0, 1.0) - make_day(y, m, 1.0);
    let end = h == 24.0 && min == 0.0 && s == 0.0 && ms == 0.0;
    if i != b.len()
        || m > 11.0
        || d < 1.0
        || d > days
        || h > 23.0 && !end
        || min > 59.0
        || s > 59.0
        || m < 0.0
    {
        return None;
    }
    Some((make(v) - offset, local))
}
/// What other engines also understand: `Dec 23, 2026 10:00 PM`, `23 December 2026`, `12/23/2026`, the results
/// of `toString` and `toUTCString`…
fn parse_loose(s: &str) -> Option<(f64, bool)> {
    let mut nums: Vec<f64> = vec![];
    let mut month = None;
    let (mut h, mut m, mut sec, mut ms) = (None, 0.0, 0.0, 0.0);
    let mut offset = None;
    let mut pm = None;
    let mut year_first = false;
    // `1997-3-8T11:19` is neither the format of the standard nor one that people write.
    if s.as_bytes()
        .windows(2)
        .any(|w| w[0].is_ascii_digit() && w[1] == b'T')
    {
        return None;
    }
    let s = s
        .strip_prefix('+')
        .filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(s);
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let number = |i: &mut usize| -> (f64, usize) {
        let start = *i;
        let mut n = 0.0;
        while let Some(d) = b.get(*i).and_then(|c| c.to_digit(10)) {
            n = n * 10.0 + d as f64;
            *i += 1;
        }
        (n, *i - start)
    };
    while i < b.len() {
        let c = b[i];
        if c == '(' {
            let mut depth = 0;
            while i < b.len() {
                depth += (b[i] == '(') as i32 - (b[i] == ')') as i32;
                i += 1;
                if depth == 0 {
                    break;
                }
            }
        } else if c.is_ascii_digit() {
            let (n, len) = number(&mut i);
            if b.get(i) == Some(&':') && h.is_none() {
                h = Some(n);
                i += 1;
                m = number(&mut i).0;
                if b.get(i) == Some(&':') {
                    i += 1;
                    sec = number(&mut i).0;
                    if b.get(i) == Some(&'.') {
                        i += 1;
                        let (n, len) = number(&mut i);
                        ms = (n * 1000.0 / 10f64.powi(len as i32)).floor();
                    }
                }
            } else {
                if nums.is_empty() && (len > 2 || n > 31.0) {
                    year_first = true;
                }
                nums.push(n);
            }
        } else if c.is_alphabetic() {
            let start = i;
            while b.get(i).is_some_and(|c| c.is_alphabetic()) {
                i += 1;
            }
            let w: String = b[start..i].iter().collect::<String>().to_ascii_lowercase();
            match w.as_str() {
                "am" => pm = Some(false),
                "pm" => pm = Some(true),
                "z" | "gmt" | "utc" | "ut" => offset = offset.or(Some(0.0)),
                "t" if !nums.is_empty() => {}
                "est" => offset = Some(-300.0),
                "edt" | "cst" => offset = Some(if w == "edt" { -240.0 } else { -360.0 }),
                "cdt" | "mst" => offset = Some(if w == "cdt" { -300.0 } else { -420.0 }),
                "mdt" | "pst" => offset = Some(if w == "mdt" { -360.0 } else { -480.0 }),
                "pdt" => offset = Some(-420.0),
                _ => {
                    let like = |list: &[&str]| {
                        list.iter().position(|x| {
                            w.len() >= 3 && x.to_ascii_lowercase().starts_with(&w[..3.min(w.len())])
                        })
                    };
                    if !w.is_ascii() {
                        return None;
                    }
                    if let Some(i) = like(&MONTHS) {
                        month = Some(i as f64);
                    } else if like(&DAYS).is_none() {
                        return None;
                    }
                }
            }
        } else if (c == '+' || c == '-') && (h.is_some() || offset.is_some()) {
            i += 1;
            let (n, len) = number(&mut i);
            let mut o = if len > 2 {
                (n / 100.0).floor() * 60.0 + n % 100.0
            } else {
                n * 60.0
            };
            if len <= 2 && b.get(i) == Some(&':') {
                i += 1;
                o += number(&mut i).0;
            }
            if len == 0 {
                return None;
            }
            offset = Some(if c == '-' { -o } else { o });
        } else if c.is_whitespace() || ",/-.".contains(c) {
            i += 1;
        } else {
            return None;
        }
    }
    let (y, mo, d) = match (month, nums.as_slice()) {
        (Some(m), &[a, b]) if year_first => (a, m, b),
        (Some(m), &[a, b]) => (b, m, a),
        (Some(m), &[a]) if a > 31.0 => (a, m, 1.0),
        (Some(m), &[a]) => (2001.0, m, a),
        (None, &[a, b, c]) if year_first => (a, b - 1.0, c),
        (None, &[a, b, c]) => (c, a - 1.0, b),
        (None, &[a, b]) if year_first => (a, b - 1.0, 1.0),
        (None, &[a, b]) => (2001.0, a - 1.0, b),
        _ => return None,
    };
    let y = if y >= 100.0 || year_first && b.iter().take_while(|c| c.is_ascii_digit()).count() > 2 {
        y
    } else if y < 50.0 {
        2000.0 + y
    } else {
        1900.0 + y
    };
    let mut hour = h.unwrap_or(0.0);
    if let Some(pm) = pm {
        if !(1.0..=12.0).contains(&hour) {
            return None;
        }
        hour = hour % 12.0 + if pm { 12.0 } else { 0.0 };
    }
    let fine = (0.0..12.0).contains(&mo)
        && (1.0..=31.0).contains(&d)
        && hour <= 24.0
        && m < 60.0
        && sec < 60.0;
    if !fine {
        return None;
    }
    let t = make([y, mo, d, hour, m, sec, ms]);
    Some((t - offset.unwrap_or(0.0) * 60_000.0, offset.is_none()))
}
