//! The result of layout: rectangles inside rectangles, each one with its box.
use crate::{Size, flow::Edges, tree::BoxId};
use lb_gfx::Point;
use lb_text::Shaped;
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FragId(pub u32);

impl FragId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

pub struct Fragment {
    pub id: BoxId,
    pub body: Body,
    /// With border and padding.
    pub size: Size,
    pub border: Edges,
    pub padding: Edges,
    /// From the corner of this one.
    pub children: Vec<(FragId, Point)>,
}

#[derive(Clone)]
pub enum Body {
    Box,
    Line,
    /// The part of an inline that is in a line, and if it starts and ends there.
    Inline {
        first: bool,
        last: bool,
    },
    Text(Arc<TextPiece>),
    /// The borders of a table with `border-collapse`: rectangles with their side.
    Collapsed(Arc<Vec<(lb_gfx::Rect, usize, BoxId)>>),
}

/// Letters of a line in one direction and with one style.
#[derive(Clone)]
pub struct TextPiece {
    /// The box whose lines it is in, and which of its items.
    pub owner: BoxId,
    pub item: usize,
    pub shaped: Arc<Shaped>,
    /// Where the shaped text starts in that of the owner.
    pub base: usize,
    /// Which part of the text of the owner it is.
    pub range: Range<usize>,
    pub rtl: bool,
    /// What each space grows with `text-align: justify`.
    pub stretch: f32,
    /// The hyphen or the points that go after it.
    pub tail: Option<Arc<Shaped>>,
    /// From its top.
    pub baseline: f32,
    /// With the style of `::first-line`.
    pub first: bool,
}

impl TextPiece {
    /// From its left edge to that byte of the text of the owner.
    pub fn x_of(&self, byte: usize, text: &str, width: f32) -> f32 {
        let b = byte.clamp(self.range.start, self.range.end);
        let from = self.shaped.advance_to(self.range.start - self.base);
        let mut x = self.shaped.advance_to(b - self.base) - from;
        if self.stretch != 0.0 {
            x += self.stretch * spaces(&text[self.range.start..b]) as f32;
        }
        if self.rtl { width - x } else { x }
    }

    pub fn byte_at(&self, x: f32, text: &str, width: f32) -> usize {
        use lb_text::unicode_segmentation::UnicodeSegmentation;
        let (a, b) = (self.range.start, self.range.end);
        let mut best = (f32::MAX, a);
        let edges = text[a..b].grapheme_indices(true).map(|(i, _)| a + i);
        for e in edges.chain([b]) {
            let d = (self.x_of(e, text, width) - x).abs();
            if d < best.0 {
                best = (d, e);
            }
        }
        best.1
    }
}

pub fn spaces(text: &str) -> usize {
    text.chars().filter(|c| matches!(c, ' ' | '\u{a0}')).count()
}

impl Fragment {
    pub fn new(id: BoxId, body: Body, size: Size) -> Self {
        Self {
            id,
            body,
            size,
            border: [0.0; 4],
            padding: [0.0; 4],
            children: vec![],
        }
    }
}
