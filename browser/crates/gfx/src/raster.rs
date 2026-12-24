//! From a `DisplayList` to pixels. First each item is put in place, once; then the zone is divided in horizontal bands
//! that several threads draw, each one with nothing to wait for from the others.
use crate::{
    Blend, Color, Corners, DisplayList, Filter, FontFace, Image, Item, Line, Paint, Path, Point,
    Rect, Sampling, Transform,
    ahead::{Ahead, Wish},
    blend::{blend, mul, mul8, over, pack},
    glyph::{self, Mask, Pixels, Scaler},
    image::{self, Scaled},
    path::{Cap, Stroke},
    shade::{Shader, darker},
    shape::{Cover, Round, Scratch, Shape},
};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicUsize, Ordering},
    },
};

/// In pixels of the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// `0xAARRGGBB` with the alpha multiplied in, by rows and without gaps: `ARGB8888` of Wayland as it is.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Pixmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Pixmap {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize],
        }
    }

    /// Moves what it has. What is uncovered keeps the old pixels, and is returned to be drawn.
    pub fn scroll(&mut self, dx: i32, dy: i32) -> Vec<PixelRect> {
        let (w, h) = (self.width as i32, self.height as i32);
        if (dx, dy) == (0, 0) || w == 0 || h == 0 {
            return vec![];
        }
        if dx.unsigned_abs() >= self.width || dy.unsigned_abs() >= self.height {
            return vec![PixelRect::new(0, 0, w, h)];
        }
        let row = |y: i32| y as usize * w as usize;
        let (from, to) = ((-dx).max(0) as usize, dx.max(0) as usize);
        let len = (w - dx.abs()) as usize;
        let mut one = |y: i32| {
            let a = row(y - dy) + from;
            self.pixels.copy_within(a..a + len, row(y) + to);
        };
        if dy > 0 {
            (dy..h).rev().for_each(&mut one);
        } else {
            (0..h + dy).for_each(&mut one);
        }
        let mut out = vec![];
        if dy != 0 {
            let y = if dy > 0 { 0 } else { h + dy };
            out.push(PixelRect::new(0, y, w, dy.abs()));
        }
        if dx != 0 {
            let x = if dx > 0 { 0 } else { w + dx };
            out.push(PixelRect::new(x, dy.max(0), dx.abs(), h - dy.abs()));
        }
        out
    }
}

/// Bytes that each cache can keep from one frame to the next.
const GLYPH_BYTES: usize = 24 << 20;
const IMAGE_BYTES: usize = 64 << 20;
/// Of the layers that are open at once in each thread. One inside another, all blurred, would fill any memory.
const LAYER_PIXELS: usize = 24 << 20;
/// Farther than this, what a filter brings cannot be told from nothing.
const MAX_REACH: i32 = 2048;

pub(crate) fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
}

/// Asked for at once to the other thread.
const MOST_WISHES: usize = 200;

struct Kept<T> {
    value: Arc<T>,
    frame: u64,
}

#[derive(PartialEq, Eq, Hash)]
pub(crate) struct ImageKey {
    at: usize,
    source: [u32; 4],
    size: (u32, u32),
    sampling: Sampling,
}

#[derive(Default)]
pub(crate) struct Cache {
    frame: u64,
    scalers: HashMap<(u64, u32), (Scaler, u64)>,
    glyphs: HashMap<(u64, u32, u16, u8), Kept<Mask>>,
    glyph_bytes: usize,
    /// While the `Weak` is alive nobody else can be at that address.
    images: HashMap<ImageKey, (Kept<Scaled>, Weak<Image>)>,
    image_bytes: usize,
    ahead: Ahead,
    /// While looking at what is going to be seen soon, nothing is made: what is missing is written down here.
    wishes: Option<Vec<Wish>>,
}

impl Cache {
    fn mask(&mut self, face: &FontFace, size: f32, id: u16, step: u8) -> Option<Arc<Mask>> {
        let key = (face.id, size.to_bits(), id, step);
        let frame = self.frame;
        if let Some(k) = self.glyphs.get_mut(&key) {
            k.frame = frame;
            return Some(k.value.clone());
        }
        let mask = self.scaler(face, size)?.mask(face, id, step as f32 / 4.0);
        self.glyph_bytes += mask.bytes();
        let value = Arc::new(mask);
        let kept = Kept {
            value: value.clone(),
            frame,
        };
        self.glyphs.insert(key, kept);
        Some(value)
    }

    fn scaler(&mut self, face: &FontFace, size: f32) -> Option<&Scaler> {
        let key = (face.id, size.to_bits());
        if let std::collections::hash_map::Entry::Vacant(e) = self.scalers.entry(key) {
            e.insert((Scaler::new(face, size)?, 0));
        }
        let s = self.scalers.get_mut(&key)?;
        s.1 = self.frame;
        Some(&s.0)
    }

    pub fn image(
        &mut self,
        image: &Arc<Image>,
        source: Option<Rect>,
        width: u32,
        height: u32,
        sampling: Sampling,
    ) -> Option<Arc<Scaled>> {
        let all = Rect::new(0.0, 0.0, image.width as f32, image.height as f32);
        let s = source.unwrap_or(all);
        let key = ImageKey {
            at: Arc::as_ptr(image) as usize,
            source: [s.x, s.y, s.width, s.height].map(f32::to_bits),
            size: (width, height),
            sampling,
        };
        if let Some((k, _)) = self.images.get_mut(&key) {
            k.frame = self.frame;
            return Some(k.value.clone());
        }
        if let Some(w) = &mut self.wishes {
            if width > 0 && height > 0 && w.len() < MOST_WISHES && w.iter().all(|w| w.key != key) {
                w.push(Wish {
                    key,
                    image: image.clone(),
                    source: s,
                    size: (width, height),
                    sampling,
                });
            }
            return None;
        }
        let value = image::scale(image, s, width, height, sampling)?;
        Some(self.keep_image(key, Arc::downgrade(image), value))
    }

    fn keep_image(&mut self, key: ImageKey, image: Weak<Image>, value: Scaled) -> Arc<Scaled> {
        let value = Arc::new(value);
        self.image_bytes += value.pixels.len() * 4;
        let kept = Kept {
            value: value.clone(),
            frame: self.frame,
        };
        self.images.insert(key, (kept, image));
        value
    }

    /// What the other thread has finished.
    fn take_ready(&mut self) {
        while let Ok((key, image, value)) = self.ahead.ready.try_recv() {
            if image.strong_count() > 0 {
                self.keep_image(key, image, value);
            }
        }
    }

    /// At the end of a frame: what has not been used for longest goes first.
    fn trim(&mut self) {
        let frame = self.frame;
        if self.glyph_bytes > GLYPH_BYTES {
            for age in [120, 10, 0] {
                self.glyphs.retain(|_, k| k.frame + age >= frame);
                self.glyph_bytes = self.glyphs.values().map(|k| k.value.bytes()).sum();
                if self.glyph_bytes <= GLYPH_BYTES / 2 {
                    break;
                }
            }
        }
        if self.scalers.len() > 256 {
            self.scalers.retain(|_, s| s.1 + 10 >= frame);
        }
        self.images.retain(|_, (_, w)| w.strong_count() > 0);
        let bytes = |i: &HashMap<ImageKey, (Kept<Scaled>, Weak<Image>)>| {
            i.values().map(|(k, _)| k.value.pixels.len() * 4).sum()
        };
        self.image_bytes = bytes(&self.images);
        for age in [120, 10, 0] {
            if self.image_bytes <= IMAGE_BYTES {
                break;
            }
            self.images.retain(|_, (k, _)| k.frame + age >= frame);
            self.image_bytes = bytes(&self.images);
        }
    }
}

/// Keeps glyphs and scaled images from one frame to the next: one for each window.
#[derive(Default)]
pub struct Renderer {
    cache: Cache,
}

struct Op {
    bounds: PixelRect,
    kind: Kind,
}

