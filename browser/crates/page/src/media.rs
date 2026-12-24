//! `<video>` with a file of its own: this engine does not play it, and offers to open it in the player of the system.
//! The page only says where the video is: the menu that opens it is of the browser, and it is the person who chooses.
use crate::{
    draw::{self, alpha, rect, rgb},
    state::{State, attribute, tag},
};
use lb_dom::NodeId;
use lb_gfx::{DisplayList, Item, Paint, Path, Point, Segment};
use lb_net::Url;

/// Radius of the button. Its diameter is more than what a finger needs.
const RADIUS: f32 = 28.0;
/// In a smaller one there is no room for it: the menu of the right button still has it.
const LEAST: f32 = 2.0 * RADIUS + 16.0;

impl State {
    /// The address of what `n` would play, if it is a file that anybody can open. One made by a script (`blob:`) only
    /// exists here.
    pub(crate) fn media_of(&self, n: NodeId) -> Option<Url> {
        if !matches!(tag(&self.doc, n), "video" | "audio") {
            return None;
        }
        let of = |x: NodeId| {
            let src = attribute(&self.doc, x, "src")?.trim();
            let u = (!src.is_empty()).then(|| self.resolve(src))??;
            matches!(u.scheme(), "http" | "https").then_some(u)
        };
        if attribute(&self.doc, n, "src").is_some() {
            return of(n);
        }
        self.doc
            .children(n)
            .filter(|c| tag(&self.doc, *c) == "source")
            .find_map(of)
    }

    /// The centre of the button of a video, if it has one and nothing of the page is over it.
    fn play_button(&self, n: NodeId) -> Option<Point> {
        let r = self.layout.bounding_rect(&self.scroll, n)?;
        if r.width < LEAST || r.height < LEAST {
            return None;
        }
        let c = Point {
            x: r.x + r.width / 2.0,
            y: r.y + r.height / 2.0,
        };
        let there = self.layout.hit(&self.scroll, c)?.element == n;
        (there && self.media_of(n).is_some()).then_some(c)
    }

    pub(crate) fn on_play_button(&self, n: NodeId, at: Point) -> bool {
        tag(&self.doc, n) == "video"
            && (self.play_button(n)).is_some_and(|c| (at.x - c.x).hypot(at.y - c.y) <= RADIUS)
    }

    pub(crate) fn draw_play_buttons(&self, list: &mut DisplayList) {
        for c in self.videos.iter().filter_map(|n| self.play_button(*n)) {
            let mut disc = |r: f32, color| {
                list.items.push(Item::Fill {
                    rect: rect(c.x - r, c.y - r, 2.0 * r, 2.0 * r),
                    corners: draw::round(r),
                    paint: Paint::Solid(color),
                });
            };
            // White over dark, with a light edge: it is seen on any frame.
            disc(RADIUS, alpha(rgb(0xff_ffff), 0.55));
            disc(RADIUS - 1.5, alpha(rgb(0x14_1414), 0.82));
            // Its centre of mass, and not that of its box, is that of the disc.
            let p = |x: f32, y: f32| Point {
                x: c.x + x,
                y: c.y + y,
            };
            list.items.push(Item::Path {
                path: std::sync::Arc::new(Path {
                    segments: vec![
                        Segment::Move(p(-7.0, -11.5)),
                        Segment::Line(p(13.0, 0.0)),
                        Segment::Line(p(-7.0, 11.5)),
                        Segment::Close,
                    ],
                }),
                paint: Paint::Solid(rgb(0xff_ffff)),
                even_odd: false,
            });
        }
    }
}
