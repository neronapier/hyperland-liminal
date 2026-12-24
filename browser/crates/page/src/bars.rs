//! Scrollbars: over the content, so that they do not move it when they appear.
use crate::{
    draw::{contains, rect, rgb},
    state::State,
};
use lb_css::style::{Overflow, ScrollbarWidth};
use lb_dom::NodeId;
use lb_gfx::{Color, Corners, DisplayList, Item, Paint, Point, Rect};

/// Where it can be taken, wider than what is seen.
const TRACK: f32 = 12.0;
const SEEN: f32 = 6.0;
const SHORTEST: f32 = 32.0;

/// The thumb that is being dragged.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Held {
    node: Option<NodeId>,
    vertical: bool,
    grabbed: f32,
}

impl Held {
    pub fn node(&self) -> Option<NodeId> {
        self.node
    }
}

struct Bar {
    node: Option<NodeId>,
    vertical: bool,
    /// What it moves in.
    track: Rect,
    thumb: Rect,
    /// How much there is to scroll.
    max: f32,
}

impl State {
    /// The elements that have something to scroll. It is only looked for when something is laid out again.
    pub(crate) fn find_scrollers(&mut self) {
        let styles = self.engine.styles();
        let mut found = vec![];
        for n in self.doc.subtree(self.doc.root()) {
            let Some(s) = styles.get(n) else { continue };
            let can = |o: Overflow| matches!(o, Overflow::Auto | Overflow::Scroll);
            let l = &s.layout;
            if !can(l.overflow_x) && !can(l.overflow_y) || l.scrollbar_width == ScrollbarWidth::None
            {
                continue;
            }
            // Those of the root and the body are the ones of the page.
            if Some(n) == self.document_element() || Some(n) == self.body() {
                continue;
            }
            let max = self.max_scroll_of(Some(n));
            if can(l.overflow_y) && max.y > 0.5 || can(l.overflow_x) && max.x > 0.5 {
                found.push(n);
            }
        }
        self.scrollers = found;
    }

    fn bars(&self) -> Vec<Bar> {
        let view = self.viewport();
        let window = rect(0.0, 0.0, view.width, view.height);
        let mut out = vec![];
        if !self.page_is_locked() {
            self.add_bars(&mut out, None, window);
        }
        for n in &self.scrollers {
            let (Some(r), Some(m)) = (
                self.layout.bounding_rect(&self.scroll, *n),
                self.layout.metrics(*n),
            ) else {
                continue;
            };
            let inside = rect(
                r.x + m.border_widths[3],
                r.y + m.border_widths[0],
                m.client.width,
                m.client.height,
            );
            // One that is cut by another cannot show its bar outside.
            let whole = self
                .doc
                .ancestors(*n)
                .filter(|a| self.scrollers.contains(a))
                .filter_map(|a| self.layout.bounding_rect(&self.scroll, a))
                .all(|a| {
                    inside.right() <= a.right() + 0.5
                        && inside.y >= a.y - 0.5
                        && inside.bottom() <= a.bottom() + 0.5
                });
            if whole {
                self.add_bars(&mut out, Some(*n), inside);
            }
        }
        out
    }

    fn add_bars(&self, out: &mut Vec<Bar>, node: Option<NodeId>, r: Rect) {
        let (max, at) = (self.max_scroll_of(node), self.scroll_of(node));
        let both = max.x > 0.5 && max.y > 0.5;
        for vertical in [true, false] {
            let (max, at, size) = if vertical {
                (max.y, at.y, r.height)
            } else {
                (max.x, at.x, r.width)
            };
            let room = size - if both { TRACK } else { 0.0 };
            if max <= 0.5 || room < 2.0 * SHORTEST {
                continue;
            }
            let length = (room * size / (size + max)).max(SHORTEST);
            let start = at / max * (room - length);
            let (track, thumb) = if vertical {
                let x = r.right() - TRACK;
                (
                    rect(x, r.y, TRACK, room),
                    rect(x, r.y + start, TRACK, length),
                )
            } else {
                let y = r.bottom() - TRACK;
                (
                    rect(r.x, y, room, TRACK),
                    rect(r.x + start, y, length, TRACK),
                )
            };
            out.push(Bar {
                node,
                vertical,
                track,
                thumb,
                max,
            });
        }
    }

    pub(crate) fn draw_bars(&self, list: &mut DisplayList) {
        for b in self.bars() {
            let t = b.thumb;
            let (edge, gap) = ((TRACK - SEEN) / 2.0, 2.0);
            let r = if b.vertical {
                rect(t.x + edge, t.y + gap, SEEN, t.height - 2.0 * gap)
            } else {
                rect(t.x + gap, t.y + edge, t.width - 2.0 * gap, SEEN)
            };
            // Grey over a light line: it is seen on any background.
            for (r, radius, color) in [
                (
                    r.grown([1.0; 4]),
                    SEEN / 2.0 + 1.0,
                    Color {
                        a: 0.35,
                        ..rgb(0xff_ffff)
                    },
                ),
                (
                    r,
                    SEEN / 2.0,
                    Color {
                        a: 0.85,
                        ..rgb(0x7a_7a7a)
                    },
                ),
            ] {
                list.items.push(Item::Fill {
                    rect: r,
                    corners: Corners([(radius, radius); 4]),
                    paint: Paint::Solid(color),
                });
            }
        }
    }

    /// Whether there is one there. What was taken goes in the first place; next to it, a page is moved.
    pub(crate) fn press_bar(&mut self, at: Point) -> Option<Option<Held>> {
        let b = self
            .bars()
            .into_iter()
            .rev()
            .find(|b| contains(b.track, at))?;
        let (at, start, length) = if b.vertical {
            (at.y, b.thumb.y, b.thumb.height)
        } else {
            (at.x, b.thumb.x, b.thumb.width)
        };
        if (start..start + length).contains(&at) {
            return Some(Some(Held {
                node: b.node,
                vertical: b.vertical,
                grabbed: at - start,
            }));
        }
        let page = 0.9
            * if b.vertical {
                b.track.height
            } else {
                b.track.width
            };
        let by = if at < start { -page } else { page };
        let to = self.heading(b.node);
        let to = if b.vertical {
            Point { y: to.y + by, ..to }
        } else {
            Point { x: to.x + by, ..to }
        };
        self.glide_to(b.node, to);
        Some(None)
    }

    /// `true` if it has moved.
    pub(crate) fn drag_bar(&mut self, h: Held, at: Point) -> bool {
        let Some(b) = self
            .bars()
            .into_iter()
            .find(|b| (b.node, b.vertical) == (h.node, h.vertical))
        else {
            return false;
        };
        let (at, start, room) = if h.vertical {
            (at.y, b.track.y, b.track.height - b.thumb.height)
        } else {
            (at.x, b.track.x, b.track.width - b.thumb.width)
        };
        let v = (at - h.grabbed - start) / room.max(1.0) * b.max;
        let now = self.scroll_of(h.node);
        self.scroll_to(
            h.node,
            if h.vertical {
                Point { y: v, ..now }
            } else {
                Point { x: v, ..now }
            },
        )
    }
}