enum Kind {
    Fill(Shape, Shader),
    Glyphs(Vec<(i32, i32, Arc<Mask>)>, Shader),
    /// Up to the operation `end`, that is its `Pop`.
    Clip(Shape, usize),
    Layer(Box<Layer>, usize),
    /// What is below, through its filters.
    Backdrop(Shape, Box<Layer>),
    Pop,
}

struct Layer {
    opacity: u32,
    blend: Blend,
    /// Already in pixels.
    filters: Vec<Filter>,
    /// How many pixels around are needed to know the color of one.
    reach: i32,
    /// What it takes, whatever there is inside.
    fixed: Option<PixelRect>,
}

/// In each band. Each one can draw again all that there is below it.
const MOST_BACKDROPS: usize = 48;
/// One over another, that is over another.
const DEEPEST_BACKDROP: u8 = 2;

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes ready, in another thread, the images of what is going to be seen soon in a window of that size. The first
    /// lists go first.
    pub fn prepare(&mut self, lists: &[DisplayList], width: u32, height: u32, scale: f32) {
        self.cache.take_ready();
        let zone = PixelRect::new(0, 0, width as i32, height as i32);
        self.cache.wishes = Some(vec![]);
        for l in lists {
            Preparation::new(&mut self.cache, zone).run(l, scale);
        }
        let wishes = self.cache.wishes.take().unwrap_or_default();
        self.cache.ahead.ask(wishes);
    }

    /// Draws over what `target` has. `scale` is pixels of the screen for each CSS pixel. Only the pixels of `zone`
    /// change; with `None`, all of them.
    pub fn draw(
        &mut self,
        list: &DisplayList,
        target: &mut Pixmap,
        scale: f32,
        zone: Option<PixelRect>,
    ) {
        let all = PixelRect::new(
            0,
            0,
            target.width.min(1 << 24) as i32,
            target.height.min(1 << 24) as i32,
        );
        let zone = zone.map_or(all, |z| z.intersect(&all));
        let enough = target.width as usize * target.height as usize;
        if zone.is_empty() || target.pixels.len() < enough || !(scale > 0.0 && scale.is_finite()) {
            return;
        }
        self.cache.frame += 1;
        self.cache.take_ready();
        // What is outside can be needed to know what is seen inside.
        let around = |i: &Item| matches!(i, Item::Backdrop { .. });
        let needed = if list.items.iter().any(around) {
            all
        } else {
            zone
        };
        let ops = Preparation::new(&mut self.cache, needed).run(list, scale);
        let width = target.width as usize;
        let rows = &mut target.pixels[zone.y as usize * width..zone.bottom() as usize * width];
        let workers = if zone.width as i64 * (zone.height as i64) < 40_000 {
            1
        } else {
            threads()
        };
        let height = if workers == 1 {
            zone.height as usize
        } else {
            (zone.height as usize).div_ceil(workers * 4).max(8)
        };
        let bands: Vec<_> = rows
            .chunks_mut(height * width)
            .enumerate()
            .map(|(i, px)| Mutex::new(Some((i, px))))
            .collect();
        let next = AtomicUsize::new(0);
        let work = || {
            let mut scratch = Scratch::default();
            while let Some(b) = bands.get(next.fetch_add(1, Ordering::Relaxed)) {
                let Some((i, px)) = b.lock().ok().and_then(|mut b| b.take()) else {
                    continue;
                };
                let whole = PixelRect::new(
                    0,
                    zone.y + (i * height) as i32,
                    width as i32,
                    (px.len() / width) as i32,
                );
                Band::new(whole, px, zone, &mut scratch).run(&ops, 0, ops.len());
            }
        };
        if workers == 1 {
            work();
        } else {
            std::thread::scope(|s| {
                for _ in 1..workers {
                    s.spawn(work);
                }
                work();
            });
        }
        self.cache.trim();
    }
}

struct Preparation<'a> {
    cache: &'a mut Cache,
    ops: Vec<Op>,
    zone: PixelRect,
}

/// What is open, waiting for its `Pop`.
enum Open {
    Clip(usize),
    /// And what the operations inside have taken so far.
    Layer(usize, PixelRect),
    Transform,
}

impl<'a> Preparation<'a> {
    fn new(cache: &'a mut Cache, zone: PixelRect) -> Self {
        Self {
            cache,
            ops: vec![],
            zone,
        }
    }

    fn run(mut self, list: &DisplayList, scale: f32) -> Vec<Op> {
        let blends = list
            .items
            .iter()
            .any(|i| matches!(i, Item::PushLayer { blend, .. } if *blend != Blend::Normal));
        let mut now = Transform::scale(scale, scale);
        // What can be seen, at each level: what is outside is not even prepared.
        let mut clip = self.zone;
        let mut open: Vec<(Open, Transform, PixelRect)> = vec![];
        for item in &list.items {
            match item {
                Item::PushClip { .. } | Item::PushClipPath { .. } => {
                    let shape = match item {
                        Item::PushClip { rect, corners } => round_shape(*rect, *corners, &now),
                        Item::PushClipPath { path, even_odd } => {
                            Shape::lines(path, &now, *even_odd)
                        }
                        _ => continue,
                    };
                    let bounds = shape.bounds();
                    open.push((Open::Clip(self.ops.len()), now, clip));
                    clip = clip.intersect(&bounds);
                    self.push(bounds, Kind::Clip(shape, 0));
                }
                Item::PushLayer {
                    opacity,
                    transform,
                    blend,
                    filters,
                } => {
                    let before = (now, clip);
                    now = now.over(transform);
                    let opacity = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                    if opacity == 255 && *blend == Blend::Normal && filters.is_empty() && !blends {
                        open.push((Open::Transform, before.0, before.1));
                        continue;
                    }
                    let zoom = (now.0[0] * now.0[3] - now.0[1] * now.0[2]).abs().sqrt();
                    let filters: Vec<_> = filters.iter().map(|f| scaled(f, zoom, &now)).collect();
                    let fixed = region(&filters);
                    let reach = filters
                        .iter()
                        .fold(0, |all, f| (all + reach(f)).min(MAX_REACH));
                    clip = clip.grown(reach);
                    let o = Open::Layer(self.ops.len(), PixelRect::default());
                    open.push((o, before.0, before.1));
                    let layer = Layer {
                        opacity,
                        blend: *blend,
                        filters,
                        reach,
                        fixed,
                    };
                    self.push(PixelRect::default(), Kind::Layer(Box::new(layer), 0));
                }
                Item::Pop => {
                    let Some((o, t, c)) = open.pop() else {
                        continue;
                    };
                    (now, clip) = (t, c);
                    self.close(o, &mut open, clip);
                }
                _ => {
                    if clip.is_empty() {
                        continue;
                    }
                    let first = self.ops.len();
                    self.item(item, &now, clip);
                    let b = self.ops[first..]
                        .iter()
                        .fold(PixelRect::default(), |b, o| b.union(&o.bounds))
                        .intersect(&clip);
                    grow(&mut open, b);
                }
            }
        }
        while let Some((o, _, c)) = open.pop() {
            self.close(o, &mut open, c);
        }
        self.ops
    }

    fn push(&mut self, bounds: PixelRect, kind: Kind) {
        self.ops.push(Op { bounds, kind });
    }

    fn close(&mut self, o: Open, open: &mut [(Open, Transform, PixelRect)], clip: PixelRect) {
        let here = self.ops.len();
        match o {
            Open::Transform => {}
            Open::Clip(i) => {
                if let Kind::Clip(_, end) = &mut self.ops[i].kind {
                    *end = here;
                }
                self.push(PixelRect::default(), Kind::Pop);
            }
            Open::Layer(i, mut b) => {
                if let Kind::Layer(l, end) = &mut self.ops[i].kind {
                    *end = here;
                    if !b.is_empty() {
                        b = b.grown(l.reach);
                    }
                    if let Some(f) = l.fixed {
                        b = f.intersect(&clip);
                    }
                    if l.blend == Blend::Mask {
                        // It also takes away what is where it has nothing.
                        self.ops[i].bounds = clip;
                        self.push(PixelRect::default(), Kind::Pop);
                        return;
                    }
                }
                self.ops[i].bounds = b;
                self.push(PixelRect::default(), Kind::Pop);
                grow(open, b);
            }
        }
    }

