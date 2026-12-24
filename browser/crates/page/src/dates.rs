//! The values of the fields of numbers, dates and times: reading them, writing them and counting with them.

pub const DAY: f64 = 86_400_000.0;
const MINUTE: f64 = 60_000.0;
/// The last instant that a date of JavaScript can have.
const MAX: f64 = 8.64e15;

/// Days since 1970, in the calendar of today for all of history.
pub fn days_of(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

pub fn date_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let d = z.rem_euclid(146_097);
    let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
    let of_year = d - (365 * y + y / 4 - y / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (
        y + era * 400 + i64::from(month <= 2),
        month,
        of_year - (153 * m + 2) / 5 + 1,
    )
}

pub fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 0 is Monday.
pub fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

/// The Monday that the first week of a year starts on: the one with its first Thursday.
fn first_week(year: i64) -> i64 {
    let fourth = days_of(year, 1, 4);
    fourth - weekday(fourth)
}

/// The year and the week that a day is in.
pub fn week_of(days: i64) -> (i64, i64) {
    let thursday = days - weekday(days) + 3;
    let year = date_of(thursday).0;
    (year, (thursday - first_week(year)) / 7 + 1)
}

/// Only digits, and as many as said.
fn digits(t: &str, from: usize, to: usize) -> Option<i64> {
    ((from..=to).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit()))
        .then(|| t.parse().ok())?
}

fn read_month(t: &str) -> Option<(i64, i64)> {
    let (y, m) = t.rsplit_once('-')?;
    let (y, m) = (digits(y, 4, 6)?, digits(m, 2, 2)?);
    (y > 0 && (1..=12).contains(&m)).then_some((y, m))
}

fn read_date(t: &str) -> Option<i64> {
    let (rest, d) = t.rsplit_once('-')?;
    let ((y, m), d) = (read_month(rest)?, digits(d, 2, 2)?);
    (1..=days_in(y, m)).contains(&d).then(|| days_of(y, m, d))
}

fn read_time(t: &str) -> Option<f64> {
    let mut parts = t.split(':');
    let (h, m) = (digits(parts.next()?, 2, 2)?, digits(parts.next()?, 2, 2)?);
    let (s, ms) = match parts.next() {
        None => (0, 0),
        Some(s) => match s.split_once('.') {
            None => (digits(s, 2, 2)?, 0),
            Some((s, f)) => {
                let n = digits(f, 1, 3)?;
                (digits(s, 2, 2)?, n * 10i64.pow(3 - f.len() as u32))
            }
        },
    };
    (parts.next().is_none() && h < 24 && m < 60 && s < 60)
        .then(|| (((h * 60 + m) * 60 + s) * 1000 + ms) as f64)
}

/// The number a value stands for: milliseconds since 1970 or since midnight, or months. `None` if it is wrong.
pub fn number(kind: &str, text: &str) -> Option<f64> {
    let n = match kind {
        "number" | "range" => return read_number(text),
        "date" => read_date(text)? as f64 * DAY,
        "month" => {
            let (y, m) = read_month(text)?;
            ((y - 1970) * 12 + m - 1) as f64
        }
        "week" => {
            let (y, w) = text.split_once("-W")?;
            let (y, w) = (digits(y, 4, 6)?, digits(w, 2, 2)?);
            let last = week_of(days_of(y, 12, 28)).1;
            if y == 0 || !(1..=last).contains(&w) {
                return None;
            }
            (first_week(y) + (w - 1) * 7) as f64 * DAY
        }
        "time" => read_time(text)?,
        "datetime-local" => {
            let (d, t) = text.split_once(['T', ' '])?;
            read_date(d)? as f64 * DAY + read_time(t)?
        }
        _ => return None,
    };
    (n.abs() <= MAX).then_some(n)
}

/// As HTML wants numbers: without `+`, `Infinity` or a dot at the end.
pub fn read_number(t: &str) -> Option<f64> {
    let t = t.trim_matches([' ', '\t', '\n', '\r', '\x0c']);
    let good = t
        .bytes()
        .all(|b| b.is_ascii_digit() || b"-+.eE".contains(&b))
        && !t.starts_with('+')
        && !t.ends_with('.')
        && !t.contains(".e")
        && !t.contains(".E");
    t.parse::<f64>().ok().filter(|n| good && n.is_finite())
}

