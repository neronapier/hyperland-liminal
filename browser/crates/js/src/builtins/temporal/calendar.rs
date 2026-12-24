//! The calendars, and the fields that describe a date in them.
use super::iso::*;
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cal {
    Iso,
    Gregory,
    Japanese,
    Buddhist,
    Roc,
}
/// The Japanese eras of which the calendar speaks, and when they began.
const JAPANESE: [(&str, Date); 5] = [
    (
        "reiwa",
        Date {
            y: 2019,
            m: 5,
            d: 1,
        },
    ),
    (
        "heisei",
        Date {
            y: 1989,
            m: 1,
            d: 8,
        },
    ),
    (
        "showa",
        Date {
            y: 1926,
            m: 12,
            d: 25,
        },
    ),
    (
        "taisho",
        Date {
            y: 1912,
            m: 7,
            d: 30,
        },
    ),
    (
        "meiji",
        Date {
            y: 1873,
            m: 1,
            d: 1,
        },
    ),
];
impl Cal {
    pub fn named(s: &str) -> Option<Cal> {
        Some(match s.to_ascii_lowercase().as_str() {
            "iso8601" => Cal::Iso,
            "gregory" => Cal::Gregory,
            "japanese" => Cal::Japanese,
            "buddhist" => Cal::Buddhist,
            "roc" => Cal::Roc,
            _ => return None,
        })
    }
    pub fn id(self) -> &'static str {
        match self {
            Cal::Iso => "iso8601",
            Cal::Gregory => "gregory",
            Cal::Japanese => "japanese",
            Cal::Buddhist => "buddhist",
            Cal::Roc => "roc",
        }
    }
    /// What to add to the ISO year.
    pub fn shift(self) -> i64 {
        match self {
            Cal::Buddhist => 543,
            Cal::Roc => -1911,
            _ => 0,
        }
    }
    pub fn era(self, d: Date) -> Option<(&'static str, i64)> {
        let y = d.y + self.shift();
        Some(match self {
            Cal::Iso => return None,
            Cal::Buddhist => ("be", y),
            Cal::Roc if y > 0 => ("roc", y),
            Cal::Roc => ("broc", 1 - y),
            Cal::Japanese if d >= JAPANESE[4].1 => {
                let e = JAPANESE.iter().find(|e| d >= e.1).unwrap_or(&JAPANESE[4]);
                // Meiji began in 1868, although the calendar was another one until 1873.
                let first = if e.0 == "meiji" { 1868 } else { e.1.y };
                (e.0, d.y - first + 1)
            }
            _ if y > 0 => ("ce", y),
            _ => ("bce", 1 - y),
        })
    }
    /// The year of the calendar for one of an era.
    fn from_era(self, era: &str, n: i64) -> Option<i64> {
        Some(match (self, era) {
            (Cal::Buddhist, "be") | (Cal::Roc, "roc") => n,
            (Cal::Roc, "broc" | "before-roc" | "minguo-qian") => 1 - n,
            (Cal::Gregory | Cal::Japanese, "ce" | "ad") => n,
            (Cal::Gregory | Cal::Japanese, "bce" | "bc") => 1 - n,
            (Cal::Japanese, "meiji") => 1867 + n,
            (Cal::Japanese, _) => JAPANESE.iter().find(|e| e.0 == era)?.1.y + n - 1,
            _ => return None,
        })
    }
}

/// Which fields to read, as bits.
pub const F_YEAR: u16 = 1;
pub const F_MONTH: u16 = 2;
pub const F_DAY: u16 = 4;
pub const F_TIME: u16 = 8;
pub const F_OFFSET: u16 = 16;
pub const F_ZONE: u16 = 32;
pub const F_DATE: u16 = F_YEAR | F_MONTH | F_DAY;

