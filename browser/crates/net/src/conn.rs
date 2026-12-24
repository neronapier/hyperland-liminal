//! Connections: names, TCP, TLS, and those left open to be used again.
use crate::{
    Blocked, Cancel, CertificateProblem, Error, Result, Security, h2, revoked::Revoked, x509,
};
use dns_lookup::{AddrInfoHints, LookupErrorKind, SockType, getaddrinfo};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, RootCertStore, pki_types::ServerName,
};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

const CONNECT: Duration = Duration::from_secs(20);
/// To find out where a name is. Whoever knows takes much less.
const NAMES: Duration = Duration::from_secs(10);
const REMEMBER: Duration = Duration::from_secs(60);
const MAX_REMEMBERED: usize = 1000;
/// Before trying the next address of the same name, without giving up on the first (RFC 8305).
const STAGGER: Duration = Duration::from_millis(250);
const TICK: Duration = Duration::from_millis(100);
const KEEP: Duration = Duration::from_secs(55);
const PER_HOST: usize = 6;

/// A poisoned lock only says that another thread failed: what it kept is still whole.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn wrap(e: Error) -> io::Error {
    io::Error::other(e)
}

pub(crate) fn unwrap(e: &io::Error) -> Error {
    if let Some(e) = e.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
        return e.clone();
    }
    if let Some(e) = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
        return tls_error(e);
    }
    match e.kind() {
        io::ErrorKind::ConnectionRefused => Error::Refused,
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
        io::ErrorKind::NetworkUnreachable
        | io::ErrorKind::HostUnreachable
        | io::ErrorKind::NetworkDown => Error::Offline,
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => Error::Protocol,
        _ => Error::ConnectionLost,
    }
}

fn tls_error(e: &rustls::Error) -> Error {
    use CertificateProblem as P;
    let rustls::Error::InvalidCertificate(c) = e else {
        return Error::Tls;
    };
    Error::Certificate(match c {
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => P::Expired,
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
            P::NotYetValid
        }
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            P::WrongName
        }
        // A signature that does not match is somebody else with the name of a known authority.
        CertificateError::UnknownIssuer | CertificateError::BadSignature => P::UnknownIssuer,
        CertificateError::Revoked => P::Revoked,
        _ => P::Other,
    })
}

/// How close an address is. A page only reaches what is as far as itself, or farther: what listens in a house trusts
/// whoever is inside, and a page of the internet is not.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Space {
    /// This computer.
    Own,
    /// The network it is in.
    Local,
    Public,
}

impl Space {
    pub fn of(ip: IpAddr) -> Self {
        let four = |a: Ipv4Addr| {
            let o = a.octets();
            // `0.0.0.0` is also this computer when connecting.
            if a.is_loopback() || o[0] == 0 {
                Self::Own
            } else if a.is_private()
                || a.is_link_local()
                || a.is_broadcast()
                || a.is_multicast()
                || (o[0] == 100 && o[1] & 0xc0 == 64)
                || (o[0] == 198 && o[1] & 0xfe == 18)
            {
                Self::Local
            } else {
                Self::Public
            }
        };
        match ip {
            IpAddr::V4(a) => four(a),
            IpAddr::V6(a) => {
                let s = a.segments();
                if let Some(a) = a.to_ipv4_mapped() {
                    four(a)
                } else if a.is_loopback() || a.is_unspecified() {
                    Self::Own
                } else if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || s[..6] == [0; 6] {
                    // An IPv4 one inside, through a translator.
                    let [a, b] = s[6].to_be_bytes();
                    let [c, d] = s[7].to_be_bytes();
                    four(Ipv4Addr::new(a, b, c, d))
                } else if s[0] & 0xfe00 == 0xfc00 || s[0] & 0xffc0 == 0xfe80 || s[0] >= 0xff00 {
                    Self::Local
                } else {
                    Self::Public
                }
            }
        }
    }
}

/// How long to wait, and whether someone has said to stop.
#[derive(Clone, Debug)]
pub struct Limits {
    pub cancel: Cancel,
    /// Without receiving or sending anything.
    pub idle: Duration,
    pub deadline: Option<Instant>,
}

