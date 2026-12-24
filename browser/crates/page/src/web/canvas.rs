//! `<canvas>` with its 2D context. What is drawn waits in a list, that becomes pixels when somebody looks at it.
use super::{
    core::{Call, Data, Js, Table, class, dom_error, members, node_of, option},
    net::Net,
};
use crate::{
    state::{State, attribute, tag},
    world::World,
};
use lb_dom::{Document, NodeId};
use lb_gfx::{
    Blend, Cap, Color, Corners, DisplayList, Filter, Glyph, Image, Item, Join, Paint, Path, Pixmap,
    Point, Rect, Renderer, Sampling, Segment, Stop, Stroke, Transform,
};
use lb_js::{ElemType, JsResult, Object, Tracer, Value};
use lb_layout::{Content, Picture};
use lb_text::Query;
use std::{cell::RefCell, collections::HashMap, f32::consts::PI, rc::Rc, sync::Arc};

/// Pixels of one canvas. With more it draws nothing, as in other browsers.
const MAX_PIXELS: u64 = 32 << 20;
/// What waits to be drawn: with more, it is drawn at once.
const MAX_WAITING: usize = 20_000;
const MAX_SAVED: usize = 1000;
const MAX_SEGMENTS: usize = 1_000_000;
const MAX_KNOWN: usize = 500;

/// With what something is painted.
#[derive(Clone)]
pub enum Look {
    Solid(Color),
    Gradient(Rc<RefCell<Gradient>>),
    Pattern {
        image: Arc<Image>,
        across: bool,
        down: bool,
        transform: Rc<RefCell<Transform>>,
        foreign: bool,
    },
}

#[derive(Clone)]
pub struct Gradient {
    shape: Shape,
    stops: Vec<Stop>,
}

#[derive(Clone, Copy)]
enum Shape {
    Linear(Point, Point),
    Radial(Point, f32, Point, f32),
    Conic(Point, f32),
}

#[derive(Clone)]
struct Ink {
    look: Look,
    /// The object it was put with, to give the same one back.
    value: Value,
}

#[derive(Clone)]
struct Pen {
    at: Transform,
    clips: Vec<(Arc<Path>, bool)>,
    fill: Ink,
    stroke: Ink,
    line: Stroke,
    alpha: f32,
    op: &'static str,
    font: String,
    query: Query,
    align: &'static str,
    baseline: &'static str,
    direction: &'static str,
    shadow: Color,
    blur: f32,
    offset: Point,
    smooth: bool,
    quality: &'static str,
}

impl Pen {
    fn new() -> Self {
        let black = Ink {
            look: Look::Solid(BLACK),
            value: Value::UNDEFINED,
        };
        Self {
            at: Transform::default(),
            clips: vec![],
            fill: black.clone(),
            stroke: black,
            line: Stroke {
                miter_limit: 10.0,
                ..Stroke::default()
            },
            alpha: 1.0,
            op: "source-over",
            font: "10px sans-serif".into(),
            query: Query {
                families: vec![lb_text::Family::Generic(lb_text::Generic::SansSerif)],
                size: 10.0,
                ..Query::default()
            },
            align: "start",
            baseline: "alphabetic",
            direction: "inherit",
            shadow: Color::default(),
            blur: 0.0,
            offset: Point::default(),
            smooth: true,
            quality: "low",
        }
    }
}

const BLACK: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

pub struct Context {
    node: NodeId,
    pixmap: Pixmap,
    waiting: DisplayList,
    renderer: Renderer,
    pen: Pen,
    saved: Vec<Pen>,
    /// Already with the transform there was when each piece was added.
    path: Path,
    /// It has something of another site.
    foreign: bool,
    /// It has changed since it was last given to layout.
    changed: bool,
}

impl Context {
    fn new(node: NodeId, width: u32, height: u32) -> Self {
        let fits = u64::from(width) * u64::from(height) <= MAX_PIXELS;
        Self {
            node,
            pixmap: if fits {
                Pixmap::new(width, height)
            } else {
                Pixmap::default()
            },
            waiting: DisplayList::default(),
            renderer: Renderer::new(),
            pen: Pen::new(),
            saved: vec![],
            path: Path::default(),
            foreign: false,
            changed: true,
        }
    }

    pub fn trace(&self, t: &mut Tracer) {
        for p in self.saved.iter().chain([&self.pen]) {
            t.value(p.fill.value);
            t.value(p.stroke.value);
        }
    }
    pub fn size(&self) -> usize {
        self.pixmap.pixels.len() * 4 + (self.waiting.items.len() + self.path.segments.len()) * 64
    }

    fn flush(&mut self) {
        if !self.waiting.items.is_empty() {
            let list = std::mem::take(&mut self.waiting);
            self.renderer.draw(&list, &mut self.pixmap, 1.0, None);
        }
    }

    fn image(&mut self) -> Image {
        self.flush();
        Image {
            width: self.pixmap.width,
            height: self.pixmap.height,
            pixels: plain(&self.pixmap.pixels),
        }
    }

    fn paint(&self, look: &Look) -> Option<Paint> {
        Some(match look {
            Look::Solid(c) => Paint::Solid(*c),
            Look::Gradient(g) => {
                let g = g.borrow();
                let mut stops = g.stops.clone();
                stops.sort_by(|a, b| a.at.total_cmp(&b.at));
                if stops.is_empty() {
                    return None;
                }
                let repeat = false;
                match g.shape {
                    Shape::Linear(from, to) if from == to => return None,
                    Shape::Linear(from, to) => Paint::Linear {
                        from,
                        to,
                        stops,
                        repeat,
                    },
                    Shape::Radial(a, ra, b, rb) if a == b && ra == rb => return None,
                    Shape::Radial(a, ra, b, rb) => Paint::Radial {
                        center: b,
                        radius: (rb, rb),
                        from: Some((a, ra)),
                        stops,
                        repeat,
                    },
                    Shape::Conic(center, a) => Paint::Conic {
                        center,
                        angle: a + PI / 2.0,
                        stops,
                        repeat,
                    },
                }
            }
            Look::Pattern {
                image,
                across,
                down,
                ..
            } => {
                let tile = Rect::new(0.0, 0.0, image.width as f32, image.height as f32);
                let one = Paint::Image {
                    rect: tile,
                    image: image.clone(),
                    sampling: self.sampling(),
                };
                match (across, down) {
                    (false, false) => one,
                    _ => Paint::Tiled {
                        tile,
                        paint: Box::new(one),
                    },
                }
            }
        })
    }

    fn sampling(&self) -> Sampling {
        if self.pen.smooth {
            Sampling::Smooth
        } else {
            Sampling::Nearest
        }
    }

    /// Paints a shape, that is in the coordinates of the page, with the ink of the pen.
    fn shape(&mut self, path: Path, even_odd: bool, stroke: bool) {
        let ink = if stroke {
            self.pen.stroke.look.clone()
        } else {
            self.pen.fill.look.clone()
        };
        let Some(paint) = self.paint(&ink) else {
            return;
        };
        let mut items = vec![];
        if let Look::Pattern {
            image,
            across,
            down,
            transform,
            foreign,
        } = &ink
        {
            self.foreign |= foreign;
            // The shape stays where it is, and what fills it moves.
            let t = *transform.borrow();
            let Some(back) = t.invert() else { return };
            const FAR: f32 = 100_000.0;
            let (w, h) = (image.width as f32, image.height as f32);
            let (x, w) = if *across { (-FAR, 2.0 * FAR) } else { (0.0, w) };
            let (y, h) = if *down { (-FAR, 2.0 * FAR) } else { (0.0, h) };
            items.push(layer(1.0, t));
            items.push(Item::PushClip {
                rect: Rect::new(x, y, w, h),
                corners: Corners::default(),
            });
            items.push(Item::Path {
                path: Arc::new(path.transformed(&back)),
                paint,
                even_odd,
            });
            items.extend([Item::Pop, Item::Pop]);
        } else {
            items.push(Item::Path {
                path: Arc::new(path),
                paint,
                even_odd,
            });
        }
        self.put(items);
    }

