//! What opens over the page to choose a day, an hour or a color. Each one draws itself, and says what has been chosen.
use crate::{
    draw::{Align, Canvas, alpha, circle, contains, rect, rgb, stroke_path},
    forms::Limits,
    protocol::Mods,
};
use lb_gfx::{Color, Item, Paint, Path, Point, Rect, Stop};
use lb_layout::{
    Size,
    dates::{self, DAY, spanish},
};

/// The colors of what opens, light or dark as its control.
pub struct Look {
    pub paper: Color,
    pub ink: Color,
    pub edge: Color,
    pub accent: Color,
    /// Over the accent.
    pub on: Color,
}

impl Look {
    pub fn new(dark: bool, accent: Option<Color>) -> Self {
        let accent = accent.unwrap_or(rgb(if dark { 0x61_a6_fa } else { 0x00_60_df }));
        let light = 0.299 * accent.r + 0.587 * accent.g + 0.114 * accent.b > 0.6;
        let (paper, ink, edge) = if dark {
            (rgb(0x26_27_2b), rgb(0xec_ec_ee), rgb(0x45_46_4c))
        } else {
            (rgb(0xff_ff_ff), rgb(0x1c_1c_1f), rgb(0xcf_cf_d4))
        };
        Self {
            paper,
            ink,
            edge,
            accent,
            on: rgb(if light { 0x10_10_12 } else { 0xff_ff_ff }),
        }
    }
}

pub enum Act {
    Nothing,
    Draw,
    /// Another value, and it stays open.
    Set(String),
    Done(String),
    Close,
}

const PAD: f32 = 10.0;

fn chevron(c: &mut Canvas, r: Rect, forward: bool, color: Color) {
    let (x, y) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let d = if forward { 2.5 } else { -2.5 };
    let p = |x, y| Point { x, y };
    let points = [p(x - d, y - 5.0), p(x + d, y), p(x - d, y + 5.0)];
    c.path(stroke_path(&points, 1.6, false), color);
}

// --- Days, weeks and months.

const CELL: f32 = 34.0;
const ROW: f32 = 32.0;
const HEAD: f32 = 34.0;
const NAMES: f32 = 24.0;
const FOOT: f32 = 36.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Back,
    Next,
    Title,
    Day(i64),
    Month(i64),
    Clear,
    Today,
}

pub struct Calendar {
    kind: String,
    limits: Limits,
    can_clear: bool,
    /// The day with the keyboard on it, since 1970.
    at: i64,
    chosen: Option<i64>,
    today: i64,
    /// The year and the month that are seen.
    view: (i64, i64),
    months: bool,
    over: Option<Spot>,
    /// Whether the day with the keyboard has to be told apart.
    pub keys: bool,
    clock: Option<Clock>,
}

fn month_name(m: i64) -> &'static str {
    let all = if spanish() {
        [
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre",
        ]
    } else {
        [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ]
    };
    all[(m - 1).rem_euclid(12) as usize]
}

impl Calendar {
    pub fn new(kind: &str, value: Option<f64>, limits: Limits, can_clear: bool) -> Self {
        let now = lb_js::local_now();
        let today = (now / DAY).floor() as i64;
        let chosen = value.map(|v| match kind {
            "month" => {
                let m = v as i64;
                dates::days_of(1970 + m.div_euclid(12), m.rem_euclid(12) + 1, 1)
            }
            _ => (v / DAY).floor() as i64,
        });
        let clock = (kind == "datetime-local").then(|| {
            // Without any, that of now, to the minute.
            let of_day = |v: f64| v.rem_euclid(DAY);
            Clock::new(
                Some(of_day(value.unwrap_or((now / 60_000.0).floor() * 60_000.0))),
                limits.step,
                None,
            )
        });
        let mut c = Self {
            kind: kind.into(),
            limits,
            can_clear,
            at: today,
            chosen,
            today,
            view: (1970, 1),
            months: kind == "month",
            over: None,
            keys: false,
            clock,
        };
        let start = chosen.unwrap_or_else(|| c.nearest(today));
        c.go(start);
        c
    }

    /// The closest day to one that can be chosen, by its limits.
    fn nearest(&self, day: i64) -> i64 {
        if self.kind == "month" {
            return day;
        }
        let day_of = |v: f64| (v / DAY).floor() as i64;
        let most = self.limits.max.map_or(i64::MAX, day_of);
        day.min(most).max(self.limits.min.map_or(i64::MIN, day_of))
    }

    fn go(&mut self, day: i64) {
        let day = day.clamp(dates::days_of(1, 1, 1), dates::days_of(9999, 12, 31));
        let (y, m, _) = dates::date_of(day);
        (self.at, self.view) = (day, (y, m));
    }

    fn turn_month(&mut self, by: i64) {
        let (y, m, d) = dates::date_of(self.at);
        let n = (y * 12 + m - 1 + by).clamp(12, 9999 * 12 + 11);
        let (y, m) = (n.div_euclid(12), n.rem_euclid(12) + 1);
        self.go(dates::days_of(y, m, d.min(dates::days_in(y, m))));
    }

