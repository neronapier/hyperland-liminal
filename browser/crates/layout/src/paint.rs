//! The order in which things are painted (CSS 2, appendix E), and what each one is. Looking for what is under a point
//! is the same traversal without drawing.
use crate::{
    Layout, Marks, Scroll, TextPosition,
    background::{self, Edged, col},
    flow::Edges,
    fragment::{Body, TextPiece},
    place::{Moves, Now, Placed, radii, shrunk},
    tree::{BoxId, Kind, Replaced},
};
use lb_css::{
    ComputedStyle,
    style::{
        BackgroundBox, BorderStyle, DecorationStyle, DecorationThickness, Image, OutlineStyle,
        PointerEvents, Visibility,
    },
};
use lb_gfx::{Color, Corners, Glyph, Item, Paint, Path, Point, Rect, Stroke, Transform};
use std::sync::Arc;

/// Behind the pages that ask for their dark version.
const DARK: Color = Color {
    r: 0.07,
    g: 0.07,
    b: 0.07,
    a: 1.0,
};

enum Work {
    Layer(u32),
    /// What is inside of a box that paints as one piece, and itself if it is not a layer.
    Content {
        item: u32,
        layer: Option<u32>,
    },
    Box(u32),
    Inline(u32),
    Outline(u32),
    /// The end of a group: how many clips there were, and how many `Pop` it needs.
    Close {
        base: usize,
        pops: usize,
        start: usize,
        plane: bool,
        /// What has a mask that goes over the group.
        mask: Option<u32>,
        /// The last thing opened is only for its filters: the mask comes after them.
        apart: bool,
        /// A filter can draw without anything inside.
        keep: bool,
    },
}

pub struct Painter<'a> {
    l: &'a Layout,
    now: Vec<Now>,
    marks: Option<&'a Marks>,
    pub out: Vec<Item>,
    /// The clips that are on now, and which of them belong to an outer plane.
    clips: Vec<u32>,
    base: usize,
    /// What is seen of each plane, from the inside.
    seen: Vec<Rect>,
    /// The point that is looked for, in each plane.
    point: Vec<Point>,
    pub found: Option<u32>,
    hitting: bool,
}

pub fn visible(s: &ComputedStyle) -> bool {
    s.text.visibility == Visibility::Visible
}

impl<'a> Painter<'a> {
    pub fn new(l: &'a Layout, scroll: &Scroll, marks: Option<&'a Marks>) -> Self {
        // It is not known what is going to be seen of a drawing.
        let seen = if l.is_part {
            Rect::new(-1e6, -1e6, 2e6, 2e6)
        } else {
            Rect::new(0.0, 0.0, l.viewport.width, l.viewport.height)
        };
        Self {
            l,
            now: l.scene.now(&l.tree, scroll, l.viewport),
            marks,
            out: vec![],
            clips: vec![],
            base: 0,
            seen: vec![seen],
            point: vec![],
            found: None,
            hitting: false,
        }
    }

    fn view(&self) -> Rect {
        self.seen.last().copied().unwrap_or_default()
    }

    fn offset(&self, space: u32) -> Point {
        self.now
            .get(space as usize)
            .copied()
            .unwrap_or_default()
            .offset
    }

    fn rect(&self, it: &Placed) -> Rect {
        let o = self.offset(it.space);
        it.rect.moved(o.x, o.y)
    }

