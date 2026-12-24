//! URLs, as in <https://url.spec.whatwg.org/>. Only the tables of international domain names come from a library.
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

/// Nothing longer is accepted, from a page or from the network.
pub const MAX_LENGTH: usize = 2 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Host {
    Domain(String),
    Ipv4(Ipv4Addr),
    Ipv6(Ipv6Addr),
    Opaque(String),
    Empty,
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(d) | Self::Opaque(d) => f.write_str(d),
            Self::Ipv4(a) => write!(f, "{a}"),
            Self::Ipv6(a) => write!(f, "[{}]", ipv6_text(*a)),
            Self::Empty => Ok(()),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Path {
    Opaque(String),
    List(Vec<String>),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Url {
    scheme: String,
    username: String,
    password: String,
    host: Option<Host>,
    port: Option<u16>,
    path: Path,
    query: Option<String>,
    fragment: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ParseError;

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("la dirección no es válida")
    }
}
impl std::error::Error for ParseError {}

/// Who a page is, for everything that is kept apart by site.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Origin {
    Tuple(String, Host, Option<u16>),
    /// Equal only to itself. `0` is for those that nobody will compare.
    Opaque(u64),
}

impl Origin {
    pub fn new_opaque() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self::Opaque(NEXT.fetch_add(1, Ordering::Relaxed))
    }
    pub fn is_opaque(&self) -> bool {
        matches!(self, Self::Opaque(_))
    }
    /// Reached without anyone in the middle: over TLS, or without leaving the computer.
    pub fn is_trustworthy(&self) -> bool {
        match self {
            Self::Tuple(scheme, host, _) => {
                matches!(scheme.as_str(), "https" | "wss") || host.is_loopback()
            }
            Self::Opaque(_) => false,
        }
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tuple(scheme, host, port) => {
                write!(f, "{scheme}://{host}")?;
                port.map_or(Ok(()), |p| write!(f, ":{p}"))
            }
            Self::Opaque(_) => f.write_str("null"),
        }
    }
}

impl Host {
    pub fn is_loopback(&self) -> bool {
        match self {
            Self::Domain(d) => {
                let d = d.strip_suffix('.').unwrap_or(d);
                d == "localhost" || d.ends_with(".localhost")
            }
            Self::Ipv4(a) => a.is_loopback(),
            Self::Ipv6(a) => a.is_loopback(),
            _ => false,
        }
    }
}

pub fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

fn is_special(scheme: &str) -> bool {
    scheme == "file" || default_port(scheme).is_some()
}

#[derive(Clone, Copy)]
enum Set {
    Control,
    Fragment,
    Query,
    SpecialQuery,
    Path,
    Userinfo,
    Component,
    Form,
}

impl Set {
    fn has(self, b: u8) -> bool {
        if !(0x20..0x7f).contains(&b) {
            return true;
        }
        match self {
            Self::Control => false,
            Self::Fragment => matches!(b, b' ' | b'"' | b'<' | b'>' | b'`'),
            Self::Query => matches!(b, b' ' | b'"' | b'#' | b'<' | b'>'),
            Self::SpecialQuery => b == b'\'' || Self::Query.has(b),
            Self::Path => matches!(b, b'?' | b'^' | b'`' | b'{' | b'}') || Self::Query.has(b),
            Self::Userinfo => {
                matches!(
                    b,
                    b'/' | b':' | b';' | b'=' | b'@' | b'[' | b'\\' | b']' | b'|'
                ) || Self::Path.has(b)
            }
            Self::Component => {
                matches!(b, b'$' | b'%' | b'&' | b'+' | b',') || Self::Userinfo.has(b)
            }
            Self::Form => matches!(b, b'!' | b'\'' | b'(' | b')' | b'~') || Self::Component.has(b),
        }
    }
}

fn encode_byte(out: &mut String, b: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(HEX[usize::from(b >> 4)] as char);
    out.push(HEX[usize::from(b & 15)] as char);
}

