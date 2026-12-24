//! The stack of open elements.
//!
//! A page can open a million elements and then ask, a million times, whether there is a `<p>` among them. So nothing
//! here walks the stack: each entry knows where the nearest limit below it is, and each name where its entries are.
use crate::names::Name;
use lb_dom::{Namespace, NodeId};
use std::collections::HashMap;

/// What an element means to the parser. The first ones are limits: see `Entry::limits`.
pub(crate) mod is {
    pub(crate) const SCOPE: u16 = 1;
    pub(crate) const LIST: u16 = 1 << 1;
    pub(crate) const BUTTON: u16 = 1 << 2;
    pub(crate) const TABLE: u16 = 1 << 3;
    pub(crate) const SPECIAL: u16 = 1 << 4;
    /// Special, except `address`, `div` and `p`: where the search for an open `<li>` ends.
    pub(crate) const BLOCK: u16 = 1 << 5;
    pub(crate) const HTML: u16 = 1 << 6;
    pub(crate) const HTML_POINT: u16 = 1 << 7;
    pub(crate) const TEXT_POINT: u16 = 1 << 8;
    pub(crate) const FORMATTING: u16 = 1 << 9;
}
const LIMITS: usize = 7;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub node: NodeId,
    /// In lower case, also in SVG.
    pub name: Name,
    pub namespace: Namespace,
    /// That of what goes inside: only different from the other in a `<template for>`.
    pub inside: Namespace,
    pub flags: u16,
    /// For each of the first flags, the place in the stack of the last entry that has it, this one included, plus one.
    limits: [u32; LIMITS],
}

impl Entry {
    /// `html_text`: for `<annotation-xml>`, whether its `encoding` says it holds HTML.
    pub(crate) fn new(node: NodeId, name: Name, namespace: Namespace, html_text: bool) -> Self {
        Self {
            node,
            name,
            namespace,
            inside: namespace,
            flags: flags(name, namespace, html_text),
            limits: [0; LIMITS],
        }
    }
    /// The same element, made again.
    pub(crate) fn with(self, node: NodeId) -> Self {
        Self { node, ..self }
    }
    pub(crate) fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }
    pub(crate) fn is(&self, name: Name) -> bool {
        self.name == name && self.namespace == Namespace::Html
    }
    pub(crate) fn is_any(&self, names: &[Name]) -> bool {
        self.namespace == Namespace::Html && names.contains(&self.name)
    }
}

fn flags(name: Name, namespace: Namespace, html_text: bool) -> u16 {
    use is::*;
    const ALL: u16 = SPECIAL | BLOCK;
    match namespace {
        Namespace::Html => {
            HTML | match name {
                Name::TABLE | Name::TEMPLATE | Name::HTML => SCOPE | LIST | BUTTON | TABLE | ALL,
                Name::APPLET
                | Name::CAPTION
                | Name::TD
                | Name::TH
                | Name::MARQUEE
                | Name::OBJECT
                | Name::SELECT => SCOPE | LIST | BUTTON | ALL,
                Name::OL | Name::UL => LIST | ALL,
                Name::BUTTON => BUTTON | ALL,
                Name::ADDRESS | Name::DIV | Name::P => SPECIAL,
                Name::A
                | Name::B
                | Name::BIG
                | Name::CODE
                | Name::EM
                | Name::FONT
                | Name::I
                | Name::NOBR
                | Name::S
                | Name::SMALL
                | Name::STRIKE
                | Name::STRONG
                | Name::TT
                | Name::U => FORMATTING,
                Name::AREA
                | Name::ARTICLE
                | Name::ASIDE
                | Name::BASE
                | Name::BASEFONT
                | Name::BGSOUND
                | Name::BLOCKQUOTE
                | Name::BODY
                | Name::BR
                | Name::CENTER
                | Name::COL
                | Name::COLGROUP
                | Name::DD
                | Name::DETAILS
                | Name::DIR
                | Name::DL
                | Name::DT
                | Name::EMBED
                | Name::FIELDSET
                | Name::FIGCAPTION
                | Name::FIGURE
                | Name::FOOTER
                | Name::FORM
                | Name::FRAME
                | Name::FRAMESET
                | Name::H1
                | Name::H2
                | Name::H3
                | Name::H4
                | Name::H5
                | Name::H6
                | Name::HEAD
                | Name::HEADER
                | Name::HGROUP
                | Name::HR
                | Name::IFRAME
                | Name::IMG
                | Name::INPUT
                | Name::KEYGEN
                | Name::LI
                | Name::LINK
                | Name::LISTING
                | Name::MAIN
                | Name::MENU
                | Name::META
                | Name::NAV
                | Name::NOEMBED
                | Name::NOFRAMES
                | Name::NOSCRIPT
                | Name::PARAM
                | Name::PLAINTEXT
                | Name::PRE
                | Name::SCRIPT
                | Name::SEARCH
                | Name::SECTION
                | Name::SOURCE
                | Name::STYLE
                | Name::SUMMARY
                | Name::TBODY
                | Name::TEXTAREA
                | Name::TFOOT
                | Name::THEAD
                | Name::TITLE
                | Name::TR
                | Name::TRACK
                | Name::WBR
                | Name::XMP => ALL,
                _ => 0,
            }
        }
        Namespace::MathMl => match name {
            Name::MI | Name::MO | Name::MN | Name::MS | Name::MTEXT => {
                SCOPE | LIST | BUTTON | ALL | TEXT_POINT
            }
            Name::ANNOTATION_XML => {
                SCOPE | LIST | BUTTON | ALL | if html_text { HTML_POINT } else { 0 }
            }
            _ => 0,
        },
        Namespace::Svg => match name {
            Name::FOREIGNOBJECT | Name::DESC | Name::TITLE => {
                SCOPE | LIST | BUTTON | ALL | HTML_POINT
            }
            _ => 0,
        },
    }
}