impl Limits {
    pub fn check(&self, since: Instant) -> Result<()> {
        self.cancel.check()?;
        if since.elapsed() > self.idle || self.deadline.is_some_and(|d| Instant::now() > d) {
            return Err(Error::Timeout);
        }
        Ok(())
    }
}

/// A socket that wakes up now and then to see whether it has to stop.
#[derive(Debug)]
pub struct Tcp {
    pub socket: TcpStream,
    pub limits: Limits,
}

impl Tcp {
    fn retry<T>(&mut self, mut f: impl FnMut(&mut TcpStream) -> io::Result<T>) -> io::Result<T> {
        let start = Instant::now();
        loop {
            self.limits.check(start).map_err(wrap)?;
            match f(&mut self.socket) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                r => return r,
            }
        }
    }
}

impl Read for Tcp {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.retry(|s| s.read(buf))
    }
}
impl Write for Tcp {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.retry(|s| s.write(buf))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
pub enum Stream {
    Plain(Tcp),
    Tls(Box<rustls::StreamOwned<ClientConnection, Tcp>>),
}

impl Stream {
    pub fn set_limits(&mut self, limits: Limits) {
        match self {
            Self::Plain(t) => t.limits = limits,
            Self::Tls(t) => t.sock.limits = limits,
        }
    }
    fn socket(&self) -> &TcpStream {
        match self {
            Self::Plain(t) => &t.socket,
            Self::Tls(t) => &t.sock.socket,
        }
    }
    /// Whether an idle one is still good: the other side has neither closed it nor said anything.
    fn is_quiet(&self) -> bool {
        let s = self.socket();
        let quiet = s.set_nonblocking(true).is_ok()
            && matches!(s.peek(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock);
        s.set_nonblocking(false).is_ok() && quiet
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}
impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    /// Site of the tab: two sites do not share a connection, that would tell the server that they are one person.
    pub partition: String,
}

pub struct Connection {
    pub stream: io::BufReader<Stream>,
    pub security: Option<Arc<Security>>,
    /// It has already served another request, so it may be closed without that being an error.
    pub reused: bool,
    /// The other side chose HTTP/2.
    pub h2: bool,
}

#[derive(Default)]
struct Slots {
    /// Serves many at once, so it does not count among the busy ones.
    shared: Option<Arc<h2::Connection>>,
    idle: Vec<(Instant, Connection)>,
    busy: usize,
}

/// The addresses of a name, and when they were found.
type Found = (Instant, Vec<IpAddr>);

pub struct Pool {
    slots: Mutex<HashMap<Key, Slots>>,
    freed: Condvar,
    roots: Arc<RootCertStore>,
    /// Where the cancelled certificates are, and what was read of it.
    data: Option<PathBuf>,
    revoked: OnceLock<Option<Revoked>>,
    tls: Arc<ClientConfig>,
    /// Without HTTP/2: for what takes the connection for itself.
    tls1: Arc<ClientConfig>,
    /// For the tests: names that do not exist outside.
    names: HashMap<String, Vec<SocketAddr>>,
    /// What the servers of names said, for a while. Each site has its own: how long one takes would tell what others visit.
    found: Mutex<HashMap<(String, String), Found>>,
    /// Where each name was found the last time.
    spaces: Mutex<HashMap<String, Space>>,
}

const MAX_SPACES: usize = 10_000;

pub enum Turn {
    /// One of its own: the one that was open, or permission to open another.
    Own(Permit, Option<Connection>),
    Shared(Arc<h2::Connection>),
}

/// Holds the place of a connection of a host while it is used.
pub struct Permit {
    pool: Arc<Pool>,
    key: Key,
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Some(s) = lock(&self.pool.slots).get_mut(&self.key) {
            s.busy = s.busy.saturating_sub(1);
        }
        self.pool.freed.notify_all();
    }
}

impl Permit {
    pub fn share(self, c: Arc<h2::Connection>) {
        if let Some(s) = lock(&self.pool.slots).get_mut(&self.key) {
            s.shared = Some(c);
        }
    }

