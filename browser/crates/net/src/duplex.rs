//! A connection where one thread reads while others write.
use crate::{
    Error, Result,
    conn::{self, Stream, lock},
};
use rustls::ClientConnection;
use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Of answers that nobody reads: someone is trying to fill the memory.
const MAX_PENDING: usize = 4 << 20;
const PART: usize = 16 * 1024;
/// Without the other side taking anything.
const STUCK: Duration = Duration::from_secs(30);

pub struct Duplex {
    tls: Option<Mutex<ClientConnection>>,
    socket: TcpStream,
    /// Whoever has it, writes; the others leave theirs in `pending`.
    writing: Mutex<()>,
    pending: Mutex<Vec<u8>>,
    dead: AtomicBool,
}

impl Duplex {
    /// Also what had already been read.
    pub fn new(c: conn::Connection) -> Result<(Self, Vec<u8>)> {
        let mut early = c.stream.buffer().to_vec();
        let (tls, tcp) = match c.stream.into_inner() {
            Stream::Plain(t) => (None, t),
            Stream::Tls(t) => {
                let (mut tls, tcp) = t.into_parts();
                // What had been deciphered and did not fit where it was being read.
                let state = tls.process_new_packets().map_err(|_| Error::Tls)?;
                let old = early.len();
                early.resize(old + state.plaintext_bytes_to_read(), 0);
                let r = tls.reader().read_exact(&mut early[old..]);
                r.map_err(|_| Error::Tls)?;
                (Some(Mutex::new(tls)), tcp)
            }
        };
        // The thread that reads does not wake up until there is something to read.
        tcp.socket
            .set_read_timeout(None)
            .map_err(|e| conn::unwrap(&e))?;
        let me = Self {
            tls,
            socket: tcp.socket,
            writing: Mutex::default(),
            pending: Mutex::default(),
            dead: AtomicBool::new(false),
        };
        Ok((me, early))
    }

    pub fn is_open(&self) -> bool {
        !self.dead.load(Ordering::Relaxed)
    }

    /// Nothing new should begin here, but what had begun can end.
    pub fn retire(&self) {
        self.dead.store(true, Ordering::Relaxed);
    }

    /// Whoever was reading or writing stops.
    pub fn close(&self) {
        self.retire();
        let _ = self.socket.shutdown(Shutdown::Both);
    }

    /// For the next one that writes.
    pub fn leave(&self, bytes: &[u8]) {
        lock(&self.pending).extend_from_slice(bytes);
    }

    /// Without waiting for those that are writing: they will take it.
    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        let mut p = lock(&self.pending);
        p.extend_from_slice(bytes);
        if p.len() > MAX_PENDING {
            return Err(Error::Protocol);
        }
        drop(p);
        self.flush()
    }

    /// Waits until it has gone: for what is big.
    pub fn send_waiting(&self, bytes: &[u8]) -> Result<()> {
        for part in bytes.chunks(PART * 4) {
            let turn = lock(&self.writing);
            lock(&self.pending).extend_from_slice(part);
            self.write_pending()?;
            drop(turn);
        }
        self.flush()
    }

    fn flush(&self) -> Result<()> {
        // Looked at again after letting go: someone may have left something just before.
        while !lock(&self.pending).is_empty() {
            let Ok(_turn) = self.writing.try_lock() else {
                return Ok(());
            };
            self.write_pending()?;
        }
        Ok(())
    }

    /// Only whoever has `writing`.
    fn write_pending(&self) -> Result<()> {
        let plain = std::mem::take(&mut *lock(&self.pending));
        let Some(tls) = &self.tls else {
            return self.write_all(&plain).map_err(|e| conn::unwrap(&e));
        };
        let mut sealed = vec![];
        {
            let mut tls = lock(tls);
            // Piece by piece: `rustls` keeps a limited amount before it is taken away.
            for part in plain.chunks(PART) {
                if tls.writer().write_all(part).is_err() {
                    break;
                }
                while tls.wants_write() {
                    if tls.write_tls(&mut sealed).is_err() {
                        break;
                    }
                }
            }
            while tls.wants_write() && tls.write_tls(&mut sealed).is_ok() {}
        }
        self.write_all(&sealed).map_err(|e| conn::unwrap(&e))
    }

    fn write_all(&self, mut data: &[u8]) -> io::Result<()> {
        let mut start = Instant::now();
        while !data.is_empty() {
            match (&self.socket).write(data) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    data = &data[n..];
                    start = Instant::now();
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) && start.elapsed() < STUCK
                        && self.is_open() => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Adds to `out` what arrives next. `raw` is only room.
    pub fn read(&self, raw: &mut [u8], out: &mut Vec<u8>) -> Result<()> {
        let n = loop {
            match (&self.socket).read(raw) {
                Ok(0) => return Err(Error::ConnectionLost),
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(conn::unwrap(&e)),
            }
        };
        let mut left = &raw[..n];
        let Some(tls) = &self.tls else {
            out.extend_from_slice(left);
            return Ok(());
        };
        let mut tls = lock(tls);
        while !left.is_empty() {
            tls.read_tls(&mut left).map_err(|_| Error::Tls)?;
            let state = tls.process_new_packets().map_err(|_| Error::Tls)?;
            let old = out.len();
            out.resize(old + state.plaintext_bytes_to_read(), 0);
            tls.reader()
                .read_exact(&mut out[old..])
                .map_err(|_| Error::Tls)?;
        }
        Ok(())
    }
}