    fn style(&self, id: BoxId) -> &'a ComputedStyle {
        &self.l.tree.get(id).style
    }

    /// The deepest thing at that point of the window.
    pub fn find(mut self, at: Point) -> Option<u32> {
        self.hitting = true;
        self.seen = vec![Rect::new(at.x - 0.5, at.y - 0.5, 1.0, 1.0)];
        self.point = vec![at];
        self.run();
        self.found
    }

    pub fn run(&mut self) {
        if self.l.scene.items.is_empty() {
            return;
        }
        if !self.hitting && !self.l.is_part {
            self.canvas();
        }
        let mut work = vec![Work::Layer(0)];
        while let Some(w) = work.pop() {
            match w {
                Work::Layer(n) => self.layer(n, &mut work),
                Work::Content { item, layer } => self.content(item, layer, &mut work),
                Work::Box(n) => self.boxed(n),
                Work::Inline(n) => self.inline(n),
                Work::Outline(n) => self.outline(n),
                Work::Close {
                    base,
                    pops,
                    start,
                    plane,
                    mask,
                    apart,
                    keep,
                } => {
                    self.clip_to(self.base);
                    self.base = base;
                    let mut pops = pops;
                    if apart && (keep || self.out.len() > start) {
                        self.out.push(Item::Pop);
                        pops -= 1;
                    }
                    if let Some(n) = mask.filter(|_| keep || self.out.len() > start) {
                        self.mask(n);
                    }
                    if self.out.len() == start && !keep {
                        // Nothing was seen: neither is the group needed.
                        self.out.truncate(start - pops);
                    } else {
                        self.out.extend((0..pops).map(|_| Item::Pop));
                    }
                    if plane {
                        self.seen.pop();
                        if self.hitting {
                            self.point.pop();
                        }
                    }
                }
            }
        }
        self.base = 0;
        self.clip_to(0);
    }

    fn clip_to(&mut self, len: usize) {
        while self.clips.len() > len {
            self.clips.pop();
            if !self.hitting {
                self.out.push(Item::Pop);
            }
        }
    }

    /// Leaves on the clips of this one and those outside of it.
    fn set_clip(&mut self, target: u32) {
        let scene = &self.l.scene;
        let mut new = vec![];
        let mut at = target;
        let keep = loop {
            if at == 0 {
                break self.base;
            }
            if let Some(i) = self.clips.iter().rposition(|c| *c == at) {
                break (i + 1).max(self.base);
            }
            new.push(at);
            at = scene.clips[at as usize].parent;
        };
        self.clip_to(keep);
        for c in new.into_iter().rev() {
            self.clips.push(c);
            if !self.hitting {
                let k = &scene.clips[c as usize];
                let o = self.offset(k.space);
                self.out.push(Item::PushClip {
                    rect: k.rect.moved(o.x, o.y),
                    corners: k.corners,
                });
            }
        }
    }

    /// If the point that is looked for is in that rectangle and is not cut.
    fn touches(&self, it: &Placed, r: Rect, corners: Corners) -> bool {
        let Some(p) = self.point.last().copied() else {
            return false;
        };
        if !inside(p, r, corners) {
            return false;
        }
        let mut c = it.clip;
        while c != 0 {
            let k = &self.l.scene.clips[c as usize];
            // Those outside of this plane were already looked at when entering it.
            if self.clips[..self.base].contains(&c) {
                break;
            }
            let o = self.offset(k.space);
            if !inside(p, k.rect.moved(o.x, o.y), k.corners) {
                return false;
            }
            c = k.parent;
        }
        true
    }

    fn layer(&mut self, n: u32, work: &mut Vec<Work>) {
        let scene = &self.l.scene;
        let layer = &scene.layers[n as usize];
        let it = &scene.items[layer.item as usize];
        if matches!(it.body, Body::Collapsed(_)) {
            // What its table has is already done.
            work.push(Work::Content {
                item: layer.item,
                layer: None,
            });
            return;
        }
        let s = self.style(it.id);
        let e = &s.effects;
        let transformed = match scene.spaces[it.space as usize].kind {
            Moves::Transform(t) if s.is_transformed() => Some(t),
            _ => None,
        };
        let edged = self.edged(it);
        let clip_path = background::clip_shape(s, &edged).or_else(|| {
            let (p, rule) = self.l.cuts.get(&it.id)?;
            let to = Transform::translate(edged.rect.x, edged.rect.y);
            Some((p.transformed(&to), *rule))
        });
        let masked = !self.hitting
            && (e.mask.border.source != Image::None
                || e.mask.images.iter().any(|i| *i != Image::None));
        let grouped = e.opacity < 1.0
            || !e.filter.is_empty()
            || masked
            || !e.backdrop_filter.is_empty()
            || e.blend != lb_css::style::BlendMode::Normal
            || e.isolation == lb_css::style::Isolation::Isolate;
        if (e.opacity <= 0.0 && !self.hitting) || scene.turned.contains(&layer.item) {
            return;
        }
        if transformed.is_some() || clip_path.is_some() || grouped {
            let graph = |k: usize, _: &lb_css::Url| {
                let g = self.l.graphs.get(&(it.id, k))?;
                let to = Transform::translate(edged.rect.x, edged.rect.y);
                Some(g.moved(1.0, &to))
            };
            let mut filters = background::filters(&e.filter, s, &graph);
            let behind =
                background::filters(&e.backdrop_filter, s, &|k, u| graph(k + crate::BEHIND, u));
            // What is seen through something inside ends here.
            let alone = !self.hitting
                && (clip_path.is_some() || !e.backdrop_filter.is_empty())
                && filters.is_empty()
                && self.sees_through(layer.item);
            if alone {
                filters.push(lb_gfx::Filter::Matrix(background::SAME));
            }
            let base = self.base;
            if !self.hitting && !behind.is_empty() && transformed.is_none() {
                self.set_clip(it.clip);
                self.backdrop(
                    &edged,
                    clip_path.as_ref(),
                    Transform::default(),
                    e.opacity,
                    &behind,
                );
            }
            // Nothing can get out of a filter, and the clips come after it.
            let filtered = !e.filter.is_empty();
            if transformed.is_some() || clip_path.is_some() || filtered {
                self.set_clip(it.clip);
                self.base = self.clips.len();
            } else {
                // Something inside can escape from the clips of this one.
                self.clip_to(self.base);
            }
            let mut t = Transform::default();
            if let Some(m) = transformed {
                let o = self.offset(it.space);
                t = Transform::translate(o.x, o.y)
                    .over(&m)
                    .over(&Transform::translate(-o.x, -o.y));
                let Some(back) = t.invert() else {
                    self.base = base;
                    return;
                };
                let seen = back.apply_rect(self.view());
                self.seen.push(seen);
                if let Some(p) = self.point.last().copied() {
                    if !self.passes(it.clip, p) {
                        self.seen.pop();
                        self.base = base;
                        return;
                    }
                    self.point.push(back.apply(p));
                }
            }
            if !self.hitting && !behind.is_empty() && transformed.is_some() {
                self.backdrop(&edged, clip_path.as_ref(), t, e.opacity, &behind);
            }
            let keep = !self.hitting
                && filters
                    .iter()
                    .any(|f| matches!(f, lb_gfx::Filter::Graph(_)));
            let mut pops = 0;
            // First the filters, then the clip, the mask and the opacity.
            let apart = !self.hitting && !filters.is_empty() && (clip_path.is_some() || masked);
            if !self.hitting {
                if transformed.is_some() || grouped {
                    self.out.push(Item::PushLayer {
                        opacity: e.opacity.clamp(0.0, 1.0),
                        transform: t,
                        blend: background::blend(e.blend),
                        filters: if apart {
                            vec![]
                        } else {
                            std::mem::take(&mut filters)
                        },
                    });
                    pops += 1;
                }
                if let Some((path, even_odd)) = clip_path {
                    self.out.push(Item::PushClipPath {
                        path: Arc::new(path),
                        even_odd,
                    });
                    pops += 1;
                }
                if apart {
                    self.out.push(Item::PushLayer {
                        opacity: 1.0,
                        transform: Transform::default(),
                        blend: lb_gfx::Blend::Normal,
                        filters,
                    });
                    pops += 1;
                }
            }
            work.push(Work::Close {
                base,
                pops,
                start: self.out.len(),
                plane: transformed.is_some(),
                mask: masked.then_some(layer.item),
                apart,
                keep,
            });
        }
        work.push(Work::Content {
            item: layer.item,
            layer: layer.context.then_some(n),
        });
    }

    fn sees_through(&self, n: u32) -> bool {
        let scene = &self.l.scene;
        if !self.l.see_through {
            return false;
        }
        let inside = &scene.items[n as usize + 1..scene.items[n as usize].end as usize];
        (inside.iter()).any(|i| i.layer && !self.style(i.id).effects.backdrop_filter.is_empty())
    }

    fn backdrop(
        &mut self,
        edged: &Edged,
        cut: Option<&(Path, bool)>,
        t: Transform,
        opacity: f32,
        filters: &[lb_gfx::Filter],
    ) {
        if let Some((path, even_odd)) = cut {
            self.out.push(Item::PushClipPath {
                path: Arc::new(path.transformed(&t)),
                even_odd: *even_odd,
            });
        }
        self.out.push(Item::Backdrop {
            rect: edged.rect,
            corners: edged.corners,
            transform: t,
            opacity: opacity.clamp(0.0, 1.0),
            filters: filters.to_vec(),
        });
        if cut.is_some() {
            self.out.push(Item::Pop);
        }
    }

    fn mask(&mut self, n: u32) {
        let it = &self.l.scene.items[n as usize];
        let s = self.style(it.id);
        let edged = self.edged(it);
        let own = |k: usize| self.l.masks.get(&(it.id, k)).cloned();
        let find = |i: &Image| self.l.find(s, i);
        // And something more, that a filter could bring in.
        let all = self.view().grown([200.0; 4]).union(&edged.rect);
        background::masks(&mut self.out, s, &edged, all, &own, &find);
    }

    fn passes(&self, mut c: u32, p: Point) -> bool {
        while c != 0 {
            let k = &self.l.scene.clips[c as usize];
            if self.clips[..self.base.min(self.clips.len())].contains(&c) {
                // Its own plane was already looked at.
                let o = self.offset(k.space);
                if self.point.len() == 1 && !inside(p, k.rect.moved(o.x, o.y), k.corners) {
                    return false;
                }
            }
            c = k.parent;
        }
        true
    }

    fn content(&mut self, root: u32, layer: Option<u32>, work: &mut Vec<Work>) {
        let scene = &self.l.scene;
        let view = self.view();
        let (mut blocks, mut floats, mut inline, mut lines) = (vec![], vec![], vec![], vec![]);
        let first = &scene.items[root as usize];
        let mut n = root;
        while n < first.end {
            let it = &scene.items[n as usize];
            if n != root {
                if it.layer {
                    n = it.end;
                    continue;
                }
                let o = self.offset(it.space);
                if it.ink.moved(o.x, o.y).intersect(&view).is_empty() {
                    n = it.end;
                    continue;
                }
            }
            match &it.body {
                Body::Box => {
                    let b = self.l.tree.get(it.id);
                    if n != root {
                        let part = matches!(
                            b.kind,
                            Kind::Row
                                | Kind::RowGroup
                                | Kind::Cell
                                | Kind::Caption
                                | Kind::Column
                                | Kind::ColumnGroup
                        );
                        let in_flex = b.parent.is_some_and(|p| {
                            matches!(self.l.tree.get(p).kind, Kind::Flex | Kind::Grid)
                        });
                        let atomic = b.style.layout.display.is_inline() || in_flex;
                        if b.is_float() {
                            floats.push(Work::Content {
                                item: n,
                                layer: None,
                            });
                            n = it.end;
                            continue;
                        }
                        if atomic && !part {
                            inline.push(Work::Content {
                                item: n,
                                layer: None,
                            });
                            n = it.end;
                            continue;
                        }
                        blocks.push(Work::Box(n));
                    }
                    if b.style.border.outline_style != OutlineStyle::None {
                        lines.push(Work::Outline(n));
                    }
                }
                Body::Inline { .. } => {
                    inline.push(Work::Inline(n));
                    if self.style(it.id).border.outline_style != OutlineStyle::None {
                        lines.push(Work::Outline(n));
                    }
                }
                Body::Text(_) => inline.push(Work::Inline(n)),
                Body::Collapsed(_) => blocks.push(Work::Inline(n)),
                Body::Line => {}
            }
            n += 1;
        }
        let empty = vec![];
        let children = layer.map_or(&empty, |l| &scene.layers[l as usize].children);
        let split = children.partition_point(|c| scene.layers[*c as usize].z < 0);
        work.extend(lines.into_iter().rev());
        work.extend(children[split..].iter().rev().map(|c| Work::Layer(*c)));
        work.extend(inline.into_iter().rev());
        work.extend(floats.into_iter().rev());
        work.extend(blocks.into_iter().rev());
        work.extend(children[..split].iter().rev().map(|c| Work::Layer(*c)));
        if matches!(first.body, Body::Box) {
            work.push(Work::Box(root));
        }
    }

    pub fn edged(&self, it: &Placed) -> Edged {
        let rect = self.rect(it);
        let mut corners = radii(self.style(it.id), rect);
        if let Body::Inline { first, last } = it.body {
            // The cut sides of an inline are straight.
            let rtl = crate::flow::is_rtl(self.style(it.id));
            let (l, r) = if rtl { (last, first) } else { (first, last) };
            if !l {
                (corners.0[0], corners.0[3]) = Default::default();
            }
            if !r {
                (corners.0[1], corners.0[2]) = Default::default();
            }
        }
        Edged {
            rect,
            corners,
            border: it.border,
            padding: it.padding,
            whole: self.whole(it, rect),
            view: None,
        }
    }

    fn whole(&self, it: &Placed, rect: Rect) -> Option<(Rect, Edges, Edges)> {
        let Body::Inline { first, last } = it.body else {
            return None;
        };
        let s = self.style(it.id);
        let masked = s.effects.mask.images.iter().any(|i| *i != Image::None);
        if first && last || s.background.layers().next().is_none() && !masked {
            return None;
        }
        let list = self.l.scene.of_box.get(&it.id)?;
        let items = || list.iter().map(|n| &self.l.scene.items[*n as usize]);
        let total: f32 = items().map(|i| i.rect.width).sum();
        let mut before: f32 = items()
            .take_while(|i| !std::ptr::eq(*i, it))
            .map(|i| i.rect.width)
            .sum();
        if crate::flow::is_rtl(s) {
            before = total - before - rect.width;
        }
        // Each side is in the piece that has it.
        let widest = |of: fn(&Placed) -> Edges| {
            items().fold([0.0; 4], |a: Edges, i| {
                let b = of(i);
                [0, 1, 2, 3].map(|n| a[n].max(b[n]))
            })
        };
        let area = Rect::new(rect.x - before, rect.y, total, rect.height);
        Some((area, widest(|i| i.border), widest(|i| i.padding)))
    }

    fn hit(&mut self, n: u32, it: &Placed) {
        let s = self.style(it.id);
        if s.text.pointer_events == PointerEvents::None || !visible(s) {
            return;
        }
        let (r, c) = if matches!(it.body, Body::Text(_)) {
            (self.rect(it), Corners::default())
        } else {
            let e = self.edged(it);
            (e.rect, e.corners)
        };
        if self.touches(it, r, c) {
            self.found = Some(n);
        }
    }

    /// The background of the page covers all of the window, whatever the size of the box that says it.
    fn canvas(&mut self) {
        let v = self.view();
        let root = self.l.tree.get(BoxId::ROOT).children.first();
        let dark = root.is_some_and(|b| self.style(*b).text.dark);
        self.out.push(Item::Fill {
            rect: v,
            corners: Corners::default(),
            paint: Paint::Solid(if dark { DARK } else { Color::WHITE }),
        });
        let Some(id) = self.l.canvas else { return };
        let s = self.style(id);
        let color = col(s.background_color());
        if color.a > 0.0 {
            self.out.push(Item::Fill {
                rect: v,
                corners: Corners::default(),
                paint: Paint::Solid(color),
            });
        }
        // The images are placed with respect to the root.
        let Some(root) = self
            .l
            .scene
            .items
            .iter()
            .find(|i| i.parent == 0 && matches!(i.body, Body::Box) && i.id != BoxId::ROOT)
        else {
            return;
        };
        let find = |i: &Image| self.l.find(s, i);
        let origin = self.edged(root);
        let mut out = vec![];
        for l in s.background.layers().rev() {
            // Cut by the window and not by the box.
            let mut l = l;
            let (area, _) = origin.area(l.origin);
            l.clip = BackgroundBox::BorderBox;
            l.origin = BackgroundBox::PaddingBox;
            let edged = Edged {
                rect: v,
                corners: Corners::default(),
                border: [
                    area.y - v.y,
                    v.right() - area.right(),
                    v.bottom() - area.bottom(),
                    area.x - v.x,
                ],
                padding: [0.0; 4],
                whole: None,
                view: None,
            };
            background::image_layer(&mut out, s, &edged, &l, &find, v);
        }
        self.out.append(&mut out);
    }

    fn boxed(&mut self, n: u32) {
        let l = self.l;
        let it = &l.scene.items[n as usize];
        if self.hitting {
            self.hit(n, it);
            return;
        }
        let b = l.tree.get(it.id);
        let s = &*b.style;
        if !visible(s) || n == 0 {
            return;
        }
        let e = self.edged(it);
        let o = self.offset(it.space);
        if it.ink.moved(o.x, o.y).intersect(&self.view()).is_empty() {
            return;
        }
        let mut out = vec![];
        let hidden = b.kind == Kind::Cell
            && s.text.empty_cells == lb_css::style::EmptyCells::Hide
            && s.text.border_collapse == lb_css::style::BorderCollapse::Separate
            && b.children.is_empty()
            && b.inline.as_ref().is_none_or(|i| !i.has_content);
        if matches!(
            b.kind,
            Kind::Row | Kind::RowGroup | Kind::Column | Kind::ColumnGroup
        ) {
            self.behind_cells(&mut out, n, s, &e);
        } else if !hidden {
            background::shadows(&mut out, s, &e, false);
            if Some(it.id) != l.canvas {
                self.background(&mut out, n, s, &e);
            }
            background::shadows(&mut out, s, &e, true);
            let joined = matches!(b.kind, Kind::Cell | Kind::Table)
                && s.text.border_collapse == lb_css::style::BorderCollapse::Collapse;
            if !joined {
                background::border(&mut out, s, &e, &|i| l.find(s, i));
            }
        }
        if let Kind::Replaced(kind) = b.kind {
            let area = {
                let inner = [0, 1, 2, 3].map(|i| it.border[i] + it.padding[i]);
                shrunk(e.rect, &inner)
            };
            self.replaced(&mut out, it, kind, s, area, &e);
        }
        if !b.is_replaced()
            && let Some(f) = l.fields.get(&it.id)
        {
            f.draw(&mut out, s, e.rect, &e);
        }
        if let Some(rules) = l.rules.get(&it.id) {
            for r in rules {
                let r = r.moved(e.rect.x, e.rect.y);
                rule(
                    &mut out,
                    s.layout.columns.rule_style,
                    col(s.column_rule_color()),
                    r,
                );
            }
        }
        if !out.is_empty() {
            self.set_clip(it.clip);
            self.out.append(&mut out);
        }
    }

    /// The background of rows and columns is only seen in their cells, and not in the space between them.
    fn behind_cells(&self, out: &mut Vec<Item>, n: u32, s: &ComputedStyle, e: &Edged) {
        if s.background_color().a <= 0.0 && s.background.layers().next().is_none() {
            return;
        }
        let all = &self.l.scene.items;
        let kind = |i: &Placed| self.l.tree.get(i.id).kind;
        let is_cell = |i: &&Placed| matches!(i.body, Body::Box) && kind(i) == Kind::Cell;
        let it = &all[n as usize];
        let column = matches!(kind(it), Kind::Column | Kind::ColumnGroup);
        let range = if column {
            let table = &all[it.parent as usize];
            n as usize..table.end as usize
        } else {
            n as usize..it.end as usize
        };
        let gap = &s.text.border_spacing;
        let joined = s.text.border_collapse == lb_css::style::BorderCollapse::Collapse
            || (gap.0.is_zero() && gap.1.is_zero());
        if joined && !column {
            self.background(out, n, s, e);
            return;
        }
        for c in all[range].iter().filter(is_cell) {
            // Those of a table inside of a cell are not its own.
            let row = &all[c.parent as usize];
            let above = &all[row.parent as usize];
            let mine = if column {
                let middle = c.rect.x + 0.5;
                (row.parent == it.parent || above.parent == it.parent)
                    && middle >= it.rect.x
                    && middle < it.rect.right()
            } else {
                c.parent == n || row.parent == n
            };
            if !mine {
                continue;
            }
            let o = self.offset(c.space);
            out.push(Item::PushClip {
                rect: c.rect.moved(o.x, o.y),
                corners: Corners::default(),
            });
            self.background(out, n, s, e);
            out.push(Item::Pop);
        }
    }

    fn background(&self, out: &mut Vec<Item>, n: u32, s: &ComputedStyle, e: &Edged) {
        let window = Rect::new(0.0, 0.0, self.l.viewport.width, self.l.viewport.height);
        let find = |i: &Image| self.l.find(s, i);
        if !s.background.clip.contains(&BackgroundBox::Text) {
            background::background(out, s, e, &find, window, true);
            return;
        }
        // Seen through the letters: each one is filled with the background.
        let mut path = vec![];
        let it = &self.l.scene.items[n as usize];
        for k in &self.l.scene.items[n as usize..it.end as usize] {
            if let Body::Text(t) = &k.body {
                self.glyphs(k, t, |face, size, glyphs| path.push((face, size, glyphs)));
            }
        }
        let mut paints: Vec<Paint> = vec![];
        let c = col(s.background_color());
        if c.a > 0.0 {
            paints.push(Paint::Solid(c));
        }
        let mut layers = vec![];
        for l in s.background.layers().rev() {
            let mut l = l;
            l.clip = BackgroundBox::BorderBox;
            background::image_layer(&mut layers, s, e, &l, &find, window);
        }
        paints.extend(layers.into_iter().filter_map(|i| match i {
            Item::Fill { paint, .. } => Some(paint),
            _ => None,
        }));
        for paint in paints {
            for (face, size, glyphs) in &path {
                out.push(Item::Glyphs {
                    face: face.clone(),
                    size: *size,
                    paint: paint.clone(),
                    glyphs: glyphs.clone(),
                });
            }
        }
    }

    fn replaced(
        &self,
        out: &mut Vec<Item>,
        it: &Placed,
        kind: Replaced,
        s: &ComputedStyle,
        area: Rect,
        e: &Edged,
    ) {
        match kind {
            Replaced::Image | Replaced::Generated | Replaced::Svg => {
                let Some(p) = self.l.pictures.get(&it.id) else {
                    return;
                };
                let r = if kind == Replaced::Svg {
                    area
                } else {
                    background::object_rect(s, area, p)
                };
                let sticks = r.x < area.x - 0.01
                    || r.y < area.y - 0.01
                    || r.right() > area.right() + 0.01
                    || r.bottom() > area.bottom() + 0.01;
                let round = !e.corners.is_square();
                let inner = [0, 1, 2, 3].map(|i| it.border[i] + it.padding[i]);
                let mut port = (area, e.corners.inset(inner));
                // Something of a style that asks for it can go out of its box.
                let l = &s.layout;
                let is = |o| l.overflow_x == o && l.overflow_y == o;
                let tag = self.l.tree.get(it.id).tag.as_deref();
                let own = kind == Replaced::Image && !matches!(tag, Some("object" | "embed"));
                let free = own && is(lb_css::style::Overflow::Visible);
                if own && is(lb_css::style::Overflow::Clip) {
                    let k = &self.l.scene.clips[it.inner_clip as usize];
                    let o = self.offset(k.space);
                    port = (k.rect.moved(o.x, o.y), k.corners);
                }
                let cut = (sticks || round) && !free;
                if cut {
                    out.push(Item::PushClip {
                        rect: port.0,
                        corners: port.1,
                    });
                }
                background::draw_picture(out, p, r, background::sampling(s));
                if let Some(m) = self.marks
                    && let Some(range) = m.selection
                {
                    let color = m.selection_color.unwrap_or(crate::SELECTION);
                    self.l.mark_parts(out, it.id, r, range, color);
                }
                if cut {
                    out.push(Item::Pop);
                }
            }
            Replaced::Frame => {
                let node = self.l.tree.get(it.id).node;
                if let Some(list) = node.and_then(|n| self.l.frames.get(&n))
                    && !area.is_empty()
                {
                    let size = crate::Size {
                        width: area.width,
                        height: area.height,
                    };
                    let p = crate::Picture {
                        content: crate::Content::Drawing(list.clone(), size),
                        width: None,
                        height: None,
                        ratio: None,
                        turn: 1,
                        stored: Arc::default(),
                    };
                    let round = !e.corners.is_square();
                    if round {
                        let inner = [0, 1, 2, 3].map(|i| it.border[i] + it.padding[i]);
                        out.push(Item::PushClip {
                            rect: area,
                            corners: e.corners.inset(inner),
                        });
                    }
                    background::draw_picture(out, &p, area, background::sampling(s));
                    if round {
                        out.push(Item::Pop);
                    }
                }
            }
            _ => {
                if let Some(f) = self.l.fields.get(&it.id) {
                    f.draw(out, s, area, e);
                }
            }
        }
    }

    fn outline(&mut self, n: u32) {
        if self.hitting {
            return;
        }
        let it = &self.l.scene.items[n as usize];
        let s = self.style(it.id);
        let b = &s.border;
        let w = b.outline_width.resolve(0.0);
        if w <= 0.0 || !visible(s) {
            return;
        }
        let e = self.edged(it);
        let by = b.outline_offset.resolve(0.0) + w;
        let rect = e.rect.grown([by; 4]);
        if rect.is_empty() {
            return;
        }
        let mut corners = e.corners;
        for c in &mut corners.0 {
            if c.0 > 0.0 && c.1 > 0.0 {
                *c = ((c.0 + by).max(0.0), (c.1 + by).max(0.0));
            }
        }
        let line = match b.outline_style {
            OutlineStyle::None => return,
            OutlineStyle::Auto | OutlineStyle::Solid => BorderStyle::Solid,
            OutlineStyle::Dotted => BorderStyle::Dotted,
            OutlineStyle::Dashed => BorderStyle::Dashed,
            OutlineStyle::Double => BorderStyle::Double,
            OutlineStyle::Groove => BorderStyle::Groove,
            OutlineStyle::Ridge => BorderStyle::Ridge,
            OutlineStyle::Inset => BorderStyle::Inset,
            OutlineStyle::Outset => BorderStyle::Outset,
        };
        self.set_clip(it.clip);
        self.out.push(Item::Border {
            rect,
            corners,
            widths: [w; 4],
            colors: [col(s.outline_color()); 4],
            styles: [background::line(line); 4],
        });
    }

    fn inline(&mut self, n: u32) {
        let l = self.l;
        let it = &l.scene.items[n as usize];
        if self.hitting {
            self.hit(n, it);
            return;
        }
        let s = self.style(it.id);
        let mut out = vec![];
        match &it.body {
            Body::Inline { .. } if visible(s) => {
                let e = self.edged(it);
                background::shadows(&mut out, s, &e, false);
                self.background(&mut out, n, s, &e);
                background::shadows(&mut out, s, &e, true);
                background::border(&mut out, s, &e, &|i| l.find(s, i));
            }
            Body::Text(t) => self.text(&mut out, it, t),
            Body::Collapsed(list) => {
                let o = self.rect(it);
                for (r, side, id) in &**list {
                    let s = self.style(*id);
                    let color = col(*s.border_colors().array()[*side]);
                    let style = *s.border.style.array()[*side];
                    rule(&mut out, style, color, r.moved(o.x, o.y));
                }
            }
            _ => {}
        }
        if !out.is_empty() {
            self.set_clip(it.clip);
            self.out.append(&mut out);
        }
    }

    /// The letters of a piece, by font.
    fn glyphs(
        &self,
        it: &Placed,
        t: &TextPiece,
        mut each: impl FnMut(Arc<lb_gfx::FontFace>, f32, Vec<Glyph>),
    ) {
        let r = self.rect(it);
        let Some(text) = self.l.text_of(t.owner) else {
            return;
        };
        let base = r.y + t.baseline;
        let tail = t.tail.as_ref().map_or(0.0, |t| t.width);
        let (from, to) = (t.range.start - t.base, t.range.end - t.base);
        let whole = from == 0 && t.range.len() >= t.shaped.runs.iter().map(|r| r.range.len()).sum();
        let before = if t.rtl {
            t.shaped.width - t.shaped.advance_to(to)
        } else {
            t.shaped.advance_to(from)
        };
        let mut x = r.x - before + if t.rtl { tail } else { 0.0 };
        for run in &t.shaped.runs {
            let mut list = Vec::with_capacity(run.glyphs.len());
            for g in &run.glyphs {
                let c = g.cluster as usize;
                if whole || (c >= from && c < to) {
                    list.push(Glyph {
                        id: g.id,
                        at: Point {
                            x: x + g.offset.0,
                            y: base + g.offset.1,
                        },
                    });
                    if t.stretch != 0.0
                        && matches!(text.as_bytes().get(t.base + c), Some(b' ' | 0xc2))
                        && text[t.base + c..].starts_with([' ', '\u{a0}'])
                    {
                        x += t.stretch;
                    }
                }
                x += g.advance;
            }
            if !list.is_empty() {
                each(run.font(), run.size, list);
            }
        }
        if let Some(shaped) = &t.tail {
            let mut x = if t.rtl { r.x } else { r.right() - tail };
            for run in &shaped.runs {
                let mut list = vec![];
                for g in &run.glyphs {
                    list.push(Glyph {
                        id: g.id,
                        at: Point {
                            x: x + g.offset.0,
                            y: base + g.offset.1,
                        },
                    });
                    x += g.advance;
                }
                each(run.font(), run.size, list);
            }
        }
    }

    fn text(&self, out: &mut Vec<Item>, it: &Placed, t: &TextPiece) {
        let s = match self.l.item_style(t) {
            Some(s) => s,
            None => self.style(it.id),
        };
        if !visible(s) {
            return;
        }
        let r = self.rect(it);
        let fill = col(s.color(&s.text.fill_color));
        let decorations = self.l.decorations.get(&it.id);
        let base = r.y + t.baseline;
        let mut lists = vec![];
        self.glyphs(it, t, |f, size, g| lists.push((f, size, g)));
        let draw = |out: &mut Vec<Item>, color: Color, by: Point, own: bool| {
            if let Some(d) = decorations {
                for d in d.iter().rev() {
                    self.decoration(out, d, r, base, by, (!own).then_some(color), false);
                }
            }
            if color.a > 0.0 {
                for (face, size, glyphs) in &lists {
                    let glyphs = if by == Point::default() {
                        glyphs.clone()
                    } else {
                        glyphs
                            .iter()
                            .map(|g| Glyph {
                                at: Point {
                                    x: g.at.x + by.x,
                                    y: g.at.y + by.y,
                                },
                                ..*g
                            })
                            .collect()
                    };
                    out.push(Item::Glyphs {
                        face: face.clone(),
                        size: *size,
                        paint: Paint::Solid(color),
                        glyphs,
                    });
                }
            }
            if let Some(d) = decorations {
                for d in d.iter().rev() {
                    self.decoration(out, d, r, base, by, (!own).then_some(color), true);
                }
            }
        };
        for sh in s.text.shadow.iter().rev() {
            let blur = sh.blur.resolve(0.0);
            let color = col(s.color(&sh.color));
            let by = Point {
                x: sh.x.resolve(0.0),
                y: sh.y.resolve(0.0),
            };
            if blur > 0.0 {
                out.push(Item::PushLayer {
                    opacity: 1.0,
                    transform: Transform::default(),
                    blend: lb_gfx::Blend::Normal,
                    filters: vec![lb_gfx::Filter::Blur(blur / 2.0)],
                });
            }
            draw(out, color, by, false);
            if blur > 0.0 {
                out.push(Item::Pop);
            }
        }
        if let Some(area) = self.selected(it, t) {
            let color = self
                .marks
                .and_then(|m| m.selection_color)
                .unwrap_or(crate::SELECTION);
            out.push(Item::Fill {
                rect: area,
                corners: Corners::default(),
                paint: Paint::Solid(color),
            });
        }
        draw(out, fill, Point::default(), true);
    }

    fn selected(&self, it: &Placed, t: &TextPiece) -> Option<Rect> {
        let (a, b) = self.marks?.selection?;
        let (from, to) = self.l.selected_range(t, a, b)?;
        Some(self.l.piece_rect(it, t, from, to, self.offset(it.space)))
    }

    #[allow(clippy::too_many_arguments)]
    fn decoration(
        &self,
        out: &mut Vec<Item>,
        d: &Decoration,
        r: Rect,
        base: f32,
        by: Point,
        color: Option<Color>,
        above: bool,
    ) {
        let s = self.style(d.id);
        let line = s.content.decoration.line;
        let color = color.unwrap_or_else(|| col(s.decoration_color()));
        let t = d.thickness;
        let mut one = |y: f32| {
            let y = (base + y - t / 2.0).round() + by.y;
            decoration_line(
                out,
                s.content.decoration.style,
                color,
                Rect::new(r.x + by.x, y, r.width, t),
            );
        };
        if above {
            if line.line_through {
                one(d.strike);
            }
            return;
        }
        if line.underline {
            one(d.underline);
        }
        if line.overline {
            one(d.over);
        }
    }

    /// The caret goes over everything, but is cut with its text.
    pub fn caret(&mut self, at: TextPosition) {
        let Some((n, r)) = self.l.caret_at(at) else {
            return;
        };
        let it = &self.l.scene.items[n as usize];
        let o = self.offset(it.inner_space);
        let s = self.style(it.id);
        let color = s
            .text
            .caret_color
            .as_ref()
            .map_or_else(|| s.text_color(), |c| s.color(c));
        self.set_clip(it.inner_clip);
        self.out.push(Item::Fill {
            rect: r.moved(o.x, o.y),
            corners: Corners::default(),
            paint: Paint::Solid(col(color)),
        });
        self.clip_to(0);
    }
}

