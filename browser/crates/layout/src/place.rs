//! From fragments inside fragments to a single list with everything in its place, in the order of a traversal from
//! the outside in: painting it and looking for something in it need no recursion.
use crate::{
    Scroll, Size,
    flow::{BOTTOM, Edges, Flow, LEFT, RIGHT, TOP, scrolls},
    fragment::{Body, FragId, Fragment},
    tree::{BoxId, Kind, LayoutBox, Tree},
};
use lb_css::{
    ComputedStyle, Length,
    style::{
        Backface, BackgroundBox, Overflow, OverflowClipMargin, Position, TransformOp,
        TransformStyle,
    },
};
use lb_gfx::{Corners, Point, Rect, Transform};
use std::collections::HashMap;

pub struct Placed {
    pub id: BoxId,
    pub body: Body,
    pub border: Edges,
    pub padding: Edges,
    /// With border and padding, as if nothing was scrolled nor transformed.
    pub rect: Rect,
    pub space: u32,
    pub clip: u32,
    /// Those of what is inside.
    pub inner_clip: u32,
    pub inner_space: u32,
    /// Where what is inside ends.
    pub end: u32,
    pub parent: u32,
    /// What it paints, with what is inside, except other layers.
    pub ink: Rect,
    /// It is painted in the order of `z-index`.
    pub layer: bool,
}

/// What moves together.
pub struct Space {
    pub parent: u32,
    pub kind: Moves,
}

#[derive(Clone, Copy)]
pub enum Moves {
    /// Stays with the window.
    View,
    Page,
    Scroll(BoxId),
    Sticky {
        item: u32,
        scroller: Option<BoxId>,
    },
    /// What is inside goes through the matrix, but is counted as if it did not.
    Transform(Transform),
}

pub struct Clip {
    pub parent: u32,
    pub space: u32,
    pub rect: Rect,
    pub corners: Corners,
}

pub struct Layer {
    pub item: u32,
    pub z: i32,
    /// With an order of its own inside.
    pub context: bool,
    /// The box that says where it goes among the others.
    of: BoxId,
    /// Already sorted. Only in contexts.
    pub children: Vec<u32>,
}

/// A box that can be scrolled: what is seen and all that there is.
#[derive(Clone, Copy, Debug)]
pub struct Scroller {
    pub item: u32,
    pub port: Rect,
    pub content: Size,
}

#[derive(Default)]
pub struct Scene {
    pub items: Vec<Placed>,
    pub spaces: Vec<Space>,
    /// The first one is none.
    pub clips: Vec<Clip>,
    /// The first one is the page.
    pub layers: Vec<Layer>,
    pub layer_of: HashMap<u32, u32>,
    pub scrollers: HashMap<BoxId, Scroller>,
    /// The first one of each box, and how many more there are.
    pub of_box: HashMap<BoxId, Vec<u32>>,
    /// The whole matrix of what shares its depth with what is inside (`preserve-3d`), by box.
    deep: HashMap<BoxId, Matrix>,
    /// The layers with their back to who looks, and with `backface-visibility: hidden`.
    pub turned: std::collections::HashSet<u32>,
    pub page: Size,
}

/// Where a space is now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub offset: Point,
}

pub fn radii(s: &ComputedStyle, r: Rect) -> Corners {
    let c = &s.border.radius;
    let one =
        |(x, y): &(Length, Length)| (x.resolve(r.width).max(0.0), y.resolve(r.height).max(0.0));
    let all = Corners([
        one(&c.top_left),
        one(&c.top_right),
        one(&c.bottom_right),
        one(&c.bottom_left),
    ]);
    if !all.is_square() {
        return all.fit(r);
    }
    if is_native(s) {
        return Corners([(4.0, 4.0); 4]).fit(r);
    }
    all
}

/// A control that the page has not touched. The rest are square, as pages count on when they give them a border.
fn is_native(s: &ComputedStyle) -> bool {
    use lb_css::style::{Appearance, BorderStyle};
    /// `ButtonBorder`, light and dark.
    const USUAL: [u8; 2] = [0x76, 0x85];
    if s.layout.appearance == Appearance::None {
        return false;
    }
    let b = &s.border;
    let c = s.border_colors();
    (b.width.array().iter()).all(|w| (w.resolve(0.0) - 1.0).abs() < 0.01)
        && (b.style.array().iter()).all(|s| **s == BorderStyle::Solid)
        && c.array().iter().all(|c| {
            let byte = |v: f32| (v * 255.0).round() as u8;
            c.a == 1.0 && USUAL.contains(&byte(c.r)) && c.r == c.g && c.g == c.b
        })
}

