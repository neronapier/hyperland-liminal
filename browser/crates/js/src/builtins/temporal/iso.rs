//! The arithmetic of `Temporal`: dates of the ISO calendar, times, durations and how they are rounded.
//! Everything is exact, in nanoseconds of 128 bits.
use super::zone::Zone;
use crate::builtins::zone::{civil_from_days, days_from_civil};
use std::cmp::Ordering;

pub const DAY: i128 = 86_400_000_000_000;
/// The farthest moment from 1970.
pub const LIMIT: i128 = 100_000_000 * DAY;

/// What is wrong, as the message of a `RangeError`.
pub type R<T> = Result<T, &'static str>;
pub const OUT: &str = "The date or time is out of range";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Unit {
    Year,
    Month,
    Week,
    Day,
    Hour,
    Minute,
    Second,
    Milli,
    Micro,
    Nano,
}
pub const UNITS: [(Unit, &str, &str); 10] = [
    (Unit::Year, "year", "years"),
    (Unit::Month, "month", "months"),
    (Unit::Week, "week", "weeks"),
    (Unit::Day, "day", "days"),
    (Unit::Hour, "hour", "hours"),
    (Unit::Minute, "minute", "minutes"),
    (Unit::Second, "second", "seconds"),
    (Unit::Milli, "millisecond", "milliseconds"),
    (Unit::Micro, "microsecond", "microseconds"),
    (Unit::Nano, "nanosecond", "nanoseconds"),
];
impl Unit {
    pub fn is_calendar(self) -> bool {
        self <= Unit::Week
    }
    pub fn is_date(self) -> bool {
        self <= Unit::Day
    }
    /// Nanoseconds. The units of the calendar have no fixed length.
    pub fn length(self) -> i128 {
        match self {
            Unit::Hour => 3_600_000_000_000,
            Unit::Minute => 60_000_000_000,
            Unit::Second => 1_000_000_000,
            Unit::Milli => 1_000_000,
            Unit::Micro => 1000,
            Unit::Nano => 1,
            _ => DAY,
        }
    }
    /// The increment has to divide this one.
    pub fn maximum(self) -> Option<i128> {
        match self {
            Unit::Hour => Some(24),
            Unit::Minute | Unit::Second => Some(60),
            Unit::Milli | Unit::Micro | Unit::Nano => Some(1000),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}
impl Mode {
    pub const NAMES: [(&'static str, Mode); 9] = [
        ("ceil", Mode::Ceil),
        ("floor", Mode::Floor),
        ("expand", Mode::Expand),
        ("trunc", Mode::Trunc),
        ("halfCeil", Mode::HalfCeil),
        ("halfFloor", Mode::HalfFloor),
        ("halfExpand", Mode::HalfExpand),
        ("halfTrunc", Mode::HalfTrunc),
        ("halfEven", Mode::HalfEven),
    ];
    pub fn negate(self) -> Mode {
        match self {
            Mode::Ceil => Mode::Floor,
            Mode::Floor => Mode::Ceil,
            Mode::HalfCeil => Mode::HalfFloor,
            Mode::HalfFloor => Mode::HalfCeil,
            m => m,
        }
    }
    /// Between two neighbours, whether to take the one farther from zero. `half`: how the distance from the
    /// nearer to zero compares with half of the way. `even`: the nearer to zero is even.
    pub fn away(self, neg: bool, half: Ordering, even: bool) -> bool {
        match self {
            Mode::Ceil => !neg,
            Mode::Floor => neg,
            Mode::Expand => true,
            Mode::Trunc => false,
            _ => match half {
                Ordering::Less => false,
                Ordering::Greater => true,
                Ordering::Equal => match self {
                    Mode::HalfCeil => !neg,
                    Mode::HalfFloor => neg,
                    Mode::HalfExpand => true,
                    Mode::HalfTrunc => false,
                    _ => !even,
                },
            },
        }
    }
}
/// `x` to a multiple of `step`.
pub fn round(x: i128, step: i128, mode: Mode) -> i128 {
    let (q, r) = (x / step, (x % step).abs());
    if r == 0 {
        return x;
    }
    let up = mode.away(x < 0, (r * 2).cmp(&step), q % 2 == 0);
    (q + if up { x.signum() } else { 0 }) * step
}
/// The same for a moment: before 1970 it rounds in the same direction as after.
pub fn round_moment(x: i128, step: i128, mode: Mode) -> i128 {
    let (q, r) = (x.div_euclid(step), x.rem_euclid(step));
    if r == 0 {
        return x;
    }
    let up = mode.away(false, (r * 2).cmp(&step), q % 2 == 0);
    (q + up as i128) * step
}
/// The nearest number to `n / d`.
pub fn ratio(n: i128, d: i128) -> f64 {
    let neg = (n < 0) != (d < 0);
    let (n, d) = (n.unsigned_abs(), d.unsigned_abs());
    let (mut q, mut r, mut e) = (n / d, n % d, 0);
    while r != 0 && q < 1 << 64 && e < 200 {
        r *= 2;
        q = q * 2 + (r >= d) as u128;
        if r >= d {
            r -= d;
        }
        e += 1;
    }
    let f = (q | (r != 0) as u128) as f64 * 2f64.powi(-e);
    if neg { -f } else { f }
}

// --- Dates.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Date {
    pub y: i64,
    pub m: i64,
    pub d: i64,
}
pub fn leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
pub fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 => 28 + leap(y) as i64,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
fn balance_month(y: i64, m: i64) -> (i64, i64) {
    (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1)
}
impl Date {
    pub fn new(y: i64, m: i64, d: i64) -> Date {
        Date { y, m, d }
    }
    pub fn from_days(n: i64) -> Date {
        let (y, m, d) = civil_from_days(n);
        Date { y, m, d }
    }
    /// From 1970.
    pub fn days(self) -> i64 {
        days_from_civil(self.y, self.m, self.d)
    }
    pub fn is_valid(self) -> bool {
        (1..=12).contains(&self.m) && (1..=month_days(self.y, self.m)).contains(&self.d)
    }
    /// With a month and a day that exist: the nearest ones, or none.
    pub fn regulate(y: i64, m: i64, d: i64, reject: bool) -> R<Date> {
        let x = Date { y, m, d };
        if x.is_valid() {
            return Ok(x);
        }
        if reject {
            return Err("The date does not exist");
        }
        let m = m.clamp(1, 12);
        Ok(Date {
            y,
            m,
            d: d.clamp(1, month_days(y, m)),
        })
    }
    pub fn in_limits(self) -> bool {
        self.y.abs() < 300_000 && (-100_000_001..=100_000_000).contains(&self.days())
    }
    pub fn check(self) -> R<Date> {
        if self.in_limits() { Ok(self) } else { Err(OUT) }
    }
    pub fn month_in_limits(self) -> bool {
        (-271821..=275760).contains(&self.y)
            && !(self.y == -271821 && self.m < 4)
            && !(self.y == 275760 && self.m > 9)
    }
    pub fn plus_days(self, n: i64) -> Date {
        Date::from_days(self.days() + n)
    }
    /// From 1, Monday, to 7.
    pub fn weekday(self) -> i64 {
        (self.days() + 3).rem_euclid(7) + 1
    }
    pub fn day_of_year(self) -> i64 {
        self.days() - days_from_civil(self.y, 1, 1) + 1
    }
    /// Its week and the year that this one belongs to.
    pub fn week(self) -> (i64, i64) {
        let thursday = Date::from_days(self.days() - self.weekday() + 4);
        ((thursday.day_of_year() - 1) / 7 + 1, thursday.y)
    }
    pub fn add(self, x: &DateDur, reject: bool) -> R<Date> {
        if [x.y, x.m, x.w, x.d].iter().any(|v| v.abs() > 1 << 40) {
            return Err(OUT);
        }
        let (y, m) = balance_month(self.y + x.y, self.m + x.m);
        let base = Date::regulate(y, m, self.d, reject)?;
        if y.abs() > 1_000_000 {
            return Err(OUT);
        }
        let n = base.days() + x.w * 7 + x.d;
        if n.abs() > 100_000_001 {
            return Err(OUT);
        }
        Date::from_days(n).check()
    }
    pub fn until(self, to: Date, largest: Unit) -> DateDur {
        let sign = to.cmp(&self) as i64;
        let mut r = DateDur::default();
        let mut from = self;
        if largest <= Unit::Month && sign != 0 {
            let mut n = (to.y - self.y) * 12 + to.m - self.m;
            let (y, m) = balance_month(self.y, self.m + n);
            // With the day as it is, even if that month does not have it.
            if (Date { y, m, d: self.d }.cmp(&to)) as i64 == sign {
                n -= sign;
            }
            if largest == Unit::Year {
                (r.y, r.m) = (n / 12, n % 12);
            } else {
                r.m = n;
            }
            let (y, m) = balance_month(self.y, self.m + n);
            from = Date {
                y,
                m,
                d: self.d.min(month_days(y, m)),
            };
        }
        r.d = to.days() - from.days();
        if largest == Unit::Week {
            (r.w, r.d) = (r.d / 7, r.d % 7);
        }
        r
    }
}

/// A date and the nanosecond of its day.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Local {
    pub date: Date,
    pub time: i128,
}
impl Local {
    pub fn new(date: Date, time: i128) -> Local {
        Local { date, time }
    }
    /// The moment, if it were in UTC.
    pub fn utc(self) -> i128 {
        self.date.days() as i128 * DAY + self.time
    }
    pub fn from_utc(ns: i128) -> Local {
        Local {
            date: Date::from_days(ns.div_euclid(DAY) as i64),
            time: ns.rem_euclid(DAY),
        }
    }
    pub fn in_limits(self) -> bool {
        self.date.y.abs() < 300_000 && self.utc().abs() < LIMIT + DAY
    }
    pub fn check(self) -> R<Local> {
        if self.in_limits() { Ok(self) } else { Err(OUT) }
    }
}
pub fn check_moment(ns: i128) -> R<i128> {
    if ns.abs() <= LIMIT { Ok(ns) } else { Err(OUT) }
}
/// Hour, minute, second, and the three groups of the fraction.
pub fn clock(t: i128) -> [i64; 6] {
    let t = t as i64;
    [
        t / 3_600_000_000_000,
        t / 60_000_000_000 % 60,
        t / 1_000_000_000 % 60,
        t / 1_000_000 % 1000,
        t / 1000 % 1000,
        t % 1000,
    ]
}
/// The nanosecond of the day, for values that may be out of place.
pub fn time_of(v: [f64; 6], reject: bool) -> R<i128> {
    let max = [23.0, 59.0, 59.0, 999.0, 999.0, 999.0];
    let mut t = 0;
    for (i, (&x, &m)) in v.iter().zip(&max).enumerate() {
        if reject && !(0.0..=m).contains(&x) {
            return Err("The time does not exist");
        }
        t += x.clamp(0.0, m) as i128 * UNITS[i + 4].0.length();
    }
    Ok(t)
}

// --- Durations.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct DateDur {
    pub y: i64,
    pub m: i64,
    pub w: i64,
    pub d: i64,
}
impl DateDur {
    pub fn sign(&self) -> i64 {
        let v = [self.y, self.m, self.w, self.d];
        v.iter().find(|&&x| x != 0).map_or(0, |x| x.signum())
    }
}
/// The part of the calendar, and the nanoseconds of the rest.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Span {
    pub date: DateDur,
    pub time: i128,
}
/// As the user sees it: from years to nanoseconds.
pub type Dur = [f64; 10];

