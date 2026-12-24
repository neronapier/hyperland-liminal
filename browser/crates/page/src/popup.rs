//! What a control opens over the page: the list of a `<select>`, a calendar, the hours or the colors.
use crate::{
    draw::{Align, Canvas, alpha, contains, rect, rgb},
    events::{Event, Target},
    forms::{input_type, is_disabled, options},
    pickers::{Act, Calendar, Clock, Colors, Look, Picker},
    protocol::Mods,
    state::{State, attribute, has_attribute, tag},
    web::internals::name_of,
    world::Run,
};
use lb_dom::NodeId;
use lb_gfx::{Point, Rect};
use lb_layout::{Size, dates};

const ROW: f32 = 30.0;
const PAD: f32 = 5.0;

/// The line with the name of the control.
const TITLE: f32 = 24.0;

pub enum Popup {
    List(List),
    Picker(Open),
}

/// A picker, and whose it is.
pub struct Open {
    of: NodeId,
    rect: Rect,
    name: String,
    /// The value it had before.
    before: String,
    picker: Picker,
}

/// Under a control, or over it if there is more room.
fn place(s: &State, of: Rect, size: Size) -> Rect {
    let view = s.viewport();
    let (below, above) = (view.height - of.bottom() - 8.0, of.y - 8.0);
    let y = if below < size.height && above > below {
        (of.y - size.height - 3.0).max(4.0)
    } else {
        (of.bottom() + 3.0).min((view.height - size.height - 4.0).max(4.0))
    };
    let x = of.x.min(view.width - size.width - 4.0).max(4.0);
    rect(x, y, size.width, size.height)
}

impl Open {
    fn new(s: &mut State, n: NodeId, keyboard: bool) -> Option<Self> {
        s.relayout();
        let of = s.layout.bounding_rect(&s.scroll, n)?;
        let kind = input_type(&s.doc, n);
        let value = s.value_of(n);
        let number = dates::number(&kind, &value);
        let mut picker = match kind.as_str() {
            "color" => {
                let list = attribute(&s.doc, n, "list").and_then(|l| s.doc.by_id(l));
                let all = list.map(|l| options(&s.doc, l)).unwrap_or_default();
                let mut chips = vec![];
                for o in all.into_iter().take(64) {
                    let v = s.option_value(o).trim().to_ascii_lowercase();
                    let good = v.len() == 7
                        && v.starts_with('#')
                        && v[1..].bytes().all(|b| b.is_ascii_hexdigit());
                    if good && chips.len() < 32 {
                        chips.push(v);
                    }
                }
                Picker::Colors(Colors::new(&value, chips))
            }
            "time" => {
                let limits = s.limits(n)?;
                Picker::Hours(Clock::new(number, limits.step, Some(limits)))
            }
            k if dates::is_date(k) => {
                let clear = !has_attribute(&s.doc, n, "required");
                Picker::Days(Box::new(Calendar::new(k, number, s.limits(n)?, clear)))
            }
            _ => return None,
        };
        if keyboard {
            picker.by_keyboard();
        }
        let name = name_of(s, n);
        let mut size = picker.size();
        if !name.is_empty() {
            size.height += TITLE;
        }
        Some(Self {
            of: n,
            rect: place(s, of, size),
            name,
            before: value,
            picker,
        })
    }

    /// Where the picker starts, under the name.
    fn body(&self) -> Rect {
        let top = if self.name.is_empty() { 0.0 } else { TITLE };
        self.rect.grown([-top, 0.0, 0.0, 0.0])
    }

    fn inside(&self, at: Point) -> Point {
        let r = self.body();
        Point {
            x: at.x - r.x,
            y: at.y - r.y,
        }
    }

