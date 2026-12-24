//! `Intl.DateTimeFormat` over the Gregorian calendar and the zones of the system.
use super::*;
use crate::builtins::date::{TimeZone, clip, now, parts as split};
use crate::builtins::temporal::{Cal, Temporal as T, Zone};
use std::rc::Rc;
use std::sync::OnceLock;

type Style = Option<&'static str>;
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Fields {
    weekday: Style,
    era: Style,
    year: Style,
    month: Style,
    day: Style,
    period: Style,
    hour: Style,
    minute: Style,
    second: Style,
    fraction: u32,
    zone: Style,
}
#[derive(Clone)]
pub(crate) struct Format {
    loc: Loc,
    zone: Rc<TimeZone>,
    /// `h11`, `h12`, `h23` or `h24`.
    cycle: &'static str,
    fields: Fields,
    date_style: Style,
    time_style: Style,
    /// Nobody asked for any field: they are the usual ones.
    usual: bool,
    /// The ISO one or the Gregorian one, which only differ in their name.
    cal: Cal,
    /// The date is a long one, although its style is not here.
    long: bool,
}

const MONTHS_EN: [&str; 12] = [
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
const MONTHS_ES: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const DAYS_EN: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const DAYS_ES: [&str; 7] = [
    "domingo",
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
];
/// The zones of the United States: abbreviation of winter and summer, and name.
const AMERICAN: [(&str, &str, &str); 6] = [
    ("EST", "EDT", "Eastern"),
    ("CST", "CDT", "Central"),
    ("MST", "MDT", "Mountain"),
    ("PST", "PDT", "Pacific"),
    ("AKST", "AKDT", "Alaska"),
    ("HST", "HDT", "Hawaii-Aleutian"),
];

/// A name of the database.
struct Name {
    name: String,
    /// It is a zone and not another name of one.
    is_zone: bool,
    /// The zone that it is another name of.
    of: Option<String>,
}
fn names() -> &'static [Name] {
    static NAMES: OnceLock<Vec<Name>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let text = std::fs::read_to_string("/usr/share/zoneinfo/tzdata.zi").unwrap_or_default();
        // Places with a name of their own, although they share clocks with others.
        let places = std::fs::read_to_string("/usr/share/zoneinfo/zone.tab").unwrap_or_default();
        let places: Vec<&str> = places
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split('\t').nth(2))
            .collect();
        let mut v = vec![Name {
            name: "UTC".into(),
            is_zone: true,
            of: None,
        }];
        for l in text.lines() {
            let mut w = l.split(' ');
            match w.next() {
                Some("Z") => v.extend(w.next().map(|n| Name {
                    name: n.into(),
                    is_zone: !n.starts_with("Etc/"),
                    of: None,
                })),
                Some("L") => {
                    if let (Some(of), Some(n)) = (w.next(), w.next()) {
                        v.push(Name {
                            name: n.into(),
                            is_zone: false,
                            of: (!places.contains(&n)).then(|| of.into()),
                        });
                    }
                }
                _ => {}
            }
        }
        v.retain(|n| n.name != "Factory");
        v
    })
}
pub(super) fn zones() -> Vec<String> {
    let mut v: Vec<String> = names()
        .iter()
        .filter(|n| n.is_zone)
        .map(|n| n.name.clone())
        .collect();
    v.dedup();
    v
}
/// The name of the zone that this one is another name of.
pub(crate) fn primary(name: &str) -> &str {
    if matches!(name, "Etc/UTC" | "Etc/GMT" | "GMT") {
        return "UTC";
    }
    match names().iter().find(|n| n.name == name) {
        Some(Name { of: Some(of), .. }) => primary(of),
        _ => name,
    }
}
impl Cx {
    /// A zone of the database, read once.
    pub(crate) fn zone_of_database(&mut self, name: &str) -> Option<Rc<TimeZone>> {
        if let Some(z) = self.zones.get(name) {
            return Some(z.clone());
        }
        let z = Rc::new(known(name)?);
        self.zones.insert(name.into(), z.clone());
        Some(z)
    }
}
/// A name of the database, or a difference such as `+05:30`.
fn zone(name: &str) -> Option<TimeZone> {
    if let Some(rest) = name.strip_prefix(['+', '-']) {
        let d: String = rest.chars().filter(char::is_ascii_digit).collect();
        let fine = matches!(
            (rest.len(), d.len(), rest.find(':')),
            (2, 2, None) | (4, 4, None) | (5, 4, Some(2))
        );
        let h: i32 = d.get(..2)?.parse().ok()?;
        let m: i32 = d
            .get(2..)
            .filter(|m| !m.is_empty())
            .map_or(Some(0), |m| m.parse().ok())?;
        if !fine || h > 23 || m > 59 {
            return None;
        }
        let neg = name.starts_with('-') && h * 60 + m > 0;
        let s = (h * 60 + m) * if neg { -60 } else { 60 };
        return Some(TimeZone::fixed(
            format!("{}{h:02}:{m:02}", if neg { '-' } else { '+' }),
            s,
        ));
    }
    known(name)
}
/// The zone with that name, whose letters may be small or capital.
fn known(name: &str) -> Option<TimeZone> {
    let known = names().iter().find(|n| n.name.eq_ignore_ascii_case(name));
    let name = known.map_or(name, |n| &n.name);
    let mut zone = TimeZone::named(name)?;
    zone.name = name.into();
    Some(zone)
}

