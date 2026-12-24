//! `Temporal.Duration`.
use super::*;

/// Its fields in alphabetical order, which is how they are read.
const SORTED: [usize; 10] = [3, 4, 8, 7, 5, 1, 9, 6, 2, 0];

fn this(cx: &mut Cx, a: &Args) -> JsResult<Dur> {
    match cx.temporal(a.this) {
        Some(T::Duration(d)) => Ok(*d),
        _ => Err(cx.wrong_this(a, "Duration")),
    }
}
/// From where to count, for the units that have no fixed length.
enum Relative {
    Nothing,
    Date(Date),
    Zoned(i128, Zone),
}
impl Cx {
    fn whole(&mut self, v: Value) -> JsResult<f64> {
        let n = self.to_number(v)?;
        if !n.is_finite() || n.fract() != 0.0 {
            return Err(self.range_error("Durations are made of whole numbers"));
        }
        Ok(n + 0.0)
    }
    /// The fields that an object has; at least one.
    fn duration_fields(&mut self, v: Value) -> JsResult<[Option<f64>; 10]> {
        let Some(o) = v.as_object() else {
            return Err(
                self.type_error("A duration, an object with its fields or a string was expected")
            );
        };
        let mut d = [None; 10];
        for i in SORTED {
            let k = self.key(UNITS[i].2);
            let v = self.get(o, k)?;
            if !v.is_undefined() {
                d[i] = Some(self.whole(v)?);
            }
        }
        if d.iter().all(Option::is_none) {
            return Err(self.type_error("The object has none of the fields of a duration"));
        }
        Ok(d)
    }
    pub(super) fn to_duration(&mut self, v: Value) -> JsResult<Dur> {
        if let Some(T::Duration(d)) = self.temporal(v) {
            return Ok(*d);
        }
        if v.is_string() {
            let s = self.to_rust_string(v)?;
            let Some(d) = parse::duration(&s) else {
                return Err(self.range_error(format!("Invalid duration '{s}'")));
            };
            return check_dur(d).or_range(self);
        }
        let d = self.duration_fields(v)?.map(|v| v.unwrap_or(0.0));
        check_dur(d).or_range(self)
    }
    pub(super) fn to_duration_signed(&mut self, v: Value, neg: bool) -> JsResult<Dur> {
        let d = self.to_duration(v)?;
        Ok(if neg { d.map(|v| 0.0 - v) } else { d })
    }
    /// The option `relativeTo`.
    fn relative(&mut self, o: Option<Object>) -> JsResult<Relative> {
        let Some(o) = o else {
            return Ok(Relative::Nothing);
        };
        let k = self.key("relativeTo");
        let v = self.get(o, k)?;
        if v.is_undefined() {
            return Ok(Relative::Nothing);
        }
        if let Some(o) = v.as_object() {
            match self.temporal(v) {
                Some(T::Zoned(n, z, _)) => return Ok(Relative::Zoned(*n, z.clone())),
                Some(T::Date(d, _)) => return Ok(Relative::Date(*d)),
                Some(T::DateTime(l, _)) => return Ok(Relative::Date(l.date)),
                _ => {}
            }
            let cal = self.calendar_of(o)?;
            use calendar::*;
            let f = self.read_fields(o, cal, F_DATE | F_TIME | F_OFFSET | F_ZONE, Some(0))?;
            let d = self.date_of_fields(&f, cal, false)?;
            let t = time_of(f.clock(), false).or_range(self)?;
            let Some(z) = f.zone else {
                return Ok(Relative::Date(d));
            };
            let from = zoned::From {
                time: Some(t),
                offset: f.offset.map(|o| o.0),
                exact: false,
                minutes: false,
                clash: Clash::Compatible,
                option: Offset::Reject,
            };
            let n = from.moment(d, &z).or_range(self)?;
            return Ok(Relative::Zoned(n, z));
        }
        if !v.is_string() {
            return Err(self.type_error("relativeTo must be a date, an object or a string"));
        }
        let s = self.to_rust_string(v)?;
        let p = parse::date_time(&s);
        let Some((p, d)) = p.and_then(|p| p.date().map(|d| (p, d))) else {
            return Err(self.range_error(format!("{}: '{s}'", parse::BAD)));
        };
        self.parsed_calendar(p.calendar.clone())?;
        let Some(name) = &p.zone else {
            if p.z {
                return Err(self.range_error("A moment in UTC needs a time zone"));
            }
            return Ok(Relative::Date(d.check().or_range(self)?));
        };
        let z = self.zone_named(name)?;
        let from = zoned::From::parsed(&p, Clash::Compatible, Offset::Reject);
        let n = from.moment(d, &z).or_range(self)?;
        Ok(Relative::Zoned(n, z))
    }
    fn need_relative(&mut self) -> Error {
        self.range_error("Years, months and weeks need relativeTo")
    }
}
/// The end of a duration that starts on a date, and that start.
fn end_from(d: Date, x: &Dur) -> R<(Local, Local)> {
    let mut s = Span::flat(x);
    s.date.d = s.time.div_euclid(iso::DAY) as i64;
    let to = Local::new(d.add(&s.date, false)?, s.time.rem_euclid(iso::DAY));
    let from = Local::new(d, 0);
    if from != to {
        from.check()?;
        to.check()?;
    }
    Ok((from, to))
}
fn make(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Temporal.Duration")?;
    let mut d = [0.0; 10];
    for (i, x) in d.iter_mut().enumerate() {
        let v = a.get(i);
        if !v.is_undefined() {
            *x = cx.whole(v)?;
        }
    }
    let d = check_dur(d).or_range(cx)?;
    cx.make_temporal(a, T::Duration(d))
}
fn add(cx: &mut Cx, a: &Args, neg: bool) -> JsResult {
    let x = this(cx, a)?;
    let y = cx.to_duration_signed(a.get(0), neg)?;
    let largest = largest_of(&x).min(largest_of(&y));
    if largest.is_calendar() {
        return Err(cx.need_relative());
    }
    let s = Span {
        time: Span::flat(&x).time + Span::flat(&y).time,
        ..Default::default()
    };
    cx.duration_value(s, largest, false)
}
fn round_method(cx: &mut Cx, a: &Args) -> JsResult {
    let x = this(cx, a)?;
    let v = a.get(0);
    if v.is_undefined() {
        return Err(cx.type_error("round needs a unit"));
    }
    let (mut big, mut relative, mut step, mut mode) =
        (Asked::Nothing, Relative::Nothing, 1, Mode::HalfExpand);
    let small = if v.is_string() {
        let s = cx.to_rust_string(v)?;
        cx.unit_named(&s)?
    } else {
        let o = cx.options_object(v)?;
        big = cx.unit(o, "largestUnit")?;
        relative = cx.relative(o)?;
        step = cx.increment(o)?;
        mode = cx.rounding_mode(o, Mode::HalfExpand)?;
        cx.unit(o, "smallestUnit")?
    };
    cx.check_unit(small, Group::Both, None)?;
    if big == Asked::Nothing && small == Asked::Nothing {
        return Err(cx.range_error("largestUnit or smallestUnit is required"));
    }
    let smallest = match small {
        Asked::Unit(u) => u,
        _ => Unit::Nano,
    };
    let own = largest_of(&x);
    let largest = match big {
        Asked::Unit(u) => u,
        _ => own.min(smallest),
    };
    if largest > smallest {
        return Err(cx.range_error("largestUnit is smaller than smallestUnit"));
    }
    if let Some(max) = smallest.maximum() {
        cx.check_increment(step, max, false)?;
    }
    if step > 1 && smallest.is_date() && largest != smallest {
        return Err(cx.range_error("That roundingIncrement needs one unit only"));
    }
    let r = Rounding {
        largest,
        smallest,
        step,
        mode,
    };
    let (s, largest) = match relative {
        Relative::Zoned(n, z) => {
            let to = add_zoned(n, &z, &Span::of(&x), false).or_range(cx)?;
            let s = difference_zoned_rounded(n, to, &z, &r);
            (
                s,
                largest.max(if largest.is_date() {
                    Unit::Hour
                } else {
                    largest
                }),
            )
        }
        Relative::Date(d) => {
            let s = end_from(d, &x).and_then(|(from, to)| difference_rounded(from, to, &r));
            (s, largest)
        }
        Relative::Nothing => {
            if own.is_calendar() || largest.is_calendar() {
                return Err(cx.need_relative());
            }
            let time = round(Span::flat(&x).time, r.time_step(), mode);
            let s = Span {
                time,
                ..Default::default()
            };
            (Ok(s), largest)
        }
    };
    let s = s.or_range(cx)?;
    cx.duration_value(s, largest, false)
}
fn total_method(cx: &mut Cx, a: &Args) -> JsResult {
    let x = this(cx, a)?;
    let v = a.get(0);
    if v.is_undefined() {
        return Err(cx.type_error("total needs a unit"));
    }
    let (relative, unit) = if v.is_string() {
        let s = cx.to_rust_string(v)?;
        (Relative::Nothing, cx.unit_named(&s)?)
    } else {
        let o = cx.options_object(v)?;
        (cx.relative(o)?, cx.unit(o, "unit")?)
    };
    cx.check_unit(unit, Group::Both, None)?;
    let Asked::Unit(unit) = unit else {
        return Err(cx.range_error("unit is required"));
    };
    let n = match relative {
        Relative::Zoned(n, z) => add_zoned(n, &z, &Span::of(&x), false).and_then(|to| {
            if !unit.is_date() {
                return Ok(ratio(to - n, unit.length()));
            }
            let s = difference_zoned(n, to, &z, unit)?;
            let at = Origin {
                ns: n,
                local: z.local(n),
                zone: Some(&z),
            };
            total(s, to, &at, unit)
        }),
        Relative::Date(d) => end_from(d, &x).and_then(|(from, to)| {
            if from == to {
                return Ok(0.0);
            }
            let at = Origin {
                ns: from.utc(),
                local: from,
                zone: None,
            };
            total(difference(from, to, unit), to.utc(), &at, unit)
        }),
        Relative::Nothing => {
            if largest_of(&x).is_calendar() || unit.is_calendar() {
                return Err(cx.need_relative());
            }
            Ok(ratio(Span::flat(&x).time, unit.length()))
        }
    };
    Ok(Value::number(n.or_range(cx)?))
}
fn compare(cx: &mut Cx, a: &Args) -> JsResult {
    let (x, y) = (cx.to_duration(a.get(0))?, cx.to_duration(a.get(1))?);
    let o = cx.options_object(a.get(2))?;
    let relative = cx.relative(o)?;
    if x == y {
        return Ok(Value::int(0));
    }
    let (p, q) = (largest_of(&x), largest_of(&y));
    if let Relative::Zoned(n, z) = &relative
        && (p.is_date() || q.is_date())
    {
        let p = add_zoned(*n, z, &Span::of(&x), false).or_range(cx)?;
        let q = add_zoned(*n, z, &Span::of(&y), false).or_range(cx)?;
        return Ok(plain::sign_of(p.cmp(&q)));
    }
    let mut time = |x: &Dur| -> JsResult<i128> {
        let s = Span::flat(x);
        if !(p.is_calendar() || q.is_calendar()) {
            return Ok(s.time);
        }
        let Relative::Date(d) = relative else {
            return Err(cx.need_relative());
        };
        let there = d.add(&s.date, false).or_range(cx)?;
        let time = s.time + (there.days() - d.days()) as i128 * iso::DAY;
        if time.abs() >= MAX_TIME {
            return Err(cx.range_error(OUT));
        }
        Ok(time)
    };
    let (p, q) = (time(&x)?, time(&y)?);
    Ok(plain::sign_of(p.cmp(&q)))
}
fn text(d: &Dur, digits: Digits) -> String {
    let mut s = String::from(if dur_sign(d) < 0.0 { "-P" } else { "P" });
    let d = d.map(|v| v.abs() as i128);
    for (v, c) in d[..4].iter().zip("YMWD".chars()) {
        if *v != 0 {
            s += &format!("{v}{c}");
        }
    }
    let rest: i128 = (6..10).map(|i| d[i] * UNITS[i].0.length()).sum();
    let (seconds, f) = (rest / 1_000_000_000, (rest % 1_000_000_000) as i64);
    let mut t = String::new();
    for (v, c) in d[4..6].iter().zip("HM".chars()) {
        if *v != 0 {
            t += &format!("{v}{c}");
        }
    }
    let nothing = d[..6].iter().all(|&v| v == 0);
    if rest != 0 || nothing || digits != Digits::Auto {
        t += &format!("{seconds}{}S", fraction_text(f, digits));
    }
    if !t.is_empty() {
        s += "T";
        s += &t;
    }
    s
}
fn to_string(cx: &mut Cx, a: &Args) -> JsResult {
    let x = this(cx, a)?;
    let o = cx.options_object(a.get(0))?;
    let digits = cx.digits_option(o)?;
    let mode = cx.rounding_mode(o, Mode::Trunc)?;
    let u = cx.unit(o, "smallestUnit")?;
    if u == Asked::Unit(Unit::Minute) {
        return Err(cx.range_error("That unit cannot be used here"));
    }
    let (digits, step) = cx.precision(digits, u)?;
    if step == 1 {
        return Ok(cx.str_value(&text(&x, digits)));
    }
    let mut s = Span::of(&x);
    s.time = round(s.time, step, mode);
    let largest = largest_of(&x).min(Unit::Second);
    // The days that the rounding completes stay apart from the hours of before.
    let d = s.to_dur(largest).or_range(cx)?;
    Ok(cx.str_value(&text(&d, digits)))
}

