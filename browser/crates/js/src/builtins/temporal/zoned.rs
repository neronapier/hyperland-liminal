//! `Instant`, `ZonedDateTime` and `Now`.
use super::calendar::*;
use super::plain::{ZONED, date_getters, local_text, round_local, sign_of, time_getters};
use super::*;

/// How to find the moment of a date with a time zone.
pub(super) struct From {
    /// Without it, the first moment of the day.
    pub time: Option<i128>,
    pub offset: Option<i128>,
    /// It said `Z`: there is nothing to interpret.
    pub exact: bool,
    /// The difference may be rounded to minutes.
    pub minutes: bool,
    pub clash: Clash,
    pub option: Offset,
}
impl From {
    pub fn parsed(p: &parse::Parsed, clash: Clash, option: Offset) -> From {
        From {
            time: p.time,
            offset: p.offset.map(|o| o.0),
            exact: p.z,
            minutes: p.offset.is_some_and(|o| !o.1),
            clash,
            option,
        }
    }
    pub fn moment(&self, d: Date, z: &Zone) -> R<i128> {
        let Some(time) = self.time else {
            return z.start_of(d);
        };
        let l = Local::new(d, time);
        let offset = match (self.exact, self.offset, self.option) {
            (true, ..) => return Ok(check_moment(l.check()?.utc())?),
            (_, Some(o), Offset::Use) => return check_moment(l.check()?.utc() - o),
            (_, Some(o), Offset::Prefer | Offset::Reject) => o,
            _ => return z.moment(l.check()?, self.clash),
        };
        if d.days().abs() > 100_000_000 {
            return Err(OUT);
        }
        for n in z.moments(l)? {
            let own = l.utc() - n;
            let near = round(own, Unit::Minute.length(), Mode::HalfExpand);
            if own == offset || self.minutes && near == offset {
                return Ok(n);
            }
        }
        if self.option == Offset::Reject {
            return Err("The time zone does not have that offset at that time");
        }
        z.moment(l, self.clash)
    }
}
fn this(cx: &mut Cx, a: &Args) -> JsResult<(i128, Zone, Cal)> {
    match cx.temporal(a.this) {
        Some(T::Zoned(n, z, c)) => Ok((*n, z.clone(), *c)),
        _ => Err(cx.wrong_this(a, "ZonedDateTime")),
    }
}
fn instant(cx: &mut Cx, a: &Args) -> JsResult<i128> {
    match cx.temporal(a.this) {
        Some(T::Instant(n)) => Ok(*n),
        _ => Err(cx.wrong_this(a, "Instant")),
    }
}
fn now() -> i128 {
    date::now() as i128 * 1_000_000
}

