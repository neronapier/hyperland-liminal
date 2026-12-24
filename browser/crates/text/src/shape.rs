//! From text to placed letters.
use crate::{Face, Selection, lock};
use harfrust::{Buffer, Direction, Feature, Language, Script, Tag};
use std::{collections::HashMap, ops::Range, sync::Arc};
use unicode_properties::UnicodeEmoji;
use unicode_script::UnicodeScript;
use unicode_segmentation::UnicodeSegmentation;

/// Bytes of text whose letters each style keeps.
const KEPT: usize = 512 << 10;

#[derive(Default)]
pub(crate) struct ShapeCache {
    all: HashMap<(Box<str>, bool), Arc<Shaped>>,
    bytes: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ShapedGlyph {
    pub id: u16,
    /// The byte of the text it starts at. A letter can take several glyphs, and a glyph several letters.
    pub cluster: u32,
    pub advance: f32,
    /// How far it is drawn from where it goes, with y growing downwards.
    pub offset: (f32, f32),
}

/// A piece of text with a single font.
pub struct Run {
    pub(crate) face: Arc<Face>,
    pub size: f32,
    pub range: Range<usize>,
    /// From left to right, also if the text goes the other way.
    pub glyphs: Vec<ShapedGlyph>,
    pub width: f32,
}

/// A text in one direction. Its runs go from left to right.
pub struct Shaped {
    pub runs: Vec<Run>,
    pub width: f32,
    pub rtl: bool,
    /// Where each cluster starts and how much there is before it, in the order of the text; the end goes last.
    pub(crate) stops: Vec<(u32, f32)>,
}

impl Shaped {
    /// Advance from the start of the text up to this byte. Inside a cluster of several letters, its share.
    pub fn advance_to(&self, byte: usize) -> f32 {
        let i = self.stops.partition_point(|s| (s.0 as usize) <= byte);
        if i == 0 {
            return 0.0;
        }
        let a = self.stops[i - 1];
        match self.stops.get(i) {
            Some(b) if a.0 as usize != byte => {
                a.1 + (b.1 - a.1) * (byte - a.0 as usize) as f32 / (b.0 - a.0) as f32
            }
            _ => a.1,
        }
    }

    /// The byte whose edge is closest to that advance from the start of the text. `text` is the one it was made from.
    pub fn byte_at(&self, advance: f32, text: &str) -> usize {
        let mut best = (f32::MAX, 0);
        let start = self
            .stops
            .partition_point(|s| s.1 < advance)
            .saturating_sub(1);
        let from = self.stops.get(start).map_or(0, |s| s.0 as usize);
        let Some(rest) = text.get(from..) else {
            return 0;
        };
        let ends = rest
            .grapheme_indices(true)
            .map(|(i, _)| from + i)
            .chain([text.len()]);
        for b in ends {
            let d = (self.advance_to(b) - advance).abs();
            if d < best.0 {
                best = (d, b);
            } else if d > best.0 {
                break;
            }
        }
        best.1
    }

    /// If a line can end at this byte without what is on both sides changing.
    pub fn is_edge(&self, byte: usize) -> bool {
        self.stops
            .binary_search_by_key(&(byte as u32), |s| s.0)
            .is_ok()
    }
}

/// It should be a drawing in color, not a letter.
fn is_emoji(cluster: &str) -> bool {
    let mut c = cluster.chars();
    let Some(first) = c.next() else { return false };
    if first.is_ascii() && !cluster.contains(['\u{fe0f}', '\u{20e3}']) {
        return false;
    }
    if cluster.contains('\u{fe0e}') {
        return false;
    }
    let shown = first.is_emoji_char()
        && !matches!(
            first.emoji_status(),
            unicode_properties::EmojiStatus::EmojiOther
                | unicode_properties::EmojiStatus::EmojiModifierBase
        );
    shown || (first.is_emoji_char() && cluster.contains('\u{fe0f}'))
}

/// It joins what is around it, or is not drawn: its font does not matter.
fn is_neutral(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{ad}' | '\u{feff}' | '\u{34f}' | '\n' | '\r' | '\t' | '\u{c}' | '\u{e0020}'..='\u{e007f}')
}

impl Selection {
    /// The letters of a text that goes in a single direction. `rtl`, from right to left.
    pub fn shape(&self, text: &str, rtl: bool) -> Arc<Shaped> {
        // Asked with what it already has, not to copy the text just to look.
        let key = (Box::<str>::from(text), rtl);
        if let Some(s) = lock(&self.shaped).all.get(&key) {
            return s.clone();
        }
        let s = Arc::new(self.shape_new(text, rtl));
        let mut cache = lock(&self.shaped);
        if cache.bytes > KEPT {
            *cache = ShapeCache::default();
        }
        cache.bytes += text.len() + 32;
        cache.all.insert(key, s.clone());
        s
    }