#[derive(Clone, Default, Debug)]
pub struct Fields {
    pub era: Option<String>,
    pub era_year: Option<f64>,
    pub year: Option<f64>,
    pub month: Option<f64>,
    /// The number, and whether it is a leap month.
    pub month_code: Option<(u32, bool)>,
    pub day: Option<f64>,
    pub time: [Option<f64>; 6],
    pub offset: Option<(i128, bool)>,
    pub zone: Option<Zone>,
}
impl Fields {
    pub fn is_empty(&self) -> bool {
        self.era.is_none()
            && self.era_year.is_none()
            && self.year.is_none()
            && self.month.is_none()
            && self.month_code.is_none()
            && self.day.is_none()
            && self.time.iter().all(Option::is_none)
            && self.offset.is_none()
            && self.zone.is_none()
    }
    /// The fields of a date, as its getters give them.
    pub fn of(d: Date, cal: Cal, which: u16) -> Fields {
        let mut f = Fields::default();
        if which & F_YEAR != 0 {
            f.year = Some((d.y + cal.shift()) as f64);
        }
        if which & F_MONTH != 0 {
            f.month_code = Some((d.m as u32, false));
        }
        if which & F_DAY != 0 {
            f.day = Some(d.d as f64);
        }
        f
    }
    /// Those of `self`, with the ones that `x` has instead.
    pub fn merge(mut self, x: Fields, cal: Cal) -> Fields {
        let year = x.year.is_some() || x.era.is_some() || x.era_year.is_some();
        if year {
            (self.year, self.era, self.era_year) = (x.year, x.era, x.era_year);
        } else if cal != Cal::Iso {
            // The era follows the date.
            (self.era, self.era_year) = (None, None);
        }
        if x.month.is_some() || x.month_code.is_some() {
            (self.month, self.month_code) = (x.month, x.month_code);
        }
        self.day = x.day.or(self.day);
        for (a, b) in self.time.iter_mut().zip(x.time) {
            *a = b.or(*a);
        }
        self.offset = x.offset.or(self.offset);
        self.zone = x.zone.or(self.zone);
        self
    }
    pub fn clock(&self) -> [f64; 6] {
        self.time.map(|v| v.unwrap_or(0.0))
    }
}