/// Whole numbers of the same sign, not too big.
pub fn valid(d: &Dur) -> bool {
    let sign = dur_sign(d);
    if d.iter()
        .any(|&v| !v.is_finite() || v * sign < 0.0 || v.abs() > 1e26)
        || d[..3].iter().any(|v| v.abs() >= 4_294_967_296.0)
    {
        return false;
    }
    let total = d[3] as i128 * DAY + time_total(d);
    total.abs() < MAX_TIME
}
/// The longest duration is shorter than this.
pub const MAX_TIME: i128 = (1 << 53) * 1_000_000_000;
pub fn check_dur(d: Dur) -> R<Dur> {
    // Without negative zeros.
    let d = d.map(|v| v + 0.0);
    if valid(&d) {
        Ok(d)
    } else {
        Err("The duration is out of range or mixes signs")
    }
}
pub fn dur_sign(d: &Dur) -> f64 {
    d.iter().find(|&&v| v != 0.0).map_or(0.0, |v| v.signum())
}
fn time_total(d: &Dur) -> i128 {
    (4..10).map(|i| d[i] as i128 * UNITS[i].0.length()).sum()
}
pub fn largest_of(d: &Dur) -> Unit {
    let i = d.iter().position(|&v| v != 0.0).unwrap_or(9);
    UNITS[i].0
}
impl Span {
    pub fn of(d: &Dur) -> Span {
        Span {
            date: DateDur {
                y: d[0] as i64,
                m: d[1] as i64,
                w: d[2] as i64,
                d: d[3] as i64,
            },
            time: time_total(d),
        }
    }
    /// With its days as time, of 24 hours each.
    pub fn flat(d: &Dur) -> Span {
        let mut s = Span::of(d);
        s.time += s.date.d as i128 * DAY;
        s.date.d = 0;
        s
    }
    pub fn sign(&self) -> i64 {
        match self.date.sign() {
            0 => self.time.signum() as i64,
            s => s,
        }
    }
    pub fn to_dur(self, largest: Unit) -> R<Dur> {
        let mut d = [
            self.date.y as f64,
            self.date.m as f64,
            self.date.w as f64,
            self.date.d as f64,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let mut left = self.time;
        for (i, &(u, ..)) in UNITS.iter().enumerate().skip(3) {
            if u < largest {
                continue;
            }
            if u == Unit::Day {
                d[3] = (self.date.d as i128 + left / DAY) as f64;
            } else {
                d[i] = (left / u.length()) as f64;
            }
            left %= u.length();
        }
        check_dur(d)
    }
}

// --- Differences and sums.
pub fn difference(a: Local, b: Local, largest: Unit) -> Span {
    let mut time = b.time - a.time;
    let mut to = b.date;
    if time.signum() != 0 && time.signum() as i64 == a.date.cmp(&b.date) as i64 {
        to = to.plus_days(time.signum() as i64);
        time -= time.signum() * DAY;
    }
    let mut date = a.date.until(to, largest.min(Unit::Day));
    if largest > Unit::Day {
        time += date.d as i128 * DAY;
        date.d = 0;
    }
    Span { date, time }
}
pub fn difference_zoned(a: i128, b: i128, zone: &Zone, largest: Unit) -> R<Span> {
    if a == b {
        return Ok(Span::default());
    }
    let (from, to) = (zone.local(a), zone.local(b));
    if from.date == to.date {
        return Ok(Span {
            time: b - a,
            ..Default::default()
        });
    }
    let sign = (b - a).signum();
    let mut n = ((to.time - from.time).signum() == -sign) as i64;
    let max = if sign > 0 { 2 } else { 1 };
    loop {
        let day = to.date.plus_days(-n * sign as i64);
        let time = b - zone.moment(Local::new(day, from.time), Clash::Compatible)?;
        if time.signum() != -sign || n >= max {
            let date = from.date.until(day, largest.min(Unit::Day));
            return Ok(Span { date, time });
        }
        n += 1;
    }
}
/// What to do with a time that clocks show twice or never.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clash {
    Compatible,
    Earlier,
    Later,
    Reject,
}
pub fn add_zoned(ns: i128, zone: &Zone, x: &Span, reject: bool) -> R<i128> {
    if x.date.sign() == 0 {
        return check_moment(ns + x.time);
    }
    let l = zone.local(ns);
    let date = l.date.add(&x.date, reject)?;
    let there = zone.moment(Local::new(date, l.time).check()?, Clash::Compatible)?;
    check_moment(there + x.time)
}

