//! What arrives from the network, broken at random: it may be refused, but not take the program down.
use crate::{
    Headers, Url, cookies, csp::Policies, data, decode, hpack, hsts::Hsts, http1, mime, x509,
};
use std::{
    io::{BufReader, Read, Write},
    time::{Duration, Instant},
};

/// SplitMix64.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
    fn text(&mut self, pieces: &[&str]) -> String {
        let n = 1 + self.below(14);
        (0..n).map(|_| pieces[self.below(pieces.len())]).collect()
    }
    fn broken(&mut self, b: &[u8]) -> Vec<u8> {
        let mut b = b.to_vec();
        for _ in 0..self.below(6) {
            if b.is_empty() {
                break;
            }
            let at = self.below(b.len());
            let to = (at + 1 + self.below(9)).min(b.len());
            match self.below(4) {
                0 => b[at] = self.below(256) as u8,
                1 => drop(b.drain(at..to)),
                2 => {
                    let part = b[at..to].to_vec();
                    b.splice(at..at, part);
                }
                _ => b[at] ^= 1 << self.below(8),
            }
        }
        b
    }
}

/// Calls `f` with many seeds. A failure says which one it was.
fn try_all(f: impl Fn(&mut Dice)) {
    let end = Instant::now() + Duration::from_secs(2);
    for seed in 0.. {
        if Instant::now() > end {
            println!("{seed} casos");
            break;
        }
        let one = std::panic::AssertUnwindSafe(|| f(&mut Dice(seed)));
        assert!(std::panic::catch_unwind(one).is_ok(), "semilla {seed}");
    }
}

#[test]
fn answers() {
    let whole: &[&[u8]] = &[
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nSet-Cookie: a=1\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;x=1\r\nhello\r\n0\r\nA: b\r\n\r\n",
        b"HTTP/1.0 200\r\nConnection: keep-alive\r\n\r\nhello",
        b"HTTP/1.1 103 E\r\nA: b\r\n c\r\n\r\nHTTP/1.1 204 N\r\n\r\n",
    ];
    try_all(|d| {
        let which = d.below(whole.len());
        let b = d.broken(whole[which]);
        let mut r = BufReader::with_capacity(1 + d.below(40), &b[..]);
        let Ok(Some(h)) = http1::read_head(&mut r) else {
            return;
        };
        let Ok(mut f) = http1::Framing::new("GET", &h) else {
            return;
        };
        let (mut piece, mut all) = ([0; 7], 0);
        while let Ok(n) = f.read(&mut r, &mut piece) {
            if n == 0 {
                break;
            }
            all += n;
        }
        assert!(all <= b.len());
    });
}

#[test]
fn compressed_headers() {
    let mut whole = vec![0x20, 0x3f, 0xe1, 0x1f, 0x82, 0x86, 0xbe];
    hpack::encode(&mut whole, "content-type", "text/html");
    whole.extend(b"\x40\x03x-a\x02hi\xbe\x48\x82\x64\x02");
    try_all(|d| {
        let mut h = hpack::Decoder::new();
        for _ in 0..4 {
            if h.decode(&d.broken(&whole)).is_none() {
                break;
            }
        }
    });
}

#[test]
fn compressed_bodies() {
    let text = "hola ".repeat(200);
    let mut gzip = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    gzip.write_all(text.as_bytes()).unwrap();
    let mut zlib = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
    zlib.write_all(text.as_bytes()).unwrap();
    let all = [
        ("gzip", gzip.finish().unwrap()),
        ("deflate", zlib.finish().unwrap()),
        // `hola` without compressing.
        ("br", b"\x0b\x01\x80hola\x03".to_vec()),
        (
            "zstd",
            b"\x28\xb5\x2f\xfd\x04\x00\x21\x00\x00hola\x91\x0c\xe9\x5f".to_vec(),
        ),
    ];
    try_all(|d| {
        let (name, b) = &all[d.below(all.len())];
        let mut h = Headers::default();
        h.add("content-encoding", *name);
        if d.below(9) == 0 {
            h.add("content-encoding", all[d.below(all.len())].0);
        }
        let body = std::io::Cursor::new(d.broken(b));
        if let Ok(r) = decode::decoder(&h, Box::new(body), None, "") {
            let _ = r.take(1 << 20).read_to_end(&mut vec![]);
        }
    });
}