    fn fill(&mut self, shape: Shape, paint: &Paint, t: &Transform, clip: PixelRect) {
        let bounds = shape.bounds();
        if !bounds.intersect(&clip).is_empty()
            && let Some(s) = Shader::new(paint, t, self.cache)
        {
            self.push(bounds, Kind::Fill(shape, s));
        }
    }

    fn item(&mut self, item: &Item, t: &Transform, clip: PixelRect) {
        if self.cache.wishes.is_some() && !matches!(item, Item::Image { .. } | Item::Fill { .. }) {
            return;
        }
        match item {
            Item::Backdrop {
                rect,
                corners,
                transform,
                opacity,
                filters,
            } => {
                let t = t.over(transform);
                let zoom = (t.0[0] * t.0[3] - t.0[1] * t.0[2]).abs().sqrt();
                let filters: Vec<_> = filters.iter().map(|f| scaled(f, zoom, &t)).collect();
                let reach = (filters.iter()).fold(0, |all, f| (all + reach(f)).min(MAX_REACH));
                let shape = round_shape(*rect, *corners, &t);
                let layer = Layer {
                    opacity: (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32,
                    blend: Blend::Normal,
                    filters,
                    reach,
                    fixed: None,
                };
                let bounds = shape.bounds();
                if !bounds.intersect(&clip).is_empty() {
                    self.push(bounds, Kind::Backdrop(shape, Box::new(layer)));
                }
            }
            Item::Fill {
                rect,
                corners,
                paint,
            } => self.fill(round_shape(*rect, *corners, t), paint, t, clip),
            Item::Path {
                path,
                paint,
                even_odd,
            } => {
                if PixelRect::around(t.apply_rect(path.bounds()))
                    .intersect(&clip)
                    .is_empty()
                {
                    return;
                }
                self.fill(Shape::lines(path, t, *even_odd), paint, t, clip);
            }
            Item::Image {
                rect,
                source,
                image,
                sampling,
            } => {
                let shape = round_shape(*rect, Corners::default(), t);
                if shape.bounds().intersect(&clip).is_empty() {
                    return;
                }
                if let Some((s, exact)) =
                    Shader::picture(*rect, *source, image, *sampling, t, self.cache)
                {
                    let shape = exact.map_or(shape, Shape::Rect);
                    self.push(shape.bounds(), Kind::Fill(shape, s));
                }
            }
            Item::Shadow {
                rect,
                corners,
                blur,
                spread,
                offset,
                color,
                inset,
            } => self.shadow(
                *rect,
                corners,
                [*blur, *spread, offset.x, offset.y],
                *color,
                *inset,
                t,
                clip,
            ),
            Item::Border {
                rect,
                corners,
                widths,
                colors,
                styles,
            } => self.border(*rect, *corners, *widths, *colors, *styles, t, clip),
            Item::Glyphs {
                face,
                size,
                paint,
                glyphs,
            } => self.glyphs(face, *size, paint, glyphs, t, clip),
            _ => {}
        }
    }

    fn glyphs(
        &mut self,
        face: &FontFace,
        size: f32,
        paint: &Paint,
        glyphs: &[crate::Glyph],
        t: &Transform,
        clip: PixelRect,
    ) {
        let zoom = t.0[3];
        let em = size * (t.0[0].abs() + t.0[1].abs() + t.0[2].abs() + t.0[3].abs());
        if !(em.is_finite() && size > 0.0) {
            return;
        }
        let near = clip.grown((em * 2.0) as i32 + 2);
        let visible = |p: Point| {
            p.x >= near.x as f32
                && p.x < near.right() as f32
                && p.y >= near.y as f32
                && p.y < near.bottom() as f32
        };
        if t.is_simple() && (t.0[0] - zoom).abs() < 1e-4 && size * zoom <= glyph::LARGEST {
            let mut placed = Vec::with_capacity(glyphs.len());
            let mut bounds = PixelRect::default();
            for g in glyphs {
                let p = t.apply(g.at);
                if !visible(p) {
                    continue;
                }
                // To the closest quarter.
                let quarters = (p.x * 4.0).round();
                let left = (quarters / 4.0).floor();
                let step = (quarters - left * 4.0) as u8;
                let Some(m) = self.cache.mask(face, size * zoom, g.id, step.min(3)) else {
                    continue;
                };
                let (x, y) = (left as i32 + m.left, p.y.round() as i32 + m.top);
                if m.width > 0 {
                    bounds = bounds.union(&PixelRect::new(x, y, m.width, m.height));
                    placed.push((x, y, m));
                }
            }
            if !bounds.intersect(&clip).is_empty()
                && let Some(s) = Shader::new(paint, t, self.cache)
            {
                self.push(bounds, Kind::Glyphs(placed, s));
            }
            return;
        }
        // Turned or huge: outlines, all together as one shape.
        let mut lines = vec![];
        for g in glyphs {
            if !visible(t.apply(g.at)) {
                continue;
            }
            let base = (size * zoom.abs().max(t.0[1].abs())).clamp(1.0, 2000.0);
            let k = size / base;
            let there = t.over(&Transform([k, 0.0, 0.0, k, g.at.x, g.at.y]));
            // A color one is an image, drawn large and then turned.
            if let Some(m) = self.cache.mask(face, base.min(glyph::LARGEST), g.id, 0)
                && let Pixels::Color(s) = &m.pixels
            {
                let k = size / base.min(glyph::LARGEST);
                let at = t.over(&Transform([
                    k,
                    0.0,
                    0.0,
                    k,
                    g.at.x + m.left as f32 * k,
                    g.at.y + m.top as f32 * k,
                ]));
                let r = Rect::new(0.0, 0.0, m.width as f32, m.height as f32);
                let shape = Shape::lines(&Path::rounded(r, Corners::default()), &at, false);
                if let Some(inverse) = at.invert() {
                    let image = Arc::new(Scaled {
                        width: s.width,
                        height: s.height,
                        pixels: s.pixels.clone(),
                    });
                    let shader = Shader::Image {
                        image,
                        inverse,
                        wrap: false,
                        clamp: true,
                        smooth: true,
                    };
                    self.push(shape.bounds(), Kind::Fill(shape, shader));
                }
                continue;
            }
            let Some(outline) = Scaler::new(face, base).and_then(|s| s.outline(face, g.id)) else {
                continue;
            };
            if let Shape::Lines { lines: l, .. } = Shape::lines(&outline, &there, false) {
                lines.extend(l);
            }
        }
        if !lines.is_empty() {
            let s = Shape::Lines {
                lines,
                even_odd: false,
            };
            self.fill(s, paint, t, clip);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shadow(
        &mut self,
        rect: Rect,
        corners: &Corners,
        [blur, spread, x, y]: [f32; 4],
        color: Color,
        inset: bool,
        t: &Transform,
        clip: PixelRect,
    ) {
        // A turned shadow is drawn as if it were not: only its box counts.
        let k = (t.0[0] * t.0[3] - t.0[1] * t.0[2]).abs().sqrt();
        let place = |r: Rect, c: Corners| match round_shape(r, c, t) {
            Shape::Round(r) => r,
            Shape::Rect(r) => Round::new(r.rect(), Corners::default()),
            _ => Round::new(t.apply_rect(r), Corners(c.0.map(|(x, y)| (x * k, y * k)))),
        };
        let edge = place(rect, *corners);
        let grow = if inset { -spread } else { spread };
        let r = rect.grown([grow; 4]).moved(x, y);
        let fitted = corners.fit(rect);
        let c = if grow < 0.0 {
            fitted.inset([-grow; 4])
        } else {
            // A corner almost square stays almost square, however much it spreads.
            Corners(fitted.0.map(|(x, y)| {
                let f = |v: f32| {
                    let q = (v / grow.max(1e-6)).min(1.0);
                    if v > 0.0 {
                        v + grow * (1.0 - (1.0 - q).powi(3))
                    } else {
                        0.0
                    }
                };
                (f(x), f(y))
            }))
        };
        let shape = Shape::Shadow {
            round: place(r, c),
            sigma: (blur.max(0.0) / 2.0 * k).min(500.0),
            edge,
            inset,
        };
        self.fill(shape, &Paint::Solid(color), t, clip);
    }

    #[allow(clippy::too_many_arguments)]
    fn border(
        &mut self,
        rect: Rect,
        corners: Corners,
        widths: [f32; 4],
        colors: [Color; 4],
        styles: [Line; 4],
        t: &Transform,
        clip: PixelRect,
    ) {
        let mut w = [0.0f32; 4];
        for i in 0..4 {
            if styles[i] != Line::None && widths[i] > 0.0 {
                w[i] = widths[i];
            }
        }
        if w == [0.0; 4] || rect.is_empty() {
            return;
        }
        let zoom = if t.is_simple() {
            // Whole pixels, and at least one: a thin line is never blurred.
            let z = [t.0[3], t.0[0], t.0[3], t.0[0]];
            for i in 0..4 {
                if w[i] > 0.0 {
                    w[i] = (w[i] * z[i]).floor().max(1.0) / z[i];
                }
            }
            t.0[0]
        } else {
            1.0
        };
        let rect = if t.is_simple()
            && let Some(back) = t.invert()
        {
            back.apply_rect(PixelRect::snapped(t.apply_rect(rect)).rect())
        } else {
            rect
        };
        let corners = corners.fit(rect);
        // The part of the border between two depths, from 0 (outside) to 1.
        let ring = |a: f32, b: f32| -> Shape {
            let (a, b) = (w.map(|v| v * a), w.map(|v| v * b));
            let r = |by: [f32; 4]| (rect.grown(by.map(|v| -v)), corners.inset(by));
            let ((ro, co), (ri, ci)) = (r(a), r(b));
            if t.is_simple() {
                let at = |r, Corners(c)| {
                    let c = Corners(c.map(|(x, y)| (x * t.0[0], y * t.0[3])));
                    Round::new(t.apply_rect(r), c)
                };
                return Shape::Ring(at(ro, co), at(ri, ci));
            }
            let mut p = Path::rounded(ro, co);
            if !ri.is_empty() {
                // In the other direction, so that where a side has no width the two edges cancel each other.
                p.segments.extend(Path::rounded(ri, ci).reversed().segments);
            }
            Shape::lines(&p, t, false)
        };
        let drawn: Vec<usize> = (0..4).filter(|i| w[*i] > 0.0).collect();
        let first = drawn[0];
        let same = drawn
            .iter()
            .all(|i| colors[*i] == colors[first] && styles[*i] == styles[first]);
        let plain = |c: Color| Paint::Solid(c);
        if same && styles[first] == Line::Solid {
            return self.fill(ring(0.0, 1.0), &plain(colors[first]), t, clip);
        }
        if same && styles[first] == Line::Double {
            self.fill(ring(0.0, 1.0 / 3.0), &plain(colors[first]), t, clip);
            return self.fill(ring(2.0 / 3.0, 1.0), &plain(colors[first]), t, clip);
        }
        let dashes = |width: f32, style: Line, len: f32| -> Stroke {
            let (on, off, cap) = if style == Line::Dotted && width * zoom > 1.5 {
                (0.0, width * 2.0, Cap::Round)
            } else if style == Line::Dotted {
                (width, width, Cap::Butt)
            } else {
                (width * 2.0, width, Cap::Butt)
            };
            // The gaps change a little so that it starts and ends the same.
            let n = ((len - on) / (on + off)).round().max(1.0);
            let off = ((len - on) / n - on).max(0.01);
            Stroke {
                width,
                cap,
                dashes: vec![on, off],
                ..Default::default()
            }
        };
        let broken = |s: Line| matches!(s, Line::Dashed | Line::Dotted);
        let equal = drawn.len() == 4 && w.iter().all(|v| *v == w[0]);
        if same && broken(styles[first]) && equal && !corners.is_square() {
            let half = [w[0] / 2.0; 4];
            let p = Path::rounded(rect.grown(half.map(|v| -v)), corners.inset(half));
            let len: f32 = p
                .contours(&Transform::default())
                .iter()
                .flat_map(|(c, _)| {
                    c.windows(2)
                        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
                })
                .sum();
            let mut s = dashes(w[0], styles[first], len);
            // It closes on itself: as many gaps as dashes.
            let on = s.dashes[0];
            let n = (len / (on + s.dashes[1])).round().max(1.0);
            s.dashes[1] = (len / n - on).max(0.01);
            let shape = Shape::lines(&p.stroke(&s, zoom), t, false);
            return self.fill(shape, &plain(colors[first]), t, clip);
        }
        let (l, u, r, b) = (rect.x, rect.y, rect.right(), rect.bottom());
        let (il, iu, ir, ib) = (l + w[3], u + w[0], r - w[1], b - w[2]);
        let q = |x, y| Point { x, y };
        for &i in &drawn {
            let color = colors[i];
            if color.a <= 0.0 {
                continue;
            }
            if broken(styles[i]) && corners.is_square() {
                // The first and last ones touch the ends of the side.
                let half = w[i] / 2.0;
                let round = styles[i] == Line::Dotted && w[i] * zoom > 1.5;
                let e = if round { half } else { 0.0 };
                let (a, z) = match i {
                    0 => (q(l + e, u + half), q(r - e, u + half)),
                    1 => (q(r - half, u + e), q(r - half, b - e)),
                    2 => (q(l + e, b - half), q(r - e, b - half)),
                    _ => (q(l + half, u + e), q(l + half, b - e)),
                };
                let mut p = Path::default();
                p.move_to(a.x, a.y);
                p.line_to(z.x, z.y);
                let s = dashes(w[i], styles[i], (z.x - a.x).hypot(z.y - a.y));
                let shape = Shape::lines(&p.stroke(&s, zoom), t, false);
                self.fill(shape, &plain(color), t, clip);
                continue;
            }
            // Its part of the ring: up to the diagonals of the corners, that go on until where the sides meet.
            let far = |x: f32, y: f32, ix: f32, iy: f32| {
                let (dx, dy) = (ix - x, iy - y);
                let k = if dx == 0.0 && dy == 0.0 {
                    0.0
                } else {
                    let m = corners.0.iter().fold(0.0f32, |m, c| m.max(c.0).max(c.1));
                    (m / dx.abs().max(dy.abs())).max(1.0)
                };
                q(x + dx * k, y + dy * k)
            };
            let (tl, tr, br, bl) = (
                far(l, u, il, iu),
                far(r, u, ir, iu),
                far(r, b, ir, ib),
                far(l, b, il, ib),
            );
            let side = match i {
                0 => [q(l, u), q(r, u), tr, tl],
                1 => [q(r, u), q(r, b), br, tr],
                2 => [q(r, b), q(l, b), bl, br],
                _ => [q(l, b), q(l, u), tl, bl],
            };
            let shape = Shape::lines(&Path::polygon(&side), t, false);
            let at = self.ops.len();
            self.push(shape.bounds(), Kind::Clip(shape, 0));
            // Light comes from the top left.
            let lit = i == 0 || i == 3;
            let (out, inner) = match styles[i] {
                Line::Groove if lit => (darker(color), color),
                Line::Groove => (color, darker(color)),
                Line::Ridge if lit => (color, darker(color)),
                Line::Ridge => (darker(color), color),
                Line::Inset if lit => (darker(color), darker(color)),
                Line::Outset if !lit => (darker(color), darker(color)),
                _ => (color, color),
            };
            if styles[i] == Line::Double {
                self.fill(ring(0.0, 1.0 / 3.0), &plain(color), t, clip);
                self.fill(ring(2.0 / 3.0, 1.0), &plain(color), t, clip);
            } else if out == inner {
                self.fill(ring(0.0, 1.0), &plain(out), t, clip);
            } else {
                self.fill(ring(0.0, 0.5), &plain(out), t, clip);
                self.fill(ring(0.5, 1.0), &plain(inner), t, clip);
            }
            let end = self.ops.len();
            if let Kind::Clip(_, e) = &mut self.ops[at].kind {
                *e = end;
            }
            self.push(PixelRect::default(), Kind::Pop);
        }
    }
}

fn grow(open: &mut [(Open, Transform, PixelRect)], by: PixelRect) {
    // The closest layer: when it closes, it tells the next one.
    if let Some(b) = open.iter_mut().rev().find_map(|o| match &mut o.0 {
        Open::Layer(_, b) => Some(b),
        _ => None,
    }) {
        *b = b.union(&by);
    }
}

/// Where the last one that says it ends.
fn region(filters: &[Filter]) -> Option<PixelRect> {
    let last = filters
        .iter()
        .rposition(|f| matches!(f, Filter::Graph(_)))?;
    let Filter::Graph(g) = &filters[last] else {
        return None;
    };
    let after = filters[last + 1..].iter().map(reach).sum::<i32>();
    Some(PixelRect::around(g.region).grown(after.min(MAX_REACH)))
}

fn scaled(f: &Filter, k: f32, now: &Transform) -> Filter {
    match *f {
        Filter::Graph(ref g) => Filter::Graph(Arc::new(g.moved(k, now))),
        Filter::Blur(s) => Filter::Blur((s * k).clamp(0.0, 300.0)),
        Filter::DropShadow {
            offset,
            blur,
            color,
        } => Filter::DropShadow {
            offset: Point {
                x: offset.x * k,
                y: offset.y * k,
            },
            blur: (blur * k).clamp(0.0, 300.0),
            color,
        },
        Filter::Matrix(m) => Filter::Matrix(m),
    }
}

fn reach(f: &Filter) -> i32 {
    let all = match f {
        Filter::Blur(s) => (s * 3.0).ceil() as i32,
        Filter::DropShadow { offset, blur, .. } => {
            (blur * 3.0 + offset.x.abs().max(offset.y.abs())).ceil() as i32
        }
        Filter::Matrix(_) => 0,
        Filter::Graph(g) => g.reach().min(MAX_REACH as f32).ceil() as i32,
    };
    all.min(MAX_REACH) + i32::from(all > 0)
}

/// Without rotation, at whole pixels: two boxes that touch never leave a line between them.
fn round_shape(rect: Rect, corners: Corners, t: &Transform) -> Shape {
    if t.is_simple() {
        let r = PixelRect::snapped(t.apply_rect(rect));
        if corners.is_square() {
            return Shape::Rect(r);
        }
        let c = corners.fit(rect).0;
        let c = Corners(c.map(|(x, y)| (x * t.0[0], y * t.0[3])));
        return Shape::Round(Round::new(r.rect(), c));
    }
    Shape::lines(&Path::rounded(rect, corners), t, false)
}

/// Where it is being drawn: the screen or a layer.
struct Surface<'p> {
    rect: PixelRect,
    pixels: Target<'p>,
    /// Those from here on are clips of this layer.
    clips: usize,
    op: usize,
}

enum Target<'p> {
    Screen(&'p mut [u32]),
    Own(Vec<u32>),
}

impl Target<'_> {
    fn get(&mut self) -> &mut [u32] {
        match self {
            Self::Screen(p) => p,
            Self::Own(p) => p,
        }
    }
}

#[derive(Clone)]
struct Clip {
    rect: PixelRect,
    /// Coverage of each pixel of its rectangle.
    mask: Option<Rc<(PixelRect, Vec<u8>)>>,
}

impl Clip {
    fn row(&self, x: i32, y: i32, len: usize) -> Option<&[u8]> {
        let (r, m) = &**self.mask.as_ref()?;
        let at = ((y - r.y) * r.width + x - r.x) as usize;
        m.get(at..at + len)
    }
}

struct Band<'p, 's> {
    surfaces: Vec<Surface<'p>>,
    clips: Vec<Clip>,
    scratch: &'s mut Scratch,
    cover: Vec<u8>,
    colors: Vec<u32>,
    /// Pixels of the layers that are open.
    layers: usize,
    backdrops: usize,
    depth: u8,
}

impl<'p, 's> Band<'p, 's> {
    fn new(
        rect: PixelRect,
        pixels: &'p mut [u32],
        zone: PixelRect,
        scratch: &'s mut Scratch,
    ) -> Self {
        Self {
            surfaces: vec![Surface {
                rect,
                pixels: Target::Screen(pixels),
                clips: 0,
                op: 0,
            }],
            clips: vec![Clip {
                rect: rect.intersect(&zone),
                mask: None,
            }],
            scratch,
            cover: vec![],
            colors: vec![],
            layers: 0,
            backdrops: MOST_BACKDROPS,
            depth: 0,
        }
    }