    fn draw(&self, s: &State) -> lb_gfx::DisplayList {
        let look = look(s, self.of);
        let mut c = Canvas::new(&s.fonts, "");
        c.shadow(self.rect, 10.0, 22.0, 6.0, alpha(rgb(0), 0.25));
        c.fill(self.rect, 10.0, look.paper);
        c.stroke(self.rect, 10.0, 1.0, look.edge);
        if !self.name.is_empty() {
            let r = rect(
                self.rect.x + 12.0,
                self.rect.y + 7.0,
                self.rect.width - 24.0,
                TITLE - 4.0,
            );
            let ink = alpha(look.ink, 0.7);
            c.text(&self.name, r, 12.0, 600.0, ink, Align::Left);
        }
        self.picker.draw(&mut c, self.body(), &look);
        c.list
    }
}

/// As the control it comes from, that may be light in a dark window.
fn look(s: &State, n: NodeId) -> Look {
    let style = s.engine.styles().get(n);
    let accent = style.and_then(|x| Some(x.color(x.text.accent_color.as_ref()?)));
    let accent = accent.map(|c| lb_gfx::Color {
        r: c.r,
        g: c.g,
        b: c.b,
        a: 1.0,
    });
    Look::new(style.is_some_and(|x| x.text.dark), accent)
}

impl Popup {
    fn rect(&self) -> Rect {
        match self {
            Self::List(l) => l.rect,
            Self::Picker(p) => p.rect,
        }
    }
}

pub struct List {
    pub select: NodeId,
    rect: Rect,
    rows: Vec<Row>,
    over: Option<usize>,
    scroll: f32,
}

struct Row {
    node: NodeId,
    text: String,
    /// The name of a group: it cannot be chosen.
    title: bool,
    off: bool,
    inside: bool,
}

impl List {
    fn new(s: &mut State, select: NodeId) -> Option<Self> {
        s.relayout();
        let of = s.layout.bounding_rect(&s.scroll, select)?;
        let mut rows = vec![];
        for n in s.doc.subtree(select).skip(1) {
            let title = tag(&s.doc, n) == "optgroup";
            if !title && tag(&s.doc, n) != "option" {
                continue;
            }
            let text = match attribute(&s.doc, n, "label") {
                Some(l) => l.to_string(),
                None => s
                    .doc
                    .text(n)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            };
            let inside = s
                .doc
                .parent(n)
                .is_some_and(|p| tag(&s.doc, p) == "optgroup");
            rows.push(Row {
                node: n,
                text,
                title,
                off: is_disabled(&s.doc, n),
                inside,
            });
        }
        if rows.is_empty() {
            return None;
        }
        let view = s.viewport();
        let c = Canvas::new(&s.fonts, "");
        let widest = rows
            .iter()
            .take(500)
            .map(|r| c.measure(&r.text, 14.0, 400.0))
            .fold(0.0, f32::max);
        let width = (widest + 44.0).max(of.width).min(view.width - 8.0);
        let full = rows.len() as f32 * ROW + PAD * 2.0;
        let (below, above) = (view.height - of.bottom() - 8.0, of.y - 8.0);
        let up = below < full.min(200.0) && above > below;
        let room = if up { above } else { below };
        let height = full.min(room).clamp(ROW + PAD * 2.0, 420.0);
        let y = if up {
            of.y - height - 3.0
        } else {
            of.bottom() + 3.0
        };
        let x = of.x.min(view.width - width - 4.0).max(4.0);
        let chosen = s.selected(select).first().copied();
        let over = rows.iter().position(|r| Some(r.node) == chosen);
        let mut p = Self {
            select,
            rect: rect(x, y, width, height),
            rows,
            over,
            scroll: 0.0,
        };
        p.reveal();
        Some(p)
    }

    fn reveal(&mut self) {
        let room = self.rect.height - PAD * 2.0;
        if let Some(i) = self.over {
            let top = i as f32 * ROW;
            self.scroll = self.scroll.clamp((top + ROW - room).max(0.0), top.max(0.0));
        }
    }

    fn row_at(&self, p: Point) -> Option<usize> {
        let i = ((p.y - self.rect.y - PAD + self.scroll) / ROW).floor();
        (contains(self.rect, p) && i >= 0.0 && (i as usize) < self.rows.len()).then_some(i as usize)
    }

