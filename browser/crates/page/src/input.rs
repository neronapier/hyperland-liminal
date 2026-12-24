//! Mouse, keyboard, focus, selection, scrolling and searching: what the browser does with what the person does.
use crate::{
    bars,
    events::{Clip, Detail, Event, Mouse, Target},
    forms::{self, input_type, is_disabled, is_editable, is_text_field, snap, step},
    protocol::{Cursor, Edit, Input, Mods, ToShell},
    state::{Glide, State, attribute, has_attribute, tag},
    wire::Blob,
    world::Run,
};
use lb_css::style::{CursorKind, Overflow, UserSelect};
use lb_dom::{NodeData, NodeId, Position};
use lb_gfx::Point;
use lb_layout::{Hit, Move, TextPosition, dates};
use std::time::{Duration, Instant};

const GLIDE: Duration = Duration::from_millis(180);
const LINE: f32 = 40.0;

/// What the mouse was doing until now.
#[derive(Default)]
pub struct Pointer {
    pub at: Point,
    pub over: Option<NodeId>,
    /// The mouse is on the page, although it can have nothing under it.
    inside: bool,
    /// The layout with which it was last known what is under it.
    turn: u64,
    pressed: Option<NodeId>,
    /// Who has asked for all that the pointer does until it is released, and who has been told so.
    pub wanted: Option<NodeId>,
    captured: Option<NodeId>,
    /// Where it was the last time that it was told.
    told: Point,
    selecting: bool,
    /// A slider that is being dragged: from where in the thumb, and what it was before.
    sliding: Option<(NodeId, f32, String)>,
    bar: Option<bars::Held>,
    pub buttons: u16,
    cursor: Cursor,
    hover_link: String,
}

impl State {
    pub fn hit(&mut self, at: Point) -> Option<Hit> {
        self.relayout();
        let found = self.layout.hit(&self.scroll, at);
        // Below a short page there is still the page.
        found.or_else(|| {
            let view = self.viewport();
            let inside = (0.0..view.width).contains(&at.x) && (0.0..view.height).contains(&at.y);
            let element = self.document_element().filter(|_| inside)?;
            Some(Hit {
                element,
                text: None,
            })
        })
    }

    pub fn link_of(&self, n: NodeId) -> Option<NodeId> {
        std::iter::once(n).chain(self.doc.ancestors(n)).find(|a| {
            matches!(tag(&self.doc, *a), "a" | "area") && has_attribute(&self.doc, *a, "href")
        })
    }

    pub fn max_scroll_of(&self, node: Option<NodeId>) -> Point {
        match node.and_then(|n| self.layout.metrics(n)) {
            Some(m) => Point {
                x: (m.scroll.width - m.client.width).max(0.0),
                y: (m.scroll.height - m.client.height).max(0.0),
            },
            None if node.is_some() => Point::default(),
            None => self.max_scroll(),
        }
    }

    pub fn scroll_of(&self, node: Option<NodeId>) -> Point {
        match node {
            Some(n) => self.scroll.nodes.get(&n).copied().unwrap_or_default(),
            None => self.scroll.page,
        }
    }

    /// `true` if it has moved.
    pub fn scroll_to(&mut self, node: Option<NodeId>, to: Point) -> bool {
        let max = self.max_scroll_of(node);
        // To whole pixels of the screen: letters stay sharp, and what was drawn can be moved as it is.
        let scale = self.view.scale * self.view.zoom;
        let round = |v: f32, m: f32| ((v.clamp(0.0, m) * scale).round() / scale).min(m);
        let to = Point {
            x: round(to.x, max.x),
            y: round(to.y, max.y),
        };
        if to == self.scroll_of(node) || !(to.x.is_finite() && to.y.is_finite()) {
            return false;
        }
        match node {
            Some(n) => {
                self.scroll.nodes.insert(n, to);
            }
            None => {
                self.scroll.page = to;
                self.host.send(ToShell::ScrollAt { x: to.x, y: to.y });
            }
        }
        self.stale_paint = true;
        true
    }

    pub fn glide_to(&mut self, node: Option<NodeId>, to: Point) {
        let max = self.max_scroll_of(node);
        let to = Point {
            x: to.x.clamp(0.0, max.x),
            y: to.y.clamp(0.0, max.y),
        };
        if self.view.reduced_motion {
            self.scroll_to(node, to);
            return;
        }
        self.glide = Some(Glide {
            node,
            from: self.scroll_of(node),
            to,
            start: Instant::now(),
            time: GLIDE,
        });
    }

    /// Where it was going, to add to it: turning the wheel fast has to add up.
    pub(crate) fn heading(&self, node: Option<NodeId>) -> Point {
        self.glide
            .filter(|g| g.node == node)
            .map_or_else(|| self.scroll_of(node), |g| g.to)
    }

    pub fn glide_step(&mut self) -> Option<Option<NodeId>> {
        let g = self.glide?;
        let t = (g.start.elapsed().as_secs_f32() / g.time.as_secs_f32()).min(1.0);
        let k = 1.0 - (1.0 - t).powi(3);
        if t >= 1.0 {
            self.glide = None;
        }
        let at = Point {
            x: g.from.x + (g.to.x - g.from.x) * k,
            y: g.from.y + (g.to.y - g.from.y) * k,
        };
        self.scroll_to(g.node, at).then_some(g.node)
    }

    /// Scrolls whatever is around until the element is seen.
    pub fn show(&mut self, n: NodeId) {
        self.relayout();
        if let Some(r) = self.layout.bounding_rect(&self.scroll, n) {
            self.show_rect(r);
        }
    }

    pub(crate) fn show_rect(&mut self, r: lb_gfx::Rect) {
        let (view, at) = (self.viewport(), self.scroll.page);
        let mut to = at;
        if r.y < 0.0 || r.y + r.height > view.height {
            to.y = at.y + r.y - ((view.height - r.height) / 2.0).max(0.0);
        }
        if r.x < 0.0 || r.x + r.width > view.width {
            to.x = at.x + r.x - ((view.width - r.width) / 2.0).max(0.0);
        }
        if to != at {
            self.glide = None;
            self.scroll_to(None, to);
        }
    }

    /// The element that `#fragment` names; for `#top` and the empty one, the start.
    pub fn go_to_fragment(&mut self, fragment: &str) -> bool {
        let decoded =
            String::from_utf8_lossy(&lb_net::url::percent_decode(fragment.as_bytes())).into_owned();
        let named = |s: &Self, name: &str| {
            s.doc.by_id(name).or_else(|| {
                s.doc
                    .subtree(s.doc.root())
                    .find(|n| tag(&s.doc, *n) == "a" && attribute(&s.doc, *n, "name") == Some(name))
            })
        };
        let target = if fragment.is_empty() {
            None
        } else {
            named(self, fragment).or_else(|| named(self, &decoded))
        };
        self.style_state.target = target;
        self.stale_style = true;
        if let Some(t) = target {
            self.relayout();
            if let Some(r) = self.layout.bounding_rect(&self.scroll, t) {
                // `scroll-margin` of the target and `scroll-padding` of the page: room for a bar that stays on top.
                let styles = self.engine.styles();
                let margin = styles
                    .get(t)
                    .map_or(0.0, |s| s.layout.scroll_margin.top.resolve(0.0));
                let page = self.document_element().and_then(|e| styles.get(e));
                let pad =
                    page.and_then(|s| s.layout.scroll_padding.top.resolve(self.viewport().height));
                let to = Point {
                    x: self.scroll.page.x,
                    y: self.scroll.page.y + r.y - margin - pad.unwrap_or(0.0),
                };
                self.scroll_to(None, to);
            }
            return true;
        }
        let top = fragment.is_empty() || decoded.eq_ignore_ascii_case("top");
        if top {
            self.scroll_to(None, Point::default());
        }
        top
    }

    // --- Selection.

