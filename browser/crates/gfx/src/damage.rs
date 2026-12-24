//! What has to be drawn again when a list changes.
use crate::{Blend, Color, DisplayList, Filter, Glyph, Item, Paint, PixelRect, Rect, Transform};

/// Above this many separate places, a single one with several of them costs less.
const MOST: usize = 8;
/// How far to look for the same thing further on.
const LOOK: usize = 256;
/// Comparisons. With more, it is another page.
const PATIENCE: usize = 400_000;

impl DisplayList {
    /// Where the pixels can be different between this list and `new`.
    pub fn damage(&self, new: &Self, scale: f32) -> Vec<PixelRect> {
        let (a, b) = (&self.items, &new.items);
        if a == b {
            return vec![];
        }
        let mut out = Places::default();
        let (old, new) = (Side::new(a, scale), Side::new(b, scale));
        if compare(&old, &new, &mut out) {
            for side in [&old, &new] {
                side.behind(&mut out);
            }
            out.0
        } else {
            vec![everything()]
        }
    }
}

fn everything() -> PixelRect {
    PixelRect::new(0, 0, i32::MAX, i32::MAX)
}

#[derive(Default)]
struct Places(Vec<PixelRect>);

impl Places {
    fn add(&mut self, mut r: PixelRect) {
        if r.is_empty() {
            return;
        }
        let area = |r: &PixelRect| i64::from(r.width) * i64::from(r.height);
        // Those that together are not much larger become one.
        while let Some(i) = self.0.iter().position(|o| {
            let one = o.union(&r);
            area(&one) <= (area(o) + area(&r)) * 5 / 4 + 4000
        }) {
            r = r.union(&self.0.swap_remove(i));
        }
        self.0.push(r);
        if self.0.len() > MOST {
            let mut best = (i64::MAX, 0, 1);
            for i in 0..self.0.len() {
                for j in i + 1..self.0.len() {
                    let (a, b) = (&self.0[i], &self.0[j]);
                    let more = area(&a.union(b)) - area(a) - area(b);
                    best = best.min((more, i, j));
                }
            }
            let last = self.0.swap_remove(best.2);
            let first = self.0.swap_remove(best.1);
            self.add(first.union(&last));
        }
    }

    fn rect(&mut self, r: Rect) {
        if r.width > 0.0 && r.height > 0.0 {
            self.add(PixelRect::around(r.grown([1.0; 4])));
        }
    }

    /// What is only in one of the two.
    fn difference(&mut self, a: Rect, b: Rect) {
        let both = a.intersect(&b);
        for r in [a, b] {
            if both.is_empty() {
                self.rect(r);
                continue;
            }
            let of =
                |x: f32, y: f32, right: f32, bottom: f32| Rect::new(x, y, right - x, bottom - y);
            self.rect(of(r.x, r.y, r.right(), both.y));
            self.rect(of(r.x, both.bottom(), r.right(), r.bottom()));
            self.rect(of(r.x, both.y, both.x, both.bottom()));
            self.rect(of(both.right(), both.y, r.right(), both.bottom()));
        }
    }
}

/// A list, with where each thing ends up on the screen.
struct Side<'a> {
    items: &'a [Item],
    /// In pixels. For what opens a group, the place that it leaves.
    places: Vec<Rect>,
    /// If that is all there is to know: it is not turned, and no filter spreads it.
    exact: Vec<bool>,
    /// Where each group closes.
    ends: Vec<usize>,
    /// The group that each mask changes: all that was there.
    masks: Vec<(usize, Rect)>,
    /// What each layer whose filters draw by themselves can take.
    regions: Vec<(usize, Rect)>,
}

