//! Provisional: takes everything as text.
use crate::ParseError;
use crate::tree::Builder;

pub(crate) struct Tokenizer;

impl Tokenizer {
    pub(crate) fn new(_errors: bool) -> Self {
        Self
    }
    pub(crate) fn errors(&self) -> &[ParseError] {
        &[]
    }
    pub(crate) fn feed(&mut self, text: &str, to: &mut Builder) -> usize {
        to.text(text);
        text.len()
    }
    pub(crate) fn finish(&mut self, _to: &mut Builder) {}
}
