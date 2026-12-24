//! `Temporal`: dates, times, durations and moments with their time zone. The calendars are those that count
//! months as the ISO one: `iso8601`, `gregory`, `japanese`, `buddhist` and `roc`.
mod calendar;
mod duration;
mod iso;
mod options;
mod parse;
mod plain;
mod zone;
mod zoned;

use super::*;
pub(crate) use calendar::Cal;
use iso::*;
use options::*;
pub(crate) use zone::Zone;

/// What an object of `Temporal` keeps.
#[derive(Clone, Debug)]
pub enum Temporal {
    Instant(i128),
    Date(Date, Cal),
    Time(i128),
    DateTime(Local, Cal),
    Zoned(i128, Zone, Cal),
    /// With the day that its calendar takes as a reference.
    YearMonth(Date, Cal),
    /// With the year that its calendar takes as a reference.
    MonthDay(Date, Cal),
    Duration(Dur),
}
use Temporal as T;

impl T {
    fn proto(&self) -> Intr {
        match self {
            T::Instant(_) => Intr::InstantProto,
            T::Date(..) => Intr::PlainDateProto,
            T::Time(_) => Intr::PlainTimeProto,
            T::DateTime(..) => Intr::PlainDateTimeProto,
            T::Zoned(..) => Intr::ZonedDateTimeProto,
            T::YearMonth(..) => Intr::PlainYearMonthProto,
            T::MonthDay(..) => Intr::PlainMonthDayProto,
            T::Duration(_) => Intr::DurationProto,
        }
    }
    /// Within what can be represented.
    fn check(self) -> R<T> {
        match &self {
            T::Instant(n) | T::Zoned(n, ..) => check_moment(*n).map(|_| ())?,
            T::Date(d, _) | T::MonthDay(d, _) => d.check().map(|_| ())?,
            T::DateTime(l, _) => l.check().map(|_| ())?,
            T::YearMonth(d, _) if !d.month_in_limits() => return Err(OUT),
            _ => {}
        }
        Ok(self)
    }
    pub(crate) fn cal(&self) -> Option<Cal> {
        match self {
            T::Date(_, c)
            | T::DateTime(_, c)
            | T::Zoned(_, _, c)
            | T::YearMonth(_, c)
            | T::MonthDay(_, c) => Some(*c),
            _ => None,
        }
    }
    /// What its calendar and its clock show.
    pub(crate) fn local(&self) -> Option<Local> {
        Some(match self {
            T::Date(d, _) | T::YearMonth(d, _) | T::MonthDay(d, _) => Local::new(*d, 0),
            T::DateTime(l, _) => *l,
            T::Zoned(n, z, _) => z.local(*n),
            T::Time(t) => Local::new(Date::new(1970, 1, 1), *t),
            _ => return None,
        })
    }
}

/// Turns what is wrong with a value into a `RangeError`.
trait Checked<X> {
    fn or_range(self, cx: &mut Cx) -> JsResult<X>;
}
impl<X> Checked<X> for R<X> {
    fn or_range(self, cx: &mut Cx) -> JsResult<X> {
        self.map_err(|e| cx.range_error(e))
    }
}

