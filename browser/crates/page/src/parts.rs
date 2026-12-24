//! Writing dates and times: each number apart, as they are read, and the arrows change them.
use crate::{
    events::{Event, Target},
    forms::input_type,
    protocol::Mods,
    state::State,
    world::Run,
};
use lb_dom::NodeId;
use lb_gfx::Point;
use lb_layout::{
    TextPosition,
    dates::{self, Unit},
};
use std::ops::Range;

#[derive(Debug)]
pub struct Parts {
    kind: String,
    units: Vec<(&'static str, Unit)>,
    values: Vec<Option<i64>>,
    /// The one that is being written, and how many digits it has got.
    at: usize,
    typed: usize,
}

impl Parts {
    fn new(kind: &str, value: &str, seconds: bool) -> Self {
        let units = dates::units(kind, seconds, dates::spanish());
        let known = dates::split(kind, value).unwrap_or_default();
        let values = units
            .iter()
            .map(|u| known.iter().find(|k| k.0 == u.1).map(|k| k.1))
            .collect();
        Self {
            kind: kind.into(),
            units,
            values,
            at: 0,
            typed: 0,
        }
    }

    fn get(&self, u: Unit) -> Option<i64> {
        let i = self.units.iter().position(|x| x.1 == u)?;
        self.values[i]
    }

    fn written(&self) -> (String, Vec<Range<usize>>) {
        dates::written(&self.units, |u| self.get(u), dates::spanish())
    }

    pub fn text(&self) -> String {
        self.written().0
    }

    pub fn is_empty(&self) -> bool {
        self.values.iter().all(Option::is_none)
    }

    /// The value, if all of it is written and there is such a date.
    pub fn value(&self) -> Option<String> {
        let g = |u| self.get(u);
        let time = || {
            let (h, m) = (g(Unit::Hour)?, g(Unit::Minute)?);
            let seconds = self.units.iter().any(|u| u.1 == Unit::Second);
            Some(if seconds {
                format!("{h:02}:{m:02}:{:02}", g(Unit::Second)?)
            } else {
                format!("{h:02}:{m:02}")
            })
        };
        let day = || {
            let (y, m, d) = (g(Unit::Year)?, g(Unit::Month)?, g(Unit::Day)?);
            Some(format!("{y:04}-{m:02}-{d:02}"))
        };
        let t = match self.kind.as_str() {
            "date" => day()?,
            "month" => format!("{:04}-{:02}", g(Unit::Year)?, g(Unit::Month)?),
            "week" => format!("{:04}-W{:02}", g(Unit::Year)?, g(Unit::Week)?),
            "time" => time()?,
            _ => format!("{}T{}", day()?, time()?),
        };
        dates::number(&self.kind, &t).is_some().then_some(t)
    }

    /// Another number in its place. `true`: it is complete, and the next one comes.
    fn digit(&mut self, d: i64) -> bool {
        let u = self.units[self.at].1;
        let (least, most) = u.range();
        let old = if self.typed == 0 {
            0
        } else {
            self.values[self.at].unwrap_or(0)
        };
        let mut v = old * 10 + d;
        if v > most {
            (v, self.typed) = (d, 0);
        }
        self.typed += 1;
        // Of a 0 there is still nothing to know, unless it is a time.
        self.values[self.at] = (v >= least || self.typed < u.digits()).then_some(v);
        let full = self.typed >= u.digits() || v * 10 > most;
        if full && v < least {
            self.values[self.at] = None;
        }
        full
    }

    fn turn(&mut self, by: i64, today: &[(Unit, i64)]) {
        let u = self.units[self.at].1;
        let (least, most) = u.range();
        let now = today.iter().find(|t| t.0 == u).map_or(least, |t| t.1);
        let next = match self.values[self.at] {
            // From nothing, today.
            None => now,
            Some(v) if v + by > most => least,
            Some(v) if v + by < least => most,
            Some(v) => v + by,
        };
        (self.values[self.at], self.typed) = (Some(next), 0);
    }