impl<'a> Side<'a> {
    fn new(items: &'a [Item], scale: f32) -> Self {
        let mut places = Vec::with_capacity(items.len());
        let mut ends = vec![items.len(); items.len()];
        let mut masks = vec![];
        let mut exact = Vec::with_capacity(items.len());
        struct Around {
            at: usize,
            now: Transform,
            /// Since the last layer with filters.
            clip: Rect,
            /// That layer: what comes out of it is larger than what it has.
            filtered: Option<usize>,
            /// Of all that is inside.
            all: Option<Rect>,
            /// The masks that are inside.
            masks: Vec<usize>,
        }
        let mut a = Around {
            at: usize::MAX,
            now: Transform::scale(scale, scale),
            clip: Rect::new(-1e7, -1e7, 2e7, 2e7),
            filtered: None,
            all: None,
            masks: vec![],
        };
        // The clip outside of each layer with filters, how far they reach, and the one that it is in.
        let mut filtered: Vec<(Rect, f32, Option<usize>)> = vec![];
        let outwards = |mut r: Rect, mut up: Option<usize>, all: &[(Rect, f32, Option<usize>)]| {
            while let Some(f) = up {
                let (clip, reach, next) = all[f];
                r = r.grown([reach; 4]).intersect(&clip);
                up = next;
            }
            r
        };
        let mut regions = vec![];
        let mut stack: Vec<Around> = vec![];
        let close = |a: &mut Around, masks: &mut Vec<(usize, Rect)>| {
            let all = a.all.unwrap_or_default();
            masks.extend(a.masks.drain(..).map(|m| (m, all)));
        };
        for (i, item) in items.iter().enumerate() {
            let [_, b, c, _, _, _] = a.now.0;
            exact.push(b == 0.0 && c == 0.0 && a.filtered.is_none());
            let open = |now: Transform, clip: Rect, filtered: Option<usize>| Around {
                at: i,
                now,
                clip,
                filtered,
                all: None,
                masks: vec![],
            };
            let inside = match item {
                Item::Pop => {
                    if let Some(up) = stack.pop() {
                        if let Some(e) = ends.get_mut(a.at) {
                            *e = i;
                        }
                        close(&mut a, &mut masks);
                        let all = a.all;
                        a = up;
                        a.all = joined(a.all, all);
                    }
                    places.push(Rect::default());
                    continue;
                }
                Item::PushClip { rect, .. } => {
                    let clip = a.clip.intersect(&a.now.apply_rect(*rect));
                    open(a.now, clip, a.filtered)
                }
                Item::PushClipPath { path, .. } => {
                    let clip = a.clip.intersect(&a.now.apply_rect(path.bounds()));
                    open(a.now, clip, a.filtered)
                }
                Item::PushLayer {
                    transform,
                    filters,
                    blend,
                    ..
                } => {
                    if *blend == Blend::Mask {
                        a.masks.push(i);
                    }
                    let now = a.now.over(transform);
                    let unit = now.apply_rect(Rect::new(0.0, 0.0, 1.0, 1.0));
                    let zoom = unit.width.max(unit.height);
                    let reach: f32 = filters.iter().map(|f| zoom * reach_of(f)).sum();
                    let region = filters.iter().filter_map(|f| match f {
                        Filter::Graph(g) => Some(now.apply_rect(g.region)),
                        _ => None,
                    });
                    if let Some(r) = region.reduce(|a, b| a.union(&b)) {
                        let r = outwards(r.intersect(&a.clip), a.filtered, &filtered);
                        a.all = joined(a.all, Some(r));
                        regions.push((i, r));
                    }
                    if reach > 0.0 {
                        filtered.push((a.clip, reach, a.filtered));
                        let clip = a.clip.grown([reach; 4]);
                        open(now, clip, Some(filtered.len() - 1))
                    } else {
                        open(now, a.clip, a.filtered)
                    }
                }
                _ => {
                    let r = a.now.apply_rect(bounds(item));
                    let r = outwards(r.intersect(&a.clip), a.filtered, &filtered);
                    a.all = joined(a.all, Some(r));
                    places.push(r);
                    continue;
                }
            };
            places.push(inside.clip);
            stack.push(std::mem::replace(&mut a, inside));
        }
        while let Some(up) = stack.pop() {
            close(&mut a, &mut masks);
            let all = a.all;
            a = up;
            a.all = joined(a.all, all);
        }
        close(&mut a, &mut masks);
        masks.sort_by_key(|m| m.0);
        Self {
            items,
            places,
            exact,
            ends,
            masks,
            regions,
        }
    }

