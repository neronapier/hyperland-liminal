//! The time zone of the system, from the files that the C library uses.

#[derive(Clone, Copy, PartialEq, Debug)]
struct Kind {
    /// Seconds to add to UTC.
    offset: i32,
    dst: bool,
    /// Where its abbreviation begins.
    name: usize,
}
/// `Mm.w.d/time`, or a day of the year.
#[derive(Clone, Copy, Debug)]
enum Day {
    Month(i64, i64, i64),
    Julian(i64),
    Zero(i64),
}
#[derive(Clone, Debug)]
struct Rule {
    std: (String, i32),
    /// Name, offset, start and end; each limit with its second of the day.
    dst: Option<(String, i32, (Day, i64), (Day, i64))>,
}
/// Transitions, and a rule for what comes after the last one.
#[derive(Clone, Default, Debug)]
pub struct TimeZone {
    /// As `America/Lima`.
    pub name: String,
    times: Vec<i64>,
    which: Vec<u8>,
    kinds: Vec<Kind>,
    names: Vec<u8>,
    rule: Option<Rule>,
}

const DAY: i64 = 86400;
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
/// Year, month from 1 and day.
pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + (m <= 2) as i64,
        m,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

impl TimeZone {
    /// The one of the system, read once: afterwards the process may not have access to files.
    pub fn system() -> TimeZone {
        static SYSTEM: std::sync::OnceLock<TimeZone> = std::sync::OnceLock::new();
        SYSTEM.get_or_init(TimeZone::read_system).clone()
    }
    /// `TZ`, or the file that `/etc/localtime` points to; UTC if there is nothing usable.
    fn read_system() -> TimeZone {
        let base = std::path::Path::new("/usr/share/zoneinfo");
        if let Ok(tz) = std::env::var("TZ") {
            let tz = tz.trim_start_matches(':');
            if let Some(z) = TimeZone::named(tz) {
                return z;
            }
            if let Some(rule) = parse_rule(tz) {
                return TimeZone {
                    name: tz.into(),
                    rule: Some(rule),
                    ..Default::default()
                };
            }
            return TimeZone::utc();
        }
        let path = std::path::Path::new("/etc/localtime");
        let name = std::fs::canonicalize(path)
            .ok()
            .and_then(|p| Some(p.strip_prefix(base).ok()?.to_str()?.to_string()));
        let file = std::fs::read(path).ok().and_then(|b| parse(&b));
        file.map_or_else(TimeZone::utc, |z| TimeZone {
            name: name.unwrap_or_else(|| "UTC".into()),
            ..z
        })
    }
    pub fn fixed(name: String, seconds: i32) -> TimeZone {
        TimeZone {
            rule: Some(Rule {
                std: (name.clone(), seconds),
                dst: None,
            }),
            name,
            ..Default::default()
        }
    }
    pub fn utc() -> TimeZone {
        TimeZone {
            name: "UTC".into(),
            ..Default::default()
        }
    }
    /// One of the database. The name may come from a page: it cannot go out of its folder.
    pub fn named(name: &str) -> Option<TimeZone> {
        let fine = !name.is_empty()
            && name.len() < 64
            && name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-+/".contains(c));
        if !fine {
            return None;
        }
        if name.eq_ignore_ascii_case("UTC") {
            return Some(TimeZone::utc());
        }
        let b = std::fs::read(std::path::Path::new("/usr/share/zoneinfo").join(name)).ok()?;
        parse(&b).map(|z| TimeZone {
            name: name.into(),
            ..z
        })
    }
    /// Seconds to add to UTC at that moment, and how the zone is called then.
    pub fn at(&self, t: i64) -> (i32, String) {
        let i = self.times.partition_point(|&x| x <= t);
        if i == self.times.len()
            && let Some(r) = &self.rule
        {
            return r.at(t);
        }
        let kind = if i == 0 {
            self.kinds.iter().find(|k| !k.dst).or(self.kinds.first())
        } else {
            self.kinds.get(self.which[i - 1] as usize)
        };
        match kind {
            None => (0, "UTC".into()),
            Some(k) => {
                let n = self.names.get(k.name..).unwrap_or_default();
                let n = n.split(|&c| c == 0).next().unwrap_or_default();
                (k.offset, String::from_utf8_lossy(n).into())
            }
        }
    }
    pub fn offset(&self, t: i64) -> i32 {
        self.at(t).0
    }
    /// The first change of difference after `t`, or the last one before it.
    pub fn transition(&self, t: i64, next: bool) -> Option<i64> {
        let changes = |&x: &i64| self.offset(x - 1) != self.offset(x);
        let last = self.times.last().copied().unwrap_or(i64::MIN);
        let dst = self
            .rule
            .as_ref()
            .and_then(|r| Some((r.std.1, r.dst.as_ref()?)));
        // What the rule says for the years around.
        let ruled = |t: i64| {
            let mut v = vec![];
            if let Some((std, (_, offset, start, end))) = dst {
                let y = civil_from_days(t.div_euclid(DAY)).0;
                for y in y - 1..=y + 2 {
                    v.push(limit(y, start) - std as i64);
                    v.push(limit(y, end) - *offset as i64);
                }
                v.retain(|&x| x > last);
                v.sort();
            }
            v
        };
        if next {
            let i = self.times.partition_point(|&x| x <= t);
            let mut table = self.times[i..].iter().copied();
            return table.find(changes).or_else(|| {
                let v = ruled(t.max(last));
                v.into_iter().filter(|&x| x > t).find(changes)
            });
        }
        let v = ruled(t);
        if let Some(x) = v.into_iter().rev().filter(|&x| x < t).find(changes) {
            return Some(x);
        }
        let i = self.times.partition_point(|&x| x < t);
        self.times[..i].iter().rev().copied().find(changes)
    }
    /// The moment at which clocks show `t`. If they show it twice, the first one; if never, as before the change.
    pub fn to_utc(&self, t: i64) -> i64 {
        let before = self.offset(t - DAY) as i64;
        let after = self.offset(t + DAY) as i64;
        if self.offset(t - before) as i64 == before {
            return t - before;
        }
        if self.offset(t - after) as i64 == after {
            return t - after;
        }
        t - before
    }
}