    pub fn give_back(self, mut c: Connection) {
        c.reused = true;
        // Something already read and not asked for: the other side does not count as we do.
        if !c.stream.buffer().is_empty() {
            return;
        }
        if let Some(s) = lock(&self.pool.slots).get_mut(&self.key) {
            s.idle.push((Instant::now(), c));
        }
    }
}

/// One of each family in turns, so that a network with a broken IPv6 is not noticed.
fn in_turns(all: Vec<IpAddr>) -> Vec<IpAddr> {
    let (six, four): (Vec<_>, Vec<_>) = all.into_iter().partition(IpAddr::is_ipv6);
    let mut out = vec![];
    let (mut six, mut four) = (six.into_iter(), four.into_iter());
    loop {
        let pair = [six.next(), four.next()];
        if pair == [None, None] {
            return out;
        }
        out.extend(pair.into_iter().flatten());
    }
}

impl Pool {
    pub fn new(
        roots: RootCertStore,
        data: Option<PathBuf>,
        names: HashMap<String, Vec<SocketAddr>>,
    ) -> Result<Arc<Self>> {
        let roots = Arc::new(roots);
        // Deprecated because it has no post-quantum key exchange. The other one that is audited, `aws-lc`, is all C.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| Error::Tls)?
            .with_root_certificates(roots.clone())
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let mut tls1 = tls.clone();
        tls1.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Arc::new(Self {
            slots: Mutex::default(),
            freed: Condvar::new(),
            roots,
            data,
            revoked: OnceLock::new(),
            tls: Arc::new(tls),
            tls1: Arc::new(tls1),
            names,
            found: Mutex::default(),
            spaces: Mutex::default(),
        }))
    }

    pub fn revoked(&self) -> Option<&Revoked> {
        let open = || {
            let path = self.data.as_ref()?;
            let r = Revoked::open(path);
            r.inspect_err(|e| eprintln!("liminal-browser: {}: {e}", path.display()))
                .ok()
        };
        self.revoked.get_or_init(open).as_ref()
    }

    /// Where a name is, as far as it is known. The names of the tests count as if they were outside.
    pub fn space(&self, host: &str) -> Option<Space> {
        if self.names.contains_key(host) {
            return Some(Space::Public);
        }
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = bare.parse() {
            return Some(Space::of(ip));
        }
        let name = host.strip_suffix('.').unwrap_or(host);
        if name == "localhost" || name.ends_with(".localhost") {
            return Some(Space::Own);
        }
        lock(&self.spaces).get(host).copied()
    }

    /// Of the addresses of a name, those that whoever asks can reach. `from`: where the page that asks is; `None` if it
    /// is the person.
    fn reachable(
        &self,
        host: &str,
        all: Vec<SocketAddr>,
        from: Option<Space>,
    ) -> Result<Vec<SocketAddr>> {
        if self.names.contains_key(host) {
            return Ok(all);
        }
        let all: Vec<SocketAddr> = match from {
            // A name that was outside and now says that it is here is trying to be taken for something of here.
            Some(from) => all
                .into_iter()
                .filter(|a| Space::of(a.ip()) >= from)
                .collect(),
            None => all,
        };
        let nearest = all.iter().map(|a| Space::of(a.ip())).min();
        let nearest = nearest.ok_or(Error::Blocked(Blocked::LocalNetwork))?;
        let mut known = lock(&self.spaces);
        if known.len() >= MAX_SPACES {
            known.clear();
        }
        known.insert(host.into(), nearest);
        Ok(all)
    }

