//! `PlainDate`, `PlainTime`, `PlainDateTime`, `PlainYearMonth` and `PlainMonthDay`.
use super::calendar::*;
use super::*;

// The class that a getter belongs to, and what it gives: one function serves for all.
const DATE: u8 = 0;
const TIME: u8 = 1;
const DATE_TIME: u8 = 2;
const YEAR_MONTH: u8 = 3;
const MONTH_DAY: u8 = 4;
pub(super) const ZONED: u8 = 5;
const NAMES: [&str; 6] = [
    "PlainDate",
    "PlainTime",
    "PlainDateTime",
    "PlainYearMonth",
    "PlainMonthDay",
    "ZonedDateTime",
];

/// The time, its calendar and the data of `this`, which has to be of the class.
pub(super) fn this<const C: u8>(cx: &mut Cx, a: &Args) -> JsResult<(Local, Cal)> {
    if let Some(t) = cx.temporal(a.this) {
        let mine = match t {
            T::Date(..) => DATE,
            T::Time(_) => TIME,
            T::DateTime(..) => DATE_TIME,
            T::YearMonth(..) => YEAR_MONTH,
            T::MonthDay(..) => MONTH_DAY,
            T::Zoned(..) => ZONED,
            _ => 9,
        };
        if mine == C
            && let Some(l) = t.local()
        {
            return Ok((l, t.cal().unwrap_or(Cal::Iso)));
        }
    }
    Err(cx.wrong_this(a, NAMES[C as usize]))
}

fn year_days(d: Date) -> i64 {
    365 + leap(d.y) as i64
}
fn get<const C: u8, const F: u8>(cx: &mut Cx, a: &Args) -> JsResult {
    let (l, cal) = this::<C>(cx, a)?;
    let d = l.date;
    let iso = cal == Cal::Iso;
    match F {
        0 => Ok(cx.str_value(cal.id())),
        1 => Ok(cal.era(d).map_or(Value::UNDEFINED, |e| cx.str_value(e.0))),
        2 => Ok(cal
            .era(d)
            .map_or(Value::UNDEFINED, |e| Value::number(e.1 as f64))),
        3 => number(d.y + cal.shift()),
        4 => number(d.m),
        5 => Ok(cx.str_value(&format!("M{:02}", d.m))),
        6 => number(d.d),
        7 => number(d.weekday()),
        8 => number(d.day_of_year()),
        9 if iso => number(d.week().0),
        10 if iso => number(d.week().1),
        9 | 10 => Ok(Value::UNDEFINED),
        11 => number(7),
        12 => number(month_days(d.y, d.m)),
        13 => number(year_days(d)),
        14 => number(12),
        15 => Ok(leap(d.y).into()),
        n => number(clock(l.time)[n as usize - 16]),
    }
}
macro_rules! getters {
    ($cx:expr, $p:expr, $c:ident: $($name:literal $n:literal),*) => {
        $cx.getters($p, &[$(($name, get::<$c, $n>)),*])
    };
}
pub(super) fn date_getters<const C: u8>(cx: &mut Cx, p: Object) {
    getters!(cx, p, C: "calendarId" 0, "era" 1, "eraYear" 2, "year" 3, "month" 4, "monthCode" 5, "day" 6,
        "dayOfWeek" 7, "dayOfYear" 8, "weekOfYear" 9, "yearOfWeek" 10, "daysInWeek" 11, "daysInMonth" 12,
        "daysInYear" 13, "monthsInYear" 14, "inLeapYear" 15);
}
pub(super) fn time_getters<const C: u8>(cx: &mut Cx, p: Object) {
    getters!(cx, p, C: "hour" 16, "minute" 17, "second" 18, "millisecond" 19, "microsecond" 20,
        "nanosecond" 21);
}

