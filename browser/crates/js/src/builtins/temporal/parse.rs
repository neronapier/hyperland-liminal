//! Reads the texts of dates, times, time zones and durations: ISO 8601 with the annotations of RFC 9557.
use super::iso::*;

pub const BAD: &str = "The text is not a valid date or time";

/// What a text says.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    /// Without a year, in `--MM-DD`.
    pub year: Option<i64>,
    pub month: i64,
    /// Without a day, in `YYYY-MM`.
    pub day: Option<i64>,
    pub time: Option<i128>,
    /// It ends in `Z`.
    pub z: bool,
    /// Nanoseconds, and whether it says the seconds.
    pub offset: Option<(i128, bool)>,
    pub zone: Option<String>,
    pub calendar: Option<String>,
}
impl Parsed {
    pub fn date(&self) -> Option<Date> {
        Some(Date::new(self.year?, self.month, self.day?))
    }
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}
impl Reader<'_> {
    fn peek(&self) -> u8 {
        self.s.get(self.i).copied().unwrap_or(0)
    }
    fn eat(&mut self, c: u8) -> bool {
        let yes = self.peek() == c;
        self.i += yes as usize;
        yes
    }
    fn digits(&mut self, n: usize) -> Option<i64> {
        let d = self.s.get(self.i..self.i + n)?;
        if !d.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.i += n;
        Some(d.iter().fold(0, |v, c| v * 10 + (c - b'0') as i64))
    }
    fn two(&mut self, min: i64, max: i64) -> Option<i64> {
        self.digits(2).filter(|v| (min..=max).contains(v))
    }
    fn year(&mut self) -> Option<i64> {
        let neg = self.peek() == b'-';
        if neg || self.peek() == b'+' {
            self.i += 1;
            let y = self.digits(6)?;
            return (!neg || y != 0).then_some(if neg { -y } else { y });
        }
        self.digits(4)
    }
    /// Up to nine digits after a point or a comma, as nanoseconds.
    fn fraction(&mut self) -> Option<Option<i64>> {
        if self.peek() != b'.' && self.peek() != b',' {
            return Some(None);
        }
        self.i += 1;
        let (mut v, mut n) = (0, 0);
        while self.peek().is_ascii_digit() {
            v = v * 10 + (self.peek() - b'0') as i64;
            n += 1;
            self.i += 1;
            if n > 9 {
                return None;
            }
        }
        (n > 0).then(|| Some(v * 10i64.pow(9 - n)))
    }
    /// Hours, minutes and seconds, all with colons or none. The last: how many of them there are.
    fn clock(&mut self, leap: bool) -> Option<(i128, usize)> {
        let h = self.two(0, 23)?;
        let (mut m, mut s, mut f, mut n) = (0, 0, 0, 1);
        let colon = self.peek() == b':';
        if colon || self.peek().is_ascii_digit() {
            self.i += colon as usize;
            m = self.two(0, 59)?;
            n = 2;
            if if colon {
                self.eat(b':')
            } else {
                self.peek().is_ascii_digit()
            } {
                s = self.two(0, if leap { 60 } else { 59 })?.min(59);
                n = 3;
                f = self.fraction()?.unwrap_or(0);
            }
        }
        Some((
            (h * 3600 + m * 60 + s) as i128 * 1_000_000_000 + f as i128,
            n,
        ))
    }
    fn offset(&mut self) -> Option<(i128, bool)> {
        let neg = self.eat(b'-');
        if !neg && !self.eat(b'+') {
            return None;
        }
        let (t, n) = self.clock(false)?;
        Some((if neg { -t } else { t }, n == 3))
    }
    /// A time, and the difference with UTC after it.
    fn time(&mut self, p: &mut Parsed) -> Option<()> {
        p.time = Some(self.clock(true)?.0);
        match self.peek() {
            b'Z' | b'z' => {
                self.i += 1;
                p.z = true;
            }
            b'+' | b'-' => p.offset = Some(self.offset()?),
            _ => {}
        }
        Some(())
    }
    fn annotations(&mut self, p: &mut Parsed) -> Option<()> {
        let (mut first, mut calendars, mut critical) = (true, 0, false);
        while self.eat(b'[') {
            let must = self.eat(b'!');
            let from = self.i;
            while self.peek() != b']' {
                self.peek().is_ascii_graphic().then_some(())?;
                self.i += 1;
            }
            let text = std::str::from_utf8(&self.s[from..self.i]).ok()?;
            self.i += 1;
            let Some((key, value)) = text.split_once('=') else {
                if !first || !is_zone_name(text) {
                    return None;
                }
                p.zone = Some(text.into());
                first = false;
                continue;
            };
            first = false;
            let letter = |c: char| c.is_ascii_lowercase() || c == '_';
            let fine = key.starts_with(letter)
                && key
                    .chars()
                    .all(|c| letter(c) || c == '-' || c.is_ascii_digit())
                && value
                    .split('-')
                    .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric()));
            if !fine {
                return None;
            }
            if key == "u-ca" {
                calendars += 1;
                critical |= must;
                p.calendar.get_or_insert_with(|| value.into());
            } else if must {
                return None;
            }
        }
        (self.i == self.s.len() && (calendars < 2 || !critical)).then_some(())
    }
    fn is_end(&self) -> bool {
        matches!(self.peek(), 0 | b'[')
    }
}
/// `+05`, `-05:30` or a name such as `America/Lima`.
pub fn is_zone_name(s: &str) -> bool {
    if s.starts_with(['+', '-']) {
        return offset_minutes(s).is_some();
    }
    s.split('/').all(|w| {
        w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '.' || c == '_')
            && w.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
    })
}
pub fn offset(s: &str) -> Option<(i128, bool)> {
    let mut r = Reader {
        s: s.as_bytes(),
        i: 0,
    };
    let o = r.offset()?;
    (r.i == s.len()).then_some(o)
}
pub fn offset_minutes(s: &str) -> Option<i32> {
    let (ns, seconds) = offset(s)?;
    (!seconds).then_some((ns / 60_000_000_000) as i32)
}