    /// Waits for its turn, and takes an open one if there is any.
    pub fn take(self: &Arc<Self>, key: &Key, limits: &Limits, fresh: bool) -> Result<Turn> {
        let mut slots = lock(&self.slots);
        slots.retain(|_, s| {
            s.idle.retain(|(t, _)| t.elapsed() < KEEP);
            if s.shared
                .as_ref()
                .is_some_and(|c| !c.is_open() || (c.is_idle() && lock(&c.used).elapsed() > KEEP))
            {
                s.shared = None;
            }
            s.busy > 0 || !s.idle.is_empty() || s.shared.is_some()
        });
        loop {
            limits.cancel.check()?;
            let s = slots.entry(key.clone()).or_default();
            if let Some(c) = s.shared.as_ref().filter(|c| !fresh && c.is_open()) {
                return Ok(Turn::Shared(c.clone()));
            }
            if s.busy < PER_HOST {
                s.busy += 1;
                let mut found = None;
                while !fresh && found.is_none() {
                    match s.idle.pop() {
                        Some((_, c)) if c.stream.get_ref().is_quiet() => found = Some(c),
                        Some(_) => {}
                        None => break,
                    }
                }
                let permit = Permit {
                    pool: self.clone(),
                    key: key.clone(),
                };
                return Ok(Turn::Own(permit, found));
            }
            slots = self
                .freed
                .wait_timeout(slots, TICK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub fn close_idle(&self) {
        lock(&self.slots).values_mut().for_each(|s| {
            s.idle.clear();
            s.shared = None;
        });
    }

    fn addresses(&self, key: &Key, cancel: &Cancel) -> Result<Vec<SocketAddr>> {
        if let Some(a) = self.names.get(&key.host) {
            return Ok(a.clone());
        }
        let bare = key.host.trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = bare.parse::<IpAddr>() {
            return Ok(vec![SocketAddr::new(ip, key.port)]);
        }
        let name = key.host.strip_suffix('.').unwrap_or(&key.host);
        // Never asked outside: they have to be this computer.
        if name == "localhost" || name.ends_with(".localhost") {
            return Ok(vec![
                SocketAddr::new(IpAddr::from([127, 0, 0, 1]), key.port),
                SocketAddr::new(IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1]), key.port),
            ]);
        }
        let known = (key.partition.clone(), name.to_string());
        let old = lock(&self.found).get(&known).cloned();
        if let Some((_, ips)) = old.filter(|o| o.0.elapsed() < REMEMBER) {
            return Ok(ips
                .into_iter()
                .map(|i| SocketAddr::new(i, key.port))
                .collect());
        }
        // The library of the system does not know how to stop: it is left behind in its thread.
        let (send, receive) = mpsc::channel();
        let host = key.host.clone();
        thread::Builder::new()
            .name("nombres".into())
            .spawn(move || {
                let _ = send.send(look_up(&host));
            })
            .map_err(|_| Error::Offline)?;
        let start = Instant::now();
        let found = loop {
            cancel.check()?;
            match receive.recv_timeout(TICK) {
                Ok(Ok(a)) => break a,
                Ok(Err(_)) if is_offline() => return Err(Error::Offline),
                Ok(Err(e)) => return Err(e),
                Err(_) if start.elapsed() > NAMES => {
                    return Err(if is_offline() {
                        Error::Offline
                    } else {
                        Error::NamesSilent
                    });
                }
                Err(_) => {}
            }
        };
        let mut out = in_turns(found);
        if out.is_empty() {
            return Err(Error::NameNotFound);
        }
        out.truncate(8);
        let mut all = lock(&self.found);
        if all.len() >= MAX_REMEMBERED {
            all.retain(|_, f| f.0.elapsed() < REMEMBER);
        }
        if all.len() < MAX_REMEMBERED {
            all.insert(known, (Instant::now(), out.clone()));
        }
        Ok(out
            .into_iter()
            .map(|i| SocketAddr::new(i, key.port))
            .collect())
    }

    fn connect(&self, key: &Key, cancel: &Cancel, from: Option<Space>) -> Result<TcpStream> {
        let addresses = self.addresses(key, cancel)?;
        let addresses = self.reachable(&key.host, addresses, from)?;
        let (send, receive) = mpsc::channel();
        let start = Instant::now();
        let (mut next, mut pending) = (0, 0);
        loop {
            if next < addresses.len() {
                let (a, send) = (addresses[next], send.clone());
                next += 1;
                pending += 1;
                thread::Builder::new()
                    .name("conexion".into())
                    .spawn(move || {
                        let _ = send.send(TcpStream::connect_timeout(&a, CONNECT));
                    })
                    .map_err(|_| Error::Offline)?;
            }
            let wave = Instant::now();
            loop {
                cancel.check()?;
                match receive.recv_timeout(TICK.min(STAGGER)) {
                    Ok(Ok(s)) => return Ok(s),
                    Ok(Err(e)) => {
                        pending -= 1;
                        if next < addresses.len() {
                            break;
                        }
                        if pending == 0 {
                            return Err(unwrap(&e));
                        }
                    }
                    Err(_) => {}
                }
                if start.elapsed() > CONNECT {
                    return Err(Error::Timeout);
                }
                if next < addresses.len() && wave.elapsed() >= STAGGER {
                    break;
                }
            }
        }
    }

    pub fn open(&self, key: &Key, limits: &Limits, from: Option<Space>) -> Result<Connection> {
        self.open_with(&self.tls, key, limits, from)
    }
    /// One that nobody else will use, and that speaks HTTP/1.1.
    pub fn open_alone(&self, key: &Key, limits: &Limits, from: Space) -> Result<Connection> {
        self.open_with(&self.tls1, key, limits, Some(from))
    }

    fn open_with(
        &self,
        config: &Arc<ClientConfig>,
        key: &Key,
        limits: &Limits,
        from: Option<Space>,
    ) -> Result<Connection> {
        let socket = self.connect(key, &limits.cancel, from).inspect_err(|_| {
            // It may have moved.
            lock(&self.found).retain(|k, _| k.0 != key.partition || k.1 != key.host);
        })?;
        let io = |e: io::Error| unwrap(&e);
        socket.set_nodelay(true).map_err(io)?;
        socket.set_read_timeout(Some(TICK)).map_err(io)?;
        socket.set_write_timeout(Some(TICK)).map_err(io)?;
        let mut tcp = Tcp {
            socket,
            limits: limits.clone(),
        };
        if !key.tls {
            return Ok(Connection {
                stream: io::BufReader::with_capacity(16 * 1024, Stream::Plain(tcp)),
                security: None,
                reused: false,
                h2: false,
            });
        }
        let bare = key.host.trim_start_matches('[').trim_end_matches(']');
        let bare = bare.strip_suffix('.').unwrap_or(bare);
        let name = ServerName::try_from(bare.to_string()).map_err(|_| Error::InvalidUrl)?;
        let mut tls = ClientConnection::new(config.clone(), name).map_err(|e| tls_error(&e))?;
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).map_err(|e| unwrap(&e))?;
        }
        // `rustls` has already said that it is good. Nothing has been asked for yet.
        if let (Some(r), Some(chain)) = (self.revoked(), tls.peer_certificates()) {
            let chain: Vec<&[u8]> = chain.iter().map(|c| c.as_ref()).collect();
            if r.has(&chain, &self.roots) {
                return Err(Error::Certificate(CertificateProblem::Revoked));
            }
        }
        let h2 = tls.alpn_protocol() == Some(b"h2");
        let security = describe(&tls);
        let stream = Stream::Tls(Box::new(rustls::StreamOwned::new(tls, tcp)));
        Ok(Connection {
            stream: io::BufReader::with_capacity(16 * 1024, stream),
            security: Some(Arc::new(security)),
            reused: false,
            h2,
        })
    }
}

