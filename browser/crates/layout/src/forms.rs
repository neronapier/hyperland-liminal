//! Form fields: what they say and how they are drawn. Their text is a box inside with lines like any other, so the
//! caret, the selection and scrolling are the same as in the rest of the page.
use crate::{
    Resources,
    background::Edged,
    dates,
    flow::Flow,
    tree::{BoxId, Replaced},
};
use lb_css::{
    ComputedStyle,
    style::{Appearance, Direction},
};
use lb_dom::{Document, NodeId};
use lb_gfx::{Color, Corners, Item, Paint, Path, Point, Rect};
use std::sync::Arc;

/// The arrow of a `<select>`, with its space.
pub const ARROW: f32 = 18.0;

pub fn kind(d: &Document, n: NodeId) -> String {
    d.element(n)
        .and_then(|e| e.attribute("type"))
        .unwrap_or("text")
        .to_ascii_lowercase()
}

/// The text of the `<input>` that are buttons.
pub fn button_label(d: &Document, n: NodeId) -> Option<String> {
    let own = d.element(n)?.attribute("value").map(str::to_owned);
    match kind(d, n).as_str() {
        "submit" => Some(own.unwrap_or_else(|| say("Enviar", "Submit").into())),
        "reset" => Some(own.unwrap_or_else(|| say("Restablecer", "Reset").into())),
        "button" => Some(own.unwrap_or_default()),
        _ => None,
    }
}

fn say(spanish: &'static str, english: &'static str) -> &'static str {
    if dates::spanish() { spanish } else { english }
}

pub fn file_button(d: &Document, n: NodeId) -> &'static str {
    let many = d
        .element(n)
        .is_some_and(|e| e.attribute("multiple").is_some());
    if many {
        say("Elegir archivos", "Choose files")
    } else {
        say("Elegir archivo", "Choose file")
    }
}

pub fn no_file() -> &'static str {
    say("Ningún archivo seleccionado", "No file chosen")
}

/// What is written in a field and can be changed.
pub fn value(d: &Document, r: &dyn Resources, n: NodeId) -> String {
    let kind = kind(d, n);
    if dates::is_date(&kind) && d.element(n).is_some_and(|e| e.name == "input") {
        // Being written, it is already as it is seen.
        return match r.value(n) {
            Some(v) if v.is_empty() || dates::number(&kind, &v).is_none() => v,
            Some(v) => dates::shown(&kind, &v),
            None => {
                let own = d.element(n).and_then(|e| e.attribute("value"));
                dates::shown(&kind, own.unwrap_or_default())
            }
        };
    }
    r.value(n).unwrap_or_else(|| match d.element(n) {
        Some(e) if e.name == "textarea" => d.text(n),
        Some(e) => e
            .attribute("value")
            .unwrap_or_default()
            .replace(['\n', '\r'], ""),
        None => String::new(),
    })
}

/// What is said when there is nothing written.
pub fn hint(d: &Document, n: NodeId) -> String {
    let own = d.element(n).and_then(|e| e.attribute("placeholder"));
    match (own, kind(d, n).as_str()) {
        (_, k) if dates::is_date(k) => dates::blank(k),
        (Some(p), _) => p.to_owned(),
        _ => String::new(),
    }
}

/// The label of an `<option>`.
pub fn label(d: &Document, n: NodeId) -> String {
    match d.element(n).and_then(|e| e.attribute("label")) {
        Some(l) if !l.is_empty() => l.to_owned(),
        _ => {
            let text = d.text(n);
            text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
        }
    }
}

pub fn options(d: &Document, select: NodeId) -> impl Iterator<Item = NodeId> {
    d.subtree(select)
        .skip(1)
        .filter(|n| d.element(*n).is_some_and(|e| e.name == "option"))
}

pub fn is_chosen(d: &Document, r: &dyn Resources, option: NodeId) -> bool {
    r.checked(option).unwrap_or_else(|| {
        d.element(option)
            .is_some_and(|e| e.attribute("selected").is_some())
    })
}