    /// Draws something that is in the coordinates of the page, with all that the pen says.
    fn put(&mut self, items: Vec<Item>) {
        let pen = &self.pen;
        if pen.at.invert().is_none() || self.pixmap.pixels.is_empty() {
            return;
        }
        let mut out: Vec<Item> = vec![];
        let shadow = pen.shadow.a > 0.0 && (pen.blur > 0.0 || pen.offset != Point::default());
        let blend = blend_of(pen.op);
        if pen.alpha < 1.0 || shadow || blend.is_some_and(|b| b != Blend::Normal) {
            let filters = if shadow {
                vec![Filter::DropShadow {
                    offset: pen.offset,
                    blur: pen.blur / 2.0,
                    color: pen.shadow,
                }]
            } else {
                vec![]
            };
            let (transform, blend) = (Transform::default(), blend.unwrap_or_default());
            out.push(Item::PushLayer {
                opacity: pen.alpha,
                transform,
                blend,
                filters,
            });
        }
        out.push(layer(1.0, pen.at));
        let open = out.len();
        out.extend(items);
        out.extend((0..open).map(|_| Item::Pop));
        // The clip stays outside: what a mode of mixing does ends there.
        let clips: Vec<Item> = pen
            .clips
            .iter()
            .map(|(p, e)| Item::PushClipPath {
                path: p.clone(),
                even_odd: *e,
            })
            .collect();
        if blend.is_some() {
            let n = clips.len();
            self.waiting.items.extend(clips);
            self.waiting.items.extend(out);
            self.waiting.items.extend((0..n).map(|_| Item::Pop));
            if self.waiting.items.len() > MAX_WAITING {
                self.flush();
            }
        } else {
            let op = pen.op;
            self.mix(clips, out, op);
        }
        self.changed = true;
    }

    /// The modes that also change what the new thing does not touch: pixel by pixel.
    fn mix(&mut self, clips: Vec<Item>, items: Vec<Item>, op: &str) {
        self.flush();
        let (w, h) = (self.pixmap.width, self.pixmap.height);
        let mut new = Pixmap::new(w, h);
        self.renderer
            .draw(&DisplayList { items }, &mut new, 1.0, None);
        let mask = (!clips.is_empty()).then(|| {
            let n = clips.len();
            let mut items = clips;
            let rect = Rect::new(0.0, 0.0, w as f32, h as f32);
            items.push(Item::Fill {
                rect,
                corners: Corners::default(),
                paint: Paint::Solid(BLACK),
            });
            items.extend((0..n).map(|_| Item::Pop));
            let mut m = Pixmap::new(w, h);
            self.renderer
                .draw(&DisplayList { items }, &mut m, 1.0, None);
            m
        });
        for (i, (d, s)) in self.pixmap.pixels.iter_mut().zip(&new.pixels).enumerate() {
            let (sa, da) = (*s >> 24, *d >> 24);
            // How much of each one stays, of 255.
            let (a, b) = match op {
                "source-in" => (da, 0),
                "source-out" => (255 - da, 0),
                "source-atop" => (da, 255 - sa),
                "destination-over" => (255 - da, 255),
                "destination-in" => (0, sa),
                "destination-out" => (0, 255 - sa),
                "destination-atop" => (255 - da, sa),
                "xor" => (255 - da, 255 - sa),
                // `copy`.
                _ => (255, 0),
            };
            let out = add(*s, a, *d, b);
            *d = match mask.as_ref().map(|m| m.pixels[i] >> 24) {
                None | Some(255) => out,
                Some(m) => add(out, m, *d, 255 - m),
            };
        }
    }

    fn stroked(&self, path: &Path) -> Path {
        let t = self.pen.at.0;
        let scale = (t[0] * t[3] - t[1] * t[2]).abs().sqrt().clamp(0.01, 1000.0);
        path.stroke(&self.pen.line, scale)
    }

    /// The path of the context, in the coordinates of now.
    fn own_path(&self) -> Path {
        self.pen
            .at
            .invert()
            .map_or_else(Path::default, |b| self.path.transformed(&b))
    }

    fn grow(&mut self, add: Path) {
        if self.path.segments.len() + add.segments.len() < MAX_SEGMENTS {
            self.path
                .segments
                .extend(add.transformed(&self.pen.at).segments);
        }
    }

    fn clear(&mut self, r: Rect) {
        let mut pen = Pen {
            at: self.pen.at,
            clips: self.pen.clips.clone(),
            ..Pen::new()
        };
        let t = pen.at.0;
        let all = pen.at.apply_rect(r);
        let (w, h) = (self.pixmap.width as f32, self.pixmap.height as f32);
        // The most common by far: everything, before painting it again.
        if t[1] == 0.0
            && t[2] == 0.0
            && pen.clips.is_empty()
            && all.x <= 0.0
            && all.y <= 0.0
            && all.right() >= w
            && all.bottom() >= h
        {
            self.waiting.items.clear();
            self.pixmap.pixels.fill(0);
            self.changed = true;
            return;
        }
        pen.op = "destination-out";
        let pen = std::mem::replace(&mut self.pen, pen);
        self.shape(rectangle(r), false, false);
        self.pen = pen;
    }

    fn covers(&self, path: &Path, even_odd: bool, at: Point) -> bool {
        let to = Transform::translate(0.5 - at.x, 0.5 - at.y);
        let item = Item::Path {
            path: Arc::new(path.transformed(&to)),
            paint: Paint::Solid(BLACK),
            even_odd,
        };
        let mut p = Pixmap::new(1, 1);
        Renderer::new().draw(&DisplayList { items: vec![item] }, &mut p, 1.0, None);
        p.pixels.first().is_some_and(|p| p >> 24 > 127)
    }
}

/// `a` parts of `x` and `b` of `y`, of 255 each.
fn add(x: u32, a: u32, y: u32, b: u32) -> u32 {
    let one = |s: u32| {
        let v = ((x >> s & 255) * a + (y >> s & 255) * b + 127) / 255;
        v.min(255) << s
    };
    one(24) | one(16) | one(8) | one(0)
}

fn layer(opacity: f32, transform: Transform) -> Item {
    Item::PushLayer {
        opacity,
        transform,
        blend: Blend::Normal,
        filters: vec![],
    }
}

/// `None`: it is not drawn over, but mixed pixel by pixel.
fn blend_of(op: &str) -> Option<Blend> {
    Some(match op {
        "source-over" => Blend::Normal,
        "lighter" => Blend::Add,
        "multiply" => Blend::Multiply,
        "screen" => Blend::Screen,
        "overlay" => Blend::Overlay,
        "darken" => Blend::Darken,
        "lighten" => Blend::Lighten,
        "color-dodge" => Blend::ColorDodge,
        "color-burn" => Blend::ColorBurn,
        "hard-light" => Blend::HardLight,
        "soft-light" => Blend::SoftLight,
        "difference" => Blend::Difference,
        "exclusion" => Blend::Exclusion,
        "hue" => Blend::Hue,
        "saturation" => Blend::Saturation,
        "color" => Blend::Color,
        "luminosity" => Blend::Luminosity,
        _ => return None,
    })
}

const OPS: &[&str] = &[
    "source-over",
    "source-in",
    "source-out",
    "source-atop",
    "destination-over",
    "destination-in",
    "destination-out",
    "destination-atop",
    "lighter",
    "copy",
    "xor",
    "multiply",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "color-dodge",
    "color-burn",
    "hard-light",
    "soft-light",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// From the pixels of the drawing (`ARGB`, with the alpha multiplied in) to those of an image or a script.
fn plain(pixels: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() * 4);
    for p in pixels {
        let a = p >> 24;
        let c = |s: u32| match a {
            0 => 0,
            255 => (p >> s & 255) as u8,
            _ => (((p >> s & 255) * 255 + a / 2) / a).min(255) as u8,
        };
        out.extend([c(16), c(8), c(0), a as u8]);
    }
    out
}

fn premultiplied(p: &[u8]) -> u32 {
    let a = u32::from(p[3]);
    let c = |v: u8| (u32::from(v) * a + 127) / 255;
    a << 24 | c(p[0]) << 16 | c(p[1]) << 8 | c(p[2])
}