    fn go(&mut self, to: usize) {
        // A lone 0 is not a day nor a month.
        let (least, _) = self.units[self.at].1.range();
        if self.values[self.at].is_some_and(|v| v < least) {
            self.values[self.at] = None;
        }
        (self.at, self.typed) = (to.min(self.units.len() - 1), 0);
    }
}

/// The numbers of now, for each kind.
fn today() -> Vec<(Unit, i64)> {
    let now = lb_js::local_now();
    let mut all = dates::split("datetime-local", &dates::text("datetime-local", now));
    let week = dates::split("week", &dates::text("week", now));
    if let (Some(a), Some(w)) = (&mut all, week) {
        a.extend(w.into_iter().filter(|x| x.0 == Unit::Week));
    }
    all.unwrap_or_default()
}

impl State {
    pub fn is_date(&self, n: NodeId) -> bool {
        crate::state::tag(&self.doc, n) == "input" && dates::is_date(&input_type(&self.doc, n))
    }

    /// Starts to write in it, if it was not being written.
    pub fn open_parts(&mut self, n: NodeId) {
        if self.shown.parts.contains_key(&n) || !self.is_date(n) {
            return;
        }
        let p = self.new_parts(n);
        self.shown.parts.insert(n, p);
        self.stale_layout = true;
    }

    pub fn new_parts(&self, n: NodeId) -> Parts {
        let value = self.value_of(n);
        let kind = input_type(&self.doc, n);
        let step = self.limits(n).and_then(|l| l.step);
        let seconds = dates::has_seconds(dates::number(&kind, &value), step);
        Parts::new(&kind, &value, seconds)
    }

    /// What is half written stays there, for the person to see it.
    pub fn close_parts(&mut self, n: NodeId) {
        let Some(p) = self.shown.parts.get_mut(&n) else {
            return;
        };
        p.go(0);
        if p.is_empty() || p.value().is_some() {
            self.shown.parts.remove(&n);
        }
        self.selection = None;
        self.stale_layout = true;
    }

    /// The number that is being written is seen as selected text.
    pub fn mark_part(&mut self, n: NodeId) {
        let Some(p) = self.shown.parts.get(&n) else {
            return;
        };
        let r = p.written().1.get(p.at).cloned().unwrap_or_default();
        let at = |offset| TextPosition { node: n, offset };
        self.selection = Some((at(r.start), at(r.end)));
        (self.stale_layout, self.stale_paint) = (true, true);
    }

    /// The part of a field that is at a point, or `None` if what is there opens the calendar.
    fn part_at(&mut self, n: NodeId, at: Point) -> Option<usize> {
        let r = self.layout.bounding_rect(&self.scroll, n)?;
        let style = self.engine.styles().get(n)?;
        let edge = 22.0 + style.layout.padding.right.resolve(0.0);
        let rtl = style.text.direction == lb_css::style::Direction::Rtl;
        let icon = if rtl {
            at.x < r.x + edge
        } else {
            at.x > r.right() - edge
        };
        if icon && style.layout.appearance != lb_css::style::Appearance::None {
            return None;
        }
        self.open_parts(n);
        self.relayout();
        let offset = self
            .layout
            .position_at(&self.scroll, at)
            .filter(|p| p.node == n)
            .map_or(0, |p| p.offset);
        let places = self.shown.parts.get(&n)?.written().1;
        Some(
            places
                .iter()
                .position(|p| offset <= p.end)
                .unwrap_or(places.len().saturating_sub(1)),
        )
    }
}

impl Run<'_> {
    /// Pressing on a date: over one of its numbers, or over what opens the calendar.
    pub fn press_date(&mut self, n: NodeId, at: Point) {
        let part = {
            let mut s = self.w.state.borrow_mut();
            let part = s.part_at(n, at);
            if let (Some(i), Some(p)) = (part, s.shown.parts.get_mut(&n)) {
                p.go(i);
            }
            s.mark_part(n);
            part
        };
        if part.is_none() {
            self.open_popup(n);
        }
    }

    /// What the person has written in a control, or chosen for it.
    pub fn write(&mut self, n: NodeId, value: &str, done: bool) {
        let changed = {
            let mut s = self.w.state.borrow_mut();
            let old = s.value_of(n);
            s.set_value(n, value);
            s.style_state.user_touched.insert(n);
            s.value_of(n) != old
        };
        if changed {
            self.fire(Target::Node(n), Event::bubbling("input"));
        }
        if changed && done {
            self.fire(Target::Node(n), Event::bubbling("change"));
        }
    }