    pub fn place_caret(&mut self, n: NodeId) {
        let Some(f) = self.shown.fields.get(&n) else {
            return;
        };
        let (a, b) = f.selection;
        self.selection = Some((
            TextPosition { node: n, offset: a },
            TextPosition { node: n, offset: b },
        ));
        self.caret_on = true;
        self.stale_paint = true;
    }

    fn select(&mut self, a: TextPosition, b: TextPosition) {
        if a.node == b.node && self.shown.fields.contains_key(&a.node) {
            self.field(a.node).selection = (a.offset, b.offset);
        }
        self.selection = Some((a, b));
        self.caret_on = true;
        self.stale_paint = true;
    }

    fn text_at(&self, n: NodeId) -> Option<String> {
        match &self.doc.node(n).data {
            NodeData::Text(t) => Some(t.clone()),
            _ if is_text_field(&self.doc, n) => Some(self.value_of(n)),
            _ => None,
        }
    }

    pub fn select_all(&mut self) {
        if let Some(n) = self
            .style_state
            .focus
            .filter(|n| is_text_field(&self.doc, *n))
        {
            let end = self.field(n).value.len();
            self.select(
                TextPosition { node: n, offset: 0 },
                TextPosition {
                    node: n,
                    offset: end,
                },
            );
            return;
        }
        if let Some(h) = self.rich() {
            let place = |offset| TextPosition { node: h, offset };
            let many = self.doc.children(h).count();
            self.select(place(0), place(many));
            return;
        }
        let Some(body) = self.body() else { return };
        let texts: Vec<NodeId> = self
            .doc
            .subtree(body)
            .filter(
                |n| matches!(&self.doc.node(*n).data, NodeData::Text(t) if !t.trim().is_empty()),
            )
            .filter(|n| {
                self.doc
                    .parent(*n)
                    .is_some_and(|p| self.engine.styles().get(p).is_some())
            })
            .collect();
        if let (Some(a), Some(b)) = (texts.first(), texts.last()) {
            let end = self.text_at(*b).map_or(0, |t| t.len());
            self.select(
                TextPosition {
                    node: *a,
                    offset: 0,
                },
                TextPosition {
                    node: *b,
                    offset: end,
                },
            );
        }
    }

    pub fn selected_text(&mut self) -> String {
        let Some((a, b)) = self.shown_selection() else {
            return String::new();
        };
        if a.node == b.node && is_text_field(&self.doc, a.node) {
            if input_type(&self.doc, a.node) == "password" {
                return String::new();
            }
            let v = self.value_of(a.node);
            let (x, y) = (
                snap(&v, a.offset.min(b.offset)),
                snap(&v, a.offset.max(b.offset)),
            );
            return v[x..y].into();
        }
        self.layout.selected_text(a, b)
    }

    /// The word, or with `line` the whole paragraph, around a place.
    fn select_around(&mut self, at: TextPosition, line: bool) {
        let Some(t) = self.text_at(at.node) else {
            return;
        };
        let at_byte = snap(&t, at.offset);
        let (a, b) = if line {
            (
                t[..at_byte].rfind('\n').map_or(0, |i| i + 1),
                t[at_byte..].find('\n').map_or(t.len(), |i| at_byte + i),
            )
        } else {
            use lb_text::unicode_segmentation::UnicodeSegmentation;
            t.split_word_bound_indices()
                .find(|(i, w)| at_byte < i + w.len())
                .or_else(|| t.split_word_bound_indices().next_back())
                .map_or((0, 0), |(i, w)| (i, i + w.len()))
        };
        self.select(
            TextPosition { offset: a, ..at },
            TextPosition { offset: b, ..at },
        );
    }

    fn can_select(&self, n: NodeId) -> bool {
        if std::iter::once(n)
            .chain(self.doc.ancestors(n))
            .any(|a| tag(&self.doc, a) == "button")
        {
            return false;
        }
        std::iter::once(n)
            .chain(self.doc.ancestors(n))
            .find_map(|a| {
                self.engine
                    .styles()
                    .get(a)
                    .map(|s| s.layout.user_select)
                    .filter(|u| *u != UserSelect::Auto)
            })
            != Some(UserSelect::None)
    }

    // --- Searching.

    pub fn find(&mut self, text: &str, forward: bool, again: bool) {
        self.relayout();
        let wanted: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
        if !again || self.found.is_empty() {
            self.found.clear();
            if !wanted.is_empty() {
                self.found = self.matches(&wanted);
            }
        }
        let total = self.found.len();
        if total == 0 {
            self.selection = None;
            self.stale_paint = true;
            self.host.send(ToShell::Found {
                current: 0,
                total: 0,
            });
            return;
        }
        let now = self
            .selection
            .and_then(|s| self.found.iter().position(|f| *f == s));
        let next = match now {
            Some(i) if again && forward => (i + 1) % total,
            Some(i) if again => (i + total - 1) % total,
            Some(i) => i,
            // The first one from what is on the screen.
            None => self
                .found
                .iter()
                .position(|(a, _)| {
                    self.layout
                        .caret(&self.scroll, *a)
                        .is_some_and(|r| r.y >= 0.0)
                })
                .unwrap_or(0),
        };
        let (a, b) = self.found[next];
        self.selection = Some((a, b));
        self.stale_paint = true;
        if let Some(r) = self.layout.caret(&self.scroll, a) {
            self.show_rect(r);
        }
        self.host.send(ToShell::Found {
            current: next as u32 + 1,
            total: total as u32,
        });
    }

    /// Also when it is split among several elements, but not across paragraphs.
    fn matches(&self, wanted: &[char]) -> Vec<(TextPosition, TextPosition)> {
        const MAX: usize = 10_000;
        let mut out = vec![];
        // Each letter in lower case, and where it was.
        let mut run: Vec<(char, NodeId, usize, usize)> = vec![];
        let mut block = None;
        let mut flush = |run: &mut Vec<(char, NodeId, usize, usize)>| {
            let mut i = 0;
            while i + wanted.len() <= run.len() && out.len() < MAX {
                if run[i..i + wanted.len()]
                    .iter()
                    .zip(wanted)
                    .all(|(a, b)| a.0 == *b)
                {
                    let (a, z) = (run[i], run[i + wanted.len() - 1]);
                    out.push((
                        TextPosition {
                            node: a.1,
                            offset: a.2,
                        },
                        TextPosition {
                            node: z.1,
                            offset: z.3,
                        },
                    ));
                    i += wanted.len();
                } else {
                    i += 1;
                }
            }
            run.clear();
        };
        let Some(body) = self.body() else {
            return vec![];
        };
        for n in self.doc.subtree(body) {
            let NodeData::Text(t) = &self.doc.node(n).data else {
                continue;
            };
            let seen = self.doc.parent(n).is_some_and(|p| {
                self.layout
                    .rects(&self.scroll, p)
                    .iter()
                    .any(|r| r.width > 0.0)
            });
            if !seen {
                continue;
            }
            let own = self.doc.ancestors(n).find(|a| {
                self.engine
                    .styles()
                    .get(*a)
                    .is_some_and(|s| !s.layout.display.is_inline())
            });
            if own != block {
                flush(&mut run);
                block = own;
            }
            let mut space = run.last().is_none_or(|l| l.0 == ' ');
            for (i, c) in t.char_indices() {
                if c.is_whitespace() {
                    if !space {
                        run.push((' ', n, i, i + c.len_utf8()));
                    }
                    space = true;
                } else {
                    run.extend(c.to_lowercase().map(|l| (l, n, i, i + c.len_utf8())));
                    space = false;
                }
            }
        }
        flush(&mut run);
        out
    }