// --- Conversions.
impl Cx {
    fn parse_with(
        &mut self,
        v: Value,
        f: fn(&str) -> Option<parse::Parsed>,
    ) -> JsResult<parse::Parsed> {
        if !v.is_string() {
            return Err(self
                .type_error("A Temporal object, an object with fields or a string was expected"));
        }
        let s = self.to_rust_string(v)?;
        // A moment in UTC says nothing of a clock.
        match f(&s).filter(|p| !p.z) {
            Some(p) => Ok(p),
            None => Err(self.range_error(format!("{}: '{s}'", parse::BAD))),
        }
    }
    pub(super) fn to_date(&mut self, v: Value, options: Value) -> JsResult<(Date, Cal)> {
        if let Some(o) = v.as_object() {
            if let Some(t @ (T::Date(..) | T::DateTime(..) | T::Zoned(..))) = self.temporal(v)
                && let (Some(l), Some(c)) = (t.local(), t.cal())
            {
                self.overflow(options)?;
                return Ok((l.date, c));
            }
            let cal = self.calendar_of(o)?;
            let f = self.read_fields(o, cal, F_DATE, Some(0))?;
            let reject = self.overflow(options)?;
            return Ok((self.date_of_fields(&f, cal, reject)?, cal));
        }
        let p = self.parse_with(v, parse::date_time)?;
        let cal = self.parsed_calendar(p.calendar.clone())?;
        self.overflow(options)?;
        let d = p.date().ok_or(OUT).and_then(Date::check).or_range(self)?;
        Ok((d, cal))
    }
    pub(super) fn to_time(&mut self, v: Value, options: Value) -> JsResult<i128> {
        if let Some(o) = v.as_object() {
            if let Some(t @ (T::Time(_) | T::DateTime(..) | T::Zoned(..))) = self.temporal(v)
                && let Some(l) = t.local()
            {
                self.overflow(options)?;
                return Ok(l.time);
            }
            let f = self.read_fields(o, Cal::Iso, F_TIME, None)?;
            let reject = self.overflow(options)?;
            return time_of(f.clock(), reject).or_range(self);
        }
        let p = self.parse_with(v, |s| {
            parse::time(s).or_else(|| parse::date_time(s).filter(|p| p.time.is_some()))
        })?;
        self.overflow(options)?;
        Ok(p.time.unwrap_or(0))
    }
    /// The time of an argument; midnight if there is none.
    pub(super) fn time_or_midnight(&mut self, v: Value) -> JsResult<i128> {
        if v.is_undefined() {
            Ok(0)
        } else {
            self.to_time(v, Value::UNDEFINED)
        }
    }
    fn to_date_time(&mut self, v: Value, options: Value) -> JsResult<(Local, Cal)> {
        if let Some(o) = v.as_object() {
            if let Some(t @ (T::Date(..) | T::DateTime(..) | T::Zoned(..))) = self.temporal(v)
                && let (Some(l), Some(c)) = (t.local(), t.cal())
            {
                self.overflow(options)?;
                return Ok((l, c));
            }
            let cal = self.calendar_of(o)?;
            let f = self.read_fields(o, cal, F_DATE | F_TIME, Some(0))?;
            let reject = self.overflow(options)?;
            let d = self.date_of_fields(&f, cal, reject)?;
            let t = time_of(f.clock(), reject).or_range(self)?;
            let l = Local::new(d, t).check().or_range(self)?;
            return Ok((l, cal));
        }
        let p = self.parse_with(v, parse::date_time)?;
        let cal = self.parsed_calendar(p.calendar.clone())?;
        self.overflow(options)?;
        let l = p.date().ok_or(OUT);
        let l = l.and_then(|d| Local::new(d, p.time.unwrap_or(0)).check());
        Ok((l.or_range(self)?, cal))
    }
    fn to_year_month(&mut self, v: Value, options: Value) -> JsResult<(Date, Cal)> {
        if let Some(o) = v.as_object() {
            if let Some(&T::YearMonth(d, c)) = self.temporal(v) {
                self.overflow(options)?;
                return Ok((d, c));
            }
            let cal = self.calendar_of(o)?;
            let f = self.read_fields(o, cal, F_YEAR | F_MONTH, Some(0))?;
            let reject = self.overflow(options)?;
            return Ok((self.month_of_fields(&f, cal, reject)?, cal));
        }
        let p = self.parse_with(v, |s| parse::date_time(s).or_else(|| parse::year_month(s)))?;
        let cal = self.parsed_calendar(p.calendar.clone())?;
        if p.day.is_none() && cal != Cal::Iso {
            return Err(self.range_error(parse::BAD));
        }
        self.overflow(options)?;
        let d = Date::new(p.year.unwrap_or(0), p.month, 1);
        if !d.month_in_limits() {
            return Err(self.range_error(OUT));
        }
        Ok((d, cal))
    }
    fn to_month_day(&mut self, v: Value, options: Value) -> JsResult<(Date, Cal)> {
        if let Some(o) = v.as_object() {
            if let Some(&T::MonthDay(d, c)) = self.temporal(v) {
                self.overflow(options)?;
                return Ok((d, c));
            }
            let cal = self.calendar_of(o)?;
            let f = self.read_fields(o, cal, F_DATE, Some(0))?;
            let reject = self.overflow(options)?;
            return Ok((self.day_of_fields(&f, cal, reject)?, cal));
        }
        let p = self.parse_with(v, |s| parse::month_day(s).or_else(|| parse::date_time(s)))?;
        let cal = self.parsed_calendar(p.calendar.clone())?;
        if p.year.is_none() && cal != Cal::Iso {
            return Err(self.range_error(parse::BAD));
        }
        self.overflow(options)?;
        let d = Date::new(1972, p.month, p.day.unwrap_or(1));
        if cal != Cal::Iso && !p.date().is_some_and(Date::in_limits) {
            return Err(self.range_error(OUT));
        }
        Ok((d, cal))
    }
    /// The argument of `with`: an object with some fields and nothing else.
    pub(super) fn partial(&mut self, v: Value) -> JsResult<Object> {
        let o = match v.as_object() {
            Some(o) if !matches!(self.temporal(v), Some(t) if !matches!(t, T::Instant(_) | T::Duration(_))) => {
                o
            }
            _ => return Err(self.type_error("An object with some fields was expected")),
        };
        for name in ["calendar", "timeZone"] {
            let k = self.key(name);
            if !self.get(o, k)?.is_undefined() {
                return Err(self.type_error(format!("'{name}' cannot be changed here")));
            }
        }
        Ok(o)
    }
    pub(super) fn same_calendar(&mut self, a: Cal, b: Cal) -> JsResult<()> {
        if a != b {
            return Err(self.range_error("The calendars are different"));
        }
        Ok(())
    }
    pub(super) fn duration_value(&mut self, s: Span, largest: Unit, since: bool) -> JsResult {
        let d = s.to_dur(largest).or_range(self)?;
        self.new_temporal(T::Duration(if since { d.map(|v| 0.0 - v) } else { d }))
    }
}
pub(super) fn sign_of(o: std::cmp::Ordering) -> Value {
    Value::int(o as i32)
}

