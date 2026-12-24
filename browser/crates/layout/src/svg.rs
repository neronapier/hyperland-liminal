//! Drawings (SVG 2): shapes, text, gradients, patterns, clips, masks and markers. All is turned into paths in the
//! coordinates of its image, so that it is sharp at any size.
use crate::{
    Content, Picture, Resources, Size,
    background::{blend, col, filters},
    parts::Part,
};
use lb_css::{
    ComputedStyle, Engine, Environment, Length, Origin, Rgba, State, Styles, Stylesheet,
    style::{
        self, Display, DominantBaseline, FillRule, LengthOrAuto, LineCap, LineJoin, PaintStep,
        TextAnchor, VectorEffect, Visibility,
    },
};
use lb_dom::{Document, Namespace, NodeData, NodeId};
use lb_gfx::{
    Blend, Cap, Color, Corners, DisplayList, Filter, Glyph, Item, Join, Paint, Path, Point, Rect,
    Sampling, Segment, Stop, Stroke, Transform,
};
use lb_text::Fonts;
use std::{collections::HashMap, rc::Rc, sync::Arc};

/// A drawing cannot multiply itself with `<use>` beyond this.
const MOST_NODES: usize = 200_000;
const MOST_NESTED: u8 = 12;
/// `<foreignObject>` one inside another: each one is a whole layout inside of the other.
const MOST_FOREIGN: u8 = 3;

/// An SVG file as an image: for `<img>`, backgrounds and the like. It does not run scripts nor ask for anything
/// outside of it. `None` if its root is not `<svg>`.
pub fn svg_picture(document: &Document, fonts: &Fonts) -> Option<Picture> {
    let root = document
        .children(document.root())
        .find(|n| document.element(*n).is_some())?;
    if document.element(root)?.name != "svg" {
        return None;
    }
    let mut engine = Engine::new(Environment::default());
    let sheets = document
        .subtree(root)
        .filter(|n| document.element(*n).is_some_and(|e| e.name == "style"))
        .map(|n| Arc::new(Stylesheet::parse(&document.text(n), Origin::Author)))
        .collect();
    engine.set_sheets(sheets);
    engine.update(document, &State::default());
    let (w, h, ratio) = natural_size(document, root)?;
    let view = view_box(document, root);
    let size = match (w, h, ratio) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(r)) => (w, w / r),
        (None, Some(h), Some(r)) => (h * r, h),
        _ => view.map_or((300.0, 150.0), |v| (v.width, v.height)),
    };
    let size = Size {
        width: size.0,
        height: size.1,
    };
    let list = draw(
        &mut Drawer::new(document, engine.styles(), fonts, &(), 0),
        root,
        size,
    );
    Some(Picture {
        content: Content::Drawing(Arc::new(list), size),
        width: w,
        height: h,
        ratio,
        turn: 1,
    })
}

/// An `<svg>` of the page, for a box of this size.
pub(crate) fn inline_picture(
    e: &crate::flow::Flow,
    node: NodeId,
    size: Size,
) -> (Picture, Vec<Part>) {
    let mut w = Drawer::of(e);
    let list = draw(&mut w, node, size);
    let p = Picture {
        content: Content::Drawing(Arc::new(list), size),
        width: Some(size.width),
        height: Some(size.height),
        ratio: None,
        turn: 1,
    };
    (p, w.parts)
}

fn attribute<'a>(d: &'a Document, n: NodeId, name: &str) -> Option<&'a str> {
    d.element(n)?.attribute(name)
}

/// The numbers of a list, separated by whatever. It stops at the first thing that is not one.
fn numbers(s: &str) -> Vec<f32> {
    let mut r = Reader::new(s);
    let mut out = vec![];
    while let Some(v) = r.number() {
        out.push(v);
    }
    out
}

fn view_box(d: &Document, n: NodeId) -> Option<Rect> {
    let v = numbers(attribute(d, n, "viewBox")?);
    (v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).then(|| Rect::new(v[0], v[1], v[2], v[3]))
}

/// A `viewBox` without size: nothing is drawn.
fn disabled(v: &[f32]) -> bool {
    v.len() == 4 && v[2] >= 0.0 && v[3] >= 0.0 && (v[2] == 0.0 || v[3] == 0.0)
}

/// With units, as in an attribute. The percentages, of `base`; `None` if there is no base.
fn length(s: &str, em: f32, base: Option<f32>) -> Option<f32> {
    let mut r = Reader::new(s);
    let v = r.number()?;
    let unit = r.rest().trim();
    let k = match unit {
        "" | "px" => 1.0,
        "pt" => 4.0 / 3.0,
        "pc" => 16.0,
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        "in" => 96.0,
        "em" | "rem" => em,
        "ex" | "ch" => em / 2.0,
        "%" => base? / 100.0,
        _ => return None,
    };
    Some(v * k).filter(|v| v.is_finite())
}

/// Width, height and proportion, as far as the drawing says them.
pub(crate) fn natural_size(
    d: &Document,
    n: NodeId,
) -> Option<(Option<f32>, Option<f32>, Option<f32>)> {
    let of = |name| {
        length(attribute(d, n, name)?, 16.0, None)
            .filter(|v| *v > 0.0)
            .map(|v| v.min(1e6))
    };
    let (w, h) = (of("width"), of("height"));
    let ratio = match (w, h, view_box(d, n)) {
        (Some(w), Some(h), _) => Some(w / h),
        (_, _, Some(v)) => Some(v.width / v.height),
        _ => None,
    };
    Some((w, h, ratio))
}

/// The matrix that puts a `viewBox` in a rectangle.
fn fit(view: Rect, to: Rect, how: Option<&str>) -> (Transform, bool) {
    let (sx, sy) = (to.width / view.width, to.height / view.height);
    let how = how.unwrap_or("xMidYMid meet");
    let mut words = how.split_ascii_whitespace();
    let align = words.next().unwrap_or("xMidYMid");
    let slice = words.next() == Some("slice");
    if align == "none" {
        return (
            Transform([sx, 0.0, 0.0, sy, to.x - view.x * sx, to.y - view.y * sy]),
            false,
        );
    }
    let k = if slice { sx.max(sy) } else { sx.min(sy) };
    let part = |min: &str, max: &str| {
        if align.contains(min) {
            0.0
        } else if align.contains(max) {
            1.0
        } else {
            0.5
        }
    };
    let x = to.x + (to.width - view.width * k) * part("xMin", "xMax") - view.x * k;
    let y = to.y + (to.height - view.height * k) * part("YMin", "YMax") - view.y * k;
    (Transform([k, 0.0, 0.0, k, x, y]), slice)
}

struct Reader<'a> {
    s: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(s: &'a str) -> Self {
        Self { s, at: 0 }
    }
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.at).copied()
    }
    fn rest(&self) -> &'a str {
        self.s.get(self.at..).unwrap_or_default()
    }
    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r' | 12 | b',')) {
            self.at += 1;
        }
    }
    fn number(&mut self) -> Option<f32> {
        self.space();
        let b = self.s.as_bytes();
        let start = self.at;
        let mut i = start;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let digits = |i: &mut usize| {
            let from = *i;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                *i += 1;
            }
            *i - from
        };
        let mut n = digits(&mut i);
        if b.get(i) == Some(&b'.') {
            i += 1;
            n += digits(&mut i);
        }
        if n == 0 {
            return None;
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            let mut j = i + 1;
            if matches!(b.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            // `em` is not an exponent.
            if digits(&mut j) > 0 {
                i = j;
            }
        }
        self.at = i;
        self.s[start..i]
            .parse()
            .ok()
            .filter(|v: &f32| v.is_finite())
    }
    /// The flags of an arc can go without anything in between.
    fn flag(&mut self) -> Option<bool> {
        self.space();
        let v = match self.peek()? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.at += 1;
        Some(v)
    }
}

/// As in the `d` of a `<path>`. If there is an error, up to it.
pub fn path_data(d: &str) -> Path {
    path_with_joints(d).0
}

/// And which segments end in the middle of an arc, where there are no markers.
fn path_with_joints(d: &str) -> (Path, Vec<usize>) {
    let (mut p, mut joints) = (Path::default(), vec![]);
    let mut r = Reader::new(d);
    let _ = read_path(&mut r, &mut p, &mut joints);
    (p, joints)
}

fn read_path(r: &mut Reader, p: &mut Path, joints: &mut Vec<usize>) -> Option<()> {
    let (mut now, mut start) = (Point::default(), Point::default());
    let mut command = 0u8;
    // The last control point, to go on smoothly.
    let mut cubic: Option<Point> = None;
    let mut quad: Option<Point> = None;
    loop {
        r.space();
        match r.peek() {
            None => return Some(()),
            Some(c) if c.is_ascii_alphabetic() => {
                r.at += 1;
                if command == 0 && !matches!(c, b'M' | b'm') {
                    return None;
                }
                command = c;
            }
            Some(_) => match command {
                0 | b'z' | b'Z' => return None,
                b'M' => command = b'L',
                b'm' => command = b'l',
                _ => {}
            },
        }
        let relative = command.is_ascii_lowercase();
        let base = if relative { now } else { Point::default() };
        let point = |r: &mut Reader| -> Option<Point> {
            Some(Point {
                x: r.number()? + base.x,
                y: r.number()? + base.y,
            })
        };
        let mirror = |c: Option<Point>, now: Point| {
            c.map_or(now, |c| Point {
                x: 2.0 * now.x - c.x,
                y: 2.0 * now.y - c.y,
            })
        };
        let (mut new_cubic, mut new_quad) = (None, None);
        match command.to_ascii_uppercase() {
            b'M' => {
                now = point(r)?;
                start = now;
                p.move_to(now.x, now.y);
            }
            b'L' => {
                now = point(r)?;
                p.line_to(now.x, now.y);
            }
            b'H' => {
                now.x = r.number()? + base.x;
                p.line_to(now.x, now.y);
            }
            b'V' => {
                now.y = r.number()? + base.y;
                p.line_to(now.x, now.y);
            }
            b'C' => {
                let (a, b, to) = (point(r)?, point(r)?, point(r)?);
                p.cubic_to(a, b, to);
                (now, new_cubic) = (to, Some(b));
            }
            b'S' => {
                let (b, to) = (point(r)?, point(r)?);
                p.cubic_to(mirror(cubic, now), b, to);
                (now, new_cubic) = (to, Some(b));
            }
            b'Q' => {
                let (c, to) = (point(r)?, point(r)?);
                p.segments.push(Segment::Quad(c, to));
                (now, new_quad) = (to, Some(c));
            }
            b'T' => {
                let to = point(r)?;
                let c = mirror(quad, now);
                p.segments.push(Segment::Quad(c, to));
                (now, new_quad) = (to, Some(c));
            }
            b'A' => {
                let (rx, ry, turn) = (r.number()?, r.number()?, r.number()?);
                let (large, sweep) = (r.flag()?, r.flag()?);
                let to = point(r)?;
                let first = p.segments.len();
                arc(p, now, to, (rx, ry), turn, large, sweep);
                joints.extend(first..p.segments.len().saturating_sub(1));
                now = to;
            }
            b'Z' => {
                p.close();
                now = start;
            }
            _ => return None,
        }
        (cubic, quad) = (new_cubic, new_quad);
    }
}