fn write_date(days: i64) -> String {
    let (y, m, d) = date_of(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn write_time(ms: i64) -> String {
    let (s, ms) = (ms / 1000, ms % 1000);
    let mut out = format!("{:02}:{:02}", s / 3600, s / 60 % 60);
    if s % 60 != 0 || ms != 0 {
        out += &format!(":{:02}", s % 60);
    }
    if ms != 0 {
        out += format!(".{ms:03}").trim_end_matches('0');
    }
    out
}

/// The other way round. Empty if it does not fit in what the field can have.
pub fn text(kind: &str, n: f64) -> String {
    if !n.is_finite() || n.abs() > MAX {
        return String::new();
    }
    // Before the year 1 there is no way to write it.
    let days = |n: f64| Some((n / DAY).floor() as i64).filter(|d| date_of(*d).0 > 0);
    match kind {
        "number" | "range" => {
            // Tenths added many times leave crumbs behind.
            let clean = (n * 1e9).round() / 1e9;
            if clean.abs() < 1e15 && (clean - n).abs() < 1e-9 {
                (clean + 0.0).to_string()
            } else {
                n.to_string()
            }
        }
        "date" => days(n).map_or(String::new(), write_date),
        "month" => {
            let m = n.floor() as i64;
            let (y, m) = (1970 + m.div_euclid(12), m.rem_euclid(12) + 1);
            if y > 0 {
                format!("{y:04}-{m:02}")
            } else {
                String::new()
            }
        }
        "week" => days(n).map_or(String::new(), |d| {
            let (y, w) = week_of(d);
            format!("{y:04}-W{w:02}")
        }),
        "time" => write_time(n.rem_euclid(DAY) as i64),
        "datetime-local" => days(n).map_or(String::new(), |d| {
            format!("{}T{}", write_date(d), write_time(n.rem_euclid(DAY) as i64))
        }),
        _ => String::new(),
    }
}

/// How much a unit of `step` is, how many there are if nobody says, and where they are counted from.
pub fn steps(kind: &str) -> Option<(f64, f64, f64)> {
    Some(match kind {
        "number" | "range" | "month" => (1.0, 1.0, 0.0),
        "date" => (DAY, 1.0, 0.0),
        "week" => (7.0 * DAY, 1.0, -3.0 * DAY),
        "time" | "datetime-local" => (1000.0, MINUTE / 1000.0, 0.0),
        _ => return None,
    })
}

pub fn is_date(kind: &str) -> bool {
    matches!(kind, "date" | "month" | "week" | "time" | "datetime-local")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for (kind, t, n) in [
            ("date", "1970-01-01", 0.0),
            ("date", "2024-02-29", 1_709_164_800_000.0),
            ("date", "0001-01-01", -62_135_596_800_000.0),
            ("month", "2026-12", 683.0),
            ("week", "2020-W53", 1_609_113_600_000.0),
            ("week", "2021-W01", 1_609_718_400_000.0),
            ("time", "23:59", 86_340_000.0),
            ("time", "00:00:01.5", 1500.0),
            ("datetime-local", "1970-01-02T00:01", 86_460_000.0),
        ] {
            assert_eq!(number(kind, t), Some(n), "{t}");
            assert_eq!(text(kind, n), t);
        }
        for d in (-800_000..800_000).step_by(97) {
            let (y, m, day) = date_of(d);
            assert_eq!(days_of(y, m, day), d);
        }
    }

    #[test]
    fn what_is_not_a_date() {
        for (kind, t) in [
            ("date", "2023-02-29"),
            ("date", "2023-2-9"),
            ("date", "0000-01-01"),
            ("date", "ñ-01-01"),
            ("month", "2023-13"),
            ("week", "2021-W53"),
            ("time", "24:00"),
            ("time", "1:00"),
            ("time", "10:00:00.1234"),
            ("datetime-local", "2023-01-01"),
            ("number", "1."),
            ("number", "+1"),
            ("number", "inf"),
        ] {
            assert_eq!(number(kind, t), None, "{t}");
        }
        assert_eq!(text("number", 0.1 + 0.2), "0.3");
        assert_eq!(text("date", f64::NAN), "");
    }
}
