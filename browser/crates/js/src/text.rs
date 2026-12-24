//! The text of strings: Latin-1 when every unit fits, UTF-16 otherwise. Never the other way round, so two
//! texts of different width are always different.
use crate::small::{Bytes, Shared};

#[derive(Clone, Debug)]
pub enum Text {
    L(Bytes),
    U(Shared<u16>),
}

impl Text {
    pub fn from_units(u: &[u16]) -> Text {
        if u.iter().all(|&c| c < 256) {
            Text::L(u.iter().map(|&c| c as u8).collect())
        } else {
            Text::U(u.into())
        }
    }
    /// Bytes outside, its part of them if others have them too.
    pub fn outside(&self) -> usize {
        match self {
            Text::L(s) => s.outside(),
            Text::U(s) => s.outside(),
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Text::L(s) => s.len(),
            Text::U(s) => s.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The unit at `i`; 0 past the end.
    #[inline(always)]
    pub fn at(&self, i: usize) -> u16 {
        match self {
            Text::L(s) => s.get(i).map_or(0, |&c| c as u16),
            Text::U(s) => s.get(i).copied().unwrap_or(0),
        }
    }
    pub fn get(&self, i: usize) -> Option<u16> {
        (i < self.len()).then(|| self.at(i))
    }
    /// The code point at `i` and how many units it takes. Lone surrogates come out as they are.
    pub fn code_point(&self, i: usize) -> (u32, usize) {
        let a = self.at(i);
        if a & 0xFC00 == 0xD800 {
            let b = self.at(i + 1);
            if b & 0xFC00 == 0xDC00 {
                return (0x10000 + ((a as u32 & 0x3FF) << 10) + (b as u32 & 0x3FF), 2);
            }
        }
        (a as u32, 1)
    }
    pub fn units(&self) -> impl DoubleEndedIterator<Item = u16> + ExactSizeIterator + '_ {
        (0..self.len()).map(|i| self.at(i))
    }
    pub fn code_points(&self) -> impl Iterator<Item = u32> + '_ {
        let mut i = 0;
        std::iter::from_fn(move || {
            (i < self.len()).then(|| {
                let (c, n) = self.code_point(i);
                i += n;
                c
            })
        })
    }
    pub fn slice(&self, a: usize, b: usize) -> Text {
        let b = b.min(self.len());
        let a = a.min(b);
        match self {
            Text::L(s) => Text::L(s.part(a, b)),
            Text::U(s) if s[a..b].iter().any(|&c| c > 255) => Text::U(s.part(a, b)),
            Text::U(s) => Text::from_units(&s[a..b]),
        }
    }
    pub fn to_units(&self) -> Vec<u16> {
        match self {
            Text::L(s) => s.iter().map(|&c| c as u16).collect(),
            Text::U(s) => s.to_vec(),
        }
    }
    pub fn index_of(&self, pat: &Text, from: usize) -> Option<usize> {
        fn find<T: PartialEq + Copy>(h: &[T], n: &[T], from: usize) -> Option<usize> {
            let first = *n.first()?;
            let last = h.len().checked_sub(n.len())?;
            let mut i = from;
            // What failed comparisons have cost. Nearly always, nothing.
            let mut lost = 0;
            while i <= last {
                i += h[i..=last].iter().position(|&c| c == first)?;
                let same = h[i..].iter().zip(n).take_while(|(a, b)| a == b).count();
                if same == n.len() {
                    return Some(i);
                }
                lost += same;
                if lost > 4 * (i - from) + 1000 {
                    return find_slow(h, n, i);
                }
                i += 1;
            }
            None
        }
        /// The algorithm of Knuth, Morris and Pratt, for texts that nearly match everywhere.
        fn find_slow<T: PartialEq + Copy>(h: &[T], n: &[T], from: usize) -> Option<usize> {
            let mut back = vec![0usize; n.len()];
            let mut k = 0;
            for i in 1..n.len() {
                while k > 0 && n[i] != n[k] {
                    k = back[k - 1];
                }
                k += (n[i] == n[k]) as usize;
                back[i] = k;
            }
            k = 0;
            for (i, &c) in h.iter().enumerate().skip(from) {
                while k > 0 && c != n[k] {
                    k = back[k - 1];
                }
                k += (c == n[k]) as usize;
                if k == n.len() {
                    return Some(i + 1 - k);
                }
            }
            None
        }
        if pat.is_empty() {
            return (from <= self.len()).then_some(from);
        }
        match (self, pat) {
            (Text::L(h), Text::L(n)) => find(h, n, from),
            (Text::U(h), Text::U(n)) => find(h, n, from),
            (Text::U(h), Text::L(n)) => {
                find(h, &n.iter().map(|&c| c as u16).collect::<Vec<_>>(), from)
            }
            (Text::L(_), Text::U(_)) => None,
        }
    }
    pub fn starts_at(&self, pat: &Text, at: usize) -> bool {
        at + pat.len() <= self.len() && (0..pat.len()).all(|i| self.at(at + i) == pat.at(i))
    }
    /// The bytes, when they are plain ASCII.
    pub fn as_ascii(&self) -> Option<&str> {
        match self {
            Text::L(s) if s.is_ascii() => std::str::from_utf8(s).ok(),
            _ => None,
        }
    }
    /// UTF-8 with lone surrogates kept in three bytes: what the lexer reads.
    pub(crate) fn to_wtf8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len());
        for c in self.code_points() {
            push_wtf8(&mut out, c);
        }
        out
    }
}