    fn face_for(&self, cluster: &str) -> Option<Arc<Face>> {
        let first = cluster.chars().next()?;
        if is_neutral(first) {
            return None;
        }
        let emoji = is_emoji(cluster);
        let key = if emoji {
            // Two uses of the same character, one in color and one not, do not mix.
            char::from_u32(first as u32 | 0x10_0000).unwrap_or(first)
        } else {
            first
        };
        let mut marks = cluster.chars().skip(1).filter(|c| !is_neutral(*c));
        let simple = marks.next().is_none();
        if simple && let Some(f) = lock(&self.replaced).get(&key) {
            return f.clone();
        }
        let all = |f: &Face| {
            cluster.chars().all(|c| is_neutral(c) || f.has(c))
                // Together they can be a single letter that the font does have.
                || (f.has(first) && !simple)
        };
        let mut found = None;
        if !emoji {
            for s in self.list.iter().flatten() {
                if s.covers(first)
                    && let Some(f) = s.face(&self.query)
                    && all(&f)
                {
                    found = Some(f);
                    break;
                }
            }
        }
        let found = found
            .or_else(|| self.fonts.replacement(first, &self.query, emoji))
            .or_else(|| self.primary.clone());
        if simple {
            let mut kept = lock(&self.replaced);
            if kept.len() > 20_000 {
                kept.clear();
            }
            kept.insert(key, found.clone());
        }
        found
    }

    fn shape_new(&self, text: &str, rtl: bool) -> Shaped {
        let mut out = Shaped {
            runs: vec![],
            width: 0.0,
            rtl,
            stops: vec![],
        };
        let Some(primary) = &self.primary else {
            return out;
        };
        let plain = |s: &str| {
            primary.has_ascii
                && s.bytes().all(|b| b < 0x80)
                && self
                    .list
                    .first()
                    .and_then(|l| l.first())
                    .is_none_or(|s| s.ranges.is_empty() && s.covers('a'))
        };
        // Pieces with the same font and script.
        let mut pieces: Vec<(Range<usize>, Arc<Face>, unicode_script::Script)> = vec![];
        if plain(text) {
            pieces.push((
                0..text.len(),
                primary.clone(),
                unicode_script::Script::Latin,
            ));
        } else {
            let mut waiting = 0;
            for (i, g) in text.grapheme_indices(true) {
                let c = g.chars().next().unwrap_or(' ');
                let script = c.script();
                let common = matches!(
                    script,
                    unicode_script::Script::Common | unicode_script::Script::Inherited
                );
                let end = i + g.len();
                let Some(face) = self.face_for(g) else {
                    match pieces.last_mut() {
                        Some(l) => l.0.end = end,
                        None => waiting = end,
                    }
                    continue;
                };
                match pieces.last_mut() {
                    Some(l)
                        if Arc::ptr_eq(&l.1, &face)
                            && (common
                                || l.2 == script
                                || l.2 == unicode_script::Script::Common) =>
                    {
                        l.0.end = end;
                        if !common {
                            l.2 = script;
                        }
                    }
                    _ => pieces.push((i..end, face, script)),
                }
            }
            if waiting > 0 {
                match pieces.first_mut() {
                    Some(p) => p.0.start = 0,
                    None => {
                        pieces.push((0..waiting, primary.clone(), unicode_script::Script::Common))
                    }
                }
            }
        }
        for (range, face, script) in pieces {
            self.shape_piece(text, range, &face, script, rtl, &mut out.runs);
        }
        // How much each cluster takes, in the order of the text.
        let mut clusters: Vec<(u32, f32)> = vec![];
        for r in &mut out.runs {
            self.space_out(text, r);
            let mut one: Vec<(u32, f32)> = vec![];
            for g in &r.glyphs {
                match one.last_mut() {
                    Some(l) if l.0 == g.cluster => l.1 += g.advance,
                    _ => one.push((g.cluster, g.advance)),
                }
            }
            if rtl {
                one.reverse();
            }
            clusters.extend(one);
            r.width = r.glyphs.iter().map(|g| g.advance).sum();
        }
        clusters.sort_by_key(|c| c.0);
        let mut sum = 0.0;
        for (at, w) in clusters {
            match out.stops.last() {
                Some(l) if l.0 == at => {}
                _ => out.stops.push((at, sum)),
            }
            sum += w;
        }
        out.stops.push((text.len() as u32, sum));
        out.width = sum;
        if rtl {
            out.runs.reverse();
        }
        out
    }

