//! What is asked of a page already laid out: what is under a point, where something is, and the text.
use crate::{
    Hit, Layout, Metrics, Move, Scroll, Size, TextPosition,
    fragment::{Body, TextPiece},
    inline::{Inline, TextItem},
    paint::Painter,
    place::{Moves, Placed, shrunk},
    tree::{BoxId, Kind},
};
use lb_css::ComputedStyle;
use lb_dom::NodeId;
use lb_gfx::{Point, Rect};
use std::collections::HashSet;

impl Layout {
    fn inline_of(&self, owner: BoxId) -> Option<&Inline> {
        self.tree.boxes.get(owner.index())?.inline.as_deref()
    }
    pub(crate) fn text_of(&self, owner: BoxId) -> Option<&str> {
        Some(&self.inline_of(owner)?.text)
    }
    fn item_of(&self, t: &TextPiece) -> Option<&TextItem> {
        self.inline_of(t.owner)?.text_item(t.item)
    }
    pub(crate) fn item_style(&self, t: &TextPiece) -> Option<&ComputedStyle> {
        let inline = self.inline_of(t.owner)?;
        let s = &inline.text_item(t.item)?.style;
        Some(match &inline.first {
            Some(f) if t.first => f.of(s),
            _ => s,
        })
    }

    /// Without transformations.
    fn plain_rect(&self, now: &[crate::place::Now], it: &Placed) -> Rect {
        let o = now[it.space as usize].offset;
        it.rect.moved(o.x, o.y)
    }

    /// From the coordinates of a space to those of the window, through all the matrices around it.
    pub(crate) fn on_screen(&self, now: &[crate::place::Now], space: u32, r: Rect) -> Rect {
        let mut r = r;
        let mut at = space;
        while at != 0 {
            let s = &self.scene.spaces[at as usize];
            if let Moves::Transform(t) = s.kind {
                let o = now[at as usize].offset;
                r = t.apply_rect(r.moved(-o.x, -o.y)).moved(o.x, o.y);
            }
            at = s.parent;
        }
        r
    }

    /// The opposite, for a point.
    pub(crate) fn in_space(
        &self,
        now: &[crate::place::Now],
        space: u32,
        p: Point,
    ) -> Option<Point> {
        let mut around = vec![];
        let mut at = space;
        while at != 0 {
            let s = &self.scene.spaces[at as usize];
            if let Moves::Transform(t) = s.kind {
                around.push((t, now[at as usize].offset));
            }
            at = s.parent;
        }
        let mut p = p;
        for (t, o) in around.into_iter().rev() {
            let q = t.invert()?.apply(Point {
                x: p.x - o.x,
                y: p.y - o.y,
            });
            p = Point {
                x: q.x + o.x,
                y: q.y + o.y,
            };
        }
        Some(p)
    }

    fn items_of(&self, node: NodeId) -> &[u32] {
        self.tree
            .of(node)
            .and_then(|b| self.scene.of_box.get(&b))
            .map_or(&[], |v| v)
    }

    /// At a *view* point (`elementFromPoint`).
    pub fn hit(&self, scroll: &Scroll, at: Point) -> Option<Hit> {
        let n = Painter::new(self, scroll, None).find(at)?;
        let it = &self.scene.items[n as usize];
        if let Some(h) = self.hit_part(scroll, it.id, at) {
            return Some(h);
        }
        let text = match &it.body {
            Body::Text(t) => self.item_of(t).and_then(|t| t.node),
            _ => None,
        };
        let mut b = Some(it.id);
        while let Some(id) = b {
            let k = self.tree.get(id);
            if let Some(element) = k.node {
                return Some(Hit { element, text });
            }
            b = k.parent;
        }
        None
    }