    /// The value of a day, as a number.
    fn number(&self, day: i64) -> f64 {
        match self.kind.as_str() {
            "month" => {
                let (y, m, _) = dates::date_of(day);
                ((y - 1970) * 12 + m - 1) as f64
            }
            "week" => (day - dates::weekday(day)) as f64 * DAY,
            _ => day as f64 * DAY + self.clock.as_ref().map_or(0.0, |c| c.at),
        }
    }

    fn allowed(&self, day: i64) -> bool {
        let n = self.number(day);
        if self.clock.is_some() {
            // Only its day counts: the hour is chosen apart.
            let start = day as f64 * DAY;
            return self.limits.min.is_none_or(|m| start + DAY > m)
                && self.limits.max.is_none_or(|m| start <= m);
        }
        self.limits.allows(n)
    }

    fn value(&self, day: i64) -> String {
        dates::text(&self.kind, self.number(day))
    }

    fn inner(&self) -> Size {
        let clock = self.clock.as_ref().map_or(0.0, |c| c.size().width + PAD);
        Size {
            width: CELL * 7.0 + clock,
            height: HEAD + NAMES + ROW * 6.0 + FOOT,
        }
    }

    fn spots(&self) -> Vec<(Spot, Rect)> {
        let w = CELL * 7.0;
        let mut out = vec![
            (Spot::Title, rect(HEAD, 0.0, w - HEAD * 2.0, HEAD)),
            (Spot::Back, rect(0.0, 0.0, HEAD, HEAD)),
            (Spot::Next, rect(w - HEAD, 0.0, HEAD, HEAD)),
        ];
        let y = HEAD + NAMES + ROW * 6.0 + 4.0;
        out.push((Spot::Today, rect(w - 96.0, y, 96.0, FOOT - 4.0)));
        if self.can_clear {
            out.push((Spot::Clear, rect(0.0, y, 96.0, FOOT - 4.0)));
        }
        if self.months {
            let (cw, ch) = (w / 3.0, (NAMES + ROW * 6.0) / 4.0);
            out.extend((0..12).map(|i| {
                let day = dates::days_of(self.view.0, i + 1, 1);
                let r = rect((i % 3) as f32 * cw, HEAD + (i / 3) as f32 * ch, cw, ch);
                (Spot::Month(day), r)
            }));
        } else {
            let first = dates::days_of(self.view.0, self.view.1, 1);
            let first = first - self.column(first);
            out.extend((0..42).map(|i| {
                let r = rect(
                    (i % 7) as f32 * CELL,
                    HEAD + NAMES + (i / 7) as f32 * ROW,
                    CELL,
                    ROW,
                );
                (Spot::Day(first + i), r)
            }));
        }
        out
    }

    /// In which column a day is: the week starts on Monday, or on Sunday in English, except where weeks are counted.
    fn column(&self, day: i64) -> i64 {
        let monday = spanish() || self.kind == "week";
        (dates::weekday(day) + i64::from(!monday)) % 7
    }

    fn choose(&mut self, day: i64) -> Act {
        if !self.allowed(day) {
            return Act::Draw;
        }
        self.chosen = Some(day);
        self.go(day);
        if self.clock.is_some() {
            Act::Set(self.value(day))
        } else {
            Act::Done(self.value(day))
        }
    }

    fn spot_at(&self, at: Point) -> Option<Spot> {
        let all = self.spots();
        all.iter().find(|s| contains(s.1, at)).map(|s| s.0)
    }

    fn press(&mut self, at: Point) -> Act {
        let left = CELL * 7.0 + PAD;
        if let Some(c) = &mut self.clock
            && at.x >= left
        {
            let p = Point {
                x: at.x - left,
                y: at.y,
            };
            return match c.press(p) {
                Act::Set(_) => {
                    let day = self.chosen.unwrap_or(self.at);
                    self.chosen = Some(day);
                    Act::Set(self.value(day))
                }
                a => a,
            };
        }
        let step = if self.months { 12 } else { 1 };
        match self.spot_at(at) {
            None => Act::Nothing,
            Some(Spot::Back) => {
                self.turn_month(-step);
                Act::Draw
            }
            Some(Spot::Next) => {
                self.turn_month(step);
                Act::Draw
            }
            Some(Spot::Title) => {
                self.months = !self.months || self.kind == "month";
                Act::Draw
            }
            Some(Spot::Clear) => Act::Done(String::new()),
            Some(Spot::Today) => {
                self.go(self.today);
                if self.allowed(self.today) {
                    self.choose(self.today)
                } else {
                    Act::Draw
                }
            }
            Some(Spot::Month(d)) if self.kind == "month" => self.choose(d),
            Some(Spot::Month(d)) => {
                self.go(d);
                self.months = false;
                Act::Draw
            }
            Some(Spot::Day(d)) => self.choose(d),
        }
    }