pub fn shrunk(r: Rect, by: &Edges) -> Rect {
    let mut r = r.grown(by.map(|v| -v));
    r.width = r.width.max(0.0);
    r.height = r.height.max(0.0);
    r
}

pub type Matrix = [[f32; 4]; 4];

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut o = [[0.0f32; 4]; 4];
    for (i, row) in o.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

/// The matrix of a box that goes at `r`, already around its origin.
pub fn matrix(s: &ComputedStyle, r: Rect) -> Transform {
    flat(&matrix3d(s, r))
}

/// What is in the plane of the screen: enough without real perspective.
fn flat(m: &Matrix) -> Transform {
    let w = if m[3][3] != 0.0 { m[3][3] } else { 1.0 };
    Transform([
        m[0][0] / w,
        m[1][0] / w,
        m[0][1] / w,
        m[1][1] / w,
        m[0][3] / w,
        m[1][3] / w,
    ])
}

/// Whether it is its back that is seen.
fn from_behind(m: &Matrix) -> bool {
    // The third component of what is perpendicular to it, in the inverse.
    m[0][0] * m[1][1] - m[0][1] * m[1][0] < 0.0
}

fn matrix3d(s: &ComputedStyle, r: Rect) -> Matrix {
    let e = &s.effects;
    let mut m = [[0.0f32; 4]; 4];
    (0..4).for_each(|i| m[i][i] = 1.0);
    let mul = multiply;
    let id = m;
    let translate = |x: f32, y: f32, z: f32| {
        let mut t = id;
        (t[0][3], t[1][3], t[2][3]) = (x, y, z);
        t
    };
    let scale = |x: f32, y: f32, z: f32| {
        let mut t = id;
        (t[0][0], t[1][1], t[2][2]) = (x, y, z);
        t
    };
    let rotate = |a: [f32; 3], deg: f32| {
        let mut t = id;
        let l = a.iter().map(|v| v * v).sum::<f32>().sqrt();
        if l == 0.0 {
            return t;
        }
        let [x, y, z] = a.map(|v| v / l);
        let (s, c) = deg.to_radians().sin_cos();
        // Exact in right angles, or edges would lose their sharpness.
        let (s, c) = if deg % 90.0 == 0.0 {
            (s.round(), c.round())
        } else {
            (s, c)
        };
        let k = 1.0 - c;
        t[0][..3].copy_from_slice(&[c + x * x * k, x * y * k - z * s, x * z * k + y * s]);
        t[1][..3].copy_from_slice(&[y * x * k + z * s, c + y * y * k, y * z * k - x * s]);
        t[2][..3].copy_from_slice(&[z * x * k - y * s, z * y * k + x * s, c + z * z * k]);
        t
    };
    let len = |l: &Length, base: f32| l.resolve(base);
    if let Some((x, y, z)) = &e.translate {
        m = mul(
            &m,
            &translate(len(x, r.width), len(y, r.height), len(z, 0.0)),
        );
    }
    if let Some((a, d)) = &e.rotate {
        m = mul(&m, &rotate(*a, *d));
    }
    if let Some([x, y, z]) = e.scale {
        m = mul(&m, &scale(x, y, z));
    }
    for op in &e.transform {
        let t = match op {
            TransformOp::Translate(x, y, z) => {
                translate(len(x, r.width), len(y, r.height), len(z, 0.0))
            }
            TransformOp::Scale(x, y, z) => scale(*x, *y, *z),
            TransformOp::Rotate(a, d) => rotate(*a, *d),
            TransformOp::Skew(x, y) => {
                let mut t = id;
                t[0][1] = x.to_radians().tan();
                t[1][0] = y.to_radians().tan();
                t
            }
            TransformOp::Matrix([a, b, c, d, x, y]) => {
                let mut t = id;
                (t[0][0], t[1][0], t[0][1], t[1][1], t[0][3], t[1][3]) = (*a, *b, *c, *d, *x, *y);
                t
            }
            TransformOp::Matrix3d(v) => {
                let mut t = id;
                for (n, v) in v.iter().enumerate() {
                    t[n % 4][n / 4] = *v;
                }
                t
            }
            TransformOp::Perspective(p) => {
                let mut t = id;
                if let Some(p) = p {
                    t[3][2] = -1.0 / p.resolve(0.0).max(1.0);
                }
                t
            }
        };
        m = mul(&m, &t);
    }
    let (ox, oy) = (
        r.x + e.transform_origin.0.resolve(r.width),
        r.y + e.transform_origin.1.resolve(r.height),
    );
    let oz = e.transform_origin.2.resolve(0.0);
    mul(&mul(&translate(ox, oy, oz), &m), &translate(-ox, -oy, -oz))
}