/// The label that a closed `<select>` shows.
pub fn chosen(d: &Document, r: &dyn Resources, select: NodeId) -> String {
    let all = || options(d, select);
    let enabled = |n: &NodeId| {
        d.element(*n)
            .is_some_and(|e| e.attribute("disabled").is_none())
    };
    all()
        .filter(|n| is_chosen(d, r, *n))
        .last()
        .or_else(|| all().find(enabled))
        .map(|n| label(d, n))
        .unwrap_or_default()
}

/// How many rows a `<select>` shows; `None` if it is one that opens.
pub fn rows(d: &Document, n: NodeId) -> Option<usize> {
    let e = d.element(n)?;
    let many = e.attribute("multiple").is_some();
    let rows = e
        .attribute("size")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(if many { 4 } else { 1 })
        .min(100);
    (many || rows > 1).then_some(rows)
}

/// What is drawn in a field besides its text.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Check,
    Radio,
    Mixed,
    /// The arrow of a list.
    Arrow,
    /// From 0 to 1.
    Range(f32),
    Progress(Option<f32>),
    /// How far, and if it is fine, not so much or bad.
    Meter(f32, u8),
    Color(Color),
    /// What opens the calendar or the hours of a date.
    Calendar,
    Clock,
    /// An option that is chosen in an open list.
    Chosen,
}

pub struct Field {
    look: Look,
    disabled: bool,
}

pub fn field(e: &Flow, id: BoxId, kind: Replaced) -> Option<Field> {
    let b = e.get(id);
    let (d, n) = (e.document, b.node?);
    let el = d.element(n)?;
    if b.style.layout.appearance == Appearance::None {
        return None;
    }
    let number = |name: &str| {
        el.attribute(name)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
    };
    let look = match kind {
        Replaced::Check => {
            let on = e
                .resources
                .checked(n)
                .unwrap_or_else(|| el.attribute("checked").is_some());
            if el.attribute("indeterminate").is_some() {
                Look::Mixed
            } else if !on {
                return None;
            } else if self::kind(d, n) == "radio" {
                Look::Radio
            } else {
                Look::Check
            }
        }
        Replaced::Select => Look::Arrow,
        Replaced::Range => {
            if !b.children.is_empty() {
                // The page draws it.
                return None;
            }
            Look::Range(done(d, e.resources, n))
        }
        Replaced::Progress => {
            let most = number("max").filter(|m| *m > 0.0).unwrap_or(1.0);
            Look::Progress(number("value").map(|v| (v / most).clamp(0.0, 1.0)))
        }
        Replaced::Meter => {
            let least = number("min").unwrap_or(0.0);
            let most = number("max").unwrap_or(1.0).max(least);
            let v = number("value").unwrap_or(0.0).clamp(least, most);
            let low = number("low").unwrap_or(least).clamp(least, most);
            let high = number("high").unwrap_or(most).clamp(low, most);
            let best = number("optimum")
                .unwrap_or((least + most) / 2.0)
                .clamp(least, most);
            let zone = |v: f32| u8::from(v >= low) + u8::from(v > high);
            Look::Meter(share(v, least, most), zone(v).abs_diff(zone(best)))
        }
        Replaced::ColorField => {
            let c = simple_color(&value(d, e.resources, n)).unwrap_or(Color::BLACK);
            Look::Color(c)
        }
        Replaced::Field => match self::kind(d, n).as_str() {
            "time" => Look::Clock,
            k if dates::is_date(k) => Look::Calendar,
            _ => return None,
        },
        _ => return None,
    };
    Some(Field {
        look,
        disabled: el.attribute("disabled").is_some(),
    })
}

/// How far a slider is, from 0 to 1.
pub fn done(d: &Document, r: &dyn Resources, n: NodeId) -> f32 {
    let number = |a: &str| {
        let v = d.element(n)?.attribute(a)?.trim().parse::<f32>().ok()?;
        v.is_finite().then_some(v)
    };
    let least = number("min").unwrap_or(0.0);
    let most = number("max").unwrap_or(100.0).max(least);
    let v = value(d, r, n).trim().parse::<f32>().ok();
    let v = v.unwrap_or((least + most) / 2.0).clamp(least, most);
    share(v, least, most)
}

