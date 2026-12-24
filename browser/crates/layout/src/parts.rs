//! What is asked of the pieces of page that are inside of a drawing (`<foreignObject>`): each one has a layout of its
//! own.
use crate::{Hit, Layout, Metrics, Scroll, TextPosition, place::Now, tree::BoxId};
use lb_dom::NodeId;
use lb_gfx::{Color, Corners, Item, Paint, Point, Rect, Transform};
use std::sync::Arc;

pub(crate) struct Part {
    /// From its coordinates to those of the content of the box of the drawing.
    pub to: Transform,
    /// Nothing is seen outside of this, in its coordinates.
    pub clip: Option<Rect>,
    pub layout: Arc<Layout>,
}

impl Layout {
    /// From the coordinates of a part to those of the plane where its drawing is, and that plane.
    fn part_place(&self, now: &[Now], id: BoxId, part: &Part) -> Option<(Transform, u32)> {
        let it = &self.scene.items[*self.scene.of_box.get(&id)?.first()? as usize];
        let area = self.scene.content(it);
        let o = now[it.space as usize].offset;
        let t = Transform::translate(area.x + o.x, area.y + o.y).over(&part.to);
        Some((t, it.space))
    }

    fn parts_with<T>(&self, mut f: impl FnMut(BoxId, &Part) -> Option<T>) -> Option<T> {
        (self.parts.iter()).find_map(|(id, l)| l.iter().find_map(|p| f(*id, p)))
    }

    /// The part of that drawing under a *view* point, and where the point is in it.
    fn part_at(&self, scroll: &Scroll, id: BoxId, at: Point) -> Option<(&Part, Point)> {
        let parts = self.parts.get(&id)?;
        let now = self.scene.now(&self.tree, scroll, self.viewport);
        parts.iter().rev().find_map(|p| {
            let (t, space) = self.part_place(&now, id, p)?;
            let at = self.in_space(&now, space, at)?;
            let at = t.invert()?.apply(at);
            let inside =
                |r: Rect| at.x >= r.x && at.y >= r.y && at.x < r.right() && at.y < r.bottom();
            p.clip.is_none_or(inside).then_some((p, at))
        })
    }

    pub(crate) fn hit_part(&self, scroll: &Scroll, id: BoxId, at: Point) -> Option<Hit> {
        let (p, at) = self.part_at(scroll, id, at)?;
        p.layout.hit(&Scroll::default(), at)
    }

    pub(crate) fn position_in_part(
        &self,
        scroll: &Scroll,
        id: BoxId,
        at: Point,
    ) -> Option<TextPosition> {
        let (p, at) = self.part_at(scroll, id, at)?;
        p.layout.position_at(&Scroll::default(), at)
    }

    /// In *view* coordinates, what a part says in its own.
    pub(crate) fn rects_in_parts(
        &self,
        scroll: &Scroll,
        ask: impl Fn(&Layout) -> Vec<Rect>,
    ) -> Vec<Rect> {
        if self.parts.is_empty() {
            return vec![];
        }
        let now = self.scene.now(&self.tree, scroll, self.viewport);
        self.parts_with(|id, p| {
            let all = ask(&p.layout);
            if all.is_empty() {
                return None;
            }
            let (t, space) = self.part_place(&now, id, p)?;
            let rects = all.into_iter();
            Some(
                rects
                    .map(|r| self.on_screen(&now, space, t.apply_rect(r)))
                    .collect(),
            )
        })
        .unwrap_or_default()
    }

    pub(crate) fn metrics_in_parts(&self, node: NodeId) -> Option<Metrics> {
        let now = self
            .scene
            .now(&self.tree, &Scroll::default(), self.viewport);
        self.parts_with(|id, p| {
            let mut m = p.layout.metrics(node)?;
            let (t, space) = self.part_place(&now, id, p)?;
            let corner = self.on_screen(&now, space, t.apply_rect(m.border));
            (m.border.x, m.border.y) = (corner.x, corner.y);
            Some(m)
        })
    }

    pub(crate) fn text_in_parts(&self, a: TextPosition, b: TextPosition) -> String {
        self.parts_with(|_, p| Some(p.layout.selected_text(a, b)).filter(|t| !t.is_empty()))
            .unwrap_or_default()
    }

    /// The selection over a drawing that is already done: it multiplies, so that the letters are still seen.
    pub(crate) fn mark_parts(
        &self,
        out: &mut Vec<Item>,
        id: BoxId,
        area: Rect,
        (a, b): (TextPosition, TextPosition),
        color: Color,
    ) {
        for p in self.parts.get(&id).into_iter().flatten() {
            let all = p.layout.selection(&Scroll::default(), a, b);
            if all.is_empty() {
                continue;
            }
            out.push(Item::PushLayer {
                opacity: 1.0,
                transform: Transform::translate(area.x, area.y).over(&p.to),
                blend: lb_gfx::Blend::Multiply,
                filters: vec![],
            });
            out.extend(all.into_iter().map(|rect| Item::Fill {
                rect: p.clip.map_or(rect, |c| c.intersect(&rect)),
                corners: Corners::default(),
                paint: Paint::Solid(color),
            }));
            out.push(Item::Pop);
        }
    }
}