/// A text that grows: in bytes until something does not fit in them.
#[derive(Default)]
pub(crate) struct Builder {
    bytes: Vec<u8>,
    units: Option<Vec<u16>>,
}
impl Builder {
    pub fn with_capacity(n: usize, wide: bool) -> Builder {
        if wide {
            Builder {
                bytes: vec![],
                units: Some(Vec::with_capacity(n)),
            }
        } else {
            Builder {
                bytes: Vec::with_capacity(n),
                units: None,
            }
        }
    }
    pub fn ascii(&mut self, s: &[u8]) {
        match &mut self.units {
            Some(w) => w.extend(s.iter().map(|&c| c as u16)),
            None => self.bytes.extend_from_slice(s),
        }
    }
    #[inline]
    pub fn unit(&mut self, c: u16) {
        if c > 255 && self.units.is_none() {
            self.widen();
        }
        match &mut self.units {
            Some(w) => w.push(c),
            None => self.bytes.push(c as u8),
        }
    }
    fn widen(&mut self) {
        self.units = Some(self.bytes.iter().map(|&c| c as u16).collect());
        self.bytes = vec![];
    }
    pub fn code_point(&mut self, c: u32) {
        if c >= 0x10000 {
            self.unit(0xD7C0 + (c >> 10) as u16);
            self.unit(0xDC00 | (c & 0x3FF) as u16);
        } else {
            self.unit(c as u16);
        }
    }
    pub fn text(&mut self, t: &Text) {
        self.part(t, 0, t.len());
    }
    /// From `a` to `b` of a text.
    pub fn part(&mut self, t: &Text, a: usize, b: usize) {
        let b = b.min(t.len());
        let a = a.min(b);
        match t {
            Text::L(s) => self.ascii(&s[a..b]),
            Text::U(s) => {
                if self.units.is_none() {
                    if s[a..b].iter().all(|&c| c < 256) {
                        self.bytes.extend(s[a..b].iter().map(|&c| c as u8));
                        return;
                    }
                    self.widen();
                }
                if let Some(w) = &mut self.units {
                    w.extend_from_slice(&s[a..b]);
                }
            }
        }
    }
    /// Bytes outside, its part of them if others have them too.
    pub fn outside(&self) -> usize {
        match self {
            Text::L(s) => s.outside(),
            Text::U(s) => s.outside(),
        }
    }
    pub fn len(&self) -> usize {
        self.units.as_ref().map_or(self.bytes.len(), Vec::len)
    }
    pub fn truncate(&mut self, n: usize) {
        match &mut self.units {
            Some(w) => w.truncate(n),
            None => self.bytes.truncate(n),
        }
    }
    pub fn finish(self) -> Text {
        match self.units {
            Some(w) if w.iter().any(|&c| c > 255) => Text::U(w.into()),
            Some(w) => Text::from_units(&w),
            None => Text::L(self.bytes.into()),
        }
    }
}

pub(crate) fn push_wtf8(out: &mut Vec<u8>, c: u32) {
    let b = |shift: u32| 0x80 | (c >> shift & 0x3F) as u8;
    match c {
        0..0x80 => out.push(c as u8),
        0x80..0x800 => out.extend([0xC0 | (c >> 6) as u8, b(0)]),
        0x800..0x10000 => out.extend([0xE0 | (c >> 12) as u8, b(6), b(0)]),
        _ => out.extend([0xF0 | (c >> 18) as u8, b(12), b(6), b(0)]),
    }
}

/// The code point that starts at `i` and its length. The bytes always come from `str` or `push_wtf8`.
pub(crate) fn decode_wtf8(s: &[u8], i: usize) -> (u32, usize) {
    let at = |k: usize| s.get(i + k).map_or(0, |&b| (b & 0x3F) as u32);
    match s.get(i) {
        None => (0, 0),
        Some(&a) if a < 0x80 => (a as u32, 1),
        Some(&a) if a < 0xE0 => ((a as u32 & 0x1F) << 6 | at(1), 2),
        Some(&a) if a < 0xF0 => ((a as u32 & 0xF) << 12 | at(1) << 6 | at(2), 3),
        Some(&a) => ((a as u32 & 7) << 18 | at(1) << 12 | at(2) << 6 | at(3), 4),
    }
}

pub(crate) fn push_code_point(out: &mut Vec<u16>, c: u32) {
    if c >= 0x10000 {
        let c = c - 0x10000;
        out.extend([0xD800 | (c >> 10) as u16, 0xDC00 | (c & 0x3FF) as u16]);
    } else {
        out.push(c as u16);
    }
}

impl PartialEq for Text {
    fn eq(&self, o: &Text) -> bool {
        match (self, o) {
            (Text::L(a), Text::L(b)) => a[..] == b[..],
            (Text::U(a), Text::U(b)) => a[..] == b[..],
            _ => false,
        }
    }
}
impl Eq for Text {}
impl PartialOrd for Text {
    fn partial_cmp(&self, o: &Text) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Text {
    fn cmp(&self, o: &Text) -> std::cmp::Ordering {
        match (self, o) {
            (Text::L(a), Text::L(b)) => a[..].cmp(&b[..]),
            (Text::U(a), Text::U(b)) => a[..].cmp(&b[..]),
            _ => self.units().cmp(o.units()),
        }
    }
}
impl From<&str> for Text {
    fn from(s: &str) -> Text {
        if s.is_ascii() {
            Text::L(s.as_bytes().into())
        } else {
            Text::from_units(&s.encode_utf16().collect::<Vec<_>>())
        }
    }
}
/// Lone surrogates become U+FFFD.
impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(s) = self.as_ascii() {
            return f.write_str(s);
        }
        for c in self.code_points() {
            write!(f, "{}", char::from_u32(c).unwrap_or('\u{FFFD}'))?;
        }
        Ok(())
    }
}
impl std::hash::Hash for Text {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        match self {
            Text::L(s) => s.hash(h),
            Text::U(s) => s.hash(h),
        }
    }
}