fn encode_char(out: &mut String, c: char, set: Set) {
    let mut buffer = [0; 4];
    for &b in c.encode_utf8(&mut buffer).as_bytes() {
        if set.has(b) {
            encode_byte(out, b);
        } else {
            out.push(b as char);
        }
    }
}

fn encode(text: &str, set: Set) -> String {
    let mut out = String::with_capacity(text.len());
    text.chars().for_each(|c| encode_char(&mut out, c, set));
    out
}

/// As `encodeURIComponent` does, more or less: for what goes inside a query.
pub fn encode_component(text: &str) -> String {
    encode(text, Set::Component)
}

pub fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(a), Some(b)) = (hex(bytes.get(i + 1)), hex(bytes.get(i + 2)))
        {
            out.push((a * 16 + b) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// `application/x-www-form-urlencoded`, both ways: `URLSearchParams` and the forms.
pub fn form_parse(text: &str) -> Vec<(String, String)> {
    let part = |s: &str| {
        String::from_utf8_lossy(&percent_decode(s.replace('+', " ").as_bytes())).into_owned()
    };
    text.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (part(k), part(v))
        })
        .collect()
}

pub fn form_serialize<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut out = String::new();
    for (k, v) in pairs {
        if !out.is_empty() {
            out.push('&');
        }
        for (i, t) in [k, v].into_iter().enumerate() {
            if i == 1 {
                out.push('=');
            }
            for c in t.chars() {
                if c == ' ' {
                    out.push('+');
                } else {
                    encode_char(&mut out, c, Set::Form);
                }
            }
        }
    }
    out
}

fn forbidden_host(c: char) -> bool {
    matches!(
        c,
        '\0' | '\t'
            | '\n'
            | '\r'
            | ' '
            | '#'
            | '/'
            | ':'
            | '<'
            | '>'
            | '?'
            | '@'
            | '['
            | '\\'
            | ']'
            | '^'
            | '|'
    )
}

fn forbidden_domain(c: char) -> bool {
    forbidden_host(c) || c <= '\u{1f}' || c == '%' || c == '\u{7f}'
}

fn parse_host(input: &str, opaque: bool) -> Result<Host, ParseError> {
    if let Some(rest) = input.strip_prefix('[') {
        let inside = rest.strip_suffix(']').ok_or(ParseError)?;
        return parse_ipv6(inside).map(Host::Ipv6);
    }
    if opaque {
        if input.contains(forbidden_host) {
            return Err(ParseError);
        }
        return Ok(Host::Opaque(encode(input, Set::Control)));
    }
    let bytes = percent_decode(input.as_bytes());
    let domain = String::from_utf8_lossy(&bytes);
    // The library works in time proportional to the square of a label: names this long do not exist.
    if domain.len() > 4096 {
        return Err(ParseError);
    }
    // A name already in ASCII is taken as it is, even with a label that no international name would give.
    let ascii = if domain.is_ascii() {
        domain.to_ascii_lowercase()
    } else {
        idna::domain_to_ascii_cow(domain.as_bytes(), idna::AsciiDenyList::EMPTY)
            .map_err(|_| ParseError)?
            .into_owned()
    };
    if ascii.is_empty() || ascii.contains(forbidden_domain) {
        return Err(ParseError);
    }
    if ends_in_number(&ascii) {
        return parse_ipv4(&ascii).map(Host::Ipv4);
    }
    Ok(Host::Domain(ascii))
}

fn ends_in_number(host: &str) -> bool {
    let mut parts = host.rsplit('.');
    let mut last = parts.next().unwrap_or_default();
    if last.is_empty() {
        match parts.next() {
            Some(l) => last = l,
            None => return false,
        }
    }
    (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())) || ipv4_number(last).is_some()
}