impl Cx {
    fn to_instant(&mut self, v: Value) -> JsResult<i128> {
        if let Some(T::Instant(n) | T::Zoned(n, ..)) = self.temporal(v) {
            return Ok(*n);
        }
        let v = self.to_primitive(v, crate::convert::Hint::String)?;
        if !v.is_string() {
            return Err(self.type_error("An instant or a string was expected"));
        }
        let s = self.to_rust_string(v)?;
        let n = parse::date_time(&s).and_then(|p| {
            let offset = if p.z { 0 } else { p.offset?.0 };
            Some(Local::new(p.date()?, p.time?).utc() - offset)
        });
        match n {
            Some(n) => check_moment(n).or_range(self),
            None => Err(self.range_error(format!("{}: '{s}'", parse::BAD))),
        }
    }
    fn to_zoned(&mut self, v: Value, options: Value) -> JsResult<(i128, Zone, Cal)> {
        let read = |cx: &mut Cx| {
            let o = cx.options_object(options)?;
            let clash = cx.disambiguation(o)?;
            let offset = cx.offset_option(o, Offset::Reject)?;
            Ok::<_, Error>((clash, offset, cx.overflow_of(o)?))
        };
        if let Some(o) = v.as_object() {
            if let Some(T::Zoned(n, z, c)) = self.temporal(v) {
                let r = (*n, z.clone(), *c);
                read(self)?;
                return Ok(r);
            }
            let cal = self.calendar_of(o)?;
            let which = F_DATE | F_TIME | F_OFFSET | F_ZONE;
            let mut f = self.read_fields(o, cal, which, Some(F_ZONE))?;
            let (clash, option, reject) = read(self)?;
            let d = self.date_of_fields(&f, cal, reject)?;
            let time = Some(time_of(f.clock(), reject).or_range(self)?);
            let Some(z) = f.zone.take() else {
                return Err(self.type_error("Missing field 'timeZone'"));
            };
            let from = From {
                time,
                offset: f.offset.map(|o| o.0),
                exact: false,
                minutes: false,
                clash,
                option,
            };
            let n = from.moment(d, &z).or_range(self)?;
            return Ok((n, z, cal));
        }
        if !v.is_string() {
            return Err(self.type_error("A date with a time zone was expected"));
        }
        let s = self.to_rust_string(v)?;
        let p = parse::date_time(&s);
        let Some((p, name, d)) = p.and_then(|p| Some((p.clone(), p.zone.clone()?, p.date()?)))
        else {
            return Err(self.range_error(format!("{}: '{s}'", parse::BAD)));
        };
        let z = self.zone_named(&name)?;
        let cal = self.parsed_calendar(p.calendar.clone())?;
        let (clash, option, _) = read(self)?;
        let n = From::parsed(&p, clash, option)
            .moment(d, &z)
            .or_range(self)?;
        Ok((n, z, cal))
    }
}