fn png(i: &Image) -> Option<Vec<u8>> {
    let mut out = std::io::Cursor::new(vec![]);
    let kind = image::ImageFormat::Png;
    image::write_buffer_with_format(
        &mut out,
        &i.pixels,
        i.width,
        i.height,
        image::ColorType::Rgba8,
        kind,
    )
    .ok()?;
    Some(out.into_inner())
}

// --- Colors and fonts, that are written as in a style sheet.

/// A document with a single element: what is written in its style, the engine of styles understands.
pub struct Words {
    engine: lb_css::Engine,
    doc: Document,
    node: NodeId,
    colors: HashMap<String, Option<Color>>,
    fonts: HashMap<String, Option<Query>>,
}

impl Words {
    fn new(s: &State) -> Option<Self> {
        let doc = lb_html::parse(
            b"<!doctype html><i></i>",
            Some("utf-8"),
            &lb_html::Options::default(),
        )
        .document;
        let node = doc.subtree(doc.root()).find(|n| tag(&doc, *n) == "i")?;
        let engine = lb_css::Engine::new(crate::state::environment(&s.view, &s.fonts));
        Some(Self {
            engine,
            doc,
            node,
            colors: HashMap::new(),
            fonts: HashMap::new(),
        })
    }
    fn style(&mut self, name: &str, value: &str) -> Option<&lb_css::ComputedStyle> {
        let mut d = lb_css::Declarations::parse("");
        if !d.set(name, value, false) {
            return None;
        }
        self.doc.set_attribute(self.node, "style", &d.text());
        self.engine.update(&self.doc, &lb_css::State::default());
        self.engine.styles().get(self.node).map(|s| &**s)
    }
    fn color(&mut self, text: &str) -> Option<Color> {
        if let Some(c) = self.colors.get(text) {
            return *c;
        }
        let c = self.style("color", text).map(|s| {
            let c = s.text_color();
            Color {
                r: c.r,
                g: c.g,
                b: c.b,
                a: c.a,
            }
        });
        if self.colors.len() > MAX_KNOWN {
            self.colors.clear();
        }
        self.colors.insert(text.into(), c);
        c
    }
    fn font(&mut self, text: &str) -> Option<Query> {
        if let Some(c) = self.fonts.get(text) {
            return c.clone();
        }
        let q = self
            .style("font", text)
            .map(|s| crate::fonts::query(&s.font));
        if self.fonts.len() > MAX_KNOWN {
            self.fonts.clear();
        }
        self.fonts.insert(text.into(), q.clone());
        q
    }
}

fn words<T>(w: &World, f: impl FnOnce(&mut Words) -> Option<T>) -> Option<T> {
    let mut all = w.web.words.borrow_mut();
    if all.is_none() {
        *all = Words::new(&w.state.borrow());
    }
    f(all.as_mut()?)
}

fn color_text(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c.a >= 1.0 {
        format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
    } else {
        format!(
            "rgba({}, {}, {}, {})",
            b(c.r),
            b(c.g),
            b(c.b),
            (c.a * 1000.0).round() / 1000.0
        )
    }
}

// --- Paths.

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn rectangle(r: Rect) -> Path {
    let (x, y) = (r.x + r.width, r.y + r.height);
    Path::polygon(&[point(r.x, r.y), point(x, r.y), point(x, y), point(r.x, y)])
}

/// Where the next piece starts.
fn last(p: &Path) -> Option<Point> {
    match p.segments.last()? {
        Segment::Move(a) | Segment::Line(a) | Segment::Quad(_, a) | Segment::Cubic(_, _, a) => {
            Some(*a)
        }
        Segment::Close => p.segments.iter().rev().find_map(|s| {
            if let Segment::Move(a) = s {
                Some(*a)
            } else {
                None
            }
        }),
    }
}

/// A piece of an ellipse, in curves of a quarter of a turn at most.
fn arc(out: &mut Path, joined: bool, c: Point, r: (f32, f32), turn: f32, from: f32, sweep: f32) {
    let (sin, cos) = turn.sin_cos();
    let at = |x: f32, y: f32| {
        point(
            c.x + x * r.0 * cos - y * r.1 * sin,
            c.y + x * r.0 * sin + y * r.1 * cos,
        )
    };
    let start = at(from.cos(), from.sin());
    out.segments.push(if joined {
        Segment::Line(start)
    } else {
        Segment::Move(start)
    });
    let n = (sweep.abs() / (PI / 2.0) - 0.001).ceil().clamp(1.0, 4.0);
    let step = sweep / n;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    for i in 0..n as usize {
        let (a, b) = (from + step * i as f32, from + step * (i + 1) as f32);
        let ((sa, ca), (sb, cb)) = (a.sin_cos(), b.sin_cos());
        out.cubic_to(
            at(ca - k * sa, sa + k * ca),
            at(cb + k * sb, sb - k * cb),
            at(cb, sb),
        );
    }
}

/// How much it turns: a whole turn at most.
fn sweep(from: f32, to: f32, back: bool) -> f32 {
    let full = 2.0 * PI;
    let d = to - from;
    if !back && d >= full || back && -d >= full {
        return if back { -full } else { full };
    }
    let d = d.rem_euclid(full);
    if back && d > 0.0 { d - full } else { d }
}

/// `arcTo`: the two lines, joined by a piece of a circle.
fn corner(out: &mut Path, now: Point, a: Point, b: Point, r: f32) {
    let unit = |p: Point| {
        let (x, y) = (p.x - a.x, p.y - a.y);
        let l = x.hypot(y);
        (x / l, y / l, l)
    };
    let (u, v) = (unit(now), unit(b));
    let cross = u.0 * v.1 - u.1 * v.0;
    if u.2 == 0.0 || v.2 == 0.0 || r == 0.0 || cross.abs() < 1e-6 {
        out.line_to(a.x, a.y);
        return;
    }
    let half = (u.0 * v.0 + u.1 * v.1).clamp(-1.0, 1.0).acos() / 2.0;
    let d = r / half.tan();
    let (p, q) = (
        point(a.x + u.0 * d, a.y + u.1 * d),
        point(a.x + v.0 * d, a.y + v.1 * d),
    );
    let m = (u.0 + v.0, u.1 + v.1);
    let l = m.0.hypot(m.1);
    let far = r / half.sin();
    let c = point(a.x + m.0 / l * far, a.y + m.1 / l * far);
    let (from, to) = ((p.y - c.y).atan2(p.x - c.x), (q.y - c.y).atan2(q.x - c.x));
    arc(
        out,
        true,
        c,
        (r, r),
        0.0,
        from,
        sweep(from, to, cross > 0.0),
    );
}

/// `None` if some is not a finite number: then nothing is done.
fn numbers<const N: usize>(c: &mut Call, from: usize) -> JsResult<Option<[f32; N]>> {
    let mut out = [0.0; N];
    let mut good = true;
    for (i, o) in out.iter_mut().enumerate() {
        let v = c.num(from + i)?;
        good &= v.is_finite();
        *o = v.clamp(-1e7, 1e7) as f32;
    }
    Ok(good.then_some(out))
}

