//! Everything that goes to the network or comes from it. See `browser/README.md`.
//!
//! `Fetcher` belongs to the main process: it is the only one that touches the network and the disk. Pages reach it
//! with messages, and who they are (`Client`) is written down there, not told by them.
#[cfg(test)]
mod azar;
pub mod cache;
mod conn;
pub mod cookies;
pub mod cors;
pub mod csp;
pub mod data;
pub mod date;
pub mod decode;
mod duplex;
pub mod fetch;
mod h2;
mod hpack;
pub mod hsts;
mod http1;
pub mod integrity;
pub mod mime;
pub mod revoked;
pub mod site;
pub mod types;
pub mod url;
pub mod ws;
mod x509;

pub use fetch::{Config, Fetcher, Held, Opened, escape_html};
pub use rustls::{RootCertStore, pki_types::CertificateDer};
pub use types::*;
pub use url::{Origin, Url};