    fn cursor_for(&self, hit: Option<Hit>, at: Point) -> Cursor {
        let Some(h) = hit else { return Cursor::Default };
        let kind = self
            .engine
            .styles()
            .get(h.element)
            .map(|s| s.text.cursor.kind)
            .unwrap_or_default();
        match kind {
            CursorKind::Auto => {
                if self.link_of(h.element).is_some() || self.on_play_button(h.element, at) {
                    Cursor::Pointer
                } else if (h.text.is_some() && self.can_select(h.element))
                    || is_editable(&self.doc, h.element)
                {
                    Cursor::Text
                } else {
                    Cursor::Default
                }
            }
            CursorKind::None => Cursor::None,
            CursorKind::Help => Cursor::Help,
            CursorKind::Pointer => Cursor::Pointer,
            CursorKind::Progress => Cursor::Progress,
            CursorKind::Wait => Cursor::Wait,
            CursorKind::Cell | CursorKind::Crosshair => Cursor::Crosshair,
            CursorKind::Text | CursorKind::VerticalText => Cursor::Text,
            CursorKind::Move | CursorKind::AllScroll => Cursor::Move,
            CursorKind::NoDrop | CursorKind::NotAllowed => Cursor::NotAllowed,
            CursorKind::Grab => Cursor::Grab,
            CursorKind::Grabbing => Cursor::Grabbing,
            CursorKind::EResize | CursorKind::WResize | CursorKind::EwResize => Cursor::EwResize,
            CursorKind::NResize | CursorKind::SResize | CursorKind::NsResize => Cursor::NsResize,
            CursorKind::NeResize | CursorKind::SwResize | CursorKind::NeswResize => {
                Cursor::NeswResize
            }
            CursorKind::NwResize | CursorKind::SeResize | CursorKind::NwseResize => {
                Cursor::NwseResize
            }
            CursorKind::ColResize => Cursor::ColResize,
            CursorKind::RowResize => Cursor::RowResize,
            CursorKind::ZoomIn => Cursor::ZoomIn,
            CursorKind::ZoomOut => Cursor::ZoomOut,
            _ => Cursor::Default,
        }
    }

    pub fn is_focusable(&self, n: NodeId) -> bool {
        match lb_layout::says_editable(&self.doc, n) {
            Some(true) if self.host_of(n) == Some(n) => {
                return self.engine.styles().get(n).is_some();
            }
            // A link that is being written is not one to follow.
            _ if matches!(tag(&self.doc, n), "a" | "area") && self.host_of(n).is_some() => {
                return false;
            }
            _ => {}
        }
        if self.is_off(n) || self.engine.styles().get(n).is_none() {
            return false;
        }
        let index =
            attribute(&self.doc, n, "tabindex").is_some_and(|t| t.trim().parse::<i32>().is_ok());
        index
            || match tag(&self.doc, n) {
                "a" | "area" => has_attribute(&self.doc, n, "href"),
                "input" => input_type(&self.doc, n) != "hidden",
                "button" | "select" | "textarea" | "iframe" | "summary" => true,
                _ => false,
            }
    }

    fn tab_order(&self) -> Vec<NodeId> {
        let mut all: Vec<(i32, NodeId)> = self
            .doc
            .subtree(self.doc.root())
            .filter(|n| self.is_focusable(*n))
            .filter(|n| {
                self.layout
                    .rects(&self.scroll, *n)
                    .iter()
                    .any(|r| r.width > 0.0 || r.height > 0.0)
            })
            .filter_map(|n| {
                let i = attribute(&self.doc, n, "tabindex")
                    .and_then(|t| t.trim().parse().ok())
                    .unwrap_or(0);
                (i >= 0).then_some((if i == 0 { i32::MAX } else { i }, n))
            })
            .collect();
        all.sort_by_key(|a| a.0);
        all.into_iter().map(|a| a.1).collect()
    }
}