/// A date with everything that may follow it.
pub fn date_time(s: &str) -> Option<Parsed> {
    let mut r = Reader {
        s: s.as_bytes(),
        i: 0,
    };
    let mut p = Parsed {
        year: Some(r.year()?),
        ..Default::default()
    };
    let dash = r.eat(b'-');
    p.month = r.two(1, 12)?;
    if dash && !r.eat(b'-') {
        return None;
    }
    p.day = Some(r.two(1, 31)?);
    if !p.date()?.is_valid() {
        return None;
    }
    if matches!(r.peek(), b'T' | b't' | b' ') {
        r.i += 1;
        r.time(&mut p)?;
    }
    r.annotations(&mut p)?;
    Some(p)
}
/// `YYYY-MM`.
pub fn year_month(s: &str) -> Option<Parsed> {
    let mut r = Reader {
        s: s.as_bytes(),
        i: 0,
    };
    let mut p = Parsed {
        year: Some(r.year()?),
        ..Default::default()
    };
    r.eat(b'-');
    p.month = r.two(1, 12)?;
    r.is_end().then_some(())?;
    r.annotations(&mut p)?;
    Some(p)
}
/// `MM-DD`, perhaps after two dashes.
pub fn month_day(s: &str) -> Option<Parsed> {
    let mut r = Reader {
        s: s.as_bytes(),
        i: 0,
    };
    if r.eat(b'-') && !r.eat(b'-') {
        return None;
    }
    let mut p = Parsed {
        month: r.two(1, 12)?,
        ..Default::default()
    };
    r.eat(b'-');
    p.day = Some(r.two(1, month_days(1972, p.month))?);
    r.is_end().then_some(())?;
    r.annotations(&mut p)?;
    Some(p)
}
/// A time alone. Without a `T`, it cannot look like a year and a month or a month and a day.
pub fn time(s: &str) -> Option<Parsed> {
    let mut r = Reader {
        s: s.as_bytes(),
        i: 0,
    };
    let mut p = Parsed::default();
    let marked = r.eat(b'T') || r.eat(b't');
    r.time(&mut p)?;
    r.annotations(&mut p)?;
    (marked || year_month(s).is_none() && month_day(s).is_none()).then_some(p)
}
/// Any of them: what a calendar or a time zone may be taken from.
pub fn any(s: &str) -> Option<Parsed> {
    date_time(s)
        .or_else(|| time(s))
        .or_else(|| year_month(s))
        .or_else(|| month_day(s))
}

/// `P1Y2M3W4DT5H6M7.8S`.
pub fn duration(s: &str) -> Option<Dur> {
    let mut r = Reader {
        s: s.as_bytes(),
        i: 0,
    };
    let sign = if r.eat(b'-') {
        -1.0
    } else {
        r.eat(b'+');
        1.0
    };
    if !r.eat(b'P') && !r.eat(b'p') {
        return None;
    }
    let mut d = [0.0; 10];
    let (mut next, mut any, mut timed) = (0, false, false);
    while r.i < s.len() {
        if !timed && (r.eat(b'T') || r.eat(b't')) {
            (timed, next, any) = (true, 4, false);
            continue;
        }
        let from = r.i;
        while r.peek().is_ascii_digit() {
            r.i += 1;
        }
        let v: f64 = s.get(from..r.i).filter(|v| !v.is_empty())?.parse().ok()?;
        let fraction = r.fraction()?;
        let letter = r.peek().to_ascii_uppercase();
        let names: &[u8] = if timed { b"HMS" } else { b"YMWD" };
        let i = names.iter().position(|&c| c == letter)? + if timed { 4 } else { 0 };
        if i < next {
            return None;
        }
        r.i += 1;
        (next, any) = (i + 1, true);
        d[i] = v * sign;
        if let Some(f) = fraction {
            if i < 4 || r.i < s.len() {
                return None;
            }
            // The rest of the hour, the minute or the second, in the units below.
            let mut left = f as i128 * UNITS[i].0.length() / 1_000_000_000;
            for (k, (u, ..)) in UNITS.iter().enumerate().skip(i + 1) {
                d[k] = (left / u.length()) as f64 * sign;
                left %= u.length();
            }
        }
    }
    any.then_some(d.map(|v| v + 0.0))
}