impl Cx {
    pub(crate) fn temporal(&self, v: Value) -> Option<&Temporal> {
        match self.kind_of(v) {
            Kind::Temporal(t) => Some(t),
            _ => None,
        }
    }
    fn new_temporal(&mut self, t: T) -> JsResult {
        let t = t.check().or_range(self)?;
        Ok(self.new_intr(t.proto(), Kind::Temporal(Box::new(t))).into())
    }
    /// For a constructor: with the prototype of `new.target`.
    fn make_temporal(&mut self, a: &Args, t: T) -> JsResult {
        let t = t.check().or_range(self)?;
        Ok(self
            .create(a, t.proto(), Kind::Temporal(Box::new(t)))?
            .into())
    }
    fn temporal_class(&mut self, ns: Object, name: &str, len: u32, f: NativeFn, p: Intr) -> Object {
        let c = self.hidden_constructor(name, len, f, p);
        let key = self.key(name);
        self.put_raw(ns, key, c.into(), WC);
        let p = self.intr(p);
        self.tag(p, &format!("Temporal.{name}"));
        self.method(p, "valueOf", 0, |cx, _| {
            Err(cx.type_error("Temporal objects have no order: use compare or equals"))
        });
        c
    }
    pub(crate) fn init_temporal(&mut self) {
        let t = self.namespace("Temporal");
        plain::init(self, t);
        zoned::init(self, t);
        duration::init(self, t);
        let p = self.intr(Intr::DateProto);
        self.method(p, "toTemporalInstant", 0, |cx, a| {
            let t = date::this(cx, a)?;
            if t.is_nan() {
                return Err(cx.range_error("Invalid Date"));
            }
            cx.new_temporal(T::Instant(t as i128 * 1_000_000))
        });
    }
    /// The nanoseconds of a `BigInt`.
    fn big_moment(&mut self, v: Value) -> JsResult<i128> {
        let b = self.to_bigint(v)?;
        let n = if b.bits() > 100 {
            None
        } else {
            b.to_radix(10).parse().ok()
        };
        n.ok_or(OUT).and_then(check_moment).or_range(self)
    }
    fn moment_big(&mut self, n: i128) -> Value {
        let b = crate::bigint::BigInt::parse(n.unsigned_abs().to_string().as_bytes(), 10);
        let b = b.unwrap_or_else(|| crate::bigint::BigInt::from_i64(0));
        self.new_big(if n < 0 { b.neg() } else { b })
    }
    fn int_arg(&mut self, v: Value) -> JsResult<f64> {
        let n = self.to_number(v)?;
        if !n.is_finite() {
            return Err(self.range_error("A finite number was expected"));
        }
        Ok(n.trunc() + 0.0)
    }
    /// The integer of an argument of a constructor that may be missing.
    fn int_or(&mut self, v: Value, default: f64) -> JsResult<f64> {
        if v.is_undefined() {
            Ok(default)
        } else {
            self.int_arg(v)
        }
    }
    /// The date of three numbers as they are.
    fn exact_date(&mut self, y: f64, m: f64, d: f64) -> JsResult<Date> {
        let ok = y.abs() < 1e6 && (1.0..=12.0).contains(&m) && (1.0..=31.0).contains(&d);
        let x = Date::new(y as i64, m as i64, d as i64);
        if ok && x.is_valid() {
            Ok(x)
        } else {
            Err(self.range_error("The date does not exist"))
        }
    }
}
fn number(n: i64) -> JsResult {
    Ok(Value::number(n as f64))
}

// --- Texts.
fn date_text(d: Date) -> String {
    let y = if (0..=9999).contains(&d.y) {
        format!("{:04}", d.y)
    } else {
        format!("{}{:06}", if d.y < 0 { '-' } else { '+' }, d.y.abs())
    };
    format!("{y}-{:02}-{:02}", d.m, d.d)
}
/// How many digits of the second to show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Digits {
    Auto,
    Minute,
    Just(u32),
}
fn fraction_text(ns: i64, d: Digits) -> String {
    let all = format!("{ns:09}");
    let s = match d {
        Digits::Just(n) => &all[..n as usize],
        _ => all.trim_end_matches('0'),
    };
    if s.is_empty() {
        String::new()
    } else {
        format!(".{s}")
    }
}
fn time_text(t: i128, d: Digits) -> String {
    let [h, m, s, ..] = clock(t);
    if d == Digits::Minute {
        return format!("{h:02}:{m:02}");
    }
    let f = fraction_text((t % 1_000_000_000) as i64, d);
    format!("{h:02}:{m:02}:{s:02}{f}")
}
fn offset_text(ns: i128) -> String {
    let sign = if ns < 0 { '-' } else { '+' };
    let [h, m, s, ..] = clock(ns.abs());
    let mut t = format!("{sign}{h:02}:{m:02}");
    let f = (ns.abs() % 1_000_000_000) as i64;
    if s != 0 || f != 0 {
        t += &format!(":{s:02}{}", fraction_text(f, Digits::Auto));
    }
    t
}