    fn key(&mut self, key: &str, mods: Mods) -> Act {
        if let Some(c) = &mut self.clock
            && (c.keys || key == "Tab")
        {
            match key {
                // From the days to the hours and the minutes, and back.
                "Tab" => {
                    if !c.keys && self.keys {
                        self.chosen = Some(self.at);
                    }
                    c.tab(mods.shift);
                    self.keys = !c.keys;
                    return Act::Draw;
                }
                "Enter" | " " => return self.finish(),
                "Escape" => return Act::Close,
                _ => {
                    if let Act::Set(_) = c.key(key) {
                        let day = self.chosen.unwrap_or(self.at);
                        self.chosen = Some(day);
                        return Act::Set(self.value(day));
                    }
                    return Act::Draw;
                }
            }
        }
        self.keys = true;
        let by = if self.months { 3 } else { 7 };
        match key {
            "Escape" => return Act::Close,
            "Tab" => return Act::Close,
            "Delete" | "Backspace" if self.can_clear => return Act::Done(String::new()),
            "Enter" | " " if self.months && self.kind != "month" => self.months = false,
            "Enter" | " " => return self.finish(),
            "ArrowLeft" if self.months => self.turn_month(-1),
            "ArrowRight" if self.months => self.turn_month(1),
            "ArrowUp" if self.months => self.turn_month(-by),
            "ArrowDown" if self.months => self.turn_month(by),
            "ArrowLeft" => self.go(self.at - 1),
            "ArrowRight" => self.go(self.at + 1),
            "ArrowUp" => self.go(self.at - by),
            "ArrowDown" => self.go(self.at + by),
            "Home" => self.go(self.at - self.column(self.at)),
            "End" => self.go(self.at - self.column(self.at) + 6),
            "PageUp" | "PageDown" => {
                let many = if mods.shift || self.months { 12 } else { 1 };
                self.turn_month(if key == "PageUp" { -many } else { many });
            }
            _ => return Act::Nothing,
        }
        Act::Draw
    }

    fn finish(&mut self) -> Act {
        let day = if self.clock.as_ref().is_some_and(|c| c.keys) {
            self.chosen.unwrap_or(self.at)
        } else {
            self.at
        };
        if self.allowed(day) {
            Act::Done(self.value(day))
        } else {
            Act::Nothing
        }
    }

    fn over(&mut self, at: Point) -> bool {
        let left = CELL * 7.0 + PAD;
        let mut changed = false;
        if let Some(c) = &mut self.clock {
            changed = c.over(Point {
                x: at.x - left,
                y: at.y,
            });
        }
        let over = self.spot_at(at);
        changed |= over != self.over;
        self.over = over;
        changed
    }

