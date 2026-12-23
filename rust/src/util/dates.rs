//! Calendar arithmetic, without time zones except where it says so.
use super::*;

/// The zone is of the whole program: who changes it for a moment (`TZ`) and who reads it take turns.
static ZONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn zone_turn() -> std::sync::MutexGuard<'static, ()> {
    ZONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Days since 1970-01-01. From Howard Hinnant's `days_from_civil`.
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// (year, month, day) of a day counted from 1970-01-01.
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

pub fn month_days(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days(ny, nm, 1) - days(y, m, 1)
}

/// 1 is Monday and 7 is Sunday, as in ISO 8601.
pub fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7) + 1
}

/// A date and time as the clock on the wall shows it: minutes since 1970-01-01 00:00.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Wall(pub i64);

impl Wall {
    pub fn new(day: i64, minute: i64) -> Self {
        Self(day * 1440 + minute)
    }

    pub fn day(self) -> i64 {
        self.0.div_euclid(1440)
    }

    pub fn minute(self) -> i64 {
        self.0.rem_euclid(1440)
    }

    /// `2026-12-24` or `2026-12-24T15:30`.
    pub fn parse(text: &str) -> Res<Self> {
        let bad = || format!("fecha no válida: {text}");
        let (date, time) = text.split_once(['T', ' ']).unwrap_or((text, "00:00"));
        let number = |s: &str| s.parse::<u32>().map(i64::from).map_err(|_| bad());
        let d: Vec<&str> = date.split('-').collect();
        let [y, m, d] = d[..] else { return Err(bad()) };
        let (y, m, d) = (number(y)?, number(m)?, number(d)?);
        if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=month_days(y, m)).contains(&d) {
            return Err(bad());
        }
        Ok(Self::new(days(y, m, d), clock(time)?))
    }

    pub fn now() -> Self {
        Self::at(epoch())
    }

    /// What the clock shows here at a moment.
    pub fn at(epoch: i64) -> Self {
        let _turn = zone_turn();
        // SAFETY: both pointers are valid during the call.
        let t = unsafe {
            let mut t: libc::tm = std::mem::zeroed();
            libc::localtime_r(&epoch, &mut t);
            t
        };
        let n = i64::from;
        Self::new(days(n(t.tm_year) + 1900, n(t.tm_mon) + 1, n(t.tm_mday)), n(t.tm_hour) * 60 + n(t.tm_min))
    }

    /// The moment when the clock here shows this.
    pub fn epoch(self) -> i64 {
        let (y, m, d) = civil(self.day());
        let _turn = zone_turn();
        // SAFETY: mktime only reads and corrects `t`.
        unsafe {
            let mut t: libc::tm = std::mem::zeroed();
            t.tm_year = (y - 1900) as i32;
            t.tm_mon = m as i32 - 1;
            t.tm_mday = d as i32;
            t.tm_hour = (self.minute() / 60) as i32;
            t.tm_min = (self.minute() % 60) as i32;
            t.tm_isdst = -1;
            libc::mktime(&mut t)
        }
    }

    /// "Thursday 24", in the language of the session.
    pub fn weekday_name(self) -> String {
        let (y, m, d) = civil(self.day());
        let mut text = [0u8; 80];
        // SAFETY: `t` is complete for this format, and the length of the buffer is respected.
        let n = unsafe {
            libc::setlocale(libc::LC_CTYPE, c"C.UTF-8".as_ptr());
            libc::setlocale(libc::LC_TIME, c"".as_ptr());
            let mut t: libc::tm = std::mem::zeroed();
            (t.tm_year, t.tm_mon, t.tm_mday) = ((y - 1900) as i32, m as i32 - 1, d as i32);
            t.tm_wday = (weekday(self.day()) % 7) as i32;
            libc::strftime(text.as_mut_ptr().cast(), text.len(), c"%A %-d".as_ptr(), &t)
        };
        String::from_utf8_lossy(&text[..n]).into_owned()
    }

    pub fn date(self) -> String {
        let (y, m, d) = civil(self.day());
        format!("{y:04}-{m:02}-{d:02}")
    }
}

impl std::fmt::Display for Wall {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}T{:02}:{:02}", self.date(), self.minute() / 60, self.minute() % 60)
    }
}

/// Minutes of a time such as `07:30`.
pub fn clock(text: &str) -> Res<i64> {
    let bad = || format!("hora no válida: {text}");
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    match (h.parse::<u8>(), m.split(':').next().unwrap_or_default().parse::<u8>()) {
        (Ok(h @ 0..24), Ok(m @ 0..60)) => Ok(i64::from(h) * 60 + i64::from(m)),
        _ => Err(bad()),
    }
}

/// Seconds since 1970, in UTC.
pub fn epoch() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_dates() {
        assert_eq!((days(1970, 1, 1), days(2000, 3, 1), days(1969, 12, 31)), (0, 11_017, -1));
        for d in (-200_000..200_000).step_by(37) {
            let (y, m, dd) = civil(d);
            assert_eq!(days(y, m, dd), d);
        }
        assert_eq!((month_days(2024, 2), month_days(2026, 2), month_days(2026, 12)), (29, 28, 31));
        // 2026-12-24 is a Thursday.
        assert_eq!(weekday(days(2026, 12, 24)), 4);
    }

    #[test]
    fn wall_time() {
        let w = Wall::parse("2026-12-24T15:30").unwrap();
        assert_eq!((w.to_string(), Wall::at(w.epoch())), ("2026-12-24T15:30".into(), w));
        assert_eq!(Wall::parse("2026-12-24").unwrap().minute(), 0);
        for bad in ["2026-02-30", "2026-13-01", "hoy", "2026-12-24T24:00", "2026-12-24T7", "-1-1-1", ""] {
            assert!(Wall::parse(bad).is_err(), "{bad}");
        }
    }
}
