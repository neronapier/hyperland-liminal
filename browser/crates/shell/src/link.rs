//! Messages through a socket: four bytes with the length and then the message.
use lb_page::wire::{Wire, decode, encode};
use std::io::{self, Read, Write};

/// A body of the most that is loaded, with some room for its headers.
const MAX: usize = lb_net::types::MAX_BODY + (16 << 20);

pub fn write<T: Wire>(out: &mut impl Write, message: &T) -> io::Result<()> {
    write_encoded(out, &encode(message))
}

pub fn write_encoded(out: &mut impl Write, body: &[u8]) -> io::Result<()> {
    let size = u32::try_from(body.len()).map_err(|_| io::ErrorKind::InvalidData)?;
    out.write_all(&size.to_le_bytes())?;
    out.write_all(body)
}

/// A message for one of the pages of a process, or from it. The first one, that of the tab, is zero.
pub fn packed(slot: u32, message: &impl Wire) -> Vec<u8> {
    let mut out = vec![];
    slot.put(&mut out);
    message.put(&mut out);
    out
}

/// Puts together the messages of what arrives in pieces.
#[derive(Default)]
pub struct Incoming {
    data: Vec<u8>,
    at: usize,
}

impl Incoming {
    /// One read. `false`: the other side has closed.
    pub fn read(&mut self, from: &mut impl Read) -> io::Result<bool> {
        if self.at == self.data.len() {
            self.data.clear();
            self.at = 0;
            // A big message is not kept forever.
            self.data.shrink_to(1 << 16);
        } else if self.at > 1 << 20 {
            self.data.drain(..self.at);
            self.at = 0;
        }
        let mut piece = [0; 1 << 16];
        let n = loop {
            match from.read(&mut piece) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                r => break r?,
            }
        };
        self.data.extend_from_slice(&piece[..n]);
        Ok(n > 0)
    }

    /// The next one, if it is whole. An error: whoever writes this does not follow the rules.
    pub fn take<T: Wire>(&mut self) -> io::Result<Option<T>> {
        let rest = &self.data[self.at..];
        let Some((size, body)) = rest.split_first_chunk::<4>() else {
            return Ok(None);
        };
        let size = u32::from_le_bytes(*size) as usize;
        if size > MAX {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let Some(body) = body.get(..size) else {
            return Ok(None);
        };
        let m = decode(body).ok_or(io::ErrorKind::InvalidData)?;
        self.at += 4 + size;
        Ok(Some(m))
    }
}