// --- PlainDate.
fn date_new(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Temporal.PlainDate")?;
    let (y, m, d) = (
        cx.int_arg(a.get(0))?,
        cx.int_arg(a.get(1))?,
        cx.int_arg(a.get(2))?,
    );
    let cal = cx.calendar_arg(a.get(3))?;
    let d = cx.exact_date(y, m, d)?;
    cx.make_temporal(a, T::Date(d, cal))
}
fn date_add(cx: &mut Cx, a: &Args, neg: bool) -> JsResult {
    let (l, cal) = this::<DATE>(cx, a)?;
    let d = cx.to_duration_signed(a.get(0), neg)?;
    let reject = cx.overflow(a.get(1))?;
    let mut s = Span::of(&d);
    s.date.d += (s.time / iso::DAY) as i64;
    let d = l.date.add(&s.date, reject).or_range(cx)?;
    cx.new_temporal(T::Date(d, cal))
}
fn date_until(cx: &mut Cx, a: &Args, since: bool) -> JsResult {
    let (l, cal) = this::<DATE>(cx, a)?;
    let (to, other) = cx.to_date(a.get(0), Value::UNDEFINED)?;
    cx.same_calendar(cal, other)?;
    let r = cx.difference_options(a.get(1), since, Group::Date, &[], Unit::Day, Unit::Day)?;
    let s = difference_rounded(l, Local::new(to, 0), &day_only(r));
    let s = s.or_range(cx)?;
    cx.duration_value(s, Unit::Day, since)
}
/// Between dates there is nothing smaller than a day.
fn day_only(r: Rounding) -> Rounding {
    if r.smallest == Unit::Day && r.step == 1 {
        return Rounding {
            smallest: Unit::Nano,
            ..r
        };
    }
    r
}
fn date_with(cx: &mut Cx, a: &Args) -> JsResult {
    let (l, cal) = this::<DATE>(cx, a)?;
    let o = cx.partial(a.get(0))?;
    let f = cx.read_fields(o, cal, F_DATE, None)?;
    let f = Fields::of(l.date, cal, F_DATE).merge(f, cal);
    let reject = cx.overflow(a.get(1))?;
    let d = cx.date_of_fields(&f, cal, reject)?;
    cx.new_temporal(T::Date(d, cal))
}
fn date_zoned(cx: &mut Cx, a: &Args) -> JsResult {
    let (l, cal) = this::<DATE>(cx, a)?;
    let v = a.get(0);
    let (mut zone, mut time) = (v, Value::UNDEFINED);
    if let Some(o) = v.as_object()
        && !matches!(cx.temporal(v), Some(T::Zoned(..)))
    {
        let k = cx.key("timeZone");
        let z = cx.get(o, k)?;
        if !z.is_undefined() {
            zone = z;
            let k = cx.key("plainTime");
            time = cx.get(o, k)?;
        }
    }
    let zone = cx.to_zone(zone)?;
    let n = if time.is_undefined() {
        zone.start_of(l.date)
    } else {
        let t = cx.to_time(time, Value::UNDEFINED)?;
        Local::new(l.date, t)
            .check()
            .and_then(|l| zone.moment(l, Clash::Compatible))
    };
    let n = n.or_range(cx)?;
    cx.new_temporal(T::Zoned(n, zone, cal))
}
fn init_date(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(ns, "PlainDate", 3, date_new, Intr::PlainDateProto);
    let p = cx.intr(Intr::PlainDateProto);
    date_getters::<DATE>(cx, p);
    cx.methods(
        c,
        &[
            ("from", 1, |cx, a| {
                let (d, c) = cx.to_date(a.get(0), a.get(1))?;
                cx.new_temporal(T::Date(d, c))
            }),
            ("compare", 2, |cx, a| {
                let x = cx.to_date(a.get(0), Value::UNDEFINED)?;
                let y = cx.to_date(a.get(1), Value::UNDEFINED)?;
                Ok(sign_of(x.0.cmp(&y.0)))
            }),
        ],
    );
    cx.methods(
        p,
        &[
            ("add", 1, |cx, a| date_add(cx, a, false)),
            ("subtract", 1, |cx, a| date_add(cx, a, true)),
            ("until", 1, |cx, a| date_until(cx, a, false)),
            ("since", 1, |cx, a| date_until(cx, a, true)),
            ("with", 1, date_with),
            ("withCalendar", 1, |cx, a| {
                let (l, _) = this::<DATE>(cx, a)?;
                let c = cx.to_calendar(a.get(0))?;
                cx.new_temporal(T::Date(l.date, c))
            }),
            ("equals", 1, |cx, a| {
                let (l, c) = this::<DATE>(cx, a)?;
                let x = cx.to_date(a.get(0), Value::UNDEFINED)?;
                Ok((x == (l.date, c)).into())
            }),
            ("toPlainYearMonth", 0, |cx, a| {
                let (l, c) = this::<DATE>(cx, a)?;
                cx.new_temporal(T::YearMonth(Date { d: 1, ..l.date }, c))
            }),
            ("toPlainMonthDay", 0, |cx, a| {
                let (l, c) = this::<DATE>(cx, a)?;
                cx.new_temporal(T::MonthDay(Date { y: 1972, ..l.date }, c))
            }),
            ("toPlainDateTime", 0, |cx, a| {
                let (l, c) = this::<DATE>(cx, a)?;
                let t = cx.time_or_midnight(a.get(0))?;
                cx.new_temporal(T::DateTime(Local::new(l.date, t), c))
            }),
            ("toZonedDateTime", 1, date_zoned),
            ("toString", 0, |cx, a| {
                let (l, c) = this::<DATE>(cx, a)?;
                let o = cx.options_object(a.get(0))?;
                let show = cx.show_calendar(o)?;
                Ok(cx.str_value(&(date_text(l.date) + &calendar_text(c, show))))
            }),
            ("toJSON", 0, |cx, a| {
                let (l, c) = this::<DATE>(cx, a)?;
                Ok(cx.str_value(&(date_text(l.date) + &calendar_text(c, Show::Auto))))
            }),
            ("toLocaleString", 0, |cx, a| {
                this::<DATE>(cx, a)?;
                intl::dates::temporal_locale(cx, a)
            }),
        ],
    );
}