/// A line under, over or through the text of all that is inside of a box.
pub struct Decoration {
    pub id: BoxId,
    pub thickness: f32,
    /// From the baseline to its middle, downwards.
    pub underline: f32,
    pub over: f32,
    pub strike: f32,
}

impl Decoration {
    pub fn new(id: BoxId, s: &ComputedStyle, m: &lb_text::Metrics) -> Self {
        let em = s.font.size;
        let own = match &s.content.decoration.thickness {
            DecorationThickness::Length(l) => l.resolve(em),
            DecorationThickness::FromFont => m.underline_thickness,
            DecorationThickness::Auto => (em / 16.0).max(m.underline_thickness.min(em / 12.0)),
        };
        let thickness = own.round().max(1.0);
        let underline = match &s.text.underline_offset {
            Some(l) => l.resolve(em) + thickness / 2.0,
            None if s.text.underline_position.under => m.descent,
            None => m.underline.max(thickness / 2.0 + 1.0),
        };
        Self {
            id,
            thickness,
            underline,
            over: -m.ascent,
            strike: -m.strike,
        }
    }
}

fn decoration_line(out: &mut Vec<Item>, how: DecorationStyle, color: Color, r: Rect) {
    if r.width <= 0.0 || color.a <= 0.0 {
        return;
    }
    let mut fill = |rect: Rect| {
        out.push(Item::Fill {
            rect,
            corners: Corners::default(),
            paint: Paint::Solid(color),
        });
    };
    match how {
        DecorationStyle::Solid => fill(r),
        DecorationStyle::Double => {
            fill(r);
            fill(r.moved(0.0, r.height * 2.0));
        }
        DecorationStyle::Dotted => rule(out, BorderStyle::Dotted, color, r),
        DecorationStyle::Dashed => rule(out, BorderStyle::Dashed, color, r),
        DecorationStyle::Wavy => {
            let (a, step) = (r.height * 1.5, r.height * 3.0 + 1.0);
            let y = r.y + r.height / 2.0;
            let mut p = Path::default();
            let mut x = (r.x / (step * 2.0)).floor() * step * 2.0;
            p.move_to(x, y);
            while x < r.right() {
                let k = step / 2.0;
                p.cubic_to(
                    Point { x: x + k, y: y - a },
                    Point { x: x + k, y: y + a },
                    Point { x: x + step, y },
                );
                x += step;
            }
            let stroke = Stroke {
                width: r.height,
                ..Stroke::default()
            };
            out.push(Item::PushClip {
                rect: Rect::new(r.x, y - a - r.height, r.width, (a + r.height) * 2.0),
                corners: Corners::default(),
            });
            out.push(background::path_item(p.stroke(&stroke, 1.0), color));
            out.push(Item::Pop);
        }
    }
}