fn clips(tree: &Tree, id: BoxId) -> bool {
    let b = tree.get(id);
    let l = &b.style.layout;
    !matches!(b.kind, Kind::Inline | Kind::RowGroup | Kind::Row)
        && (scrolls(b)
            || l.overflow_x == Overflow::Clip
            || l.overflow_y == Overflow::Clip
            || l.contain.paint)
}

/// How far inside of its edge a box cuts what sticks out of it.
fn clip_edges(b: &LayoutBox, f: &Fragment) -> Edges {
    let l = &b.style.layout;
    let m = &l.overflow_clip_margin;
    if scrolls(b) || *m == OverflowClipMargin::default() {
        return f.border;
    }
    let away = m.away.resolve(0.0);
    [0, 1, 2, 3].map(|i| match m.area {
        BackgroundBox::BorderBox => -away,
        BackgroundBox::ContentBox => f.border[i] + f.padding[i] - away,
        _ => f.border[i] - away,
    })
}

/// The corners of what is cut there. Outwards, those that are almost square stay that way.
fn rounder(c: Corners, by: Edges) -> Corners {
    let mut out = c.inset(by);
    let sides = [(3, 0), (1, 0), (1, 2), (3, 2)];
    for ((o, c), (x, y)) in out.0.iter_mut().zip(c.0).zip(sides) {
        for (o, r, by) in [(&mut o.0, c.0, by[x]), (&mut o.1, c.1, by[y])] {
            if by < 0.0 && r > 0.0 && r < -by {
                *o = r - by * (1.0 - (1.0 + r / by).powi(3));
            }
        }
    }
    out
}

/// How far shadows, outlines and letters go outside of a box.
fn ink(s: &ComputedStyle, r: Rect, body: &Body) -> Rect {
    let mut out = r;
    if matches!(body, Body::Text(_)) {
        // Letters stick out of their box.
        let m = s.font.size * 0.5;
        out = out.grown([m; 4]);
        for sh in s.text.shadow.iter() {
            let b = sh.blur.resolve(0.0) * 1.5;
            out = out.union(
                &out.grown([b; 4])
                    .moved(sh.x.resolve(0.0), sh.y.resolve(0.0)),
            );
        }
        return out;
    }
    for sh in s.effects.box_shadow.iter().filter(|s| !s.inset) {
        let b = sh.blur.resolve(0.0) * 1.5 + sh.spread.resolve(0.0);
        out = out.union(&r.grown([b; 4]).moved(sh.x.resolve(0.0), sh.y.resolve(0.0)));
    }
    let o = s.border.outline_width.resolve(0.0) + s.border.outline_offset.resolve(0.0).max(0.0);
    let image = if s.border.image.source == lb_css::style::Image::None {
        0.0
    } else {
        100.0
    };
    out.grown([o.max(image) + 1.0; 4])
}

enum Step {
    Enter(FragId, Point, u32),
    Leave(u32),
}

