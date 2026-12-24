//! `Content-Encoding`. All the decoders are written in Rust.
use crate::{Error, Headers, Result, conn};
use std::{
    any::Any,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    sync::Arc,
    time::Duration,
};

pub const ACCEPTED: &str = "gzip, deflate, br, zstd";

/// zstd says how much memory it wants: no more than browsers have agreed on (RFC 9659).
const MAX_WINDOW: u64 = 8 * 1024 * 1024;

struct Lazy<F, R> {
    /// The decoder is made when there is something to read: an empty body has no header to look at.
    make: Option<(F, R)>,
    made: Option<Box<dyn Read + Send>>,
}

impl<F, R> Read for Lazy<F, R>
where
    F: FnOnce(BufReader<R>) -> io::Result<Box<dyn Read + Send>>,
    R: Read + Send,
{
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some((make, inner)) = self.make.take() {
            let mut inner = BufReader::new(inner);
            if !inner.fill_buf()?.is_empty() {
                self.made = Some(make(inner)?);
            }
        }
        match &mut self.made {
            Some(d) => d.read(buf).map_err(|e| {
                // What comes from below keeps its reason; the rest is a body that is not what it says.
                if e.get_ref().is_some_and(|e| e.is::<Error>()) {
                    e
                } else if e.kind() == io::ErrorKind::UnexpectedEof {
                    conn::wrap(Error::ConnectionLost)
                } else {
                    conn::wrap(Error::Protocol)
                }
            }),
            None => Ok(0),
        }
    }
}

fn lazy<R: Read + Send + 'static>(
    inner: R,
    make: impl FnOnce(BufReader<R>) -> io::Result<Box<dyn Read + Send>> + Send + 'static,
) -> Box<dyn Read + Send> {
    Box::new(Lazy {
        make: Some((make, inner)),
        made: None,
    })
}

/// What a body is wrapped in, from the outside in. Each letter is one of `ACCEPTED`.
fn wrappings(headers: &Headers) -> Result<Vec<u8>> {
    let names: Vec<u8> = headers
        .all("content-encoding")
        .flat_map(|v| v.split(','))
        .map(|n| n.trim().to_ascii_lowercase())
        .filter(|n| !n.is_empty() && n != "identity")
        .map(|n| match n.as_str() {
            "gzip" | "x-gzip" => Ok(b'g'),
            "deflate" => Ok(b'd'),
            "br" => Ok(b'b'),
            "zstd" => Ok(b'z'),
            _ => Err(Error::Protocol),
        })
        .collect::<Result<_>>()?;
    if names.len() > MAX_WRAPPINGS {
        return Err(Error::Protocol);
    }
    Ok(names)
}
const MAX_WRAPPINGS: usize = 4;

fn unwrapped(names: &[u8], mut body: Box<dyn Read + Send>) -> Result<Box<dyn Read + Send>> {
    for n in names.iter().rev() {
        body = match n {
            b'g' => lazy(body, |r| {
                Ok(Box::new(flate2::bufread::MultiGzDecoder::new(r)))
            }),
            b'd' => lazy(body, |mut r| {
                // It should be zlib, but some servers send it bare.
                let zlib = r
                    .fill_buf()?
                    .first()
                    .is_some_and(|b| b & 0x0f == 8 && b >> 4 <= 7);
                Ok(if zlib {
                    Box::new(flate2::bufread::ZlibDecoder::new(r))
                } else {
                    Box::new(flate2::bufread::DeflateDecoder::new(r))
                })
            }),
            b'b' => lazy(body, |r| {
                Ok(Box::new(brotli_decompressor::Decompressor::new(r, 8192)))
            }),
            b'z' => lazy(body, |r| {
                let mut d = ruzstd::decoding::FrameDecoder::new();
                d.set_max_window_size(MAX_WINDOW);
                ruzstd::decoding::StreamingDecoder::new_with_decoder(r, d)
                    .map(|d| Box::new(d) as Box<dyn Read + Send>)
                    .map_err(|_| conn::wrap(Error::Protocol))
            }),
            _ => return Err(Error::Protocol),
        };
    }
    Ok(body)
}

/// Where bodies are opened: a process that can do nothing else.
pub trait Unpack: Send + Sync {
    /// The other end of a `serve`, among those of `site`: who sends a body can only spoil those of its own. What comes
    /// with it is kept until the body ends.
    fn open(&self, site: &str) -> io::Result<(UnixStream, Box<dyn Any + Send>)>;
}