    fn shape_piece(
        &self,
        text: &str,
        range: Range<usize>,
        face: &Arc<Face>,
        script: unicode_script::Script,
        rtl: bool,
        out: &mut Vec<Run>,
    ) {
        let q = &self.query;
        let mut features: Vec<Feature> = q
            .features
            .iter()
            .map(|(t, v)| Feature::new(Tag::new(t), *v, ..))
            .collect();
        if q.letter_spacing != 0.0 {
            // Separated letters are not joined.
            for t in [b"liga", b"clig"] {
                features.insert(0, Feature::new(Tag::new(t), 0, ..));
            }
        }
        let small = q.small_caps && !face.has_small_caps;
        if q.small_caps && !small {
            features.push(Feature::new(Tag::new(b"smcp"), 1, ..));
        }
        // Faked small capitals: what is lower case goes apart, in capitals and smaller.
        let mut parts: Vec<(Range<usize>, bool)> = vec![(range.clone(), false)];
        if small {
            parts.clear();
            for (i, c) in text[range.clone()].char_indices() {
                let (a, b) = (range.start + i, range.start + i + c.len_utf8());
                let low = c.is_lowercase();
                match parts.last_mut() {
                    Some(p) if p.1 == low => p.0.end = b,
                    _ => parts.push((a..b, low)),
                }
            }
        }
        for (part, low) in parts {
            let size = if low { q.size * 0.8 } else { q.size };
            let mut b = Buffer::new();
            // The ones that are not seen stay without width: removing them would give their place to the next letter.
            for (i, c) in text[part.clone()].char_indices() {
                let at = (part.start + i) as u32;
                match c {
                    // They take no room here: whoever breaks lines deals with them.
                    '\n' | '\r' | '\t' | '\u{c}' => b.push(0x200b, at),
                    // The rest of the controls have to be seen: as what cannot be written.
                    c if c.is_control() => {
                        let shown = if face.has('\u{fffd}') { 0xfffd } else { 0xffff };
                        b.push(shown, at);
                    }
                    c if low => c.to_uppercase().for_each(|c| b.push(c as u32, at)),
                    c => b.push(c as u32, at),
                }
            }
            b.set_pre_context(&text[..part.start]);
            b.set_post_context(&text[part.end..]);
            b.set_direction(if rtl {
                Direction::RightToLeft
            } else {
                Direction::LeftToRight
            });
            let tag = script.short_name().as_bytes();
            if let Ok(tag) = <&[u8; 4]>::try_from(tag) {
                b.set_script(Script::from_iso15924_tag(Tag::new(tag)));
            }
            if !q.language.is_empty() {
                b.set_language(Language::new(q.language.as_bytes()));
            }
            if !face.shape(&mut b, &features) {
                continue;
            }
            let k = size / face.upem;
            let glyphs: Vec<_> = b
                .glyph_infos()
                .iter()
                .zip(b.glyph_positions())
                .map(|(i, p)| ShapedGlyph {
                    id: i.glyph_id.min(65535) as u16,
                    cluster: i.cluster,
                    advance: p.x_advance as f32 * k,
                    offset: (p.x_offset as f32 * k, -p.y_offset as f32 * k),
                })
                .collect();
            out.push(Run {
                face: face.clone(),
                size,
                range: part,
                glyphs,
                width: 0.0,
            });
        }
    }

    /// `letter-spacing` and `word-spacing`.
    fn space_out(&self, text: &str, r: &mut Run) {
        let (l, w) = (self.query.letter_spacing, self.query.word_spacing);
        if l == 0.0 && w == 0.0 {
            return;
        }
        let n = r.glyphs.len();
        for i in 0..n {
            let c = r.glyphs[i].cluster;
            if r.glyphs.get(i + 1).is_some_and(|g| g.cluster == c) {
                continue;
            }
            let Some(ch) = text[c as usize..].chars().next() else {
                continue;
            };
            if is_neutral(ch) {
                continue;
            }
            r.glyphs[i].advance += l;
            if matches!(ch, ' ' | '\u{a0}') {
                r.glyphs[i].advance += w;
            }
        }
    }
}