    /// Keys of a date. `true`: it was for the field.
    pub fn date_key(&mut self, n: NodeId, key: &str, mods: Mods) -> bool {
        let (locked, is_date) = {
            let s = self.w.state.borrow();
            let locked = crate::state::has_attribute(&s.doc, n, "readonly");
            (locked, s.is_date(n))
        };
        if !is_date || mods.ctrl {
            return false;
        }
        if matches!(key, " " | "F4") || key == "ArrowDown" && mods.alt {
            if !locked {
                self.open_popup(n);
            }
            return true;
        }
        if mods.alt {
            return false;
        }
        let value = {
            let mut s = self.w.state.borrow_mut();
            s.open_parts(n);
            let Some(p) = s.shown.parts.get_mut(&n) else {
                return false;
            };
            let last = p.units.len() - 1;
            let mut writes = true;
            match key {
                "Tab" => {
                    let next = if mods.shift {
                        p.at.checked_sub(1)
                    } else {
                        Some(p.at + 1).filter(|i| *i <= last)
                    };
                    let Some(i) = next else { return false };
                    p.go(i);
                    writes = false;
                }
                "ArrowLeft" => {
                    p.go(p.at.saturating_sub(1));
                    writes = false;
                }
                "ArrowRight" | "/" | "-" | "." | ":" | "," => {
                    p.go(p.at + 1);
                    writes = false;
                }
                "Home" | "End" => {
                    p.go(if key == "Home" { 0 } else { last });
                    writes = false;
                }
                _ if locked => return false,
                "ArrowUp" => p.turn(1, &today()),
                "ArrowDown" => p.turn(-1, &today()),
                "Backspace" | "Delete" => {
                    let empty = p.values[p.at].is_none();
                    (p.values[p.at], p.typed) = (None, 0);
                    if empty && key == "Backspace" {
                        p.go(p.at.saturating_sub(1));
                    }
                }
                k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => {
                    if p.digit(i64::from(k.as_bytes()[0] - b'0')) && p.at < last {
                        p.go(p.at + 1);
                    }
                }
                _ => return false,
            }
            let value = p.value().unwrap_or_default();
            s.mark_part(n);
            writes.then_some(value)
        };
        if let Some(v) = value {
            self.write_date(n, &v);
        }
        true
    }

    /// The value changes, but not what is being written.
    fn write_date(&mut self, n: NodeId, value: &str) {
        let kept = self.w.state.borrow_mut().shown.parts.remove(&n);
        self.write(n, value, true);
        let mut s = self.w.state.borrow_mut();
        // Unless the page has put something else.
        if let Some(p) = kept.filter(|_| s.value_of(n) == value) {
            s.shown.parts.insert(n, p);
        } else {
            s.open_parts(n);
        }
        if s.style_state.focus == Some(n) {
            s.mark_part(n);
        }
    }

    /// Pasted: as it is kept, or as it is read.
    pub fn paste_date(&mut self, n: NodeId, text: &str) {
        let value = {
            let s = self.w.state.borrow();
            if !s.is_date(n) || crate::state::has_attribute(&s.doc, n, "readonly") {
                return;
            }
            let kind = input_type(&s.doc, n);
            let text = text.trim();
            if dates::number(&kind, text).is_some() {
                Some(text.to_string())
            } else {
                let mut p = s.new_parts(n);
                let numbers: Vec<i64> = text
                    .split(|c: char| !c.is_ascii_digit())
                    .filter_map(|t| t.parse().ok())
                    .collect();
                p.values.iter_mut().for_each(|v| *v = None);
                p.values
                    .iter_mut()
                    .zip(numbers)
                    .for_each(|(v, x)| *v = Some(x));
                p.value()
            }
        };
        if let Some(v) = value {
            self.w.state.borrow_mut().shown.parts.remove(&n);
            self.write_date(n, &v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_in(p: &mut Parts, keys: &str) {
        for k in keys.bytes() {
            if p.digit(i64::from(k - b'0')) {
                p.go(p.at + 1);
            }
        }
    }

    #[test]
    fn digits_go_to_their_place() {
        let mut p = Parts::new("time", "", false);
        type_in(&mut p, "930");
        assert_eq!(p.value().as_deref(), Some("09:30"));
        let mut p = Parts::new("time", "", false);
        type_in(&mut p, "2359");
        assert_eq!(p.value().as_deref(), Some("23:59"));
        // 31 of February is not a day.
        let mut p = Parts::new("date", "", false);
        p.units = dates::units("date", false, true);
        type_in(&mut p, "31022026");
        assert_eq!((p.value(), p.text().len()), (None, 10));
        let mut p = Parts::new("date", "", false);
        p.units = dates::units("date", false, true);
        type_in(&mut p, "5122026");
        assert_eq!(p.value().as_deref(), Some("2026-12-05"));
    }
}