/// A number too big is a very big one: it will be out of range all the same.
fn ipv4_number(s: &str) -> Option<u64> {
    let (digits, radix) = match s.as_bytes() {
        [] => return None,
        [b'0', b'x' | b'X', ..] => (&s[2..], 16),
        [b'0', _, ..] => (&s[1..], 8),
        _ => (s, 10),
    };
    digits.chars().try_fold(0u64, |n, c| {
        let d = c.to_digit(radix)?;
        Some(
            n.saturating_mul(u64::from(radix))
                .saturating_add(u64::from(d)),
        )
    })
}

fn parse_ipv4(s: &str) -> Result<Ipv4Addr, ParseError> {
    let parts: Vec<&str> = s.strip_suffix('.').unwrap_or(s).split('.').collect();
    if parts.len() > 4 {
        return Err(ParseError);
    }
    let numbers = parts
        .iter()
        .map(|p| ipv4_number(p).ok_or(ParseError))
        .collect::<Result<Vec<_>, _>>()?;
    let (last, first) = numbers.split_last().ok_or(ParseError)?;
    if first.iter().any(|n| *n > 255) || *last >= 256u64.pow(5 - numbers.len() as u32) {
        return Err(ParseError);
    }
    let head: u64 = first
        .iter()
        .enumerate()
        .map(|(i, n)| n << (8 * (3 - i)))
        .sum();
    u32::try_from(head + last)
        .map(Ipv4Addr::from)
        .map_err(|_| ParseError)
}

fn parse_ipv6(s: &str) -> Result<Ipv6Addr, ParseError> {
    // The library of Rust accepts the same, except for the dotted numbers with zeros ahead, which it refuses too.
    let ok = s
        .bytes()
        .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'));
    if !ok {
        return Err(ParseError);
    }
    s.parse().map_err(|_| ParseError)
}

/// With the longest run of zeros shortened, and never with dots inside, unlike `Ipv6Addr`.
fn ipv6_text(a: Ipv6Addr) -> String {
    let p = a.segments();
    let (mut best, mut at) = ((0, 1), 0);
    while at < 8 {
        let run = p[at..].iter().take_while(|x| **x == 0).count();
        if run > best.1 {
            best = (at, run);
        }
        at += run.max(1);
    }
    let join = |s: &[u16]| {
        s.iter()
            .map(|x| format!("{x:x}"))
            .collect::<Vec<_>>()
            .join(":")
    };
    if best.1 < 2 {
        return join(&p);
    }
    format!("{}::{}", join(&p[..best.0]), join(&p[best.0 + best.1..]))
}

fn is_drive(s: &str) -> bool {
    matches!(s.as_bytes(), [a, b':' | b'|'] if a.is_ascii_alphabetic())
}
fn is_normal_drive(s: &str) -> bool {
    matches!(s.as_bytes(), [a, b':'] if a.is_ascii_alphabetic())
}
fn starts_with_drive(s: &[char]) -> bool {
    matches!(s, [a, ':' | '|'] | [a, ':' | '|', '/' | '\\' | '?' | '#', ..] if a.is_ascii_alphabetic())
}
fn is_single_dot(s: &str) -> bool {
    s == "." || s.eq_ignore_ascii_case("%2e")
}
fn is_double_dot(s: &str) -> bool {
    s == ".."
        || [".%2e", "%2e.", "%2e%2e"]
            .iter()
            .any(|d| s.eq_ignore_ascii_case(d))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    SchemeStart,
    Scheme,
    NoScheme,
    SpecialRelativeOrAuthority,
    PathOrAuthority,
    Relative,
    RelativeSlash,
    SpecialAuthoritySlashes,
    SpecialAuthorityIgnoreSlashes,
    Authority,
    Host,
    Hostname,
    Port,
    File,
    FileSlash,
    FileHost,
    PathStart,
    Path,
    OpaquePath,
    Query,
    Fragment,
}

impl Url {
    fn blank() -> Self {
        Self {
            scheme: String::new(),
            username: String::new(),
            password: String::new(),
            host: None,
            port: None,
            path: Path::List(vec![]),
            query: None,
            fragment: None,
        }
    }