fn describe(tls: &ClientConnection) -> Security {
    let (issuer, valid_from, valid_until) = tls
        .peer_certificates()
        .and_then(|c| x509::read(c.first()?))
        .unwrap_or_default();
    Security {
        protocol: match tls.protocol_version() {
            Some(rustls::ProtocolVersion::TLSv1_3) => "TLS 1.3".into(),
            Some(rustls::ProtocolVersion::TLSv1_2) => "TLS 1.2".into(),
            _ => String::new(),
        },
        cipher: tls
            .negotiated_cipher_suite()
            .and_then(|c| c.suite().as_str())
            .unwrap_or_default()
            .into(),
        issuer,
        valid_from,
        valid_until,
    }
}

/// Without IPv6 in this computer its addresses are not asked for: many servers of names are slow to say that there are
/// none, and the library of the system waits for both answers.
fn look_up(host: &str) -> Result<Vec<IpAddr>> {
    // `AI_ADDRCONFIG` of the libc of Linux.
    const ONLY_USABLE: i32 = 0x20;
    let hints = AddrInfoHints {
        flags: ONLY_USABLE,
        socktype: SockType::Stream.into(),
        ..AddrInfoHints::default()
    };
    match getaddrinfo(Some(host), None, Some(hints)) {
        Ok(all) => Ok(all.flatten().map(|a| a.sockaddr.ip()).collect()),
        Err(e) if matches!(e.kind(), LookupErrorKind::Again) => Err(Error::NamesSilent),
        Err(_) => Err(Error::NameNotFound),
    }
}