pub fn decoder(
    headers: &Headers,
    body: Box<dyn Read + Send>,
    outside: Option<Arc<dyn Unpack>>,
    site: &str,
) -> Result<Box<dyn Read + Send>> {
    let names = wrappings(headers)?;
    let Some(outside) = outside.filter(|_| !names.is_empty()) else {
        return unwrapped(&names, body);
    };
    Ok(Box::new(Outside {
        body: BufReader::with_capacity(PIECE, body),
        start: Some((names, outside, site.into())),
        socket: None,
        left: 0,
        given: false,
        done: false,
    }))
}

/// Of a body, packed or not, in one message.
const PIECE: usize = 64 << 10;
/// What it can take to open one piece.
const PATIENCE: Duration = Duration::from_secs(20);

// The conversation has turns, so that neither waits for the other for ever: what opens the body only says one of these,
// and it is only given more when it asks. Here nothing of the body is looked at.
const MORE: u8 = 0;
const DATA: u8 = 1;
const END: u8 = 2;
const CUT: u8 = 3;
const BAD: u8 = 4;

struct Outside {
    body: BufReader<Box<dyn Read + Send>>,
    /// Nothing is opened until there is something to give: the head of an answer does not wait for its body.
    start: Option<(Vec<u8>, Arc<dyn Unpack>, String)>,
    socket: Option<(UnixStream, Box<dyn Any + Send>)>,
    /// Of the piece that is being read.
    left: usize,
    /// It already knows that there is no more.
    given: bool,
    done: bool,
}

fn give(mut to: &UnixStream, piece: &[u8]) -> Result<()> {
    to.write_all(&(piece.len() as u32).to_le_bytes())
        .and_then(|()| to.write_all(piece))
        .map_err(|_| Error::Unpack)
}

fn hear<const N: usize>(mut from: &UnixStream) -> Result<[u8; N]> {
    let mut b = [0; N];
    from.read_exact(&mut b).map_err(|_| Error::Unpack)?;
    Ok(b)
}

impl Outside {
    fn next(&mut self) -> Result<&[u8]> {
        loop {
            match self.body.fill_buf() {
                Ok(_) => return Ok(self.body.buffer()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(conn::unwrap(&e)),
            }
        }
    }

    fn turn(&mut self) -> Result<()> {
        if let Some((names, outside, site)) = self.start.take() {
            if self.next()?.is_empty() {
                self.done = true;
                return Ok(());
            }
            let failed = |_| Error::Unpack;
            let (socket, held) = outside.open(&site).map_err(failed)?;
            socket.set_read_timeout(Some(PATIENCE)).map_err(failed)?;
            socket.set_write_timeout(Some(PATIENCE)).map_err(failed)?;
            give(&socket, &names)?;
            self.socket = Some((socket, held));
        }
        let Some((socket, held)) = self.socket.take() else {
            return Err(Error::Unpack);
        };
        match hear::<1>(&socket)?[0] {
            MORE if !self.given => {
                let piece = self.next()?;
                let n = piece.len();
                give(&socket, piece)?;
                self.given = n == 0;
                self.body.consume(n);
            }
            DATA => {
                self.left = u32::from_le_bytes(hear(&socket)?) as usize;
                if self.left == 0 || self.left > PIECE {
                    return Err(Error::Unpack);
                }
            }
            END => self.done = true,
            CUT => return Err(Error::ConnectionLost),
            BAD => return Err(Error::Protocol),
            _ => return Err(Error::Unpack),
        }
        self.socket = Some((socket, held));
        Ok(())
    }
}

impl Read for Outside {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 && !self.done && !buf.is_empty() {
            self.turn().map_err(conn::wrap)?;
        }
        let most = buf.len().min(self.left);
        if most == 0 {
            return Ok(0);
        }
        match self
            .socket
            .as_ref()
            .map(|(s, _)| (&*s).read(&mut buf[..most]))
        {
            Some(Ok(n)) if n > 0 => {
                self.left -= n;
                Ok(n)
            }
            _ => {
                self.socket = None;
                self.left = 0;
                Err(conn::wrap(Error::Unpack))
            }
        }
    }
}

/// What asks for the next piece when the one it has runs out.
struct Asking {
    socket: UnixStream,
    piece: Vec<u8>,
    at: usize,
    ended: bool,
}