/// To which unit, in steps of how many, and how.
#[derive(Clone, Copy, Debug)]
pub struct Rounding {
    pub largest: Unit,
    pub smallest: Unit,
    pub step: i128,
    pub mode: Mode,
}
impl Rounding {
    pub fn is_nothing(&self) -> bool {
        self.smallest == Unit::Nano && self.step == 1
    }
    pub fn time_step(&self) -> i128 {
        self.smallest.length() * self.step
    }
}
/// Where a duration starts, for the units that have no fixed length.
pub struct Origin<'a> {
    pub ns: i128,
    pub local: Local,
    pub zone: Option<&'a Zone>,
}
impl Origin<'_> {
    fn after(&self, d: &DateDur) -> R<i128> {
        let l = Local::new(self.local.date.add(d, false)?, self.local.time);
        match self.zone {
            None => Ok(l.utc()),
            Some(z) => z.moment(l.check()?, Clash::Compatible),
        }
    }
}
struct Nudged {
    span: Span,
    /// The moment where it ends.
    ns: i128,
    expanded: bool,
}
/// The two neighbours of a duration that are a multiple of a unit of the calendar.
struct Window {
    r1: i128,
    start: DateDur,
    end: DateDur,
    from: i128,
    to: i128,
}
fn window(sign: i64, x: &Span, at: &Origin, r: &Rounding, shift: bool) -> R<Window> {
    let step = r.step as i64;
    let trunc = |v: i64| v / step * step;
    let d = x.date;
    let whole = match r.smallest {
        Unit::Year => d.y,
        Unit::Month => d.m,
        Unit::Week => {
            let base = DateDur { w: 0, d: 0, ..d };
            let from = at.local.date.add(&base, false)?;
            let to = Date::from_days(from.days() + d.d);
            d.w + from.until(to, Unit::Week).w
        }
        _ => d.d,
    };
    let r1 = trunc(whole) + if shift { step * sign } else { 0 };
    let r2 = r1 + step * sign;
    let with = |v: i64| match r.smallest {
        Unit::Year => DateDur {
            y: v,
            ..Default::default()
        },
        Unit::Month => DateDur {
            m: v,
            w: 0,
            d: 0,
            ..d
        },
        Unit::Week => DateDur { w: v, d: 0, ..d },
        _ => DateDur { d: v, ..d },
    };
    let (start, end) = (with(r1), with(r2));
    let from = if start.sign() == 0 {
        at.ns
    } else {
        at.after(&start)?
    };
    Ok(Window {
        r1: r1 as i128,
        from,
        to: at.after(&end)?,
        start,
        end,
    })
}
/// To a unit of the calendar. Also the total, with its decimals.
fn nudge_calendar(sign: i64, x: &Span, to: i128, at: &Origin, r: &Rounding) -> R<(Nudged, f64)> {
    let inside = |w: &Window| {
        if sign > 0 {
            w.from <= to && to <= w.to
        } else {
            w.to <= to && to <= w.from
        }
    };
    let mut w = window(sign, x, at, r, false)?;
    let mut expanded = false;
    if !inside(&w) {
        w = window(sign, x, at, r, true)?;
        expanded = true;
    }
    let (done, all) = ((to - w.from).abs(), (w.to - w.from).abs());
    if all == 0 || !inside(&w) {
        return Err(OUT);
    }
    let total = ratio(w.r1 * all + done * r.step * sign as i128, all);
    let up = done == all
        || done != 0
            && r.mode
                .away(sign < 0, (done * 2).cmp(&all), w.r1 / r.step % 2 == 0);
    let (date, ns) = if up { (w.end, w.to) } else { (w.start, w.from) };
    Ok((
        Nudged {
            span: Span { date, time: 0 },
            ns,
            expanded: expanded || up,
        },
        total,
    ))
}
fn nudge_zoned(sign: i64, x: &Span, at: &Origin, zone: &Zone, r: &Rounding) -> R<Nudged> {
    let start = at.local.date.add(&x.date, false)?;
    let end = start.plus_days(sign);
    let moment = |d| zone.moment(Local::new(d, at.local.time).check()?, Clash::Compatible);
    let (from, to) = (moment(start)?, moment(end)?);
    let mut time = round(x.time, r.time_step(), r.mode);
    let beyond = time - (to - from);
    let expanded = beyond.signum() as i64 != -sign;
    let mut date = x.date;
    let ns = if expanded {
        time = round(beyond, r.time_step(), r.mode);
        date.d += sign;
        to + time
    } else {
        from + time
    };
    Ok(Nudged {
        span: Span { date, time },
        ns,
        expanded,
    })
}
fn nudge_time(x: &Span, to: i128, r: &Rounding) -> Nudged {
    let time = x.time + x.date.d as i128 * DAY;
    let rounded = round(time, r.time_step(), r.mode);
    let delta = (rounded / DAY - time / DAY).signum();
    let mut span = Span {
        date: DateDur { d: 0, ..x.date },
        time: rounded,
    };
    if r.largest.is_date() {
        span.date.d = (rounded / DAY) as i64;
        span.time = rounded % DAY;
    }
    Nudged {
        span,
        ns: to + rounded - time,
        expanded: delta != 0 && delta == time.signum(),
    }
}
/// Rounds what there is from `at` to the moment `to`.
fn round_span(x: Span, to: i128, at: &Origin, r: &Rounding) -> R<Span> {
    let sign = if x.sign() < 0 { -1 } else { 1 };
    let n = if r.smallest.is_calendar() || at.zone.is_some() && r.smallest == Unit::Day {
        nudge_calendar(sign, &x, to, at, r)?.0
    } else if let Some(z) = at.zone {
        nudge_zoned(sign, &x, at, z, r)?
    } else {
        nudge_time(&x, to, r)
    };
    let mut span = n.span;
    if !n.expanded || r.smallest == Unit::Week {
        return Ok(span);
    }
    // One more day may complete a month, and one more month, a year.
    for &(u, ..) in UNITS.iter().rev() {
        if u >= r.smallest.min(Unit::Day) || u < r.largest {
            continue;
        }
        if u == Unit::Week && r.largest != Unit::Week {
            continue;
        }
        let d = span.date;
        let end = match u {
            Unit::Year => DateDur {
                y: d.y + sign,
                ..Default::default()
            },
            Unit::Month => DateDur {
                m: d.m + sign,
                w: 0,
                d: 0,
                ..d
            },
            _ => DateDur {
                w: d.w + sign,
                d: 0,
                ..d
            },
        };
        if (n.ns - at.after(&end)?).signum() as i64 == -sign {
            break;
        }
        span = Span { date: end, time: 0 };
    }
    Ok(span)
}
pub fn difference_rounded(a: Local, b: Local, r: &Rounding) -> R<Span> {
    if a == b {
        return Ok(Span::default());
    }
    let x = difference(a, b, r.largest);
    if r.is_nothing() {
        return Ok(x);
    }
    let at = Origin {
        ns: a.utc(),
        local: a,
        zone: None,
    };
    round_span(x, b.utc(), &at, r)
}
pub fn difference_zoned_rounded(a: i128, b: i128, zone: &Zone, r: &Rounding) -> R<Span> {
    if !r.largest.is_date() {
        return Ok(Span {
            time: round(b - a, r.time_step(), r.mode),
            ..Default::default()
        });
    }
    let x = difference_zoned(a, b, zone, r.largest)?;
    if r.is_nothing() {
        return Ok(x);
    }
    let at = Origin {
        ns: a,
        local: zone.local(a),
        zone: Some(zone),
    };
    round_span(x, b, &at, r)
}
/// How many `unit`s there are from `at` to `to`, with decimals.
pub fn total(x: Span, to: i128, at: &Origin, unit: Unit) -> R<f64> {
    if unit.is_calendar() || at.zone.is_some() && unit == Unit::Day {
        let r = Rounding {
            largest: unit,
            smallest: unit,
            step: 1,
            mode: Mode::Trunc,
        };
        let sign = if x.sign() < 0 { -1 } else { 1 };
        return Ok(nudge_calendar(sign, &x, to, at, &r)?.1);
    }
    Ok(ratio(x.time + x.date.d as i128 * DAY, unit.length()))
}