impl Run<'_> {
    pub fn input(&mut self, input: Input) {
        if !self.input_to_frame(&input) {
            self.input_here(input);
        }
    }

    pub(crate) fn input_here(&mut self, input: Input) {
        let zoom = self.w.state.borrow().view.zoom;
        let p = |x: f32, y: f32| Point {
            x: x / zoom,
            y: y / zoom,
        };
        if matches!(
            input,
            Input::Wheel { .. } | Input::Down { .. } | Input::Key { down: true, .. }
        ) {
            self.w.state.borrow_mut().aim = None;
        }
        match input {
            Input::Move { x, y, mods } => self.pointer_moved(p(x, y), mods),
            Input::Leave => self.pointer_left(),
            Input::Down {
                x,
                y,
                button,
                clicks,
                mods,
            } => {
                self.w.activated.set(Some(Instant::now()));
                self.pointer_down(p(x, y), button, clicks, mods);
            }
            Input::Up { x, y, button, mods } => self.pointer_up(p(x, y), button, mods),
            Input::Wheel {
                x,
                y,
                dx,
                dy,
                smooth,
                mods,
            } => self.wheel(p(x, y), dx / zoom, dy / zoom, smooth, mods),
            Input::Key {
                down,
                key,
                code,
                text,
                repeat,
                mods,
            } => {
                if down {
                    self.w.activated.set(Some(Instant::now()));
                }
                self.key(down, &key, &code, &text, repeat, mods);
            }
            Input::Compose { text, done } => {
                self.w.activated.set(Some(Instant::now()));
                self.compose(&text, done);
            }
            Input::Text { text } => {
                let target = self.w.state.borrow().style_state.focus;
                let Some(t) = target else { return };
                let clip = Clip::new(vec![("text/plain".into(), text.clone())].into());
                let e = Event::cancelable("paste").with(Detail::Clipboard(clip.clone()));
                let go = self.fire(Target::Node(t), e);
                // It is given for this moment, not for a page to keep on looking.
                clip.borrow_mut().clear();
                if go {
                    self.paste_date(t, &text);
                    if self.w.state.borrow().rich().is_some() {
                        self.rich_text(&text, "insertFromPaste", true);
                    } else {
                        self.insert_text(&text, "insertFromPaste");
                    }
                }
            }
        }
    }

    fn mouse(&self, at: Point, button: i16, clicks: u32, mods: Mods) -> Mouse {
        Mouse {
            x: at.x,
            y: at.y,
            button,
            buttons: self.w.web.pointer.borrow().buttons,
            clicks,
            mods,
            related: None,
            moved: (0.0, 0.0),
        }
    }

    /// Who gets what the pointer does: the one under it, or the one that has captured it.
    fn aimed(&mut self, hit: Option<Hit>, m: &Mouse) -> Option<Hit> {
        let (wanted, captured) = {
            let mut p = self.w.web.pointer.borrow_mut();
            let s = self.w.state.borrow();
            if p.wanted
                .is_some_and(|n| !crate::web::change::is_connected_in(&s, n))
            {
                p.wanted = None;
            }
            let wanted = p.wanted;
            (wanted, std::mem::replace(&mut p.captured, wanted))
        };
        if wanted != captured {
            let event = |name| Event::bubbling(name).with(Detail::Pointer(m.clone()));
            if let Some(n) = captured {
                let there = crate::web::change::is_connected_in(&self.w.state.borrow(), n);
                let to = if there {
                    Target::Node(n)
                } else {
                    Target::Document
                };
                self.fire(to, event("lostpointercapture"));
            }
            if let Some(n) = wanted {
                self.fire(Target::Node(n), event("gotpointercapture"));
            }
        }
        match wanted {
            Some(element) => Some(Hit {
                element,
                text: None,
            }),
            None => hit,
        }
    }

    /// Both forms of the same event: that of the pointer, and that of the mouse of all life.
    fn fire_mouse(
        &mut self,
        n: NodeId,
        pointer: &'static str,
        mouse: &'static str,
        m: &Mouse,
    ) -> bool {
        let a = pointer.is_empty()
            || self.fire(
                Target::Node(n),
                Event::cancelable(pointer).with(Detail::Pointer(m.clone())),
            );
        a && self.fire(
            Target::Node(n),
            Event::cancelable(mouse).with(Detail::Mouse(m.clone())),
        )
    }

    fn hover(&mut self, hit: Option<Hit>, m: &Mouse) {
        let over = hit.map(|h| h.element);
        let old = std::mem::replace(&mut self.w.web.pointer.borrow_mut().over, over);
        if old == over {
            return;
        }
        {
            let mut s = self.w.state.borrow_mut();
            s.style_state.hover = over;
            s.stale_style = true;
        }
        if self.cx.is_none() {
            return;
        }
        let (left, entered) = {
            let s = self.w.state.borrow();
            let line = |n: Option<NodeId>| -> Vec<NodeId> {
                n.filter(|n| s.doc.is_alive(*n))
                    .map(|n| {
                        std::iter::once(n)
                            .chain(s.doc.ancestors(n))
                            .filter(|a| s.doc.element(*a).is_some())
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let (a, b) = (line(old), line(over));
            (
                a.iter()
                    .copied()
                    .filter(|n| !b.contains(n))
                    .collect::<Vec<_>>(),
                b.iter()
                    .copied()
                    .filter(|n| !a.contains(n))
                    .collect::<Vec<_>>(),
            )
        };
        let with = |related| Mouse {
            related,
            ..m.clone()
        };
        if let Some(o) = old {
            self.fire_mouse(o, "pointerout", "mouseout", &with(over));
        }
        for n in left {
            for (name, d) in [
                ("pointerleave", Detail::Pointer(with(over))),
                ("mouseleave", Detail::Mouse(with(over))),
            ] {
                self.fire(Target::Node(n), Event::plain(name).with(d));
            }
        }
        if let Some(n) = over {
            self.fire_mouse(n, "pointerover", "mouseover", &with(old));
        }
        for n in entered.into_iter().rev() {
            for (name, d) in [
                ("pointerenter", Detail::Pointer(with(old))),
                ("mouseenter", Detail::Mouse(with(old))),
            ] {
                self.fire(Target::Node(n), Event::plain(name).with(d));
            }
        }
    }

    fn pointer_moved(&mut self, at: Point, mods: Mods) {
        {
            let mut p = self.w.web.pointer.borrow_mut();
            (p.at, p.inside) = (at, true);
        }
        let bar = self.w.web.pointer.borrow().bar;
        if let Some(b) = bar {
            let moved = self.w.state.borrow_mut().drag_bar(b, at);
            if moved {
                self.scrolled(b.node());
            }
            return;
        }
        if self.popup_over(at) {
            return;
        }
        let sliding = self.w.web.pointer.borrow().sliding.clone();
        let hit = self.w.state.borrow_mut().hit(at);
        let mut m = self.mouse(at, 0, 0, mods);
        let hit = self.aimed(hit, &m);
        let told = std::mem::replace(&mut self.w.web.pointer.borrow_mut().told, at);
        m.moved = (at.x - told.x, at.y - told.y);
        self.hover(hit, &m);
        if let Some(h) = hit {
            self.fire_mouse(h.element, "pointermove", "mousemove", &m);
        }
        if let Some((n, grip, _)) = sliding {
            self.slide(n, at.x - grip);
        }
        if self.w.web.pointer.borrow().selecting {
            let mut s = self.w.state.borrow_mut();
            // Beyond an edge, the page follows.
            let view = s.viewport();
            let out = if at.y < 0.0 {
                at.y
            } else {
                (at.y - view.height).max(0.0)
            };
            if out != 0.0 {
                let to = Point {
                    y: s.scroll.page.y + out,
                    ..s.scroll.page
                };
                s.scroll_to(None, to);
            }
            if let Some((a, _)) = s.selection
                && let Some(b) = s.layout.position_at(&s.scroll, at)
                && (b.node == a.node || !s.shown.fields.contains_key(&a.node))
            {
                s.select(a, b);
            }
        }
        self.tell_hover(hit);
    }

    /// The shape of the cursor and the address of the link, if they change.
    fn tell_hover(&mut self, hit: Option<Hit>) {
        let s = self.w.state.borrow();
        let mut p = self.w.web.pointer.borrow_mut();
        let cursor = if p.selecting {
            Cursor::Text
        } else {
            s.cursor_for(hit, p.at)
        };
        if cursor != p.cursor {
            p.cursor = cursor;
            s.host.send(ToShell::Cursor { cursor });
        }
        let link = hit
            .and_then(|h| s.link_of(h.element))
            .and_then(|l| s.resolve(attribute(&s.doc, l, "href")?))
            .map(|u| u.to_string())
            .unwrap_or_default();
        if link != p.hover_link {
            p.hover_link.clone_from(&link);
            s.host.send(ToShell::Hover { url: link });
        }
    }

    fn pointer_left(&mut self) {
        self.w.web.pointer.borrow_mut().inside = false;
        let at = self.w.web.pointer.borrow().at;
        let m = self.mouse(at, 0, 0, Mods::default());
        self.hover(None, &m);
        self.tell_hover(None);
    }

    fn pointer_down(&mut self, at: Point, button: u8, clicks: u8, mods: Mods) {
        let bit = [1, 4, 2, 8, 16]
            .get(usize::from(button))
            .copied()
            .unwrap_or(0);
        {
            let mut p = self.w.web.pointer.borrow_mut();
            p.buttons |= bit;
            (p.at, p.inside) = (at, true);
        }
        if button == 0 && self.on_scrollbar(at) {
            return;
        }
        let hit = self.w.state.borrow_mut().hit(at);
        let m = self.mouse(at, i16::from(button), u32::from(clicks), mods);
        let hit = self.aimed(hit, &m);
        self.w.web.pointer.borrow_mut().told = at;
        self.hover(hit, &m);
        if self.press_popup(at) {
            return;
        }
        let Some(h) = hit else { return };
        {
            let mut p = self.w.web.pointer.borrow_mut();
            p.pressed = Some(h.element);
            let mut s = self.w.state.borrow_mut();
            s.glide = None;
            s.style_state.active = Some(h.element);
            s.stale_style = true;
        }
        if !self.fire_mouse(h.element, "pointerdown", "mousedown", &m) {
            return;
        }
        let focus = {
            let s = self.w.state.borrow();
            std::iter::once(h.element)
                .chain(s.doc.ancestors(h.element))
                .find(|n| s.is_focusable(*n))
                .or_else(|| {
                    s.doc
                        .ancestors(h.element)
                        .chain([h.element])
                        .find(|n| tag(&s.doc, *n) == "label")
                        .and_then(|l| s.labelled(l))
                })
        };
        // The right button keeps what was selected if it is pressed over it.
        if button == 2 {
            let keep = self.w.state.borrow().is_over_selection(at);
            if keep {
                return;
            }
        }
        if button > 0 && focus.is_none() {
            return;
        }
        self.focus(focus, false);
        if button == 0
            && let Some(n) = focus.filter(|n| *n == h.element)
            && self.press_control(n, at)
        {
            return;
        }
        self.finish_composing();
        let mut s = self.w.state.borrow_mut();
        s.relayout();
        let host = s.host_of(h.element);
        let found = match host {
            Some(host) => s.place_in(host, at),
            None => s.layout.position_at(&s.scroll, at),
        };
        let Some(pos) = found else {
            s.selection = None;
            s.stale_paint = true;
            return;
        };
        let field = is_text_field(&s.doc, pos.node);
        if field && focus != Some(pos.node) || !s.can_select(h.element) || (button > 0 && !field) {
            s.selection = None;
            s.stale_paint = true;
            return;
        }
        if field {
            s.field(pos.node);
        }
        let on_text = field || h.text.is_some();
        match clicks {
            _ if mods.shift && s.selection.is_some() => {
                let (a, _) = s.selection.unwrap_or((pos, pos));
                s.select(a, pos);
            }
            2 if on_text => s.select_around(pos, false),
            3.. if on_text => s.select_around(pos, true),
            _ => s.select(pos, pos),
        }
        // A link is not selected by dragging it.
        if button == 0 && (s.link_of(h.element).is_none() || field || host.is_some()) {
            self.w.web.pointer.borrow_mut().selecting = true;
        }
    }

    fn on_scrollbar(&mut self, at: Point) -> bool {
        let mut s = self.w.state.borrow_mut();
        s.relayout();
        let Some(held) = s.press_bar(at) else {
            return false;
        };
        self.w.web.pointer.borrow_mut().bar = held;
        true
    }

    fn pointer_up(&mut self, at: Point, button: u8, mods: Mods) {
        let bit = [1, 4, 2, 8, 16]
            .get(usize::from(button))
            .copied()
            .unwrap_or(0);
        let (pressed, bar) = {
            let mut p = self.w.web.pointer.borrow_mut();
            p.buttons &= !bit;
            p.selecting = false;
            (p.pressed.take(), p.bar.take())
        };
        self.release_popup();
        let slid = self.w.web.pointer.borrow_mut().sliding.take();
        if bar.is_some() {
            return;
        }
        {
            let mut s = self.w.state.borrow_mut();
            s.style_state.active = None;
            s.stale_style = true;
        }
        let under = self.w.state.borrow_mut().hit(at);
        let m = self.mouse(at, i16::from(button), 1, mods);
        let hit = self.aimed(under, &m);
        if let Some(h) = hit {
            self.fire_mouse(h.element, "pointerup", "mouseup", &m);
        }
        if self.w.web.pointer.borrow().buttons == 0 {
            // Now that it is released, it is of the one that is under it again.
            self.w.web.pointer.borrow_mut().wanted = None;
            self.aimed(under, &m);
            self.hover(under, &m);
        }
        if let Some((n, _, before)) = slid {
            let changed = self.w.state.borrow().value_of(n) != before;
            if changed {
                self.fire(Target::Node(n), Event::bubbling("change"));
            }
        }
        let Some(h) = hit else { return };
        let Some(p) = pressed else { return };
        // A click belongs to the closest element that was both pressed and released.
        let common = {
            let s = self.w.state.borrow();
            let up: Vec<NodeId> = std::iter::once(h.element)
                .chain(s.doc.ancestors(h.element))
                .collect();
            std::iter::once(p)
                .chain(s.doc.ancestors(p))
                .find(|n| up.contains(n) && s.doc.element(*n).is_some())
        };
        let Some(n) = common else { return };
        match button {
            0 => {
                let selected = self.w.state.borrow().selection.is_some_and(|(a, b)| a != b);
                let link = self.w.state.borrow().link_of(n).is_some();
                if !(selected && link) {
                    self.click(n, m);
                }
                // The page also gets its click, but it cannot press the button by itself.
                if self.w.state.borrow().on_play_button(n, at) {
                    self.menu(n, at);
                }
            }
            1 => {
                if self.fire(
                    Target::Node(n),
                    Event::cancelable("auxclick").with(Detail::Pointer(m.clone())),
                ) {
                    self.follow(n, true);
                }
            }
            2 if self.fire(
                Target::Node(n),
                Event::cancelable("contextmenu").with(Detail::Pointer(m)),
            ) =>
            {
                self.menu(n, at);
            }
            _ => {}
        }
        self.tell_hover(hit);
    }

    fn menu(&mut self, n: NodeId, at: Point) {
        let mut s = self.w.state.borrow_mut();
        let link = s
            .link_of(n)
            .and_then(|l| s.resolve(attribute(&s.doc, l, "href")?));
        let image = s.shown.of_node.get(&n).and_then(|(k, _)| k.parse().ok());
        let media = s.media_of(n);
        let editable = is_editable(&s.doc, n) || s.host_of(n).is_some();
        let selection = s.selected_text();
        let z = s.view.zoom;
        s.host.send(ToShell::Menu {
            x: at.x * z,
            y: at.y * z,
            link,
            image,
            media,
            selection,
            editable,
        });
    }

    /// `click` and what the element does by itself. Also `element.click()`.
    pub fn click(&mut self, n: NodeId, m: Mouse) {
        if self.w.state.borrow().is_off(n) {
            return;
        }
        // The element that does something: the one pressed or the closest around it.
        let active = {
            let s = self.w.state.borrow();
            std::iter::once(n)
                .chain(s.doc.ancestors(n))
                .find(|a| match tag(&s.doc, *a) {
                    "a" | "area" => has_attribute(&s.doc, *a, "href"),
                    "input" | "button" | "label" | "summary" | "select" | "option" => true,
                    _ => false,
                })
        };
        // Boxes change before asking, and go back if the page says no.
        let mut before = None;
        if let Some(a) = active {
            let mut s = self.w.state.borrow_mut();
            let kind = input_type(&s.doc, a);
            if tag(&s.doc, a) == "input" && matches!(kind.as_str(), "checkbox" | "radio") {
                let old: Vec<(NodeId, bool)> = if kind == "radio" {
                    s.radio_group(a)
                } else {
                    vec![a]
                }
                .into_iter()
                .map(|r| (r, s.is_checked(r)))
                .collect();
                let on = kind == "radio" || !s.is_checked(a);
                let changed = on != s.is_checked(a);
                s.set_checked(a, on);
                before = Some((old, changed));
            }
        }
        let clicks = m.clicks.max(1);
        let go = self.fire(
            Target::Node(n),
            Event::cancelable("click").with(Detail::Pointer(Mouse {
                clicks,
                ..m.clone()
            })),
        );
        if clicks == 2 {
            self.fire(
                Target::Node(n),
                Event::cancelable("dblclick").with(Detail::Mouse(m.clone())),
            );
        }
        if !go {
            if let Some((old, _)) = before {
                let mut s = self.w.state.borrow_mut();
                old.into_iter().for_each(|(r, on)| {
                    s.shown.checked.insert(r, on);
                });
                s.stale_style = true;
                s.stale_layout = true;
            }
            return;
        }
        let Some(a) = active else { return };
        if let Some((_, changed)) = before {
            if changed {
                self.fire(Target::Node(a), Event::bubbling("input"));
                self.fire(Target::Node(a), Event::bubbling("change"));
            }
            return;
        }
        let (t, kind, form) = {
            let s = self.w.state.borrow();
            (
                tag(&s.doc, a).to_string(),
                input_type(&s.doc, a),
                s.doc.form_owner(a),
            )
        };
        match t.as_str() {
            "a" | "area" => self.follow(a, m.mods.ctrl),
            "input" | "button" => match (kind.as_str(), form) {
                ("file", _) => self.ask_files(a),
                ("color", _) => self.open_popup(a),
                ("submit" | "image", Some(f)) => self.submit(f, Some(a)),
                ("reset", Some(f)) => self.reset(f),
                _ => {}
            },
            "label" => {
                let to = self.w.state.borrow().labelled(a);
                let inside = to.is_some_and(|t| {
                    t == n || self.w.state.borrow().doc.ancestors(n).any(|x| x == t)
                });
                if let Some(t) = to.filter(|_| !inside) {
                    self.click(t, m);
                }
            }
            "summary" => {
                let mut s = self.w.state.borrow_mut();
                let details = s.doc.parent(a).filter(|p| tag(&s.doc, *p) == "details");
                if let Some(d) = details {
                    if has_attribute(&s.doc, d, "open") {
                        s.doc.remove_attribute(d, "open");
                    } else {
                        s.doc.set_attribute(d, "open", "");
                    }
                    drop(s);
                    self.fire(Target::Node(d), Event::plain("toggle"));
                }
            }
            "select" => self.open_popup(a),
            _ => {}
        }
    }

    /// Goes where the link of `n` points, if there is one.
    pub fn follow(&mut self, n: NodeId, new_tab: bool) {
        let s = self.w.state.borrow();
        let Some(l) = s.link_of(n) else { return };
        let Some(url) = s.resolve(attribute(&s.doc, l, "href").unwrap_or_default()) else {
            return;
        };
        // Out of this process nobody knows what a `blob:` is.
        let url = crate::web::blobs::whole(&s, &url).unwrap_or(url);
        if let Some(name) = attribute(&s.doc, l, "download") {
            s.host.send(ToShell::Download {
                url,
                name: name.into(),
            });
            return;
        }
        let target = attribute(&s.doc, l, "target")
            .unwrap_or_default()
            .to_string();
        let blank = target.trim().eq_ignore_ascii_case("_blank");
        drop(s);
        if !new_tab
            && url.scheme() != "javascript"
            && self.w.send_to(&target, &url, "GET", &Blob::default(), "")
        {
            return;
        }
        self.navigate(url, new_tab || blank, false);
    }

    /// To another place, that may be in this same document.
    pub fn navigate(&mut self, url: lb_net::Url, new_tab: bool, replace: bool) {
        if url.scheme() == "javascript" {
            let code = url.to_string().split_off("javascript:".len());
            self.run_url_script(&code);
            return;
        }
        let old = self.w.state.borrow().url.clone();
        if !new_tab && url.fragment().is_some() && url.equals_without_fragment(&old) {
            {
                let mut s = self.w.state.borrow_mut();
                let replace = replace || url == old;
                s.url = url.clone();
                s.host.send(ToShell::Entry {
                    url: url.clone(),
                    state: None,
                    replace,
                });
                s.go_to_fragment(url.fragment().unwrap_or_default());
            }
            if url != old {
                let e = Event::plain("hashchange").with(Detail::HashChange {
                    old: old.to_string(),
                    new: url.to_string(),
                });
                self.fire(Target::Window, e);
            }
            return;
        }
        let user = self.w.user_active();
        let s = self.w.state.borrow();
        let url = crate::web::blobs::whole(&s, &url).unwrap_or(url);
        s.host.send(ToShell::Navigate {
            document: s.id,
            url,
            method: "GET".into(),
            body: Blob::default(),
            kind: String::new(),
            replace,
            new_tab,
            user,
        });
    }

    fn wheel(&mut self, at: Point, dx: f32, dy: f32, smooth: bool, mods: Mods) {
        if self.popup_wheel(at, dy) {
            return;
        }
        let hit = self.w.state.borrow_mut().hit(at);
        let (dx, dy) = if mods.shift && dx == 0.0 {
            (dy, 0.0)
        } else {
            (dx, dy)
        };
        if let Some(h) = hit {
            let mouse = self.mouse(at, 0, 0, mods);
            let e = Event::cancelable("wheel").with(Detail::Wheel { mouse, dx, dy });
            if !self.fire(Target::Node(h.element), e) {
                return;
            }
        }
        let node = {
            let mut s = self.w.state.borrow_mut();
            s.relayout();
            let node = s.layout.scrollable_at(&s.scroll, at, dx, dy);
            if node.is_none() && s.page_is_locked() {
                return;
            }
            let from = s.heading(node);
            let to = Point {
                x: from.x + dx,
                y: from.y + dy,
            };
            if smooth {
                s.glide_to(node, to);
                return;
            }
            s.glide = None;
            if !s.scroll_to(node, to) {
                return;
            }
            node
        };
        self.scrolled(node);
    }

    pub fn scrolled(&mut self, node: Option<NodeId>) {
        match node {
            Some(n) => self.fire(Target::Node(n), Event::plain("scroll")),
            None => self.fire(Target::Document, Event::bubbling("scroll")),
        };
        self.look_under_pointer();
    }

    /// With the mouse still, what is under it can be another thing after scrolling or after a change of the page.
    fn look_under_pointer(&mut self) {
        let (at, inside) = {
            let p = self.w.web.pointer.borrow();
            (p.at, p.inside)
        };
        if inside {
            let hit = self.w.state.borrow_mut().hit(at);
            let m = self.mouse(at, 0, 0, Mods::default());
            self.hover(hit, &m);
            if self.w.web.popup.borrow().is_none() {
                self.tell_hover(hit);
            }
        }
    }

    /// The same, if the page has been laid out again since the last time.
    pub fn layout_changed(&mut self) {
        let turn = {
            let mut s = self.w.state.borrow_mut();
            if s.body().is_none() || !s.can_paint() {
                return;
            }
            s.relayout();
            s.layout_turn
        };
        if std::mem::replace(&mut self.w.web.pointer.borrow_mut().turn, turn) != turn {
            self.look_under_pointer();
        }
    }

    // --- Focus.

    pub fn focus(&mut self, to: Option<NodeId>, keyboard: bool) {
        let old = self.w.state.borrow().style_state.focus;
        if old == to {
            return;
        }
        self.finish_composing();
        if let Some(o) = old {
            let changed = {
                let mut s = self.w.state.borrow_mut();
                let text = is_text_field(&s.doc, o);
                s.style_state.focus = None;
                s.stale_style = true;
                s.close_parts(o);
                text && s
                    .shown
                    .fields
                    .get(&o)
                    .is_some_and(|f| f.dirty && f.value != f.before)
            };
            if changed {
                self.fire(Target::Node(o), Event::bubbling("change"));
            }
            self.fire(
                Target::Node(o),
                Event::plain("blur").with(Detail::Focus { related: to }),
            );
            self.fire(
                Target::Node(o),
                Event::bubbling("focusout").with(Detail::Focus { related: to }),
            );
        }
        let Some(n) = to else {
            self.w
                .state
                .borrow()
                .host
                .send(ToShell::Caret { rect: None });
            return;
        };
        {
            let mut s = self.w.state.borrow_mut();
            if s.style_state.focus.is_some() || !s.is_focusable(n) {
                return;
            }
            s.style_state.focus = Some(n);
            let text = is_text_field(&s.doc, n);
            let date = s.is_date(n);
            let rich = s.host_of(n) == Some(n);
            s.style_state.focus_visible = keyboard || text || date || rich;
            if rich && !(s.selection).is_some_and(|x| s.host_of(x.1.node) == Some(n)) {
                let start = s.start_in(n);
                s.select(start, start);
            }
            if date {
                s.open_parts(n);
                s.mark_part(n);
            }
            if text {
                let f = s.field(n);
                f.before.clone_from(&f.value);
                if keyboard {
                    f.selection = (0, f.value.len());
                }
                s.place_caret(n);
            }
            s.stale_style = true;
        }
        self.fire(
            Target::Node(n),
            Event::plain("focus").with(Detail::Focus { related: old }),
        );
        self.fire(
            Target::Node(n),
            Event::bubbling("focusin").with(Detail::Focus { related: old }),
        );
    }

    fn focus_next(&mut self, back: bool) {
        let next = {
            let mut s = self.w.state.borrow_mut();
            s.relayout();
            let all = s.tab_order();
            let now = s
                .style_state
                .focus
                .and_then(|f| all.iter().position(|n| *n == f));
            match (now, back) {
                (Some(i), false) => all.get(i + 1).copied(),
                (Some(i), true) => i.checked_sub(1).and_then(|i| all.get(i)).copied(),
                (None, false) => all.first().copied(),
                (None, true) => all.last().copied(),
            }
        };
        self.focus(next, true);
        if let Some(n) = next {
            self.w.state.borrow_mut().show(n);
        }
    }

    // --- Keyboard.

    fn key(&mut self, down: bool, key: &str, code: &str, text: &str, repeat: bool, mods: Mods) {
        let target = {
            let s = self.w.state.borrow();
            s.style_state
                .focus
                .or_else(|| s.body())
                .or_else(|| s.document_element())
        };
        let Some(n) = target else { return };
        let e = Event::cancelable(if down { "keydown" } else { "keyup" }).with(Detail::Key {
            key: key.into(),
            code: code.into(),
            repeat,
            mods,
        });
        let go = self.fire(Target::Node(n), e);
        if !go || !down {
            // The space bar presses on release, as with the mouse.
            if go && key == " " && !mods.ctrl {
                self.space_released(n);
            }
            return;
        }
        if self.popup_key(key, mods) || self.date_key(n, key, mods) {
            return;
        }
        let rich = self.w.state.borrow().rich().is_some();
        let field = rich || is_editable(&self.w.state.borrow().doc, n);
        if !text.is_empty() && !mods.ctrl && !mods.logo && key.chars().count() == 1 {
            let press = Event::cancelable("keypress").with(Detail::Key {
                key: key.into(),
                code: code.into(),
                repeat,
                mods,
            });
            if !self.fire(Target::Node(n), press) {
                return;
            }
            if rich {
                self.rich_text(text, "insertText", true);
                return;
            }
            if field {
                self.insert_text(text, "insertText");
                return;
            }
        }
        if mods.ctrl && !mods.alt {
            let edit = match key.to_lowercase().as_str() {
                "a" => Some(Edit::SelectAll),
                "c" => Some(Edit::Copy),
                "x" => Some(Edit::Cut),
                "z" if mods.shift => Some(Edit::Redo),
                "z" => Some(Edit::Undo),
                "y" => Some(Edit::Redo),
                "v" => {
                    if field || self.w.state.borrow().is_date(n) {
                        self.w.state.borrow().host.send(ToShell::Paste);
                    }
                    return;
                }
                _ => None,
            };
            if let Some(e) = edit {
                self.edit(e);
                return;
            }
        }
        if key == "Tab" && !mods.ctrl && !mods.alt {
            self.focus_next(mods.shift);
            return;
        }
        if self.rich_key(key, mods) {
            return;
        }
        if is_text_field(&self.w.state.borrow().doc, n) && self.field_key(n, key, mods) {
            return;
        }
        if self.control_key(n, key) {
            return;
        }
        self.scroll_key(key, mods);
    }

    fn space_released(&mut self, n: NodeId) {
        let presses = {
            let s = self.w.state.borrow();
            match tag(&s.doc, n) {
                "button" | "summary" => true,
                "input" => matches!(
                    input_type(&s.doc, n).as_str(),
                    "checkbox" | "radio" | "button" | "submit" | "reset"
                ),
                _ => false,
            }
        };
        if presses {
            self.click(n, Mouse::default());
        }
    }

    /// Moves the caret, deletes, or sends the form. `true` if the key was for the field.
    fn field_key(&mut self, n: NodeId, key: &str, mods: Mods) -> bool {
        let (many, form) = {
            let s = self.w.state.borrow();
            (tag(&s.doc, n) == "textarea", s.doc.form_owner(n))
        };
        if matches!(key, "ArrowUp" | "ArrowDown") && !mods.shift && !mods.ctrl {
            let next = {
                let s = self.w.state.borrow();
                let up = if key == "ArrowUp" { 1.0 } else { -1.0 };
                let number = input_type(&s.doc, n) == "number" && is_editable(&s.doc, n);
                number.then(|| {
                    let v = s.limits(n)?.stepped(s.number_of(n), up)?;
                    Some(dates::text("number", v))
                })
            };
            if let Some(v) = next {
                if let Some(v) = v {
                    self.write(n, &v, true);
                    // It has already been told.
                    let mut s = self.w.state.borrow_mut();
                    let f = s.field(n);
                    f.before.clone_from(&f.value);
                }
                return true;
            }
        }
        match key {
            "Backspace" => self.delete(false, mods.ctrl),
            "Delete" => self.delete(true, mods.ctrl),
            "Enter" if many => self.insert_text("\n", "insertLineBreak"),
            "Enter" => {
                let mut changed = false;
                {
                    let mut s = self.w.state.borrow_mut();
                    let f = s.field(n);
                    if f.value != f.before {
                        f.before.clone_from(&f.value);
                        changed = true;
                    }
                }
                if changed {
                    self.fire(Target::Node(n), Event::bubbling("change"));
                }
                let Some(f) = form else { return true };
                let button = {
                    let s = self.w.state.borrow();
                    s.controls(f).into_iter().find(|b| {
                        matches!(tag(&s.doc, *b), "button" | "input")
                            && matches!(input_type(&s.doc, *b).as_str(), "submit" | "image")
                    })
                };
                match button {
                    Some(b) => self.click(b, Mouse::default()),
                    None => self.submit(f, None),
                }
            }
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Home" | "End" => {
                let mut s = self.w.state.borrow_mut();
                s.relayout();
                let f = s.field(n);
                let (a, at) = f.selection;
                let value = f.value.clone();
                let from = TextPosition {
                    node: n,
                    offset: at,
                };
                let line = |s: &State, m: Move| {
                    s.layout
                        .move_caret(from, m)
                        .filter(|p| p.node == n)
                        .map(|p| p.offset)
                };
                let to = match key {
                    // With something selected and without shift, to its edge.
                    "ArrowLeft" if a != at && !mods.shift => a.min(at),
                    "ArrowRight" if a != at && !mods.shift => a.max(at),
                    "ArrowLeft" => step(&value, at, false, mods.ctrl),
                    "ArrowRight" => step(&value, at, true, mods.ctrl),
                    "Home" if mods.ctrl || !many => 0,
                    "End" if mods.ctrl || !many => value.len(),
                    "Home" => line(&s, Move::LineStart).unwrap_or(0),
                    "End" => line(&s, Move::LineEnd).unwrap_or(value.len()),
                    "ArrowUp" if many => line(&s, Move::Up).unwrap_or(0),
                    "ArrowDown" if many => line(&s, Move::Down).unwrap_or(value.len()),
                    "ArrowUp" => 0,
                    _ => value.len(),
                };
                s.field(n).selection = (if mods.shift { a } else { to }, to);
                s.place_caret(n);
                s.follow_caret = true;
            }
            _ => return false,
        }
        true
    }

    fn control_key(&mut self, n: NodeId, key: &str) -> bool {
        let (t, kind) = {
            let s = self.w.state.borrow();
            (tag(&s.doc, n).to_string(), input_type(&s.doc, n))
        };
        match (t.as_str(), key) {
            ("a" | "area" | "button" | "summary", "Enter") => self.click(n, Mouse::default()),
            ("button" | "summary", " ") => {}
            ("input", "Enter")
                if matches!(kind.as_str(), "submit" | "button" | "reset" | "image") =>
            {
                self.click(n, Mouse::default());
            }
            ("input", " ")
                if matches!(
                    kind.as_str(),
                    "checkbox" | "radio" | "submit" | "button" | "reset"
                ) => {}
            ("input", "ArrowDown" | "ArrowRight" | "ArrowUp" | "ArrowLeft") if kind == "radio" => {
                let back = matches!(key, "ArrowUp" | "ArrowLeft");
                let next = {
                    let s = self.w.state.borrow();
                    let g: Vec<NodeId> = s
                        .radio_group(n)
                        .into_iter()
                        .filter(|r| !is_disabled(&s.doc, *r))
                        .collect();
                    let i = g.iter().position(|r| *r == n).unwrap_or(0);
                    g.get((i + if back { g.len() - 1 } else { 1 }) % g.len().max(1))
                        .copied()
                };
                if let Some(r) = next {
                    self.focus(Some(r), true);
                    self.click(r, Mouse::default());
                }
            }
            ("input", " " | "Enter") if kind == "color" => self.open_popup(n),
            ("input", " " | "Enter") if kind == "file" => self.click(n, Mouse::default()),
            ("input", "Enter") if dates::is_date(&kind) || kind == "range" => {
                self.field_key(n, key, Mods::default());
            }
            ("input", _) if kind == "range" => return self.range_key(n, key),
            ("select", " " | "Enter") => self.open_popup(n),
            ("select", "ArrowDown" | "ArrowUp") => {
                let next = {
                    let s = self.w.state.borrow();
                    let all: Vec<NodeId> = forms::options(&s.doc, n)
                        .into_iter()
                        .filter(|o| !is_disabled(&s.doc, *o))
                        .collect();
                    let i = s
                        .selected(n)
                        .first()
                        .and_then(|o| all.iter().position(|x| x == o))
                        .unwrap_or(0);
                    let i = if key == "ArrowDown" {
                        i + 1
                    } else {
                        i.wrapping_sub(1)
                    };
                    all.get(i).copied()
                };
                if let Some(o) = next {
                    self.choose(n, o);
                }
            }
            _ => return false,
        }
        true
    }

    /// What pressing does in a control that is not of text. `true`: that was all.
    fn press_control(&mut self, n: NodeId, at: Point) -> bool {
        let (range, date) = {
            let s = self.w.state.borrow();
            let range = tag(&s.doc, n) == "input" && input_type(&s.doc, n) == "range";
            (range, s.is_date(n))
        };
        if date {
            self.press_date(n, at);
        }
        if range {
            let (before, thumb) = {
                let mut s = self.w.state.borrow_mut();
                (s.value_of(n), s.thumb(n))
            };
            // By the thumb, it does not jump; by the track, its middle comes here.
            let grip = thumb
                .map(|(x, half)| (at.x - x, half))
                .filter(|(d, half)| d.abs() <= *half)
                .map_or(0.0, |t| t.0);
            self.w.web.pointer.borrow_mut().sliding = Some((n, grip, before));
            if grip == 0.0 {
                self.slide(n, at.x);
            }
        }
        range || date
    }

    /// The middle of the thumb of a slider goes to `x`.
    fn slide(&mut self, n: NodeId, x: f32) {
        let value = {
            let mut s = self.w.state.borrow_mut();
            let Some((from, to, rtl)) = s.track(n) else {
                return;
            };
            let Some(l) = s.limits(n) else { return };
            let (a, b) = (l.min.unwrap_or(0.0), l.max.unwrap_or(100.0));
            let t = f64::from(((x - from) / (to - from).max(1.0)).clamp(0.0, 1.0));
            dates::text("range", a + (b - a) * if rtl { 1.0 - t } else { t })
        };
        self.write(n, &value, false);
    }

    fn range_key(&mut self, n: NodeId, key: &str) -> bool {
        let value = {
            let s = self.w.state.borrow();
            let (Some(l), Some(v)) = (s.limits(n), s.number_of(n)) else {
                return false;
            };
            let (a, b) = (l.min.unwrap_or(0.0), l.max.unwrap_or(100.0));
            let rtl = (s.engine.styles().get(n))
                .is_some_and(|x| x.text.direction == lb_css::style::Direction::Rtl);
            let side = if rtl { -1.0 } else { 1.0 };
            let step = l.step.unwrap_or((b - a) / 100.0);
            let page = ((b - a) / 10.0).max(step);
            match key {
                "ArrowRight" => v + step * side,
                "ArrowLeft" => v - step * side,
                "ArrowUp" => v + step,
                "ArrowDown" => v - step,
                "PageUp" => v + page,
                "PageDown" => v - page,
                "Home" => a,
                "End" => b,
                _ => return false,
            }
        };
        self.write(n, &dates::text("range", value), true);
        true
    }

    pub fn choose(&mut self, select: NodeId, option: NodeId) {
        if self.w.state.borrow().selected(select) == [option] {
            return;
        }
        self.w
            .state
            .borrow_mut()
            .select_option(select, Some(option));
        self.fire(Target::Node(select), Event::bubbling("input"));
        self.fire(Target::Node(select), Event::bubbling("change"));
    }

    fn scroll_key(&mut self, key: &str, mods: Mods) {
        if mods.alt || mods.ctrl && !matches!(key, "Home" | "End") {
            return;
        }
        let mut s = self.w.state.borrow_mut();
        s.relayout();
        if s.page_is_locked() {
            return;
        }
        let page = s.viewport().height * 0.9;
        let from = s.heading(None);
        let (dx, dy) = match key {
            "ArrowDown" => (0.0, LINE),
            "ArrowUp" => (0.0, -LINE),
            "ArrowRight" => (LINE, 0.0),
            "ArrowLeft" => (-LINE, 0.0),
            "PageDown" => (0.0, page),
            "PageUp" => (0.0, -page),
            " " if mods.shift => (0.0, -page),
            " " => (0.0, page),
            "Home" => (0.0, -from.y),
            "End" => (0.0, f32::MAX / 4.0),
            _ => return,
        };
        s.glide_to(
            None,
            Point {
                x: from.x + dx,
                y: from.y + dy,
            },
        );
    }
}

impl State {
    /// From where to where the middle of the thumb of a slider goes, and if it goes the other way round.
    fn track(&mut self, n: NodeId) -> Option<(f32, f32, bool)> {
        self.relayout();
        let r = self.layout.bounding_rect(&self.scroll, n)?;
        let half = self.thumb_width(n) / 2.0;
        let m = self.layout.metrics(n)?;
        let style = self.engine.styles().get(n)?;
        let (left, right) = (
            m.border_widths[3] + style.layout.padding.left.resolve(0.0),
            m.border_widths[1] + style.layout.padding.right.resolve(0.0),
        );
        let rtl = style.text.direction == lb_css::style::Direction::Rtl;
        Some((r.x + left + half, r.right() - right - half, rtl))
    }

    fn thumb_width(&self, n: NodeId) -> f32 {
        let own = self.engine.styles().pseudo(n, lb_css::Pseudo::SliderThumb);
        match own.map(|s| &s.layout.width) {
            Some(lb_css::style::Size::Length(l)) => l.resolve(0.0),
            _ => 16.0,
        }
    }

    /// Where the thumb is, and half of what it takes.
    fn thumb(&mut self, n: NodeId) -> Option<(f32, f32)> {
        let (from, to, rtl) = self.track(n)?;
        let (l, v) = (self.limits(n)?, self.number_of(n)?);
        let (a, b) = (l.min.unwrap_or(0.0), l.max.unwrap_or(100.0));
        let t = if b > a {
            ((v - a) / (b - a)) as f32
        } else {
            0.0
        };
        let t = if rtl { 1.0 - t } else { t };
        Some((from + (to - from) * t, self.thumb_width(n) / 2.0))
    }

    /// `overflow: hidden` in the root: a dialog is open, for example. The one of `<body>` only counts if `<html>` has none.
    pub(crate) fn page_is_locked(&self) -> bool {
        let styles = self.engine.styles();
        let of = |n: Option<NodeId>| {
            let l = &styles.get(n?)?.layout;
            Some((l.overflow_x, l.overflow_y))
        };
        let none = (Overflow::Visible, Overflow::Visible);
        let own = of(self.document_element()).filter(|o| *o != none);
        own.or_else(|| of(self.body()))
            .is_some_and(|o| matches!(o.1, Overflow::Hidden | Overflow::Clip))
    }

    pub fn labelled(&self, label: NodeId) -> Option<NodeId> {
        match attribute(&self.doc, label, "for") {
            Some(id) => self.doc.by_id(id),
            None => self.doc.subtree(label).find(|n| {
                matches!(
                    tag(&self.doc, *n),
                    "input" | "select" | "textarea" | "button" | "meter" | "output" | "progress"
                ) && input_type(&self.doc, *n) != "hidden"
                    || self.style_state.associated.contains(n)
            }),
        }
    }

    fn is_over_selection(&self, at: Point) -> bool {
        self.shown_selection().is_some_and(|(a, b)| {
            a != b
                && self.layout.selection(&self.scroll, a, b).iter().any(|r| {
                    (r.x..r.x + r.width).contains(&at.x) && (r.y..r.y + r.height).contains(&at.y)
                })
        })
    }

    /// A place in the tree from one in the text, for `Range`.
    pub fn to_dom(&self, p: TextPosition) -> Position {
        let NodeData::Text(text) = &self.doc.node(p.node).data else {
            // What is selected in a field is not in the tree.
            if self.shown.fields.contains_key(&p.node)
                && let Some(up) = self.doc.parent(p.node)
            {
                let i = self.doc.children(up).position(|x| x == p.node);
                return Position {
                    node: up,
                    offset: i.unwrap_or(0),
                };
            }
            return Position {
                node: p.node,
                offset: p.offset,
            };
        };
        Position {
            node: p.node,
            offset: text.get(..p.offset).map_or(0, |t| t.encode_utf16().count()),
        }
    }
}
