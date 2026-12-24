//! WebSocket (RFC 6455), without extensions.
use crate::{Error, Result, conn, duplex::Duplex};
use base64::{Engine, prelude::BASE64_STANDARD};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    thread,
    time::Duration,
};

/// The biggest message, in either direction.
pub const MAX_MESSAGE: usize = 64 << 20;
/// How long the other side has to say goodbye.
const GOODBYE: Duration = Duration::from_secs(3);
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

const MORE: u8 = 0;
const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// What whoever has it wants.
pub enum Order {
    Send { text: bool, data: Arc<Vec<u8>> },
    Close { code: Option<u16>, reason: String },
}

/// What happens to it. After `Closed` there is nothing else.
#[derive(Debug, PartialEq)]
pub enum Said {
    Message {
        text: bool,
        data: Vec<u8>,
    },
    Sent(usize),
    Closed {
        code: u16,
        reason: String,
        clean: bool,
    },
}

pub struct Socket {
    pub protocol: String,
    wire: Duplex,
    early: Vec<u8>,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0; N];
    let r = SystemRandom::new().fill(&mut b);
    r.map(|()| b).map_err(|_| Error::Offline)
}

pub fn new_key() -> Result<String> {
    random::<16>().map(|b| BASE64_STANDARD.encode(b))
}

/// What a server that understands this answers to the key.
pub fn accept(key: &str) -> String {
    let all = format!("{key}{GUID}");
    BASE64_STANDARD.encode(digest::digest(
        &digest::SHA1_FOR_LEGACY_USE_ONLY,
        all.as_bytes(),
    ))
}

