//! `Content-Encoding`. All the decoders are written in Rust.
use crate::{Error, Headers, Result, conn};
use std::io::{self, BufRead, BufReader, Read};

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

pub fn decoder(headers: &Headers, body: Box<dyn Read + Send>) -> Result<Box<dyn Read + Send>> {
    let names: Vec<String> = headers
        .all("content-encoding")
        .flat_map(|v| v.split(','))
        .map(|n| n.trim().to_ascii_lowercase())
        .filter(|n| !n.is_empty() && n != "identity")
        .collect();
    if names.len() > 4 {
        return Err(Error::Protocol);
    }
    let mut body = body;
    for n in names.iter().rev() {
        body = match n.as_str() {
            "gzip" | "x-gzip" => lazy(body, |r| {
                Ok(Box::new(flate2::bufread::MultiGzDecoder::new(r)))
            }),
            "deflate" => lazy(body, |mut r| {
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
            "br" => lazy(body, |r| {
                Ok(Box::new(brotli_decompressor::Decompressor::new(r, 8192)))
            }),
            "zstd" => lazy(body, |r| {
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