impl Asking {
    fn next(&mut self) -> io::Result<()> {
        let mut n = [0; 4];
        self.socket.read_exact(&mut n)?;
        let n = u32::from_le_bytes(n) as usize;
        if n > PIECE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.piece.resize(n, 0);
        self.at = 0;
        self.ended = n == 0;
        self.socket.read_exact(&mut self.piece)
    }
}

impl Read for Asking {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at == self.piece.len() && !self.ended {
            self.socket.write_all(&[MORE])?;
            self.next()?;
        }
        let n = (&self.piece[self.at..]).read(buf)?;
        self.at += n;
        Ok(n)
    }
}

/// Opens the body that comes through `socket`. This is what runs apart.
pub fn serve(mut socket: UnixStream) -> io::Result<()> {
    let mut asking = Asking {
        socket: socket.try_clone()?,
        piece: vec![],
        at: 0,
        ended: false,
    };
    asking.next()?;
    let names = std::mem::take(&mut asking.piece);
    if names.len() > MAX_WRAPPINGS {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let Ok(mut body) = unwrapped(&names, Box::new(asking)) else {
        return socket.write_all(&[BAD]);
    };
    // The room for what is said goes before, to say it in one go.
    let mut piece = vec![0; 5 + PIECE];
    piece[0] = DATA;
    loop {
        match body.read(&mut piece[5..]) {
            Ok(0) => return socket.write_all(&[END]),
            Ok(n) => {
                piece[1..5].copy_from_slice(&(n as u32).to_le_bytes());
                socket.write_all(&piece[..5 + n])?;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                let cut = matches!(conn::unwrap(&e), Error::ConnectionLost);
                return socket.write_all(&[if cut { CUT } else { BAD }]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Here(fn(UnixStream));
    impl Unpack for Here {
        fn open(&self, _: &str) -> io::Result<(UnixStream, Box<dyn Any + Send>)> {
            let (a, b) = UnixStream::pair()?;
            let run = self.0;
            std::thread::spawn(move || run(b));
            Ok((a, Box::new(())))
        }
    }

    fn headers(v: &str) -> Headers {
        let mut h = Headers::default();
        h.set("Content-Encoding", v);
        h
    }

    fn read(body: Vec<u8>, by: &str, run: fn(UnixStream)) -> Result<Vec<u8>> {
        let mut out = vec![];
        decoder(
            &headers(by),
            Box::new(io::Cursor::new(body)),
            Some(Arc::new(Here(run))),
            "x",
        )?
        .read_to_end(&mut out)
        .map_err(|e| conn::unwrap(&e))?;
        Ok(out)
    }

    fn gzip(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn outside_is_the_same_as_inside() {
        let ok = |s| drop(serve(s));
        let mut n = 1u32;
        let text: Vec<u8> = std::iter::repeat_with(|| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (n >> 27) as u8
        })
        .take(3_000_000)
        .collect();
        let once = gzip(&text);
        assert!(read(once.clone(), "gzip", ok).unwrap() == text);
        assert!(read(gzip(&once), "gzip, gzip", ok).unwrap() == text);
        assert_eq!(read(vec![], "gzip", ok).unwrap(), b"");
        assert!(matches!(
            read(once[..once.len() / 2].to_vec(), "gzip", ok),
            Err(Error::ConnectionLost)
        ));
        assert!(matches!(
            read(b"no es gzip, ni lo parece".to_vec(), "gzip", ok),
            Err(Error::Protocol)
        ));
    }

    /// Whoever has taken over that process only manages to spoil that body.
    #[test]
    fn what_comes_from_outside_is_not_believed() {
        let b = || gzip(b"hola");
        for run in [
            (|_| {}) as fn(UnixStream),
            |mut s| drop(s.write_all(&[9])),
            |mut s| drop(s.write_all(&[DATA, 0, 0, 0, 0])),
            |mut s| drop(s.write_all(&[DATA, 255, 255, 255, 255, 1, 2, 3])),
            |mut s| drop(s.write_all(&[DATA, 9, 0, 0, 0, 1])),
        ] {
            assert!(matches!(read(b(), "gzip", run), Err(Error::Unpack)));
        }
        // It can ask without end: when there is no more, that is the end.
        let greedy = |mut s: UnixStream| {
            let mut piece = [0; 9999];
            while s.write_all(&[MORE]).is_ok() && s.read(&mut piece).is_ok_and(|n| n > 0) {}
        };
        assert!(matches!(read(b(), "gzip", greedy), Err(Error::Unpack)));
    }
}