    pub fn parse(input: &str, base: Option<&Self>) -> Result<Self, ParseError> {
        if input.len() > MAX_LENGTH {
            return Err(ParseError);
        }
        let trimmed = input.trim_matches(|c| c <= ' ');
        let mut url = Self::blank();
        run(&mut url, trimmed, base, None)?;
        Ok(url)
    }

    pub fn join(&self, input: &str) -> Result<Self, ParseError> {
        Self::parse(input, Some(self))
    }

    pub fn is_special(&self) -> bool {
        is_special(&self.scheme)
    }
    pub fn scheme(&self) -> &str {
        &self.scheme
    }
    pub fn username(&self) -> &str {
        &self.username
    }
    pub fn password(&self) -> &str {
        &self.password
    }
    pub fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }
    /// `hostname`: without the port.
    pub fn hostname(&self) -> String {
        self.host
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default()
    }
    pub fn port(&self) -> Option<u16> {
        self.port
    }
    pub fn port_or_default(&self) -> Option<u16> {
        self.port.or_else(|| default_port(&self.scheme))
    }
    /// `host`: with the port, if it is not the usual one.
    pub fn host_and_port(&self) -> String {
        match self.port {
            Some(p) => format!("{}:{p}", self.hostname()),
            None => self.hostname(),
        }
    }
    pub fn path(&self) -> String {
        match &self.path {
            Path::Opaque(p) => p.clone(),
            Path::List(l) => l.iter().flat_map(|s| ["/", s]).collect(),
        }
    }
    pub fn has_opaque_path(&self) -> bool {
        matches!(self.path, Path::Opaque(_))
    }
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }
    pub fn fragment(&self) -> Option<&str> {
        self.fragment.as_deref()
    }
    /// What goes in the first line of a request.
    pub fn request_target(&self) -> String {
        let mut t = self.path();
        if t.is_empty() {
            t.push('/');
        }
        if let Some(q) = &self.query {
            t.push('?');
            t.push_str(q);
        }
        t
    }
    pub fn without_fragment(&self) -> Self {
        Self {
            fragment: None,
            ..self.clone()
        }
    }
    /// The one that can be told to others (`Referer`): without user, password or fragment.
    pub fn without_credentials(&self) -> Self {
        Self {
            username: String::new(),
            password: String::new(),
            fragment: None,
            ..self.clone()
        }
    }
    pub fn equals_without_fragment(&self, other: &Self) -> bool {
        self.without_fragment() == other.without_fragment()
    }

    pub fn origin(&self) -> Origin {
        match (self.scheme.as_str(), &self.host) {
            ("blob", _) => match Self::parse(&self.path(), None) {
                Ok(u) if matches!(u.scheme(), "http" | "https") => u.origin(),
                _ => Origin::Opaque(0),
            },
            ("http" | "https" | "ws" | "wss" | "ftp", Some(h)) => {
                Origin::Tuple(self.scheme.clone(), h.clone(), self.port)
            }
            _ => Origin::Opaque(0),
        }
    }

    /// The decoded path of a `file:` address of this computer.
    pub fn to_file_path(&self) -> Option<std::path::PathBuf> {
        use std::os::unix::ffi::OsStringExt;
        if self.scheme != "file" || !matches!(self.host, None | Some(Host::Empty)) {
            return None;
        }
        let bytes = percent_decode(self.path().as_bytes());
        (!bytes.contains(&0)).then(|| std::ffi::OsString::from_vec(bytes).into())
    }

    pub fn from_file_path(path: &std::path::Path) -> Option<Self> {
        use std::os::unix::ffi::OsStrExt;
        if !path.is_absolute() {
            return None;
        }
        let mut text = String::from("file://");
        for &b in path.as_os_str().as_bytes() {
            if Set::Path.has(b) || matches!(b, b'%' | b'\\') {
                encode_byte(&mut text, b);
            } else {
                text.push(b as char);
            }
        }
        Self::parse(&text, None).ok()
    }

    fn cannot_have_credentials_or_port(&self) -> bool {
        matches!(self.host, None | Some(Host::Empty)) || self.scheme == "file"
    }

    fn shorten(&mut self) {
        if let Path::List(l) = &mut self.path
            && !(self.scheme == "file" && l.len() == 1 && is_normal_drive(&l[0]))
        {
            l.pop();
        }
    }

    fn push_segment(&mut self, s: String) {
        if let Path::List(l) = &mut self.path {
            l.push(s);
        }
    }

    fn set_with(&mut self, value: &str, state: State) {
        if value.len() > MAX_LENGTH {
            return;
        }
        // What was understood before an error stays: `host = "a.b:wrong"` changes the name and not the port.
        let _ = run(self, value, None, Some(state));
    }

    // The setters of `URL` and `Location`: a value that does not fit is ignored, as the standard says.
    pub fn set_protocol(&mut self, v: &str) {
        self.set_with(&format!("{v}:"), State::SchemeStart);
    }
    pub fn set_username(&mut self, v: &str) {
        if !self.cannot_have_credentials_or_port() {
            self.username = encode(v, Set::Userinfo);
        }
    }
    pub fn set_password(&mut self, v: &str) {
        if !self.cannot_have_credentials_or_port() {
            self.password = encode(v, Set::Userinfo);
        }
    }
    pub fn set_host(&mut self, v: &str) {
        if !self.has_opaque_path() {
            self.set_with(v, State::Host);
        }
    }
    pub fn set_hostname(&mut self, v: &str) {
        if !self.has_opaque_path() {
            self.set_with(v, State::Hostname);
        }
    }
    pub fn set_port(&mut self, v: &str) {
        if self.cannot_have_credentials_or_port() {
            return;
        }
        if v.is_empty() {
            self.port = None;
        } else {
            self.set_with(v, State::Port);
        }
    }
    pub fn set_path(&mut self, v: &str) {
        if !self.has_opaque_path() {
            let mut copy = self.clone();
            copy.path = Path::List(vec![]);
            if run(&mut copy, v, None, Some(State::PathStart)).is_ok() {
                *self = copy;
            }
        }
    }
    pub fn set_query(&mut self, v: &str) {
        if v.is_empty() {
            self.query = None;
            return;
        }
        self.query = Some(String::new());
        self.set_with(v.strip_prefix('?').unwrap_or(v), State::Query);
    }
    pub fn set_fragment(&mut self, v: &str) {
        if v.is_empty() {
            self.fragment = None;
            return;
        }
        self.fragment = Some(String::new());
        self.set_with(v.strip_prefix('#').unwrap_or(v), State::Fragment);
    }
}

