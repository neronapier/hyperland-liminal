//! HTTP/1.1 (RFC 9112), strict where being loose is dangerous: two lengths, or a length and pieces.
use crate::{Error, Headers, Result, conn};
use std::io::{self, BufRead, Read, Write};

const MAX_LINE: usize = 64 * 1024;
const MAX_HEAD: usize = 256 * 1024;
const MAX_HEADERS: usize = 256;

pub const LAST_CHUNK: &[u8] = b"\r\n0\r\n\r\n";

pub struct Head {
    pub status: u16,
    pub text: String,
    pub headers: Headers,
    keep: bool,
}

pub fn write_request(
    w: &mut impl Write,
    method: &str,
    target: &str,
    headers: &Headers,
    body: &[u8],
) -> io::Result<()> {
    let mut out = format!("{method} {target} HTTP/1.1\r\n").into_bytes();
    for (n, v) in &headers.0 {
        out.extend_from_slice(n.as_bytes());
        out.extend_from_slice(b": ");
        // Back to the bytes they came from: each character is one.
        out.extend(v.chars().map(|c| u8::try_from(c).unwrap_or(b'?')));
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    // Together, so that a small request goes in one packet.
    if body.len() < 16 * 1024 {
        out.extend_from_slice(body);
        w.write_all(&out)?;
    } else {
        w.write_all(&out)?;
        w.write_all(body)?;
    }
    w.flush()
}

fn line(r: &mut impl BufRead, left: &mut usize) -> io::Result<Option<String>> {
    let mut out = vec![];
    let max = MAX_LINE.min(*left) as u64;
    let n = r.take(max).read_until(b'\n', &mut out)?;
    *left -= n;
    if n == 0 {
        return Ok(None);
    }
    if out.pop() != Some(b'\n') {
        return Err(conn::wrap(if n as u64 == max {
            Error::TooBig
        } else {
            Error::ConnectionLost
        }));
    }
    if out.last() == Some(&b'\r') {
        out.pop();
    }
    Ok(Some(out.into_iter().map(char::from).collect()))
}

/// `Ok(None)`: closed without saying anything, as an idle connection does.
pub fn read_head(r: &mut impl BufRead) -> io::Result<Option<Head>> {
    let bad = || conn::wrap(Error::Protocol);
    for _ in 0..16 {
        let mut left = MAX_HEAD;
        let Some(first) = line(r, &mut left)? else {
            return Ok(None);
        };
        let mut words = first.splitn(3, ' ');
        let version = words.next().unwrap_or_default();
        if !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
            return Err(bad());
        }
        let code = words.next().unwrap_or_default();
        let status: u16 = code.parse().map_err(|_| bad())?;
        if code.len() != 3 || status < 100 {
            return Err(bad());
        }
        let text = words.next().unwrap_or_default().trim().to_string();
        let mut headers = Headers::default();
        loop {
            let l = line(r, &mut left)?.ok_or_else(|| conn::wrap(Error::ConnectionLost))?;
            if l.is_empty() {
                break;
            }
            if l.starts_with([' ', '\t']) {
                let (_, v) = headers.0.last_mut().ok_or_else(bad)?;
                v.push(' ');
                v.push_str(l.trim());
                continue;
            }
            let Some((n, v)) = l.split_once(':') else {
                continue;
            };
            if !crate::types::is_token(n) || v.contains('\0') {
                return Err(bad());
            }
            if headers.0.len() >= MAX_HEADERS {
                return Err(conn::wrap(Error::TooBig));
            }
            headers.add(n, v.trim_matches([' ', '\t']));
        }
        if (100..200).contains(&status) && status != 101 {
            continue;
        }
        let keep = if version == "HTTP/1.1" {
            !headers.has_token("connection", "close")
        } else {
            headers.has_token("connection", "keep-alive")
        };
        return Ok(Some(Head {
            status,
            text,
            headers,
            keep,
        }));
    }
    Err(bad())
}

#[derive(Debug)]
enum Length {
    Fixed(u64),
    /// Left of this piece. The first one has not been read yet if `true`.
    Chunked(u64, bool),
    UntilClose,
    Done,
}

/// The body of a response, without its framing. It does not read a byte beyond its end.
#[derive(Debug)]
pub struct Framing {
    length: Length,
    pub reusable: bool,
}

impl Framing {
    pub fn new(method: &str, head: &Head) -> Result<Self> {
        let encodings: Vec<String> = head
            .headers
            .all("transfer-encoding")
            .flat_map(|v| v.split(','))
            .map(|t| t.trim().to_ascii_lowercase())
            .collect();
        let mut lengths = head
            .headers
            .all("content-length")
            .flat_map(|v| v.split(','))
            .map(str::trim);
        let mut reusable = head.keep;
        let length = if method == "HEAD" || matches!(head.status, 204 | 304 | 101) {
            Length::Done
        } else if !encodings.is_empty() {
            if encodings != ["chunked"] {
                return Err(Error::Protocol);
            }
            // With both, someone in the middle may see another message: the connection is not used again.
            reusable &= lengths.next().is_none();
            Length::Chunked(0, true)
        } else if let Some(n) = lengths.next() {
            if !n.bytes().all(|b| b.is_ascii_digit()) || lengths.any(|m| m != n) {
                return Err(Error::Protocol);
            }
            match n.parse().map_err(|_| Error::Protocol)? {
                0 => Length::Done,
                n => Length::Fixed(n),
            }
        } else {
            reusable = false;
            Length::UntilClose
        };
        Ok(Self { length, reusable })
    }

