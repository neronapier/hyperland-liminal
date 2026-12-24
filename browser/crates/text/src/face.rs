use crate::{next_id, system::Shared};
use harfrust::{
    Direction, Feature, Font, Language, Script, ShapePlan, ShapePlanKey, ShaperFont, Tag,
    font::Blob,
};
use lb_gfx::FontFace;
use std::sync::{Arc, Mutex};

/// A font ready to use: with its weight, slant and axes.
pub struct Face {
    pub(crate) gfx: Arc<FontFace>,
    pub(crate) font: Font,
    pub(crate) upem: f32,
    /// It has every letter of plain English, so there is no need to look at each one.
    pub(crate) has_ascii: bool,
    pub(crate) has_small_caps: bool,
    plans: Mutex<Vec<Arc<ShapePlan>>>,
}

/// Pixels. All of them are positive when they go where their name says.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Metrics {
    /// Whole, as browsers do, so that lines fall on whole pixels.
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub x_height: f32,
    pub cap_height: f32,
    /// Advance of `0`.
    pub zero: f32,
    pub space: f32,
    /// Advance of `水`, or 1em.
    pub ideograph: f32,
    /// From the baseline downwards to its center.
    pub underline: f32,
    pub underline_thickness: f32,
    /// From the baseline upwards to its center.
    pub strike: f32,
    pub strike_thickness: f32,
}

impl Metrics {
    pub(crate) fn guess(size: f32) -> Self {
        Self {
            ascent: (size * 0.8).round(),
            descent: (size * 0.2).round(),
            x_height: size * 0.5,
            cap_height: size * 0.7,
            zero: size * 0.5,
            space: size * 0.25,
            ideograph: size,
            underline: size * 0.1,
            underline_thickness: size * 0.05,
            strike: size * 0.25,
            strike_thickness: size * 0.05,
            line_gap: 0.0,
        }
    }

    /// `line-height: normal`.
    pub fn line_height(&self) -> f32 {
        self.ascent + self.descent + self.line_gap
    }
}

impl Face {
    pub(crate) fn new(
        data: Arc<Vec<u8>>,
        index: u32,
        variations: Vec<([u8; 4], f32)>,
        embolden: f32,
        slant: f32,
    ) -> Option<Self> {
        let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(Shared(data.clone()));
        let font = Font::new(Blob::from(shared), index)?;
        let font = if variations.is_empty() {
            font
        } else {
            let v = variations.iter().map(|(t, v)| (Tag::new(t), *v));
            font.instance_builder().variations(v).build()
        };
        let upem = font.units_per_em() as f32;
        if upem < 1.0 {
            return None;
        }
        let map = font.charmap();
        let has_ascii = (0x20..0x7fu32).all(|c| map.map_unicode(c).is_some());
        let mut f = Self {
            gfx: Arc::new(FontFace {
                id: next_id(),
                data,
                index,
                variations,
                embolden,
                slant,
            }),
            upem,
            has_ascii,
            has_small_caps: false,
            plans: Mutex::default(),
            font,
        };
        let caps = Feature::new(Tag::new(b"smcp"), 1, ..);
        let glyph = |features: &[Feature]| {
            let mut b = harfrust::Buffer::new();
            b.push_str("a");
            b.guess_segment_properties();
            f.shape(&mut b, features)
                .then(|| b.glyph_infos().first().map(|g| g.glyph_id))
        };
        f.has_small_caps = glyph(&[caps]) != glyph(&[]);
        Some(f)
    }

    /// The one of its `FontFace`.
    pub fn gfx_id(&self) -> u64 {
        self.gfx.id
    }

    pub(crate) fn has(&self, c: char) -> bool {
        self.font
            .charmap()
            .map_unicode(c)
            .is_some_and(|g| g.to_u32() != 0)
    }

    /// `false` if the font is broken.
    pub(crate) fn shape(&self, buffer: &mut harfrust::Buffer, features: &[Feature]) -> bool {
        let (script, direction) = (buffer.script(), buffer.direction());
        let plan = self.plan(script, direction, buffer.language(), features);
        let options = harfrust::ShapeOptions::new()
            .plan(Some(&plan))
            .features(features);
        harfrust::shape(&ShaperFont::new(&self.font), buffer, options).is_ok()
    }

    fn plan(
        &self,
        script: Option<Script>,
        direction: Direction,
        language: Option<&Language>,
        features: &[Feature],
    ) -> Arc<ShapePlan> {
        let key = ShapePlanKey::new(&self.font, script, direction)
            .language(language)
            .features(features);
        let mut plans = crate::lock(&self.plans);
        if let Some(p) = plans.iter().find(|p| key.matches(p)) {
            return p.clone();
        }
        let p = Arc::new(ShapePlan::new(
            &self.font, direction, script, language, features,
        ));
        if plans.len() > 64 {
            plans.clear();
        }
        plans.push(p.clone());
        p
    }

    fn advance(&self, c: char) -> Option<f32> {
        let g = self
            .font
            .charmap()
            .map_unicode(c)
            .filter(|g| g.to_u32() != 0)?;
        Some(ShaperFont::new(&self.font).glyph_h_advance(g) as f32 / self.upem)
    }

    pub(crate) fn metrics(&self, size: f32) -> Metrics {
        let (m, s) = (self.font.metrics(), self.font.style_metrics());
        let guess = Metrics::guess(size);
        let k = |v: skrifa::raw::types::F48Dot16| v.to_f64() as f32 * size / self.upem;
        let some = |v: Option<skrifa::raw::types::F48Dot16>, d: f32| {
            v.map(k).filter(|v| *v > 0.0 && v.is_finite()).unwrap_or(d)
        };
        let line = m.h_line();
        let far = |v: f32| v.clamp(-size * 20.0, size * 20.0);
        let (ascent, descent, gap) = line.map_or((guess.ascent, guess.descent, 0.0), |l| {
            (k(l.ascender), -k(l.descender), k(l.line_gap))
        });
        let line_of = |d: Option<harfrust::font::metrics::Decoration>, at: f32, thick: f32| {
            d.map_or((at, thick), |d| {
                let t = k(d.thickness);
                let t = if t > 0.0 { t } else { thick };
                (k(d.position) - t / 2.0, t)
            })
        };
        let (u, ut) = line_of(s.underline, -guess.underline, guess.underline_thickness);
        let (t, tt) = line_of(s.strike_through, guess.strike, guess.strike_thickness);
        Metrics {
            ascent: far(ascent).round(),
            descent: far(descent).round(),
            line_gap: far(gap).max(0.0).round(),
            x_height: some(m.x_height, guess.x_height),
            cap_height: some(m.cap_height, guess.cap_height),
            zero: self.advance('0').map_or(guess.zero, |v| v * size),
            space: self.advance(' ').map_or(guess.space, |v| v * size),
            ideograph: self.advance('水').map_or(size, |v| v * size),
            underline: -u,
            underline_thickness: ut,
            strike: t,
            strike_thickness: tt,
        }
    }
}
