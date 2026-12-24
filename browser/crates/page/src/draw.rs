//! Drawing by hand what is not a page: the list of a `<select>`, and all of the window.
use lb_gfx::{
    Color, Corners, DisplayList, Glyph, Item, Line, Paint, Path, PixelRect, Point, Rect, Sampling,
    Segment, Transform,
};
use lb_text::{Family, Fonts, Generic, Query};
use std::sync::Arc;

pub fn rgb(hex: u32) -> Color {
    let c = |s: u32| ((hex >> s) & 255) as f32 / 255.0;
    Color {
        r: c(16),
        g: c(8),
        b: c(0),
        a: 1.0,
    }
}

pub fn alpha(c: Color, a: f32) -> Color {
    Color { a: c.a * a, ..c }
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Color {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: m(a.a, b.a),
    }
}

pub fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub fn contains(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
}

pub fn round(r: f32) -> Corners {
    Corners([(r, r); 4])
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Canvas {
    pub list: DisplayList,
    pub fonts: Fonts,
    family: Vec<Family>,
}

impl Canvas {
    /// `family`: the letters of the interface, if they are installed; if not, those of the system.
    pub fn new(fonts: &Fonts, family: &str) -> Self {
        Self {
            list: DisplayList::default(),
            fonts: fonts.clone(),
            family: vec![
                Family::Name(family.into()),
                Family::Generic(Generic::SystemUi),
                Family::Generic(Generic::SansSerif),
            ],
        }
    }

    pub fn query(&self, size: f32, weight: f32) -> Query {
        Query {
            families: self.family.clone(),
            size,
            weight,
            ..Query::default()
        }
    }

    pub fn fill(&mut self, r: Rect, radius: f32, color: Color) {
        if color.a > 0.0 && r.width > 0.0 && r.height > 0.0 {
            self.list.items.push(Item::Fill {
                rect: r,
                corners: round(radius),
                paint: Paint::Solid(color),
            });
        }
    }

    pub fn stroke(&mut self, r: Rect, radius: f32, width: f32, color: Color) {
        self.list.items.push(Item::Border {
            rect: r,
            corners: round(radius),
            widths: [width; 4],
            colors: [color; 4],
            styles: [Line::Solid; 4],
        });
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, y: f32, color: Color) {
        self.list.items.push(Item::Shadow {
            rect: r,
            corners: round(radius),
            blur,
            spread: 0.0,
            offset: Point { x: 0.0, y },
            color,
            inset: false,
        });
    }

    pub fn clip(&mut self, r: Rect, radius: f32) {
        self.list.items.push(Item::PushClip {
            rect: r,
            corners: round(radius),
        });
    }

    pub fn layer(&mut self, opacity: f32, transform: Transform) {
        self.list.items.push(Item::PushLayer {
            opacity,
            transform,
            blend: lb_gfx::Blend::Normal,
            filters: vec![],
        });
    }

    pub fn pop(&mut self) {
        self.list.items.push(Item::Pop);
    }

    pub fn image(&mut self, r: Rect, image: &Arc<lb_gfx::Image>) {
        self.list.items.push(Item::Image {
            rect: r,
            source: rect(0.0, 0.0, image.width as f32, image.height as f32),
            image: image.clone(),
            sampling: Sampling::Smooth,
        });
    }

    pub fn measure(&self, text: &str, size: f32, weight: f32) -> f32 {
        self.fonts.select(&self.query(size, weight)).width(text)
    }

    /// Text in one line, centered from top to bottom in `r`. What does not fit ends in an ellipsis.
    pub fn text(
        &mut self,
        text: &str,
        r: Rect,
        size: f32,
        weight: f32,
        color: Color,
        align: Align,
    ) -> f32 {
        let font = self.fonts.select(&self.query(size, weight));
        let mut width = font.width(text);
        let mut cut = None;
        if width > r.width + 0.5 {
            let mut end = text.len();
            // By halves: a title can be very long.
            let (mut lo, mut hi) = (0, text.len());
            while lo < hi {
                let mid = crate::forms::snap(text, (lo + hi).div_ceil(2));
                if mid <= lo {
                    break;
                }
                if font.width(&format!("{}…", &text[..mid])) <= r.width {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
                end = lo;
            }
            let t = format!("{}…", text[..crate::forms::snap(text, end)].trim_end());
            width = font.width(&t);
            cut = Some(t);
        }
        let x = match align {
            Align::Left => r.x,
            Align::Center => r.x + (r.width - width) / 2.0,
            Align::Right => r.x + r.width - width,
        };
        let m = font.metrics();
        let y = r.y + (r.height + m.cap_height) / 2.0;
        self.glyphs(
            &font,
            cut.as_deref().unwrap_or(text),
            Point {
                x: x.round(),
                y: y.round(),
            },
            size,
            color,
        );
        width
    }

    /// `at` is on the baseline.
    pub fn glyphs(
        &mut self,
        font: &lb_text::Selection,
        text: &str,
        at: Point,
        size: f32,
        color: Color,
    ) {
        let shaped = font.shape(text, false);
        let mut x = at.x;
        for run in &shaped.runs {
            let glyphs = run
                .glyphs
                .iter()
                .map(|g| {
                    let glyph = Glyph {
                        id: g.id,
                        at: Point {
                            x: x + g.offset.0,
                            y: at.y + g.offset.1,
                        },
                    };
                    x += g.advance;
                    glyph
                })
                .collect();
            self.list.items.push(Item::Glyphs {
                face: run.font(),
                size,
                paint: Paint::Solid(color),
                glyphs,
            });
        }
    }

    pub fn path(&mut self, path: Path, color: Color) {
        self.list.items.push(Item::Path {
            path: Arc::new(path),
            paint: Paint::Solid(color),
            even_odd: false,
        });
    }
}

/// A line of some width through several points, with round ends: enough for icons.
pub fn stroke_path(points: &[Point], width: f32, closed: bool) -> Path {
    let mut out = Path::default();
    let h = width / 2.0;
    let n = points.len();
    let count = if closed { n } else { n.saturating_sub(1) };
    for i in 0..count {
        let (a, b) = (points[i], points[(i + 1) % n]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        let (nx, ny) = (-dy / len * h, dx / len * h);
        let p = |p: Point, x: f32, y: f32| Point {
            x: p.x + x,
            y: p.y + y,
        };
        out.segments.extend([
            Segment::Move(p(a, nx, ny)),
            Segment::Line(p(a, -nx, -ny)),
            Segment::Line(p(b, -nx, -ny)),
            Segment::Line(p(b, nx, ny)),
            Segment::Close,
        ]);
    }
    for p in points {
        circle(&mut out, *p, h);
    }
    out
}

pub fn circle(path: &mut Path, c: Point, r: f32) {
    // In the same direction as the lines, so that they add up instead of making holes.
    const K: f32 = 0.552_284_8;
    let p = |x: f32, y: f32| Point {
        x: c.x + x * r,
        y: c.y + y * r,
    };
    path.segments.extend([
        Segment::Move(p(1.0, 0.0)),
        Segment::Cubic(p(1.0, -K), p(K, -1.0), p(0.0, -1.0)),
        Segment::Cubic(p(-K, -1.0), p(-1.0, -K), p(-1.0, 0.0)),
        Segment::Cubic(p(-1.0, K), p(-K, 1.0), p(0.0, 1.0)),
        Segment::Cubic(p(K, 1.0), p(1.0, K), p(1.0, 0.0)),
        Segment::Close,
    ]);
}

/// What two rectangles have in common.
pub fn overlap(a: PixelRect, b: PixelRect) -> Option<PixelRect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (r, d) = (
        (a.x + a.width).min(b.x + b.width),
        (a.y + a.height).min(b.y + b.height),
    );
    (r > x && d > y).then(|| PixelRect {
        x,
        y,
        width: r - x,
        height: d - y,
    })
}
