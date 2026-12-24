use crate::{Origin, Url, csp::Policies};
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// In order and as they came. Names are compared without case; values are Latin-1, as in the standard.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Headers(pub Vec<(String, String)>);

impl Headers {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.0
            .iter()
            .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    /// All of them as one list, as `Headers.get` of the web does.
    pub fn joined(&self, name: &str) -> Option<String> {
        let all: Vec<&str> = self.all(name).collect();
        (!all.is_empty()).then(|| all.join(", "))
    }
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        self.remove(name);
        self.0.push((name.into(), value.into()));
    }
    pub fn add(&mut self, name: &str, value: impl Into<String>) {
        self.0.push((name.into(), value.into()));
    }
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }
    /// Whether a list such as `Cache-Control` or `Vary` has a word.
    pub fn has_token(&self, name: &str, token: &str) -> bool {
        self.all(name)
            .flat_map(|v| v.split(','))
            .any(|t| t.trim().eq_ignore_ascii_case(token))
    }
}

pub fn is_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

pub fn is_header_value(s: &str) -> bool {
    s.chars()
        .all(|c| !matches!(c, '\0' | '\r' | '\n') && c <= '\u{ff}')
        && s.trim_matches([' ', '\t']) == s
}

/// What it is for. It decides which policies apply and what is said in `Accept` and `Sec-Fetch-Dest`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Destination {
    #[default]
    Empty,
    Document,
    Frame,
    Style,
    Script,
    /// One that another script brings, and not the HTML. `'strict-dynamic'` trusts it as much as the one that asks.
    AddedScript,
    Worker,
    Image,
    Font,
    Media,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    Navigate,
    SameOrigin,
    #[default]
    NoCors,
    Cors,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Credentials {
    Omit,
    #[default]
    SameOrigin,
    Include,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Redirect {
    #[default]
    Follow,
    Error,
    Manual,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CacheMode {
    #[default]
    Default,
    /// Neither read nor written.
    NoStore,
    /// The network, and then it is written: reloading with shift.
    Reload,
    /// Asks whether what it has is still good: reloading.
    NoCache,
    /// What it has, even if it is old: going back.
    ForceCache,
    OnlyIfCached,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ReferrerPolicy {
    NoReferrer,
    NoReferrerWhenDowngrade,
    Origin,
    OriginWhenCrossOrigin,
    SameOrigin,
    StrictOrigin,
    #[default]
    StrictOriginWhenCrossOrigin,
    UnsafeUrl,
}

impl ReferrerPolicy {
    /// The last one that is understood, as the header says.
    pub fn parse(s: &str) -> Option<Self> {
        s.split(',').rev().find_map(|p| {
            Some(match p.trim().to_ascii_lowercase().as_str() {
                "no-referrer" | "never" => Self::NoReferrer,
                "no-referrer-when-downgrade" => Self::NoReferrerWhenDowngrade,
                "origin" => Self::Origin,
                "origin-when-cross-origin" => Self::OriginWhenCrossOrigin,
                "same-origin" => Self::SameOrigin,
                "strict-origin" => Self::StrictOrigin,
                "strict-origin-when-cross-origin" | "default" => Self::StrictOriginWhenCrossOrigin,
                "unsafe-url" | "always" => Self::UnsafeUrl,
                _ => return None,
            })
        })
    }

    /// What is told to `to` about coming from `from`.
    pub fn referrer(self, from: &Url, to: &Url) -> Option<String> {
        if !matches!(from.scheme(), "http" | "https") {
            return None;
        }
        let full = from.without_credentials().to_string();
        let origin = format!("{}/", from.origin());
        let full = if full.len() > 4096 {
            origin.clone()
        } else {
            full
        };
        let same = from.origin() == to.origin();
        let downgrade = from.origin().is_trustworthy() && !to.origin().is_trustworthy();
        match self {
            Self::NoReferrer => None,
            Self::NoReferrerWhenDowngrade => (!downgrade).then_some(full),
            Self::Origin => Some(origin),
            Self::OriginWhenCrossOrigin => Some(if same { full } else { origin }),
            Self::SameOrigin => same.then_some(full),
            Self::StrictOrigin => (!downgrade).then_some(origin),
            Self::StrictOriginWhenCrossOrigin if same => Some(full),
            Self::StrictOriginWhenCrossOrigin => (!downgrade).then_some(origin),
            Self::UnsafeUrl => Some(full),
        }
    }
}

/// The document that asks. The main process keeps it by itself: it does not believe what a page says about who it is.
#[derive(Clone, Debug)]
pub struct Client {
    pub url: Url,
    pub origin: Origin,
    /// That of the tab: cookies and cache are kept apart by it.
    pub top: Url,
    pub policies: Arc<Policies>,
    pub referrer: ReferrerPolicy,
}

impl Client {
    pub fn new(url: Url) -> Self {
        let origin = match url.origin() {
            Origin::Opaque(_) => Origin::new_opaque(),
            o => o,
        };
        Self {
            origin,
            top: url.clone(),
            url,
            policies: Arc::default(),
            referrer: ReferrerPolicy::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub url: Url,
    pub method: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    pub destination: Destination,
    pub mode: Mode,
    pub credentials: Credentials,
    pub redirect: Redirect,
    pub cache: CacheMode,
    pub referrer: Option<ReferrerPolicy>,
    /// Nobody: something that the person writes or opens.
    pub client: Option<Arc<Client>>,
    /// `nonce` of the element that asks, for `Content-Security-Policy`.
    pub nonce: String,
    pub max_body: usize,
}

/// As much as a page can load in one piece. What is saved to disk has no limit.
pub const MAX_BODY: usize = 128 * 1024 * 1024;

impl Request {
    pub fn get(url: Url) -> Self {
        Self {
            url,
            method: "GET".into(),
            headers: Headers::default(),
            body: vec![],
            destination: Destination::Empty,
            mode: Mode::NoCors,
            credentials: Credentials::SameOrigin,
            redirect: Redirect::Follow,
            cache: CacheMode::Default,
            referrer: None,
            client: None,
            nonce: String::new(),
            max_body: MAX_BODY,
        }
    }
    pub fn navigate(url: Url) -> Self {
        Self {
            destination: Destination::Document,
            mode: Mode::Navigate,
            credentials: Credentials::Include,
            ..Self::get(url)
        }
    }
    /// What a document loads by itself: images, styles, scripts and fonts.
    pub fn resource(url: Url, destination: Destination, client: Arc<Client>) -> Self {
        let cors = destination == Destination::Font;
        Self {
            destination,
            mode: if cors { Mode::Cors } else { Mode::NoCors },
            credentials: if cors {
                Credentials::SameOrigin
            } else {
                Credentials::Include
            },
            client: Some(client),
            ..Self::get(url)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tainting {
    #[default]
    Basic,
    Cors,
    /// From another site that has not allowed it: it can be shown but not read.
    Opaque,
    OpaqueRedirect,
}

/// For the padlock.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Security {
    pub protocol: String,
    pub cipher: String,
    pub issuer: String,
    /// Seconds since 1970.
    pub valid_from: i64,
    pub valid_until: i64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Head {
    /// The last one, after the redirections, with the fragment.
    pub url: Url,
    pub status: u16,
    pub status_text: String,
    pub headers: Headers,
    pub tainting: Tainting,
    pub redirected: bool,
    pub from_cache: bool,
    pub security: Option<Arc<Security>>,
}

impl Head {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Clone, Debug)]
pub struct Response {
    pub head: Head,
    pub body: Arc<Vec<u8>>,
}

impl std::ops::Deref for Response {
    type Target = Head;
    fn deref(&self) -> &Head {
        &self.head
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CertificateProblem {
    Expired,
    NotYetValid,
    WrongName,
    UnknownIssuer,
    Revoked,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blocked {
    MixedContent,
    Csp,
    Cors,
    Scheme,
    BadPort,
    FileAccess,
    /// The page does not want to be inside another.
    Framing,
    /// A page of the internet asking for something of this computer or of the house.
    LocalNetwork,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    InvalidUrl,
    NameNotFound,
    /// Those who know where each name is do not answer.
    NamesSilent,
    Offline,
    Refused,
    Timeout,
    ConnectionLost,
    Certificate(CertificateProblem),
    Tls,
    /// The server does not speak HTTP as it should.
    Protocol,
    TooBig,
    /// The process that unpacks bodies is not there, or it is not the one that was started.
    Unpack,
    TooManyRedirects,
    Blocked(Blocked),
    FileNotFound,
    FileDenied,
    NotCached,
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidUrl => "la dirección no es válida",
            Self::NameNotFound => "no existe ningún sitio con ese nombre",
            Self::NamesSilent => "el servicio de nombres (DNS) no contesta",
            Self::Offline => "no hay conexión",
            Self::Refused => "el sitio no acepta la conexión",
            Self::Timeout => "el sitio tarda demasiado en responder",
            Self::ConnectionLost => "la conexión se ha cortado",
            Self::Certificate(CertificateProblem::Expired) => {
                "el certificado del sitio ha caducado"
            }
            Self::Certificate(CertificateProblem::NotYetValid) => {
                "el certificado del sitio todavía no vale"
            }
            Self::Certificate(CertificateProblem::WrongName) => "el certificado es de otro sitio",
            Self::Certificate(CertificateProblem::UnknownIssuer) => {
                "no se reconoce a quien firma el certificado"
            }
            Self::Certificate(CertificateProblem::Revoked) => "el certificado está anulado",
            Self::Certificate(CertificateProblem::Other) => {
                "el certificado del sitio no es correcto"
            }
            Self::Tls => "no se ha podido acordar una conexión segura",
            Self::Protocol => "la respuesta del sitio no se entiende",
            Self::TooBig => "la respuesta es demasiado grande",
            Self::Unpack => "no se pudo descomprimir la respuesta",
            Self::TooManyRedirects => "el sitio redirige sin parar",
            Self::Blocked(Blocked::MixedContent) => "contenido sin cifrar en una página segura",
            Self::Blocked(Blocked::Csp) => "la política de la página no lo permite",
            Self::Blocked(Blocked::Cors) => "el otro sitio no permite leerlo desde este",
            Self::Blocked(Blocked::Scheme) => "ese tipo de dirección no se puede abrir",
            Self::Blocked(Blocked::BadPort) => "ese puerto está reservado para otros usos",
            Self::Blocked(Blocked::Framing) => "la página no se deja poner dentro de otra",
            Self::Blocked(Blocked::LocalNetwork) => {
                "una página de internet no puede pedir nada a este equipo ni a su red"
            }
            Self::Blocked(Blocked::FileAccess) => "una página no puede leer archivos del equipo",
            Self::FileNotFound => "el archivo no existe",
            Self::FileDenied => "no hay permiso para leer el archivo",
            Self::NotCached => "no hay copia guardada",
            Self::Cancelled => "cancelado",
        })
    }
}
impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Cheap to clone; all the clones are cancelled at once.
#[derive(Clone, Default, Debug)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}