/// What a method adds to a path, the same in a context and in a `Path2D`. `now`: where that path is.
fn piece(c: &mut Call, what: &str, now: Option<Point>) -> JsResult<Path> {
    let mut p = Path::default();
    let begin = |p: &mut Path, x: f32, y: f32| {
        if now.is_none() {
            p.move_to(x, y);
        }
    };
    match what {
        "closePath" => {
            if now.is_some() {
                p.close();
            }
        }
        "moveTo" => {
            if let Some([x, y]) = numbers(c, 0)? {
                p.move_to(x, y);
            }
        }
        "lineTo" => {
            if let Some([x, y]) = numbers(c, 0)? {
                if now.is_some() {
                    p.line_to(x, y)
                } else {
                    p.move_to(x, y)
                }
            }
        }
        "quadraticCurveTo" => {
            if let Some([a, b, x, y]) = numbers(c, 0)? {
                begin(&mut p, a, b);
                p.segments.push(Segment::Quad(point(a, b), point(x, y)));
            }
        }
        "bezierCurveTo" => {
            if let Some([a, b, d, e, x, y]) = numbers(c, 0)? {
                begin(&mut p, a, b);
                p.cubic_to(point(a, b), point(d, e), point(x, y));
            }
        }
        "rect" => {
            if let Some([x, y, w, h]) = numbers(c, 0)? {
                p = rectangle(Rect {
                    x,
                    y,
                    width: w,
                    height: h,
                });
                p.move_to(x, y);
            }
        }
        "roundRect" => {
            if let Some([x, y, w, h]) = numbers(c, 0)? {
                let radii = radii(c)?;
                // With negative sizes it goes the other way: the corners change places.
                let r = Rect {
                    x: x.min(x + w),
                    y: y.min(y + h),
                    width: w.abs(),
                    height: h.abs(),
                };
                p = Path::rounded(r, radii);
                p.move_to(x, y);
            }
        }
        "arc" => {
            if let Some([x, y, r, from, to]) = numbers(c, 0)? {
                if r < 0.0 {
                    return c.fail("IndexSizeError", "The radius provided is negative.");
                }
                arc(
                    &mut p,
                    now.is_some(),
                    point(x, y),
                    (r, r),
                    0.0,
                    from,
                    sweep(from, to, c.yes(5)),
                );
            }
        }
        "ellipse" => {
            if let Some([x, y, a, b, turn, from, to]) = numbers(c, 0)? {
                if a < 0.0 || b < 0.0 {
                    return c.fail("IndexSizeError", "The radius provided is negative.");
                }
                arc(
                    &mut p,
                    now.is_some(),
                    point(x, y),
                    (a, b),
                    turn,
                    from,
                    sweep(from, to, c.yes(7)),
                );
            }
        }
        _ => {
            if let Some([a, b, x, y, r]) = numbers(c, 0)? {
                if r < 0.0 {
                    return c.fail("IndexSizeError", "The radius provided is negative.");
                }
                begin(&mut p, a, b);
                corner(
                    &mut p,
                    now.unwrap_or(point(a, b)),
                    point(a, b),
                    point(x, y),
                    r,
                );
            }
        }
    }
    Ok(p)
}

fn radii(c: &mut Call) -> JsResult<Corners> {
    let v = c.arg(4);
    let list = match v.as_object() {
        Some(o) if !c.cx.get_str(o, "length")?.is_undefined() => {
            let n = option(c.cx, v, "length")?.as_number().unwrap_or(0.0) as usize;
            (0..n.min(4))
                .map(|i| option(c.cx, v, &i.to_string()))
                .collect::<JsResult<Vec<_>>>()?
        }
        _ => vec![v],
    };
    let mut all = vec![];
    for v in list {
        let r = if v.as_object().is_some() {
            let (x, y) = (option(c.cx, v, "x")?, option(c.cx, v, "y")?);
            (c.cx.to_number(x)?, c.cx.to_number(y)?)
        } else if v.is_undefined() {
            (0.0, 0.0)
        } else {
            let n = c.cx.to_number(v)?;
            (n, n)
        };
        if r.0 < 0.0 || r.1 < 0.0 {
            return Err(c.cx.range_error("The radius provided is negative."));
        }
        let f = |v: f64| if v.is_finite() { v as f32 } else { 0.0 };
        all.push((f(r.0), f(r.1)));
    }
    Ok(Corners(match all[..] {
        [a, b, c, d] => [a, b, c, d],
        [a, b, c] => [a, b, c, b],
        [a, b] => [a, b, a, b],
        [a] => [a; 4],
        _ => [(0.0, 0.0); 4],
    }))
}

// --- Text.

struct Writing {
    runs: Vec<(Arc<lb_gfx::FontFace>, Vec<Glyph>)>,
    width: f32,
    /// How far it goes from its origin: left, up, right and down.
    edges: [f32; 4],
    metrics: lb_text::Metrics,
    start: f32,
    base: f32,
}

fn write(c: &mut Call) -> JsResult<Writing> {
    let text: String = c
        .str(0)?
        .chars()
        .map(|x| if x.is_ascii_whitespace() { ' ' } else { x })
        .collect();
    let pen = c.context()?.borrow().pen.clone();
    let font = c.s().fonts.select(&pen.query);
    let rtl = pen.direction == "rtl";
    let shaped = font.shape(&text, rtl);
    let (mut x, mut runs) = (0.0, vec![]);
    for run in &shaped.runs {
        let glyphs = run.glyphs.iter().map(|g| {
            let glyph = Glyph {
                id: g.id,
                at: point(x + g.offset.0, g.offset.1),
            };
            x += g.advance;
            glyph
        });
        let glyphs: Vec<_> = glyphs.collect();
        runs.push((run.font(), glyphs));
    }
    let m = font.metrics();
    let start = match pen.align {
        "center" => -x / 2.0,
        "right" => -x,
        "end" if !rtl => -x,
        "start" if rtl => -x,
        _ => 0.0,
    };
    let base = match pen.baseline {
        "top" => m.ascent,
        "hanging" => m.ascent * 0.8,
        "middle" => (m.ascent - m.descent) / 2.0,
        "bottom" | "ideographic" => -m.descent,
        _ => 0.0,
    };
    Ok(Writing {
        runs,
        width: x,
        edges: [0.0; 4],
        metrics: *m,
        start,
        base,
    })
}

impl Writing {
    fn outline(&self, size: f32) -> Path {
        let mut all = Path::default();
        for (face, glyphs) in &self.runs {
            for g in glyphs {
                if let Some(p) = lb_gfx::glyph_outline(face, size, g.id) {
                    all.segments.extend(
                        p.transformed(&Transform::translate(g.at.x, g.at.y))
                            .segments,
                    );
                }
            }
        }
        all
    }
}

fn draw_text(c: &mut Call, stroke: bool) -> JsResult<()> {
    let Some([x, y]) = numbers(c, 1)? else {
        return Ok(());
    };
    let most = if c.arg(3).is_undefined() {
        f64::INFINITY
    } else {
        c.num(3)?
    };
    if most.is_nan() || most <= 0.0 {
        return Ok(());
    }
    let t = write(c)?;
    let squeeze = if f64::from(t.width) > most {
        most as f32 / t.width
    } else {
        1.0
    };
    let place = Transform([squeeze, 0.0, 0.0, 1.0, x + t.start * squeeze, y + t.base]);
    let cx = c.context()?;
    let mut k = cx.borrow_mut();
    let size = k.pen.query.size;
    // What is not a plain color has its place in the page, not in the letters.
    let solid = if let Look::Solid(col) = k.pen.fill.look {
        Some(col)
    } else {
        None
    };
    match solid.filter(|_| !stroke) {
        Some(col) => {
            let mut items = vec![layer(1.0, place)];
            items.extend(t.runs.into_iter().map(|(face, glyphs)| Item::Glyphs {
                face,
                size,
                paint: Paint::Solid(col),
                glyphs,
            }));
            items.push(Item::Pop);
            k.put(items);
        }
        None => {
            let p = t.outline(size).transformed(&place);
            let p = if stroke { k.stroked(&p) } else { p };
            k.shape(p, false, stroke);
        }
    }
    Ok(())
}

fn measure(c: &mut Call) -> JsResult<Object> {
    let mut t = write(c)?;
    let size = c.context()?.borrow().pen.query.size;
    let p = t.outline(size);
    if !p.segments.is_empty() {
        let b = p.bounds();
        t.edges = [
            -(b.x + t.start),
            -(b.y + t.base),
            b.right() + t.start,
            b.bottom() + t.base,
        ];
    }
    let o = c.make("TextMetrics", Data::Plain)?;
    let (m, e) = (&t.metrics, t.edges);
    let all = [
        ("width", t.width),
        ("actualBoundingBoxLeft", e[0]),
        ("actualBoundingBoxAscent", e[1]),
        ("actualBoundingBoxRight", e[2]),
        ("actualBoundingBoxDescent", e[3]),
        ("fontBoundingBoxAscent", m.ascent - t.base),
        ("fontBoundingBoxDescent", m.descent + t.base),
        ("emHeightAscent", m.ascent - t.base),
        ("emHeightDescent", m.descent + t.base),
        ("alphabeticBaseline", -t.base),
        ("hangingBaseline", m.ascent * 0.8 - t.base),
        ("ideographicBaseline", -m.descent - t.base),
    ];
    for (n, v) in all {
        put_field(c, o, n, Value::number(f64::from(v)));
    }
    Ok(o)
}