    fn step(&mut self, by: i32) {
        let n = self.rows.len() as i32;
        let mut i = self.over.map_or(if by > 0 { -1 } else { n }, |i| i as i32);
        loop {
            i += by.signum();
            if !(0..n).contains(&i) {
                return;
            }
            if self.rows[i as usize].usable() {
                break;
            }
        }
        self.over = Some(i as usize);
        self.reveal();
    }

    fn draw(&self, s: &State) -> lb_gfx::DisplayList {
        let Look {
            paper, ink, edge, ..
        } = look(s, self.select);
        let mut c = Canvas::new(&s.fonts, "");
        c.shadow(self.rect, 8.0, 18.0, 4.0, alpha(rgb(0), 0.25));
        c.fill(self.rect, 8.0, paper);
        c.stroke(self.rect, 8.0, 1.0, edge);
        c.clip(self.rect.grown([-1.0; 4]), 7.0);
        for (i, r) in self.rows.iter().enumerate() {
            let y = self.rect.y + PAD + i as f32 * ROW - self.scroll;
            if y + ROW < self.rect.y || y > self.rect.bottom() {
                continue;
            }
            if self.over == Some(i) && r.usable() {
                c.fill(
                    rect(self.rect.x + PAD, y, self.rect.width - PAD * 2.0, ROW),
                    5.0,
                    alpha(ink, 0.1),
                );
            }
            let left = if r.inside { 28.0 } else { 16.0 };
            let color = if r.off || r.title {
                alpha(ink, 0.62)
            } else {
                ink
            };
            let place = rect(self.rect.x + left, y, self.rect.width - left - 12.0, ROW);
            c.text(
                &r.text,
                place,
                14.0,
                if r.title { 600.0 } else { 400.0 },
                color,
                Align::Left,
            );
        }
        c.pop();
        c.list
    }
}

impl Row {
    fn usable(&self) -> bool {
        !self.title && !self.off
    }
}

