//! The list of a `<select>`: the browser draws it over the page.
use crate::{
    draw::{Align, Canvas, alpha, contains, rect, rgb},
    forms::{is_disabled, options},
    state::{State, attribute, tag},
    world::Run,
};
use lb_dom::NodeId;
use lb_gfx::{Point, Rect};

const ROW: f32 = 30.0;
const PAD: f32 = 5.0;

pub struct Popup {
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

impl Popup {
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
        // As the control it comes from, that may be light in a dark window.
        let dark = s
            .engine
            .styles()
            .get(self.select)
            .is_some_and(|x| x.text.dark);
        let (paper, ink, edge) = if dark {
            (rgb(0x26_27_2b), rgb(0xec_ec_ee), rgb(0x45_46_4c))
        } else {
            (rgb(0xff_ff_ff), rgb(0x1c_1c_1f), rgb(0xcf_cf_d4))
        };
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
    pub fn open_popup(&mut self, select: NodeId) {
        let mut s = self.w.state.borrow_mut();
        if is_disabled(&s.doc, select) || options(&s.doc, select).is_empty() {
            return;
        }
        *self.w.web.popup.borrow_mut() = Popup::new(&mut s, select);
        drop(s);
        self.redraw_popup();
    }

    fn redraw_popup(&mut self) {
        let mut s = self.w.state.borrow_mut();
        let list = self.w.web.popup.borrow().as_ref().map(|p| p.draw(&s));
        s.overlay = list;
        s.stale_paint = true;
    }

    fn choose_row(&mut self, row: Option<usize>) {
        let Some(p) = self.w.web.popup.borrow_mut().take() else {
            return;
        };
        self.redraw_popup();
        if let Some(r) = row.and_then(|i| p.rows.get(i)).filter(|r| r.usable()) {
            self.choose(p.select, r.node);
        }
    }

    /// `true` if there was one: the press was for it.
    pub fn close_popup(&mut self, at: Point) -> bool {
        let hit = match &*self.w.web.popup.borrow() {
            None => return false,
            Some(p) => (contains(p.rect, at), p.row_at(at)),
        };
        match hit {
            (true, Some(i)) => {
                let ok = self
                    .w
                    .web
                    .popup
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.rows[i].usable());
                if ok {
                    self.choose_row(Some(i));
                }
            }
            (true, None) => {}
            _ => self.choose_row(None),
        }
        true
    }

    pub fn popup_over(&mut self, at: Point) -> bool {
        {
            let mut p = self.w.web.popup.borrow_mut();
            let Some(p) = &mut *p else { return false };
            let over = p.row_at(at);
            if over == p.over || over.is_none() {
                return true;
            }
            p.over = over;
        }
        self.redraw_popup();
        true
    }

    pub fn popup_wheel(&mut self, dy: f32) -> bool {
        {
            let mut p = self.w.web.popup.borrow_mut();
            let Some(p) = &mut *p else { return false };
            let max = (p.rows.len() as f32 * ROW + PAD * 2.0 - p.rect.height).max(0.0);
            p.scroll = (p.scroll + dy).clamp(0.0, max);
        }
        self.redraw_popup();
        true
    }

    pub fn popup_key(&mut self, key: &str) -> bool {
        let over = match &mut *self.w.web.popup.borrow_mut() {
            None => return false,
            Some(p) => {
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
                p.over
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