/// SVG 2, appendix B.2.4.
fn arc(
    p: &mut Path,
    a: Point,
    b: Point,
    (rx, ry): (f32, f32),
    turn: f32,
    large: bool,
    sweep: bool,
) {
    if a == b {
        return;
    }
    let (mut rx, mut ry) = (f64::from(rx.abs()), f64::from(ry.abs()));
    if rx == 0.0 || ry == 0.0 {
        p.line_to(b.x, b.y);
        return;
    }
    let (sin, cos) = f64::from(turn).to_radians().sin_cos();
    let (ax, ay, bx, by) = (
        f64::from(a.x),
        f64::from(a.y),
        f64::from(b.x),
        f64::from(b.y),
    );
    let (dx, dy) = ((ax - bx) / 2.0, (ay - by) / 2.0);
    let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
    let big = (x / rx).powi(2) + (y / ry).powi(2);
    if big > 1.0 {
        rx *= big.sqrt();
        ry *= big.sqrt();
    }
    let d = (rx * y).powi(2) + (ry * x).powi(2);
    let k = (((rx * ry).powi(2) - d) / d).max(0.0).sqrt();
    let k = if large == sweep { -k } else { k };
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let (mx, my) = (
        cos * cx - sin * cy + (ax + bx) / 2.0,
        sin * cx + cos * cy + (ay + by) / 2.0,
    );
    let from = ((y - cy) / ry).atan2((x - cx) / rx);
    let to = ((-y - cy) / ry).atan2((-x - cx) / rx);
    let mut sweep_angle = to - from;
    let whole = std::f64::consts::TAU;
    if sweep && sweep_angle < 0.0 {
        sweep_angle += whole;
    } else if !sweep && sweep_angle > 0.0 {
        sweep_angle -= whole;
    }
    let n = (sweep_angle.abs() / std::f64::consts::FRAC_PI_2 - 1e-6)
        .ceil()
        .max(1.0);
    let step = sweep_angle / n;
    let t = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |angle: f64, along: f64| {
        let (s, c) = angle.sin_cos();
        let (x, y) = (rx * (c - along * s), ry * (s + along * c));
        Point {
            x: (cos * x - sin * y + mx) as f32,
            y: (sin * x + cos * y + my) as f32,
        }
    };
    for i in 0..n as usize {
        let (u, v) = (from + step * i as f64, from + step * (i + 1) as f64);
        let end = if i + 1 == n as usize { b } else { at(v, 0.0) };
        p.cubic_to(at(u, t), at(v, -t), end);
    }
}

