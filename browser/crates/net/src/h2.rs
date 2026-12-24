//! HTTP/2 (RFC 9113): many requests over one connection. A thread reads; those who ask, write.
use crate::{
    Error, Headers, Result, Security,
    conn::{self, Limits, Stream, lock},
    duplex::Duplex,
    hpack,
};
use std::{
    collections::HashMap,
    io::{self, Read},
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// What each answer can have on its way without anyone having read it.
const STREAM_WINDOW: u32 = 1 << 20;
const CONNECTION_WINDOW: u32 = 8 << 20;
const MAX_FRAME: usize = 16 * 1024;
const MAX_HEADERS: usize = 256 * 1024;
const TICK: Duration = Duration::from_millis(100);

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RESET: u8 = 3;
const SETTINGS: u8 = 4;
const PUSH: u8 = 5;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const WINDOW: u8 = 8;
const CONTINUATION: u8 = 9;

#[derive(Default)]
struct Answer {
    head: Option<(u16, Headers)>,
    data: Vec<u8>,
    ended: bool,
    failed: Option<Error>,
    /// How much can still be sent to the other side.
    send: i64,
}

struct State {
    answers: HashMap<u32, Answer>,
    next: u32,
    initial: i64,
    send: i64,
    max_frame: usize,
    max_streams: usize,
    closed: Option<Error>,
}

struct Shared {
    wire: Duplex,
    state: Mutex<State>,
    changed: Condvar,
}

/// When the last one goes, the connection is closed.
pub struct Connection {
    shared: Arc<Shared>,
    pub security: Option<Arc<Security>>,
    pub used: Mutex<Instant>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.shared.wire.close();
    }
}