impl Scene {
    pub fn new(e: &Flow, root: FragId) -> Self {
        let frags = e.frags.borrow();
        let mut seen = vec![false; frags.len()];
        let mut s = Self {
            spaces: vec![
                Space {
                    parent: 0,
                    kind: Moves::View,
                },
                Space {
                    parent: 0,
                    kind: Moves::Page,
                },
            ],
            clips: vec![Clip {
                parent: 0,
                space: 0,
                rect: Rect::default(),
                corners: Corners::default(),
            }],
            ..Self::default()
        };
        // What there is to scroll in each open box.
        let mut over: Vec<Rect> = vec![];
        let mut steps = vec![Step::Enter(root, Point::default(), 0)];
        while let Some(step) = steps.pop() {
            match step {
                Step::Enter(f, at, parent) => {
                    if std::mem::replace(&mut seen[f.index()], true) {
                        continue;
                    }
                    let f = &frags[f.index()];
                    let n = s.items.len() as u32;
                    s.enter(e, f, at, parent);
                    let it = &s.items[n as usize];
                    // Its own border is not something that sticks out of what it scrolls.
                    let port = s
                        .scrollers
                        .get(&it.id)
                        .filter(|x| x.item == n)
                        .map(|x| x.port);
                    over.push(port.unwrap_or(it.rect));
                    steps.push(Step::Leave(n));
                    let o = s.items[n as usize].rect;
                    steps.extend(f.children.iter().rev().map(|(g, p)| {
                        let at = Point {
                            x: o.x + p.x,
                            y: o.y + p.y,
                        };
                        Step::Enter(*g, at, n)
                    }));
                }
                Step::Leave(n) => s.leave(e, n, &mut over),
            }
        }
        s.sort_layers(e);
        s
    }