impl Fields {
    fn has_date(&self) -> bool {
        self.weekday.is_some() || self.year.is_some() || self.month.is_some() || self.day.is_some()
    }
    fn has_time(&self) -> bool {
        self.period.is_some()
            || self.hour.is_some()
            || self.minute.is_some()
            || self.second.is_some()
            || self.fraction > 0
    }
    fn of_styles(date: Style, time: Style, loc: &Loc) -> Fields {
        let mut f = Fields::default();
        if let Some(s) = date {
            let short_year = loc.lang == Lang::Es
                || matches!(loc.region.as_str(), "" | "US" | "AU" | "IN" | "NZ");
            f.weekday = (s == "full").then_some("long");
            f.year = Some(if s == "short" && short_year {
                "2-digit"
            } else {
                "numeric"
            });
            f.month = Some(match s {
                "full" | "long" => "long",
                "medium" => "short",
                _ => "numeric",
            });
            f.day = Some("numeric");
        }
        if let Some(s) = time {
            f.hour = Some("numeric");
            f.minute = Some("2-digit");
            f.second = (s != "short").then_some("2-digit");
            f.zone = match s {
                "full" => Some("long"),
                "long" => Some("short"),
                _ => None,
            };
        }
        f
    }
}
fn number(n: i64, style: Style, pad: bool) -> String {
    if pad || style == Some("2-digit") {
        format!("{:02}", n % 100)
    } else {
        n.to_string()
    }
}
impl Format {
    fn all_fields(&self) -> Fields {
        if self.date_style.is_none() && self.time_style.is_none() {
            return self.fields.clone();
        }
        Fields::of_styles(self.date_style, self.time_style, &self.loc)
    }
    fn es(&self) -> bool {
        self.loc.lang == Lang::Es
    }
    fn month(&self, m: usize, style: Style) -> String {
        let long = (if self.es() { MONTHS_ES } else { MONTHS_EN })[m];
        match style {
            Some("long") => long.into(),
            Some("narrow") => long[..1].to_ascii_uppercase(),
            _ if m == 8
                && (self.es() && self.loc.region != "MX"
                    || matches!(self.loc.region.as_str(), "GB" | "IE" | "AU")) =>
            {
                long[..4].into()
            }
            _ => long[..3].into(),
        }
    }
    fn weekday(&self, d: usize, style: Style) -> String {
        let long = (if self.es() { DAYS_ES } else { DAYS_EN })[d];
        match style {
            Some("long") => long.into(),
            Some("narrow") if self.es() && d == 3 && !self.loc.latin() => "X".into(),
            Some("narrow") => long[..1].to_ascii_uppercase(),
            _ => long.chars().take(3).collect(),
        }
    }
    fn era(&self, y: i64, style: Style) -> String {
        let t = match (self.es(), style, y > 0) {
            (false, Some("long"), true) => "Anno Domini",
            (false, Some("long"), false) => "Before Christ",
            (false, Some("narrow"), true) => "A",
            (false, Some("narrow"), false) => "B",
            (false, _, true) => "AD",
            (false, _, false) => "BC",
            (true, Some("long"), true) => "después de Cristo",
            (true, Some("long"), false) => "antes de Cristo",
            (true, _, true) => "d.\u{a0}C.",
            (true, _, false) => "a.\u{a0}C.",
        };
        t.into()
    }
    fn date_parts(&self, f: &Fields, v: &[f64; 7], weekday: usize) -> Parts {
        let es = self.es();
        let region = self.loc.region.as_str();
        let mut out: Parts = vec![];
        let y = v[0] as i64;
        let shown_year = if f.era.is_some() && y <= 0 { 1 - y } else { y };
        let year = f.year.map(|s| {
            let n = if s == "2-digit" {
                format!("{:02}", shown_year.rem_euclid(100))
            } else {
                shown_year.to_string()
            };
            ("year", n)
        });
        let name = f
            .weekday
            .map(|s| ("weekday", self.weekday(weekday, Some(s))));
        let worded = matches!(f.month, Some("long" | "short" | "narrow"));
        let order = match (self.loc.lang, region) {
            (Lang::En, "" | "US") => "mdy",
            (Lang::En, "CA" | "ZA") if !worded => "ymd",
            (Lang::En, "CA") => "mdy",
            _ => "dmy",
        };
        let british = !es && order == "dmy";
        // Where all the fields are there, some countries write two digits always.
        let pad = !worded
            && f.month.is_some()
            && f.day.is_some()
            && (order == "ymd" || british && matches!(region, "GB" | "AU" | "NZ"));
        let day = f.day.map(|s| {
            (
                "day",
                number(
                    v[2] as i64,
                    Some(s),
                    pad && !(region == "NZ" && f.day == Some("numeric")),
                ),
            )
        });
        let month = f.month.map(|s| {
            let m = v[1] as usize;
            (
                "month",
                if worded {
                    self.month(m, Some(s))
                } else {
                    number(m as i64 + 1, Some(s), pad)
                },
            )
        });
        let (sep, before_year) = match () {
            _ if !worded => match order {
                "ymd" if region == "CA" => ("-", "-"),
                _ => ("/", "/"),
            },
            _ if es && f.month == Some("long") => (" de ", " de "),
            _ if order == "mdy" && f.day.is_some() => (" ", ", "),
            _ => (" ", " "),
        };
        if let Some(n) = name {
            let more = day.is_some() || month.is_some() || year.is_some();
            out.push(n);
            if more {
                let bare = month.is_none() && year.is_none()
                    || british && f.weekday == Some("long") && worded;
                out.push(("literal", if bare { " " } else { ", " }.into()));
            }
        }
        let list = match order {
            "mdy" => [month, day, year],
            "ymd" => [year, month, day],
            _ => [day, month, year],
        };
        let mut first = true;
        for p in list.into_iter().flatten() {
            if !first {
                out.push((
                    "literal",
                    if p.0 == "year" { before_year } else { sep }.into(),
                ));
            }
            first = false;
            out.push(p);
        }
        if f.era.is_some() {
            if !out.is_empty() {
                out.push(("literal", " ".into()));
            }
            out.push(("era", self.era(y, f.era)));
        }
        out
    }
    fn day_period(&self, h: i64, style: Style) -> String {
        let t = if self.es() {
            match h {
                0..=5 => "de la madrugada",
                6..=11 => "de la mañana",
                12 => "del mediodía",
                13..=19 => "de la tarde",
                _ => "de la noche",
            }
        } else {
            match h {
                6..=11 => "in the morning",
                12 if style == Some("narrow") => "n",
                12 => "noon",
                13..=17 => "in the afternoon",
                18..=20 => "in the evening",
                _ => "at night",
            }
        };
        t.into()
    }
    fn time_parts(&self, f: &Fields, v: &[f64; 7]) -> Parts {
        let mut out: Parts = vec![];
        let h = v[3] as i64;
        let twelve = matches!(self.cycle, "h11" | "h12");
        if let Some(s) = f.hour {
            let n = match self.cycle {
                "h11" => h % 12,
                "h12" => (h + 11) % 12 + 1,
                "h24" => (h + 23) % 24 + 1,
                _ => h,
            };
            out.push(("hour", number(n, Some(s), !twelve && !self.es())));
        }
        let join = |out: &mut Parts, sep: &str, p: (&'static str, String)| {
            if !out.is_empty() {
                out.push(("literal", sep.into()));
            }
            out.push(p);
        };
        if let Some(s) = f.minute {
            join(
                &mut out,
                ":",
                (
                    "minute",
                    number(v[4] as i64, Some(s), f.hour.is_some() || f.second.is_some()),
                ),
            );
        }
        if let Some(s) = f.second {
            join(
                &mut out,
                ":",
                ("second", number(v[5] as i64, Some(s), f.minute.is_some())),
            );
        }
        if f.fraction > 0 {
            let ms = format!("{:03}", v[6] as i64);
            let sep = if self.es() { "," } else { "." };
            join(
                &mut out,
                sep,
                ("fractionalSecond", ms[..f.fraction as usize].into()),
            );
        }
        if f.period.is_some() && (twelve || f.hour.is_none()) {
            join(&mut out, " ", ("dayPeriod", self.day_period(h, f.period)));
        } else if f.hour.is_some() && twelve {
            let (sep, t) = match (self.es(), h < 12) {
                (true, true) => ("\u{a0}", "a.\u{a0}m."),
                (true, false) => ("\u{a0}", "p.\u{a0}m."),
                (false, am) if matches!(self.loc.region.as_str(), "" | "US") => {
                    ("\u{202f}", if am { "AM" } else { "PM" })
                }
                (false, am) if self.loc.region == "CA" => {
                    ("\u{202f}", if am { "a.m." } else { "p.m." })
                }
                (false, am) => ("\u{202f}", if am { "am" } else { "pm" }),
            };
            join(&mut out, sep, ("dayPeriod", t.into()));
        }
        out
    }
    fn zone_name(&self, style: &str, t: f64) -> String {
        let (offset, short) = self.zone.at((t / 1000.0).floor() as i64);
        let gmt = |long: bool| {
            let m = offset.abs() / 60;
            let sign = if offset < 0 { '-' } else { '+' };
            match (long, m % 60) {
                _ if m == 0 => "GMT".to_string(),
                (true, r) => format!("GMT{sign}{:02}:{r:02}", m / 60),
                (_, 0) => format!("GMT{sign}{}", m / 60),
                (_, r) => format!("GMT{sign}{}:{r:02}", m / 60),
            }
        };
        let long = style.starts_with("long");
        if style.ends_with("Offset") {
            return gmt(long);
        }
        if matches!(
            self.zone.name.as_str(),
            "UTC"
                | "Etc/UTC"
                | "Etc/UCT"
                | "UCT"
                | "Zulu"
                | "Etc/Zulu"
                | "Universal"
                | "Etc/Universal"
        ) {
            return match (long, self.es()) {
                (false, _) => "UTC",
                (_, true) => "tiempo universal coordinado",
                _ => "Coordinated Universal Time",
            }
            .into();
        }
        let here = matches!(self.loc.region.as_str(), "" | "US") && !self.es();
        let american = AMERICAN.iter().find(|z| z.0 == short || z.1 == short);
        let ours = [
            "America/",
            "US/",
            "Pacific/Honolulu",
            "EST",
            "CST",
            "MST",
            "PST",
        ];
        match american {
            Some((winter, _, name))
                if here && ours.iter().any(|p| self.zone.name.starts_with(p)) =>
            {
                match style {
                    "short" => short,
                    "shortGeneric" => winter.replace("ST", "T"),
                    "longGeneric" => format!("{name} Time"),
                    _ => format!(
                        "{name} {} Time",
                        if short == *winter {
                            "Standard"
                        } else {
                            "Daylight"
                        }
                    ),
                }
            }
            _ => gmt(long),
        }
    }
    fn local(&self, t: f64) -> f64 {
        t + self.zone.offset((t / 1000.0).floor() as i64) as f64 * 1000.0
    }
    /// The pieces, and how many of them belong to the date.
    fn pieces(&self, t: f64) -> (Parts, usize) {
        let f = self.all_fields();
        let p = split(self.local(t));
        let mut out = if f.has_date() || f.era.is_some() {
            self.date_parts(&f, &p.v, p.weekday)
        } else {
            vec![]
        };
        let date = out.len();
        let time = self.time_parts(&f, &p.v);
        if date > 0 && !time.is_empty() {
            let at = (self.long || matches!(self.date_style, Some("full" | "long"))) && !self.es();
            out.push(("literal", if at { " at " } else { ", " }.into()));
        }
        let timed = !time.is_empty();
        out.extend(time);
        if let Some(s) = f.zone {
            let name = self.zone_name(s, t);
            let brackets = self.es() && self.time_style == Some("full");
            if !out.is_empty() {
                let sep = if brackets {
                    " ("
                } else if timed {
                    " "
                } else {
                    ", "
                };
                out.push(("literal", sep.into()));
            }
            out.push(("timeZoneName", name));
            if brackets {
                out.push(("literal", ")".into()));
            }
        }
        (out, date)
    }
    fn format(&self, t: f64) -> String {
        joined(&self.pieces(t).0)
    }
    /// Two moments, writing once what both share.
    fn range(&self, x: f64, y: f64) -> Vec<(&'static str, String, &'static str)> {
        let ((a, date), (b, _)) = (self.pieces(x), self.pieces(y));
        let mark = |p: Parts, side: &'static str| p.into_iter().map(move |p| (p.0, p.1, side));
        if a == b {
            return mark(a, "shared").collect();
        }
        let (p, q) = (split(self.local(x)), split(self.local(y)));
        let same_day = p.v[..3] == q.v[..3];
        let worded = matches!(self.all_fields().month, Some("long" | "short" | "narrow"));
        let (mut head, mut tail) = (0, 0);
        if date < a.len() {
            // With hours: the day once, if it is the same.
            if date > 0 && same_day {
                head = date + 1;
            }
            let end = |v: &Parts| v.iter().rposition(|p| p.0 == "dayPeriod");
            if (same_day || date == 0)
                && let (Some(i), Some(j)) = (end(&a), end(&b))
                && a[i..] == b[j..]
            {
                tail = a.len() - i + (i > 0) as usize;
            }
        } else if worded && p.v[0] == q.v[0] {
            let same = a
                .iter()
                .rev()
                .zip(b.iter().rev())
                .take_while(|(a, b)| a == b && a.0 != "day")
                .count();
            tail = same;
            if p.v[1] == q.v[1] && a[0].0 == "month" {
                head = 2;
            }
        }
        let mut a = a;
        let mut b = b;
        let end: Parts = b.split_off(b.len() - tail.min(b.len() - head));
        a.truncate(a.len() - end.len());
        let middle = a.split_off(head.min(a.len()));
        b.drain(..head.min(b.len()));
        let mut out: Vec<_> = mark(a, "shared").collect();
        out.extend(mark(middle, "startRange"));
        let dash = if self.es() {
            "–"
        } else {
            "\u{2009}–\u{2009}"
        };
        let dash = if self.es() && (worded || date < 5) {
            " – "
        } else {
            dash
        };
        out.push(("literal", dash.into(), "shared"));
        out.extend(mark(b, "endRange"));
        out.extend(mark(end, "shared"));
        out
    }
}
impl Cx {
    /// `required` and `defaults`: `date`, `time` or `any` and `all`.
    fn date_format(
        &mut self,
        locales: Value,
        options: Value,
        required: &str,
        defaults: &str,
        own: Option<Rc<TimeZone>>,
    ) -> JsResult<Format> {
        let mut loc = self.resolve_locale(locales)?;
        let o = self.options(options, true)?;
        self.matcher(o)?;
        let calendar = self.typed_option(o, "calendar")?;
        let known = |s: Option<&str>| match s {
            Some("iso8601") => Some(Cal::Iso),
            Some("gregory") => Some(Cal::Gregory),
            _ => None,
        };
        let calendar = calendar.map(|c| c.to_ascii_lowercase());
        let cal = known(calendar.as_deref())
            .or(known(loc.word("ca")))
            .unwrap_or(Cal::Gregory);
        self.typed_option(o, "numberingSystem")?;
        let hour12 = self.option_bool(o, "hour12")?;
        let cycles = ["h11", "h12", "h23", "h24"];
        let cycle = self.choose_or_none(o, "hourCycle", &cycles)?;
        let asked = loc
            .word("hc")
            .and_then(|w| cycles.into_iter().find(|c| *c == w));
        let twelve = match loc.lang {
            Lang::En => !matches!(loc.region.as_str(), "GB" | "IE" | "ZA"),
            Lang::Es => matches!(loc.region.as_str(), "CO" | "DO" | "PA" | "PR" | "US" | "VE"),
        };
        let usual = if twelve { "h12" } else { "h23" };
        let kept = asked.filter(|a| hour12.is_none() && cycle.is_none_or(|c| c == *a));
        loc.keep(&[
            ("ca", cal.id()),
            ("nu", "latn"),
            ("hc", kept.unwrap_or_default()),
        ]);
        let cycle = match hour12 {
            Some(true) => "h12",
            Some(false) => "h23",
            None => cycle.or(asked).unwrap_or(usual),
        };
        let v = self.option_value(o, "timeZone")?;
        let zone = if let Some(z) = own {
            if !v.is_undefined() {
                return Err(self.type_error("The time zone is the one of the date"));
            }
            z
        } else if v.is_undefined() {
            self.zone()
        } else {
            let name = self.to_rust_string(v)?;
            match zone(&name) {
                Some(z) => Rc::new(z),
                None => {
                    return Err(self.range_error(format!("Invalid time zone specified: {name}")));
                }
            }
        };
        let words = ["narrow", "short", "long"];
        let digits = ["2-digit", "numeric"];
        let mut f = Fields {
            weekday: self.choose_or_none(o, "weekday", &words)?,
            era: self.choose_or_none(o, "era", &words)?,
            year: self.choose_or_none(o, "year", &digits)?,
            month: self.choose_or_none(
                o,
                "month",
                &["2-digit", "numeric", "narrow", "short", "long"],
            )?,
            day: self.choose_or_none(o, "day", &digits)?,
            period: self.choose_or_none(o, "dayPeriod", &words)?,
            hour: self.choose_or_none(o, "hour", &digits)?,
            minute: self.choose_or_none(o, "minute", &digits)?,
            second: self.choose_or_none(o, "second", &digits)?,
            fraction: self
                .option_int(o, "fractionalSecondDigits", 1, 3)?
                .unwrap_or(0),
            zone: self.choose_or_none(
                o,
                "timeZoneName",
                &[
                    "short",
                    "long",
                    "shortOffset",
                    "longOffset",
                    "shortGeneric",
                    "longGeneric",
                ],
            )?,
        };
        let usual = !f.has_date() && !f.has_time();
        self.choose(o, "formatMatcher", &["best fit", "basic"])?;
        let styles = ["full", "long", "medium", "short"];
        let date_style = self.choose_or_none(o, "dateStyle", &styles)?;
        let time_style = self.choose_or_none(o, "timeStyle", &styles)?;
        if date_style.is_some() || time_style.is_some() {
            if f != Fields::default() {
                return Err(self.type_error(
                    "Can't set explicit date-time components when dateStyle or timeStyle is used",
                ));
            }
            if required == "date" && time_style.is_some()
                || required == "time" && date_style.is_some()
            {
                return Err(self.type_error("Invalid option : timeStyle or dateStyle"));
            }
        } else {
            let needed = match required {
                "date" => !f.has_date(),
                "time" => !f.has_time(),
                _ => !f.has_date() && !f.has_time(),
            };
            let numeric = Some("numeric");
            if needed && defaults != "time" {
                (f.year, f.month, f.day) = (numeric, numeric, numeric);
            }
            if needed && defaults != "date" {
                (f.hour, f.minute, f.second) = (numeric, numeric, numeric);
            }
        }
        Ok(Format {
            loc,
            zone,
            cycle,
            fields: f,
            date_style,
            time_style,
            usual,
            cal,
            long: false,
        })
    }
}
/// `toLocaleString` and its two sisters.
pub(crate) fn date_locale(cx: &mut Cx, a: &Args, date: bool, time: bool) -> JsResult {
    let t = crate::builtins::date::this(cx, a)?;
    if t.is_nan() {
        return Ok(cx.str_value("Invalid Date"));
    }
    let (required, defaults) = match (date, time) {
        (true, true) => ("any", "all"),
        (true, _) => ("date", "date"),
        _ => ("time", "time"),
    };
    let f = cx.date_format(a.get(0), a.get(1), required, defaults, None)?;
    Ok(cx.str_value(&f.format(t)))
}
/// The same for the objects of `Temporal`.
pub(crate) fn temporal_locale(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(t) = cx.temporal(a.this).cloned() else {
        return Ok(Value::UNDEFINED);
    };
    let (required, defaults) = match t {
        T::Date(..) | T::YearMonth(..) | T::MonthDay(..) => ("date", "date"),
        T::Time(_) => ("time", "time"),
        _ => ("any", "all"),
    };
    let own = match &t {
        T::Zoned(_, Zone::Named(z), _) => Some(z.clone()),
        T::Zoned(_, z @ Zone::Fixed(m), _) => Some(Rc::new(TimeZone::fixed(z.id(), m * 60))),
        _ => None,
    };
    let zoned = own.is_some();
    let mut f = cx.date_format(a.get(0), a.get(1), required, defaults, own)?;
    if let T::Zoned(n, _, c) = t {
        if c != Cal::Iso && c != f.cal {
            return Err(cx.range_error("The calendar is not the one of the format"));
        }
        if zoned && f.usual && f.date_style.is_none() && f.time_style.is_none() {
            f.fields.zone = f.fields.zone.or(Some("short"));
        }
        return Ok(cx.str_value(&f.format(n.div_euclid(1_000_000) as f64)));
    }
    let (f, t) = cx.format_for(&f, &t)?;
    Ok(cx.str_value(&f.format(t)))
}
/// What can be formatted: a moment, or an object of `Temporal`.
enum Thing {
    Time(f64),
    Temporal(T),
}
impl Cx {
    fn thing(&mut self, v: Value) -> JsResult<Thing> {
        match self.temporal(v) {
            Some(T::Zoned(..)) => Err(self.type_error("Use toLocaleString of ZonedDateTime")),
            Some(T::Duration(_)) | None => Ok(Thing::Time(if v.is_undefined() {
                now()
            } else {
                self.to_number(v)?
            })),
            Some(t) => Ok(Thing::Temporal(t.clone())),
        }
    }
    /// The format with only what the thing has, and its time in milliseconds.
    fn format_of(&mut self, f: &Format, v: Value) -> JsResult<(Format, f64)> {
        match self.thing(v)? {
            Thing::Time(t) => Ok((f.clone(), self.time_clip(t)?)),
            Thing::Temporal(t) => self.format_for(f, &t),
        }
    }
    fn time_clip(&mut self, t: f64) -> JsResult<f64> {
        let t = clip(t);
        if t.is_nan() {
            return Err(self.range_error("Invalid time value"));
        }
        Ok(t)
    }
    fn format_for(&mut self, f: &Format, t: &T) -> JsResult<(Format, f64)> {
        let short = matches!(t, T::YearMonth(..) | T::MonthDay(..));
        let cal = t.cal().unwrap_or(f.cal);
        if cal != f.cal && (short || cal != Cal::Iso) {
            return Err(self.range_error("The calendar is not the one of the format"));
        }
        let mut g = f.clone();
        if let T::Instant(n) = t {
            if f.usual && f.date_style.is_none() && f.time_style.is_none() {
                let x = Some("numeric");
                let y = &mut g.fields;
                (y.year, y.month, y.day) = (x, x, x);
                (y.hour, y.minute, y.second) = (x, x, x);
            }
            return Ok((g, n.div_euclid(1_000_000) as f64));
        }
        let styles = f.date_style.is_some() || f.time_style.is_some();
        let (date, time) = (
            !matches!(t, T::Time(_)),
            matches!(t, T::Time(_) | T::DateTime(..)),
        );
        let all = f.all_fields();
        let mut x = Fields::default();
        let numeric = Some("numeric");
        if f.usual && !styles {
            if date {
                (x.year, x.month, x.day) = (numeric, numeric, numeric);
            }
            if time {
                (x.hour, x.minute, x.second) = (numeric, numeric, numeric);
            }
            x.era = all.era.filter(|_| date);
        } else {
            if date {
                (x.weekday, x.era, x.year) = (all.weekday, all.era, all.year);
                (x.month, x.day) = (all.month, all.day);
            }
            if time {
                (x.period, x.hour, x.minute) = (all.period, all.hour, all.minute);
                (x.second, x.fraction) = (all.second, all.fraction);
            }
        }
        match t {
            T::YearMonth(..) => (x.weekday, x.day) = (None, None),
            T::MonthDay(..) => (x.weekday, x.year, x.era) = (None, None, None),
            _ => {}
        }
        if !x.has_date() && !x.has_time() {
            return Err(self.type_error("The format has nothing of what the object says"));
        }
        g.zone = Rc::new(TimeZone::utc());
        g.fields = x;
        g.usual = false;
        g.long = matches!(f.date_style, Some("full" | "long"));
        (g.date_style, g.time_style) = (None, None);
        let ms = t
            .local()
            .map_or(0.0, |l| l.utc().div_euclid(1_000_000) as f64);
        Ok((g, ms))
    }
}
fn this(cx: &mut Cx, a: &Args) -> JsResult<(Object, Format)> {
    let v = cx.intl_unwrap(a.this, Intr::DateTimeFormatProto)?;
    match (v.as_object(), cx.intl_data(v)) {
        (Some(o), Some(What::Date(f))) => Ok((o, (**f).clone())),
        _ => Err(cx.wrong_this(a, "Intl.DateTimeFormat")),
    }
}
fn strict(cx: &mut Cx, a: &Args) -> JsResult<Format> {
    match cx.intl_data(a.this) {
        Some(What::Date(f)) => Ok((**f).clone()),
        _ => Err(cx.wrong_this(a, "Intl.DateTimeFormat")),
    }
}
fn range(cx: &mut Cx, a: &Args) -> JsResult<Vec<(&'static str, String, &'static str)>> {
    let f = strict(cx, a)?;
    if a.get(0).is_undefined() || a.get(1).is_undefined() {
        return Err(cx.type_error("startDate or endDate cannot be undefined"));
    }
    let (x, y) = (cx.thing(a.get(0))?, cx.thing(a.get(1))?);
    match (x, y) {
        (Thing::Time(x), Thing::Time(y)) => {
            let (x, y) = (cx.time_clip(x)?, cx.time_clip(y)?);
            Ok(f.range(x, y))
        }
        (Thing::Temporal(x), Thing::Temporal(y))
            if std::mem::discriminant(&x) == std::mem::discriminant(&y) =>
        {
            if x.cal() != y.cal() {
                return Err(cx.range_error("The calendars are different"));
            }
            let (_, y) = cx.format_for(&f, &y)?;
            let (f, x) = cx.format_for(&f, &x)?;
            Ok(f.range(x, y))
        }
        _ => Err(cx.type_error("Both ends have to be of the same class")),
    }
}
pub(super) fn init(cx: &mut Cx, intl: Object) {
    cx.intl_class(
        intl,
        "DateTimeFormat",
        0,
        |cx, a| {
            let made = cx.create(a, Intr::DateTimeFormatProto, Kind::Ordinary)?;
            let f = cx.date_format(a.get(0), a.get(1), "any", "date", None)?;
            cx.intl_fill(made, What::Date(Box::new(f)));
            cx.intl_legacy(a, made)
        },
        Intr::DateTimeFormatProto,
    );
    let p = cx.intr(Intr::DateTimeFormatProto);
    cx.accessor(
        p,
        "format",
        |cx, a| {
            let (o, _) = this(cx, a)?;
            Ok(cx.intl_bound(o, 1, |cx, a| {
                let o = cx.capture(a, 0);
                let Some(What::Date(f)) = cx.intl_data(o) else {
                    return Ok(Value::UNDEFINED);
                };
                let f = f.clone();
                let (f, t) = cx.format_of(&f, a.get(0))?;
                Ok(cx.str_value(&f.format(t)))
            }))
        },
        None,
    );
    cx.methods(
        p,
        &[
            ("formatToParts", 1, |cx, a| {
                let f = strict(cx, a)?;
                let (f, t) = cx.format_of(&f, a.get(0))?;
                let parts: Vec<_> = f.pieces(t).0.into_iter().map(|p| (p.0, p.1, "")).collect();
                Ok(cx.parts_array(&parts, ""))
            }),
            ("formatRange", 2, |cx, a| {
                let s: String = range(cx, a)?.into_iter().map(|p| p.1).collect();
                Ok(cx.str_value(&s))
            }),
            ("formatRangeToParts", 2, |cx, a| {
                let parts = range(cx, a)?;
                Ok(cx.parts_array(&parts, "source"))
            }),
            ("resolvedOptions", 0, |cx, a| {
                let (_, f) = this(cx, a)?;
                let x = &f.fields;
                let hours = f.all_fields().hour.is_some();
                let two = |s: Style| {
                    s.map(|_| {
                        if x.hour.is_some() || x.minute.is_some() {
                            "2-digit"
                        } else {
                            "numeric"
                        }
                    })
                };
                let list: [(&str, Style); 14] = [
                    ("hourCycle", hours.then_some(f.cycle)),
                    ("weekday", x.weekday),
                    ("era", x.era),
                    ("year", x.year),
                    ("month", x.month),
                    ("day", x.day),
                    ("dayPeriod", x.period),
                    ("hour", x.hour),
                    ("minute", two(x.minute)),
                    ("second", two(x.second)),
                    ("fractionalSecondDigits", None),
                    ("timeZoneName", x.zone),
                    ("dateStyle", f.date_style),
                    ("timeStyle", f.time_style),
                ];
                let mut v = vec![
                    ("locale", cx.str_value(&f.loc.tag)),
                    ("calendar", cx.str_value(f.cal.id())),
                    ("numberingSystem", cx.str_value("latn")),
                    ("timeZone", cx.str_value(&f.zone.name)),
                ];
                for (name, s) in list {
                    match s {
                        Some(s) => v.push((name, cx.str_value(s))),
                        None if name == "fractionalSecondDigits" && x.fraction > 0 => {
                            v.push((name, Value::int(x.fraction as i32)));
                        }
                        None => {}
                    }
                    if name == "hourCycle" && hours {
                        v.push(("hour12", matches!(f.cycle, "h11" | "h12").into()));
                    }
                }
                Ok(cx.intl_object(&v))
            }),
        ],
    );
}
