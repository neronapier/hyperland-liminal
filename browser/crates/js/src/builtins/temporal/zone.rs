//! The time zones of `Temporal`: a difference with UTC, or one of the database.
use super::iso::*;
use crate::builtins::zone::TimeZone;
use std::rc::Rc;

const SECOND: i128 = 1_000_000_000;

#[derive(Clone, Debug)]
pub enum Zone {
    /// Minutes to add to UTC.
    Fixed(i32),
    Named(Rc<TimeZone>),
}
impl Zone {
    /// Nanoseconds to add to UTC at that moment.
    pub fn offset(&self, ns: i128) -> i128 {
        match self {
            Zone::Fixed(m) => *m as i128 * 60 * SECOND,
            Zone::Named(z) => z.offset(ns.div_euclid(SECOND) as i64) as i128 * SECOND,
        }
    }
    pub fn local(&self, ns: i128) -> Local {
        Local::from_utc(ns + self.offset(ns))
    }
    /// The moments at which its clocks show that: usually one.
    pub fn moments(&self, l: Local) -> R<Vec<i128>> {
        let t = l.utc();
        let z = match self {
            Zone::Fixed(m) => return Ok(vec![check_moment(t - *m as i128 * 60 * SECOND)?]),
            Zone::Named(z) => z,
        };
        let s = t.div_euclid(SECOND) as i64;
        let mut offsets = vec![z.offset(s - 86400)];
        let mut at = s - 86400;
        while let Some(x) = z.transition(at, true).filter(|&x| x <= s + 86400) {
            offsets.push(z.offset(x));
            at = x;
        }
        let mut out: Vec<i128> = offsets
            .into_iter()
            .filter(|&o| z.offset(s - o as i64) == o)
            .map(|o| t - o as i128 * SECOND)
            .collect();
        out.sort();
        out.dedup();
        out.into_iter().map(check_moment).collect()
    }
    pub fn moment(&self, l: Local, clash: Clash) -> R<i128> {
        let v = self.moments(l)?;
        if let [x] = v[..] {
            return Ok(x);
        }
        if clash == Clash::Reject {
            return Err("The time zone has that time twice or never");
        }
        if let (Some(&first), Some(&last)) = (v.first(), v.last()) {
            return Ok(if clash == Clash::Later { last } else { first });
        }
        let t = l.utc();
        let jump = self.offset(t + DAY) - self.offset(t - DAY);
        let there = if clash == Clash::Earlier {
            Local::from_utc(t - jump)
        } else {
            Local::from_utc(t + jump)
        };
        let v = self.moments(there)?;
        let x = if clash == Clash::Earlier {
            v.first()
        } else {
            v.last()
        };
        x.copied().ok_or(OUT)
    }
    /// The first moment of a day, which is not always midnight.
    pub fn start_of(&self, d: Date) -> R<i128> {
        let l = Local::new(d, 0);
        if let Some(&x) = self.moments(l)?.first() {
            return Ok(x);
        }
        let Zone::Named(z) = self else {
            return Err(OUT);
        };
        let s = l.utc().div_euclid(SECOND) as i64;
        let mut at = s - 86400;
        while let Some(x) = z.transition(at, true) {
            if x + z.offset(x) as i64 >= s {
                return check_moment(x as i128 * SECOND);
            }
            at = x;
        }
        Err(OUT)
    }
    pub fn id(&self) -> String {
        match self {
            Zone::Fixed(m) => format!(
                "{}{:02}:{:02}",
                if *m < 0 { '-' } else { '+' },
                m.abs() / 60,
                m.abs() % 60
            ),
            Zone::Named(z) => z.name.clone(),
        }
    }
    /// The next change of its clocks after a moment, or the one before it.
    pub fn transition(&self, ns: i128, next: bool) -> Option<i128> {
        let Zone::Named(z) = self else { return None };
        let s = if next {
            ns.div_euclid(SECOND)
        } else {
            // The previous one is strictly before.
            (ns + SECOND - 1).div_euclid(SECOND)
        };
        let t = z.transition(s as i64, next)? as i128 * SECOND;
        check_moment(t).ok()
    }
}
