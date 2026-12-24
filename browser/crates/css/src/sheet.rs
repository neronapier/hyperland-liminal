//! Style sheets.
use std::sync::Arc;

/// Who wrote it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Origin {
    Browser,
    User,
    Author,
}

#[derive(Clone, Debug)]
pub struct Stylesheet {
    pub origin: Origin,
    /// Its address, to resolve those inside. `None`: the one of the document.
    pub url: Option<Arc<str>>,
}

impl Stylesheet {
    /// It never fails: what is not understood is skipped, as the specification says.
    pub fn parse(_text: &str, origin: Origin) -> Self {
        Self { origin, url: None }
    }
}