/// Without a way out of this computer. It is only used to explain better why a name was not found.
fn is_offline() -> bool {
    let up = |f: &str| {
        std::fs::read_to_string(f).is_ok_and(|t| {
            t.lines()
                .skip(1)
                .any(|l| l.split_whitespace().nth(1) == Some("00000000"))
        })
    };
    let six = || {
        std::fs::read_to_string("/proc/net/ipv6_route").is_ok_and(|t| {
            t.lines()
                .any(|l| l.starts_with(&"0".repeat(32)) && !l.trim_end().ends_with(" lo"))
        })
    };
    !up("/proc/net/route") && !six()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_near() {
        for (ip, s) in [
            ("127.9.9.9", Space::Own),
            ("0.0.0.0", Space::Own),
            ("::1", Space::Own),
            ("::", Space::Own),
            ("::ffff:127.0.0.1", Space::Own),
            ("::127.0.0.1", Space::Own),
            ("64:ff9b::7f00:1", Space::Own),
            ("10.1.2.3", Space::Local),
            ("172.31.0.1", Space::Local),
            ("192.168.1.1", Space::Local),
            ("169.254.169.254", Space::Local),
            ("100.64.0.1", Space::Local),
            ("fd00::1", Space::Local),
            ("fe80::1", Space::Local),
            ("::ffff:192.168.1.1", Space::Local),
            ("172.32.0.1", Space::Public),
            ("93.184.216.34", Space::Public),
            ("2606:4700::1111", Space::Public),
        ] {
            assert_eq!(Space::of(ip.parse().unwrap()), s, "{ip}");
        }
    }

    #[test]
    fn families_take_turns() {
        let ip = |s: &&str| s.parse::<IpAddr>().unwrap();
        let all = ["::1", "::2", "::3", "1.1.1.1", "2.2.2.2"].iter().map(ip);
        let out = ["::1", "1.1.1.1", "::2", "2.2.2.2", "::3"].iter().map(ip);
        assert_eq!(in_turns(all.collect()), out.collect::<Vec<_>>());
    }

    #[test]
    fn a_name_that_moves_inside() {
        let pool = Pool::new(RootCertStore::empty(), None, HashMap::new()).unwrap();
        let at = |ip: &str| vec![SocketAddr::new(ip.parse().unwrap(), 80)];
        let blocked = Err(Error::Blocked(Blocked::LocalNetwork));
        let go = |name: &str, ip: &str, from| pool.reachable(name, at(ip), from).map(|a| a.len());
        assert_eq!(go("malo.example", "93.184.216.34", None), Ok(1));
        let from = pool.space("malo.example");
        assert_eq!(from, Some(Space::Public));
        assert_eq!(go("malo.example", "192.168.1.1", from), blocked);
        assert_eq!(go("malo.example", "127.0.0.1", from), blocked);
        // The site of an office goes on being able to ask its own.
        assert_eq!(go("intranet.example", "10.0.0.5", None), Ok(1));
        let from = pool.space("intranet.example");
        assert_eq!(go("datos.example", "10.0.0.6", from), Ok(1));
        assert_eq!(go("datos.example", "127.0.0.1", from), blocked);
    }
}