impl Run<'_> {
    /// The list or the picker of a control, if it has one.
    pub fn open_popup(&mut self, n: NodeId) {
        let mut s = self.w.state.borrow_mut();
        if s.is_off(n) || has_attribute(&s.doc, n, "readonly") {
            return;
        }
        let keyboard = self.w.web.pointer.borrow().buttons == 0 && s.style_state.focus_visible;
        let open = if tag(&s.doc, n) == "select" {
            List::new(&mut s, n).map(Popup::List)
        } else {
            Open::new(&mut s, n, keyboard).map(Popup::Picker)
        };
        drop(s);
        *self.w.web.popup.borrow_mut() = open;
        self.redraw_popup();
    }

    fn redraw_popup(&mut self) {
        let mut s = self.w.state.borrow_mut();
        let list = self.w.web.popup.borrow().as_ref().map(|p| match p {
            Popup::List(l) => l.draw(&s),
            Popup::Picker(p) => p.draw(&s),
        });
        s.overlay = list;
        s.stale_paint = true;
    }

    /// Closes it, with what is chosen in a list.
    fn choose_row(&mut self, row: Option<usize>) {
        let Some(p) = self.w.web.popup.borrow_mut().take() else {
            return;
        };
        self.redraw_popup();
        match p {
            Popup::List(p) => {
                if let Some(r) = row.and_then(|i| p.rows.get(i)).filter(|r| r.usable()) {
                    self.choose(p.select, r.node);
                }
            }
            Popup::Picker(p) => {
                // While it was open the page only got `input`.
                let changed = self.w.state.borrow().value_of(p.of) != p.before;
                if changed {
                    self.fire(Target::Node(p.of), Event::bubbling("change"));
                }
            }
        }
    }

    fn acted(&mut self, act: Act) {
        let of = match &*self.w.web.popup.borrow() {
            Some(Popup::Picker(p)) => p.of,
            _ => return,
        };
        let (value, close) = match act {
            Act::Nothing => return,
            Act::Draw => (None, false),
            Act::Set(v) => (Some(v), false),
            Act::Done(v) => (Some(v), true),
            Act::Close => (None, true),
        };
        if let Some(v) = value {
            self.write(of, &v, false);
        }
        if close {
            self.choose_row(None);
        } else {
            self.redraw_popup();
        }
    }

    /// `true` if there was one: the press was for it.
    pub fn press_popup(&mut self, at: Point) -> bool {
        let act = match &mut *self.w.web.popup.borrow_mut() {
            None => return false,
            Some(p) if !contains(p.rect(), at) => None,
            Some(Popup::List(p)) => match p.row_at(at) {
                Some(i) if p.rows[i].usable() => Some(Err(i)),
                _ => return true,
            },
            Some(Popup::Picker(p)) => {
                let at = p.inside(at);
                Some(Ok(p.picker.press(at)))
            }
        };
        match act {
            None => self.choose_row(None),
            Some(Err(row)) => self.choose_row(Some(row)),
            Some(Ok(act)) => self.acted(act),
        }
        true
    }

    pub fn release_popup(&mut self) {
        if let Some(Popup::Picker(p)) = &mut *self.w.web.popup.borrow_mut() {
            p.picker.release();
        }
    }

    pub fn popup_over(&mut self, at: Point) -> bool {
        let act = match &mut *self.w.web.popup.borrow_mut() {
            None => return false,
            Some(Popup::List(p)) => {
                let over = p.row_at(at);
                if over == p.over || over.is_none() {
                    return true;
                }
                p.over = over;
                None
            }
            Some(Popup::Picker(p)) => {
                let at = p.inside(at);
                Some(p.picker.moved(at))
            }
        };
        match act {
            None => self.redraw_popup(),
            Some(a) => self.acted(a),
        }
        true
    }

    pub fn popup_wheel(&mut self, at: Point, dy: f32) -> bool {
        let act = match &mut *self.w.web.popup.borrow_mut() {
            None => return false,
            Some(Popup::List(p)) => {
                let max = (p.rows.len() as f32 * ROW + PAD * 2.0 - p.rect.height).max(0.0);
                p.scroll = (p.scroll + dy).clamp(0.0, max);
                None
            }
            Some(Popup::Picker(p)) => {
                let at = p.inside(at);
                Some(p.picker.wheel(at, dy))
            }
        };
        match act {
            None => self.redraw_popup(),
            Some(a) => self.acted(a),
        }
        true
    }

    pub fn popup_key(&mut self, key: &str, mods: Mods) -> bool {
        let over = match &mut *self.w.web.popup.borrow_mut() {
            None => return false,
            Some(Popup::Picker(p)) => Err(p.picker.key(key, mods)),
            Some(Popup::List(p)) => {
                match key {
                    "ArrowDown" => p.step(1),
                    "ArrowUp" => p.step(-1),
                    "Home" => {
                        p.over = None;
                        p.step(1);
                    }
                    "End" => {
                        p.over = None;
                        p.step(-1);
                    }
                    // To the next one that starts with that letter.
                    k if k.chars().count() == 1 && k != " " => {
                        let k = k.to_lowercase();
                        let from = p.over.map_or(0, |i| i + 1);
                        let n = p.rows.len();
                        let next = (0..n).map(|i| (from + i) % n).find(|i| {
                            p.rows[*i].usable() && p.rows[*i].text.to_lowercase().starts_with(&k)
                        });
                        p.over = next.or(p.over);
                        p.reveal();
                    }
                    _ => {}
                }
                Ok(p.over)
            }
        };
        let over = match over {
            Ok(o) => o,
            Err(act) => {
                self.acted(act);
                return true;
            }
        };
        match key {
            "Enter" | " " | "Tab" => self.choose_row(over),
            "Escape" => self.choose_row(None),
            _ => self.redraw_popup(),
        }
        true
    }
}