const PIECES: &[&str] = &[
    "http",
    "https",
    "file",
    "data",
    "javascript",
    ":",
    "/",
    "//",
    "\\",
    "?",
    "#",
    "@",
    ".",
    "..",
    "%2e",
    "%",
    "%00",
    "[",
    "]",
    "::1",
    "::ffff:1.2.3.4",
    "127.1",
    "0x7f",
    "4294967295",
    "99999999999",
    "65536",
    ":80",
    "a",
    "xn--",
    "xn--a",
    "example",
    "com",
    "ñ",
    "ß",
    "\u{202e}",
    "\u{ad}",
    "\u{3002}",
    "。",
    " ",
    "\t",
    "\n",
    "\0",
    ";",
    ",",
    "=",
    "base64",
    "charset",
    "\"",
    "'",
    "A",
    "🦀",
    "|",
    "^",
    "<",
];

#[test]
fn addresses() {
    let base: Url = "https://web.example/a/b?c#d".parse().unwrap();
    try_all(|d| {
        let text = d.text(PIECES);
        for u in [Url::parse(&text, None), base.join(&text)]
            .into_iter()
            .flatten()
        {
            let again = u.to_string();
            assert!(
                !again.contains(['\n', '\r', '\t', '\0']),
                "{text:?}: {again:?}"
            );
            let read: Url = again
                .parse()
                .unwrap_or_else(|_| panic!("{text:?}: {again:?}"));
            assert_eq!(read, u, "{text:?}");
            assert_eq!(read.hostname(), u.hostname());
            let _ = (
                u.origin(),
                u.to_file_path(),
                crate::site::of(&u),
                data::load(&u),
            );
            let mut other = u.clone();
            other.set_host(&d.text(PIECES));
            other.set_port(&d.text(PIECES));
            other.set_path(&d.text(PIECES));
            other.set_protocol(&d.text(PIECES));
            let again = other.to_string();
            let read: Url = again
                .parse()
                .unwrap_or_else(|_| panic!("{text:?}: {again:?}"));
            assert_eq!(read.hostname(), other.hostname(), "{text:?}: {again:?}");
        }
    });
}

#[test]
fn headers() {
    const WORDS: &[&str] = &[
        "a",
        "=",
        ";",
        " ",
        ",",
        "\"",
        "Domain",
        "example",
        ".",
        "com",
        "Path=/",
        "Max-Age=",
        "-1",
        "99999999999999999999",
        "Expires=",
        "Thu, 01 Jan 1970 00:00:00 GMT",
        "31 Feb 99999 25:61:61",
        "SameSite=",
        "None",
        "Secure",
        "__Host-",
        "script-src",
        "'self'",
        "'nonce-",
        "'sha256-AAAA'",
        "*",
        "*.",
        ":*",
        "https:",
        "/",
        "sandbox",
        "max-age=",
        "includeSubDomains",
        "text/",
        "html",
        "charset=",
        "ñ",
        "\u{0}",
    ];
    let url: Url = "https://a.web.example/x/y".parse().unwrap();
    try_all(|d| {
        let (mut jar, text) = (cookies::Jar::default(), d.text(WORDS));
        let context = cookies::Context {
            same_site: true,
            http: true,
            safe_navigation: true,
        };
        jar.set(&url, &text, context);
        let sent = jar.get(&url, context);
        assert!(!sent.contains(['\r', '\n', '\0']), "{text:?}");
        cookies::Jar::load(&jar.save());
        let mut p = Policies::default();
        p.add(&text, d.below(2) == 0);
        p.allows_request(crate::Destination::Script, &url, &url, "a", false);
        let mut h = Hsts::default();
        h.note(&url, &text);
        Hsts::load(&h.save());
        mime::Mime::parse(&text);
        crate::date::parse(&text);
    });
}

#[test]
fn certificates() {
    let made = rcgen::generate_simple_self_signed(vec!["web.example".into()]).unwrap();
    let der = made.cert.der().to_vec();
    assert!(x509::read(&der).is_some());
    try_all(|d| {
        x509::read(&d.broken(&der));
    });
}

#[test]
fn sockets() {
    let good = b"\x01\x02ho\x89\x01!\x80\x02la\x82\x7e\x00\x03abc\x88\x05\x03\xe8fin";
    assert_eq!(crate::ws::tests::read_in(good, 1), 4);
    try_all(|d| {
        let b = d.broken(good);
        crate::ws::tests::read_in(&b, 1 + d.below(9));
    });
}