// --- PlainTime.
fn time_new(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Temporal.PlainTime")?;
    let mut v = [0.0; 6];
    for (i, v) in v.iter_mut().enumerate() {
        *v = cx.int_or(a.get(i), 0.0)?;
    }
    let t = time_of(v, true).or_range(cx)?;
    cx.make_temporal(a, T::Time(t))
}
fn time_add(cx: &mut Cx, a: &Args, neg: bool) -> JsResult {
    let (l, _) = this::<TIME>(cx, a)?;
    let d = cx.to_duration_signed(a.get(0), neg)?;
    cx.new_temporal(T::Time((l.time + Span::of(&d).time).rem_euclid(iso::DAY)))
}
fn time_until(cx: &mut Cx, a: &Args, since: bool) -> JsResult {
    let (l, _) = this::<TIME>(cx, a)?;
    let to = cx.to_time(a.get(0), Value::UNDEFINED)?;
    let r = cx.difference_options(a.get(1), since, Group::Time, &[], Unit::Nano, Unit::Hour)?;
    let s = Span {
        time: round(to - l.time, r.time_step(), r.mode),
        ..Default::default()
    };
    cx.duration_value(s, r.largest, since)
}
/// The digits, the step and the mode of a `toString`.
fn text_options(cx: &mut Cx, o: Option<Object>) -> JsResult<(Digits, i128, Mode)> {
    let digits = cx.digits_option(o)?;
    let mode = cx.rounding_mode(o, Mode::Trunc)?;
    let u = cx.unit(o, "smallestUnit")?;
    let (digits, step) = cx.precision(digits, u)?;
    Ok((digits, step, mode))
}
fn init_time(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(ns, "PlainTime", 0, time_new, Intr::PlainTimeProto);
    let p = cx.intr(Intr::PlainTimeProto);
    time_getters::<TIME>(cx, p);
    cx.methods(
        c,
        &[
            ("from", 1, |cx, a| {
                let t = cx.to_time(a.get(0), a.get(1))?;
                cx.new_temporal(T::Time(t))
            }),
            ("compare", 2, |cx, a| {
                let x = cx.to_time(a.get(0), Value::UNDEFINED)?;
                let y = cx.to_time(a.get(1), Value::UNDEFINED)?;
                Ok(sign_of(x.cmp(&y)))
            }),
        ],
    );
    cx.methods(
        p,
        &[
            ("add", 1, |cx, a| time_add(cx, a, false)),
            ("subtract", 1, |cx, a| time_add(cx, a, true)),
            ("until", 1, |cx, a| time_until(cx, a, false)),
            ("since", 1, |cx, a| time_until(cx, a, true)),
            ("with", 1, |cx, a| {
                let (l, _) = this::<TIME>(cx, a)?;
                let o = cx.partial(a.get(0))?;
                let f = cx.read_fields(o, Cal::Iso, F_TIME, None)?;
                let reject = cx.overflow(a.get(1))?;
                let mut v = clock(l.time).map(|v| v as f64);
                for (v, f) in v.iter_mut().zip(f.time) {
                    *v = f.unwrap_or(*v);
                }
                let t = time_of(v, reject).or_range(cx)?;
                cx.new_temporal(T::Time(t))
            }),
            ("round", 1, |cx, a| {
                let (l, _) = this::<TIME>(cx, a)?;
                let (u, step, mode) = cx.round_options(a.get(0), Group::Time, None)?;
                cx.check_increment(step, u.maximum().unwrap_or(1), false)?;
                let t = round(l.time, u.length() * step, mode);
                cx.new_temporal(T::Time(t % iso::DAY))
            }),
            ("equals", 1, |cx, a| {
                let (l, _) = this::<TIME>(cx, a)?;
                Ok((cx.to_time(a.get(0), Value::UNDEFINED)? == l.time).into())
            }),
            ("toString", 0, |cx, a| {
                let (l, _) = this::<TIME>(cx, a)?;
                let o = cx.options_object(a.get(0))?;
                let (digits, step, mode) = text_options(cx, o)?;
                let t = round(l.time, step, mode) % iso::DAY;
                Ok(cx.str_value(&time_text(t, digits)))
            }),
            ("toJSON", 0, |cx, a| {
                let (l, _) = this::<TIME>(cx, a)?;
                Ok(cx.str_value(&time_text(l.time, Digits::Auto)))
            }),
            ("toLocaleString", 0, |cx, a| {
                this::<TIME>(cx, a)?;
                intl::dates::temporal_locale(cx, a)
            }),
        ],
    );
}

