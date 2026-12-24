//! Compression of headers of HTTP/2 (RFC 7541). When sending, nothing is kept in the table: it is simpler, and a
//! secret next to something the page chooses cannot be guessed by its length.
use std::collections::VecDeque;

const STATIC: [(&str, &str); 61] = [
    (":authority", ""),
    (":method", "GET"),
    (":method", "POST"),
    (":path", "/"),
    (":path", "/index.html"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "200"),
    (":status", "204"),
    (":status", "206"),
    (":status", "304"),
    (":status", "400"),
    (":status", "404"),
    (":status", "500"),
    ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"),
    ("accept-language", ""),
    ("accept-ranges", ""),
    ("accept", ""),
    ("access-control-allow-origin", ""),
    ("age", ""),
    ("allow", ""),
    ("authorization", ""),
    ("cache-control", ""),
    ("content-disposition", ""),
    ("content-encoding", ""),
    ("content-language", ""),
    ("content-length", ""),
    ("content-location", ""),
    ("content-range", ""),
    ("content-type", ""),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("expect", ""),
    ("expires", ""),
    ("from", ""),
    ("host", ""),
    ("if-match", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("if-range", ""),
    ("if-unmodified-since", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("max-forwards", ""),
    ("proxy-authenticate", ""),
    ("proxy-authorization", ""),
    ("range", ""),
    ("referer", ""),
    ("refresh", ""),
    ("retry-after", ""),
    ("server", ""),
    ("set-cookie", ""),
    ("strict-transport-security", ""),
    ("transfer-encoding", ""),
    ("user-agent", ""),
    ("vary", ""),
    ("via", ""),
    ("www-authenticate", ""),
];

/// Bits of the code of each byte. The codes follow from them: they are given in order, the short ones first.
const LENGTHS: [u8; 256] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28,
    28, 28, 28, 28, 28, 28, 28, 28, 6, 10, 10, 12, 13, 6, 8, 11, 10, 10, 8, 11, 8, 6, 6, 6, 5, 5,
    5, 6, 6, 6, 6, 6, 6, 6, 7, 8, 15, 6, 12, 10, 13, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6, 15, 5, 6, 5, 6, 5, 6, 6, 6, 5, 7, 7, 6, 6,
    6, 5, 6, 7, 6, 5, 5, 6, 7, 7, 7, 7, 7, 15, 11, 14, 13, 28, 20, 22, 20, 20, 22, 22, 22, 23, 22,
    23, 23, 23, 23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23, 23, 24, 22,
    21, 20, 22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20,
    22, 22, 22, 23, 22, 22, 23, 26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19,
    21, 26, 27, 27, 26, 27, 24, 21, 21, 26, 26, 28, 27, 27, 27, 20, 24, 20, 21, 22, 21, 21, 23, 22,
    22, 25, 25, 24, 24, 26, 23, 26, 27, 26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27, 26,
];

pub const TABLE: usize = 4096;
const MAX_LIST: usize = 256 * 1024;

fn number(out: &mut Vec<u8>, first: u8, bits: u32, n: usize) {
    let max = (1usize << bits) - 1;
    if n < max {
        out.push(first | n as u8);
        return;
    }
    out.push(first | max as u8);
    let mut n = n - max;
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

pub fn encode(out: &mut Vec<u8>, name: &str, value: &str) {
    if let Some(i) = STATIC.iter().position(|e| *e == (name, value)) {
        number(out, 0x80, 7, i + 1);
        return;
    }
    // Never to be indexed, neither by those in the middle.
    let secret = matches!(name, "authorization" | "cookie");
    let first = if secret { 0x10 } else { 0 };
    match STATIC.iter().position(|e| e.0 == name) {
        Some(i) => number(out, first, 4, i + 1),
        None => {
            out.push(first);
            number(out, 0, 7, name.len());
            out.extend_from_slice(name.as_bytes());
        }
    }
    let bytes: Vec<u8> = value
        .chars()
        .map(|c| u8::try_from(c).unwrap_or(b'?'))
        .collect();
    number(out, 0, 7, bytes.len());
    out.extend(bytes);
}

struct Huffman {
    symbols: Vec<u8>,
    /// For each length: its first code, and where its symbols start.
    first: [(u32, usize, usize); 31],
}

impl Huffman {
    fn new() -> Self {
        let mut symbols: Vec<u8> = (0..=255).collect();
        symbols.sort_by_key(|s| (LENGTHS[usize::from(*s)], *s));
        let mut first = [(0, 0, 0); 31];
        let (mut code, mut at) = (0u32, 0);
        for (len, f) in first.iter_mut().enumerate() {
            code <<= 1;
            let count = LENGTHS.iter().filter(|l| usize::from(**l) == len).count();
            *f = (code, at, count);
            code += count as u32;
            at += count;
        }
        Self { symbols, first }
    }

    fn decode(&self, data: &[u8], max: usize) -> Option<Vec<u8>> {
        let mut out = vec![];
        let (mut code, mut len) = (0u32, 0usize);
        for b in data {
            for i in (0..8).rev() {
                code = code << 1 | u32::from(b >> i & 1);
                len += 1;
                let (first, at, count) = *self.first.get(len)?;
                if count > 0 && code >= first && ((code - first) as usize) < count {
                    out.push(self.symbols[at + (code - first) as usize]);
                    if out.len() > max {
                        return None;
                    }
                    (code, len) = (0, 0);
                }
            }
        }
        // What is left can only be the start of the end mark, all ones.
        (len < 8 && code == (1 << len) - 1).then_some(out)
    }
}

pub struct Decoder {
    table: VecDeque<(String, String)>,
    size: usize,
    max: usize,
    huffman: Huffman,
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn number(&mut self, bits: u32) -> Option<usize> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        let max = (1u8 << bits).wrapping_sub(1);
        let mut n = usize::from(b & max);
        if n < usize::from(max) {
            return Some(n);
        }
        for shift in [0, 7, 14, 21] {
            let (&b, rest) = self.0.split_first()?;
            self.0 = rest;
            n += usize::from(b & 127) << shift;
            if b < 128 {
                return Some(n);
            }
        }
        None
    }
    fn text(&mut self, h: &Huffman) -> Option<String> {
        let packed = self.0.first()? & 0x80 != 0;
        let n = self.number(7)?;
        let (data, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        let bytes = if packed {
            h.decode(data, MAX_LIST)?
        } else {
            data.to_vec()
        };
        Some(bytes.into_iter().map(char::from).collect())
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            table: VecDeque::new(),
            size: 0,
            max: TABLE,
            huffman: Huffman::new(),
        }
    }

    fn shrink(&mut self, max: usize) {
        while self.size > max {
            match self.table.pop_back() {
                Some((n, v)) => self.size -= n.chars().count() + v.chars().count() + 32,
                None => self.size = 0,
            }
        }
    }

    fn entry(&self, i: usize) -> Option<(String, String)> {
        if let Some((n, v)) = STATIC.get(i.checked_sub(1)?) {
            return Some(((*n).into(), (*v).into()));
        }
        self.table.get(i - 1 - STATIC.len()).cloned()
    }

    /// `None` if it is wrong: after that the table can no longer be trusted, and the connection has to be closed.
    pub fn decode(&mut self, block: &[u8]) -> Option<Vec<(String, String)>> {
        let mut input = Input(block);
        let (mut out, mut total) = (vec![], 0);
        while let Some(&b) = input.0.first() {
            let field = if b & 0x80 != 0 {
                let i = input.number(7)?;
                self.entry(i)?
            } else if b & 0xe0 == 0x20 {
                let n = input.number(5)?;
                if n > TABLE || !out.is_empty() {
                    return None;
                }
                self.max = n;
                self.shrink(n);
                continue;
            } else {
                let keep = b & 0x40 != 0;
                let i = input.number(if keep { 6 } else { 4 })?;
                let name = if i == 0 {
                    input.text(&self.huffman)?
                } else {
                    self.entry(i)?.0
                };
                let value = input.text(&self.huffman)?;
                if keep {
                    let size = name.chars().count() + value.chars().count() + 32;
                    self.shrink(self.max.saturating_sub(size));
                    if size <= self.max {
                        self.size += size;
                        self.table.push_front((name.clone(), value.clone()));
                    }
                }
                (name, value)
            };
            total += field.0.len() + field.1.len() + 32;
            if total > MAX_LIST {
                return None;
            }
            out.push(field);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    /// The examples of the appendix C.6 of the standard, that share one table of 256 bytes.
    #[test]
    fn examples_of_the_standard() {
        let mut d = Decoder::new();
        d.max = 256;
        let first = d
            .decode(&hex(
                "4882 6402 5885 aec3 771a 4b61 96d0 7abe 9410 54d4 44a8 2005 9504 0b81 66e0 82a6 2d1b ff6e
                 919d 29ad 1718 63c7 8f0b 97c8 e9ae 82ae 43d3",
            ))
            .unwrap();
        assert_eq!(first[0], (":status".into(), "302".into()));
        assert_eq!(first[2].1, "Mon, 21 Oct 2013 20:13:21 GMT");
        assert_eq!(first[3].1, "https://www.example.com");
        assert_eq!(d.size, 222);
        let second = d.decode(&hex("4883 640e ffc1 c0bf")).unwrap();
        assert_eq!(second[0].1, "307");
        assert_eq!(second[3].1, "https://www.example.com");
        let third = d
            .decode(&hex(
                "88c1 6196 d07a be94 1054 d444 a820 0595 040b 8166 e084 a62d 1bff c05a 839b d9ab 77ad 94e7
                 821d d7f2 e6c7 b335 dfdf cd5b 3960 d5af 2708 7f36 72c1 ab27 0fb5 291f 9587 3160 65c0 03ed
                 4ee5 b106 3d50 07",
            ))
            .unwrap();
        assert_eq!(
            third[5].1,
            "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1"
        );
        assert_eq!(d.size, 215);
    }

    #[test]
    fn there_and_back() {
        let mut out = vec![];
        let long = "x".repeat(500);
        let all = [
            (":method", "GET"),
            (":path", "/a?b"),
            ("cookie", "a=1"),
            ("x-mio", &long),
        ];
        all.iter().for_each(|(n, v)| encode(&mut out, n, v));
        let back = Decoder::new().decode(&out).unwrap();
        assert!(back.iter().map(|(a, b)| (a.as_str(), b.as_str())).eq(all));
        for n in 0..out.len() {
            let _ = Decoder::new().decode(&out[..n]);
        }
        assert!(Decoder::new().decode(&[0xff; 20]).is_none());
        assert!(Decoder::new().decode(&hex("be")).is_none());
    }
}