    fn draw(&self, c: &mut Canvas, o: Point, look: &Look) {
        let faint = alpha(look.ink, 0.62);
        let w = CELL * 7.0;
        let title = if self.months {
            self.view.0.to_string()
        } else if spanish() {
            format!("{} de {}", month_name(self.view.1), self.view.0)
        } else {
            format!("{} {}", month_name(self.view.1), self.view.0)
        };
        if !self.months {
            let days = if spanish() || self.kind == "week" {
                if spanish() {
                    ["lu", "ma", "mi", "ju", "vi", "sá", "do"]
                } else {
                    ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                }
            } else {
                ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
            };
            for (i, d) in days.iter().enumerate() {
                let r = rect(o.x + i as f32 * CELL, o.y + HEAD, CELL, NAMES);
                c.text(d, r, 12.0, 400.0, faint, Align::Center);
            }
        }
        let week = |d: i64| d - dates::weekday(d);
        let same = |a: i64, b: i64| match self.kind.as_str() {
            "week" => week(a) == week(b),
            "month" => {
                dates::date_of(a).0 == dates::date_of(b).0
                    && dates::date_of(a).1 == dates::date_of(b).1
            }
            _ => a == b,
        };
        for (spot, r) in self.spots() {
            let r = r.moved(o.x, o.y);
            let over = self.over == Some(spot);
            let wash = alpha(look.ink, 0.09);
            match spot {
                Spot::Back | Spot::Next => {
                    if over {
                        c.fill(r.grown([-2.0; 4]), 6.0, wash);
                    }
                    chevron(c, r, spot == Spot::Next, look.ink);
                }
                Spot::Title => {
                    if over && self.kind != "month" {
                        c.fill(r.grown([-2.0; 4]), 6.0, wash);
                    }
                    c.text(&title, r, 14.0, 600.0, look.ink, Align::Center);
                }
                Spot::Clear | Spot::Today => {
                    let text = match (spot, spanish(), self.kind.as_str()) {
                        (Spot::Clear, true, _) => "Borrar",
                        (Spot::Clear, false, _) => "Clear",
                        (_, true, "month") => "Este mes",
                        (_, false, "month") => "This month",
                        (_, true, "week") => "Esta semana",
                        (_, false, "week") => "This week",
                        (_, true, _) => "Hoy",
                        _ => "Today",
                    };
                    if over {
                        c.fill(r, 6.0, wash);
                    }
                    let off = spot == Spot::Today && !self.allowed(self.today);
                    let ink = if off {
                        alpha(look.ink, 0.4)
                    } else {
                        look.accent
                    };
                    c.text(text, r, 13.0, 500.0, ink, Align::Center);
                }
                Spot::Day(d) | Spot::Month(d) => {
                    let month = matches!(spot, Spot::Month(_));
                    let (y, m, day) = dates::date_of(d);
                    let inside = month || (y, m) == self.view;
                    let ok = month && self.kind != "month" || self.allowed(d);
                    let is_month = |x: i64| {
                        let (a, b, _) = dates::date_of(x);
                        (a, b) == (y, m)
                    };
                    let chosen = self
                        .chosen
                        .is_some_and(|x| if month { is_month(x) } else { same(x, d) });
                    let now = if month {
                        is_month(self.today)
                    } else {
                        d == self.today
                    };
                    let at = if month {
                        is_month(self.at)
                    } else {
                        d == self.at
                    };
                    let hot = over
                        || self.kind == "week"
                            && matches!(self.over, Some(Spot::Day(o)) if week(o) == week(d));
                    // A whole week is only one piece.
                    let (cell, radius) = if self.kind == "week" && !month {
                        (r.grown([-2.0, 0.0, -2.0, 0.0]), 0.0)
                    } else {
                        (r.grown([-1.5; 4]), 7.0)
                    };
                    if chosen {
                        c.fill(cell, radius, look.accent);
                    } else if hot && ok {
                        c.fill(cell, radius, wash);
                    }
                    if now && !chosen {
                        c.stroke(cell, radius.max(6.0), 1.0, alpha(look.accent, 0.9));
                    }
                    if at && self.keys {
                        let ink = if chosen { look.on } else { look.ink };
                        c.stroke(cell.grown([-1.0; 4]), 6.0, 2.0, ink);
                    }
                    let ink = match (chosen, ok, inside) {
                        (true, ..) => look.on,
                        (_, false, _) => alpha(look.ink, 0.35),
                        (_, _, false) => faint,
                        _ => look.ink,
                    };
                    let text = if month {
                        month_name(m).chars().take(3).collect()
                    } else {
                        day.to_string()
                    };
                    let weight = if chosen || now { 600.0 } else { 400.0 };
                    c.text(&text, r, 13.0, weight, ink, Align::Center);
                }
            }
        }
        if let Some(k) = &self.clock {
            let x = o.x + w + PAD;
            c.fill(
                rect(x - PAD / 2.0, o.y, 1.0, self.inner().height),
                0.0,
                look.edge,
            );
            k.draw(c, Point { x, y: o.y }, look);
        }
    }
}

// --- Hours.

const LINE: f32 = 30.0;
const SEEN: f32 = 8.0;
const COLUMN: f32 = 50.0;

pub struct Clock {
    /// Since midnight.
    pub at: f64,
    empty: bool,
    /// What each column counts, how many and where it is.
    columns: Vec<Column>,
    here: usize,
    keys: bool,
    over: Option<(usize, i64)>,
    limits: Option<Limits>,
}

struct Column {
    /// In milliseconds.
    unit: f64,
    step: i64,
    count: i64,
    scroll: f32,
}

impl Clock {
    pub fn new(value: Option<f64>, step: Option<f64>, limits: Option<Limits>) -> Self {
        let step = step.unwrap_or(1000.0).max(1000.0);
        let whole = |unit: f64, count: i64| {
            let k = (step / unit).round().max(1.0) as i64;
            // Only if with it they go all around.
            if step % unit == 0.0 && count % k == 0 {
                k
            } else {
                1
            }
        };
        let column = |unit, count| Column {
            unit,
            step: whole(unit, count),
            count,
            scroll: 0.0,
        };
        let mut columns = vec![column(3_600_000.0, 24), column(60_000.0, 60)];
        if dates::has_seconds(value, Some(step)) {
            columns.push(column(1000.0, 60));
        }
        let now = (lb_js::local_now().rem_euclid(DAY) / 60_000.0).floor() * 60_000.0;
        let mut c = Self {
            at: value.unwrap_or(now),
            empty: value.is_none(),
            columns,
            here: 0,
            keys: false,
            over: None,
            limits,
        };
        for i in 0..c.columns.len() {
            // The one that is chosen, in the middle.
            let row = c.row(i) as f32;
            c.scroll(i, (row - 3.0) * LINE);
        }
        c
    }

    fn number(&self, i: usize) -> i64 {
        let c = &self.columns[i];
        (self.at / c.unit) as i64 % c.count
    }

    fn row(&self, i: usize) -> i64 {
        self.number(i) / self.columns[i].step
    }

    fn scroll(&mut self, i: usize, to: f32) {
        let c = &mut self.columns[i];
        let rows = (c.count / c.step) as f32;
        c.scroll = to.clamp(0.0, ((rows - SEEN) * LINE).max(0.0));
    }