// --- PlainDateTime.
fn date_time_new(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Temporal.PlainDateTime")?;
    let (y, m, d) = (
        cx.int_arg(a.get(0))?,
        cx.int_arg(a.get(1))?,
        cx.int_arg(a.get(2))?,
    );
    let mut v = [0.0; 6];
    for (i, v) in v.iter_mut().enumerate() {
        *v = cx.int_or(a.get(i + 3), 0.0)?;
    }
    let cal = cx.calendar_arg(a.get(9))?;
    let d = cx.exact_date(y, m, d)?;
    let t = time_of(v, true).or_range(cx)?;
    cx.make_temporal(a, T::DateTime(Local::new(d, t), cal))
}
fn date_time_add(cx: &mut Cx, a: &Args, neg: bool) -> JsResult {
    let (l, cal) = this::<DATE_TIME>(cx, a)?;
    let d = cx.to_duration_signed(a.get(0), neg)?;
    let reject = cx.overflow(a.get(1))?;
    let mut s = Span::flat(&d);
    let t = l.time + s.time;
    s.date.d = t.div_euclid(iso::DAY) as i64;
    let d = l.date.add(&s.date, reject).or_range(cx)?;
    cx.new_temporal(T::DateTime(Local::new(d, t.rem_euclid(iso::DAY)), cal))
}
fn date_time_until(cx: &mut Cx, a: &Args, since: bool) -> JsResult {
    let (l, cal) = this::<DATE_TIME>(cx, a)?;
    let (to, other) = cx.to_date_time(a.get(0), Value::UNDEFINED)?;
    cx.same_calendar(cal, other)?;
    let r = cx.difference_options(a.get(1), since, Group::Both, &[], Unit::Nano, Unit::Day)?;
    let s = l.check().and_then(|_| to.check());
    let s = s.and_then(|_| difference_rounded(l, to, &r)).or_range(cx)?;
    cx.duration_value(s, r.largest, since)
}
/// To a multiple of nanoseconds, which may take it to the next day.
pub(super) fn round_local(l: Local, step: i128, mode: Mode) -> Local {
    let t = round(l.time, step, mode);
    Local::new(l.date.plus_days((t / iso::DAY) as i64), t % iso::DAY)
}
fn date_time_with(cx: &mut Cx, a: &Args) -> JsResult {
    let (l, cal) = this::<DATE_TIME>(cx, a)?;
    let o = cx.partial(a.get(0))?;
    let f = cx.read_fields(o, cal, F_DATE | F_TIME, None)?;
    let mut old = Fields::of(l.date, cal, F_DATE);
    old.time = clock(l.time).map(|v| Some(v as f64));
    let f = old.merge(f, cal);
    let reject = cx.overflow(a.get(1))?;
    let d = cx.date_of_fields(&f, cal, reject)?;
    let t = time_of(f.clock(), reject).or_range(cx)?;
    cx.new_temporal(T::DateTime(Local::new(d, t), cal))
}
fn init_date_time(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(
        ns,
        "PlainDateTime",
        3,
        date_time_new,
        Intr::PlainDateTimeProto,
    );
    let p = cx.intr(Intr::PlainDateTimeProto);
    date_getters::<DATE_TIME>(cx, p);
    time_getters::<DATE_TIME>(cx, p);
    cx.methods(
        c,
        &[
            ("from", 1, |cx, a| {
                let (l, c) = cx.to_date_time(a.get(0), a.get(1))?;
                cx.new_temporal(T::DateTime(l, c))
            }),
            ("compare", 2, |cx, a| {
                let x = cx.to_date_time(a.get(0), Value::UNDEFINED)?;
                let y = cx.to_date_time(a.get(1), Value::UNDEFINED)?;
                Ok(sign_of(x.0.cmp(&y.0)))
            }),
        ],
    );
    cx.methods(
        p,
        &[
            ("add", 1, |cx, a| date_time_add(cx, a, false)),
            ("subtract", 1, |cx, a| date_time_add(cx, a, true)),
            ("until", 1, |cx, a| date_time_until(cx, a, false)),
            ("since", 1, |cx, a| date_time_until(cx, a, true)),
            ("with", 1, date_time_with),
            ("withPlainTime", 0, |cx, a| {
                let (l, c) = this::<DATE_TIME>(cx, a)?;
                let t = cx.time_or_midnight(a.get(0))?;
                cx.new_temporal(T::DateTime(Local::new(l.date, t), c))
            }),
            ("withCalendar", 1, |cx, a| {
                let (l, _) = this::<DATE_TIME>(cx, a)?;
                let c = cx.to_calendar(a.get(0))?;
                cx.new_temporal(T::DateTime(l, c))
            }),
            ("round", 1, |cx, a| {
                let (l, c) = this::<DATE_TIME>(cx, a)?;
                let (u, step, mode) = cx.round_options(a.get(0), Group::Time, Some(Unit::Day))?;
                match u.maximum() {
                    Some(max) => cx.check_increment(step, max, false)?,
                    None => cx.check_increment(step, 1, true)?,
                }
                cx.new_temporal(T::DateTime(round_local(l, u.length() * step, mode), c))
            }),
            ("equals", 1, |cx, a| {
                let x = this::<DATE_TIME>(cx, a)?;
                Ok((cx.to_date_time(a.get(0), Value::UNDEFINED)? == x).into())
            }),
            ("toPlainDate", 0, |cx, a| {
                let (l, c) = this::<DATE_TIME>(cx, a)?;
                cx.new_temporal(T::Date(l.date, c))
            }),
            ("toPlainTime", 0, |cx, a| {
                let (l, _) = this::<DATE_TIME>(cx, a)?;
                cx.new_temporal(T::Time(l.time))
            }),
            ("toZonedDateTime", 1, |cx, a| {
                let (l, c) = this::<DATE_TIME>(cx, a)?;
                let z = cx.to_zone(a.get(0))?;
                let o = cx.options_object(a.get(1))?;
                let clash = cx.disambiguation(o)?;
                let n = z.moment(l, clash).or_range(cx)?;
                cx.new_temporal(T::Zoned(n, z, c))
            }),
            ("toString", 0, |cx, a| {
                let (l, c) = this::<DATE_TIME>(cx, a)?;
                let o = cx.options_object(a.get(0))?;
                let show = cx.show_calendar(o)?;
                let (digits, step, mode) = text_options(cx, o)?;
                let l = round_local(l, step, mode).check().or_range(cx)?;
                Ok(cx.str_value(&(local_text(l, digits) + &calendar_text(c, show))))
            }),
            ("toJSON", 0, |cx, a| {
                let (l, c) = this::<DATE_TIME>(cx, a)?;
                let s = local_text(l, Digits::Auto) + &calendar_text(c, Show::Auto);
                Ok(cx.str_value(&s))
            }),
            ("toLocaleString", 0, |cx, a| {
                this::<DATE_TIME>(cx, a)?;
                intl::dates::temporal_locale(cx, a)
            }),
        ],
    );
}
pub(super) fn local_text(l: Local, d: Digits) -> String {
    format!("{}T{}", date_text(l.date), time_text(l.time, d))
}