    /// What is seen through a filter changes with what is behind it.
    fn behind(&self, out: &mut Places) {
        for (item, place) in self.items.iter().zip(&self.places) {
            if matches!(item, Item::Backdrop { .. }) {
                let r = PixelRect::around(*place);
                if out.0.iter().any(|o| !o.intersect(&r).is_empty()) {
                    out.rect(*place);
                }
            }
        }
    }

    /// The one that comes after this one and all that is inside of it.
    fn next(&self, i: usize) -> usize {
        match self.items[i] {
            Item::PushClip { .. } | Item::PushClipPath { .. } | Item::PushLayer { .. } => {
                (self.ends[i] + 1).min(self.items.len())
            }
            _ => i + 1,
        }
    }

    /// Something, and all that is inside of it, that is not in the other list.
    fn mark(&self, i: usize, out: &mut Places) {
        for k in i..self.next(i) {
            match &self.items[k] {
                Item::Pop | Item::PushClip { .. } | Item::PushClipPath { .. } => {}
                Item::PushLayer { blend, .. } => {
                    // It took away part of what was drawn before.
                    if *blend == Blend::Mask
                        && let Ok(m) = self.masks.binary_search_by_key(&k, |m| m.0)
                    {
                        out.rect(self.masks[m].1);
                    }
                    if let Ok(m) = self.regions.binary_search_by_key(&k, |m| m.0) {
                        out.rect(self.regions[m].1);
                    }
                }
                _ => out.rect(self.places[k]),
            }
        }
    }
}

fn joined(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => Some(a.union(&b)),
        (Some(a), None) => Some(a),
        (Some(a), Some(b)) if b.is_empty() => Some(a),
        (_, b) => b,
    }
}

fn reach_of(f: &Filter) -> f32 {
    match f {
        Filter::Blur(s) => s.max(0.0) * 3.0,
        Filter::DropShadow { offset, blur, .. } => {
            blur.max(0.0) * 3.0 + offset.x.abs().max(offset.y.abs())
        }
        Filter::Matrix(_) => 0.0,
        Filter::Graph(g) => g.reach() + g.region.width.max(g.region.height),
    }
}

/// What it can take, in its own coordinates.
fn bounds(item: &Item) -> Rect {
    match item {
        Item::Fill { rect, .. } | Item::Border { rect, .. } | Item::Image { rect, .. } => *rect,
        Item::Shadow { rect, inset, .. } if *inset => *rect,
        Item::Shadow {
            rect,
            blur,
            spread,
            offset,
            ..
        } => rect
            .moved(offset.x, offset.y)
            .grown([blur * 1.5 + spread.max(0.0); 4]),
        Item::Path { path, .. } => path.bounds(),
        Item::Backdrop {
            rect, transform, ..
        } => transform.apply_rect(*rect),
        Item::Glyphs { size, glyphs, .. } => {
            let of =
                |g: &Glyph| Rect::new(g.at.x - size, g.at.y - size * 1.5, size * 3.0, size * 2.5);
            let all = glyphs.iter().map(of).reduce(|a, b| a.union(&b));
            all.unwrap_or_default()
        }
        _ => Rect::default(),
    }
}