    fn clip(&self) -> Clip {
        self.clips.last().cloned().unwrap_or(Clip {
            rect: PixelRect::default(),
            mask: None,
        })
    }

    fn run(&mut self, ops: &[Op], from: usize, to: usize) {
        let mut i = from;
        while i < to {
            let op = &ops[i];
            let clip = self.clip();
            let r = op.bounds.intersect(&clip.rect);
            match &op.kind {
                Kind::Fill(shape, shader) if !r.is_empty() => self.fill(shape, shader, r, &clip),
                Kind::Glyphs(g, shader) if !r.is_empty() => self.glyphs(g, shader, &clip),
                Kind::Backdrop(shape, l) if !r.is_empty() => {
                    self.backdrop(ops, i, shape, l, r, &clip);
                }
                Kind::Clip(_, end) if r.is_empty() => i = *end,
                Kind::Clip(shape, _) => {
                    let mask = self.mask(shape, r, &clip);
                    self.clips.push(Clip { rect: r, mask });
                }
                Kind::Layer(_, end) if r.is_empty() => i = *end,
                Kind::Layer(l, end) if l.opacity == 0 => i = *end,
                Kind::Layer(l, end) => {
                    let rect = r.grown(l.reach);
                    let size = rect.width as usize * rect.height as usize;
                    if self.layers + size > LAYER_PIXELS {
                        i = *end + 1;
                        continue;
                    }
                    self.layers += size;
                    self.surfaces.push(Surface {
                        rect,
                        pixels: Target::Own(vec![0; size]),
                        clips: self.clips.len(),
                        op: i,
                    });
                    self.clips.push(Clip { rect, mask: None });
                }
                Kind::Pop => {
                    self.clips.pop();
                    let mine = |s: &Surface| s.clips == self.clips.len();
                    if self.surfaces.len() > 1
                        && self.surfaces.last().is_some_and(mine)
                        && let Some(s) = self.surfaces.pop()
                        && let Kind::Layer(l, _) = &ops[s.op].kind
                    {
                        let bounds = ops[s.op].bounds;
                        self.layers -= s.rect.width as usize * s.rect.height as usize;
                        self.compose(l, s, bounds);
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn mask(
        &mut self,
        shape: &Shape,
        r: PixelRect,
        before: &Clip,
    ) -> Option<Rc<(PixelRect, Vec<u8>)>> {
        if let Shape::Rect(_) = shape {
            return before.mask.clone();
        }
        let w = r.width as usize;
        let mut all = vec![0u8; w * r.height as usize];
        shape.prepare(r, self.scratch);
        for (y, row) in (r.y..).zip(all.chunks_mut(w)) {
            match shape.row(r, y, row, self.scratch) {
                Cover::Full => row.fill(255),
                Cover::None => row.fill(0),
                Cover::Partial => {}
            }
            if let Some(m) = before.row(r.x, y, w) {
                row.iter_mut().zip(m).for_each(|(a, b)| *a = mul8(*a, *b));
            }
        }
        Some(Rc::new((r, all)))
    }

    fn fill(&mut self, shape: &Shape, shader: &Shader, r: PixelRect, clip: &Clip) {
        let w = r.width as usize;
        let Self {
            surfaces,
            scratch,
            cover,
            colors,
            ..
        } = self;
        let Some(s) = surfaces.last_mut() else { return };
        let (rect, px) = (s.rect, s.pixels.get());
        shape.prepare(r, scratch);
        cover.resize(w, 0);
        for y in r.y..r.bottom() {
            let mut how = shape.row(r, y, &mut cover[..w], scratch);
            if how == Cover::None {
                continue;
            }
            if let Some(m) = clip.row(r.x, y, w) {
                if how == Cover::Full {
                    cover[..w].copy_from_slice(m);
                } else {
                    cover[..w]
                        .iter_mut()
                        .zip(m)
                        .for_each(|(a, b)| *a = mul8(*a, *b));
                }
                how = Cover::Partial;
            }
            let at = ((y - rect.y) * rect.width + r.x - rect.x) as usize;
            let row = &mut px[at..at + w];
            match (shader, how) {
                (Shader::Solid(c), Cover::Full) if c >> 24 == 255 => row.fill(*c),
                (Shader::Solid(c), Cover::Full) => row.iter_mut().for_each(|d| *d = over(*d, *c)),
                (Shader::Solid(c), _) => solid_row(row, &cover[..w], *c),
                _ => {
                    colors.resize(w, 0);
                    shader.row(r.x, y, &mut colors[..w]);
                    if how == Cover::Full {
                        for (d, c) in row.iter_mut().zip(&colors[..w]) {
                            *d = over(*d, *c);
                        }
                    } else {
                        for ((d, c), m) in row.iter_mut().zip(&colors[..w]).zip(&cover[..w]) {
                            if *m > 0 {
                                *d = over(*d, mul(*c, *m as u32));
                            }
                        }
                    }
                }
            }
        }
    }

    fn glyphs(&mut self, list: &[(i32, i32, Arc<Mask>)], shader: &Shader, clip: &Clip) {
        let Self {
            surfaces,
            cover,
            colors,
            ..
        } = self;
        let Some(s) = surfaces.last_mut() else { return };
        let (rect, px) = (s.rect, s.pixels.get());
        for (x, y, m) in list {
            let r = PixelRect::new(*x, *y, m.width, m.height).intersect(&clip.rect);
            if r.is_empty() {
                continue;
            }
            let w = r.width as usize;
            for v in r.y..r.bottom() {
                let at = ((v - rect.y) * rect.width + r.x - rect.x) as usize;
                let row = &mut px[at..at + w];
                let from = ((v - y) * m.width + r.x - x) as usize;
                let mask = clip.row(r.x, v, w);
                match &m.pixels {
                    Pixels::Color(s) => {
                        for (i, (d, c)) in row.iter_mut().zip(&s.pixels[from..]).enumerate() {
                            let c = mask.map_or(*c, |k| mul(*c, k[i] as u32));
                            *d = over(*d, c);
                        }
                    }
                    Pixels::Cover(all) => {
                        let mut line = &all[from..from + w];
                        if let Some(k) = mask {
                            cover.clear();
                            cover.extend(line.iter().zip(k).map(|(a, b)| mul8(*a, *b)));
                            line = cover;
                        }
                        if let Shader::Solid(c) = shader {
                            solid_row(row, line, *c);
                        } else {
                            colors.resize(w, 0);
                            shader.row(r.x, v, &mut colors[..w]);
                            for ((d, c), m) in row.iter_mut().zip(&colors[..w]).zip(line) {
                                *d = over(*d, mul(*c, *m as u32));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Changes what is below, in the same surface, for what is seen of it through the filters.
    fn backdrop(
        &mut self,
        ops: &[Op],
        at: usize,
        shape: &Shape,
        l: &Layer,
        r: PixelRect,
        clip: &Clip,
    ) {
        let whole = ops[at].bounds;
        let region = r.grown(l.reach);
        // Only what is behind the box is seen. Out of it, it is as if there were a mirror in its edges.
        let source = region.intersect(&whole);
        let size = |r: &PixelRect| r.width as usize * r.height as usize;
        let more = size(&region) + size(&source);
        if self.backdrops == 0 || self.layers + more > LAYER_PIXELS {
            return;
        }
        self.backdrops -= 1;
        let inner = self.surfaces.len() > 1;
        let zone = self.clips.first().map(|c| c.rect);
        let Some(s) = self.surfaces.last_mut() else {
            return;
        };
        let first = s.op + usize::from(inner);
        // Without what is out of the zone, that could have been drawn before.
        let known = zone.filter(|_| !inner).unwrap_or(s.rect);
        let mut under = vec![0u32; size(&source)];
        let inside = source.intersect(&known) == source;
        if inside {
            let (rect, px) = (s.rect, s.pixels.get());
            let w = source.width as usize;
            for (y, row) in (source.y..).zip(under.chunks_mut(w)) {
                let at = ((y - rect.y) * rect.width + source.x - rect.x) as usize;
                row.copy_from_slice(&px[at..at + w]);
            }
        } else {
            if self.depth >= DEEPEST_BACKDROP {
                return;
            }
            let mut b = Band {
                surfaces: vec![Surface {
                    rect: source,
                    pixels: Target::Own(under),
                    clips: 0,
                    op: first,
                }],
                clips: vec![Clip {
                    rect: source,
                    mask: None,
                }],
                scratch: self.scratch,
                cover: vec![],
                colors: vec![],
                layers: self.layers + more,
                backdrops: self.backdrops,
                depth: self.depth + 1,
            };
            b.run(ops, first, at);
            self.backdrops = b.backdrops;
            under = match b.surfaces.swap_remove(0).pixels {
                Target::Own(v) => v,
                Target::Screen(_) => return,
            };
        }
        let mirror = |v: i32, from: i32, n: i32| {
            // The last one is not repeated.
            let k = (v - from).rem_euclid((2 * n - 2).max(1));
            if k < n { k } else { 2 * n - 2 - k }
        };
        let columns: Vec<i32> = (region.x..region.right())
            .map(|x| mirror(x, whole.x, whole.width) + whole.x - source.x)
            .collect();
        let mut px = vec![0u32; size(&region)];
        for (y, row) in (region.y..).zip(px.chunks_mut(region.width as usize)) {
            let v = mirror(y, whole.y, whole.height) + whole.y - source.y;
            // What the mirror shows can be cut, if the box goes on out of the region.
            let v = v.clamp(0, source.height - 1);
            for (d, u) in row.iter_mut().zip(&columns) {
                let u = (*u).clamp(0, source.width - 1);
                *d = under[(v * source.width + u) as usize];
            }
        }
        for f in &l.filters {
            filter(&mut px, region, f);
        }
        let w = r.width as usize;
        let Self {
            surfaces,
            scratch,
            cover,
            ..
        } = self;
        let Some(s) = surfaces.last_mut() else { return };
        let (rect, to) = (s.rect, s.pixels.get());
        shape.prepare(r, scratch);
        cover.resize(w, 0);
        for y in r.y..r.bottom() {
            match shape.row(r, y, &mut cover[..w], scratch) {
                Cover::None => continue,
                Cover::Full => cover[..w].fill(255),
                Cover::Partial => {}
            }
            let mask = clip.row(r.x, y, w);
            let at = ((y - rect.y) * rect.width + r.x - rect.x) as usize;
            let from = ((y - region.y) * region.width + r.x - region.x) as usize;
            for (i, (d, c)) in to[at..at + w].iter_mut().zip(&px[from..]).enumerate() {
                let mut m = u32::from(cover[i]) * l.opacity / 255;
                if let Some(k) = mask {
                    m = m * u32::from(k[i]) / 255;
                }
                *d = match m {
                    0 => continue,
                    255 => *c,
                    m => mul(*d, 255 - m) + mul(*c, m),
                };
            }
        }
    }

    /// Puts a finished layer over what is below.
    fn compose(&mut self, l: &Layer, mut s: Surface, bounds: PixelRect) {
        let rect = s.rect;
        let mut own = std::mem::take(match &mut s.pixels {
            Target::Own(v) => v,
            Target::Screen(_) => return,
        });
        for f in &l.filters {
            filter(&mut own, rect, f);
        }
        let clip = self.clip();
        let r = bounds.intersect(&clip.rect).intersect(&rect);
        let Some(below) = self.surfaces.last_mut() else {
            return;
        };
        let (to, px) = (below.rect, below.pixels.get());
        let w = r.width as usize;
        for y in r.y..r.bottom() {
            let from = ((y - rect.y) * rect.width + r.x - rect.x) as usize;
            let at = ((y - to.y) * to.width + r.x - to.x) as usize;
            let mask = clip.row(r.x, y, w);
            if l.blend == Blend::Mask {
                for (i, (d, c)) in px[at..at + w].iter_mut().zip(&own[from..]).enumerate() {
                    let keep = (*c >> 24) * l.opacity / 255;
                    let m = mask.map_or(255, |m| m[i] as u32);
                    *d = mul(*d, 255 - m + keep * m / 255);
                }
                continue;
            }
            for (i, (d, c)) in px[at..at + w].iter_mut().zip(&own[from..]).enumerate() {
                if *c == 0 {
                    continue;
                }
                let mut a = l.opacity;
                if let Some(m) = mask {
                    a = mul8(a as u8, m[i]) as u32;
                }
                *d = blend(*d, mul(*c, a), l.blend);
            }
        }
    }
}

#[inline(always)]
fn solid_row(row: &mut [u32], cover: &[u8], color: u32) {
    let opaque = color >> 24 == 255;
    for (d, m) in row.iter_mut().zip(cover) {
        match *m {
            0 => {}
            255 if opaque => *d = color,
            m => *d = over(*d, mul(color, m as u32)),
        }
    }
}

pub(crate) fn matrix(px: &mut [u32], m: &[f32; 20]) {
    for p in px.iter_mut().filter(|p| **p != 0 || m[19] != 0.0) {
        let a = (*p >> 24) as f32 / 255.0;
        let d = if a > 0.0 { a * 255.0 } else { 1.0 };
        let c = [
            (*p >> 16 & 255) as f32 / d,
            (*p >> 8 & 255) as f32 / d,
            (*p & 255) as f32 / d,
            a,
        ];
        let o = [0, 5, 10, 15]
            .map(|i| m[i] * c[0] + m[i + 1] * c[1] + m[i + 2] * c[2] + m[i + 3] * c[3] + m[i + 4]);
        *p = pack(Color {
            r: o[0],
            g: o[1],
            b: o[2],
            a: o[3],
        });
    }
}

fn filter(px: &mut Vec<u32>, rect: PixelRect, f: &Filter) {
    let width = rect.width as usize;
    match f {
        Filter::Graph(g) => g.run(px, rect),
        Filter::Blur(s) => blur(px, width, *s, *s),
        Filter::Matrix(m) => matrix(px, m),
        Filter::DropShadow {
            offset,
            blur: s,
            color,
        } => {
            let c = pack(*color);
            let (w, h) = (width as i32, (px.len() / width.max(1)) as i32);
            // As a number it may be anything: here it only has to end up outside.
            let far = |v: f32| v.clamp(-1e8, 1e8).round() as i32;
            let (dx, dy) = (far(offset.x), far(offset.y));
            let mut shade = vec![0u32; px.len()];
            for y in 0..h {
                for x in 0..w {
                    let (u, v) = (x - dx, y - dy);
                    if u >= 0 && v >= 0 && u < w && v < h {
                        let a = px[(v * w + u) as usize] >> 24;
                        shade[(y * w + x) as usize] = mul(c, a);
                    }
                }
            }
            blur(&mut shade, width, *s, *s);
            for (p, s) in px.iter_mut().zip(shade) {
                *p = over(s, *p);
            }
        }
    }
}

/// Three averages one after the other are almost a Gaussian, and cost the same whatever its size is.
pub(crate) fn blur(px: &mut [u32], width: usize, across: f32, down: f32) {
    if across.max(down) < 0.05 || width == 0 {
        return;
    }
    let height = px.len() / width;
    let mut turned = vec![0u32; px.len()];
    let pass = |from: &mut [u32], to: &mut [u32], w: usize, h: usize, sigma: f32| {
        let mut line = vec![[0.0f32; 4]; w];
        let mut other = line.clone();
        for y in 0..h {
            for (l, p) in line.iter_mut().zip(&from[y * w..]) {
                *l = [24, 16, 8, 0].map(|s| (*p >> s & 255) as f32);
            }
            if sigma >= 0.05 && line.iter().any(|l| l[0] > 0.0) {
                if sigma < 2.0 {
                    kernel(&line, &mut other, sigma);
                    std::mem::swap(&mut line, &mut other);
                } else {
                    for r in box_radii(sigma) {
                        average(&line, &mut other, r);
                        std::mem::swap(&mut line, &mut other);
                    }
                }
            }
            for (x, l) in line.iter().enumerate() {
                let c = l.map(|v| (v + 0.5) as u32);
                to[x * h + y] =
                    c[0] << 24 | c[1].min(c[0]) << 16 | c[2].min(c[0]) << 8 | c[3].min(c[0]);
            }
        }
    };
    // Each pass leaves rows and columns swapped.
    pass(px, &mut turned, width, height, across);
    pass(&mut turned, px, height, width, down);
}

fn kernel(from: &[[f32; 4]], to: &mut [[f32; 4]], sigma: f32) {
    let r = (sigma * 3.0).ceil() as i64;
    let k: Vec<f32> = (-r..=r)
        .map(|x| (-(x * x) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    for (i, o) in to.iter_mut().enumerate() {
        *o = [0.0; 4];
        for (n, k) in k.iter().enumerate() {
            let at = i as i64 + n as i64 - r;
            if at >= 0
                && let Some(p) = from.get(at as usize)
            {
                for c in 0..4 {
                    o[c] += p[c] * k / sum;
                }
            }
        }
    }
}

/// Radii of three boxes with the same variance, with fractions.
fn box_radii(sigma: f32) -> [f32; 3] {
    [((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0; 3]
}

fn average(from: &[[f32; 4]], to: &mut [[f32; 4]], radius: f32) {
    let (n, whole) = (from.len() as i64, radius.floor());
    let (r, part) = (whole as i64, radius - whole);
    let size = 1.0 / (2.0 * radius + 1.0);
    let get = |i: i64| {
        if i >= 0 && i < n {
            from[i as usize]
        } else {
            [0.0; 4]
        }
    };
    let mut sum = [0.0f32; 4];
    for i in -r..=r {
        let p = get(i);
        (0..4).for_each(|c| sum[c] += p[c]);
    }
    for i in 0..n {
        let (a, b) = (get(i - r - 1), get(i + r + 1));
        to[i as usize] =
            [0, 1, 2, 3].map(|c| ((sum[c] + part * (a[c] + b[c])) * size).clamp(0.0, 255.0));
        let out = get(i - r);
        (0..4).for_each(|c| sum[c] += b[c] - out[c]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    fn fill(r: Rect, c: Color) -> Item {
        Item::Fill {
            rect: r,
            corners: Corners::default(),
            paint: Paint::Solid(c),
        }
    }
    fn draw(items: Vec<Item>, w: u32, h: u32) -> Pixmap {
        let mut p = Pixmap::new(w, h);
        p.pixels.fill(0xffff_ffff);
        Renderer::new().draw(&DisplayList { items }, &mut p, 1.0, None);
        p
    }
    /// What was made ready is not made again, and drawing without waiting for it leaves no gap.
    #[test]
    fn images_ready_before_they_are_seen() {
        let times = Arc::new(AtomicUsize::new(0));
        let photo = || {
            let t = times.clone();
            Arc::new(Image::later(40, 40, move || {
                t.fetch_add(1, Ordering::Relaxed);
                Some([0, 0, 255, 255].repeat(40 * 40))
            }))
        };
        let list = |image: &Arc<Image>| DisplayList {
            items: vec![Item::Image {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                source: Rect::new(0.0, 0.0, 40.0, 40.0),
                image: image.clone(),
                sampling: Sampling::Smooth,
            }],
        };
        let mut r = Renderer::new();
        let (a, b) = (list(&photo()), list(&photo()));
        r.prepare(std::slice::from_ref(&a), 20, 20, 1.0);
        let start = std::time::Instant::now();
        while r.cache.images.is_empty() && start.elapsed().as_secs() < 20 {
            std::thread::yield_now();
            r.cache.take_ready();
        }
        for (l, asked) in [(&a, 1), (&b, 2), (&a, 2)] {
            let mut p = Pixmap::new(20, 20);
            r.draw(l, &mut p, 1.0, None);
            assert!(p.pixels.iter().all(|p| *p == 0xff00_00ff));
            assert_eq!(times.load(Ordering::Relaxed), asked);
        }
    }
    fn layer(opacity: f32, filters: Vec<Filter>) -> Item {
        Item::PushLayer {
            opacity,
            transform: Transform::default(),
            blend: Blend::Normal,
            filters,
        }
    }

    #[test]
    fn a_turned_border_has_only_its_sides() {
        let (sin, cos) = 45f32.to_radians().sin_cos();
        for radius in [0.0, 6.0] {
            let p = draw(
                vec![
                    Item::PushLayer {
                        opacity: 1.0,
                        transform: Transform([cos, sin, -sin, cos, 30.0, 5.3]),
                        blend: Blend::Normal,
                        filters: vec![],
                    },
                    Item::Border {
                        rect: Rect::new(0.0, 0.0, 30.0, 30.0),
                        corners: Corners([(0.0, 0.0), (0.0, 0.0), (radius, radius), (0.0, 0.0)]),
                        widths: [0.0, 4.0, 4.0, 0.0],
                        colors: [RED; 4],
                        styles: [Line::Solid; 4],
                    },
                    Item::Pop,
                ],
                60,
                60,
            );
            // The upper half has nothing of the two sides without width; the lower one has the arrow.
            assert!(p.pixels[..60 * 22].iter().all(|c| *c == 0xffff_ffff));
            assert!(p.pixels[60 * 27..].contains(&0xffff_0000));
        }
    }

    #[test]
    fn neighbours_leave_no_gap() {
        let p = draw(
            vec![
                fill(Rect::new(0.0, 0.0, 10.4, 20.0), RED),
                fill(Rect::new(10.4, 0.0, 9.6, 20.0), RED),
            ],
            20,
            20,
        );
        assert!(p.pixels.iter().all(|p| *p == 0xffff_0000));
    }

    #[test]
    fn a_mask_keeps_only_what_it_covers() {
        let p = draw(
            vec![
                layer(1.0, vec![Filter::Matrix(SAME)]),
                fill(Rect::new(0.0, 0.0, 20.0, 10.0), RED),
                Item::PushLayer {
                    opacity: 1.0,
                    transform: Transform::default(),
                    blend: Blend::Mask,
                    filters: vec![],
                },
                fill(Rect::new(5.0, 0.0, 5.0, 10.0), Color::BLACK),
                Item::Pop,
                Item::Pop,
            ],
            20,
            10,
        );
        assert_eq!(p.pixels[2], 0xffff_ffff);
        assert_eq!(p.pixels[7], 0xffff_0000);
        assert_eq!(p.pixels[12], 0xffff_ffff);
    }

    #[rustfmt::skip]
    const SAME: [f32; 20] = [
        1.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    ];

    #[test]
    fn a_group_is_transparent_as_one() {
        let p = draw(
            vec![
                layer(0.5, vec![]),
                fill(Rect::new(0.0, 0.0, 10.0, 10.0), RED),
                fill(Rect::new(5.0, 0.0, 10.0, 10.0), RED),
                Item::Pop,
            ],
            20,
            10,
        );
        assert_eq!(p.pixels[2], p.pixels[7]);
        assert_eq!(p.pixels[2], 0xffff_7f7f);
        assert_eq!(p.pixels[18], 0xffff_ffff);
    }

    #[test]
    fn clips_nest_and_what_does_not_close_does_no_harm() {
        let clip = |r| Item::PushClip {
            rect: r,
            corners: Corners::default(),
        };
        let all = Rect::new(0.0, 0.0, 20.0, 20.0);
        let p = draw(
            vec![
                Item::Pop,
                clip(Rect::new(0.0, 0.0, 10.0, 20.0)),
                clip(Rect::new(5.0, 5.0, 10.0, 5.0)),
                fill(all, RED),
                Item::Pop,
                Item::Pop,
                clip(Rect::new(15.0, 15.0, 5.0, 5.0)),
                fill(all, Color::BLACK),
            ],
            20,
            20,
        );
        let red = p.pixels.iter().filter(|p| **p == 0xffff_0000).count();
        let black = p.pixels.iter().filter(|p| **p == 0xff00_0000).count();
        assert_eq!((red, black), (25, 25));
    }

    /// Bands, zones and threads cannot be noticed.
    #[test]
    fn a_zone_draws_the_same_as_everything() {
        let c = Corners([(30.0, 30.0); 4]);
        let r = Rect::new(20.0, 20.0, 300.0, 200.0);
        let items = vec![
            Item::Shadow {
                rect: r,
                corners: c,
                blur: 30.0,
                spread: 2.0,
                offset: Point { x: 0.0, y: 8.0 },
                color: Color::BLACK,
                inset: false,
            },
            Item::PushClip {
                rect: r,
                corners: c,
            },
            layer(0.7, vec![Filter::Blur(6.0)]),
            fill(Rect::new(50.0, 60.0, 100.0, 90.0), RED),
            Item::Pop,
            Item::Pop,
        ];
        let list = DisplayList { items };
        let whole = draw(list.items.clone(), 340, 260);
        let mut parts = Pixmap::new(340, 260);
        parts.pixels.fill(0xffff_ffff);
        let mut renderer = Renderer::new();
        for z in [
            PixelRect::new(0, 0, 170, 101),
            PixelRect::new(170, 0, 170, 101),
            PixelRect::new(0, 101, 340, 159),
        ] {
            renderer.draw(&list, &mut parts, 1.0, Some(z));
        }
        let most = whole
            .pixels
            .iter()
            .zip(&parts.pixels)
            .map(|(a, b)| (a & 255).abs_diff(b & 255))
            .max();
        assert!(most <= Some(1), "{most:?}");
    }

    #[test]
    fn scroll_moves_and_says_what_is_missing() {
        let mut p = Pixmap::new(10, 10);
        p.pixels[5 * 10 + 5] = 7;
        assert_eq!(p.scroll(0, -3), [PixelRect::new(0, 7, 10, 3)]);
        assert_eq!(p.pixels[2 * 10 + 5], 7);
        assert_eq!(p.scroll(2, 4).len(), 2);
        assert_eq!(p.pixels[6 * 10 + 7], 7);
        assert_eq!(p.scroll(0, 50), [PixelRect::new(0, 0, 10, 10)]);
    }

    #[test]
    fn nonsense_does_not_break_it() {
        let bad = [f32::NAN, f32::INFINITY, -1e30, 1e30, 0.0, -5.0];
        let mut items = vec![];
        for a in bad {
            for b in bad {
                let r = Rect::new(a, b, b, a);
                items.push(fill(r, RED));
                let c = Corners([(a, b); 4]);
                items.push(Item::Shadow {
                    rect: r,
                    corners: c,
                    blur: a,
                    spread: b,
                    offset: Point { x: a, y: b },
                    color: RED,
                    inset: a > b,
                });
                for s in [Line::Dashed, Line::Dotted, Line::Groove] {
                    items.push(Item::Border {
                        rect: r,
                        corners: c,
                        widths: [a, b, 3.0, 4.0],
                        colors: [RED; 4],
                        styles: [s; 4],
                    });
                }
                items.push(Item::PushLayer {
                    opacity: a,
                    transform: Transform([a, b, 1.0, b, a, b]),
                    blend: Blend::Hue,
                    filters: vec![Filter::Blur(a)],
                });
                items.push(fill(Rect::new(0.0, 0.0, 5.0, 5.0), RED));
                items.push(Item::Pop);
            }
        }
        draw(items, 30, 30);
    }
}