// --- PlainYearMonth.
fn year_month_new(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Temporal.PlainYearMonth")?;
    let (y, m) = (cx.int_arg(a.get(0))?, cx.int_arg(a.get(1))?);
    let cal = cx.calendar_arg(a.get(2))?;
    let d = cx.int_or(a.get(3), 1.0)?;
    let d = cx.exact_date(y, m, d)?;
    cx.make_temporal(a, T::YearMonth(d, cal))
}
fn year_month_add(cx: &mut Cx, a: &Args, neg: bool) -> JsResult {
    let (l, cal) = this::<YEAR_MONTH>(cx, a)?;
    let d = cx.to_duration_signed(a.get(0), neg)?;
    let reject = cx.overflow(a.get(1))?;
    if largest_below_month(&d) {
        return Err(cx.range_error("Only years and months can be added to a month"));
    }
    let s = Span::of(&d);
    let from = Date { d: 1, ..l.date }.check().or_range(cx)?;
    let d = from.add(&s.date, reject).or_range(cx)?;
    cx.new_temporal(T::YearMonth(d, cal))
}
fn largest_below_month(d: &Dur) -> bool {
    d[2..].iter().any(|&v| v != 0.0)
}
fn year_month_until(cx: &mut Cx, a: &Args, since: bool) -> JsResult {
    let (l, cal) = this::<YEAR_MONTH>(cx, a)?;
    let (to, other) = cx.to_year_month(a.get(0), Value::UNDEFINED)?;
    cx.same_calendar(cal, other)?;
    let not = [Unit::Week, Unit::Day];
    let r = cx.difference_options(a.get(1), since, Group::Date, &not, Unit::Month, Unit::Year)?;
    if l.date == to {
        return cx.duration_value(Span::default(), Unit::Day, since);
    }
    let first = |d: Date| Date { d: 1, ..d }.check();
    let (from, to) = (first(l.date).or_range(cx)?, first(to).or_range(cx)?);
    let r = if r.smallest == Unit::Month && r.step == 1 {
        Rounding {
            smallest: Unit::Nano,
            ..r
        }
    } else {
        r
    };
    let s = difference_rounded(Local::new(from, 0), Local::new(to, 0), &r).or_range(cx)?;
    cx.duration_value(s, Unit::Day, since)
}
/// `YYYY-MM`, or the whole date if the calendar needs it.
fn short_text(d: Date, c: Cal, show: Show, year: bool) -> String {
    let s = date_text(d);
    let whole = c != Cal::Iso || matches!(show, Show::Always | Show::Critical);
    let s = match (whole, year) {
        (true, _) => &s[..],
        (_, true) => &s[..s.len() - 3],
        _ => &s[s.len() - 5..],
    };
    s.to_string() + &calendar_text(c, show)
}
fn init_year_month(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(
        ns,
        "PlainYearMonth",
        2,
        year_month_new,
        Intr::PlainYearMonthProto,
    );
    let p = cx.intr(Intr::PlainYearMonthProto);
    getters!(cx, p, YEAR_MONTH: "calendarId" 0, "era" 1, "eraYear" 2, "year" 3, "month" 4, "monthCode" 5,
        "daysInYear" 13, "daysInMonth" 12, "monthsInYear" 14, "inLeapYear" 15);
    cx.methods(
        c,
        &[
            ("from", 1, |cx, a| {
                let (d, c) = cx.to_year_month(a.get(0), a.get(1))?;
                cx.new_temporal(T::YearMonth(d, c))
            }),
            ("compare", 2, |cx, a| {
                let x = cx.to_year_month(a.get(0), Value::UNDEFINED)?;
                let y = cx.to_year_month(a.get(1), Value::UNDEFINED)?;
                Ok(sign_of(x.0.cmp(&y.0)))
            }),
        ],
    );
    cx.methods(
        p,
        &[
            ("add", 1, |cx, a| year_month_add(cx, a, false)),
            ("subtract", 1, |cx, a| year_month_add(cx, a, true)),
            ("until", 1, |cx, a| year_month_until(cx, a, false)),
            ("since", 1, |cx, a| year_month_until(cx, a, true)),
            ("with", 1, |cx, a| {
                let (l, cal) = this::<YEAR_MONTH>(cx, a)?;
                let o = cx.partial(a.get(0))?;
                let f = cx.read_fields(o, cal, F_YEAR | F_MONTH, None)?;
                let f = Fields::of(l.date, cal, F_YEAR | F_MONTH).merge(f, cal);
                let reject = cx.overflow(a.get(1))?;
                let d = cx.month_of_fields(&f, cal, reject)?;
                cx.new_temporal(T::YearMonth(d, cal))
            }),
            ("equals", 1, |cx, a| {
                let (l, c) = this::<YEAR_MONTH>(cx, a)?;
                let x = cx.to_year_month(a.get(0), Value::UNDEFINED)?;
                Ok((x == (l.date, c)).into())
            }),
            ("toPlainDate", 1, |cx, a| {
                let (l, cal) = this::<YEAR_MONTH>(cx, a)?;
                let Some(o) = a.get(0).as_object() else {
                    return Err(cx.type_error("An object with a day was expected"));
                };
                let f = cx.read_fields(o, cal, F_DAY, None)?;
                let f = Fields::of(l.date, cal, F_YEAR | F_MONTH).merge(f, cal);
                let d = cx.date_of_fields(&f, cal, false)?;
                cx.new_temporal(T::Date(d, cal))
            }),
            ("toString", 0, |cx, a| {
                let (l, c) = this::<YEAR_MONTH>(cx, a)?;
                let o = cx.options_object(a.get(0))?;
                let show = cx.show_calendar(o)?;
                Ok(cx.str_value(&short_text(l.date, c, show, true)))
            }),
            ("toJSON", 0, |cx, a| {
                let (l, c) = this::<YEAR_MONTH>(cx, a)?;
                Ok(cx.str_value(&short_text(l.date, c, Show::Auto, true)))
            }),
            ("toLocaleString", 0, |cx, a| {
                this::<YEAR_MONTH>(cx, a)?;
                intl::dates::temporal_locale(cx, a)
            }),
        ],
    );
}