/// `false` if it is not worth looking any longer.
fn compare(old: &Side, new: &Side, out: &mut Places) -> bool {
    let (mut i, mut j) = (0, 0);
    let mut left = PATIENCE;
    loop {
        let (a, b) = (old.items.get(i), new.items.get(j));
        let ends = |x: Option<&Item>| x.is_none_or(|x| *x == Item::Pop);
        let (a, b) = match (a, b) {
            (None, None) => return true,
            // One that is not closed closes at the end.
            (a, b) if ends(a) && ends(b) => {
                i += usize::from(a.is_some());
                j += usize::from(b.is_some());
                continue;
            }
            (Some(a), Some(b)) if !ends(Some(a)) && !ends(Some(b)) => (a, b),
            (a, _) if ends(a) => {
                new.mark(j, out);
                j = new.next(j);
                continue;
            }
            _ => {
                old.mark(i, out);
                i = old.next(i);
                continue;
            }
        };
        let (there, here) = (old.places[i], new.places[j]);
        let square = |x: &Item| matches!(x, Item::PushClip { corners, .. } if corners.is_square());
        let color = plain(a).filter(|c| plain(b) == Some(c));
        if a == b {
            i += 1;
            j += 1;
            continue;
        }
        // The same in another place: only what one has and the other does not. Of a clip, what is inside is looked at.
        let same = square(a) && square(b) || color.is_some() && !there.intersect(&here).is_empty();
        if same && old.exact[i] && new.exact[j] {
            out.difference(there, here);
            i += 1;
            j += 1;
            continue;
        }
        let step = |s: &Side, at: usize| {
            let open = at < s.items.len() && s.items[at] != Item::Pop;
            if open { s.next(at) } else { at }
        };
        let (mut x, mut y) = (step(old, i), step(new, j));
        for _ in 0..LOOK {
            left = left.saturating_sub(2);
            if left == 0 {
                return false;
            }
            if old.items.get(x) == Some(b) {
                y = j;
                break;
            }
            if new.items.get(y) == Some(a) {
                x = i;
                break;
            }
            let next = (step(old, x), step(new, y));
            if next == (x, y) {
                (x, y) = (step(old, i), step(new, j));
                break;
            }
            (x, y) = next;
        }
        while i < x {
            old.mark(i, out);
            i = old.next(i);
        }
        while j < y {
            new.mark(j, out);
            j = new.next(j);
        }
    }
}

/// The color of a rectangle, if it is nothing more than that.
fn plain(i: &Item) -> Option<&Color> {
    match i {
        Item::Fill {
            corners,
            paint: Paint::Solid(c),
            ..
        } if corners.is_square() => Some(c),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Corners, Paint};

    fn fill(x: f32, c: Color) -> Item {
        Item::Fill {
            rect: Rect::new(x, 0.0, 10.0, 10.0),
            corners: Corners::default(),
            paint: Paint::Solid(c),
        }
    }

    #[test]
    fn only_what_changes() {
        let list = |c| DisplayList {
            items: vec![
                fill(0.0, Color::BLACK),
                fill(100.0, c),
                fill(200.0, Color::BLACK),
            ],
        };
        let (a, b) = (list(Color::BLACK), list(Color::WHITE));
        assert_eq!(a.damage(&a, 2.0), []);
        assert_eq!(
            a.damage(&b, 2.0),
            [PixelRect::new(199, 0, 22, 21)].map(|r| PixelRect {
                y: -1,
                height: 22,
                ..r
            })
        );
        let shorter = DisplayList {
            items: a.items[..2].to_vec(),
        };
        assert_eq!(a.damage(&shorter, 1.0), [PixelRect::new(199, -1, 12, 12)]);
    }

    #[test]
    fn a_change_of_group_is_what_it_has() {
        let clip = Item::PushClip {
            rect: Rect::new(0.0, 0.0, 50.0, 50.0),
            corners: Corners::default(),
        };
        let a = DisplayList {
            items: vec![fill(0.0, Color::BLACK), fill(100.0, Color::BLACK)],
        };
        let mut b = a.clone();
        b.items.insert(1, clip);
        assert_eq!(a.damage(&b, 1.0), [PixelRect::new(99, -1, 12, 12)]);
    }
}