#[derive(Default)]
pub(crate) struct Stack {
    entries: Vec<Entry>,
    /// Where the HTML elements of each name are, by the number of the name.
    html: Vec<Vec<u32>>,
    foreign: HashMap<u32, Vec<u32>>,
}

impl Stack {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
    pub(crate) fn top(&self) -> Option<&Entry> {
        self.entries.last()
    }
    pub(crate) fn get(&self, at: usize) -> Option<&Entry> {
        self.entries.get(at)
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    fn places(&mut self, e: &Entry) -> &mut Vec<u32> {
        let n = e.name.0;
        if e.namespace != Namespace::Html {
            return self.foreign.entry(n).or_default();
        }
        if self.html.len() <= n as usize {
            self.html.resize_with(n as usize + 1, Vec::new);
        }
        &mut self.html[n as usize]
    }

    pub(crate) fn push(&mut self, mut e: Entry) {
        let at = self.entries.len() as u32;
        let below = self.top().map_or([0; LIMITS], |t| t.limits);
        for (bit, (limit, below)) in e.limits.iter_mut().zip(below).enumerate() {
            *limit = if e.flags & (1 << bit) != 0 {
                at + 1
            } else {
                below
            };
        }
        self.places(&e).push(at);
        self.entries.push(e);
    }

    pub(crate) fn pop(&mut self) -> Option<Entry> {
        let e = self.entries.pop()?;
        self.places(&e).pop();
        Some(e)
    }

    /// The last HTML element with this name.
    pub(crate) fn last(&self, name: Name) -> Option<usize> {
        let place = self.html.get(name.0 as usize)?.last()?;
        Some(*place as usize)
    }
    pub(crate) fn last_foreign(&self, name: Name) -> Option<usize> {
        Some(*self.foreign.get(&name.0)?.last()? as usize)
    }
    pub(crate) fn last_of(&self, names: &[Name]) -> Option<usize> {
        names.iter().filter_map(|n| self.last(*n)).max()
    }

    /// The last entry with this flag, one of the first seven.
    pub(crate) fn limit(&self, flag: u16) -> Option<usize> {
        let limit = self.top()?.limits[flag.trailing_zeros() as usize];
        Some(limit.checked_sub(1)? as usize)
    }

    /// The last element with one of these names, if no other with `flag` is over it: *has an element in scope*.
    pub(crate) fn in_scope(&self, names: &[Name], flag: u16) -> Option<usize> {
        self.last_of(names).filter(|p| Some(*p) >= self.limit(flag))
    }

    /// Where a node is, looking no further than `depth` entries from the top.
    pub(crate) fn find(&self, node: NodeId, depth: usize) -> Option<usize> {
        let from = self.len().saturating_sub(depth);
        let at = self.entries[from..].iter().rposition(|e| e.node == node)?;
        Some(from + at)
    }

    /// Changes the entries from `at` on. For what is not at the top: it costs what there is over it.
    pub(crate) fn edit(&mut self, at: usize, change: impl FnOnce(&mut Vec<Entry>)) {
        let mut over = Vec::with_capacity(self.len() - at + 1);
        while self.len() > at {
            over.extend(self.pop());
        }
        over.reverse();
        change(&mut over);
        for e in over {
            self.push(e);
        }
    }
}
