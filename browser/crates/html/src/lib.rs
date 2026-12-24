//! From the bytes of a page to its `Document`, by the WHATWG HTML standard, and back to text.
//!
//! ```
//! use lb_html::{Options, Parser, Step, parse};
//!
//! // All at once:
//! let page = parse(b"<p>Hola", Some("utf-8"), &Options::default());
//! assert_eq!(page.encoding, "UTF-8");
//!
//! // As it arrives, running its scripts:
//! let mut doc = lb_dom::Document::new();
//! let mut parser = Parser::new(Options { scripting: true, ..Options::default() }, None);
//! for piece in [&b"<p>a<script>1</scr"[..], b"ipt>b"] {
//!     parser.push(piece);
//!     while let Step::Script(script) = parser.run(&mut doc) {
//!         assert_eq!(doc.text(script), "1"); // Here it runs; it may call `parser.write`.
//!     }
//! }
//! parser.end();
//! while let Step::Script(_) = parser.run(&mut doc) {}
//! ```
mod encoding;
mod entities;
mod names;
mod parser;
mod serialize;
mod stack;
mod tokenizer;
mod tree;

pub use encoding::encoding_name;
pub use parser::{Parser, Step, parse_fragment};
pub use serialize::{SerializeOptions, escape, inner_html, outer_html, serialize};

use lb_dom::Document;

#[derive(Clone, Debug)]
pub struct Options {
    /// Whether the page can run scripts: with them, what is inside `<noscript>` is only text.
    pub scripting: bool,
    /// The page is the `srcdoc` of an `<iframe>`, which needs no doctype.
    pub srcdoc: bool,
    /// Whether `<template shadowrootmode>` makes shadow trees. Yes for pages, no for `innerHTML`.
    pub shadow_roots: bool,
    /// The encoding to suppose when nothing says which. `None`: UTF-8 if what has arrived is valid as such, and
    /// windows-1252 otherwise.
    pub fallback_encoding: Option<&'static str>,
    /// Elements nested deeper than this become siblings, as in the other browsers.
    pub max_depth: usize,
    /// Keep the parse errors, for development tools. It makes parsing slower.
    pub errors: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scripting: false,
            srcdoc: false,
            shadow_roots: false,
            fallback_encoding: None,
            max_depth: 512,
            errors: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ParseError {
    /// As the standard calls it: `unexpected-null-character`.
    pub code: &'static str,
    /// In UTF-16 units from the start of the text, with every line break counted as one.
    pub offset: usize,
}

/// A whole page.
#[derive(Clone, Debug)]
pub struct Parsed {
    pub document: Document,
    /// The standard name of the encoding it was in (`document.characterSet`).
    pub encoding: &'static str,
}

/// Parses a page that is already whole. `charset` is that of the `Content-Type` header.
pub fn parse(bytes: &[u8], charset: Option<&str>, options: &Options) -> Parsed {
    let mut charset = charset.map(str::to_owned);
    // Twice at most: a page parsed with a certain encoding never asks for another.
    loop {
        let mut document = Document::new();
        let mut parser = Parser::new(options.clone(), charset.as_deref());
        parser.push(bytes);
        parser.end();
        while let Step::Script(_) = parser.run(&mut document) {
            if parser.better_encoding().is_some() {
                break;
            }
        }
        match parser.better_encoding() {
            Some(better) => charset = Some(better.into()),
            None => {
                return Parsed {
                    document,
                    encoding: parser.encoding(),
                };
            }
        }
    }
}

/// Parses text that is already in Unicode, such as that of `DOMParser`.
pub fn parse_str(html: &str, options: &Options) -> Document {
    let mut document = Document::new();
    let mut parser = Parser::from_script(options.clone());
    let mut step = parser.write(&mut document, html);
    parser.end();
    while step != Step::Finished {
        step = parser.run(&mut document);
    }
    document
}