    /// Between pieces, if the end is already in `buffered`: then the connection is free without reading any more.
    pub fn finish(&mut self, buffered: &[u8]) -> bool {
        let end =
            matches!(self.length, Length::Chunked(0, false)) && buffered.starts_with(LAST_CHUNK);
        if end {
            self.length = Length::Done;
        }
        end
    }

    pub fn is_done(&self) -> bool {
        matches!(self.length, Length::Done)
    }

    pub fn read(&mut self, r: &mut impl BufRead, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let lost = || conn::wrap(Error::ConnectionLost);
        let bad = || conn::wrap(Error::Protocol);
        if let Length::Chunked(0, first) = self.length {
            let mut left = 4096;
            if !first && !line(r, &mut left)?.ok_or_else(lost)?.is_empty() {
                return Err(bad());
            }
            let l = line(r, &mut left)?.ok_or_else(lost)?;
            let size = l.split(';').next().unwrap_or_default().trim();
            if size.is_empty() || size.len() > 15 || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad());
            }
            let size = u64::from_str_radix(size, 16).map_err(|_| bad())?;
            if size == 0 {
                let mut left = MAX_LINE;
                while !line(r, &mut left)?.ok_or_else(lost)?.is_empty() {}
                self.length = Length::Done;
            } else {
                self.length = Length::Chunked(size, false);
            }
        }
        let left = match self.length {
            Length::Done => return Ok(0),
            Length::Fixed(n) | Length::Chunked(n, _) => n,
            Length::UntilClose => u64::MAX,
        };
        let max = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        let n = r.read(&mut buf[..max])?;
        match &mut self.length {
            Length::UntilClose if n == 0 => self.length = Length::Done,
            Length::Fixed(_) | Length::Chunked(..) if n == 0 => return Err(lost()),
            Length::Fixed(l) => {
                *l -= n as u64;
                if *l == 0 {
                    self.length = Length::Done;
                }
            }
            Length::Chunked(l, _) => *l -= n as u64,
            _ => {}
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> std::result::Result<(u16, String, bool), Error> {
        let mut r = io::BufReader::with_capacity(3, text.as_bytes());
        let h = read_head(&mut r)
            .map_err(|e| conn::unwrap(&e))?
            .ok_or(Error::ConnectionLost)?;
        let mut f = Framing::new("GET", &h)?;
        let (mut out, mut buf) = (vec![], [0; 7]);
        loop {
            match f.read(&mut r, &mut buf).map_err(|e| conn::unwrap(&e))? {
                0 => break,
                n => out.extend_from_slice(&buf[..n]),
            }
        }
        Ok((h.status, String::from_utf8_lossy(&out).into(), f.reusable))
    }

    #[test]
    fn messages() {
        let ok = |s: &str, reusable| Ok((200, s.to_string(), reusable));
        let h = "HTTP/1.1 200 OK\r\n";
        assert_eq!(
            all(&format!("{h}Content-Length: 4\r\n\r\nholaX")),
            ok("hola", true)
        );
        let pieces = "4;x=1\r\nhola\r\nA\r\n, que tal!\r\n0\r\nX: y\r\n\r\n";
        assert_eq!(
            all(&format!("{h}Transfer-Encoding: chunked\r\n\r\n{pieces}")),
            ok("hola, que tal!", true)
        );
        assert_eq!(
            all(&format!("{h}\r\nhasta el final")),
            ok("hasta el final", false)
        );
        assert_eq!(
            all(&format!(
                "HTTP/1.1 103 x\r\nA: b\r\n\r\n{h}Content-Length: 0\r\n\r\n"
            )),
            ok("", true)
        );
        assert_eq!(
            all("HTTP/1.0 200 OK\nContent-Length: 1\n\nx"),
            ok("x", false)
        );
    }

    #[test]
    fn malformed() {
        let h = "HTTP/1.1 200 OK\r\n";
        for (t, e) in [
            ("SSH-2.0-x\r\n\r\n".into(), Error::Protocol),
            (
                format!("{h}Content-Length: 4\r\nContent-Length: 5\r\n\r\nhola"),
                Error::Protocol,
            ),
            (
                format!("{h}Content-Length: +4\r\n\r\nhola"),
                Error::Protocol,
            ),
            (
                format!("{h}Content-Length: 9\r\n\r\nhola"),
                Error::ConnectionLost,
            ),
            (
                format!("{h}Transfer-Encoding: chunked\r\n\r\nzz\r\n"),
                Error::Protocol,
            ),
            (
                format!("{h}Transfer-Encoding: chunked\r\n\r\n4\r\nholaMAL\r\n"),
                Error::Protocol,
            ),
            (format!("{h}X: {}", "a".repeat(MAX_LINE)), Error::TooBig),
            (format!("{h}{}\r\n", "X: y\r\n".repeat(300)), Error::TooBig),
            (format!("{h}X y: z\r\n\r\n"), Error::Protocol),
        ] {
            assert_eq!(all(&t), Err(e), "{t:.80}");
        }
        assert!(all(&"HTTP/1.1 100 x\r\n\r\n".repeat(50)).is_err());
    }
}