    fn set(&mut self, i: usize, v: i64) -> Act {
        let old = self.number(i);
        self.at += (v - old) as f64 * self.columns[i].unit;
        self.empty = false;
        self.here = i;
        let top = self.row(i) as f32 * LINE;
        let now = self.columns[i].scroll;
        self.scroll(i, now.clamp((top + LINE - SEEN * LINE).max(0.0), top));
        Act::Set(dates::text("time", self.at))
    }

    fn tab(&mut self, back: bool) {
        let last = self.columns.len() - 1;
        match (self.keys, back) {
            (false, false) => (self.keys, self.here) = (true, 0),
            (false, true) => (self.keys, self.here) = (true, last),
            (true, false) if self.here < last => self.here += 1,
            (true, true) if self.here > 0 => self.here -= 1,
            _ => self.keys = false,
        }
    }

    pub fn size(&self) -> Size {
        Size {
            width: self.columns.len() as f32 * COLUMN,
            height: SEEN * LINE,
        }
    }

    fn cell(&self, at: Point) -> Option<(usize, i64)> {
        let i = (at.x / COLUMN).floor();
        if at.x < 0.0 || at.y < 0.0 || at.y >= SEEN * LINE || i as usize >= self.columns.len() {
            return None;
        }
        let c = &self.columns[i as usize];
        let row = ((at.y + c.scroll) / LINE).floor() as i64;
        (row * c.step < c.count).then_some((i as usize, row * c.step))
    }

    fn press(&mut self, at: Point) -> Act {
        match self.cell(at) {
            Some((i, v)) => self.set(i, v),
            None => Act::Nothing,
        }
    }

    fn over(&mut self, at: Point) -> bool {
        let over = self.cell(at);
        std::mem::replace(&mut self.over, over) != over
    }

    fn key(&mut self, key: &str) -> Act {
        self.keys = true;
        let (step, count) = (self.columns[self.here].step, self.columns[self.here].count);
        let v = self.number(self.here);
        match key {
            "ArrowUp" => self.set(self.here, (v - step).rem_euclid(count)),
            "ArrowDown" => self.set(self.here, (v + step).rem_euclid(count)),
            "Home" => self.set(self.here, 0),
            "End" => self.set(self.here, (count - 1) / step * step),
            "ArrowLeft" => {
                self.here = self.here.saturating_sub(1);
                Act::Draw
            }
            "ArrowRight" => {
                self.here = (self.here + 1).min(self.columns.len() - 1);
                Act::Draw
            }
            _ => Act::Nothing,
        }
    }

    fn draw(&self, c: &mut Canvas, o: Point, look: &Look) {
        for (i, col) in self.columns.iter().enumerate() {
            let area = rect(o.x + i as f32 * COLUMN, o.y, COLUMN, SEEN * LINE);
            c.clip(area, 0.0);
            for row in 0..col.count / col.step {
                let v = row * col.step;
                let r = rect(
                    area.x + 2.0,
                    area.y + row as f32 * LINE - col.scroll,
                    COLUMN - 4.0,
                    LINE,
                );
                if r.bottom() < area.y || r.y > area.bottom() {
                    continue;
                }
                let chosen = !self.empty && self.row(i) == row;
                let cell = r.grown([-1.0, 0.0, -1.0, 0.0]);
                let ok = self.limits.as_ref().is_none_or(|l| {
                    let at = self.at + (v - self.number(i)) as f64 * col.unit;
                    // An hour is good if any of its minutes is.
                    let start = (at / col.unit).floor() * col.unit;
                    l.min.is_none_or(|m| start + col.unit > m) && l.max.is_none_or(|m| start <= m)
                });
                if chosen {
                    c.fill(cell, 6.0, look.accent);
                } else if self.over == Some((i, v)) {
                    c.fill(cell, 6.0, alpha(look.ink, 0.09));
                }
                if self.keys && self.here == i && self.row(i) == row {
                    let ink = if chosen { look.on } else { look.ink };
                    c.stroke(cell.grown([-1.0; 4]), 5.0, 2.0, ink);
                }
                let ink = match (chosen, ok) {
                    (true, _) => look.on,
                    (_, false) => alpha(look.ink, 0.35),
                    _ => look.ink,
                };
                let weight = if chosen { 600.0 } else { 400.0 };
                c.text(&format!("{v:02}"), r, 13.0, weight, ink, Align::Center);
            }
            c.pop();
        }
    }
}

// --- Colors.

const WIDE: f32 = 216.0;
const TALL: f32 = 136.0;
const BAR: f32 = 14.0;
const CHIP: f32 = 24.0;

#[derive(Clone, Copy, PartialEq)]
enum Hand {
    Square,
    Hue,
    Text,
    Chips,
}

pub struct Colors {
    /// Turn, how pure and how light: from 0 to 1.
    hsv: (f32, f32, f32),
    text: String,
    here: Hand,
    keys: bool,
    held: Option<Hand>,
    /// Those the page proposes.
    chips: Vec<String>,
    chip: usize,
}