fn put_field(c: &mut Call, o: Object, name: &'static str, v: Value) {
    if let Some(o) = c.cx.host_mut::<super::core::Obj>(o) {
        o.set_field(name, v);
    }
}

// --- Images.

/// An image, or another canvas, as it is now. And whether it is of another site.
type Source = (Arc<Image>, (f32, f32), bool);

fn source(c: &mut Call, i: usize) -> JsResult<Option<Source>> {
    let v = c.arg(i);
    let Some(n) = node_of(c.cx, v) else {
        return Err(c
            .cx
            .type_error("The provided value is not of type 'CanvasImageSource'"));
    };
    let name = tag(&c.s().doc, n).to_string();
    if name == "canvas" {
        let known = c.w.web.canvases.borrow().get(&n).cloned();
        let Some(k) = known else {
            let (w, h) = measures(&c.s(), n);
            return Ok((w > 0 && h > 0).then(|| {
                (
                    Arc::new(blank(w.min(4096), h.min(4096))),
                    (w as f32, h as f32),
                    false,
                )
            }));
        };
        let mut k = k.borrow_mut();
        let i = k.image();
        if i.width == 0 || i.height == 0 {
            drop(k);
            return c.fail(
                "InvalidStateError",
                "The image argument is a canvas element with a width or height of 0.",
            );
        }
        let size = (i.width as f32, i.height as f32);
        return Ok(Some((Arc::new(i), size, k.foreign)));
    }
    if name != "img" {
        return Ok(None);
    }
    let s = c.s();
    let foreign = s
        .shown
        .of_node
        .get(&n)
        .is_some_and(|k| s.shown.foreign.contains(&k.0));
    let Some(p) = lb_layout::Resources::picture(&s.shown, n) else {
        return Ok(None);
    };
    let Picture {
        content,
        width,
        height,
        ..
    } = p;
    Ok(match content {
        Content::Pixels(i) => {
            let size = (
                width.unwrap_or(i.width as f32),
                height.unwrap_or(i.height as f32),
            );
            Some((i, size, foreign))
        }
        Content::Drawing(list, size) => {
            // At twice its size, so that it can grow a little.
            let (w, h) = (
                (size.width * 2.0).clamp(1.0, 4096.0),
                (size.height * 2.0).clamp(1.0, 4096.0),
            );
            let mut p = Pixmap::new(w as u32, h as u32);
            let mut items = vec![layer(
                1.0,
                Transform::scale(w / size.width.max(0.01), h / size.height.max(0.01)),
            )];
            items.extend(list.items.iter().cloned());
            items.push(Item::Pop);
            Renderer::new().draw(&DisplayList { items }, &mut p, 1.0, None);
            let i = Image {
                width: p.width,
                height: p.height,
                pixels: plain(&p.pixels),
            };
            Some((Arc::new(i), (size.width, size.height), foreign))
        }
    })
}

fn blank(width: u32, height: u32) -> Image {
    Image {
        width,
        height,
        pixels: vec![0; width as usize * height as usize * 4],
    }
}

fn draw_image(c: &mut Call) -> JsResult<()> {
    let count = c.a.len();
    let Some((image, size, foreign)) = source(c, 0)? else {
        return Ok(());
    };
    let all = |(w, h): (f32, f32)| Rect {
        x: 0.0,
        y: 0.0,
        width: w,
        height: h,
    };
    let (from, to) = if count >= 9 {
        let Some([a, b, d, e, x, y, w, h]) = numbers(c, 1)? else {
            return Ok(());
        };
        (
            Rect {
                x: a,
                y: b,
                width: d,
                height: e,
            },
            Rect {
                x,
                y,
                width: w,
                height: h,
            },
        )
    } else if count >= 5 {
        let Some([x, y, w, h]) = numbers(c, 1)? else {
            return Ok(());
        };
        (
            all(size),
            Rect {
                x,
                y,
                width: w,
                height: h,
            },
        )
    } else if count >= 3 {
        let Some([x, y]) = numbers(c, 1)? else {
            return Ok(());
        };
        (
            all(size),
            Rect {
                x,
                y,
                width: size.0,
                height: size.1,
            },
        )
    } else {
        return Err(c.cx.type_error("3 arguments required"));
    };
    let right = |r: Rect| Rect {
        x: r.x.min(r.x + r.width),
        y: r.y.min(r.y + r.height),
        width: r.width.abs(),
        height: r.height.abs(),
    };
    let (from, to) = (right(from), right(to));
    // What is outside of the image is not drawn, and what is inside does not move.
    let cut = from.intersect(&all(size));
    if cut.is_empty() || to.is_empty() {
        return Ok(());
    }
    let (kx, ky) = (to.width / from.width, to.height / from.height);
    let rect = Rect::new(
        to.x + (cut.x - from.x) * kx,
        to.y + (cut.y - from.y) * ky,
        cut.width * kx,
        cut.height * ky,
    );
    let (dx, dy) = (image.width as f32 / size.0, image.height as f32 / size.1);
    let source = Rect::new(cut.x * dx, cut.y * dy, cut.width * dx, cut.height * dy);
    let k = c.context()?;
    let mut k = k.borrow_mut();
    k.foreign |= foreign;
    let sampling = k.sampling();
    k.put(vec![Item::Image {
        rect,
        source,
        image,
        sampling,
    }]);
    Ok(())
}

fn image_data(c: &mut Call, width: usize, height: usize, bytes: Vec<u8>) -> JsResult<Object> {
    let data = c.cx.new_typed_array(ElemType::U8C, bytes);
    let o = c.make("ImageData", Data::Plain)?;
    put_field(c, o, "data", data.into());
    put_field(c, o, "width", width.into());
    put_field(c, o, "height", height.into());
    Ok(o)
}

fn side(c: &mut Call, i: usize) -> JsResult<(i32, bool)> {
    let v = c.int(i)?;
    if v == 0 {
        return c.fail("IndexSizeError", "The source width or height is zero.");
    }
    Ok((v.saturating_abs(), v < 0))
}

fn room(c: &mut Call, w: i32, h: i32) -> JsResult<usize> {
    if w as u64 * h as u64 > MAX_PIXELS {
        return Err(c.cx.range_error("Out of memory at ImageData creation"));
    }
    Ok(w as usize * h as usize * 4)
}

fn read(c: &mut Call) -> JsResult<Object> {
    let (x, y) = (c.int(0)?, c.int(1)?);
    let ((w, left), (h, up)) = (side(c, 2)?, side(c, 3)?);
    let bytes = room(c, w, h)?;
    let (x, y) = (
        if left { x.saturating_sub(w) } else { x },
        if up { y.saturating_sub(h) } else { y },
    );
    let k = c.context()?;
    if k.borrow().foreign {
        return c.fail(
            "SecurityError",
            "The canvas has been tainted by cross-origin data.",
        );
    }
    let mut out = Vec::with_capacity(bytes);
    {
        let mut k = k.borrow_mut();
        k.flush();
        let (pw, ph) = (k.pixmap.width as i32, k.pixmap.height as i32);
        for j in 0..h {
            let row = y.saturating_add(j);
            for i in 0..w {
                let col = x.saturating_add(i);
                let inside = (0..pw).contains(&col) && (0..ph).contains(&row);
                let p = if inside {
                    k.pixmap.pixels[(row * pw + col) as usize]
                } else {
                    0
                };
                out.extend(plain(&[p]));
            }
        }
    }
    image_data(c, w as usize, h as usize, out)
}