// --- Instant.
fn instant_until(cx: &mut Cx, a: &Args, since: bool) -> JsResult {
    let n = instant(cx, a)?;
    let to = cx.to_instant(a.get(0))?;
    let r = cx.difference_options(a.get(1), since, Group::Time, &[], Unit::Nano, Unit::Second)?;
    let s = Span {
        time: round(to - n, r.time_step(), r.mode),
        ..Default::default()
    };
    cx.duration_value(s, r.largest, since)
}
fn instant_add(cx: &mut Cx, a: &Args, neg: bool) -> JsResult {
    let n = instant(cx, a)?;
    let d = cx.to_duration_signed(a.get(0), neg)?;
    if d[..4].iter().any(|&v| v != 0.0) {
        return Err(cx.range_error("Only hours and smaller units can be added to an instant"));
    }
    cx.new_temporal(T::Instant(n + Span::of(&d).time))
}
fn instant_text(n: i128, z: Option<&Zone>, digits: Digits) -> String {
    match z {
        None => local_text(Local::from_utc(n), digits) + "Z",
        Some(z) => local_text(z.local(n), digits) + &rounded_offset(z.offset(n)),
    }
}
fn rounded_offset(o: i128) -> String {
    offset_text(round(o, Unit::Minute.length(), Mode::HalfExpand))
}
fn init_instant(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(
        ns,
        "Instant",
        1,
        |cx, a| {
            cx.need_new(a, "Temporal.Instant")?;
            let n = cx.big_moment(a.get(0))?;
            cx.make_temporal(a, T::Instant(n))
        },
        Intr::InstantProto,
    );
    let p = cx.intr(Intr::InstantProto);
    cx.methods(
        c,
        &[
            ("from", 1, |cx, a| {
                let n = cx.to_instant(a.get(0))?;
                cx.new_temporal(T::Instant(n))
            }),
            ("fromEpochMilliseconds", 1, |cx, a| {
                let n = cx.to_number(a.get(0))?;
                if n.fract() != 0.0 || !n.is_finite() || n.abs() > 8.64e15 {
                    return Err(cx.range_error("A whole number of milliseconds was expected"));
                }
                cx.new_temporal(T::Instant(n as i128 * 1_000_000))
            }),
            ("fromEpochNanoseconds", 1, |cx, a| {
                let n = cx.big_moment(a.get(0))?;
                cx.new_temporal(T::Instant(n))
            }),
            ("compare", 2, |cx, a| {
                let (x, y) = (cx.to_instant(a.get(0))?, cx.to_instant(a.get(1))?);
                Ok(sign_of(x.cmp(&y)))
            }),
        ],
    );
    cx.getters(
        p,
        &[
            ("epochMilliseconds", |cx, a| {
                number(instant(cx, a)?.div_euclid(1_000_000) as i64)
            }),
            ("epochNanoseconds", |cx, a| {
                let n = instant(cx, a)?;
                Ok(cx.moment_big(n))
            }),
        ],
    );
    cx.methods(
        p,
        &[
            ("add", 1, |cx, a| instant_add(cx, a, false)),
            ("subtract", 1, |cx, a| instant_add(cx, a, true)),
            ("until", 1, |cx, a| instant_until(cx, a, false)),
            ("since", 1, |cx, a| instant_until(cx, a, true)),
            ("round", 1, |cx, a| {
                let n = instant(cx, a)?;
                let (u, step, mode) = cx.round_options(a.get(0), Group::Time, None)?;
                cx.check_increment(step, iso::DAY / u.length(), true)?;
                cx.new_temporal(T::Instant(round_moment(n, u.length() * step, mode)))
            }),
            ("equals", 1, |cx, a| {
                let n = instant(cx, a)?;
                Ok((cx.to_instant(a.get(0))? == n).into())
            }),
            ("toString", 0, |cx, a| {
                let n = instant(cx, a)?;
                let o = cx.options_object(a.get(0))?;
                let digits = cx.digits_option(o)?;
                let mode = cx.rounding_mode(o, Mode::Trunc)?;
                let u = cx.unit(o, "smallestUnit")?;
                let mut zone = Value::UNDEFINED;
                if let Some(o) = o {
                    let k = cx.key("timeZone");
                    zone = cx.get(o, k)?;
                }
                let (digits, step) = cx.precision(digits, u)?;
                let z = if zone.is_undefined() {
                    None
                } else {
                    Some(cx.to_zone(zone)?)
                };
                let n = check_moment(round_moment(n, step, mode)).or_range(cx)?;
                Ok(cx.str_value(&instant_text(n, z.as_ref(), digits)))
            }),
            ("toJSON", 0, |cx, a| {
                let n = instant(cx, a)?;
                Ok(cx.str_value(&instant_text(n, None, Digits::Auto)))
            }),
            ("toLocaleString", 0, |cx, a| {
                instant(cx, a)?;
                intl::dates::temporal_locale(cx, a)
            }),
            ("toZonedDateTimeISO", 1, |cx, a| {
                let n = instant(cx, a)?;
                let z = cx.to_zone(a.get(0))?;
                cx.new_temporal(T::Zoned(n, z, Cal::Iso))
            }),
        ],
    );
}