fn from_hsv((h, s, v): (f32, f32, f32)) -> Color {
    let part = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Color {
        r: part(5.0),
        g: part(3.0),
        b: part(1.0),
        a: 1.0,
    }
}

fn to_hsv(c: Color) -> (f32, f32, f32) {
    let (most, least) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = most - least;
    let h = if d == 0.0 {
        0.0
    } else if most == c.r {
        ((c.g - c.b) / d).rem_euclid(6.0)
    } else if most == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    (h / 6.0, if most > 0.0 { d / most } else { 0.0 }, most)
}

fn read(t: &str) -> Option<Color> {
    let t = t.strip_prefix('#').unwrap_or(t);
    let good = t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit());
    good.then(|| u32::from_str_radix(t, 16).ok().map(rgb))?
}

fn write(c: Color) -> String {
    let b = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

impl Colors {
    pub fn new(value: &str, chips: Vec<String>) -> Self {
        let c = read(value).unwrap_or(rgb(0));
        Self {
            hsv: to_hsv(c),
            text: write(c),
            here: Hand::Square,
            keys: false,
            held: None,
            chips,
            chip: 0,
        }
    }

    pub fn size(&self) -> Size {
        let rows = self.chips.len().div_ceil(8) as f32;
        Size {
            width: WIDE,
            height: TALL + BAR + 24.0 + 30.0 + if rows > 0.0 { 8.0 + rows * 27.0 } else { 0.0 },
        }
    }

    fn place(&self, h: Hand) -> Rect {
        let y = TALL + 12.0 + BAR + 12.0;
        match h {
            Hand::Square => rect(0.0, 0.0, WIDE, TALL),
            Hand::Hue => rect(0.0, TALL + 12.0, WIDE, BAR),
            Hand::Text => rect(40.0, y, WIDE - 40.0, 30.0),
            Hand::Chips => {
                let rows = self.chips.len().div_ceil(8) as f32;
                rect(0.0, y + 38.0, WIDE, rows * 27.0)
            }
        }
    }

    fn chip_place(&self, i: usize) -> Rect {
        let r = self.place(Hand::Chips);
        rect(
            r.x + (i % 8) as f32 * 27.4,
            r.y + (i / 8) as f32 * 27.0,
            CHIP,
            CHIP,
        )
    }

    fn set(&mut self) -> Act {
        self.text = write(from_hsv(self.hsv));
        Act::Set(self.text.clone())
    }

    fn slide(&mut self, h: Hand, at: Point) -> Act {
        let r = self.place(h);
        let x = ((at.x - r.x) / r.width).clamp(0.0, 1.0);
        let y = ((at.y - r.y) / r.height).clamp(0.0, 1.0);
        match h {
            Hand::Square => (self.hsv.1, self.hsv.2) = (x, 1.0 - y),
            Hand::Hue => self.hsv.0 = x.min(0.9999),
            _ => return Act::Nothing,
        }
        self.set()
    }

    fn press(&mut self, at: Point) -> Act {
        self.keys = false;
        let all = [Hand::Square, Hand::Hue, Hand::Text, Hand::Chips];
        // The bar is thin: around it counts too.
        let near = |h: &Hand| contains(self.place(*h).grown([4.0; 4]), at);
        let Some(h) = all.into_iter().find(near) else {
            return Act::Nothing;
        };
        self.here = h;
        match h {
            Hand::Text => Act::Draw,
            Hand::Chips => {
                let i = (0..self.chips.len()).find(|i| contains(self.chip_place(*i), at));
                i.map_or(Act::Nothing, |i| self.pick(i))
            }
            _ => {
                self.held = Some(h);
                self.slide(h, at)
            }
        }
    }

    fn pick(&mut self, i: usize) -> Act {
        self.chip = i;
        let Some(c) = self.chips.get(i).and_then(|c| read(c)) else {
            return Act::Nothing;
        };
        self.hsv = to_hsv(c);
        self.set()
    }

    fn key(&mut self, key: &str, mods: Mods) -> Act {
        let was = std::mem::replace(&mut self.keys, true);
        let mut order = vec![Hand::Square, Hand::Hue, Hand::Text];
        if !self.chips.is_empty() {
            order.push(Hand::Chips);
        }
        let by = if mods.shift { 0.1 } else { 0.01 };
        let (dx, dy) = match key {
            "ArrowLeft" => (-1.0, 0.0),
            "ArrowRight" => (1.0, 0.0),
            "ArrowUp" => (0.0, 1.0),
            "ArrowDown" => (0.0, -1.0),
            _ => (0.0, 0.0),
        };
        match (key, self.here) {
            ("Escape", _) => Act::Close,
            ("Tab", _) => {
                let i = order.iter().position(|h| *h == self.here).unwrap_or(0);
                let n = order.len();
                self.here = order[(i + if mods.shift { n - 1 } else { 1 }) % n];
                Act::Draw
            }
            ("Enter", Hand::Chips) | (" ", Hand::Chips) => self.pick(self.chip),
            ("Enter", _) => Act::Close,
            (_, Hand::Chips) if (dx, dy) != (0.0, 0.0) => {
                let to = self.chip as f32 + dx - dy * 8.0;
                self.chip = (to.max(0.0) as usize).min(self.chips.len() - 1);
                Act::Draw
            }
            (_, Hand::Square) if (dx, dy) != (0.0, 0.0) => {
                self.hsv.1 = (self.hsv.1 + dx * by).clamp(0.0, 1.0);
                self.hsv.2 = (self.hsv.2 + dy * by).clamp(0.0, 1.0);
                self.set()
            }
            (_, Hand::Hue) if (dx, dy) != (0.0, 0.0) => {
                self.hsv.0 = (self.hsv.0 + (dx + dy) * by).clamp(0.0, 0.9999);
                self.set()
            }
            ("Backspace", _) => {
                self.here = Hand::Text;
                if self.text.len() > 1 {
                    self.text.pop();
                }
                Act::Draw
            }
            // The number can be written directly.
            (k, _) if k.len() == 1 && k.as_bytes()[0].is_ascii_hexdigit() && !mods.ctrl => {
                if self.text.len() >= 7 {
                    self.text = "#".into();
                }
                self.here = Hand::Text;
                self.text.push(k.as_bytes()[0].to_ascii_lowercase() as char);
                match read(&self.text) {
                    Some(c) => {
                        self.hsv = to_hsv(c);
                        Act::Set(self.text.clone())
                    }
                    None => Act::Draw,
                }
            }
            ("#", _) => {
                (self.here, self.text) = (Hand::Text, "#".into());
                Act::Draw
            }
            _ if !was => Act::Draw,
            _ => Act::Nothing,
        }
    }

    fn draw(&self, c: &mut Canvas, o: Point, look: &Look) {
        let place = |h| self.place(h).moved(o.x, o.y);
        let blend = |c: &mut Canvas, r: Rect, radius: f32, to: Point, colors: &[Color]| {
            let n = (colors.len() - 1) as f32;
            let stops = colors.iter().enumerate().map(|(i, c)| Stop {
                at: i as f32 / n,
                color: *c,
            });
            c.list.items.push(Item::Fill {
                rect: r,
                corners: crate::draw::round(radius),
                paint: Paint::Linear {
                    from: Point { x: r.x, y: r.y },
                    to,
                    stops: stops.collect(),
                    repeat: false,
                },
            });
        };
        let ring = |c: &mut Canvas, p: Point, r: f32, fill: Color| {
            for (r, color) in [
                (r + 1.0, alpha(rgb(0), 0.35)),
                (r, rgb(0xff_ff_ff)),
                (r - 2.0, fill),
            ] {
                let mut path = Path::default();
                circle(&mut path, p, r);
                c.path(path, color);
            }
        };
        let focus = |c: &mut Canvas, h: Hand, r: Rect, radius: f32| {
            if self.keys && self.here == h {
                c.stroke(r.grown([3.0; 4]), radius + 3.0, 2.0, look.accent);
            }
        };
        let now = from_hsv(self.hsv);
        let pure = from_hsv((self.hsv.0, 1.0, 1.0));
        let r = place(Hand::Square);
        let right = |r: Rect| Point {
            x: r.right(),
            y: r.y,
        };
        blend(c, r, 6.0, right(r), &[rgb(0xff_ff_ff), pure]);
        let down = Point {
            x: r.x,
            y: r.bottom(),
        };
        blend(c, r, 6.0, down, &[alpha(rgb(0), 0.0), rgb(0)]);
        focus(c, Hand::Square, r, 6.0);
        let p = Point {
            x: r.x + self.hsv.1 * r.width,
            y: r.y + (1.0 - self.hsv.2) * r.height,
        };
        ring(c, p, 7.0, now);
        let r = place(Hand::Hue);
        let all: Vec<Color> = (0..=6)
            .map(|i| from_hsv((i as f32 / 6.0 % 1.0, 1.0, 1.0)))
            .collect();
        blend(c, r, 7.0, right(r), &all);
        focus(c, Hand::Hue, r, 7.0);
        let p = Point {
            x: r.x + 7.0 + self.hsv.0 * (r.width - 14.0),
            y: r.y + r.height / 2.0,
        };
        ring(c, p, 8.0, pure);
        let r = place(Hand::Text);
        let chip = rect(o.x, r.y, 30.0, 30.0);
        c.fill(chip, 6.0, now);
        c.stroke(chip, 6.0, 1.0, alpha(look.ink, 0.25));
        c.stroke(r, 6.0, 1.0, look.edge);
        focus(c, Hand::Text, r.grown([-2.0; 4]), 4.0);
        let text = rect(r.x + 10.0, r.y, r.width - 20.0, r.height);
        let wide = c.text(&self.text, text, 13.0, 500.0, look.ink, Align::Left);
        if self.here == Hand::Text {
            c.fill(
                rect(text.x + wide + 1.0, r.y + 8.0, 1.5, 14.0),
                0.0,
                look.ink,
            );
        }
        for (i, t) in self.chips.iter().enumerate() {
            let r = self.chip_place(i).moved(o.x, o.y);
            c.fill(r, 5.0, read(t).unwrap_or(rgb(0)));
            c.stroke(r, 5.0, 1.0, alpha(look.ink, 0.25));
            if self.keys && self.here == Hand::Chips && self.chip == i {
                c.stroke(r.grown([2.0; 4]), 7.0, 2.0, look.accent);
            }
        }
    }
}

/// The one that is open.
pub enum Picker {
    Days(Box<Calendar>),
    Hours(Clock),
    Colors(Colors),
}

impl Picker {
    pub fn size(&self) -> Size {
        let s = match self {
            Self::Days(d) => d.inner(),
            Self::Hours(h) => h.size(),
            Self::Colors(c) => c.size(),
        };
        Size {
            width: s.width + PAD * 2.0,
            height: s.height + PAD * 2.0,
        }
    }

    /// It was opened with the keyboard: where it is has to be seen.
    pub fn by_keyboard(&mut self) {
        match self {
            Self::Days(d) => d.keys = true,
            Self::Hours(h) => h.keys = true,
            Self::Colors(c) => c.keys = true,
        }
    }

    /// `at`, from its corner.
    pub fn press(&mut self, at: Point) -> Act {
        let at = inside(at);
        match self {
            Self::Days(d) => {
                d.keys = false;
                d.press(at)
            }
            Self::Hours(h) => {
                h.keys = false;
                h.press(at)
            }
            Self::Colors(c) => c.press(at),
        }
    }

    pub fn moved(&mut self, at: Point) -> Act {
        let at = inside(at);
        let changed = match self {
            Self::Days(d) => d.over(at),
            Self::Hours(h) => h.over(at),
            Self::Colors(c) => {
                return c.held.map_or(Act::Nothing, |h| c.slide(h, at));
            }
        };
        if changed { Act::Draw } else { Act::Nothing }
    }

    pub fn release(&mut self) {
        if let Self::Colors(c) = self {
            c.held = None;
        }
    }

    pub fn wheel(&mut self, at: Point, dy: f32) -> Act {
        let at = inside(at);
        let (clock, at) = match self {
            Self::Hours(h) => (Some(h), at),
            Self::Days(d) => {
                let x = at.x - CELL * 7.0 - PAD;
                if x < 0.0 || d.clock.is_none() {
                    if dy != 0.0 {
                        d.turn_month(if dy > 0.0 { 1 } else { -1 });
                    }
                    return Act::Draw;
                }
                (d.clock.as_mut(), Point { x, y: at.y })
            }
            Self::Colors(_) => (None, at),
        };
        if let Some(c) = clock
            && let Some((i, _)) = c.cell(at)
        {
            let to = c.columns[i].scroll + dy;
            c.scroll(i, to);
            c.over(at);
            return Act::Draw;
        }
        Act::Nothing
    }

    pub fn key(&mut self, key: &str, mods: Mods) -> Act {
        match self {
            Self::Days(d) => d.key(key, mods),
            Self::Colors(c) => c.key(key, mods),
            Self::Hours(h) => match key {
                "Escape" => Act::Close,
                "Enter" | " " => Act::Done(dates::text("time", h.at)),
                "Tab" => {
                    h.tab(mods.shift);
                    if h.keys { Act::Draw } else { Act::Close }
                }
                k => h.key(k),
            },
        }
    }

    pub fn draw(&self, c: &mut Canvas, r: Rect, look: &Look) {
        let o = Point {
            x: r.x + PAD,
            y: r.y + PAD,
        };
        match self {
            Self::Days(d) => d.draw(c, o, look),
            Self::Hours(h) => h.draw(c, o, look),
            Self::Colors(k) => k.draw(c, o, look),
        }
    }
}

fn inside(at: Point) -> Point {
    Point {
        x: at.x - PAD,
        y: at.y - PAD,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_there_and_back() {
        for t in [
            "#000000", "#ffffff", "#ff0000", "#2d6a4f", "#8800ff", "#7f7f7f",
        ] {
            assert_eq!(write(from_hsv(to_hsv(read(t).unwrap()))), t);
        }
    }

    #[test]
    fn a_calendar_with_the_keyboard() {
        let limits = Limits {
            min: dates::number("date", "2026-12-10"),
            max: None,
            step: Some(DAY),
            base: 0.0,
        };
        let v = dates::number("date", "2026-12-24");
        let mut c = Calendar::new("date", v, limits, true);
        let m = Mods::default();
        c.key("ArrowDown", m);
        c.key("ArrowRight", m);
        assert_eq!(c.view, (2027, 1));
        assert!(matches!(c.key("Enter", m), Act::Done(t) if t == "2027-01-01"));
        c.key("PageUp", m);
        c.key("ArrowRight", m);
        // The 2nd of December is before the first one that can be chosen.
        assert!(matches!(c.key("Enter", m), Act::Nothing));
    }
}