fn put_back(c: &mut Call) -> JsResult<()> {
    let v = c.arg(0);
    let (data, w) = (option(c.cx, v, "data")?, option(c.cx, v, "width")?);
    let (dx, dy) = (c.int(1)?, c.int(2)?);
    let w = w.as_number().unwrap_or(0.0) as i32;
    let Some(bytes) = c.cx.bytes(data).map(<[u8]>::to_vec).filter(|_| w > 0) else {
        return Err(c.cx.type_error("parameter 1 is not of type 'ImageData'"));
    };
    let h = (bytes.len() / 4 / w as usize) as i32;
    let (mut a, mut b, mut e, mut f) = (0, 0, w, h);
    if c.a.len() >= 7 {
        (a, b) = (c.int(3)?, c.int(4)?);
        (e, f) = (c.int(5)?.saturating_add(a), c.int(6)?.saturating_add(b));
        (a, e) = (a.min(e).max(0), a.max(e).min(w));
        (b, f) = (b.min(f).max(0), b.max(f).min(h));
    }
    let k = c.context()?;
    let mut k = k.borrow_mut();
    k.flush();
    k.changed = true;
    let (pw, ph) = (k.pixmap.width as i32, k.pixmap.height as i32);
    for j in b..f {
        for i in a..e {
            let (x, y) = (dx.saturating_add(i), dy.saturating_add(j));
            if (0..pw).contains(&x) && (0..ph).contains(&y) {
                let from = (j as usize * w as usize + i as usize) * 4;
                k.pixmap.pixels[(y * pw + x) as usize] = premultiplied(&bytes[from..from + 4]);
            }
        }
    }
    Ok(())
}

// --- The element.

fn measures(s: &State, n: NodeId) -> (u32, u32) {
    let get = |a: &str, d: u32| {
        attribute(&s.doc, n, a)
            .and_then(|v| {
                let v = v.trim_start().trim_start_matches('+');
                let end = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
                v[..end].parse().ok()
            })
            .unwrap_or(d)
    };
    (get("width", 300), get("height", 150))
}

/// Its size has been written: it is empty again.
pub fn restart(w: &World, s: &mut State, n: NodeId) {
    if let Some(k) = w.web.canvases.borrow().get(&n) {
        let (width, height) = measures(s, n);
        let mut k = k.borrow_mut();
        *k = Context::new(n, width, height);
    }
}

/// Before painting: what has been drawn goes to where layout sees it.
pub fn show(w: &World) {
    let mut all = w.web.canvases.borrow_mut();
    if all.is_empty() {
        return;
    }
    let mut s = w.state.borrow_mut();
    all.retain(|n, _| s.doc.is_alive(*n));
    for (n, k) in all.iter() {
        let mut k = k.borrow_mut();
        if std::mem::take(&mut k.changed) {
            let i = k.image();
            s.shown.drawn.insert(*n, Picture::pixels(Arc::new(i), 1.0));
            s.stale_layout = true;
        }
    }
}

fn context_of(c: &mut Call) -> JsResult<Option<Object>> {
    if c.str(0)? != "2d" {
        return Ok(None);
    }
    if let Some(o) = c.field("2d")?.as_object() {
        return Ok(Some(o));
    }
    let n = c.node()?;
    let (w, h) = measures(&c.s(), n);
    let k = Rc::new(RefCell::new(Context::new(n, w, h)));
    c.w.web.canvases.borrow_mut().insert(n, k.clone());
    let o = c.make("CanvasRenderingContext2D", Data::Canvas(k))?;
    c.set_field("2d", o)?;
    Ok(Some(o))
}

/// The bytes of the PNG. `None`: it has no pixels.
fn to_png(c: &mut Call) -> JsResult<Option<Vec<u8>>> {
    let n = c.node()?;
    let known = c.w.web.canvases.borrow().get(&n).cloned();
    let i = match known {
        Some(k) => {
            if k.borrow().foreign {
                return c.fail("SecurityError", "Tainted canvases may not be exported.");
            }
            k.borrow_mut().image()
        }
        None => {
            let (w, h) = measures(&c.s(), n);
            if u64::from(w) * u64::from(h) > MAX_PIXELS {
                blank(0, 0)
            } else {
                blank(w, h)
            }
        }
    };
    Ok(if i.pixels.is_empty() { None } else { png(&i) })
}

impl Call<'_> {
    fn context(&mut self) -> JsResult<Rc<RefCell<Context>>> {
        match &self.obj()?.data {
            Data::Canvas(k) => Ok(k.clone()),
            _ => Err(self.cx.type_error("Illegal invocation")),
        }
    }
    fn own_path2d(&mut self) -> JsResult<&mut Path> {
        match &mut self.obj()?.data {
            Data::Path(p) => Ok(p),
            // Only reached through its own class.
            _ => Err(lb_js::Error::Throw(Value::UNDEFINED)),
        }
    }
    fn path_arg(&mut self, i: usize) -> Option<Path> {
        match &self.cx.host::<super::core::Obj>(self.arg(i))?.data {
            Data::Path(p) => Some(p.clone()),
            _ => None,
        }
    }
    /// `fill(path, rule)` and the like: the path given, or that of the context; and what comes after it.
    fn path_or_own(&mut self) -> JsResult<(Path, usize)> {
        match self.path_arg(0) {
            Some(p) => Ok((p, 1)),
            None => Ok((self.context()?.borrow().own_path(), 0)),
        }
    }
    fn rule(&mut self, i: usize) -> JsResult<bool> {
        Ok(self.opt_str(i)?.as_deref() == Some("evenodd"))
    }
    fn pen<T>(&mut self, f: impl FnOnce(&mut Pen) -> T) -> JsResult<T> {
        let k = self.context()?;
        let mut k = k.borrow_mut();
        Ok(f(&mut k.pen))
    }
    /// A number that has to be finite and pass `good`; if not, nothing changes.
    fn set_number(
        &mut self,
        good: impl Fn(f64) -> bool,
        f: impl FnOnce(&mut Pen, f32),
    ) -> JsResult<()> {
        let v = self.num(0)?;
        if v.is_finite() && good(v) {
            self.pen(|p| f(p, v as f32))?;
        }
        Ok(())
    }
    fn set_word(
        &mut self,
        all: &[&'static str],
        f: impl FnOnce(&mut Pen, &'static str),
    ) -> JsResult<()> {
        let t = self.str(0)?;
        if let Some(w) = all.iter().find(|a| **a == t) {
            self.pen(|p| f(p, w))?;
        }
        Ok(())
    }
    fn ink(&mut self, which: fn(&mut Pen) -> &mut Ink) -> JsResult {
        let ink = self.pen(|p| which(p).clone())?;
        match ink.look {
            Look::Solid(c) => color_text(c).js(self.cx, &self.w),
            _ => Ok(ink.value),
        }
    }
    fn set_ink(&mut self, which: fn(&mut Pen) -> &mut Ink) -> JsResult<()> {
        let value = self.arg(0);
        let look = match self.cx.host::<super::core::Obj>(value).map(|o| &o.data) {
            Some(Data::Ink(l)) => Some(l.clone()),
            _ => None,
        };
        let new = match look {
            Some(look) => Some(Ink { look, value }),
            None => {
                let t = self.str(0)?;
                let c = words(&self.w, |w| w.color(&t));
                c.map(|c| Ink {
                    look: Look::Solid(c),
                    value: Value::UNDEFINED,
                })
            }
        };
        if let Some(i) = new {
            self.pen(|p| *which(p) = i)?;
        }
        Ok(())
    }
    fn turn(&mut self, t: Transform) -> JsResult<()> {
        self.pen(|p| p.at = p.at.over(&t))
    }
    fn gradient(&mut self, shape: Option<Shape>) -> JsResult<Object> {
        let Some(shape) = shape else {
            return Err(self.cx.type_error("The provided value is non-finite."));
        };
        let g = Gradient {
            shape,
            stops: vec![],
        };
        self.make(
            "CanvasGradient",
            Data::Ink(Look::Gradient(Rc::new(RefCell::new(g)))),
        )
    }
    /// Six numbers, or an object with `a` to `f`.
    fn matrix(&mut self) -> JsResult<Option<Transform>> {
        let v = self.arg(0);
        if v.as_object().is_none() && !v.is_undefined() {
            return Ok(numbers(self, 0)?.map(Transform));
        }
        let mut m = Transform::default();
        for (i, k) in ["a", "b", "c", "d", "e", "f"].iter().enumerate() {
            let x = option(self.cx, v, k)?;
            if !x.is_undefined() {
                m.0[i] = self.cx.to_number(x)? as f32;
            }
        }
        Ok(m.0.iter().all(|v| v.is_finite()).then_some(m))
    }
}

macro_rules! path_members {
    ($s:ident $c:ident) => {
        path_members!($s $c "closePath" 0, "moveTo" 2, "lineTo" 2, "quadraticCurveTo" 4, "bezierCurveTo" 6, "arcTo" 5,
            "rect" 4, "roundRect" 4, "arc" 5, "ellipse" 7);
    };
    ($s:ident $c:ident $($n:literal $l:literal),*) => {
        members!($s $c $(fun $n $l { $c.add_piece($n)?; })*);
    };
}

impl Call<'_> {
    fn add_piece(&mut self, what: &str) -> JsResult<()> {
        if matches!(self.obj()?.data, Data::Path(_)) {
            let now = last(self.own_path2d()?);
            let p = piece(self, what, now)?;
            let own = self.own_path2d()?;
            if own.segments.len() + p.segments.len() < MAX_SEGMENTS {
                own.segments.extend(p.segments);
            }
            return Ok(());
        }
        let k = self.context()?;
        let now = {
            let k = k.borrow();
            last(&k.path).and_then(|p| Some(k.pen.at.invert()?.apply(p)))
        };
        let p = piece(self, what, now)?;
        k.borrow_mut().grow(p);
        Ok(())
    }
}