/// The mark of an option that is chosen.
pub fn option(e: &Flow, id: BoxId) -> Option<Field> {
    let b = e.get(id);
    (b.tag.as_deref() == Some("option") && is_chosen(e.document, e.resources, b.node?)).then_some(
        Field {
            look: Look::Chosen,
            disabled: false,
        },
    )
}

fn share(v: f32, least: f32, most: f32) -> f32 {
    if most > least {
        (v - least) / (most - least)
    } else {
        0.0
    }
}

const fn rgb(r: f32, g: f32, b: f32) -> Color {
    Color { r, g, b, a: 1.0 }
}

/// Only `#rrggbb`, as the standard says.
fn simple_color(v: &str) -> Option<Color> {
    let v = v.trim().strip_prefix('#').filter(|v| v.len() == 6)?;
    let v = u32::from_str_radix(v, 16).ok()?;
    let part = |n: u32| ((v >> n) & 255) as f32 / 255.0;
    Some(rgb(part(16), part(8), part(0)))
}

fn faded(c: Color, a: f32) -> Color {
    Color { a: c.a * a, ..c }
}

fn bright(c: Color) -> bool {
    0.299 * c.r + 0.587 * c.g + 0.114 * c.b > 0.6
}

fn fill(out: &mut Vec<Item>, rect: Rect, radius: f32, color: Color) {
    out.push(Item::Fill {
        rect,
        corners: Corners([(radius, radius); 4]),
        paint: Paint::Solid(color),
    });
}

fn path(out: &mut Vec<Item>, path: Path, color: Color) {
    out.push(Item::Path {
        path: Arc::new(path),
        paint: Paint::Solid(color),
        even_odd: false,
    });
}

/// A line of this width through these points, with its corners cut straight.
fn stroke(points: [Point; 3], width: f32) -> Path {
    let half = width / 2.0;
    let side = |a: Point, b: Point| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = dx.hypot(dy).max(0.001);
        (-dy / l * half, dx / l * half)
    };
    let [a, b, c] = points;
    let (n, m) = (side(a, b), side(b, c));
    // Where both borders meet.
    let k = half * half / (half * half + (n.0 * m.0 + n.1 * m.1)).max(0.01);
    let j = ((n.0 + m.0) * k, (n.1 + m.1) * k);
    let at = |p: Point, v: (f32, f32), s: f32| Point {
        x: p.x + v.0 * s,
        y: p.y + v.1 * s,
    };
    Path::polygon(&[
        at(a, n, 1.0),
        at(b, j, 1.0),
        at(c, m, 1.0),
        at(c, m, -1.0),
        at(b, j, -1.0),
        at(a, n, -1.0),
    ])
}