/// As in the `transform` attribute, also that of gradients and patterns.
fn transform_list(s: &str) -> Transform {
    let mut out = Transform::default();
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let v = numbers(&rest[open + 1..open + close]);
        let g = |i: usize, or: f32| v.get(i).copied().unwrap_or(or);
        let t = match name {
            "matrix" if v.len() == 6 => Transform([v[0], v[1], v[2], v[3], v[4], v[5]]),
            "translate" => Transform::translate(g(0, 0.0), g(1, 0.0)),
            "scale" => Transform::scale(g(0, 1.0), g(1, g(0, 1.0))),
            "rotate" => {
                let (s, c) = g(0, 0.0).to_radians().sin_cos();
                let (x, y) = (g(1, 0.0), g(2, 0.0));
                Transform::translate(x, y)
                    .over(&Transform([c, s, -s, c, 0.0, 0.0]))
                    .over(&Transform::translate(-x, -y))
            }
            "skewX" => Transform([1.0, 0.0, g(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0]),
            "skewY" => Transform([1.0, g(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => break,
        };
        out = out.over(&t);
        rest = &rest[open + close + 1..];
    }
    out
}

/// What goes down from each element to those inside.
#[derive(Clone)]
struct Context {
    /// To the coordinates of the image.
    t: Transform,
    svg: Rc<style::Svg>,
    color: Rgba,
    /// The box that percentages refer to.
    view: (f32, f32),
    /// Inside of a `<use>`: what is inherited comes from it, and not from where the original is.
    used: bool,
    nested: u8,
    /// Fill and stroke of the `<use>` or of the shape with the marker, with the color of the text there.
    given: Option<Rc<(style::Svg, Rgba)>>,
}

enum Step {
    Node(NodeId, Context),
    /// As it is, although it is of those that are not drawn by themselves (`<symbol>`, the `<svg>` of a `<use>`).
    Viewport(NodeId, Context, (Option<f32>, Option<f32>)),
    Children(NodeId, Context),
    Pop(u8),
    /// The mask goes after what it cuts.
    Masks(NodeId, Context),
    Mask(NodeId, Context, Rect),
}

struct Drawer<'a> {
    d: &'a Document,
    styles: &'a Styles,
    fonts: &'a Fonts,
    resources: &'a dyn Resources,
    /// To the whole document, not only to this drawing.
    ids: HashMap<&'a str, NodeId>,
    /// How many `<foreignObject>` it is inside of.
    depth: u8,
    out: Vec<Item>,
    /// Those that are seen as they are, and not in a mask or repeated.
    parts: Vec<Part>,
    steps: Vec<Step>,
    left: usize,
}

fn draw(w: &mut Drawer, root: NodeId, size: Size) -> DisplayList {
    let (d, styles) = (w.d, w.styles);
    let style = styles.get(root).cloned().unwrap_or_default();
    let area = Rect::new(0.0, 0.0, size.width, size.height);
    let (t, view) = match view_box(d, root) {
        Some(v) => (
            fit(v, area, attribute(d, root, "preserveAspectRatio")).0,
            (v.width, v.height),
        ),
        None => (Transform::default(), (size.width, size.height)),
    };
    let context = Context {
        t,
        svg: Rc::new((*style.svg).clone()),
        color: style.text_color(),
        view,
        used: false,
        nested: 0,
        given: None,
    };
    if attribute(d, root, "viewBox").is_some_and(|v| disabled(&numbers(v))) {
        return DisplayList::default();
    }
    // As an image nobody else paints its box.
    if w.d.parent(root) == Some(w.d.root()) {
        let color = col(style.background_color());
        if color.a > 0.0 {
            w.out.push(Item::Fill {
                rect: area,
                corners: Corners::default(),
                paint: Paint::Solid(color),
            });
        }
    }
    w.steps.push(Step::Children(root, context));
    w.run();
    DisplayList {
        items: std::mem::take(&mut w.out),
    }
}

/// The `<clipPath>` with that name, for a box of the page.
pub(crate) fn clip_of_box(e: &crate::flow::Flow, name: &str, area: Rect) -> Option<(Path, bool)> {
    let w = Drawer::of(e);
    let k = *w.ids.get(name)?;
    let bounds = Rect::new(0.0, 0.0, area.width, area.height);
    w.clip(k, &|| bounds, &Context::of_box(area))
}

/// What the `<mask>` with that name leaves seen of a box of the page, as something to draw.
pub(crate) fn mask_of_box(e: &crate::flow::Flow, name: &str, area: Rect) -> Option<Vec<Item>> {
    let mut w = Drawer::of(e);
    let k = *w.ids.get(name)?;
    if w.name(k) != "mask" {
        return None;
    }
    let bounds = Rect::new(0.0, 0.0, area.width, area.height);
    w.mask(k, &Context::of_box(area), bounds);
    w.run();
    Some(w.out)
}

impl Context {
    fn of_box(area: Rect) -> Self {
        Self {
            t: Transform::translate(area.x, area.y),
            svg: Rc::default(),
            color: Rgba::BLACK,
            view: (area.width, area.height),
            used: false,
            nested: 1,
            given: None,
        }
    }
}

impl<'a> Drawer<'a> {
    fn new(
        d: &'a Document,
        styles: &'a Styles,
        fonts: &'a Fonts,
        resources: &'a dyn Resources,
        depth: u8,
    ) -> Self {
        let mut ids = HashMap::new();
        for n in d.subtree(d.root()) {
            if let Some(id) = attribute(d, n, "id") {
                ids.entry(id).or_insert(n);
            }
        }
        Self {
            d,
            styles,
            fonts,
            resources,
            ids,
            depth,
            out: vec![],
            parts: vec![],
            steps: vec![],
            left: MOST_NODES,
        }
    }

    fn of(e: &crate::flow::Flow<'a>) -> Self {
        Self::new(e.document, e.styles, e.fonts, e.resources, e.depth)
    }

    fn run(&mut self) {
        while let Some(s) = self.steps.pop() {
            if self.left == 0 {
                // Whatever was open is closed by whoever draws it.
                break;
            }
            self.left -= 1;
            match s {
                Step::Node(n, c) => self.node(n, c),
                Step::Viewport(n, c, size) => self.viewport(n, c, size),
                Step::Children(n, c) => {
                    let mut at = self.d.last_child(n);
                    while let Some(k) = at {
                        if self.d.element(k).is_some() {
                            self.steps.push(Step::Node(k, c.clone()));
                        }
                        at = self.d.previous_sibling(k);
                    }
                }
                Step::Pop(n) => self.out.extend((0..n).map(|_| Item::Pop)),
                Step::Masks(n, c) => self.masks(n, &c),
                Step::Mask(n, c, bounds) => self.mask(n, &c, bounds),
            }
        }
    }

    fn name(&self, n: NodeId) -> &'a str {
        self.d
            .element(n)
            .filter(|e| e.namespace == Namespace::Svg)
            .map_or("", |e| e.name.as_str())
    }

    fn number(&self, n: NodeId, name: &str, base: f32) -> Option<f32> {
        let em = self.styles.get(n).map_or(16.0, |s| s.font.size);
        length(attribute(self.d, n, name)?, em, Some(base))
    }

    fn link(&self, n: NodeId) -> Option<NodeId> {
        let e = self.d.element(n)?;
        let h = e
            .attribute("href")
            .or_else(|| e.attribute("xlink:href"))?
            .trim();
        self.ids.get(h.strip_prefix('#')?).copied()
    }

    fn at_url(&self, u: &lb_css::Url) -> Option<NodeId> {
        self.ids.get(u.text.rsplit_once('#')?.1).copied()
    }

    /// Its style, with what it inherits from the context when the original is somewhere else.
    fn enter(&self, n: NodeId, c: &Context) -> Option<(Arc<ComputedStyle>, Context)> {
        let s = self.styles.get(n)?.clone();
        let mut c = c.clone();
        if c.used {
            let up = self.d.parent(n).and_then(|p| self.styles.get(p));
            let initial = ComputedStyle::initial();
            let up = up.map_or(initial, |s| s);
            let mut v = (*s.svg).clone();
            macro_rules! inherit {
                ($($f:ident),*) => { $(if v.$f == up.svg.$f { v.$f = c.svg.$f.clone(); })* };
            }
            inherit!(
                fill,
                fill_opacity,
                fill_rule,
                clip_rule,
                stroke,
                stroke_opacity,
                stroke_width,
                line_cap,
                line_join,
                miter_limit,
                dash_array,
                dash_offset,
                text_anchor,
                paint_order,
                marker_start,
                marker_mid,
                marker_end
            );
            c.svg = Rc::new(v);
            let own = s.text_color();
            if own != up.text_color() {
                c.color = own;
            }
        } else {
            c.svg = Rc::new((*s.svg).clone());
            c.color = s.text_color();
        }
        Some((s, c))
    }

    fn own_transform(&self, n: NodeId, s: &ComputedStyle, c: &Context) -> Transform {
        let list = attribute(self.d, n, "transform").filter(|_| !s.is_transformed());
        let o = &s.effects.transform_origin;
        let plain = o.0.is_zero() && o.1.is_zero();
        if s.is_transformed() || (list.is_some() && !plain) {
            // Its origin is that of the drawing unless it says something else.
            let area = Rect::new(0.0, 0.0, c.view.0, c.view.1);
            let area = if s.effects.transform_box == style::TransformBox::ViewBox {
                area
            } else {
                self.shape(n, s, c).map_or(area, |p| p.bounds())
            };
            let Some(list) = list else {
                return crate::place::matrix(s, area);
            };
            let x = area.x + o.0.resolve(area.width);
            let y = area.y + o.1.resolve(area.height);
            return Transform::translate(x, y)
                .over(&transform_list(list))
                .over(&Transform::translate(-x, -y));
        }
        list.map_or(Transform::default(), transform_list)
    }

    fn node(&mut self, n: NodeId, c: Context) {
        let name = self.name(n);
        if matches!(
            name,
            "" | "defs"
                | "symbol"
                | "clipPath"
                | "mask"
                | "marker"
                | "pattern"
                | "linearGradient"
                | "radialGradient"
                | "filter"
                | "title"
                | "desc"
                | "metadata"
                | "style"
                | "script"
        ) {
            return;
        }
        let Some((s, mut c)) = self.enter(n, &c) else {
            return;
        };
        if s.layout.display == Display::None {
            return;
        }
        c.t = c.t.over(&self.own_transform(n, &s, &c));
        self.group(n, &s, &c);
        match name {
            "svg" => self.steps.push(Step::Viewport(n, c, (None, None))),
            "g" | "a" => self.steps.push(Step::Children(n, c)),
            "switch" => {
                let first = self.d.children(n).find(|k| {
                    self.d.element(*k).is_some_and(|e| {
                        e.attribute("requiredExtensions").is_none_or(str::is_empty)
                            && e.attribute("systemLanguage")
                                .is_none_or(|l| l.starts_with("es"))
                    })
                });
                if let Some(k) = first {
                    self.steps.push(Step::Node(k, c));
                }
            }
            "use" => {
                let Some(k) = self.link(n).filter(|_| c.nested < MOST_NESTED) else {
                    return;
                };
                let (x, y) = (s.shape.x.resolve(c.view.0), s.shape.y.resolve(c.view.1));
                c.t = c.t.over(&Transform::translate(x, y));
                c.used = true;
                c.nested += 1;
                c.given = Some(Rc::new(((*c.svg).clone(), c.color)));
                if matches!(self.name(k), "symbol" | "svg") {
                    let of = |name, base| self.number(n, name, base);
                    let size = (of("width", c.view.0), of("height", c.view.1));
                    self.steps.push(Step::Viewport(k, c, size));
                } else {
                    self.steps.push(Step::Node(k, c));
                }
            }
            "image" => self.image(n, &s, &c),
            "foreignObject" => self.foreign(n, &s, &c),
            "text" => self.text(n, &s, &c),
            _ => {
                if s.text.visibility == Visibility::Visible
                    && let Some(p) = self.shape(n, &s, &c)
                {
                    self.paint(&p, &s, &c, Some(n));
                }
            }
        }
    }

    /// A `<svg>` or `<symbol>` with coordinates of its own.
    fn viewport(&mut self, n: NodeId, c: Context, size: (Option<f32>, Option<f32>)) {
        let Some((s, mut c)) = self.enter(n, &c) else {
            return;
        };
        let symbol = self.name(n) == "symbol";
        let (x, y) = if symbol {
            (0.0, 0.0)
        } else {
            (s.shape.x.resolve(c.view.0), s.shape.y.resolve(c.view.1))
        };
        let of = |given: Option<f32>, name, base| {
            given.or_else(|| self.number(n, name, base)).unwrap_or(base)
        };
        let w = of(size.0, "width", c.view.0);
        let h = of(size.1, "height", c.view.1);
        let nothing = attribute(self.d, n, "viewBox").is_some_and(|v| disabled(&numbers(v)));
        if w <= 0.0 || h <= 0.0 || nothing {
            return;
        }
        let area = Rect::new(x, y, w, h);
        let path = Path::rounded(area, Corners::default()).transformed(&c.t);
        let (t, view) = match view_box(self.d, n) {
            Some(v) => (
                fit(v, area, attribute(self.d, n, "preserveAspectRatio")).0,
                (v.width, v.height),
            ),
            None => (Transform::translate(x, y), (w, h)),
        };
        c.t = c.t.over(&t);
        c.view = view;
        if s.layout.overflow_x != style::Overflow::Visible {
            self.out.push(Item::PushClipPath {
                path: Arc::new(path),
                even_odd: false,
            });
            self.steps.push(Step::Pop(1));
        }
        self.steps.push(Step::Children(n, c));
    }

    /// Opens what the element needs to be painted as a whole, and leaves its end in the queue.
    fn group(&mut self, n: NodeId, s: &ComputedStyle, c: &Context) {
        let e = &s.effects;
        let mask = e.mask.images.iter().find_map(|i| match i {
            style::Image::Url(u) => self.at_url(u),
            _ => None,
        });
        let mask = mask.filter(|m| self.name(*m) == "mask" && c.nested < MOST_NESTED);
        // Anything other than one `<mask>` goes as in any other box.
        let several = c.nested < MOST_NESTED
            && (e.mask.images.len() > 1 && mask.is_some()
                || e.mask.images.iter().any(|i| match i {
                    style::Image::None => false,
                    style::Image::Url(u) => {
                        self.at_url(u).is_none() && self.resources.picture_at(u).is_some()
                    }
                    _ => true,
                }));
        let mask = mask.filter(|_| !several);
        let mut list = filters(&e.filter, s);
        for f in &e.filter {
            if let style::Filter::Url(u) = f
                && let Some(f) = self.at_url(u)
            {
                list.extend(self.filter(f));
            }
        }
        let mut pops = 0;
        let mut apart = false;
        if let style::ClipPath::Url(u) = &e.clip_path
            && let Some(k) = self.at_url(u)
            && let Some((path, even_odd)) = self.clip(k, &|| self.bounds(n, c), c)
        {
            self.out.push(Item::PushClipPath {
                path: Arc::new(path),
                even_odd,
            });
            pops += 1;
        } else if let Some((path, even_odd)) = self.basic_clip(n, s, c) {
            self.out.push(Item::PushClipPath {
                path: Arc::new(path),
                even_odd,
            });
            pops += 1;
        }
        if e.opacity < 1.0
            || !list.is_empty()
            || e.blend != style::BlendMode::Normal
            || e.isolation == style::Isolation::Isolate
            || mask.is_some()
            || several
        {
            let scale = zoom(&c.t);
            for f in &mut list {
                match f {
                    Filter::Blur(b) => *b *= scale,
                    Filter::DropShadow { offset, blur, .. } => {
                        offset.x *= scale;
                        offset.y *= scale;
                        *blur *= scale;
                    }
                    Filter::Matrix(_) => {}
                }
            }
            let masked = mask.is_some() || several;
            // The mask comes after the filters.
            let own = if masked {
                std::mem::take(&mut list)
            } else {
                vec![]
            };
            if masked {
                // With something to do, or it would not be drawn apart.
                list.push(Filter::Matrix(SAME));
            }
            self.out.push(Item::PushLayer {
                opacity: e.opacity.clamp(0.0, 1.0),
                transform: Transform::default(),
                blend: blend(e.blend),
                filters: list,
            });
            pops += 1;
            if !own.is_empty() {
                self.out.push(Item::PushLayer {
                    opacity: 1.0,
                    transform: Transform::default(),
                    blend: Blend::Normal,
                    filters: own,
                });
                apart = true;
            }
        }
        if pops > 0 {
            self.steps.push(Step::Pop(pops));
        }
        if several {
            self.steps.push(Step::Masks(n, c.clone()));
        }
        if let Some(m) = mask {
            let bounds = self.bounds(n, c);
            let mut c = c.clone();
            c.nested += 1;
            self.steps.push(Step::Mask(m, c, bounds));
        }
        if apart {
            self.steps.push(Step::Pop(1));
        }
    }

    fn basic_clip(&self, n: NodeId, s: &ComputedStyle, c: &Context) -> Option<(Path, bool)> {
        if matches!(
            s.effects.clip_path,
            style::ClipPath::None | style::ClipPath::Url(_)
        ) {
            return None;
        }
        let e = crate::background::Edged {
            rect: self.bounds(n, c),
            corners: Corners::default(),
            border: [0.0; 4],
            padding: [0.0; 4],
            whole: None,
            view: Some(Rect::new(0.0, 0.0, c.view.0, c.view.1)),
        };
        let (p, rule) = crate::background::clip_shape(s, &e)?;
        Some((p.transformed(&c.t), rule))
    }

    /// The simple effects: a blur or a shadow. The rest are not applied.
    fn filter(&self, f: NodeId) -> Vec<Filter> {
        let of = |k: NodeId, name: &str| attribute(self.d, k, name).map_or(vec![], numbers);
        let mut out = vec![];
        for k in self.d.children(f) {
            match self.name(k) {
                "feGaussianBlur" => {
                    let v = of(k, "stdDeviation");
                    out.push(Filter::Blur(v.first().copied().unwrap_or(0.0)));
                }
                "feDropShadow" => {
                    let one = |name, or| of(k, name).first().copied().unwrap_or(or);
                    let color = self.styles.get(k).map_or(Color::BLACK, |s| {
                        let mut c = col(s.color(&s.shape.flood_color));
                        c.a *= s.shape.flood_opacity;
                        c
                    });
                    out.push(Filter::DropShadow {
                        offset: Point {
                            x: one("dx", 2.0),
                            y: one("dy", 2.0),
                        },
                        blur: one("stdDeviation", 2.0),
                        color,
                    });
                }
                "feColorMatrix" => {
                    let v = of(k, "values");
                    if let Ok(m) = <[f32; 20]>::try_from(v)
                        && attribute(self.d, k, "type").is_none_or(|t| t == "matrix")
                    {
                        out.push(Filter::Matrix(m));
                    }
                }
                _ => {}
            }
        }
        // With several joined by name it would not be right: better nothing than something made up.
        if self
            .d
            .children(f)
            .any(|k| matches!(self.name(k), "feMerge" | "feComposite" | "feBlend"))
        {
            return vec![];
        }
        out
    }

    /// Images and gradients, that are placed in a box of its own and not with a `<mask>`.
    fn masks(&mut self, n: NodeId, c: &Context) {
        let Some(s) = self.styles.get(n) else { return };
        let fill = self.bounds(n, c);
        let half = match &s.svg.stroke {
            style::Paint::None => 0.0,
            _ => s.svg.stroke_width.resolve(c.view.0) / 2.0,
        };
        let e = crate::background::Edged {
            rect: fill.grown([half; 4]),
            corners: Corners::default(),
            border: [half; 4],
            padding: [0.0; 4],
            whole: None,
            view: Some(Rect::new(0.0, 0.0, c.view.0, c.view.1)),
        };
        let mut given = vec![];
        for i in s
            .effects
            .mask
            .images
            .iter()
            .take(crate::background::MOST_MASKS)
        {
            given.push(match i {
                style::Image::Url(u) => {
                    (self.at_url(u))
                        .filter(|m| self.name(*m) == "mask")
                        .map(|m| {
                            let mut c = c.clone();
                            c.nested += 1;
                            // It is put back in its place by who asks for it.
                            c.t = Transform::translate(-e.rect.x, -e.rect.y);
                            let (out, steps) = (
                                std::mem::take(&mut self.out),
                                std::mem::take(&mut self.steps),
                            );
                            self.mask(m, &c, fill);
                            self.run();
                            self.steps = steps;
                            std::mem::replace(&mut self.out, out)
                        })
                }
                _ => None,
            });
        }
        let own = |k: usize| given.get(k).cloned().flatten();
        let find = |i: &style::Image| match i {
            style::Image::Url(u) => self.resources.picture_at(u),
            _ => None,
        };
        // All that could be seen, in these coordinates.
        let all = e.area(style::BackgroundBox::ViewBox).0;
        let far = all.width.max(all.height).max(1000.0);
        let mut out = vec![];
        crate::background::masks(&mut out, s, &e, all.grown([far; 4]), &own, &find);
        if let Some(Item::PushLayer { transform, .. }) = out.first_mut() {
            *transform = c.t;
        }
        self.out.append(&mut out);
    }

    fn mask(&mut self, m: NodeId, c: &Context, bounds: Rect) {
        let Some((s, mut inner)) = self.enter(m, c) else {
            return;
        };
        let of = |name, or: f32| {
            attribute(self.d, m, name)
                .and_then(|v| length(v, 16.0, Some(1.0)))
                .unwrap_or(or)
        };
        let user = attribute(self.d, m, "maskUnits") == Some("userSpaceOnUse");
        let area = if user {
            let of = |name, base: f32, or: f32| self.number(m, name, base).unwrap_or(or * base);
            Rect::new(
                of("x", c.view.0, -0.1),
                of("y", c.view.1, -0.1),
                of("width", c.view.0, 1.2),
                of("height", c.view.1, 1.2),
            )
        } else {
            Rect::new(
                bounds.x + of("x", -0.1) * bounds.width,
                bounds.y + of("y", -0.1) * bounds.height,
                of("width", 1.2) * bounds.width,
                of("height", 1.2) * bounds.height,
            )
        };
        let alpha = s.effects.mask_type == style::MaskType::Alpha;
        let filters = if alpha {
            vec![]
        } else {
            vec![Filter::Matrix(LIGHT)]
        };
        self.out.push(Item::PushLayer {
            opacity: 1.0,
            transform: Transform::default(),
            blend: Blend::Mask,
            filters,
        });
        self.out.push(Item::PushClipPath {
            path: Arc::new(Path::rounded(area, Corners::default()).transformed(&c.t)),
            even_odd: false,
        });
        self.steps.push(Step::Pop(2));
        if attribute(self.d, m, "maskContentUnits") == Some("objectBoundingBox") {
            inner.t = inner.t.over(&unit(bounds));
            inner.view = (1.0, 1.0);
        }
        self.steps.push(Step::Children(m, inner));
    }

    /// The union of the shapes of a `<clipPath>`, in the coordinates of the image.
    fn clip(&self, k: NodeId, bounds: &dyn Fn() -> Rect, c: &Context) -> Option<(Path, bool)> {
        if self.name(k) != "clipPath" {
            return None;
        }
        let mut t = c.t;
        let mut view = c.view;
        if attribute(self.d, k, "clipPathUnits") == Some("objectBoundingBox") {
            t = t.over(&unit(bounds()));
            view = (1.0, 1.0);
        }
        if let Some(own) = attribute(self.d, k, "transform") {
            t = t.over(&transform_list(own));
        }
        let mut all = Path::default();
        let mut even_odd = false;
        for shape in self.d.children(k) {
            let mut c = c.clone();
            c.view = view;
            let mut target = shape;
            let mut t = t;
            if self.name(shape) == "use" {
                let s = self.styles.get(shape)?;
                t = t.over(&self.own_transform(shape, s, &c));
                t = t.over(&Transform::translate(
                    s.shape.x.resolve(view.0),
                    s.shape.y.resolve(view.1),
                ));
                let Some(k) = self.link(shape) else { continue };
                target = k;
            }
            let Some(s) = self.styles.get(target) else {
                continue;
            };
            if s.layout.display == Display::None || s.text.visibility != Visibility::Visible {
                continue;
            }
            let Some(p) = self.shape(target, s, &c) else {
                continue;
            };
            even_odd |= s.svg.clip_rule == FillRule::EvenOdd;
            let t = t.over(&self.own_transform(target, s, &c));
            all.segments.extend(p.transformed(&t).segments);
        }
        Some((all, even_odd))
    }

    /// The box around what an element draws, without its strokes and in its own coordinates.
    fn bounds(&self, n: NodeId, c: &Context) -> Rect {
        let mut out: Option<Rect> = None;
        let mut stack = vec![(n, Transform::default(), true)];
        let mut left = 20_000;
        while let Some((n, t, first)) = stack.pop() {
            left -= 1;
            if left == 0 {
                break;
            }
            let Some(s) = self.styles.get(n) else {
                continue;
            };
            let mut t = t;
            if !first {
                t = t.over(&self.own_transform(n, s, c));
            }
            match self.name(n) {
                "g" | "a" | "svg" | "symbol" | "switch" => {
                    stack.extend(self.d.children(n).map(|k| (k, t, false)));
                }
                "use" => {
                    let t = t.over(&Transform::translate(
                        s.shape.x.resolve(c.view.0),
                        s.shape.y.resolve(c.view.1),
                    ));
                    stack.extend(self.link(n).map(|k| (k, t, false)));
                }
                "text" => {
                    let w = self.fonts.select(&crate::font::query(&s.font));
                    let (width, m) = (w.width(self.d.text(n).trim()), *w.metrics());
                    let r = Rect::new(
                        self.number(n, "x", c.view.0).unwrap_or(0.0),
                        self.number(n, "y", c.view.1).unwrap_or(0.0) - m.ascent,
                        width,
                        m.ascent + m.descent,
                    );
                    let r = t.apply_rect(r);
                    out = Some(out.map_or(r, |o| o.union(&r)));
                }
                "foreignObject" => {
                    let r = t.apply_rect(self.foreign_area(n, s, c));
                    out = Some(out.map_or(r, |o| o.union(&r)));
                }
                _ => {
                    if let Some(p) = self.shape(n, s, c) {
                        let r = p.transformed(&t).bounds();
                        out = Some(out.map_or(r, |o| o.union(&r)));
                    }
                }
            }
        }
        out.unwrap_or_default()
    }

    fn shape(&self, n: NodeId, s: &ComputedStyle, c: &Context) -> Option<Path> {
        let g = &*s.shape;
        let (w, h) = c.view;
        let diagonal = w.hypot(h) / std::f32::consts::SQRT_2;
        let mut p = Path::default();
        match self.name(n) {
            "path" => {
                // A path of the style goes before that of the attribute.
                let d = g.d.as_deref().or_else(|| attribute(self.d, n, "d"))?;
                p = path_data(d);
            }
            "rect" | "image" => {
                let of = |v: &style::Size, name, base: f32| match v {
                    style::Size::Length(l) => Some(l.resolve(base)),
                    _ => self.number(n, name, base),
                };
                let r = Rect::new(
                    g.x.resolve(w),
                    g.y.resolve(h),
                    of(&s.layout.width, "width", w)?,
                    of(&s.layout.height, "height", h)?,
                );
                if r.width <= 0.0 || r.height <= 0.0 {
                    return None;
                }
                let (rx, ry) = (g.rx.resolve(w), g.ry.resolve(h));
                let (rx, ry) = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                let radius = (
                    rx.min(r.width / 2.0).max(0.0),
                    ry.min(r.height / 2.0).max(0.0),
                );
                p = Path::rounded(r, Corners([radius; 4]));
            }
            "circle" => {
                let r = g.r.resolve(diagonal);
                if r <= 0.0 {
                    return None;
                }
                let at = Point {
                    x: g.cx.resolve(w),
                    y: g.cy.resolve(h),
                };
                p = Path::ellipse(at, r, r);
            }
            "ellipse" => {
                let one = |v: &LengthOrAuto, base| v.resolve(base);
                let (rx, ry) = (one(&g.rx, w), one(&g.ry, h));
                let (rx, ry) = (rx.or(ry)?, ry.or(rx)?);
                if rx <= 0.0 || ry <= 0.0 {
                    return None;
                }
                let at = Point {
                    x: g.cx.resolve(w),
                    y: g.cy.resolve(h),
                };
                p = Path::ellipse(at, rx, ry);
            }
            "line" => {
                let of = |name, base| self.number(n, name, base).unwrap_or(0.0);
                p.move_to(of("x1", w), of("y1", h));
                p.line_to(of("x2", w), of("y2", h));
            }
            name @ ("polyline" | "polygon") => {
                let v = numbers(attribute(self.d, n, "points")?);
                for (i, [x, y]) in v.as_chunks::<2>().0.iter().enumerate() {
                    if i == 0 {
                        p.move_to(*x, *y);
                    } else {
                        p.line_to(*x, *y);
                    }
                }
                if name == "polygon" {
                    p.close();
                }
            }
            _ => return None,
        }
        (!p.segments.is_empty()).then_some(p)
    }

    /// Fill, stroke and markers of a shape in its own coordinates.
    fn paint(&mut self, p: &Path, s: &ComputedStyle, c: &Context, n: Option<NodeId>) {
        let v = c.svg.clone();
        let bounds = p.bounds();
        for step in v.paint_order {
            match step {
                PaintStep::Fill => {
                    self.fill(
                        p,
                        &v.fill,
                        v.fill_opacity,
                        v.fill_rule == FillRule::EvenOdd,
                        bounds,
                        c,
                        s,
                    );
                }
                PaintStep::Stroke => {
                    let whole = n.and_then(|n| self.number(n, "pathLength", 1.0));
                    if let Some(line) = stroked(p, &v, s, c, whole) {
                        self.fill(&line, &v.stroke, v.stroke_opacity, false, bounds, c, s);
                    }
                }
                PaintStep::Markers => {
                    let has = v.marker_start.is_some()
                        || v.marker_mid.is_some()
                        || v.marker_end.is_some();
                    let takes = n.is_some_and(|n| {
                        matches!(self.name(n), "path" | "line" | "polyline" | "polygon")
                    });
                    if has && takes && c.nested < MOST_NESTED {
                        let d = n.filter(|n| self.name(*n) == "path").and_then(|n| {
                            s.shape.d.as_deref().or_else(|| attribute(self.d, n, "d"))
                        });
                        let joints = d.map_or(vec![], |d| path_with_joints(d).1);
                        self.markers(p, &joints, &v, c);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        p: &Path,
        paint: &style::Paint,
        opacity: f32,
        even_odd: bool,
        bounds: Rect,
        c: &Context,
        s: &ComputedStyle,
    ) {
        let color = |k: &lb_css::Color| {
            let mut k = col(k.resolve(c.color));
            k.a *= opacity;
            Paint::Solid(k)
        };
        let given = c.given.clone();
        let (paint, color): (_, &dyn Fn(&lb_css::Color) -> Paint) = match (paint, &given) {
            (style::Paint::ContextFill, Some(g)) => (&g.0.fill, &|k| {
                let mut k = col(k.resolve(g.1));
                k.a *= opacity * g.0.fill_opacity;
                Paint::Solid(k)
            }),
            (style::Paint::ContextStroke, Some(g)) => (&g.0.stroke, &|k| {
                let mut k = col(k.resolve(g.1));
                k.a *= opacity * g.0.stroke_opacity;
                Paint::Solid(k)
            }),
            (p, _) => (p, &color),
        };
        let solid = match paint {
            style::Paint::None => return,
            style::Paint::Color(k) => color(k),
            style::Paint::ContextFill | style::Paint::ContextStroke => return,
            style::Paint::Url(u, or) => {
                if let Some(k) = self.at_url(u) {
                    match self.name(k) {
                        "linearGradient" | "radialGradient" => {
                            if let Some((paint, t)) = self.gradient(k, bounds, c, opacity) {
                                self.painted(p, paint, &t, even_odd, c);
                            }
                            return;
                        }
                        "pattern" => {
                            self.pattern(k, p, bounds, even_odd, opacity, c);
                            return;
                        }
                        _ => {}
                    }
                }
                match or {
                    Some(k) => color(k),
                    None => return,
                }
            }
        };
        let _ = s;
        if matches!(solid, Paint::Solid(k) if k.a <= 0.0) {
            return;
        }
        self.out.push(Item::Path {
            path: Arc::new(p.transformed(&c.t)),
            paint: solid,
            even_odd,
        });
    }

    /// With a paint in other coordinates: the shape is taken to them, and all of it brought back together.
    fn painted(&mut self, p: &Path, paint: Paint, t: &Transform, even_odd: bool, c: &Context) {
        if let Paint::Solid(_) = paint {
            self.out.push(Item::Path {
                path: Arc::new(p.transformed(&c.t)),
                paint,
                even_odd,
            });
            return;
        }
        let Some(back) = t.invert() else { return };
        self.out.push(Item::PushLayer {
            opacity: 1.0,
            transform: c.t.over(t),
            blend: Blend::Normal,
            filters: vec![],
        });
        self.out.push(Item::Path {
            path: Arc::new(p.transformed(&back)),
            paint,
            even_odd,
        });
        self.out.push(Item::Pop);
    }

    /// The attribute of a gradient or pattern, or that of the one it takes as a template.
    fn inherited(&self, n: NodeId, name: &str) -> Option<&'a str> {
        let mut at = n;
        for _ in 0..16 {
            if let Some(v) = attribute(self.d, at, name) {
                return Some(v);
            }
            at = self.link(at)?;
        }
        None
    }

    fn stops(&self, n: NodeId, c: &Context, opacity: f32) -> Vec<Stop> {
        let mut at = n;
        for _ in 0..16 {
            let mut out: Vec<Stop> = vec![];
            for k in self.d.children(at).filter(|k| self.name(*k) == "stop") {
                let Some(s) = self.styles.get(k) else {
                    continue;
                };
                let offset = attribute(self.d, k, "offset")
                    .and_then(|v| length(v, 16.0, Some(1.0)))
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let offset = out.last().map_or(offset, |l| offset.max(l.at));
                let mut color =
                    col(s
                        .shape
                        .stop_color
                        .resolve(if s.shape.stop_color.is_current() {
                            s.text_color()
                        } else {
                            c.color
                        }));
                color.a *= s.shape.stop_opacity.clamp(0.0, 1.0) * opacity;
                out.push(Stop { at: offset, color });
            }
            if !out.is_empty() {
                return out;
            }
            let Some(next) = self.link(at) else { break };
            at = next;
        }
        vec![]
    }

    /// The paint, and from its coordinates to those of the shape.
    fn gradient(
        &self,
        n: NodeId,
        bounds: Rect,
        c: &Context,
        opacity: f32,
    ) -> Option<(Paint, Transform)> {
        let stops = self.stops(n, c, opacity);
        let last = stops.last()?.color;
        if stops.len() == 1 {
            return Some((Paint::Solid(last), Transform::default()));
        }
        let user = self.inherited(n, "gradientUnits") == Some("userSpaceOnUse");
        if !user && (bounds.width <= 0.0 || bounds.height <= 0.0) {
            return None;
        }
        let (w, h) = if user { c.view } else { (1.0, 1.0) };
        let of = |name: &str, base: f32, or: f32| {
            self.inherited(n, name)
                .and_then(|v| length(v, 16.0, Some(base)))
                .unwrap_or(or * base)
        };
        let mut t = if user {
            Transform::default()
        } else {
            unit(bounds)
        };
        if let Some(own) = self.inherited(n, "gradientTransform") {
            t = t.over(&transform_list(own));
        }
        let spread = self.inherited(n, "spreadMethod").unwrap_or("pad");
        let repeat = matches!(spread, "repeat" | "reflect");
        // Reflecting is repeating twice the length, there and back.
        let (stops, k) = if spread == "reflect" {
            let half = |s: &Stop, back: bool| Stop {
                at: if back { 1.0 - s.at / 2.0 } else { s.at / 2.0 },
                ..s.clone()
            };
            let there = stops.iter().map(|s| half(s, false));
            let back = stops.iter().rev().map(|s| half(s, true));
            (there.chain(back).collect(), 2.0)
        } else {
            (stops, 1.0)
        };
        let paint = if self.name(n) == "linearGradient" {
            let from = Point {
                x: of("x1", w, 0.0),
                y: of("y1", h, 0.0),
            };
            let to = Point {
                x: of("x2", w, 1.0),
                y: of("y2", h, 0.0),
            };
            if from == to {
                return Some((Paint::Solid(last), Transform::default()));
            }
            Paint::Linear {
                from,
                to: Point {
                    x: from.x + (to.x - from.x) * k,
                    y: from.y + (to.y - from.y) * k,
                },
                stops,
                repeat,
            }
        } else {
            let r = of("r", w.hypot(h) / std::f32::consts::SQRT_2, 0.5);
            if r <= 0.0 {
                return Some((Paint::Solid(last), Transform::default()));
            }
            let center = Point {
                x: of("cx", w, 0.5),
                y: of("cy", h, 0.5),
            };
            let one = |name: &str, base: f32| {
                self.inherited(n, name)
                    .and_then(|v| length(v, 16.0, Some(base)))
            };
            let r0 = one("fr", w.hypot(h) / std::f32::consts::SQRT_2)
                .unwrap_or(0.0)
                .max(0.0);
            let mut focus = Point {
                x: one("fx", w).unwrap_or(center.x),
                y: one("fy", h).unwrap_or(center.y),
            };
            // It has to be inside of the other one.
            let (dx, dy) = (focus.x - center.x, focus.y - center.y);
            let (far, most) = (dx.hypot(dy), (r - r0).max(0.0) * 0.999);
            if far > most {
                focus = Point {
                    x: center.x + dx / far * most,
                    y: center.y + dy / far * most,
                };
            }
            // Twice as far, with the same shape.
            let from = (r0 > 0.0 || focus != center).then_some((focus, r0));
            let center = if from.is_some() {
                Point {
                    x: focus.x + (center.x - focus.x) * k,
                    y: focus.y + (center.y - focus.y) * k,
                }
            } else {
                center
            };
            let r = r0 + (r - r0) * k;
            let k = 1.0;
            Paint::Radial {
                center,
                radius: (r * k, r * k),
                from,
                stops,
                repeat,
            }
        };
        Some((paint, t))
    }

    /// The tiles of a pattern, cut by the shape.
    fn pattern(
        &mut self,
        n: NodeId,
        p: &Path,
        bounds: Rect,
        even_odd: bool,
        opacity: f32,
        c: &Context,
    ) {
        if c.nested >= MOST_NESTED {
            return;
        }
        let user = self.inherited(n, "patternUnits") == Some("userSpaceOnUse");
        let (w, h) = if user { c.view } else { (1.0, 1.0) };
        let of = |name: &str, base: f32| {
            self.inherited(n, name)
                .and_then(|v| length(v, 16.0, Some(base)))
                .unwrap_or(0.0)
        };
        let mut tile = Rect::new(of("x", w), of("y", h), of("width", w), of("height", h));
        if !user {
            tile = Rect::new(
                bounds.x + tile.x * bounds.width,
                bounds.y + tile.y * bounds.height,
                tile.width * bounds.width,
                tile.height * bounds.height,
            );
        }
        if tile.width <= 0.0 || tile.height <= 0.0 {
            return;
        }
        let own = self
            .inherited(n, "patternTransform")
            .map_or(Transform::default(), transform_list);
        let Some(back) = own.invert() else { return };
        let mut content = n;
        for _ in 0..16 {
            if self
                .d
                .children(content)
                .any(|k| self.d.element(k).is_some())
            {
                break;
            }
            let Some(k) = self.link(content) else { break };
            content = k;
        }
        let area = back.apply_rect(bounds.grown([1.0; 4]));
        let cells = |a: f32, b: f32, at: f32, size: f32| {
            (
                ((a - at) / size).floor() as i32,
                ((b - at) / size).ceil() as i32,
            )
        };
        let (x0, x1) = cells(area.x, area.right(), tile.x, tile.width);
        let (y0, y1) = cells(area.y, area.bottom(), tile.y, tile.height);
        if i64::from(x1 - x0) * i64::from(y1 - y0) > 10_000 {
            return;
        }
        self.out.push(Item::PushClipPath {
            path: Arc::new(p.transformed(&c.t)),
            even_odd,
        });
        let mut pops = 1;
        if opacity < 1.0 {
            self.out.push(Item::PushLayer {
                opacity,
                transform: Transform::default(),
                blend: Blend::Normal,
                filters: vec![],
            });
            pops += 1;
        }
        self.steps.push(Step::Pop(pops));
        let Some((_, inside)) = self.enter(n, c) else {
            return;
        };
        // It inherits from where it is, and not from what it fills.
        let inside = Context {
            svg: self
                .styles
                .get(content)
                .map_or(inside.svg.clone(), |s| Rc::new((*s.svg).clone())),
            used: false,
            ..inside
        };
        let view = view_box(self.d, content);
        let boxed = self.inherited(n, "patternContentUnits") == Some("objectBoundingBox");
        for y in (y0..y1).rev() {
            for x in (x0..x1).rev() {
                let mut c = inside.clone();
                c.nested += 1;
                let at = tile.moved(x as f32 * tile.width, y as f32 * tile.height);
                c.t = c.t.over(&own).over(&Transform::translate(at.x, at.y));
                if let Some(v) = view {
                    let to = Rect::new(0.0, 0.0, tile.width, tile.height);
                    c.t =
                        c.t.over(&fit(v, to, attribute(self.d, content, "preserveAspectRatio")).0);
                } else if boxed {
                    c.t = c.t.over(&Transform::scale(bounds.width, bounds.height));
                } else {
                    c.t = c.t.over(&Transform::translate(-tile.x, -tile.y));
                }
                self.steps.push(Step::Children(content, c));
            }
        }
    }

    fn markers(&mut self, p: &Path, joints: &[usize], v: &style::Svg, c: &Context) {
        // The points of the path, with the directions in which it arrives and leaves.
        let mut points: Vec<(Point, Option<f32>, Option<f32>)> = vec![];
        let angle = |a: Point, b: Point| (a != b).then(|| (b.y - a.y).atan2(b.x - a.x));
        let (mut now, mut start) = (Point::default(), Point::default());
        // Where the figure starts in the list, and the ends of a closed one with the direction of the other.
        let mut first = 0;
        for (i, s) in p.segments.iter().enumerate() {
            let inside = joints.binary_search(&i).is_ok();
            let after = i > 0 && joints.binary_search(&(i - 1)).is_ok();
            let (to, leaves, arrives) = match *s {
                Segment::Move(to) => {
                    start = to;
                    now = to;
                    first = points.len();
                    points.push((to, None, None));
                    continue;
                }
                Segment::Line(to) => (to, angle(now, to), angle(now, to)),
                Segment::Quad(a, to) => (to, angle(now, a), angle(a, to)),
                Segment::Cubic(a, b, to) => (
                    to,
                    angle(now, a).or(angle(now, b)),
                    angle(b, to).or(angle(a, to)),
                ),
                Segment::Close => (start, angle(now, start), angle(now, start)),
            };
            if !after && let Some(l) = points.last_mut() {
                l.2 = leaves;
            }
            if !inside {
                points.push((to, arrives, None));
            }
            if matches!(s, Segment::Close) {
                let last = points.len() - 1;
                let leaves = points.get(first).and_then(|p| p.2);
                // If it was already there, closing adds no direction.
                let arrives =
                    arrives.or_else(|| points.get(last.wrapping_sub(1)).and_then(|p| p.1));
                points[last].1 = arrives;
                points[last].2 = leaves;
                if let Some(p) = points.get_mut(first) {
                    p.1 = arrives;
                }
                first = last;
            }
            now = to;
        }
        let n = points.len();
        for (i, (at, a, b)) in points.into_iter().enumerate().take(5000) {
            let url = match i {
                0 => &v.marker_start,
                _ if i + 1 == n => &v.marker_end,
                _ => &v.marker_mid,
            };
            let Some(m) = url.as_ref().and_then(|u| self.at_url(u)) else {
                continue;
            };
            if self.name(m) != "marker" {
                continue;
            }
            let middle = match (a, b) {
                (Some(a), Some(b)) => (a.sin() + b.sin()).atan2(a.cos() + b.cos()),
                (a, b) => a.or(b).unwrap_or(0.0),
            };
            let turn = match attribute(self.d, m, "orient") {
                Some("auto") => middle,
                Some("auto-start-reverse") if i == 0 => middle + std::f32::consts::PI,
                Some("auto-start-reverse") => middle,
                Some(v) => numbers(v).first().copied().unwrap_or(0.0).to_radians(),
                None => 0.0,
            };
            let (sin, cos) = turn.sin_cos();
            let mut t =
                c.t.over(&Transform::translate(at.x, at.y))
                    .over(&Transform([cos, sin, -sin, cos, 0.0, 0.0]));
            if attribute(self.d, m, "markerUnits") != Some("userSpaceOnUse") {
                let w = v.stroke_width.resolve(c.view.0);
                t = t.over(&Transform::scale(w, w));
            }
            let of = |name, or| self.number(m, name, 1.0).unwrap_or(or);
            let (w, h) = (of("markerWidth", 3.0), of("markerHeight", 3.0));
            let (rx, ry) = (of("refX", 0.0), of("refY", 0.0));
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let area = Rect::new(0.0, 0.0, w, h);
            let inner = view_box(self.d, m).map_or(Transform::default(), |b| {
                fit(b, area, attribute(self.d, m, "preserveAspectRatio")).0
            });
            let r = inner.apply(Point { x: rx, y: ry });
            t = t.over(&Transform::translate(-r.x, -r.y));
            let Some((s, mut inside)) = self.enter(m, c) else {
                continue;
            };
            inside.nested += 1;
            inside.used = false;
            inside.given = Some(Rc::new((v.clone(), c.color)));
            inside.t = t.over(&inner);
            if s.layout.overflow_x != style::Overflow::Visible {
                self.out.push(Item::PushClipPath {
                    path: Arc::new(Path::rounded(area, Corners::default()).transformed(&t)),
                    even_odd: false,
                });
                // Now and not in the queue: each marker has its own clip.
                let before = std::mem::take(&mut self.steps);
                self.steps.push(Step::Children(m, inside));
                self.run_nested();
                self.steps = before;
                self.out.push(Item::Pop);
            } else {
                let before = std::mem::take(&mut self.steps);
                self.steps.push(Step::Children(m, inside));
                self.run_nested();
                self.steps = before;
            }
        }
    }

    /// `nested` limits how many of these there can be one inside another.
    fn run_nested(&mut self) {
        self.run();
    }

    fn image(&mut self, n: NodeId, s: &ComputedStyle, c: &Context) {
        let Some(p) = self.resources.picture(n) else {
            return;
        };
        let (pw, ph) = (p.width.unwrap_or(1.0), p.height.unwrap_or(1.0));
        let of = |v: &style::Size, name, base: f32| match v {
            style::Size::Length(l) => Some(l.resolve(base)),
            _ => self.number(n, name, base),
        };
        let w = of(&s.layout.width, "width", c.view.0);
        let h = of(&s.layout.height, "height", c.view.1);
        let w = w.or(h.map(|h| h * pw / ph)).unwrap_or(pw);
        let h = h.unwrap_or(w * ph / pw);
        let area = Rect::new(
            s.shape.x.resolve(c.view.0),
            s.shape.y.resolve(c.view.1),
            w,
            h,
        );
        if pw <= 0.0 || ph <= 0.0 || area.is_empty() {
            return;
        }
        let own = Rect::new(0.0, 0.0, pw, ph);
        let (t, slice) = fit(own, area, attribute(self.d, n, "preserveAspectRatio"));
        self.out.push(Item::PushLayer {
            opacity: 1.0,
            transform: c.t,
            blend: Blend::Normal,
            filters: vec![],
        });
        if slice {
            self.out.push(Item::PushClip {
                rect: area,
                corners: Corners::default(),
            });
        }
        crate::background::draw_picture(&mut self.out, &p, t.apply_rect(own), Sampling::Smooth);
        if slice {
            self.out.push(Item::Pop);
        }
        self.out.push(Item::Pop);
    }

    fn foreign_area(&self, n: NodeId, s: &ComputedStyle, c: &Context) -> Rect {
        let of = |v: &style::Size, name, base: f32| match v {
            style::Size::Length(l) => Some(l.resolve(base)),
            _ => self.number(n, name, base),
        };
        Rect::new(
            s.shape.x.resolve(c.view.0),
            s.shape.y.resolve(c.view.1),
            of(&s.layout.width, "width", c.view.0).unwrap_or(0.0),
            of(&s.layout.height, "height", c.view.1).unwrap_or(0.0),
        )
    }

    /// A piece of a page, with a layout of its own.
    fn foreign(&mut self, n: NodeId, s: &ComputedStyle, c: &Context) {
        let area = self.foreign_area(n, s, c);
        if area.is_empty() || self.depth >= MOST_FOREIGN {
            return;
        }
        let input = crate::Input {
            document: self.d,
            styles: self.styles,
            fonts: self.fonts,
            resources: self.resources,
            viewport: Size {
                width: area.width,
                height: area.height,
            },
        };
        let inside = crate::Layout::inside(&input, n, self.depth + 1);
        self.out.push(Item::PushLayer {
            opacity: 1.0,
            transform: c.t.over(&Transform::translate(area.x, area.y)),
            blend: Blend::Normal,
            filters: vec![],
        });
        let own = Rect::new(0.0, 0.0, area.width, area.height);
        let clips = s.layout.overflow_x != style::Overflow::Visible;
        if clips {
            self.out.push(Item::PushClip {
                rect: own,
                corners: Corners::default(),
            });
        }
        let back = s.background_color();
        if back.a > 0.0 && s.text.visibility == Visibility::Visible {
            self.out.push(Item::Fill {
                rect: own,
                corners: Corners::default(),
                paint: Paint::Solid(col(back)),
            });
        }
        let list = inside.display_list(&crate::Scroll::default());
        self.out.extend(list.items);
        if !c.used && c.nested == 0 {
            self.parts.push(Part {
                to: c.t.over(&Transform::translate(area.x, area.y)),
                clip: clips.then_some(own),
                layout: Arc::new(inside),
            });
        }
        if clips {
            self.out.push(Item::Pop);
        }
        self.out.push(Item::Pop);
    }

    fn text(&mut self, root: NodeId, _: &ComputedStyle, c: &Context) {
        struct Piece {
            style: Arc<ComputedStyle>,
            context: Context,
            text: String,
            at: Point,
            width: f32,
        }
        enum Walk {
            In(NodeId, Context),
        }
        let mut pieces: Vec<Piece> = vec![];
        // Where a new chunk starts: it is what `text-anchor` aligns.
        let mut chunks: Vec<usize> = vec![0];
        let mut now = Point::default();
        let mut space = true;
        let mut steps = vec![Walk::In(root, c.clone())];
        let mut left = 20_000;
        while let Some(Walk::In(n, c)) = steps.pop() {
            left -= 1;
            if left == 0 {
                break;
            }
            match &self.d.node(n).data {
                NodeData::Text(t) => {
                    let Some(s) = self.d.parent(n).and_then(|p| self.styles.get(p)).cloned() else {
                        continue;
                    };
                    let t = cased(t, s.text.transform.case);
                    let keep = s.text.white_space == style::WhiteSpaceCollapse::Preserve;
                    let mut text = String::new();
                    for ch in t.chars() {
                        let blank = matches!(ch, ' ' | '\n' | '\t' | '\r');
                        if blank && !keep {
                            if !space {
                                text.push(' ');
                            }
                        } else {
                            text.push(if blank { ' ' } else { ch });
                        }
                        space = blank;
                    }
                    if text.is_empty() {
                        continue;
                    }
                    let w = self.fonts.select(&crate::font::query(&s.font)).width(&text);
                    pieces.push(Piece {
                        style: s,
                        context: c,
                        text,
                        at: now,
                        width: w,
                    });
                    now.x += w;
                }
                NodeData::Element(_)
                    if n == root || matches!(self.name(n), "tspan" | "a" | "textPath") =>
                {
                    let (s, c) = if n == root {
                        (self.styles.get(n).cloned(), c)
                    } else {
                        match self.enter(n, &c) {
                            Some((s, c)) => (Some(s), c),
                            None => continue,
                        }
                    };
                    if s.is_none_or(|s| s.layout.display == Display::None) {
                        continue;
                    }
                    let first = |name, base| {
                        let v = attribute(self.d, n, name)?;
                        let one = v.split([' ', ',']).find(|v| !v.is_empty())?;
                        length(one, 16.0, Some(base))
                    };
                    let (x, y) = (first("x", c.view.0), first("y", c.view.1));
                    if (x.is_some() || y.is_some()) && !pieces.is_empty() {
                        chunks.push(pieces.len());
                        space = true;
                    }
                    now.x = x.unwrap_or(now.x) + first("dx", c.view.0).unwrap_or(0.0);
                    now.y = y.unwrap_or(now.y) + first("dy", c.view.1).unwrap_or(0.0);
                    let mut at = self.d.last_child(n);
                    while let Some(k) = at {
                        steps.push(Walk::In(k, c.clone()));
                        at = self.d.previous_sibling(k);
                    }
                }
                _ => {}
            }
        }
        // The space at the end is not there.
        if let Some(p) = pieces.last_mut()
            && p.text.ends_with(' ')
            && p.style.text.white_space != style::WhiteSpaceCollapse::Preserve
        {
            p.text.pop();
            p.width = self
                .fonts
                .select(&crate::font::query(&p.style.font))
                .width(&p.text);
        }
        chunks.push(pieces.len());
        for r in chunks.windows(2) {
            let list = &mut pieces[r[0]..r[1]];
            let (Some(a), Some(b)) = (list.first(), list.last()) else {
                continue;
            };
            let width = b.at.x + b.width - a.at.x;
            let k = match a.context.svg.text_anchor {
                TextAnchor::Start => 0.0,
                TextAnchor::Middle => 0.5,
                TextAnchor::End => 1.0,
            };
            list.iter_mut().for_each(|p| p.at.x -= width * k);
        }
        for p in pieces {
            if p.style.text.visibility != Visibility::Visible {
                continue;
            }
            self.letters(&p.text, p.at, p.width, &p.style, &p.context);
        }
    }

    fn letters(&mut self, text: &str, at: Point, width: f32, s: &ComputedStyle, c: &Context) {
        // At its final size, so that the letters are as sharp as in the rest of the page.
        let k = zoom(&c.t).max(1e-3);
        let mut q = crate::font::query(&s.font);
        q.size = (q.size * k).min(4000.0);
        q.letter_spacing *= k;
        q.word_spacing *= k;
        let font = self.fonts.select(&q);
        let m = font.metrics();
        let drop = match s.shape.dominant_baseline {
            DominantBaseline::Auto | DominantBaseline::Alphabetic => 0.0,
            DominantBaseline::Middle => m.x_height / 2.0,
            DominantBaseline::Central => (m.ascent - m.descent) / 2.0,
            DominantBaseline::Mathematical => m.ascent / 2.0,
            DominantBaseline::Hanging => m.ascent * 0.8,
            DominantBaseline::TextTop => m.ascent,
            DominantBaseline::TextBottom | DominantBaseline::Ideographic => -m.descent,
        };
        let turned = Transform([
            c.t.0[0] / k,
            c.t.0[1] / k,
            c.t.0[2] / k,
            c.t.0[3] / k,
            0.0,
            0.0,
        ]);
        let straight = (turned.0[0] - 1.0).abs() < 1e-3
            && (turned.0[3] - 1.0).abs() < 1e-3
            && turned.0[1].abs() < 1e-3
            && turned.0[2].abs() < 1e-3;
        let origin = c.t.apply(at);
        let start = if straight {
            origin
        } else {
            self.out.push(Item::PushLayer {
                opacity: 1.0,
                transform: Transform::translate(origin.x, origin.y).over(&turned),
                blend: Blend::Normal,
                filters: vec![],
            });
            Point::default()
        };
        let v = &c.svg;
        let bounds = Rect::new(at.x, at.y - m.ascent / k, width, (m.ascent + m.descent) / k);
        let paint = |paint: &style::Paint, opacity: f32| -> Option<Paint> {
            let solid = |k: &lb_css::Color| {
                let mut k = col(k.resolve(c.color));
                k.a *= opacity;
                (k.a > 0.0).then_some(Paint::Solid(k))
            };
            match paint {
                style::Paint::Color(k) => solid(k),
                style::Paint::Url(u, or) => {
                    let g = self
                        .at_url(u)
                        .filter(|n| self.name(*n).ends_with("Gradient"))
                        .and_then(|n| self.gradient(n, bounds, c, opacity));
                    match g {
                        Some((
                            Paint::Linear {
                                from,
                                to,
                                stops,
                                repeat,
                            },
                            t,
                        )) => {
                            let to_here = |p: Point| {
                                let p = t.apply(p);
                                Point {
                                    x: start.x + (p.x - at.x) * k,
                                    y: start.y + (p.y - at.y) * k,
                                }
                            };
                            Some(Paint::Linear {
                                from: to_here(from),
                                to: to_here(to),
                                stops,
                                repeat,
                            })
                        }
                        Some((Paint::Radial { stops, .. }, _)) => {
                            stops.last().map(|s| Paint::Solid(s.color))
                        }
                        Some((p, _)) => Some(p),
                        None => or.as_ref().and_then(solid),
                    }
                }
                _ => None,
            }
        };
        let fill = paint(&v.fill, v.fill_opacity);
        let mut x = start.x;
        let shaped = font.shape(text, s.text.direction == style::Direction::Rtl);
        for run in &shaped.runs {
            let mut glyphs = vec![];
            for g in &run.glyphs {
                glyphs.push(Glyph {
                    id: g.id,
                    at: Point {
                        x: x + g.offset.0,
                        y: start.y + drop + g.offset.1,
                    },
                });
                x += g.advance;
            }
            if let Some(paint) = &fill {
                self.out.push(Item::Glyphs {
                    face: run.font(),
                    size: run.size,
                    paint: paint.clone(),
                    glyphs,
                });
            }
        }
        if !straight {
            self.out.push(Item::Pop);
        }
    }
}

fn cased(t: &str, case: style::TextCase) -> String {
    match case {
        style::TextCase::None => t.to_owned(),
        style::TextCase::Uppercase => t.to_uppercase(),
        style::TextCase::Lowercase => t.to_lowercase(),
        style::TextCase::Capitalize => {
            let mut before = ' ';
            let mut out = String::with_capacity(t.len());
            for c in t.chars() {
                if before.is_alphanumeric() || before == '\'' {
                    out.push(c);
                } else {
                    out.extend(c.to_uppercase());
                }
                before = c;
            }
            out
        }
    }
}

#[rustfmt::skip]
const SAME: [f32; 20] = [
    1.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 1.0, 0.0,
];

/// How light each point is becomes how opaque.
#[rustfmt::skip]
pub(crate) const LIGHT: [f32; 20] = [
    0.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 0.0, 0.0,
    0.2126, 0.7152, 0.0722, 0.0, 0.0,
];

fn zoom(t: &Transform) -> f32 {
    (t.0[0] * t.0[3] - t.0[1] * t.0[2]).abs().sqrt()
}

/// From a square of side 1 to that rectangle.
fn unit(r: Rect) -> Transform {
    Transform([r.width, 0.0, 0.0, r.height, r.x, r.y])
}

fn stroked(
    p: &Path,
    v: &style::Svg,
    s: &ComputedStyle,
    c: &Context,
    whole: Option<f32>,
) -> Option<Path> {
    if v.stroke == style::Paint::None {
        return None;
    }
    let base = c.view.0.hypot(c.view.1) / std::f32::consts::SQRT_2;
    let of = |l: &Length| l.resolve(base);
    let mut width = of(&v.stroke_width);
    if width <= 0.0 {
        return None;
    }
    let k = zoom(&c.t);
    if s.shape.vector_effect == VectorEffect::NonScalingStroke && k > 0.0 {
        width /= k;
    }
    let dashes: Vec<f32> = v.dash_array.iter().map(|d| of(d).max(0.0)).collect();
    let dashes = if dashes.iter().sum::<f32>() > 0.0 {
        if dashes.len() % 2 == 1 {
            dashes.repeat(2)
        } else {
            dashes
        }
    } else {
        vec![]
    };
    // The dashes, in the length that the author says it has.
    let real = whole
        .filter(|w| *w > 0.0 && !dashes.is_empty())
        .map_or(1.0, |w| {
            let one = p.length(k.max(0.01)) / w;
            if one > 0.0 { one } else { 1.0 }
        });
    let dashes: Vec<f32> = dashes.into_iter().map(|d| d * real).collect();
    let stroke = Stroke {
        width,
        cap: match v.line_cap {
            LineCap::Butt => Cap::Butt,
            LineCap::Round => Cap::Round,
            LineCap::Square => Cap::Square,
        },
        join: match v.line_join {
            LineJoin::Miter => Join::Miter,
            LineJoin::Round => Join::Round,
            LineJoin::Bevel => Join::Bevel,
        },
        miter_limit: v.miter_limit,
        dashes,
        dash_offset: of(&v.dash_offset) * real,
    };
    Some(p.stroke(&stroke, k.max(0.01)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_read_as_they_are_written() {
        let p = path_data("M10-20.5.5 3h4v-1zm1 1l2,2");
        assert_eq!(
            p.segments[..4],
            [
                Segment::Move(Point { x: 10.0, y: -20.5 }),
                Segment::Line(Point { x: 0.5, y: 3.0 }),
                Segment::Line(Point { x: 4.5, y: 3.0 }),
                Segment::Line(Point { x: 4.5, y: 2.0 }),
            ]
        );
        // After closing, relative ones count from the start of the figure.
        assert_eq!(p.segments[5], Segment::Move(Point { x: 11.0, y: -19.5 }));
        assert_eq!(path_data("L1 1").segments.len(), 0);
        assert_eq!(path_data("M1 1 L2 x").segments.len(), 1);
    }

    #[test]
    fn arcs_end_where_they_say_and_go_through_their_middle() {
        // Flags without anything in between.
        let p = path_data("M0 0a5 5 0 0110 0");
        let b = p.bounds();
        assert!((b.y + 5.0).abs() < 0.05, "{b:?}");
        assert!((b.width - 10.0).abs() < 0.05);
        assert!(
            matches!(p.segments.last(), Some(Segment::Cubic(_, _, to)) if *to == Point { x: 10.0, y: 0.0 })
        );
    }

    #[test]
    fn view_box_keeps_the_proportion() {
        let v = Rect::new(0.0, 0.0, 10.0, 10.0);
        let to = Rect::new(0.0, 0.0, 40.0, 20.0);
        assert_eq!(fit(v, to, None).0.0, [2.0, 0.0, 0.0, 2.0, 10.0, 0.0]);
        assert_eq!(
            fit(v, to, Some("xMinYMin slice")).0.0,
            [4.0, 0.0, 0.0, 4.0, 0.0, 0.0]
        );
        assert_eq!(fit(v, to, Some("none")).0.0, [4.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
    }

    #[test]
    fn transforms_apply_from_right_to_left() {
        let t = transform_list("translate(10) scale(2), rotate(90)");
        let p = t.apply(Point { x: 1.0, y: 0.0 });
        assert!((p.x - 10.0).abs() < 1e-4 && (p.y - 2.0).abs() < 1e-4);
    }
}