// --- ZonedDateTime.
fn make(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Temporal.ZonedDateTime")?;
    let n = cx.big_moment(a.get(0))?;
    if !a.get(1).is_string() {
        return Err(cx.type_error("The time zone must be a string"));
    }
    let s = cx.to_rust_string(a.get(1))?;
    let z = cx.zone_named(&s)?;
    let c = cx.calendar_arg(a.get(2))?;
    cx.make_temporal(a, T::Zoned(n, z, c))
}
fn add(cx: &mut Cx, a: &Args, neg: bool) -> JsResult {
    let (n, z, c) = this(cx, a)?;
    let d = cx.to_duration_signed(a.get(0), neg)?;
    let reject = cx.overflow(a.get(1))?;
    let n = add_zoned(n, &z, &Span::of(&d), reject).or_range(cx)?;
    cx.new_temporal(T::Zoned(n, z, c))
}
fn until(cx: &mut Cx, a: &Args, since: bool) -> JsResult {
    let (n, z, c) = this(cx, a)?;
    let (to, other, cal) = cx.to_zoned(a.get(0), Value::UNDEFINED)?;
    cx.same_calendar(c, cal)?;
    let r = cx.difference_options(a.get(1), since, Group::Both, &[], Unit::Nano, Unit::Hour)?;
    if r.largest.is_date() && !cx.same_zone(&z, &other) {
        return Err(cx.range_error("With days or more, both have to be in the same time zone"));
    }
    if n == to {
        return cx.duration_value(Span::default(), Unit::Hour, since);
    }
    let s = difference_zoned_rounded(n, to, &z, &r).or_range(cx)?;
    cx.duration_value(s, r.largest.max(Unit::Hour), since)
}
fn with(cx: &mut Cx, a: &Args) -> JsResult {
    let (n, z, cal) = this(cx, a)?;
    let o = cx.partial(a.get(0))?;
    let l = z.local(n);
    let mut old = Fields::of(l.date, cal, F_DATE);
    old.time = clock(l.time).map(|v| Some(v as f64));
    old.offset = Some((z.offset(n), true));
    let f = cx.read_fields(o, cal, F_DATE | F_TIME | F_OFFSET, None)?;
    let f = old.merge(f, cal);
    let o = cx.options_object(a.get(1))?;
    let clash = cx.disambiguation(o)?;
    let option = cx.offset_option(o, Offset::Prefer)?;
    let reject = cx.overflow_of(o)?;
    let d = cx.date_of_fields(&f, cal, reject)?;
    let from = From {
        time: Some(time_of(f.clock(), reject).or_range(cx)?),
        offset: f.offset.map(|o| o.0),
        exact: false,
        minutes: false,
        clash,
        option,
    };
    let n = from.moment(d, &z).or_range(cx)?;
    cx.new_temporal(T::Zoned(n, z, cal))
}
fn day_limits(z: &Zone, d: Date) -> R<(i128, i128)> {
    Ok((z.start_of(d)?, z.start_of(d.plus_days(1))?))
}
fn round_method(cx: &mut Cx, a: &Args) -> JsResult {
    let (n, z, c) = this(cx, a)?;
    let (u, step, mode) = cx.round_options(a.get(0), Group::Time, Some(Unit::Day))?;
    match u.maximum() {
        Some(max) => cx.check_increment(step, max, false)?,
        None => cx.check_increment(step, 1, true)?,
    }
    let l = z.local(n);
    let r = if u == Unit::Day {
        day_limits(&z, l.date).map(|(from, to)| from + round_moment(n - from, to - from, mode))
    } else {
        let l = round_local(l, u.length() * step, mode);
        let from = From {
            time: Some(l.time),
            offset: Some(z.offset(n)),
            exact: false,
            minutes: false,
            clash: Clash::Compatible,
            option: Offset::Prefer,
        };
        from.moment(l.date, &z)
    };
    let n = r.or_range(cx)?;
    cx.new_temporal(T::Zoned(n, z, c))
}
fn text(n: i128, z: &Zone, c: Cal, digits: Digits, shown: [Show; 3]) -> String {
    let [cal, offset, zone] = shown;
    let mut s = local_text(z.local(n), digits);
    if offset != Show::Never {
        s += &rounded_offset(z.offset(n));
    }
    match zone {
        Show::Never => {}
        Show::Critical => s += &format!("[!{}]", z.id()),
        _ => s += &format!("[{}]", z.id()),
    }
    s + &calendar_text(c, cal)
}
fn to_string(cx: &mut Cx, a: &Args) -> JsResult {
    let (n, z, c) = this(cx, a)?;
    let o = cx.options_object(a.get(0))?;
    let cal = cx.show_calendar(o)?;
    let digits = cx.digits_option(o)?;
    let offset = cx.show_option(o, "offset", &[Show::Auto, Show::Never])?;
    let mode = cx.rounding_mode(o, Mode::Trunc)?;
    let u = cx.unit(o, "smallestUnit")?;
    let all = [Show::Auto, Show::Never, Show::Critical];
    let zone = cx.show_option(o, "timeZoneName", &all)?;
    let (digits, step) = cx.precision(digits, u)?;
    let n = check_moment(round_moment(n, step, mode)).or_range(cx)?;
    Ok(cx.str_value(&text(n, &z, c, digits, [cal, offset, zone])))
}
fn transition(cx: &mut Cx, a: &Args) -> JsResult {
    let (n, z, c) = this(cx, a)?;
    let v = a.get(0);
    let s = if v.is_string() {
        v
    } else if v.is_undefined() {
        return Err(cx.type_error("The direction is required"));
    } else {
        let o = cx.options_object(v)?;
        let k = cx.key("direction");
        match o {
            Some(o) => cx.get(o, k)?,
            None => Value::UNDEFINED,
        }
    };
    if s.is_undefined() {
        return Err(cx.range_error("The direction is required"));
    }
    let next = match cx.to_rust_string(s)?.as_str() {
        "next" => true,
        "previous" => false,
        _ => return Err(cx.range_error("The direction must be 'next' or 'previous'")),
    };
    match z.transition(n, next) {
        Some(n) => cx.new_temporal(T::Zoned(n, z, c)),
        None => Ok(Value::NULL),
    }
}
fn init_zoned(cx: &mut Cx, ns: Object) {
    let c = cx.temporal_class(ns, "ZonedDateTime", 2, make, Intr::ZonedDateTimeProto);
    let p = cx.intr(Intr::ZonedDateTimeProto);
    cx.methods(
        c,
        &[
            ("from", 1, |cx, a| {
                let (n, z, c) = cx.to_zoned(a.get(0), a.get(1))?;
                cx.new_temporal(T::Zoned(n, z, c))
            }),
            ("compare", 2, |cx, a| {
                let x = cx.to_zoned(a.get(0), Value::UNDEFINED)?;
                let y = cx.to_zoned(a.get(1), Value::UNDEFINED)?;
                Ok(sign_of(x.0.cmp(&y.0)))
            }),
        ],
    );
    date_getters::<ZONED>(cx, p);
    time_getters::<ZONED>(cx, p);
    cx.getters(
        p,
        &[
            ("timeZoneId", |cx, a| {
                let (_, z, _) = this(cx, a)?;
                Ok(cx.str_value(&z.id()))
            }),
            ("epochMilliseconds", |cx, a| {
                number(this(cx, a)?.0.div_euclid(1_000_000) as i64)
            }),
            ("epochNanoseconds", |cx, a| {
                let (n, ..) = this(cx, a)?;
                Ok(cx.moment_big(n))
            }),
            ("hoursInDay", |cx, a| {
                let (n, z, _) = this(cx, a)?;
                let (from, to) = day_limits(&z, z.local(n).date).or_range(cx)?;
                Ok(Value::number(ratio(to - from, Unit::Hour.length())))
            }),
            ("offsetNanoseconds", |cx, a| {
                let (n, z, _) = this(cx, a)?;
                number(z.offset(n) as i64)
            }),
            ("offset", |cx, a| {
                let (n, z, _) = this(cx, a)?;
                Ok(cx.str_value(&offset_text(z.offset(n))))
            }),
        ],
    );
    cx.methods(
        p,
        &[
            ("add", 1, |cx, a| add(cx, a, false)),
            ("subtract", 1, |cx, a| add(cx, a, true)),
            ("until", 1, |cx, a| until(cx, a, false)),
            ("since", 1, |cx, a| until(cx, a, true)),
            ("with", 1, with),
            ("withPlainTime", 0, |cx, a| {
                let (n, z, c) = this(cx, a)?;
                let d = z.local(n).date;
                let n = if a.get(0).is_undefined() {
                    z.start_of(d)
                } else {
                    let t = cx.to_time(a.get(0), Value::UNDEFINED)?;
                    let l = Local::new(d, t).check();
                    l.and_then(|l| z.moment(l, Clash::Compatible))
                };
                let n = n.or_range(cx)?;
                cx.new_temporal(T::Zoned(n, z, c))
            }),
            ("withTimeZone", 1, |cx, a| {
                let (n, _, c) = this(cx, a)?;
                let z = cx.to_zone(a.get(0))?;
                cx.new_temporal(T::Zoned(n, z, c))
            }),
            ("withCalendar", 1, |cx, a| {
                let (n, z, _) = this(cx, a)?;
                let c = cx.to_calendar(a.get(0))?;
                cx.new_temporal(T::Zoned(n, z, c))
            }),
            ("round", 1, round_method),
            ("equals", 1, |cx, a| {
                let (n, z, c) = this(cx, a)?;
                let (m, y, d) = cx.to_zoned(a.get(0), Value::UNDEFINED)?;
                Ok((n == m && c == d && cx.same_zone(&z, &y)).into())
            }),
            ("startOfDay", 0, |cx, a| {
                let (n, z, c) = this(cx, a)?;
                let n = z.start_of(z.local(n).date).or_range(cx)?;
                cx.new_temporal(T::Zoned(n, z, c))
            }),
            ("getTimeZoneTransition", 1, transition),
            ("toInstant", 0, |cx, a| {
                let (n, ..) = this(cx, a)?;
                cx.new_temporal(T::Instant(n))
            }),
            ("toPlainDate", 0, |cx, a| {
                let (n, z, c) = this(cx, a)?;
                cx.new_temporal(T::Date(z.local(n).date, c))
            }),
            ("toPlainTime", 0, |cx, a| {
                let (n, z, _) = this(cx, a)?;
                cx.new_temporal(T::Time(z.local(n).time))
            }),
            ("toPlainDateTime", 0, |cx, a| {
                let (n, z, c) = this(cx, a)?;
                cx.new_temporal(T::DateTime(z.local(n), c))
            }),
            ("toString", 0, to_string),
            ("toJSON", 0, |cx, a| {
                let (n, z, c) = this(cx, a)?;
                Ok(cx.str_value(&text(n, &z, c, Digits::Auto, [Show::Auto; 3])))
            }),
            ("toLocaleString", 0, |cx, a| {
                this(cx, a)?;
                intl::dates::temporal_locale(cx, a)
            }),
        ],
    );
}