impl Cx {
    /// Reads the fields of an object, in alphabetical order. `need`: those that cannot be missing; without it,
    /// there has to be at least one.
    pub(super) fn read_fields(
        &mut self,
        o: Object,
        cal: Cal,
        which: u16,
        need: Option<u16>,
    ) -> JsResult<Fields> {
        let mut f = Fields::default();
        let need = need.unwrap_or(0) | if need.is_none() { 1 << 15 } else { 0 };
        let partial = need == 1 << 15;
        let get = |cx: &mut Cx, name: &str| {
            let k = cx.key(name);
            let v = cx.get(o, k)?;
            Ok::<_, Error>((!v.is_undefined()).then_some(v))
        };
        let positive = |cx: &mut Cx, v: Value| {
            let n = cx.int_arg(v)?;
            if n <= 0.0 {
                return Err(cx.range_error("A positive number was expected"));
            }
            Ok(n)
        };
        if which & F_DAY != 0 {
            match get(self, "day")? {
                Some(v) => f.day = Some(positive(self, v)?),
                None if need & F_DAY != 0 => return Err(self.missing("day")),
                None => {}
            }
        }
        if which & F_YEAR != 0 && cal != Cal::Iso {
            if let Some(v) = get(self, "era")? {
                f.era = Some(self.to_rust_string(v)?);
            }
            if let Some(v) = get(self, "eraYear")? {
                f.era_year = Some(self.int_arg(v)?);
            }
        }
        if which & F_TIME != 0 {
            for (i, name) in [
                (0, "hour"),
                (4, "microsecond"),
                (3, "millisecond"),
                (1, "minute"),
            ] {
                if let Some(v) = get(self, name)? {
                    f.time[i] = Some(self.int_arg(v)?);
                }
            }
        }
        if which & F_MONTH != 0 {
            if let Some(v) = get(self, "month")? {
                f.month = Some(positive(self, v)?);
            }
            if let Some(v) = get(self, "monthCode")? {
                let s = self.text_only(v, "monthCode")?;
                let b = s.as_bytes();
                let ok = matches!(b, [b'M', a, c] | [b'M', a, c, b'L'] if a.is_ascii_digit() && c.is_ascii_digit())
                    && s != "M00";
                if !ok {
                    return Err(self.range_error(format!("Invalid month code '{s}'")));
                }
                f.month_code = Some(((b[1] - 48) as u32 * 10 + (b[2] - 48) as u32, b.len() == 4));
            }
        }
        if which & F_TIME != 0
            && let Some(v) = get(self, "nanosecond")?
        {
            f.time[5] = Some(self.int_arg(v)?);
        }
        if which & F_OFFSET != 0
            && let Some(v) = get(self, "offset")?
        {
            let s = self.text_only(v, "offset")?;
            match parse::offset(&s) {
                Some(x) => f.offset = Some(x),
                None => return Err(self.range_error(format!("Invalid offset '{s}'"))),
            }
        }
        if which & F_TIME != 0
            && let Some(v) = get(self, "second")?
        {
            f.time[2] = Some(self.int_arg(v)?);
        }
        if which & F_ZONE != 0 {
            match get(self, "timeZone")? {
                Some(v) => f.zone = Some(self.to_zone(v)?),
                None if need & F_ZONE != 0 => return Err(self.missing("timeZone")),
                None => {}
            }
        }
        if which & F_YEAR != 0
            && let Some(v) = get(self, "year")?
        {
            f.year = Some(self.int_arg(v)?);
        }
        if partial && f.is_empty() {
            return Err(self.type_error("The object has none of the fields of a date or time"));
        }
        Ok(f)
    }
    fn missing(&mut self, name: &str) -> Error {
        self.type_error(format!("Missing field '{name}'"))
    }
    /// A value that has to be a string, or an object that turns into one.
    pub(super) fn text_only(&mut self, v: Value, name: &str) -> JsResult<String> {
        let v = self.to_primitive(v, crate::convert::Hint::String)?;
        if !v.is_string() {
            return Err(self.type_error(format!("'{name}' must be a string")));
        }
        self.to_rust_string(v)
    }
    /// The ISO year that the fields say.
    fn field_year(&mut self, f: &Fields, cal: Cal, need: bool) -> JsResult<Option<i64>> {
        let mut year = f.year;
        if f.era.is_some() != f.era_year.is_some() {
            return Err(self.type_error("'era' and 'eraYear' go together"));
        }
        if let (Some(e), Some(n)) = (&f.era, f.era_year) {
            let y = cal.from_era(e, n.clamp(-1e9, 1e9) as i64);
            let Some(y) = y else {
                return Err(self.range_error(format!("Unknown era '{e}'")));
            };
            if year.is_some_and(|x| x != y as f64) {
                return Err(self.range_error("'year' and 'eraYear' disagree"));
            }
            year = Some(y as f64);
        }
        if year.is_none() && need {
            return Err(self.missing("year"));
        }
        // One too far keeps at least whether it is a leap year.
        let near = |y: f64| match y.abs() > 1e9 {
            true => (y % 400.0) as i64 + 1_000_000_000 * y.signum() as i64,
            false => y as i64,
        };
        Ok(year.map(|y| near(y) - cal.shift()))
    }
    fn field_month(&mut self, f: &Fields) -> JsResult<i64> {
        let Some((n, is_leap)) = f.month_code else {
            return match f.month {
                Some(m) => Ok(m.min(1e9) as i64),
                None => Err(self.missing("month")),
            };
        };
        if is_leap || n > 12 {
            return Err(self.range_error("That month does not exist in this calendar"));
        }
        if f.month.is_some_and(|m| m != n as f64) {
            return Err(self.range_error("'month' and 'monthCode' disagree"));
        }
        Ok(n as i64)
    }
    pub(super) fn date_of_fields(&mut self, f: &Fields, cal: Cal, reject: bool) -> JsResult<Date> {
        // What is missing is noticed before what is wrong.
        let has_year = f.year.is_some() || f.era.is_some() && f.era_year.is_some();
        if f.era.is_some() == f.era_year.is_some() && !has_year {
            return Err(self.missing("year"));
        }
        let Some(d) = f.day else {
            return Err(self.missing("day"));
        };
        if f.month.is_none() && f.month_code.is_none() {
            return Err(self.missing("month"));
        }
        let y = self.field_year(f, cal, true)?.unwrap_or(0);
        let m = self.field_month(f)?;
        let d = Date::regulate(y, m, d.min(1e9) as i64, reject).or_range(self)?;
        d.check().or_range(self)
    }
    pub(super) fn month_of_fields(&mut self, f: &Fields, cal: Cal, reject: bool) -> JsResult<Date> {
        let has_year = f.year.is_some() || f.era.is_some() && f.era_year.is_some();
        if f.era.is_some() == f.era_year.is_some() && !has_year {
            return Err(self.missing("year"));
        }
        if f.month.is_none() && f.month_code.is_none() {
            return Err(self.missing("month"));
        }
        let y = self.field_year(f, cal, true)?.unwrap_or(0);
        let m = self.field_month(f)?;
        let d = Date::regulate(y, m, 1, reject).or_range(self)?;
        if !d.month_in_limits() {
            return Err(self.range_error(OUT));
        }
        Ok(d)
    }
    /// With 1972 as the year, the first one with every day after 1970.
    pub(super) fn day_of_fields(&mut self, f: &Fields, cal: Cal, reject: bool) -> JsResult<Date> {
        let Some(d) = f.day else {
            return Err(self.missing("day"));
        };
        if f.month.is_none() && f.month_code.is_none() {
            return Err(self.missing("month"));
        }
        let y = self.field_year(f, cal, false)?;
        if cal != Cal::Iso && f.month_code.is_none() && y.is_none() {
            return Err(self.missing("monthCode"));
        }
        let m = self.field_month(f)?;
        if cal != Cal::Iso && y.is_some_and(|y| y.abs() > 300_000) {
            return Err(self.range_error(OUT));
        }
        let d = Date::regulate(y.unwrap_or(1972), m, d.min(1e9) as i64, reject).or_range(self)?;
        Ok(Date { y: 1972, ..d })
    }

