//! Dates of HTTP and of cookies, in seconds since 1970.
use std::time::{SystemTime, UNIX_EPOCH};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Howard Hinnant's algorithm: days since 1970 of a day of the Gregorian calendar.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(m <= 2),
        m,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

/// With the loose rules of RFC 6265, that also understand the three formats of HTTP.
pub fn parse(s: &str) -> Option<i64> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    let delimiter = |c: char| {
        matches!(c, '\t' | ' '..='/' | ';'..='@' | '['..='`' | '{'..='~') || !c.is_ascii()
    };
    let lead = |t: &str, max: usize| {
        let n = t.bytes().take_while(u8::is_ascii_digit).count();
        (n > 0 && n <= max)
            .then(|| t[..n].parse::<i64>().ok())
            .flatten()
    };
    for t in s.split(delimiter).filter(|t| !t.is_empty()) {
        if time.is_none() && t.contains(':') {
            let p: Vec<Option<i64>> = t.splitn(3, ':').map(|x| lead(x, 2)).collect();
            if let [Some(h), Some(m), Some(s)] = p[..] {
                time = Some((h, m, s));
                continue;
            }
        }
        let number = t.as_bytes()[0].is_ascii_digit();
        if day.is_none()
            && number
            && let Some(d) = lead(t, 2)
        {
            day = Some(d);
            continue;
        }
        if month.is_none()
            && let Some(m) = t
                .get(..3)
                .and_then(|a| MONTHS.iter().position(|m| m.eq_ignore_ascii_case(a)))
        {
            month = Some(m as i64 + 1);
            continue;
        }
        if year.is_none()
            && number
            && let Some(y) = lead(t, 4)
        {
            year = Some(match y {
                70..=99 => y + 1900,
                0..=69 => y + 2000,
                _ => y,
            });
        }
    }
    let ((h, m, s), day, month, year) = (time?, day?, month?, year?);
    if !(1..=31).contains(&day) || year < 1601 || h > 23 || m > 59 || s > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    (civil_from_days(days).2 == day).then_some(days * 86_400 + h * 3600 + m * 60 + s)
}

pub fn format(t: i64) -> String {
    let (days, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    let week = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let name = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][m as usize - 1];
    format!(
        "{week}, {d:02} {name} {y:04} {:02}:{:02}:{:02} GMT",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_three_formats() {
        for s in [
            "Sun, 06 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
        ] {
            assert_eq!(parse(s), Some(784_111_777), "{s}");
        }
        assert_eq!(format(784_111_777), "Sun, 06 Nov 1994 08:49:37 GMT");
        for s in [
            "",
            "ayer",
            "Sun, 31 Feb 2020 00:00:00 GMT",
            "Sun, 06 Nov 1994 25:49:37 GMT",
        ] {
            assert_eq!(parse(s), None, "{s}");
        }
    }
}