// --- Now.
/// The zone that is asked for, or the one of the system.
fn zone_or_own(cx: &mut Cx, v: Value) -> JsResult<Zone> {
    if v.is_undefined() {
        Ok(Zone::Named(cx.zone()))
    } else {
        cx.to_zone(v)
    }
}
fn init_now(cx: &mut Cx, ns: Object) {
    let o = cx.new_object();
    let k = cx.key("Now");
    cx.put_raw(ns, k, o.into(), WC);
    cx.tag(o, "Temporal.Now");
    cx.methods(
        o,
        &[
            ("timeZoneId", 0, |cx, _| {
                let z = Zone::Named(cx.zone());
                Ok(cx.str_value(&z.id()))
            }),
            ("instant", 0, |cx, _| cx.new_temporal(T::Instant(now()))),
            ("plainDateTimeISO", 0, |cx, a| {
                let z = zone_or_own(cx, a.get(0))?;
                cx.new_temporal(T::DateTime(z.local(now()), Cal::Iso))
            }),
            ("zonedDateTimeISO", 0, |cx, a| {
                let z = zone_or_own(cx, a.get(0))?;
                cx.new_temporal(T::Zoned(now(), z, Cal::Iso))
            }),
            ("plainDateISO", 0, |cx, a| {
                let z = zone_or_own(cx, a.get(0))?;
                cx.new_temporal(T::Date(z.local(now()).date, Cal::Iso))
            }),
            ("plainTimeISO", 0, |cx, a| {
                let z = zone_or_own(cx, a.get(0))?;
                cx.new_temporal(T::Time(z.local(now()).time))
            }),
        ],
    );
}
pub(super) fn init(cx: &mut Cx, ns: Object) {
    init_instant(cx, ns);
    init_zoned(cx, ns);
    init_now(cx, ns);
}