impl Field {
    pub fn draw(&self, out: &mut Vec<Item>, s: &ComputedStyle, area: Rect, e: &Edged) {
        let text = crate::background::col(s.text_color());
        let dark = bright(text);
        let own = s
            .text
            .accent_color
            .as_ref()
            .map(|c| crate::background::col(s.color(c)));
        let usual = if dark {
            rgb(0.38, 0.65, 0.98)
        } else {
            rgb(0.0, 0.376, 0.875)
        };
        let mut accent = own.unwrap_or(usual);
        if self.disabled {
            accent = rgb(0.55, 0.55, 0.55);
        }
        let over = if bright(accent) {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let quiet = if dark {
            rgb(0.35, 0.35, 0.38)
        } else {
            rgb(0.85, 0.86, 0.88)
        };
        let r = e.rect;
        let rtl = s.text.direction == Direction::Rtl;
        match self.look {
            Look::Check | Look::Mixed => {
                out.push(Item::Fill {
                    rect: r,
                    corners: e.corners,
                    paint: Paint::Solid(accent),
                });
                let at = |x: f32, y: f32| Point {
                    x: r.x + r.width * x,
                    y: r.y + r.height * y,
                };
                let w = r.width.min(r.height) * 0.14;
                if self.look == Look::Mixed {
                    let h = w.max(1.0);
                    let bar = Rect::new(
                        r.x + r.width * 0.23,
                        r.y + (r.height - h) / 2.0,
                        r.width * 0.54,
                        h,
                    );
                    fill(out, bar, h / 2.0, over);
                } else {
                    let points = [at(0.22, 0.52), at(0.42, 0.72), at(0.79, 0.3)];
                    path(out, stroke(points, w), over);
                }
            }
            Look::Radio => {
                let size = r.width.min(r.height);
                fill(out, r, size / 2.0, accent);
                let i = size * 0.31;
                fill(out, r.grown([-i; 4]), size / 2.0 - i, over);
            }
            Look::Arrow => {
                let x = if rtl {
                    area.x + 5.0
                } else {
                    area.right() - 5.0
                };
                let y = area.y + area.height / 2.0;
                let points = [(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)].map(|(dx, dy)| Point {
                    x: x + dx,
                    y: y + dy,
                });
                path(out, stroke(points, 1.6), faded(text, 0.75));
            }
            Look::Range(at) => {
                let size = area.height.min(16.0);
                let y = area.y + area.height / 2.0;
                let at = if rtl { 1.0 - at } else { at };
                let x = area.x + size / 2.0 + (area.width - size).max(0.0) * at;
                fill(out, Rect::new(area.x, y - 2.0, area.width, 4.0), 2.0, quiet);
                let done = if rtl {
                    Rect::new(x, y - 2.0, area.right() - x, 4.0)
                } else {
                    Rect::new(area.x, y - 2.0, x - area.x, 4.0)
                };
                fill(out, done, 2.0, accent);
                let thumb = Rect::new(x - size / 2.0, y - size / 2.0, size, size);
                fill(out, thumb, size / 2.0, accent);
            }
            Look::Progress(_) | Look::Meter(..) => {
                let h = area.height.min(8.0);
                let bar = Rect::new(area.x, area.y + (area.height - h) / 2.0, area.width, h);
                fill(out, bar, h / 2.0, quiet);
                let (from, to, color) = match self.look {
                    Look::Meter(v, zone) => {
                        let color = match zone {
                            0 => rgb(0.18, 0.6, 0.3),
                            1 => rgb(0.9, 0.65, 0.1),
                            _ => rgb(0.8, 0.2, 0.18),
                        };
                        (0.0, v, color)
                    }
                    Look::Progress(Some(v)) => (0.0, v, accent),
                    // Nobody knows how much is left.
                    _ => (0.3, 0.7, accent),
                };
                let (from, to) = if rtl {
                    (1.0 - to, 1.0 - from)
                } else {
                    (from, to)
                };
                if to > from {
                    let x = bar.x + bar.width * from;
                    let part = Rect::new(x, bar.y, bar.width * (to - from), h);
                    fill(out, part, h / 2.0, color);
                }
            }
            Look::Color(c) => fill(out, area.grown([-2.0; 4]), 2.0, c),
            Look::Calendar | Look::Clock => {
                let x = if rtl { area.x } else { area.right() - 14.0 };
                let y = area.y + ((area.height - 14.0) / 2.0).round();
                let ink = faded(text, if self.disabled { 0.4 } else { 0.75 });
                let at = |dx: f32, dy: f32| Point {
                    x: x + dx,
                    y: y + dy,
                };
                let ring = |out: &mut Vec<Item>, radius: f32| {
                    out.push(Item::Border {
                        rect: Rect::new(x + 1.0, y + 1.0, 12.0, 12.0),
                        corners: Corners([(radius, radius); 4]),
                        widths: [1.4; 4],
                        colors: [ink; 4],
                        styles: [lb_gfx::Line::Solid; 4],
                    });
                };
                if self.look == Look::Clock {
                    ring(out, 6.0);
                    let hands = [at(7.0, 3.8), at(7.0, 7.3), at(9.4, 8.6)];
                    path(out, stroke(hands, 1.3), ink);
                } else {
                    ring(out, 2.5);
                    fill(out, Rect::new(x + 1.0, y + 3.8, 12.0, 1.4), 0.0, ink);
                    for i in 0..3 {
                        let d = Rect::new(x + 3.7 + i as f32 * 2.6, y + 7.0, 1.6, 1.6);
                        fill(out, d, 0.8, ink);
                    }
                }
            }
            Look::Chosen => fill(out, r, 0.0, faded(accent, 0.25)),
        }
    }
}