    /// `getClientRects`, in *view* coordinates: one for each line in what is inline.
    pub fn rects(&self, scroll: &Scroll, node: NodeId) -> Vec<Rect> {
        let now = self.scene.now(&self.tree, scroll, self.viewport);
        let boxes: Vec<Rect> = self
            .items_of(node)
            .iter()
            .map(|n| {
                let it = &self.scene.items[*n as usize];
                self.on_screen(&now, it.space, self.plain_rect(&now, it))
            })
            .collect();
        if !boxes.is_empty() {
            return boxes;
        }
        if !self.tree.text_order.contains_key(&node) {
            return self.rects_in_parts(scroll, |l| l.rects(&Scroll::default(), node));
        }
        // The pieces of a text node.
        self.pieces(node)
            .map(|(it, _)| self.on_screen(&now, it.space, self.plain_rect(&now, it)))
            .collect()
    }

    fn pieces(&self, node: NodeId) -> impl Iterator<Item = (&Placed, &TextPiece)> {
        self.scene
            .items
            .iter()
            .filter_map(move |it| match &it.body {
                Body::Text(t) if self.item_of(t).is_some_and(|i| i.node == Some(node)) => {
                    Some((it, &**t))
                }
                _ => None,
            })
    }

    /// `getBoundingClientRect`. `None` if it has no box.
    pub fn bounding_rect(&self, scroll: &Scroll, node: NodeId) -> Option<Rect> {
        self.rects(scroll, node).into_iter().reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect::new(
                x,
                y,
                a.right().max(b.right()) - x,
                a.bottom().max(b.bottom()) - y,
            )
        })
    }

    /// Sizes for `offsetWidth`, `clientWidth`, `scrollWidth`… without transformations.
    pub fn metrics(&self, node: NodeId) -> Option<Metrics> {
        let Some(id) = self.tree.of(node) else {
            return self.metrics_in_parts(node);
        };
        let items = self.items_of(node);
        let first = &self.scene.items[*items.first()? as usize];
        let border = items
            .iter()
            .map(|n| self.scene.items[*n as usize].rect)
            .reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                Rect::new(
                    x,
                    y,
                    a.right().max(b.right()) - x,
                    a.bottom().max(b.bottom()) - y,
                )
            })?;
        let inner = shrunk(first.rect, &first.border);
        let client = if self.tree.get(id).kind == Kind::Inline {
            Size::default()
        } else {
            Size {
                width: inner.width,
                height: inner.height,
            }
        };
        // What is written in a field is in a box of its own, inside.
        let inner_box = (self.tree.get(id).children.iter())
            .find(|c| self.tree.get(**c).node == Some(node) && self.tree.get(id).is_replaced())
            .and_then(|c| self.scene.scrollers.get(c));
        let scroll = match self.scene.scrollers.get(&id) {
            None if let Some(s) = inner_box => {
                let p = first.padding;
                // With room for the caret.
                let wide = s.content.width + f32::from(s.content.width > s.port.width);
                Size {
                    width: (wide + p[1] + p[3]).max(client.width),
                    height: (s.content.height + p[0] + p[2]).max(client.height),
                }
            }
            Some(s) => s.content,
            None => {
                // What sticks out also counts, although it cannot be moved.
                let mut all = inner;
                for it in &self.scene.items[items[0] as usize..first.end as usize] {
                    all = all.union(&it.rect);
                }
                Size {
                    width: (all.right() - inner.x).max(client.width),
                    height: (all.bottom() - inner.y).max(client.height),
                }
            }
        };
        let is = |b: BoxId, names: &[&str]| {
            self.tree
                .get(b)
                .tag
                .as_deref()
                .is_some_and(|t| names.contains(&t))
        };
        let mut up = self.tree.get(id).parent;
        let fixed = self.tree.get(id).style.layout.position == lb_css::style::Position::Fixed;
        let mut offset_parent = None;
        while let Some(p) = up.filter(|_| !fixed && !is(id, &["body", "html"])) {
            let b = self.tree.get(p);
            let plain = self.tree.get(id).style.layout.position == lb_css::style::Position::Static;
            if b.node.is_some()
                && (b.style.is_positioned()
                    || is(p, &["body"])
                    || (plain && is(p, &["td", "th", "table"])))
            {
                offset_parent = b.node;
                break;
            }
            up = b.parent;
        }
        Some(Metrics {
            border,
            border_widths: first.border,
            client,
            scroll,
            offset_parent,
        })
    }

    /// The closest one to a *view* point that can be scrolled in that direction, from the inside out. `None`: the page.
    pub fn scrollable_at(&self, scroll: &Scroll, at: Point, dx: f32, dy: f32) -> Option<NodeId> {
        let n = Painter::new(self, scroll, None).find(at)?;
        let mut b = Some(self.scene.items[n as usize].id);
        while let Some(id) = b {
            let k = self.tree.get(id);
            if let (Some(s), Some(node)) = (self.scene.scrollers.get(&id), k.node) {
                let p = self.scene.scrolled(&self.tree, scroll, id);
                let can = |d: f32, p: f32, seen: f32, all: f32, o: lb_css::style::Overflow| {
                    o != lb_css::style::Overflow::Hidden
                        && ((d > 0.0 && p < all - seen - 0.5) || (d < 0.0 && p > 0.5))
                };
                let l = &k.style.layout;
                if can(dx, p.x, s.port.width, s.content.width, l.overflow_x)
                    || can(dy, p.y, s.port.height, s.content.height, l.overflow_y)
                {
                    return Some(node);
                }
            }
            b = k.parent;
        }
        None
    }

    /// Where the caret goes when pressing at a *view* point: the closest place with text.
    pub fn position_at(&self, scroll: &Scroll, at: Point) -> Option<TextPosition> {
        self.position_among(scroll, at, &|_| true)
    }

    /// The same, but only in some of the nodes.
    pub fn position_among(
        &self,
        scroll: &Scroll,
        at: Point,
        good: &dyn Fn(NodeId) -> bool,
    ) -> Option<TextPosition> {
        if !self.parts.is_empty()
            && let Some(n) = Painter::new(self, scroll, None).find(at)
            && let Some(p) = self.position_in_part(scroll, self.scene.items[n as usize].id, at)
        {
            return Some(p);
        }
        let now = self.scene.now(&self.tree, scroll, self.viewport);
        let mut best: Option<((f32, f32), &Placed, &TextPiece, Rect)> = None;
        for it in &self.scene.items {
            let Body::Text(t) = &it.body else { continue };
            if (self.item_of(t).and_then(|i| i.node)).is_none_or(|n| !good(n)) {
                continue;
            }
            let r = self.on_screen(&now, it.space, self.plain_rect(&now, it));
            let out = |v: f32, a: f32, b: f32| (a - v).max(v - b).max(0.0);
            // The line first, and in it the closest letter.
            let d = (out(at.y, r.y, r.bottom()), out(at.x, r.x, r.right()));
            if best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, it, t, r));
            }
        }
        let (_, it, t, r) = best?;
        let text = self.text_of(t.owner)?;
        let k = if r.width > 0.0 {
            it.rect.width / r.width
        } else {
            1.0
        };
        let byte = t.byte_at((at.x - r.x) * k, text, it.rect.width);
        let item = self.item_of(t)?;
        Some(TextPosition {
            node: item.node?,
            offset: item.to_node(byte),
        })
    }

    /// Which item, and the rectangle before moving it with its space.
    pub(crate) fn caret_at(&self, at: TextPosition) -> Option<(u32, Rect)> {
        let mut last = None;
        for (n, it) in self.scene.items.iter().enumerate() {
            let Body::Text(t) = &it.body else { continue };
            let Some(item) = self.item_of(t).filter(|i| i.node == Some(at.node)) else {
                continue;
            };
            let byte = item.byte_of(at.offset);
            let text = self.text_of(t.owner)?;
            if byte < t.range.start && last.is_some() {
                break;
            }
            let x = t.x_of(byte, text, it.rect.width);
            let r = Rect::new((it.rect.x + x).round(), it.rect.y, 1.0, it.rect.height);
            last = Some((n as u32, r));
            if byte < t.range.end {
                break;
            }
        }
        // Next to a picture: before it, or after.
        last.or_else(|| {
            let n = *self.items_of(at.node).first()?;
            let r = self.scene.items[n as usize].rect;
            let x = if at.offset == 0 { r.x } else { r.right() };
            Some((n, Rect::new(x, r.y, 1.0, r.height)))
        })
    }

    /// If there are letters of it in the page, or a place to write.
    pub fn has_text(&self, node: NodeId) -> bool {
        self.pieces(node).next().is_some()
    }

    /// The caret, in *view* coordinates, with a width of 1.
    pub fn caret(&self, scroll: &Scroll, at: TextPosition) -> Option<Rect> {
        let (n, r) = self.caret_at(at)?;
        let now = self.scene.now(&self.tree, scroll, self.viewport);
        let space = self.scene.items[n as usize].space;
        let o = now[space as usize].offset;
        Some(self.on_screen(&now, space, r.moved(o.x, o.y)))
    }

    fn ordered(&self, a: TextPosition, b: TextPosition) -> Option<((u32, usize), (u32, usize))> {
        let of = |p: TextPosition| Some((*self.tree.text_order.get(&p.node)?, p.offset));
        let (a, b) = (of(a)?, of(b)?);
        Some(if a <= b { (a, b) } else { (b, a) })
    }

    /// The bytes of its owner that are between two positions.
    pub(crate) fn selected_range(
        &self,
        t: &TextPiece,
        a: TextPosition,
        b: TextPosition,
    ) -> Option<(usize, usize)> {
        let (a, b) = self.ordered(a, b)?;
        let item = self.item_of(t)?;
        let node = item.node?;
        let n = *self.tree.text_order.get(&node)?;
        if n < a.0 || n > b.0 || self.tree.fixed_text.contains(&node) {
            return None;
        }
        let from = if n == a.0 { item.byte_of(a.1) } else { 0 };
        let to = if n == b.0 {
            item.byte_of(b.1)
        } else {
            usize::MAX
        };
        let most = item.byte_of(item.limit).min(t.range.end);
        let (from, to) = (from.max(t.range.start), to.min(most));
        (from < to).then_some((from, to))
    }

    pub(crate) fn piece_rect(
        &self,
        it: &Placed,
        t: &TextPiece,
        from: usize,
        to: usize,
        o: Point,
    ) -> Rect {
        let text = self.text_of(t.owner).unwrap_or_default();
        let (x, y) = (
            t.x_of(from, text, it.rect.width),
            t.x_of(to, text, it.rect.width),
        );
        Rect::new(
            it.rect.x + x.min(y),
            it.rect.y,
            (x - y).abs(),
            it.rect.height,
        )
        .moved(o.x, o.y)
    }

    /// What to highlight between two positions, in any order, in *view* coordinates.
    pub fn selection(&self, scroll: &Scroll, a: TextPosition, b: TextPosition) -> Vec<Rect> {
        let now = self.scene.now(&self.tree, scroll, self.viewport);
        let mut out = vec![];
        for it in &self.scene.items {
            if let Body::Text(t) = &it.body
                && let Some((from, to)) = self.selected_range(t, a, b)
            {
                let r = self.piece_rect(it, t, from, to, now[it.space as usize].offset);
                out.push(self.on_screen(&now, it.space, r));
            }
        }
        if out.is_empty() {
            return self.rects_in_parts(scroll, |l| l.selection(&Scroll::default(), a, b));
        }
        out
    }

    /// The text between two positions as it is copied: with its line breaks and without collapsed spaces.
    pub fn selected_text(&self, a: TextPosition, b: TextPosition) -> String {
        if self.ordered(a, b).is_none() {
            return self.text_in_parts(a, b);
        }
        let mut out = String::new();
        let mut last: Option<(BoxId, usize)> = None;
        for it in &self.scene.items {
            let Body::Text(t) = &it.body else { continue };
            let Some((from, to)) = self.selected_range(t, a, b) else {
                continue;
            };
            let Some(text) = self.text_of(t.owner) else {
                continue;
            };
            match last {
                // What went at the end of the line above: a space or a break.
                Some((o, end)) if o == t.owner => {
                    out.push_str(text.get(end..from).unwrap_or_default());
                }
                Some(_) => out.push('\n'),
                None => {}
            }
            out.push_str(&text[from..to]);
            last = Some((t.owner, to));
        }
        out.retain(
            |c| !matches!(c, '\u{fffc}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'),
        );
        out
    }

    /// The texts that have something between two positions.
    pub fn selected_nodes(&self, a: TextPosition, b: TextPosition) -> HashSet<NodeId> {
        let texts = self.scene.items.iter().filter_map(|it| match &it.body {
            Body::Text(t) => Some(t),
            _ => None,
        });
        texts
            .filter(|t| self.selected_range(t, a, b).is_some())
            .filter_map(|t| self.item_of(t)?.node)
            .collect()
    }

    /// Where the caret goes with the arrows and with Home and End. Left and right do not depend on lines.
    pub fn move_caret(&self, from: TextPosition, to: Move) -> Option<TextPosition> {
        let (n, r) = self.caret_at(from)?;
        let middle = r.y + r.height / 2.0;
        let lines = |f: &dyn Fn(&Rect) -> bool| {
            self.scene
                .items
                .iter()
                .filter_map(move |it| {
                    let Body::Text(t) = &it.body else { return None };
                    self.item_of(t)?.node?;
                    f(&it.rect).then_some((it, &**t))
                })
                .collect::<Vec<_>>()
        };
        let same = |q: &Rect| q.y <= middle && q.bottom() >= middle;
        let at = |it: &Placed, t: &TextPiece, x: f32| {
            let item = self.item_of(t)?;
            let byte = t.byte_at(x - it.rect.x, self.text_of(t.owner)?, it.rect.width);
            Some(TextPosition {
                node: item.node?,
                offset: item.to_node(byte),
            })
        };
        let owner = match &self.scene.items[n as usize].body {
            Body::Text(t) => t.owner,
            _ => self.scene.items[n as usize].id,
        };
        match to {
            Move::LineStart | Move::LineEnd => {
                let mut l = lines(&same);
                l.retain(|(_, t)| t.owner == owner);
                l.sort_by(|a, b| a.0.rect.x.total_cmp(&b.0.rect.x));
                let start = matches!(to, Move::LineStart);
                let (it, t) = if start { l.first()? } else { l.last()? };
                at(it, t, if start { it.rect.x } else { it.rect.right() })
            }
            Move::Up | Move::Down => {
                let up = matches!(to, Move::Up);
                let beyond = |q: &Rect| {
                    if up {
                        q.bottom() <= middle
                    } else {
                        q.y >= middle
                    }
                };
                let l = lines(&beyond);
                let y = |r: &Rect| if up { -r.bottom() } else { r.y };
                let near = l.iter().map(|l| y(&l.0.rect)).reduce(f32::min)?;
                let x = r.x;
                let (it, t) = l
                    .iter()
                    .filter(|l| y(&l.0.rect) < near + l.0.rect.height / 2.0)
                    .min_by(|a, b| {
                        let d = |q: &Rect| (q.x - x).max(x - q.right()).max(0.0);
                        d(&a.0.rect).total_cmp(&d(&b.0.rect))
                    })?;
                at(it, t, x)
            }
        }
    }
}