/// A straight line as thick as the rectangle.
fn rule(out: &mut Vec<Item>, style: BorderStyle, color: Color, r: Rect) {
    let line = background::line(style);
    if line == lb_gfx::Line::None || color.a <= 0.0 || r.is_empty() {
        return;
    }
    let flat = r.width >= r.height;
    // As if it was the side of a box with nothing else.
    let widths: Edges = if flat {
        [r.height, 0.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 0.0, r.width]
    };
    out.push(Item::Border {
        rect: r,
        corners: Corners::default(),
        widths,
        colors: [color; 4],
        styles: [line; 4],
    });
}

pub fn inside(p: Point, r: Rect, c: Corners) -> bool {
    if !r.contains(p) {
        return false;
    }
    if c.is_square() {
        return true;
    }
    let near = [
        (r.x, r.y, 1.0, 1.0),
        (r.right(), r.y, -1.0, 1.0),
        (r.right(), r.bottom(), -1.0, -1.0),
        (r.x, r.bottom(), 1.0, -1.0),
    ];
    near.iter().zip(c.0).all(|((x, y, sx, sy), (rx, ry))| {
        let (dx, dy) = ((p.x - x) * sx, (p.y - y) * sy);
        if rx <= 0.0 || ry <= 0.0 || dx >= rx || dy >= ry {
            return true;
        }
        ((rx - dx) / rx).powi(2) + ((ry - dy) / ry).powi(2) <= 1.0
    })
}