    fn enter(&mut self, e: &Flow, f: &Fragment, at: Point, parent: u32) {
        let n = self.items.len() as u32;
        let b = e.get(f.id);
        let s = &*b.style;
        let own = matches!(f.body, Body::Box | Body::Inline { .. });
        let rect = Rect::new(at.x, at.y, f.size.width, f.size.height);
        let (mut space, clip) = match self.items.get(parent as usize) {
            Some(p) if n > 0 => (p.inner_space, p.inner_clip),
            _ => (1, 0),
        };
        let mut clip = clip;
        let in_flex = b
            .parent
            .is_some_and(|p| matches!(e.get(p).kind, Kind::Flex | Kind::Grid));
        let boxed = !matches!(f.body, Body::Inline { .. });
        // A block is painted with the positioned inline that it cuts.
        let around = (matches!(f.body, Body::Box) && !s.layout.display.is_inline())
            .then(|| crate::block::cut_inlines(e, f.id).find(|b| e.style(*b).is_positioned()))
            .flatten();
        // The joined lines of a table are seen over its cells, also over those that are layers.
        let part = |l: &&Layer| {
            // Not over a header that stays: the lines go on moving below it.
            let (mut up, mut some, mut stays) = (Some(l.of), false, false);
            while let Some(b) = up.map(|b| e.get(b))
                && matches!(b.kind, Kind::Cell | Kind::Row | Kind::RowGroup)
            {
                some = true;
                stays |= b.style.layout.position == Position::Sticky;
                up = b.parent;
            }
            l.item > parent && some && !stays
        };
        let under = matches!(f.body, Body::Collapsed(_))
            .then(|| self.layers.iter().rev().find(part).map(|l| l.of))
            .flatten();
        let layer = own
            && n > 0
            && (around.is_some()
                || s.is_positioned()
                || s.effects.backface == Backface::Hidden
                || (s.is_stacking_context(in_flex) && (boxed || s.effects.opacity < 1.0)))
            || under.is_some();
        if own && s.layout.position == Position::Fixed && b.fixed_in == BoxId::ROOT {
            (space, clip) = (0, 0);
        }
        if own && s.layout.position == Position::Sticky {
            let mut up = b.parent;
            while let Some(p) = up
                && !scrolls(e.get(p))
            {
                up = e.get(p).parent;
            }
            self.spaces.push(Space {
                parent: space,
                kind: Moves::Sticky {
                    item: n,
                    scroller: up,
                },
            });
            space = self.spaces.len() as u32 - 1;
        }
        let moved = own && boxed && s.is_transformed();
        let around3d = b.parent.and_then(|p| self.deep.get(&p)).copied();
        if own && boxed && (moved || around3d.is_some()) {
            let mine = matrix3d(s, rect);
            let whole = around3d.map_or(mine, |a| multiply(&a, &mine));
            if s.effects.backface == Backface::Hidden && from_behind(&whole) {
                self.turned.insert(n);
            }
            if s.effects.transform_style == TransformStyle::Preserve3d && !clips(e.tree, f.id) {
                self.deep.insert(f.id, whole);
            }
            if moved {
                // Flattened at the end, and not each one by itself.
                let t = around3d
                    .and_then(|a| Some(flat(&a).invert()?.over(&flat(&whole))))
                    .unwrap_or_else(|| flat(&mine));
                self.spaces.push(Space {
                    parent: space,
                    kind: Moves::Transform(t),
                });
                space = self.spaces.len() as u32 - 1;
            }
        }
        let (mut inner_space, mut inner_clip) = (space, clip);
        // `clip` cuts also the box itself.
        if matches!(f.body, Body::Box)
            && b.is_out_of_flow()
            && let Some(c) = &s.effects.clip.0
        {
            let at = |v: &lb_css::style::LengthOrAuto| v.resolve(0.0);
            let (x, y) = (at(&c.left).unwrap_or(0.0), at(&c.top).unwrap_or(0.0));
            let right = at(&c.right).unwrap_or(rect.width);
            let bottom = at(&c.bottom).unwrap_or(rect.height);
            let (w, h) = ((right - x).max(0.0), (bottom - y).max(0.0));
            self.clips.push(Clip {
                parent: clip,
                space,
                rect: Rect::new(rect.x + x, rect.y + y, w, h),
                corners: Corners::default(),
            });
            clip = self.clips.len() as u32 - 1;
            inner_clip = clip;
        }
        if matches!(f.body, Body::Box) && clips(e.tree, f.id) {
            let l = &s.layout;
            let by = clip_edges(b, f);
            let mut port = shrunk(rect, &by);
            let corners = rounder(radii(s, rect), by);
            // Only in one of the directions.
            if l.overflow_x == Overflow::Visible && !l.contain.paint {
                (port.x, port.width) = (port.x - 1e6, 2e6);
            }
            if l.overflow_y == Overflow::Visible && !l.contain.paint {
                (port.y, port.height) = (port.y - 1e6, 2e6);
            }
            self.clips.push(Clip {
                parent: clip,
                space,
                rect: port,
                corners,
            });
            inner_clip = self.clips.len() as u32 - 1;
            if scrolls(b) && b.node.is_some() {
                self.scrollers.insert(
                    f.id,
                    Scroller {
                        item: n,
                        port,
                        content: Size::default(),
                    },
                );
                self.spaces.push(Space {
                    parent: space,
                    kind: Moves::Scroll(f.id),
                });
                inner_space = self.spaces.len() as u32 - 1;
            }
        }
        if layer {
            self.layer_of.insert(n, self.layers.len() as u32 + 1);
        }
        if layer || n == 0 {
            if n == 0 {
                self.layer_of.insert(0, 0);
            }
            self.layers.push(Layer {
                item: n,
                of: under.unwrap_or(f.id),
                z: if under.is_some() {
                    0
                } else {
                    around
                        .filter(|_| !s.is_positioned())
                        .map_or(s, |b| e.style(b))
                        .layout
                        .z_index
                        .unwrap_or(0)
                },
                context: n == 0 || own && s.is_stacking_context(in_flex),
                children: vec![],
            });
        }
        if own {
            self.of_box.entry(f.id).or_default().push(n);
        }
        let ink = ink(s, rect, &f.body);
        self.items.push(Placed {
            id: f.id,
            body: f.body.clone(),
            border: f.border,
            padding: f.padding,
            rect,
            space,
            clip,
            inner_clip,
            inner_space,
            end: n + 1,
            parent,
            ink,
            layer,
        });
    }

    /// Transformed or not, but not moved by anything that scrolls.
    fn with_window(&self, mut space: u32) -> bool {
        while let Space {
            parent,
            kind: Moves::Transform(_),
        } = self.spaces[space as usize]
        {
            space = parent;
        }
        space == 0
    }

