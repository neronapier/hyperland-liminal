//! Reads from a certificate what the padlock shows. Whether it is good is decided by `rustls`, not here.
use crate::date::days_from_civil;

struct Der<'a>(&'a [u8]);

impl<'a> Der<'a> {
    fn next(&mut self) -> Option<(u8, &'a [u8])> {
        let (&tag, rest) = self.0.split_first()?;
        let (&first, mut rest) = rest.split_first()?;
        let mut len = usize::from(first);
        if first & 0x80 != 0 {
            let n = usize::from(first & 0x7f);
            if n == 0 || n > 4 {
                return None;
            }
            let (bytes, r) = rest.split_at_checked(n)?;
            len = bytes.iter().fold(0, |a, b| a << 8 | usize::from(*b));
            rest = r;
        }
        let (value, rest) = rest.split_at_checked(len)?;
        self.0 = rest;
        Some((tag, value))
    }
    fn expect(&mut self, tag: u8) -> Option<&'a [u8]> {
        self.next().filter(|(t, _)| *t == tag).map(|(_, v)| v)
    }
}

fn time(tag: u8, v: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(v).ok()?;
    let (year, s) = if tag == 0x17 {
        let y: i64 = s.get(..2)?.parse().ok()?;
        (if y >= 50 { 1900 + y } else { 2000 + y }, s.get(2..)?)
    } else {
        (s.get(..4)?.parse().ok()?, s.get(4..)?)
    };
    let n = |i: usize| s.get(i..i + 2)?.parse::<i64>().ok();
    Some(days_from_civil(year, n(0)?, n(2)?) * 86_400 + n(4)? * 3600 + n(6)? * 60 + n(8)?)
}

/// The organization, or the common name if there is none.
fn name(v: &[u8]) -> Option<String> {
    let (mut common, mut organization) = (None, None);
    let mut sets = Der(v);
    while let Some(set) = sets.expect(0x31) {
        let mut pair = Der(Der(set).expect(0x30)?);
        let (oid, value) = (pair.expect(0x06)?, pair.next()?.1);
        let text = || Some(String::from_utf8_lossy(value).into_owned());
        match oid {
            [0x55, 4, 3] => common = text(),
            [0x55, 4, 10] => organization = text(),
            _ => {}
        }
    }
    organization.or(common)
}

/// Who signs it, and from when until when it is good.
pub fn read(der: &[u8]) -> Option<(String, i64, i64)> {
    let mut tbs = Der(Der(Der(der).expect(0x30)?).expect(0x30)?);
    let (mut tag, _) = tbs.next()?;
    if tag == 0xa0 {
        tag = tbs.next()?.0;
    }
    if tag != 0x02 {
        return None;
    }
    tbs.expect(0x30)?;
    let issuer = name(tbs.expect(0x30)?).unwrap_or_default();
    let mut validity = Der(tbs.expect(0x30)?);
    let (a, b) = (validity.next()?, validity.next()?);
    Some((issuer, time(a.0, a.1)?, time(b.0, b.1)?))
}