fn frame(kind: u8, flags: u8, stream: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(9 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    out.extend_from_slice(&[kind, flags]);
    out.extend_from_slice(&stream.to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn window(stream: u32, n: usize) -> Vec<u8> {
    frame(WINDOW, 0, stream, &(n as u32).to_be_bytes())
}

impl Shared {
    fn fail(&self, e: Error) {
        lock(&self.state).closed.get_or_insert(e);
        self.changed.notify_all();
        self.wire.close();
    }

    fn send(&self, bytes: &[u8]) {
        if let Err(e) = self.wire.send(bytes) {
            self.fail(e);
        }
    }

    /// Until the connection closes. It sleeps while nothing comes.
    fn read_forever(&self, mut buffer: Vec<u8>) -> Error {
        let mut decoder = hpack::Decoder::new();
        let mut open: Option<(u32, bool, Vec<u8>)> = None;
        let mut raw = vec![0; 32 * 1024];
        loop {
            let mut at = 0;
            while let Some((kind, flags, stream, body)) = next_frame(&buffer[at..]) {
                if body.len() > MAX_FRAME {
                    return Error::Protocol;
                }
                at += 9 + body.len();
                if let Err(e) = self.take(kind, flags, stream, body, &mut decoder, &mut open) {
                    return e;
                }
            }
            buffer.drain(..at);
            let bad = buffer.len() >= 9
                && u32::from_be_bytes([0, buffer[0], buffer[1], buffer[2]]) as usize > MAX_FRAME;
            if bad {
                return Error::Protocol;
            }
            if let Err(e) = self.wire.read(&mut raw, &mut buffer) {
                return e;
            }
        }
    }

    fn take(
        &self,
        kind: u8,
        flags: u8,
        stream: u32,
        body: &[u8],
        decoder: &mut hpack::Decoder,
        open: &mut Option<(u32, bool, Vec<u8>)>,
    ) -> Result<()> {
        // The pieces of some headers cannot have anything in between.
        if open.is_some() != (kind == CONTINUATION) {
            return Err(Error::Protocol);
        }
        let unpad = |body: &[u8], extra: usize| -> Result<Vec<u8>> {
            let (pad, rest) = if flags & 8 != 0 {
                let (p, r) = body.split_first().ok_or(Error::Protocol)?;
                (usize::from(*p), r)
            } else {
                (0, body)
            };
            let rest = rest.get(extra..).ok_or(Error::Protocol)?;
            let end = rest.len().checked_sub(pad).ok_or(Error::Protocol)?;
            Ok(rest[..end].to_vec())
        };
        let number = |b: &[u8]| -> Result<u32> {
            let b: [u8; 4] = b
                .get(..4)
                .and_then(|b| b.try_into().ok())
                .ok_or(Error::Protocol)?;
            Ok(u32::from_be_bytes(b) & 0x7fff_ffff)
        };
        match kind {
            DATA => {
                let data = unpad(body, 0)?;
                let mut unread = body.len();
                {
                    let mut s = lock(&self.state);
                    if stream == 0 || stream >= s.next {
                        return Err(Error::Protocol);
                    }
                    if let Some(a) = s.answers.get_mut(&stream) {
                        if a.head.is_none() || a.ended {
                            return Err(Error::Protocol);
                        }
                        unread -= data.len();
                        a.data.extend(data);
                        a.ended |= flags & 1 != 0;
                        if a.data.len() > STREAM_WINDOW as usize {
                            return Err(Error::Protocol);
                        }
                    }
                }
                self.changed.notify_all();
                // What nobody is going to read has to be given back here.
                if unread > 0 {
                    self.send(&window(0, unread));
                }
            }
            HEADERS => {
                let block = unpad(body, if flags & 0x20 != 0 { 5 } else { 0 })?;
                let end = flags & 1 != 0;
                if flags & 4 != 0 {
                    self.headers(stream, end, &block, decoder)?;
                } else {
                    *open = Some((stream, end, block));
                }
            }
            CONTINUATION => {
                let Some((id, end, mut block)) = open.take() else {
                    return Err(Error::Protocol);
                };
                block.extend_from_slice(body);
                if id != stream || body.is_empty() || block.len() > MAX_HEADERS {
                    return Err(Error::Protocol);
                }
                if flags & 4 != 0 {
                    self.headers(stream, end, &block, decoder)?;
                } else {
                    *open = Some((id, end, block));
                }
            }
            RESET => {
                let code = number(body)?;
                if let Some(a) = lock(&self.state).answers.get_mut(&stream) {
                    a.failed.get_or_insert(match code {
                        // Refused before doing anything, or finished without needing the rest of the request.
                        7 => Error::ConnectionLost,
                        0 if a.ended => return Ok(()),
                        _ => Error::Protocol,
                    });
                }
                self.changed.notify_all();
            }
            SETTINGS if flags & 1 == 0 => {
                let mut s = lock(&self.state);
                for e in body.as_chunks::<6>().0 {
                    let v = u32::from_be_bytes([e[2], e[3], e[4], e[5]]);
                    match u16::from_be_bytes([e[0], e[1]]) {
                        3 => s.max_streams = v as usize,
                        4 => {
                            let v = i64::from(v);
                            if v > 0x7fff_ffff {
                                return Err(Error::Protocol);
                            }
                            let change = v - s.initial;
                            s.initial = v;
                            s.answers.values_mut().for_each(|a| a.send += change);
                        }
                        5 => s.max_frame = (v as usize).clamp(MAX_FRAME, 1 << 20),
                        _ => {}
                    }
                }
                drop(s);
                self.changed.notify_all();
                self.send(&frame(SETTINGS, 1, 0, &[]));
            }
            PUSH => return Err(Error::Protocol),
            PING if flags & 1 == 0 && body.len() == 8 => self.send(&frame(PING, 1, 0, body)),
            GOAWAY => {
                let last = number(body)?;
                self.wire.retire();
                for (id, a) in &mut lock(&self.state).answers {
                    if *id > last {
                        a.failed.get_or_insert(Error::ConnectionLost);
                    }
                }
                self.changed.notify_all();
            }
            WINDOW => {
                let n = i64::from(number(body)?);
                let mut s = lock(&self.state);
                if stream == 0 {
                    s.send += n;
                    if s.send > 0x7fff_ffff {
                        return Err(Error::Protocol);
                    }
                } else if let Some(a) = s.answers.get_mut(&stream) {
                    a.send += n;
                }
                drop(s);
                self.changed.notify_all();
            }
            _ => {}
        }
        Ok(())
    }

    fn headers(&self, stream: u32, end: bool, block: &[u8], d: &mut hpack::Decoder) -> Result<()> {
        // Even if nobody waits for it: the table has to stay the same as that of the other side.
        let fields = d.decode(block).ok_or(Error::Protocol)?;
        let mut s = lock(&self.state);
        let Some(a) = s.answers.get_mut(&stream) else {
            return Ok(());
        };
        if a.head.is_none() {
            let status = fields
                .iter()
                .find(|(n, _)| n == ":status")
                .and_then(|(_, v)| v.parse::<u16>().ok());
            let Some(status) = status else {
                a.failed = Some(Error::Protocol);
                self.changed.notify_all();
                return Ok(());
            };
            if status >= 200 {
                let list = fields
                    .into_iter()
                    .filter(|(n, v)| crate::types::is_token(n) && !v.contains(['\0', '\r', '\n']))
                    .collect();
                a.head = Some((status, Headers(list)));
            }
        }
        a.ended |= end;
        self.changed.notify_all();
        Ok(())
    }

    fn wait<'a>(
        &'a self,
        s: std::sync::MutexGuard<'a, State>,
        limits: &Limits,
        since: Instant,
    ) -> Result<std::sync::MutexGuard<'a, State>> {
        limits.check(since)?;
        if let Some(e) = &s.closed {
            return Err(e.clone());
        }
        Ok(self
            .changed
            .wait_timeout(s, TICK)
            .unwrap_or_else(PoisonError::into_inner)
            .0)
    }
}

fn next_frame(b: &[u8]) -> Option<(u8, u8, u32, &[u8])> {
    let h = b.get(..9)?;
    let n = u32::from_be_bytes([0, h[0], h[1], h[2]]) as usize;
    let stream = u32::from_be_bytes([h[5], h[6], h[7], h[8]]) & 0x7fff_ffff;
    Some((h[3], h[4], stream, b.get(9..9 + n)?))
}

impl Connection {
    pub fn start(c: conn::Connection) -> Result<Arc<Self>> {
        if !matches!(c.stream.get_ref(), Stream::Tls(_)) {
            return Err(Error::Protocol);
        }
        let security = c.security.clone();
        let (wire, early) = Duplex::new(c)?;
        let shared = Arc::new(Shared {
            wire,
            state: Mutex::new(State {
                answers: HashMap::new(),
                next: 1,
                initial: 65_535,
                send: 65_535,
                max_frame: MAX_FRAME,
                max_streams: 100,
                closed: None,
            }),
            changed: Condvar::new(),
        });
        let mut hello = PREFACE.to_vec();
        let mut settings = vec![];
        for (k, v) in [(2u16, 0u32), (4, STREAM_WINDOW), (6, MAX_HEADERS as u32)] {
            settings.extend_from_slice(&k.to_be_bytes());
            settings.extend_from_slice(&v.to_be_bytes());
        }
        hello.extend(frame(SETTINGS, 0, 0, &settings));
        hello.extend(window(0, (CONNECTION_WINDOW - 65_535) as usize));
        shared.send(&hello);
        let reader = shared.clone();
        thread::Builder::new()
            .name("http2".into())
            .spawn(move || {
                let e = reader.read_forever(early);
                reader.fail(e);
            })
            .map_err(|_| Error::Offline)?;
        Ok(Arc::new(Self {
            shared,
            security,
            used: Mutex::new(Instant::now()),
        }))
    }

    pub fn is_open(&self) -> bool {
        self.shared.wire.is_open()
    }

    pub fn is_idle(&self) -> bool {
        lock(&self.shared.state).answers.is_empty()
    }

    /// `target` is the path; `headers` can be those of HTTP/1.1.
    pub fn request(
        self: &Arc<Self>,
        method: &str,
        authority: &str,
        target: &str,
        headers: &Headers,
        body: &[u8],
        limits: &Limits,
    ) -> Result<(u16, Headers, Incoming)> {
        *lock(&self.used) = Instant::now();
        let mut block = vec![];
        hpack::encode(&mut block, ":method", method);
        hpack::encode(&mut block, ":scheme", "https");
        hpack::encode(&mut block, ":authority", authority);
        hpack::encode(&mut block, ":path", target);
        for (n, v) in &headers.0 {
            let n = n.to_ascii_lowercase();
            if !matches!(
                n.as_str(),
                "host" | "connection" | "keep-alive" | "transfer-encoding" | "upgrade"
            ) {
                hpack::encode(&mut block, &n, v);
            }
        }
        let shared = &self.shared;
        let start = Instant::now();
        let mut s = lock(&shared.state);
        while s.answers.len() >= s.max_streams.max(1) {
            s = shared.wait(s, limits, start)?;
        }
        if !self.is_open() || s.next > 0x7fff_0000 {
            return Err(Error::ConnectionLost);
        }
        let id = s.next;
        s.next += 2;
        let send = s.initial;
        s.answers.insert(
            id,
            Answer {
                send,
                ..Answer::default()
            },
        );
        let mut out = vec![];
        let end = u8::from(body.is_empty());
        let mut parts = block.chunks(MAX_FRAME).enumerate().peekable();
        while let Some((i, p)) = parts.next() {
            let last = if parts.peek().is_none() { 4 } else { 0 };
            out.extend(if i == 0 {
                frame(HEADERS, end | last, id, p)
            } else {
                frame(CONTINUATION, last, id, p)
            });
        }
        // Left there without letting go of the state: the numbers have to go out in order.
        shared.wire.leave(&out);
        drop(s);
        shared.send(&[]);
        let mut incoming = Incoming {
            connection: self.clone(),
            id,
            limits: limits.clone(),
            unread: 0,
            finished: false,
        };
        incoming.upload(body)?;
        let start = Instant::now();
        let mut s = lock(&shared.state);
        loop {
            let a = s.answers.get_mut(&id).ok_or(Error::ConnectionLost)?;
            if let Some((status, headers)) = &a.head {
                let r = (*status, headers.clone());
                drop(s);
                return Ok((r.0, r.1, incoming));
            }
            if let Some(e) = &a.failed {
                return Err(e.clone());
            }
            s = shared.wait(s, limits, start)?;
        }
    }
}

/// The body of an answer.
pub struct Incoming {
    connection: Arc<Connection>,
    id: u32,
    limits: Limits,
    unread: usize,
    finished: bool,
}

impl Incoming {
    fn upload(&mut self, mut body: &[u8]) -> Result<()> {
        let shared = &self.connection.shared;
        while !body.is_empty() {
            let start = Instant::now();
            let mut s = lock(&shared.state);
            let n = loop {
                let max = s.max_frame;
                let total = s.send;
                let a = s.answers.get_mut(&self.id).ok_or(Error::ConnectionLost)?;
                // It has already answered, or does not want the rest.
                if a.ended || a.failed.is_some() {
                    return Ok(());
                }
                let n = a.send.min(total).min(max as i64).min(body.len() as i64);
                if n > 0 {
                    a.send -= n;
                    s.send -= n;
                    break n as usize;
                }
                s = shared.wait(s, &self.limits, start)?;
            };
            drop(s);
            let (now, later) = body.split_at(n);
            body = later;
            shared.send(&frame(DATA, u8::from(body.is_empty()), self.id, now));
        }
        Ok(())
    }
}

impl Read for Incoming {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.finished || buf.is_empty() {
            return Ok(0);
        }
        let shared = &self.connection.shared;
        let start = Instant::now();
        let mut s = lock(&shared.state);
        let (n, ended) = loop {
            let a = s
                .answers
                .get_mut(&self.id)
                .ok_or_else(|| conn::wrap(Error::ConnectionLost))?;
            if !a.data.is_empty() {
                let n = a.data.len().min(buf.len());
                buf[..n].copy_from_slice(&a.data[..n]);
                a.data.drain(..n);
                break (n, a.ended);
            }
            if a.ended {
                self.finished = true;
                break (0, true);
            }
            if let Some(e) = &a.failed {
                return Err(conn::wrap(e.clone()));
            }
            s = shared.wait(s, &self.limits, start).map_err(conn::wrap)?;
        };
        drop(s);
        self.unread += n;
        if self.unread >= STREAM_WINDOW as usize / 4 || (ended && self.unread > 0) {
            let mut out = window(0, self.unread);
            if !ended {
                out.extend(window(self.id, self.unread));
            }
            self.unread = 0;
            shared.send(&out);
        }
        Ok(n)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let shared = &self.connection.shared;
        let old = lock(&shared.state).answers.remove(&self.id);
        shared.changed.notify_all();
        let Some(a) = old else { return };
        let back = self.unread + a.data.len();
        let mut out = vec![];
        if back > 0 {
            out.extend(window(0, back));
        }
        if !a.ended && a.failed.is_none() {
            out.extend(frame(RESET, 0, self.id, &8u32.to_be_bytes()));
        }
        if !out.is_empty() && self.connection.is_open() {
            shared.send(&out);
        }
    }
}