    fn leave(&mut self, e: &Flow, n: u32, over: &mut Vec<Rect>) {
        let end = self.items.len() as u32;
        let all = over.pop().unwrap_or_default();
        let it = &mut self.items[n as usize];
        it.end = end;
        let (id, layer, ink, parent, rect) = (it.id, it.layer, it.ink, it.parent, it.rect);
        let is_box = matches!(it.body, Body::Box);
        let (clipped, space) = (it.inner_clip != it.clip, it.space);
        let port = self.clips[it.inner_clip as usize].rect;
        let padding = it.padding;
        let mut out = if !clipped {
            all
        } else if self.scrollers.contains_key(&id) {
            rect
        } else {
            // It can cut further out than its edge.
            rect.union(&all.intersect(&port))
        };
        if is_box && let Some(sc) = self.scrollers.get_mut(&id) {
            let p = sc.port;
            sc.content = Size {
                width: (all.right() - p.x).max(p.width),
                height: (all.bottom() - p.y).max(p.height),
            };
            // The padding also goes at the end of what is inside.
            if all.bottom() > p.bottom() {
                sc.content.height += padding[BOTTOM];
            }
            if all.right() > p.right() {
                sc.content.width += padding[RIGHT];
            }
        }
        if n == 0 {
            self.page = Size {
                width: all.right().max(e.viewport.width),
                height: all.bottom().max(e.viewport.height),
            };
            return;
        }
        if is_box
            && let Moves::Transform(t) = self.spaces[space as usize].kind
            && e.style(id).is_transformed()
        {
            out = t.apply_rect(out);
        }
        // What stays with the window does not make the page longer.
        if !self.with_window(space)
            && let Some(o) = over.last_mut()
            && !out.is_empty()
        {
            *o = o.union(&out);
        }
        if !layer {
            let up = &mut self.items[parent as usize];
            if up.inner_clip == up.clip {
                up.ink = up.ink.union(&ink);
            }
        }
    }

    /// Puts each layer in the closest context that has it inside in the document, that is not always the one that
    /// places it.
    fn sort_layers(&mut self, e: &Flow) {
        let mut context: HashMap<BoxId, u32> = HashMap::new();
        for (n, l) in self.layers.iter().enumerate() {
            if l.context {
                context
                    .entry(self.items[l.item as usize].id)
                    .or_insert(n as u32);
            }
        }
        // By box: parents always come before.
        let mut of = vec![0u32; e.tree.boxes.len()];
        for (n, b) in e.tree.boxes.iter().enumerate() {
            let up = b.parent.map_or(0, |p| of[p.index()]);
            of[n] = context.get(&BoxId(n as u32)).copied().unwrap_or(up);
        }
        for n in 1..self.layers.len() {
            let id = self.layers[n].of;
            let up = e.get(id).parent.map_or(0, |p| of[p.index()]);
            self.layers[up as usize].children.push(n as u32);
        }
        let rank = ranks(e.tree);
        let keys: Vec<(i32, u32, u32)> = self
            .layers
            .iter()
            .map(|l| (l.z, rank[l.of.index()], l.item))
            .collect();
        for l in &mut self.layers {
            l.children.sort_by_key(|c| keys[*c as usize]);
        }
    }

    /// Where each space is with this scroll.
    pub fn now(&self, tree: &Tree, scroll: &Scroll, viewport: Size) -> Vec<Now> {
        let mut out: Vec<Now> = Vec::with_capacity(self.spaces.len());
        for s in &self.spaces {
            let mut o = out
                .get(s.parent as usize)
                .map_or(Point::default(), |p| p.offset);
            match s.kind {
                Moves::View | Moves::Transform(_) => {}
                Moves::Page => {
                    let p = self.held(scroll.page, viewport, self.page);
                    o = Point { x: -p.x, y: -p.y };
                }
                Moves::Scroll(b) => {
                    let p = self.scrolled(tree, scroll, b);
                    o = Point {
                        x: o.x - p.x,
                        y: o.y - p.y,
                    };
                }
                Moves::Sticky { item, scroller } => {
                    let d = self.sticky(tree, scroll, viewport, item, scroller, o, &out);
                    o = Point {
                        x: o.x + d.x,
                        y: o.y + d.y,
                    };
                }
            }
            out.push(Now { offset: o });
        }
        out
    }

    fn held(&self, p: Point, seen: Size, all: Size) -> Point {
        Point {
            x: p.x.clamp(0.0, (all.width - seen.width).max(0.0)),
            y: p.y.clamp(0.0, (all.height - seen.height).max(0.0)),
        }
    }

    pub fn scrolled(&self, tree: &Tree, scroll: &Scroll, id: BoxId) -> Point {
        let (Some(n), Some(s)) = (tree.get(id).node, self.scrollers.get(&id)) else {
            return Point::default();
        };
        let p = scroll.nodes.get(&n).copied().unwrap_or_default();
        let seen = Size {
            width: s.port.width,
            height: s.port.height,
        };
        self.held(p, seen, s.content)
    }