/// Those that a script, or a server, may give. The others only say why there was none.
pub fn is_real_code(c: u16) -> bool {
    matches!(c, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

/// What a program sends always goes masked: what is in the middle could take it for something else.
fn frame(kind: u8, last: bool, data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() + 14);
    out.push(kind | if last { 0x80 } else { 0 });
    match data.len() {
        n @ 0..126 => out.push(0x80 | n as u8),
        n @ 126..65536 => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    let mask = random::<4>()?;
    out.extend_from_slice(&mask);
    out.extend(data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
    Ok(out)
}

#[derive(Debug, PartialEq)]
enum Heard {
    Message { text: bool, data: Vec<u8> },
    Ping(Vec<u8>),
    Close(Option<u16>, String),
}

/// Reads frames, that come cut anywhere.
#[derive(Default)]
struct Parser {
    buffer: Vec<u8>,
    /// The message that is arriving, and whether it is text.
    message: Option<(bool, Vec<u8>)>,
}

impl Parser {
    /// The next thing that is whole. `Err` is the code that it has to be closed with.
    fn next(&mut self) -> std::result::Result<Option<Heard>, u16> {
        loop {
            let b = &self.buffer;
            let (Some(&first), Some(&second)) = (b.first(), b.get(1)) else {
                return Ok(None);
            };
            let (last, kind) = (first & 0x80 != 0, first & 15);
            // Nothing was agreed for the other bits, and a server does not mask.
            if first & 0x70 != 0 || second & 0x80 != 0 {
                return Err(1002);
            }
            let (len, start) = match second & 127 {
                126 => match b.get(2..4) {
                    Some(n) => (n.iter().fold(0, |a, b| a << 8 | u64::from(*b)), 4),
                    None => return Ok(None),
                },
                127 => match b.get(2..10) {
                    Some(n) => (n.iter().fold(0, |a, b| a << 8 | u64::from(*b)), 10),
                    None => return Ok(None),
                },
                n => (u64::from(n), 2),
            };
            let control = kind >= 8;
            if control && (!last || len > 125) {
                return Err(1002);
            }
            match (kind, &self.message) {
                (MORE, Some(_)) | (TEXT | BINARY, None) | (CLOSE | PING | PONG, _) => {}
                _ => return Err(1002),
            }
            let so_far = self.message.as_ref().map_or(0, |m| m.1.len());
            let len = usize::try_from(len).map_err(|_| 1009u16)?;
            if !control && so_far.saturating_add(len) > MAX_MESSAGE {
                return Err(1009);
            }
            let Some(data) = b.get(start..start + len) else {
                return Ok(None);
            };
            if control {
                let data = data.to_vec();
                self.buffer.drain(..start + len);
                match kind {
                    PING => return Ok(Some(Heard::Ping(data))),
                    CLOSE => return goodbye(&data).map(Some),
                    _ => continue,
                }
            }
            let message = self.message.get_or_insert((kind == TEXT, vec![]));
            message.1.extend_from_slice(data);
            self.buffer.drain(..start + len);
            if last && let Some((text, data)) = self.message.take() {
                if text && std::str::from_utf8(&data).is_err() {
                    return Err(1007);
                }
                return Ok(Some(Heard::Message { text, data }));
            }
        }
    }

    fn held(&self) -> usize {
        self.buffer.len() + self.message.as_ref().map_or(0, |m| m.1.len())
    }
}

fn goodbye(b: &[u8]) -> std::result::Result<Heard, u16> {
    if b.is_empty() {
        return Ok(Heard::Close(None, String::new()));
    }
    let (Some(code), Some(reason)) = (b.first_chunk::<2>(), b.get(2..)) else {
        return Err(1002);
    };
    let code = u16::from_be_bytes(*code);
    if !is_real_code(code) {
        return Err(1002);
    }
    let reason = std::str::from_utf8(reason).map_err(|_| 1007u16)?;
    Ok(Heard::Close(Some(code), reason.into()))
}

fn close_frame(code: Option<u16>, reason: &str) -> Result<Vec<u8>> {
    let mut b = vec![];
    if let Some(c) = code {
        b.extend_from_slice(&c.to_be_bytes());
        b.extend_from_slice(&reason.as_bytes()[..reason.len().min(123)]);
    }
    frame(CLOSE, true, &b)
}

/// Something that writes has ended, or the other side has said goodbye.
enum Turn {
    Order(Order),
    /// There is nobody left to give orders.
    Alone,
    Over,
}

impl Socket {
    pub(crate) fn new(protocol: String, c: conn::Connection) -> Result<Self> {
        let (wire, early) = Duplex::new(c)?;
        Ok(Self {
            protocol,
            wire,
            early,
        })
    }

    /// Until it closes. It takes orders in another thread, and this one is for what arrives: `say` can make it wait. When
    /// there is nobody to give orders, it closes. `room`: whether so many bytes of a message that has not ended fit.
    pub fn run(
        self,
        orders: Receiver<Order>,
        room: impl FnMut(usize) -> bool,
        say: impl Fn(Said) -> Result<()> + Send + Sync + 'static,
    ) {
        let Self { wire, early, .. } = self;
        let (wire, say) = (Arc::new(wire), Arc::new(say));
        let (tx, turns) = channel();
        let over = tx.clone();
        let passes = thread::Builder::new().name("socket-ordenes".into());
        let passes = passes.stack_size(128 << 10).spawn(move || {
            for o in orders {
                if tx.send(Turn::Order(o)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Turn::Alone);
        });
        let writes = thread::Builder::new().name("socket-envio".into());
        let (w, s) = (wire.clone(), say.clone());
        let writes = writes.stack_size(128 << 10).spawn(move || {
            write(&w, &turns, &*s);
            w.close();
        });
        let (code, reason, clean) = if passes.is_ok() && writes.is_ok() {
            read(&wire, early, room, &*say)
        } else {
            (1006, String::new(), false)
        };
        let _ = over.send(Turn::Over);
        wire.close();
        let _ = say(Said::Closed {
            code,
            reason,
            clean,
        });
    }
}

fn write(wire: &Duplex, turns: &Receiver<Turn>, say: &dyn Fn(Said) -> Result<()>) {
    for t in turns {
        let sent = match t {
            Turn::Order(Order::Send { text, data }) => {
                let kind = if text { TEXT } else { BINARY };
                let r = frame(kind, true, &data).and_then(|f| wire.send_waiting(&f));
                r.and_then(|()| say(Said::Sent(data.len())))
            }
            Turn::Order(Order::Close { code, reason }) => {
                let r = close_frame(code, &reason).and_then(|f| wire.send_waiting(&f));
                if r.is_ok() {
                    // What is asked from now on is no longer worth anything.
                    while !matches!(
                        turns.recv_timeout(GOODBYE),
                        Ok(Turn::Over | Turn::Alone)
                            | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected)
                    ) {}
                }
                return;
            }
            Turn::Alone => {
                let _ = close_frame(Some(1001), "").and_then(|f| wire.send(&f));
                return;
            }
            Turn::Over => return,
        };
        if sent.is_err() {
            return;
        }
    }
}

fn read(
    wire: &Duplex,
    early: Vec<u8>,
    mut room: impl FnMut(usize) -> bool,
    say: &dyn Fn(Said) -> Result<()>,
) -> (u16, String, bool) {
    let lost = (1006, String::new(), false);
    let mut p = Parser {
        buffer: early,
        message: None,
    };
    let mut raw = vec![0; 32 * 1024];
    loop {
        let bad = loop {
            match p.next() {
                Ok(None) => break None,
                Ok(Some(Heard::Message { text, data })) => {
                    if say(Said::Message { text, data }).is_err() {
                        return lost;
                    }
                }
                Ok(Some(Heard::Ping(data))) => {
                    if frame(PONG, true, &data)
                        .and_then(|f| wire.send(&f))
                        .is_err()
                    {
                        return lost;
                    }
                }
                Ok(Some(Heard::Close(code, reason))) => {
                    let _ = close_frame(code, "").and_then(|f| wire.send(&f));
                    return (code.unwrap_or(1005), reason, true);
                }
                Err(code) => break Some(code),
            }
        };
        let bad = bad.or_else(|| (!room(p.held())).then_some(1009));
        if let Some(code) = bad {
            let _ = close_frame(Some(code), "").and_then(|f| wire.send(&f));
            return lost;
        }
        if wire.read(&mut raw, &mut p.buffer).is_err() {
            return lost;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Reads it in pieces of `n`, until something is wrong.
    pub fn read_in(b: &[u8], n: usize) -> usize {
        let (mut p, mut all) = (Parser::default(), 0);
        for part in b.chunks(n.max(1)) {
            p.buffer.extend_from_slice(part);
            loop {
                match p.next() {
                    Ok(Some(_)) => all += 1,
                    Ok(None) => break,
                    Err(_) => return all,
                }
            }
        }
        all
    }

    fn all(b: &[u8], n: usize) -> std::result::Result<Vec<Heard>, u16> {
        let (mut p, mut out) = (Parser::default(), vec![]);
        for part in b.chunks(n) {
            p.buffer.extend_from_slice(part);
            while let Some(h) = p.next()? {
                out.push(h);
            }
        }
        Ok(out)
    }

    #[test]
    fn the_example_of_the_standard() {
        let a = accept("dGhlIHNhbXBsZSBub25jZQ==");
        assert_eq!(a, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn frames() {
        // In three pieces, with a ping in the middle; then binary, and the goodbye.
        let b = b"\x01\x02ho\x89\x01!\x00\x01l\x80\x01a\x82\x7e\x00\x80";
        let b = [&b[..], &[7; 128], b"\x8a\x00\x88\x05\x03\xe8fin"].concat();
        let want = vec![
            Heard::Ping(b"!".into()),
            Heard::Message {
                text: true,
                data: b"hola".into(),
            },
            Heard::Message {
                text: false,
                data: vec![7; 128],
            },
            Heard::Close(Some(1000), "fin".into()),
        ];
        for n in 1..b.len() {
            assert_eq!(all(&b, n).as_ref(), Ok(&want));
        }
    }

    #[test]
    fn what_a_server_cannot_say() {
        for (b, code) in [
            (&b"\xc1\x00"[..], 1002),      // Bits that mean nothing.
            (b"\x81\x81aaaab", 1002),      // Masked.
            (b"\x80\x01a", 1002),          // It goes on from nothing.
            (b"\x01\x01a\x81\x01b", 1002), // Another begins before the end.
            (b"\x83\x00", 1002),           // It does not exist.
            (b"\x09\x00", 1002),           // A ping in pieces.
            (b"\x89\x7e\x00\x80", 1002),   // Too long.
            (b"\x81\x02\xc3\x28", 1007),   // It is not text.
            (b"\x88\x01a", 1002),
            (b"\x88\x02\x03\xed", 1002), // 1005 is not said.
            (b"\x82\x7f\xff\xff\xff\xff\xff\xff\xff\xff", 1009),
            (b"\x82\x7f\0\0\0\0\x04\0\0\x01", 1009),
        ] {
            assert_eq!(all(b, 100), Err(code), "{b:x?}");
        }
    }

    #[test]
    fn what_is_sent_is_masked() {
        for n in [0, 125, 126, 65535, 65536] {
            let data = vec![b'a'; n];
            let mut f = frame(TEXT, true, &data).unwrap();
            assert!(f[1] & 0x80 != 0);
            let start = f.len() - n;
            let mask: Vec<u8> = f.drain(start - 4..start).collect();
            f[1] &= 127;
            let at = f.len() - n;
            f[at..]
                .iter_mut()
                .zip(mask.iter().cycle())
                .for_each(|(b, m)| *b ^= m);
            let want = vec![Heard::Message { text: true, data }];
            assert_eq!(all(&f, 9999), Ok(want));
        }
    }
}