/// The state machine of the standard. `only` is its "state override", used by the setters.
fn run(
    url: &mut Url,
    input: &str,
    base: Option<&Url>,
    only: Option<State>,
) -> Result<(), ParseError> {
    let chars: Vec<char> = input
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let mut state = only.unwrap_or(State::SchemeStart);
    let mut buffer = String::new();
    let (mut at_seen, mut brackets, mut password_seen) = (false, false, false);
    let mut i = 0;
    let over = only.is_some();
    loop {
        let c = chars.get(i).copied();
        let rest = chars.get(i + 1..).unwrap_or_default();
        let special = url.is_special();
        match state {
            State::SchemeStart => match c {
                Some(a) if a.is_ascii_alphabetic() => {
                    buffer.push(a.to_ascii_lowercase());
                    state = State::Scheme;
                }
                _ if !over => {
                    state = State::NoScheme;
                    continue;
                }
                _ => return Err(ParseError),
            },
            State::Scheme => match c {
                Some(a) if a.is_ascii_alphanumeric() || matches!(a, '+' | '-' | '.') => {
                    buffer.push(a.to_ascii_lowercase());
                }
                Some(':') => {
                    if over {
                        if special != is_special(&buffer)
                            || (buffer == "file"
                                && (!url.username.is_empty()
                                    || !url.password.is_empty()
                                    || url.port.is_some()))
                            || (url.scheme == "file"
                                && matches!(url.host, None | Some(Host::Empty)))
                        {
                            return Ok(());
                        }
                        url.scheme = std::mem::take(&mut buffer);
                        if url.port == default_port(&url.scheme) {
                            url.port = None;
                        }
                        return Ok(());
                    }
                    url.scheme = std::mem::take(&mut buffer);
                    if url.scheme == "file" {
                        state = State::File;
                    } else if url.is_special() {
                        state = if base.is_some_and(|b| b.scheme == url.scheme) {
                            State::SpecialRelativeOrAuthority
                        } else {
                            State::SpecialAuthoritySlashes
                        };
                    } else if rest.first() == Some(&'/') {
                        state = State::PathOrAuthority;
                        i += 1;
                    } else {
                        url.path = Path::Opaque(String::new());
                        state = State::OpaquePath;
                    }
                }
                _ if !over => {
                    buffer.clear();
                    state = State::NoScheme;
                    i = 0;
                    continue;
                }
                _ => return Err(ParseError),
            },
            State::NoScheme => {
                let base = base.ok_or(ParseError)?;
                if base.has_opaque_path() {
                    if c != Some('#') {
                        return Err(ParseError);
                    }
                    *url = base.clone();
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                } else {
                    state = if base.scheme == "file" {
                        State::File
                    } else {
                        State::Relative
                    };
                    continue;
                }
            }
            State::SpecialRelativeOrAuthority => {
                if c == Some('/') && rest.first() == Some(&'/') {
                    state = State::SpecialAuthorityIgnoreSlashes;
                    i += 1;
                } else {
                    state = State::Relative;
                    continue;
                }
            }
            State::PathOrAuthority => {
                if c == Some('/') {
                    state = State::Authority;
                } else {
                    state = State::Path;
                    continue;
                }
            }
            State::Relative => {
                let base = base.ok_or(ParseError)?;
                url.scheme.clone_from(&base.scheme);
                if c == Some('/') || (url.is_special() && c == Some('\\')) {
                    state = State::RelativeSlash;
                } else {
                    let scheme = std::mem::take(&mut url.scheme);
                    *url = Url {
                        scheme,
                        fragment: None,
                        ..base.clone()
                    };
                    match c {
                        Some('?') => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        Some(_) => {
                            url.query = None;
                            url.shorten();
                            state = State::Path;
                            continue;
                        }
                        None => {}
                    }
                }
            }
            State::RelativeSlash => {
                if special && matches!(c, Some('/' | '\\')) {
                    state = State::SpecialAuthorityIgnoreSlashes;
                } else if c == Some('/') {
                    state = State::Authority;
                } else {
                    let base = base.ok_or(ParseError)?;
                    url.username.clone_from(&base.username);
                    url.password.clone_from(&base.password);
                    url.host.clone_from(&base.host);
                    url.port = base.port;
                    state = State::Path;
                    continue;
                }
            }
            State::SpecialAuthoritySlashes => {
                state = State::SpecialAuthorityIgnoreSlashes;
                if c == Some('/') && rest.first() == Some(&'/') {
                    i += 1;
                } else {
                    continue;
                }
            }
            State::SpecialAuthorityIgnoreSlashes => {
                if !matches!(c, Some('/' | '\\')) {
                    state = State::Authority;
                    continue;
                }
            }
            State::Authority => match c {
                Some('@') => {
                    if at_seen {
                        buffer.insert_str(0, "%40");
                    }
                    at_seen = true;
                    for a in buffer.chars() {
                        if a == ':' && !password_seen {
                            password_seen = true;
                        } else if password_seen {
                            encode_char(&mut url.password, a, Set::Userinfo);
                        } else {
                            encode_char(&mut url.username, a, Set::Userinfo);
                        }
                    }
                    buffer.clear();
                }
                None | Some('/' | '?' | '#') => {
                    if at_seen && buffer.is_empty() {
                        return Err(ParseError);
                    }
                    i -= buffer.chars().count();
                    buffer.clear();
                    state = State::Host;
                    continue;
                }
                Some('\\') if special => {
                    if at_seen && buffer.is_empty() {
                        return Err(ParseError);
                    }
                    i -= buffer.chars().count();
                    buffer.clear();
                    state = State::Host;
                    continue;
                }
                Some(a) => buffer.push(a),
            },
            State::Host | State::Hostname => {
                let end = matches!(c, None | Some('/' | '?' | '#')) || (special && c == Some('\\'));
                if over && url.scheme == "file" {
                    state = State::FileHost;
                    continue;
                } else if c == Some(':') && !brackets {
                    if buffer.is_empty() || only == Some(State::Hostname) {
                        return Err(ParseError);
                    }
                    url.host = Some(parse_host(&buffer, !special)?);
                    buffer.clear();
                    state = State::Port;
                } else if end {
                    if special && buffer.is_empty() {
                        return Err(ParseError);
                    }
                    if over
                        && buffer.is_empty()
                        && (!url.username.is_empty()
                            || !url.password.is_empty()
                            || url.port.is_some())
                    {
                        return Err(ParseError);
                    }
                    url.host = Some(if buffer.is_empty() {
                        Host::Empty
                    } else {
                        parse_host(&buffer, !special)?
                    });
                    buffer.clear();
                    state = State::PathStart;
                    if over {
                        return Ok(());
                    }
                    continue;
                } else if let Some(a) = c {
                    match a {
                        '[' => brackets = true,
                        ']' => brackets = false,
                        _ => {}
                    }
                    buffer.push(a);
                }
            }
            State::Port => match c {
                Some(a) if a.is_ascii_digit() => buffer.push(a),
                _ if matches!(c, None | Some('/' | '?' | '#'))
                    || (special && c == Some('\\'))
                    || over =>
                {
                    if !buffer.is_empty() {
                        let digits = buffer.trim_start_matches('0');
                        let port: u16 = if digits.is_empty() {
                            0
                        } else {
                            digits.parse().map_err(|_| ParseError)?
                        };
                        url.port = (default_port(&url.scheme) != Some(port)).then_some(port);
                        buffer.clear();
                        if over {
                            return Ok(());
                        }
                    }
                    if over {
                        return Err(ParseError);
                    }
                    state = State::PathStart;
                    continue;
                }
                _ => return Err(ParseError),
            },
            State::File => {
                url.scheme = "file".into();
                url.host = Some(Host::Empty);
                if matches!(c, Some('/' | '\\')) {
                    state = State::FileSlash;
                } else if let Some(base) = base.filter(|b| b.scheme == "file") {
                    url.host.clone_from(&base.host);
                    url.path.clone_from(&base.path);
                    url.query.clone_from(&base.query);
                    match c {
                        Some('?') => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        Some(_) => {
                            url.query = None;
                            if starts_with_drive(&chars[i..]) {
                                url.path = Path::List(vec![]);
                            } else {
                                url.shorten();
                            }
                            state = State::Path;
                            continue;
                        }
                        None => {}
                    }
                } else {
                    state = State::Path;
                    continue;
                }
            }
            State::FileSlash => {
                if matches!(c, Some('/' | '\\')) {
                    state = State::FileHost;
                } else {
                    if let Some(base) = base.filter(|b| b.scheme == "file") {
                        url.host.clone_from(&base.host);
                        if !starts_with_drive(chars.get(i..).unwrap_or_default())
                            && let Path::List(l) = &base.path
                            && let Some(d) = l.first().filter(|d| is_normal_drive(d))
                        {
                            url.push_segment(d.clone());
                        }
                    }
                    state = State::Path;
                    continue;
                }
            }
            State::FileHost => match c {
                None | Some('/' | '\\' | '?' | '#') => {
                    if !over && is_drive(&buffer) {
                        state = State::Path;
                    } else if buffer.is_empty() {
                        url.host = Some(Host::Empty);
                        if over {
                            return Ok(());
                        }
                        state = State::PathStart;
                    } else {
                        let host = parse_host(&buffer, !special)?;
                        url.host = Some(if host == Host::Domain("localhost".into()) {
                            Host::Empty
                        } else {
                            host
                        });
                        if over {
                            return Ok(());
                        }
                        buffer.clear();
                        state = State::PathStart;
                    }
                    continue;
                }
                Some(a) => buffer.push(a),
            },
            State::PathStart => {
                if special {
                    state = State::Path;
                    if !matches!(c, Some('/' | '\\')) {
                        continue;
                    }
                } else if !over && c == Some('?') {
                    url.query = Some(String::new());
                    state = State::Query;
                } else if !over && c == Some('#') {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                } else if c.is_some() {
                    state = State::Path;
                    if c != Some('/') {
                        continue;
                    }
                } else if over && url.host.is_none() {
                    url.push_segment(String::new());
                }
            }
            State::Path => {
                let slash = c == Some('/') || (special && c == Some('\\'));
                if c.is_none() || slash || (!over && matches!(c, Some('?' | '#'))) {
                    if is_double_dot(&buffer) {
                        url.shorten();
                        if !slash {
                            url.push_segment(String::new());
                        }
                    } else if is_single_dot(&buffer) {
                        if !slash {
                            url.push_segment(String::new());
                        }
                    } else {
                        if url.scheme == "file"
                            && matches!(&url.path, Path::List(l) if l.is_empty())
                            && is_drive(&buffer)
                        {
                            buffer.replace_range(1..2, ":");
                        }
                        url.push_segment(std::mem::take(&mut buffer));
                    }
                    buffer.clear();
                    match c {
                        Some('?') => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        _ => {}
                    }
                } else if let Some(a) = c {
                    encode_char(&mut buffer, a, Set::Path);
                }
            }
            State::OpaquePath => match c {
                Some('?') => {
                    url.query = Some(String::new());
                    state = State::Query;
                }
                Some('#') => {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                }
                Some(a) => {
                    if let Path::Opaque(p) = &mut url.path {
                        if a == ' ' && matches!(rest.first(), Some('?' | '#')) {
                            p.push_str("%20");
                        } else {
                            encode_char(p, a, Set::Control);
                        }
                    }
                }
                None => {}
            },
            State::Query => match c {
                Some('#') if !over => {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                }
                Some(a) => {
                    let set = if special {
                        Set::SpecialQuery
                    } else {
                        Set::Query
                    };
                    encode_char(url.query.get_or_insert_default(), a, set);
                }
                None => {}
            },
            State::Fragment => {
                if let Some(a) = c {
                    encode_char(url.fragment.get_or_insert_default(), a, Set::Fragment);
                }
            }
        }
        if c.is_none() {
            return Ok(());
        }
        i += 1;
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.scheme)?;
        if let Some(h) = &self.host {
            f.write_str("//")?;
            if !self.username.is_empty() || !self.password.is_empty() {
                f.write_str(&self.username)?;
                if !self.password.is_empty() {
                    write!(f, ":{}", self.password)?;
                }
                f.write_str("@")?;
            }
            write!(f, "{h}")?;
            if let Some(p) = self.port {
                write!(f, ":{p}")?;
            }
        } else if matches!(&self.path, Path::List(l) if l.len() > 1 && l[0].is_empty()) {
            f.write_str("/.")?;
        }
        f.write_str(&self.path())?;
        if let Some(q) = &self.query {
            write!(f, "?{q}")?;
        }
        if let Some(x) = &self.fragment {
            write!(f, "#{x}")?;
        }
        Ok(())
    }
}

impl std::str::FromStr for Url {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Self, ParseError> {
        Self::parse(s, None)
    }
}