    // --- What names a calendar or a time zone.
    pub(super) fn to_calendar(&mut self, v: Value) -> JsResult<Cal> {
        if let Some(c) = self.temporal(v).and_then(T::cal) {
            return Ok(c);
        }
        if !v.is_string() {
            return Err(self.type_error("The calendar must be a string"));
        }
        let s = self.to_rust_string(v)?;
        if let Some(c) = Cal::named(&s) {
            return Ok(c);
        }
        match parse::any(&s) {
            Some(p) => self.parsed_calendar(p.calendar),
            None => Err(self.range_error(format!("Unknown calendar '{s}'"))),
        }
    }
    pub(super) fn parsed_calendar(&mut self, s: Option<String>) -> JsResult<Cal> {
        let Some(s) = s else { return Ok(Cal::Iso) };
        Cal::named(&s).ok_or_else(|| self.range_error(format!("Unknown calendar '{s}'")))
    }
    /// The argument of a constructor: only a name.
    pub(super) fn calendar_arg(&mut self, v: Value) -> JsResult<Cal> {
        if v.is_undefined() {
            return Ok(Cal::Iso);
        }
        if !v.is_string() {
            return Err(self.type_error("The calendar must be a string"));
        }
        let s = self.to_rust_string(v)?;
        self.parsed_calendar(Some(s))
    }
    /// The one of an object: its own, its field `calendar` or the ISO one.
    pub(super) fn calendar_of(&mut self, o: Object) -> JsResult<Cal> {
        if let Some(c) = self.temporal(o.into()).and_then(T::cal) {
            return Ok(c);
        }
        let k = self.key("calendar");
        let v = self.get(o, k)?;
        if v.is_undefined() {
            return Ok(Cal::Iso);
        }
        self.to_calendar(v)
    }
    pub(super) fn zone_named(&mut self, s: &str) -> JsResult<Zone> {
        let z = if s.starts_with(['+', '-']) {
            parse::offset_minutes(s).map(Zone::Fixed)
        } else {
            self.zone_of_database(s).map(Zone::Named)
        };
        z.ok_or_else(|| self.range_error(format!("Invalid time zone '{s}'")))
    }
    pub(super) fn to_zone(&mut self, v: Value) -> JsResult<Zone> {
        if let Some(T::Zoned(_, z, _)) = self.temporal(v) {
            return Ok(z.clone());
        }
        if !v.is_string() {
            return Err(self.type_error("The time zone must be a string"));
        }
        let s = self.to_rust_string(v)?;
        if parse::is_zone_name(&s) {
            return self.zone_named(&s);
        }
        let p = parse::date_time(&s).or_else(|| parse::any(&s));
        match p {
            Some(p) if p.zone.is_some() => self.zone_named(&p.zone.unwrap_or_default()),
            Some(p) if p.z => self.zone_named("UTC"),
            Some(parse::Parsed {
                offset: Some((ns, false)),
                ..
            }) => Ok(Zone::Fixed((ns / 60_000_000_000) as i32)),
            _ => Err(self.range_error(format!("Invalid time zone '{s}'"))),
        }
    }
    pub(super) fn same_zone(&self, a: &Zone, b: &Zone) -> bool {
        match (a, b) {
            (Zone::Fixed(a), Zone::Fixed(b)) => a == b,
            (Zone::Named(a), Zone::Named(b)) => {
                a.name == b.name || intl::dates::primary(&a.name) == intl::dates::primary(&b.name)
            }
            _ => false,
        }
    }
}