// --- PlainMonthDay.
fn month_day_new(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Temporal.PlainMonthDay")?;
    let (m, d) = (cx.int_arg(a.get(0))?, cx.int_arg(a.get(1))?);
    let cal = cx.calendar_arg(a.get(2))?;
    let y = cx.int_or(a.get(3), 1972.0)?;
    let d = cx.exact_date(y, m, d)?;
    cx.make_temporal(a, T::MonthDay(d, cal))
}
fn init_month_day(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(
        ns,
        "PlainMonthDay",
        2,
        month_day_new,
        Intr::PlainMonthDayProto,
    );
    let p = cx.intr(Intr::PlainMonthDayProto);
    getters!(cx, p, MONTH_DAY: "calendarId" 0, "monthCode" 5, "day" 6);
    cx.methods(
        c,
        &[("from", 1, |cx, a| {
            let (d, c) = cx.to_month_day(a.get(0), a.get(1))?;
            cx.new_temporal(T::MonthDay(d, c))
        })],
    );
    cx.methods(
        p,
        &[
            ("with", 1, |cx, a| {
                let (l, cal) = this::<MONTH_DAY>(cx, a)?;
                let o = cx.partial(a.get(0))?;
                let f = cx.read_fields(o, cal, F_DATE, None)?;
                let f = Fields::of(l.date, cal, F_MONTH | F_DAY).merge(f, cal);
                let reject = cx.overflow(a.get(1))?;
                let d = cx.day_of_fields(&f, cal, reject)?;
                cx.new_temporal(T::MonthDay(d, cal))
            }),
            ("equals", 1, |cx, a| {
                let (l, c) = this::<MONTH_DAY>(cx, a)?;
                let x = cx.to_month_day(a.get(0), Value::UNDEFINED)?;
                Ok((x == (l.date, c)).into())
            }),
            ("toPlainDate", 1, |cx, a| {
                let (l, cal) = this::<MONTH_DAY>(cx, a)?;
                let Some(o) = a.get(0).as_object() else {
                    return Err(cx.type_error("An object with a year was expected"));
                };
                let f = cx.read_fields(o, cal, F_YEAR, None)?;
                let f = Fields::of(l.date, cal, F_MONTH | F_DAY).merge(f, cal);
                let d = cx.date_of_fields(&f, cal, false)?;
                cx.new_temporal(T::Date(d, cal))
            }),
            ("toString", 0, |cx, a| {
                let (l, c) = this::<MONTH_DAY>(cx, a)?;
                let o = cx.options_object(a.get(0))?;
                let show = cx.show_calendar(o)?;
                Ok(cx.str_value(&short_text(l.date, c, show, false)))
            }),
            ("toJSON", 0, |cx, a| {
                let (l, c) = this::<MONTH_DAY>(cx, a)?;
                Ok(cx.str_value(&short_text(l.date, c, Show::Auto, false)))
            }),
            ("toLocaleString", 0, |cx, a| {
                this::<MONTH_DAY>(cx, a)?;
                intl::dates::temporal_locale(cx, a)
            }),
        ],
    );
}

pub(super) fn init(cx: &mut Cx, ns: Object) {
    init_date(cx, ns);
    init_time(cx, ns);
    init_date_time(cx, ns);
    init_year_month(cx, ns);
    init_month_day(cx, ns);
}