    #[allow(clippy::too_many_arguments)]
    fn sticky(
        &self,
        tree: &Tree,
        scroll: &Scroll,
        viewport: Size,
        item: u32,
        scroller: Option<BoxId>,
        base: Point,
        now: &[Now],
    ) -> Point {
        let it = &self.items[item as usize];
        let s = &tree.get(it.id).style;
        let _ = scroll;
        let port = match scroller.and_then(|b| self.scrollers.get(&b)) {
            Some(c) => {
                let sp = self.items[c.item as usize].space;
                let o = now.get(sp as usize).copied().unwrap_or_default().offset;
                c.port.moved(o.x, o.y)
            }
            None => Rect::new(0.0, 0.0, viewport.width, viewport.height),
        };
        let here = it.rect.moved(base.x, base.y);
        // It does not leave the box that contains it: for the cells and rows, the table and not their row.
        let mut up = &self.items[it.parent as usize];
        if matches!(
            tree.get(it.id).kind,
            Kind::Cell | Kind::Row | Kind::RowGroup
        ) {
            while matches!(tree.get(up.id).kind, Kind::Row | Kind::RowGroup) {
                up = &self.items[up.parent as usize];
            }
        }
        let room = shrunk(shrunk(up.rect, &up.border), &up.padding).moved(base.x, base.y);
        let l = &s.layout;
        let m = &l.margin;
        let axis = |start: Option<f32>,
                    end: Option<f32>,
                    port: (f32, f32),
                    at: (f32, f32),
                    room: (f32, f32)| {
            let mut d = 0.0f32;
            if let Some(e) = end {
                d = d.min(port.1 - e - at.1).max(room.0 - at.0).min(0.0);
            }
            if let Some(s) = start {
                let want = port.0 + s - at.0;
                if want > d {
                    d = want.min((room.1 - at.1).max(0.0)).max(d);
                }
            }
            d
        };
        let v = |o: &lb_css::style::LengthOrAuto, b: f32| o.resolve(b);
        Point {
            x: axis(
                v(&l.inset.left, port.width),
                v(&l.inset.right, port.width),
                (port.x, port.right()),
                (here.x, here.right()),
                (room.x, room.right() - v(&m.right, 0.0).unwrap_or(0.0)),
            ),
            y: axis(
                v(&l.inset.top, port.height),
                v(&l.inset.bottom, port.height),
                (port.y, port.bottom()),
                (here.y, here.bottom()),
                (room.y, room.bottom() - v(&m.bottom, 0.0).unwrap_or(0.0)),
            ),
        }
    }

    /// The content of a box, without border and padding.
    pub fn content(&self, item: &Placed) -> Rect {
        let i = [TOP, RIGHT, BOTTOM, LEFT].map(|n| item.border[n] + item.padding[n]);
        shrunk(item.rect, &i)
    }
}

/// The order of the document changed by `order`.
fn ranks(tree: &Tree) -> Vec<u32> {
    let n = tree.boxes.len();
    let mut rank: Vec<u32> = (0..n as u32).collect();
    let order = |id: &BoxId| tree.get(*id).style.flex.order;
    let changed = |b: &LayoutBox| {
        matches!(b.kind, Kind::Flex | Kind::Grid) && b.children.iter().any(|k| order(k) != 0)
    };
    if !tree.boxes.iter().any(changed) {
        return rank;
    }
    // Where what is inside each one ends.
    let mut end: Vec<usize> = (1..=n).collect();
    for i in (0..n).rev() {
        if let Some(p) = tree.boxes[i].parent {
            end[p.index()] = end[p.index()].max(end[i]);
        }
    }
    for b in tree.boxes.iter().filter(|b| changed(b)) {
        let Some(mut next) = b.children.iter().map(|k| rank[k.index()]).min() else {
            continue;
        };
        let mut list = b.children.clone();
        list.sort_by_key(order);
        for k in list {
            let was = rank[k.index()];
            for r in &mut rank[k.index()..end[k.index()]] {
                *r = *r - was + next;
            }
            next += (end[k.index()] - k.index()) as u32;
        }
    }
    rank
}