pub(super) fn init(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(ns, "Duration", 0, make, Intr::DurationProto);
    let p = cx.intr(Intr::DurationProto);
    fn field<const I: usize>(cx: &mut Cx, a: &Args) -> JsResult {
        Ok(Value::number(this(cx, a)?[I]))
    }
    cx.methods(
        c,
        &[
            ("from", 1, |cx, a| {
                let d = cx.to_duration(a.get(0))?;
                cx.new_temporal(T::Duration(d))
            }),
            ("compare", 2, compare),
        ],
    );
    cx.getters(
        p,
        &[
            ("years", field::<0>),
            ("months", field::<1>),
            ("weeks", field::<2>),
            ("days", field::<3>),
            ("hours", field::<4>),
            ("minutes", field::<5>),
            ("seconds", field::<6>),
            ("milliseconds", field::<7>),
            ("microseconds", field::<8>),
            ("nanoseconds", field::<9>),
            ("sign", |cx, a| Ok(Value::number(dur_sign(&this(cx, a)?)))),
            ("blank", |cx, a| Ok((dur_sign(&this(cx, a)?) == 0.0).into())),
        ],
    );
    cx.methods(
        p,
        &[
            ("with", 1, |cx, a| {
                let mut d = this(cx, a)?;
                let f = cx.duration_fields(a.get(0))?;
                for (d, f) in d.iter_mut().zip(f) {
                    *d = f.unwrap_or(*d);
                }
                let d = check_dur(d).or_range(cx)?;
                cx.new_temporal(T::Duration(d))
            }),
            ("negated", 0, |cx, a| {
                let d = this(cx, a)?.map(|v| 0.0 - v);
                cx.new_temporal(T::Duration(d))
            }),
            ("abs", 0, |cx, a| {
                let d = this(cx, a)?.map(f64::abs);
                cx.new_temporal(T::Duration(d))
            }),
            ("add", 1, |cx, a| add(cx, a, false)),
            ("subtract", 1, |cx, a| add(cx, a, true)),
            ("round", 1, round_method),
            ("total", 1, total_method),
            ("toString", 0, to_string),
            ("toJSON", 0, |cx, a| {
                let d = this(cx, a)?;
                Ok(cx.str_value(&text(&d, Digits::Auto)))
            }),
            ("toLocaleString", 0, |cx, a| {
                let d = this(cx, a)?;
                Ok(cx.str_value(&text(&d, Digits::Auto)))
            }),
        ],
    );
}
