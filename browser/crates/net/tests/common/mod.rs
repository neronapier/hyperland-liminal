//! A server for the tests: each request goes to a function that returns the bytes of the answer.
#![allow(dead_code)]
use rcgen::{CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::{
    RootCertStore, ServerConfig, ServerConnection, StreamOwned,
    pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{Arc, Mutex},
    thread,
};

#[derive(Clone, Debug, Default)]
pub struct Asked {
    pub method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Which connection it came through, counting from 1.
    pub connection: usize,
}

impl Asked {
    pub fn header(&self, n: &str) -> &str {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map_or("", |(_, v)| v)
    }
}

pub struct Server {
    pub address: SocketAddr,
    pub log: Arc<Mutex<Vec<Asked>>>,
}

pub fn ok(headers: &str, body: &str) -> Vec<u8> {
    reply(200, headers, body.as_bytes())
}

pub fn reply(status: u16, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut lines = String::new();
    for h in headers.split('|').filter(|h| !h.is_empty()) {
        lines += h;
        lines += "\r\n";
    }
    let mut out = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{lines}\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

trait Both: Read + Write + Send {}
impl<T: Read + Write + Send> Both for T {}

impl Server {
    pub fn start(answer: impl Fn(&Asked) -> Vec<u8> + Send + Sync + 'static) -> Self {
        Self::run(None, answer)
    }

    pub fn tls(
        config: Arc<ServerConfig>,
        answer: impl Fn(&Asked) -> Vec<u8> + Send + Sync + 'static,
    ) -> Self {
        Self::run(Some(config), answer)
    }

    fn run(
        tls: Option<Arc<ServerConfig>>,
        answer: impl Fn(&Asked) -> Vec<u8> + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let log = Arc::new(Mutex::new(vec![]));
        let (answer, kept) = (Arc::new(answer), log.clone());
        thread::spawn(move || {
            for (n, s) in listener.incoming().flatten().enumerate() {
                let (answer, log, tls) = (answer.clone(), kept.clone(), tls.clone());
                thread::spawn(move || {
                    let s: Box<dyn Both> = match tls {
                        Some(c) => Box::new(StreamOwned::new(ServerConnection::new(c).unwrap(), s)),
                        None => Box::new(s),
                    };
                    let mut s = BufReader::new(s);
                    while let Some(mut a) = read(&mut s) {
                        a.connection = n + 1;
                        log.lock().unwrap().push(a.clone());
                        let out = answer(&a);
                        if out.is_empty() || s.get_mut().write_all(&out).is_err() {
                            return;
                        }
                        let _ = s.get_mut().flush();
                        if out.starts_with(b"HTTP/1.1 101") {
                            let _ = echo(&mut s);
                            return;
                        }
                        // Without a length, the end is that of the connection.
                        let head =
                            String::from_utf8_lossy(&out[..out.len().min(2000)]).to_lowercase();
                        let framed = head.contains("content-length") || head.contains("chunked");
                        if !framed || head.contains("x-cierra") {
                            return;
                        }
                    }
                });
            }
        });
        Self { address, log }
    }

    pub fn url(&self, path: &str) -> lb_net::Url {
        format!("http://{}{path}", self.address).parse().unwrap()
    }
    pub fn asked(&self) -> Vec<Asked> {
        self.log.lock().unwrap().clone()
    }
}

/// Gives back each message of a WebSocket until the goodbye, that it also gives back.
fn echo(s: &mut (impl Read + GetWrite)) -> std::io::Result<()> {
    loop {
        let mut h = [0; 2];
        s.read_exact(&mut h)?;
        assert!(h[1] & 0x80 != 0, "sin máscara");
        let mut n = u64::from(h[1] & 127);
        if n > 125 {
            let mut b = vec![0; if n == 126 { 2 } else { 8 }];
            s.read_exact(&mut b)?;
            n = b.iter().fold(0, |a, b| a << 8 | u64::from(*b));
        }
        let mut b = vec![0; n as usize + 4];
        s.read_exact(&mut b)?;
        let mask: Vec<u8> = b.drain(..4).collect();
        b.iter_mut()
            .zip(mask.iter().cycle())
            .for_each(|(b, m)| *b ^= m);
        let mut out = vec![h[0]];
        match n {
            0..=125 => out.push(n as u8),
            _ => {
                out.push(127);
                out.extend(n.to_be_bytes());
            }
        }
        out.extend(b);
        s.out().write_all(&out)?;
        s.out().flush()?;
        if h[0] & 15 == 8 {
            return Ok(());
        }
    }
}

trait GetWrite {
    fn out(&mut self) -> &mut dyn Write;
}
impl GetWrite for BufReader<Box<dyn Both>> {
    fn out(&mut self) -> &mut dyn Write {
        self.get_mut()
    }
}

/// What a server that speaks WebSocket answers, and what it says next.
pub fn agrees(a: &Asked, headers: &str, then: &[u8]) -> Vec<u8> {
    let key = lb_net::ws::accept(a.header("sec-websocket-key"));
    let mut out = format!(
        "HTTP/1.1 101 X\r\nUpgrade: WebSocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Accept: {key}\r\n"
    );
    for h in headers.split('|').filter(|h| !h.is_empty()) {
        out += h;
        out += "\r\n";
    }
    out += "\r\n";
    [out.as_bytes(), then].concat()
}

fn read(s: &mut impl BufRead) -> Option<Asked> {
    let mut line = || {
        let mut l = String::new();
        s.read_line(&mut l).ok().filter(|n| *n > 0)?;
        Some(l.trim_end().to_string())
    };
    let first = line()?;
    let mut words = first.split(' ');
    let mut a = Asked {
        method: words.next()?.into(),
        target: words.next()?.into(),
        ..Asked::default()
    };
    loop {
        let l = line()?;
        if l.is_empty() {
            break;
        }
        let (k, v) = l.split_once(": ")?;
        a.headers.push((k.into(), v.into()));
    }
    let n: usize = a.header("content-length").parse().unwrap_or(0);
    a.body = vec![0; n];
    s.read_exact(&mut a.body).ok()?;
    Some(a)
}

/// An authority of our own, for these tests alone.
pub struct Authority {
    issuer: Issuer<'static, KeyPair>,
    pub roots: RootCertStore,
}

impl Authority {
    pub fn new() -> Self {
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(vec![]).unwrap();
        p.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        p.distinguished_name
            .push(DnType::OrganizationName, "Autoridad de prueba");
        let cert = p.self_signed(&key).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(cert.der().clone()).unwrap();
        Self {
            issuer: Issuer::new(p, key),
            roots,
        }
    }

    pub fn server(&self, name: &str, years: (i32, i32)) -> Arc<ServerConfig> {
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(vec![name.into()]).unwrap();
        p.not_before = rcgen::date_time_ymd(years.0, 1, 1);
        p.not_after = rcgen::date_time_ymd(years.1, 1, 1);
        let cert = p.signed_by(&key, &self.issuer).unwrap();
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let c = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .unwrap();
        Arc::new(c)
    }

    pub fn server_h2(&self, name: &str) -> Arc<ServerConfig> {
        let mut c = (*self.server(name, (2020, 2040))).clone();
        c.alpn_protocols = vec![b"h2".to_vec()];
        Arc::new(c)
    }
}