impl Rule {
    fn at(&self, t: i64) -> (i32, String) {
        if let Some((name, offset, start, end)) = &self.dst {
            let (y, _, _) = civil_from_days((t + self.std.1 as i64).div_euclid(DAY));
            let from = limit(y, start) - self.std.1 as i64;
            let to = limit(y, end) - *offset as i64;
            let summer = if from < to {
                t >= from && t < to
            } else {
                t >= from || t < to
            };
            if summer {
                return (*offset, name.clone());
            }
        }
        (self.std.1, self.std.0.clone())
    }
}
/// In seconds of the local clock.
fn limit(y: i64, (d, time): &(Day, i64)) -> i64 {
    let first = days_from_civil(y, 1, 1);
    let leap = days_from_civil(y + 1, 1, 1) - first == 366;
    let day = match *d {
        Day::Zero(n) => first + n,
        Day::Julian(n) => first + n - 1 + (leap && n >= 60) as i64,
        Day::Month(m, w, d) => {
            let start = days_from_civil(y, m, 1);
            let next = if m == 12 {
                days_from_civil(y + 1, 1, 1)
            } else {
                days_from_civil(y, m + 1, 1)
            };
            let weekday = (start + 4).rem_euclid(7);
            let mut day = start + (d - weekday).rem_euclid(7) + (w - 1) * 7;
            while day >= next {
                day -= 7;
            }
            day
        }
    };
    day * DAY + time
}
fn parse_rule(s: &str) -> Option<Rule> {
    let mut s = s;
    fn name(s: &mut &str) -> Option<String> {
        if let Some(r) = s.strip_prefix('<') {
            let (n, r) = r.split_once('>')?;
            *s = r;
            return Some(n.into());
        }
        let n = s
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(s.len());
        let (n, r) = s.split_at(n);
        *s = r;
        (n.len() >= 3).then(|| n.into())
    }
    fn number(s: &mut &str) -> Option<i64> {
        let n = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let (n, r) = s.split_at(n);
        *s = r;
        n.parse().ok().filter(|&n| n < 1000)
    }
    fn time(s: &mut &str) -> Option<i64> {
        let neg = s.starts_with('-');
        *s = s.strip_prefix(['-', '+']).unwrap_or(s);
        let mut t = number(s)? * 3600;
        for unit in [60, 1] {
            if let Some(r) = s.strip_prefix(':') {
                *s = r;
                t += number(s)? * unit;
            }
        }
        Some(if neg { -t } else { t })
    }
    fn day(s: &mut &str) -> Option<(Day, i64)> {
        *s = s.strip_prefix(',')?;
        let d = if let Some(r) = s.strip_prefix('M') {
            *s = r;
            let m = number(s)?;
            *s = s.strip_prefix('.')?;
            let w = number(s)?;
            *s = s.strip_prefix('.')?;
            let d = number(s)?;
            if !(1..=12).contains(&m) || !(1..=5).contains(&w) || d > 6 {
                return None;
            }
            Day::Month(m, w, d)
        } else if let Some(r) = s.strip_prefix('J') {
            *s = r;
            Day::Julian(number(s)?)
        } else {
            Day::Zero(number(s)?)
        };
        let mut at = 7200;
        if let Some(r) = s.strip_prefix('/') {
            *s = r;
            at = time(s)?;
        }
        Some((d, at))
    }
    let n = name(&mut s)?;
    let std = (n, -time(&mut s)? as i32);
    if s.is_empty() {
        return Some(Rule { std, dst: None });
    }
    let n = name(&mut s)?;
    let offset = if s.is_empty() || s.starts_with(',') {
        std.1 + 3600
    } else {
        -time(&mut s)? as i32
    };
    let start = day(&mut s)?;
    let end = day(&mut s)?;
    Some(Rule {
        std,
        dst: Some((n, offset, start, end)),
    })
}
/// A file of the database, of which only the part with 64 bits is read.
fn parse(b: &[u8]) -> Option<TimeZone> {
    let u32_at = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let header = |i: usize| -> Option<[usize; 6]> {
        if b.get(i..i + 4)? != b"TZif" {
            return None;
        }
        let mut c = [0; 6];
        for (k, c) in c.iter_mut().enumerate() {
            *c = u32_at(i + 20 + k * 4).filter(|&n| n <= b.len())?;
        }
        Some(c)
    };
    let [utc, std, leap, times, types, chars] = header(0)?;
    let second = 44 + times * 5 + types * 6 + chars + leap * 8 + std + utc;
    let [utc, std, leap, times, types, chars] = header(second)?;
    let mut i = second + 44;
    let mut z = TimeZone::default();
    for k in 0..times {
        z.times.push(i64::from_be_bytes(
            b.get(i + k * 8..i + k * 8 + 8)?.try_into().ok()?,
        ));
    }
    i += times * 8;
    z.which = b.get(i..i + times)?.to_vec();
    i += times;
    for k in 0..types {
        let t = b.get(i + k * 6..i + k * 6 + 6)?;
        let offset = i32::from_be_bytes(t[..4].try_into().ok()?);
        z.kinds.push(Kind {
            offset: offset.clamp(-86400, 86400),
            dst: t[4] != 0,
            name: t[5] as usize,
        });
    }
    i += types * 6;
    z.names = b.get(i..i + chars)?.to_vec();
    i += chars + leap * 12 + std + utc;
    let foot = b.get(i..)?.strip_prefix(b"\n")?;
    let foot = foot.split(|&c| c == b'\n').next()?;
    z.rule = parse_rule(std::str::from_utf8(foot).ok()?);
    (types > 0 && z.which.iter().all(|&w| (w as usize) < types)).then_some(z)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules() {
        let z = TimeZone {
            rule: parse_rule("CET-1CEST,M3.5.0,M10.5.0/3"),
            ..Default::default()
        };
        // 2026-03-29 01:00 UTC is when it changes.
        let t = days_from_civil(2026, 3, 29) * DAY + 3600;
        assert_eq!(z.at(t - 1), (3600, "CET".into()));
        assert_eq!(z.at(t), (7200, "CEST".into()));
        // 02:30 does not exist that night.
        assert_eq!(z.to_utc(t + 3600 + 1800), t + 1800);
        let t = days_from_civil(2026, 10, 25) * DAY + 3600;
        assert_eq!((z.offset(t - 1), z.offset(t)), (7200, 3600));
        // 02:30 happens twice: the first one.
        assert_eq!(z.to_utc(t + 5400), t - 1800);
        let z = TimeZone {
            rule: parse_rule("<-05>5"),
            ..Default::default()
        };
        assert_eq!(z.at(0), (-18000, "-05".into()));
    }
    #[test]
    fn hostile() {
        assert!(TimeZone::named("../../etc/passwd").is_none());
        assert!(parse(b"TZif2").is_none());
        let mut b = vec![0xFF; 100];
        b[..4].copy_from_slice(b"TZif");
        assert!(parse(&b).is_none());
    }
    #[test]
    fn calendar() {
        for d in [-1_000_000, -1, 0, 59, 60, 11016, 20_000, 2_932_896] {
            let (y, m, k) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, k), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }
}