pub fn classes(t: &mut Table) {
    class!(t, "HTMLCanvasElement", "HTMLElement", |c| {
        int "width" = "width" or 300, "height" = "height" or 150;
        fun "getContext" 1 { context_of(c)? }
        fun "toDataURL" 0 {
            to_png(c)?.map_or_else(|| "data:,".to_string(), |b| format!("data:image/png;base64,{}", super::window::base64(&b)))
        }
        fun "toBlob" 1 {
            let f = c.arg(0);
            if !c.cx.is_callable(f) { return Err(c.cx.type_error("parameter 1 is not of type 'Function'")); }
            let v = match to_png(c)? {
                Some(b) => c.make("Blob", Data::Net(Net::Blob { bytes: Arc::new(b), kind: "image/png".into() }))?.into(),
                None => Value::NULL,
            };
            c.cx.queue_call(f, &[v]);
        }
    });
    class!(t, "CanvasGradient", "", |c| {
        fun "addColorStop" 2 {
            let at = c.num(0)?;
            let text = c.str(1)?;
            if !(0.0..=1.0).contains(&at) { return c.fail("IndexSizeError", "The offset is not between 0 and 1."); }
            let Some(color) = words(&c.w, |w| w.color(&text)) else {
                return Err(dom_error(c.cx, &c.w.clone(), "SyntaxError", &format!("'{text}' could not be parsed as a color.")));
            };
            if let Data::Ink(Look::Gradient(g)) = &c.obj()?.data { g.borrow_mut().stops.push(Stop { at: at as f32, color }); }
        }
    });
    class!(t, "CanvasPattern", "", |c| {
        fun "setTransform" 0 {
            let m = c.matrix()?;
            if let (Some(m), Data::Ink(Look::Pattern { transform, .. })) = (m, &c.obj()?.data) { *transform.borrow_mut() = m; }
        }
    });
    class!(t, "TextMetrics", "", |c| {
        field "width", "actualBoundingBoxLeft", "actualBoundingBoxRight", "actualBoundingBoxAscent", "actualBoundingBoxDescent",
            "fontBoundingBoxAscent", "fontBoundingBoxDescent", "emHeightAscent", "emHeightDescent", "alphabeticBaseline",
            "hangingBaseline", "ideographicBaseline";
    });
    class!(t, "ImageData", "", |c| {
        new 2 {
            let v = c.arg(0);
            let given = c.cx.bytes(v).map(<[u8]>::to_vec);
            let i = usize::from(given.is_some());
            let (w, _) = side(c, i)?;
            let h = match &given {
                Some(b) if c.arg(i + 1).is_undefined() => (b.len() / 4 / w as usize) as i32,
                _ => side(c, i + 1)?.0,
            };
            let size = room(c, w, h)?;
            if given.as_ref().is_some_and(|b| b.len() != size) {
                return c.fail("InvalidStateError", "The input data length is not equal to (4 * width * height).");
            }
            let data = if given.is_some() { v } else { c.cx.new_typed_array(ElemType::U8C, vec![0; size]).into() };
            let o = c.build("ImageData", Data::Plain)?;
            put_field(c, o, "data", data);
            put_field(c, o, "width", w.into());
            put_field(c, o, "height", h.into());
            o
        }
        field "data", "width", "height";
        get "colorSpace" { "srgb" }
    });
    class!(t, "Path2D", "", |c| {
        new 0 {
            let p = match c.path_arg(0) {
                Some(p) => p,
                None => lb_layout::path_data(&c.opt_str(0)?.unwrap_or_default()),
            };
            c.build("Path2D", Data::Path(p))?
        }
        fun "addPath" 1 {
            let Some(p) = c.path_arg(0) else { return Err(c.cx.type_error("parameter 1 is not of type 'Path2D'")); };
            let v = c.arg(1);
            let mut m = Transform::default();
            for (i, k) in ["a", "b", "c", "d", "e", "f"].iter().enumerate() {
                let x = option(c.cx, v, k)?;
                if !x.is_undefined() { m.0[i] = c.cx.to_number(x)? as f32; }
            }
            let own = c.own_path2d()?;
            if own.segments.len() + p.segments.len() < MAX_SEGMENTS { own.segments.extend(p.transformed(&m).segments); }
        }
    } + path_members);
    class!(t, "CanvasRenderingContext2D", "", |c| {
        get "canvas" { c.context()?.borrow().node }
        fun "save" 0 { let k = c.context()?; let mut k = k.borrow_mut(); if k.saved.len() < MAX_SAVED { let p = k.pen.clone(); k.saved.push(p); } }
        fun "restore" 0 { let k = c.context()?; let mut k = k.borrow_mut(); if let Some(p) = k.saved.pop() { k.pen = p; } }
        fun "reset" 0 { let k = c.context()?; let mut k = k.borrow_mut(); let (n, w, h) = (k.node, k.pixmap.width, k.pixmap.height); *k = Context::new(n, w, h); }
        fun "scale" 2 { if let Some([x, y]) = numbers(c, 0)? { c.turn(Transform::scale(x, y))?; } }
        fun "translate" 2 { if let Some([x, y]) = numbers(c, 0)? { c.turn(Transform::translate(x, y))?; } }
        fun "rotate" 1 { if let Some([a]) = numbers(c, 0)? { let (s, k) = a.sin_cos(); c.turn(Transform([k, s, -s, k, 0.0, 0.0]))?; } }
        fun "transform" 6 { if let Some(m) = numbers(c, 0)? { c.turn(Transform(m))?; } }
        fun "setTransform" 0 { if let Some(m) = c.matrix()? { c.pen(|p| p.at = m)?; } }
        fun "resetTransform" 0 { c.pen(|p| p.at = Transform::default())?; }
        fun "getTransform" 0 {
            let m = c.pen(|p| p.at)?;
            let o = c.cx.new_object();
            for (k, v) in ["a", "b", "c", "d", "e", "f"].iter().zip(m.0) { c.cx.set_str(o, k, Value::number(f64::from(v)))?; }
            o
        }
        rw "fillStyle" { c.ink(|p| &mut p.fill)? } { c.set_ink(|p| &mut p.fill)?; }
        rw "strokeStyle" { c.ink(|p| &mut p.stroke)? } { c.set_ink(|p| &mut p.stroke)?; }
        rw "lineWidth" { c.pen(|p| p.line.width)? } { c.set_number(|v| v > 0.0, |p, v| p.line.width = v)?; }
        rw "miterLimit" { c.pen(|p| p.line.miter_limit)? } { c.set_number(|v| v > 0.0, |p, v| p.line.miter_limit = v)?; }
        rw "lineDashOffset" { c.pen(|p| p.line.dash_offset)? } { c.set_number(|_| true, |p, v| p.line.dash_offset = v)?; }
        rw "globalAlpha" { c.pen(|p| p.alpha)? } { c.set_number(|v| (0.0..=1.0).contains(&v), |p, v| p.alpha = v)?; }
        rw "shadowBlur" { c.pen(|p| p.blur)? } { c.set_number(|v| v >= 0.0, |p, v| p.blur = v.min(500.0))?; }
        rw "shadowOffsetX" { c.pen(|p| p.offset.x)? } { c.set_number(|_| true, |p, v| p.offset.x = v)?; }
        rw "shadowOffsetY" { c.pen(|p| p.offset.y)? } { c.set_number(|_| true, |p, v| p.offset.y = v)?; }
        rw "shadowColor" { c.pen(|p| color_text(p.shadow))? } {
            let t = c.str(0)?;
            if let Some(v) = words(&c.w, |w| w.color(&t)) { c.pen(|p| p.shadow = v)?; }
        }
        rw "lineCap" { c.pen(|p| match p.line.cap { Cap::Butt => "butt", Cap::Round => "round", Cap::Square => "square" })? } {
            c.set_word(&["butt", "round", "square"], |p, v| p.line.cap = match v { "round" => Cap::Round, "square" => Cap::Square, _ => Cap::Butt })?;
        }
        rw "lineJoin" { c.pen(|p| match p.line.join { Join::Miter => "miter", Join::Round => "round", Join::Bevel => "bevel" })? } {
            c.set_word(&["miter", "round", "bevel"], |p, v| p.line.join = match v { "round" => Join::Round, "bevel" => Join::Bevel, _ => Join::Miter })?;
        }
        rw "globalCompositeOperation" { c.pen(|p| p.op)? } { c.set_word(OPS, |p, v| p.op = v)?; }
        rw "textAlign" { c.pen(|p| p.align)? } { c.set_word(&["start", "end", "left", "right", "center"], |p, v| p.align = v)?; }
        rw "textBaseline" { c.pen(|p| p.baseline)? } { c.set_word(&["top", "hanging", "middle", "alphabetic", "ideographic", "bottom"], |p, v| p.baseline = v)?; }
        rw "direction" { c.pen(|p| p.direction)? } { c.set_word(&["ltr", "rtl", "inherit"], |p, v| p.direction = v)?; }
        rw "imageSmoothingEnabled" { c.pen(|p| p.smooth)? } { let v = c.yes(0); c.pen(|p| p.smooth = v)?; }
        rw "imageSmoothingQuality" { c.pen(|p| p.quality)? } { c.set_word(&["low", "medium", "high"], |p, v| p.quality = v)?; }
        rw "font" { c.pen(|p| p.font.clone())? } {
            let t = c.str(0)?;
            if let Some(q) = words(&c.w, |w| w.font(&t)) { c.pen(|p| { p.query = q; p.font = t; })?; }
        }
        fun "setLineDash" 1 {
            let v = c.arg(0);
            let n = option(c.cx, v, "length")?.as_number().unwrap_or(0.0).min(1000.0) as usize;
            let mut all = vec![];
            for i in 0..n { let x = option(c.cx, v, &i.to_string())?; all.push(c.cx.to_number(x)?); }
            if all.iter().any(|v| !v.is_finite() || *v < 0.0) { return Ok(()); }
            let mut all: Vec<f32> = all.into_iter().map(|v| v as f32).collect();
            if all.len() % 2 == 1 { all.extend(all.clone()); }
            c.pen(|p| p.line.dashes = all)?;
        }
        fun "getLineDash" 0 { c.pen(|p| p.line.dashes.clone())? }
        fun "createLinearGradient" 4 { let s = numbers(c, 0)?.map(|[x, y, a, b]| Shape::Linear(point(x, y), point(a, b))); c.gradient(s)? }
        fun "createRadialGradient" 6 {
            let s = numbers(c, 0)?.map(|[x, y, r, a, b, q]| (point(x, y), r, point(a, b), q));
            if s.is_some_and(|s| s.1 < 0.0 || s.3 < 0.0) { return c.fail("IndexSizeError", "The radius provided is negative."); }
            c.gradient(s.map(|s| Shape::Radial(s.0, s.1, s.2, s.3)))?
        }
        fun "createConicGradient" 3 { let s = numbers(c, 0)?.map(|[a, x, y]| Shape::Conic(point(x, y), a)); c.gradient(s)? }
        fun "createPattern" 2 {
            let how = c.null_str(1)?.unwrap_or_default();
            let (across, down) = match how.as_str() {
                "" | "repeat" => (true, true), "repeat-x" => (true, false), "repeat-y" => (false, true), "no-repeat" => (false, false),
                _ => return c.fail("SyntaxError", "The provided type is not one of 'repeat', 'no-repeat', 'repeat-x', or 'repeat-y'."),
            };
            match source(c, 0)? {
                Some((image, _, foreign)) => {
                    let look = Look::Pattern { image, across, down, foreign, transform: Rc::default() };
                    Some(c.make("CanvasPattern", Data::Ink(look))?)
                }
                None => None,
            }
        }
        fun "clearRect" 4 { if let Some([x, y, w, h]) = numbers(c, 0)? { c.context()?.borrow_mut().clear(Rect { x: x.min(x + w), y: y.min(y + h), width: w.abs(), height: h.abs() }); } }
        fun "fillRect" 4 {
            if let Some([x, y, w, h]) = numbers(c, 0)? && w != 0.0 && h != 0.0 {
                c.context()?.borrow_mut().shape(rectangle(Rect { x, y, width: w, height: h }), false, false);
            }
        }
        fun "strokeRect" 4 {
            if let Some([x, y, w, h]) = numbers(c, 0)? && (w != 0.0 || h != 0.0) {
                let k = c.context()?;
                let mut k = k.borrow_mut();
                let p = k.stroked(&rectangle(Rect { x, y, width: w, height: h }));
                k.shape(p, false, true);
            }
        }
        fun "beginPath" 0 { c.context()?.borrow_mut().path.segments.clear(); }
        fun "fill" 0 { let (p, i) = c.path_or_own()?; let e = c.rule(i)?; c.context()?.borrow_mut().shape(p, e, false); }
        fun "stroke" 0 { let (p, _) = c.path_or_own()?; let k = c.context()?; let mut k = k.borrow_mut(); let p = k.stroked(&p); k.shape(p, false, true); }
        fun "clip" 0 {
            let (p, i) = c.path_or_own()?;
            let e = c.rule(i)?;
            c.pen(|q| { let p = p.transformed(&q.at); if q.clips.len() < 100 { q.clips.push((Arc::new(p), e)); } })?;
        }
        fun "isPointInPath" 2 {
            let (p, i) = c.path_or_own()?;
            let (at, e) = (numbers(c, i)?, c.rule(i + 2)?);
            let k = c.context()?;
            let k = k.borrow();
            at.is_some_and(|[x, y]| k.covers(&p.transformed(&k.pen.at), e, point(x, y)))
        }
        fun "isPointInStroke" 2 {
            let (p, i) = c.path_or_own()?;
            let at = numbers(c, i)?;
            let k = c.context()?;
            let k = k.borrow();
            at.is_some_and(|[x, y]| k.covers(&k.stroked(&p).transformed(&k.pen.at), false, point(x, y)))
        }
        fun "fillText" 3 { draw_text(c, false)?; }
        fun "strokeText" 3 { draw_text(c, true)?; }
        fun "measureText" 1 { measure(c)? }
        fun "drawImage" 3 { draw_image(c)?; }
        fun "createImageData" 1 {
            let v = c.arg(0);
            let (w, h) = if v.as_object().is_some() {
                let (w, h) = (option(c.cx, v, "width")?, option(c.cx, v, "height")?);
                (w.as_number().unwrap_or(1.0) as i32, h.as_number().unwrap_or(1.0) as i32)
            } else { (side(c, 0)?.0, side(c, 1)?.0) };
            let size = room(c, w, h)?;
            image_data(c, w as usize, h as usize, vec![0; size])?
        }
        fun "getImageData" 4 { read(c)? }
        fun "putImageData" 3 { put_back(c)?; }
        fun "getContextAttributes" 0 { let o = c.cx.new_object(); c.cx.set_str(o, "alpha", Value::from(true))?; o }
        fun "isContextLost" 0 { false }
    } + path_members);
}
