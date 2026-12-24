//! Which elements a selector chooses.
use crate::engine::State;
use crate::selectors::{
    Attribute, Combinator, Complex, List, Nth, Operator, PartOf, PseudoClass, Selector, Simple,
};
use lb_dom::{Document, Element, Namespace, NodeData, NodeId, QuirksMode};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// Places among the siblings: from the start and from the end, of all and of its type.
type Places = [u32; 4];

/// While it lives, the document cannot change: it remembers what is expensive to count.
pub(crate) struct Matcher<'a> {
    pub document: &'a Document,
    pub state: Option<&'a State>,
    /// `:scope`; the root element if there is none.
    pub scope: Cell<Option<NodeId>>,
    /// Of a shadow tree: what its sheets see of the element it hangs from is only `:host`.
    pub host: Option<NodeId>,
    /// Whether `:visited` tells the truth. Only for the colors that are painted.
    pub reveal_visited: bool,
    quirks: bool,
    places: RefCell<HashMap<NodeId, Places>>,
    places_of: RefCell<HashMap<(usize, NodeId), (u32, u32)>>,
    has: RefCell<HashMap<(usize, NodeId), bool>>,
    /// Steps left before giving up. Backtracking inside of backtracking can take longer than the universe.
    fuel: Cell<u32>,
}

const FUEL: u32 = 200_000;

/// Why it did not match, to know how far to go back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Yes,
    /// Trying with another sibling could work.
    No,
    /// Only with another ancestor.
    NoSibling,
    /// Nothing will work.
    Never,
}

impl<'a> Matcher<'a> {
    pub fn new(document: &'a Document, state: Option<&'a State>) -> Self {
        Self {
            document,
            state,
            scope: Cell::new(None),
            host: None,
            reveal_visited: false,
            quirks: document.quirks == QuirksMode::Quirks,
            places: Default::default(),
            places_of: Default::default(),
            has: Default::default(),
            fuel: Cell::new(FUEL),
        }
    }

    /// Without looking at its pseudo-element. `Err` if it was too expensive to know.
    pub fn matches(&self, c: &Complex, id: NodeId) -> Result<bool, ()> {
        self.fuel.set(FUEL);
        let r = self.complex(c, id);
        if self.fuel.get() == 0 { Err(()) } else { Ok(r) }
    }

    /// What goes after `::part()`.
    pub fn is_part(&self, part: &PartOf, id: NodeId) -> bool {
        self.fuel.set(FUEL);
        let Some(e) = self.document.element(id) else {
            return false;
        };
        let names = e.attribute("part").unwrap_or("");
        let has = |n: &str| names.split_ascii_whitespace().any(|x| x == n);
        part.names.iter().all(|n| has(n)) && part.simples.iter().all(|s| self.simple(s, id, e))
    }

    pub fn matches_any(&self, l: &List, id: NodeId) -> bool {
        l.0.iter().any(|c| {
            c.pseudo.is_none()
                && c.slotted.is_none()
                && c.part.is_none()
                && self.matches(c, id) == Ok(true)
        })
    }

    fn list(&self, l: &List, id: NodeId) -> bool {
        l.0.iter().any(|c| self.complex(c, id))
    }

    fn complex(&self, c: &Complex, id: NodeId) -> bool {
        self.from(c, 0, id) == Outcome::Yes
    }

    fn spend(&self) -> bool {
        let f = self.fuel.get();
        self.fuel.set(f.saturating_sub(1));
        f > 0
    }

    pub fn parent_element(&self, id: NodeId) -> Option<NodeId> {
        let p = self.document.parent(id)?;
        if self.document.element(p).is_some() {
            return Some(p);
        }
        self.host
            .filter(|h| self.document.shadow(*h).is_some_and(|s| s.root == p))
    }
    fn previous_element(&self, id: NodeId) -> Option<NodeId> {
        let mut at = self.document.previous_sibling(id)?;
        while self.document.element(at).is_none() {
            at = self.document.previous_sibling(at)?;
        }
        Some(at)
    }
    fn next_element(&self, id: NodeId) -> Option<NodeId> {
        let mut at = self.document.next_sibling(id)?;
        while self.document.element(at).is_none() {
            at = self.document.next_sibling(at)?;
        }
        Some(at)
    }

    /// From the part `n` to the left. Recursive in the parts, that have a limit when read.
    fn from(&self, c: &Complex, n: usize, id: NodeId) -> Outcome {
        if !self.spend() {
            return Outcome::Never;
        }
        let Some(part) = c.parts.get(n) else {
            return Outcome::Yes;
        };
        let Some(e) = self.document.element(id) else {
            return Outcome::No;
        };
        let fits = if self.host == Some(id) {
            !part.simples.is_empty() && part.simples.iter().all(|s| self.host_simple(s, id))
        } else {
            part.simples.iter().all(|s| self.simple(s, id, e))
        };
        if !fits {
            return Outcome::No;
        }
        let Some(combinator) = part.combinator else {
            return Outcome::Yes;
        };
        match combinator {
            Combinator::Child => match self.parent_element(id) {
                Some(p) => match self.from(c, n + 1, p) {
                    Outcome::No => Outcome::NoSibling,
                    o => o,
                },
                None => Outcome::Never,
            },
            Combinator::Descendant => {
                let mut at = self.parent_element(id);
                while let Some(p) = at {
                    match self.from(c, n + 1, p) {
                        o @ (Outcome::Yes | Outcome::Never) => return o,
                        _ => at = self.parent_element(p),
                    }
                }
                Outcome::Never
            }
            Combinator::Next => match self.previous_element(id) {
                Some(p) => self.from(c, n + 1, p),
                None => Outcome::NoSibling,
            },
            Combinator::Later => {
                let mut at = self.previous_element(id);
                while let Some(p) = at {
                    match self.from(c, n + 1, p) {
                        Outcome::No => at = self.previous_element(p),
                        o => return o,
                    }
                }
                Outcome::NoSibling
            }
        }
    }

    /// The host has nothing that its shadow tree can see, except through `:host`.
    fn host_simple(&self, s: &Simple, id: NodeId) -> bool {
        match s {
            Simple::Host(None) => true,
            Simple::Host(Some(l)) => {
                let outside = Matcher {
                    host: None,
                    scope: Cell::new(None),
                    fuel: Cell::new(self.fuel.get()),
                    places: Default::default(),
                    places_of: Default::default(),
                    has: Default::default(),
                    ..*self
                };
                let r = outside.list(l, id);
                self.fuel.set(outside.fuel.get());
                r
            }
            Simple::Is(l) | Simple::Where(l) | Simple::Parent(l) => self.list(l, id),
            Simple::Not(l) => !self.list(l, id),
            _ => false,
        }
    }

    /// Steps taken since the last call to `matches`.
    pub fn spent(&self) -> u32 {
        FUEL - self.fuel.get()
    }

    fn simple(&self, s: &Simple, id: NodeId, e: &Element) -> bool {
        let same = |a: &str, b: &str| {
            if self.quirks {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        };
        match s {
            Simple::Tag { name, lower, .. } => {
                if e.namespace == Namespace::Html {
                    *e.name == **lower
                } else {
                    *e.name == **name
                }
            }
            Simple::Namespace(n) => n.is_none_or(|n| n == e.namespace),
            Simple::Id(name, _) => e.attribute("id").is_some_and(|v| same(v, name)),
            Simple::Class(name, _) => e.classes().any(|c| same(c, name)),
            Simple::Attribute(a) => attribute(a, e),
            Simple::Is(l) | Simple::Where(l) | Simple::Parent(l) => self.list(l, id),
            Simple::Not(l) => !self.list(l, id) && self.fuel.get() > 0,
            Simple::Has(l) => self.has(l, id),
            Simple::Nth(n) => self.nth(n, id),
            Simple::State(s) => self.state(*s, id, e),
            Simple::Lang(ranges) => self
                .language(id)
                .is_some_and(|l| ranges.iter().any(|r| speaks(r, l))),
            Simple::Dir(rtl) => self.is_rtl(id) == *rtl,
            // Whoever knows about shadow trees sees to it before.
            Simple::Heading(levels) => {
                let own = match &*e.name {
                    "h1" => 1,
                    "h2" => 2,
                    "h3" => 3,
                    "h4" => 4,
                    "h5" => 5,
                    "h6" => 6,
                    _ => return false,
                };
                e.namespace == Namespace::Html && (levels.is_empty() || levels.contains(&own))
            }
            Simple::Custom(name, _) => self.state.is_some_and(|s| {
                s.custom
                    .get(&id)
                    .is_some_and(|l| l.iter().any(|n| n == name))
            }),
            Simple::Host(_) | Simple::Never(..) => false,
        }
    }

    fn has(&self, l: &List, anchor: NodeId) -> bool {
        l.0.iter().any(|c| {
            let key = (std::ptr::from_ref(c) as usize, anchor);
            if let Some(&known) = self.has.borrow().get(&key) {
                return known;
            }
            let found = self.has_one(c, anchor);
            if self.fuel.get() > 0 {
                self.has.borrow_mut().insert(key, found);
            }
            found
        })
    }

    fn has_one(&self, c: &Complex, anchor: NodeId) -> bool {
        // The last part is the anchor itself, and the one before says where to look.
        let first = c
            .parts
            .len()
            .checked_sub(2)
            .and_then(|n| c.parts[n].combinator);
        let inner = Matcher {
            scope: Cell::new(Some(anchor)),
            fuel: Cell::new(self.fuel.get()),
            places: Default::default(),
            places_of: Default::default(),
            has: Default::default(),
            ..*self
        };
        // Counting the siblings again for each anchor would be too much.
        std::mem::swap(
            &mut *inner.places.borrow_mut(),
            &mut *self.places.borrow_mut(),
        );
        let test = |id: NodeId| inner.spend() && inner.complex(c, id);
        let d = self.document;
        let below = |id: NodeId| d.subtree(id).skip(1).filter(|n| d.element(*n).is_some());
        let one_step = c.parts.len() == 2;
        let siblings = std::iter::successors(self.next_element(anchor), |n| self.next_element(*n));
        let found = match first {
            Some(Combinator::Child) if one_step => d
                .children(anchor)
                .any(|n| inner.fuel.get() > 0 && d.element(n).is_some() && test(n)),
            Some(Combinator::Child | Combinator::Descendant) => {
                below(anchor).take_while(|_| inner.fuel.get() > 0).any(test)
            }
            Some(Combinator::Next) if one_step => self.next_element(anchor).is_some_and(test),
            Some(Combinator::Next | Combinator::Later) => {
                siblings.take_while(|_| inner.fuel.get() > 0).any(|s| {
                    test(s)
                        || (!one_step && below(s).take_while(|_| inner.fuel.get() > 0).any(test))
                })
            }
            None => false,
        };
        self.fuel.set(inner.fuel.get());
        std::mem::swap(
            &mut *inner.places.borrow_mut(),
            &mut *self.places.borrow_mut(),
        );
        found
    }

    fn nth(&self, n: &Nth, id: NodeId) -> bool {
        let place = match &n.of {
            Some(l) => {
                if !self.list(l, id) {
                    return false;
                }
                let (start, end) = self.places_of(l, id);
                if n.from_end { end } else { start }
            }
            None => self.places(id)[usize::from(n.from_end) + 2 * usize::from(n.of_type)],
        };
        let (place, offset, step) = (i64::from(place), i64::from(n.offset), i64::from(n.step));
        let d = place - offset;
        if step == 0 {
            d == 0
        } else {
            d % step == 0 && d / step >= 0
        }
    }

    /// All the siblings are counted at once: one by one it would be the square.
    fn places(&self, id: NodeId) -> Places {
        if let Some(p) = self.places.borrow().get(&id) {
            return *p;
        }
        let d = self.document;
        let Some(parent) = d.parent(id) else {
            return [1; 4];
        };
        let siblings: Vec<(NodeId, &Element)> = d
            .children(parent)
            .filter_map(|n| d.element(n).map(|e| (n, e)))
            .collect();
        let mut types: HashMap<(&str, Namespace), u32> = HashMap::new();
        let mut known = self.places.borrow_mut();
        let count = siblings.len() as u32;
        for (n, (id, e)) in siblings.iter().enumerate() {
            let t = types.entry((&e.name, e.namespace)).or_insert(0);
            *t += 1;
            known.insert(*id, [n as u32 + 1, count - n as u32, *t, 0]);
        }
        for (id, e) in &siblings {
            if let (Some(p), Some(total)) = (known.get_mut(id), types.get(&(&*e.name, e.namespace)))
            {
                p[3] = total - p[2] + 1;
            }
        }
        known.get(&id).copied().unwrap_or([1; 4])
    }

    fn places_of(&self, l: &List, id: NodeId) -> (u32, u32) {
        let key = std::ptr::from_ref(l) as usize;
        if let Some(p) = self.places_of.borrow().get(&(key, id)) {
            return *p;
        }
        let d = self.document;
        let Some(parent) = d.parent(id) else {
            return (1, 1);
        };
        let chosen: Vec<NodeId> = d
            .children(parent)
            .filter(|n| d.element(*n).is_some() && self.list(l, *n))
            .collect();
        let mut known = self.places_of.borrow_mut();
        let count = chosen.len() as u32;
        for (n, id) in chosen.into_iter().enumerate() {
            known.insert((key, id), (n as u32 + 1, count - n as u32));
        }
        known.get(&(key, id)).copied().unwrap_or((1, 1))
    }

    pub fn language(&self, id: NodeId) -> Option<&'a str> {
        std::iter::once(id)
            .chain(self.document.ancestors(id))
            .filter_map(|n| self.document.element(n))
            .find_map(|e| e.attribute("lang").or_else(|| e.attribute("xml:lang")))
    }

    fn is_rtl(&self, id: NodeId) -> bool {
        let d = self.document;
        for n in std::iter::once(id).chain(d.ancestors(id)) {
            let Some(e) = d.element(n) else { continue };
            let dir = e.attribute("dir").unwrap_or("");
            if dir.eq_ignore_ascii_case("rtl") {
                return true;
            }
            if dir.eq_ignore_ascii_case("ltr") {
                return false;
            }
            if direction_is_of_text(e) {
                return text_is_rtl(d, n);
            }
        }
        false
    }

    fn state(&self, s: PseudoClass, id: NodeId, e: &Element) -> bool {
        use PseudoClass::*;
        let d = self.document;
        let html = e.namespace == Namespace::Html;
        let tag = if html { e.name.as_str() } else { "" };
        let has = |a: &str| e.attribute(a).is_some();
        let kind = || e.attribute("type").unwrap_or("").to_ascii_lowercase();
        let state = self.state;
        let within =
            |at: Option<NodeId>| at.is_some_and(|at| at == id || d.ancestors(at).any(|a| a == id));
        let is_link = || match e.namespace {
            Namespace::Html => matches!(tag, "a" | "area") && has("href"),
            Namespace::Svg => e.name == "a" && (has("href") || has("xlink:href")),
            Namespace::MathMl => false,
        };
        let own = || state.is_some_and(|s| s.associated.contains(&id));
        let is_control = || {
            matches!(
                tag,
                "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset"
            ) || own()
        };
        let is_field = || matches!(tag, "input" | "select" | "textarea");
        match s {
            Root => d.parent(id) == Some(d.root()),
            Scope => match self.scope.get() {
                Some(s) => s == id,
                None => d.parent(id) == Some(d.root()),
            },
            Empty => !d.children(id).any(|c| match &d.node(c).data {
                NodeData::Element(_) => true,
                NodeData::Text(t) => !t.is_empty(),
                _ => false,
            }),
            AnyLink => is_link(),
            Visited => {
                self.reveal_visited && is_link() && state.is_some_and(|s| s.visited.contains(&id))
            }
            Link => {
                is_link()
                    && !(self.reveal_visited && state.is_some_and(|s| s.visited.contains(&id)))
            }
            LocalLink => false,
            Hover => state.is_some_and(|s| within(s.hover)),
            Active => state.is_some_and(|s| within(s.active)),
            Focus => state.is_some_and(|s| s.focus == Some(id)),
            FocusVisible => state.is_some_and(|s| s.focus_visible && s.focus == Some(id)),
            FocusWithin => state.is_some_and(|s| within(s.focus)),
            Target => state.is_some_and(|s| s.target == Some(id)),
            TargetWithin => state.is_some_and(|s| within(s.target)),
            Disabled => is_control() && self.is_disabled(id, e),
            Enabled => is_control() && !self.is_disabled(id, e),
            Checked => match tag {
                "input" => {
                    matches!(&*kind(), "checkbox" | "radio")
                        && state
                            .and_then(|s| s.checked.get(&id).copied())
                            .unwrap_or_else(|| has("checked"))
                }
                "option" => state
                    .and_then(|s| s.checked.get(&id).copied())
                    .unwrap_or_else(|| has("selected")),
                _ => false,
            },
            Indeterminate => {
                state.is_some_and(|s| s.indeterminate.contains(&id))
                    || (tag == "progress" && !has("value"))
            }
            Default => match tag {
                "input" => match &*kind() {
                    "checkbox" | "radio" => has("checked"),
                    "submit" | "image" => self.is_default_button(id),
                    _ => false,
                },
                "button" => matches!(&*kind(), "submit" | "") && self.is_default_button(id),
                "option" => has("selected"),
                _ => false,
            },
            Required => is_field() && has("required"),
            Optional => is_field() && !has("required"),
            ReadWrite => self.is_editable(id, e, tag),
            ReadOnly => !self.is_editable(id, e, tag),
            PlaceholderShown => {
                matches!(tag, "input" | "textarea")
                    && has("placeholder")
                    && state
                        .and_then(|s| s.empty_field.get(&id).copied())
                        .unwrap_or_else(|| {
                            if tag == "input" {
                                e.attribute("value").unwrap_or("").is_empty()
                            } else {
                                d.text(id).is_empty()
                            }
                        })
            }
            Valid => {
                (is_field() || matches!(tag, "button" | "form" | "fieldset") || own())
                    && !state.is_some_and(|s| s.invalid.contains(&id))
            }
            Invalid => state.is_some_and(|s| s.invalid.contains(&id)),
            UserInvalid => {
                state.is_some_and(|s| s.invalid.contains(&id) && s.user_touched.contains(&id))
            }
            UserValid => {
                state.is_some_and(|s| !s.invalid.contains(&id) && s.user_touched.contains(&id))
            }
            InRange | OutOfRange => {
                let limited = tag == "input"
                    && matches!(
                        &*kind(),
                        "number" | "range" | "date" | "month" | "week" | "time" | "datetime-local"
                    )
                    && (has("min") || has("max"));
                limited && in_range(e) == (s == InRange)
            }
            Open => match tag {
                "details" | "dialog" => has("open"),
                _ => false,
            },
            Closed => matches!(tag, "details" | "dialog") && !has("open"),
            Modal => state.is_some_and(|s| s.modal.contains(&id)),
            PopoverOpen => state.is_some_and(|s| s.popover_open.contains(&id)),
            Fullscreen => state.is_some_and(|s| s.fullscreen.contains(&id)),
            Defined => !state.is_some_and(|s| s.undefined.contains(&id)),
            Autofill | PictureInPicture | Playing | Paused | Muted => false,
        }
    }

    fn is_disabled(&self, id: NodeId, e: &Element) -> bool {
        if e.attribute("disabled").is_some() {
            return true;
        }
        let d = self.document;
        if matches!(e.name.as_str(), "option" | "optgroup") {
            return e.name == "option"
                && self
                    .parent_element(id)
                    .and_then(|p| d.element(p))
                    .is_some_and(|p| p.name == "optgroup" && p.attribute("disabled").is_some());
        }
        // Inside a disabled group, unless it is in its first legend.
        let mut below = id;
        for a in d.ancestors(id) {
            if let Some(f) = d.element(a)
                && f.name == "fieldset"
                && f.attribute("disabled").is_some()
            {
                let legend = d
                    .children(a)
                    .find(|c| d.element(*c).is_some_and(|e| e.name == "legend"));
                if legend != Some(below) {
                    return true;
                }
            }
            below = a;
        }
        false
    }

    fn is_default_button(&self, id: NodeId) -> bool {
        let d = self.document;
        let form = d
            .ancestors(id)
            .find(|a| d.element(*a).is_some_and(|e| e.name == "form"));
        let submits = |n: &NodeId| {
            d.element(*n).is_some_and(|e| {
                let t = e.attribute("type").unwrap_or("").to_ascii_lowercase();
                (e.name == "button" && matches!(&*t, "" | "submit"))
                    || (e.name == "input" && matches!(&*t, "submit" | "image"))
            })
        };
        form.is_some_and(|f| d.subtree(f).find(submits) == Some(id))
    }

    fn is_editable(&self, id: NodeId, e: &Element, tag: &str) -> bool {
        let locked = || e.attribute("readonly").is_some() || self.is_disabled(id, e);
        match tag {
            "textarea" => return !locked(),
            "input" => {
                let t = e.attribute("type").unwrap_or("text").to_ascii_lowercase();
                let never = matches!(
                    &*t,
                    "hidden"
                        | "range"
                        | "color"
                        | "checkbox"
                        | "radio"
                        | "file"
                        | "submit"
                        | "image"
                        | "reset"
                        | "button"
                );
                return !never && !locked();
            }
            _ => {}
        }
        let d = self.document;
        std::iter::once(id)
            .chain(d.ancestors(id))
            .filter_map(|n| d.element(n)?.attribute("contenteditable"))
            .next()
            .is_some_and(|v| !v.eq_ignore_ascii_case("false"))
    }
}

fn in_range(e: &Element) -> bool {
    let number = |a: &str| e.attribute(a).and_then(|v| v.trim().parse::<f64>().ok());
    // Dates, written as HTML wants them, are in order as texts.
    let text = |a: &str| e.attribute(a).filter(|v| !v.is_empty());
    let Some(v) = text("value") else { return true };
    match number("value") {
        Some(v) => number("min").is_none_or(|m| v >= m) && number("max").is_none_or(|m| v <= m),
        None => text("min").is_none_or(|m| v >= m) && text("max").is_none_or(|m| v <= m),
    }
}

pub(crate) fn direction_is_of_text(e: &Element) -> bool {
    match e.attribute("dir") {
        None | Some("") => e.name == "bdi",
        Some(d) => d.eq_ignore_ascii_case("auto"),
    }
}

/// By its first letter with a direction of its own.
pub(crate) fn text_is_rtl(d: &Document, id: NodeId) -> bool {
    let found = d.subtree(id).find_map(|n| match &d.node(n).data {
        NodeData::Text(t) => t.chars().find_map(|c| match c {
            '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}' => Some(true),
            c if c.is_alphabetic() => Some(false),
            _ => None,
        }),
        _ => None,
    });
    found.unwrap_or(false)
}

/// If the language `l` is of those that `range` names: `es` includes `es-PE`, and `*-CH`, `de-CH`.
fn speaks(range: &str, l: &str) -> bool {
    if range.is_empty() || l.is_empty() {
        return range.is_empty() && l.is_empty();
    }
    let mut parts = l.split('-');
    let mut wanted = range.split('-');
    let first = wanted.next().unwrap_or("");
    if first != "*" && !parts.next().is_some_and(|p| p.eq_ignore_ascii_case(first)) {
        return false;
    }
    if first == "*" {
        parts.next();
    }
    for w in wanted {
        loop {
            match parts.next() {
                Some(p) if p.eq_ignore_ascii_case(w) => break,
                // What is after a letter alone is something else.
                Some(p) if p.len() == 1 => return false,
                Some(_) => {}
                None => return false,
            }
        }
    }
    true
}

/// Those whose value HTML does not distinguish by case.
const LOOSE: &[&str] = &[
    "accept",
    "accept-charset",
    "align",
    "alink",
    "axis",
    "bgcolor",
    "charset",
    "checked",
    "clear",
    "codetype",
    "color",
    "compact",
    "declare",
    "defer",
    "dir",
    "direction",
    "disabled",
    "enctype",
    "face",
    "frame",
    "hreflang",
    "http-equiv",
    "lang",
    "language",
    "link",
    "media",
    "method",
    "multiple",
    "nohref",
    "noresize",
    "noshade",
    "nowrap",
    "readonly",
    "rel",
    "rev",
    "rules",
    "scope",
    "scrolling",
    "selected",
    "shape",
    "target",
    "text",
    "type",
    "valign",
    "valuetype",
    "vlink",
];

fn attribute(a: &Attribute, e: &Element) -> bool {
    let html = e.namespace == Namespace::Html;
    let name: &str = if html { &a.name } else { &a.exact };
    let found = e.attributes.iter().filter(|x| {
        x.name == name
            || (a.any_namespace
                && x.name
                    .split_once(':')
                    .is_some_and(|(_, local)| local == name))
    });
    let loose = a
        .ignore_case
        .unwrap_or_else(|| html && LOOSE.contains(&name));
    let same = |x: &str, y: &str| {
        if loose {
            x.eq_ignore_ascii_case(y)
        } else {
            x == y
        }
    };
    let at = |v: &str, from: Option<usize>, to: Option<usize>| {
        // In bytes: a cut in the middle of a letter is that it does not match.
        from.zip(to)
            .and_then(|(f, t)| v.get(f..t))
            .is_some_and(|p| same(p, &a.value))
    };
    let (w, n) = (&*a.value, a.value.len());
    found.into_iter().any(|x| {
        let v = x.value.as_str();
        match a.operator {
            Operator::Exists => true,
            Operator::Equals => same(v, w),
            Operator::Includes => {
                !w.is_empty()
                    && v.split([' ', '\t', '\n', '\r', '\x0c'])
                        .any(|p| !p.is_empty() && same(p, w))
            }
            Operator::Dash => {
                same(v, w) || (v.as_bytes().get(n) == Some(&b'-') && at(v, Some(0), Some(n)))
            }
            Operator::Prefix => n > 0 && at(v, Some(0), Some(n)),
            Operator::Suffix => n > 0 && at(v, v.len().checked_sub(n), Some(v.len())),
            Operator::Contains if n == 0 => false,
            Operator::Contains if loose => v.to_ascii_lowercase().contains(&w.to_ascii_lowercase()),
            Operator::Contains => v.contains(w),
        }
    })
}

impl Selector {
    /// `element.matches()`. `:scope` is the element itself.
    pub fn matches(&self, document: &Document, state: &State, element: NodeId) -> bool {
        let m = Matcher::new(document, Some(state));
        m.scope.set(Some(element));
        m.matches_any(&self.list, element)
    }

    /// `element.closest()`.
    pub fn closest(&self, document: &Document, state: &State, element: NodeId) -> Option<NodeId> {
        let m = Matcher::new(document, Some(state));
        m.scope.set(Some(element));
        std::iter::once(element)
            .chain(document.ancestors(element))
            .find(|n| m.matches_any(&self.list, *n))
    }

    /// `querySelector()` on `root`: a document, a fragment or an element, that is not included.
    pub fn query(&self, document: &Document, state: &State, root: NodeId) -> Option<NodeId> {
        self.search(document, state, root, &mut |_| false)
    }

    /// `querySelectorAll()`, in document order.
    pub fn query_all(&self, document: &Document, state: &State, root: NodeId) -> Vec<NodeId> {
        let mut out = vec![];
        self.search(document, state, root, &mut |n| {
            out.push(n);
            true
        });
        out
    }

    /// `more` says whether to go on after each one.
    fn search(
        &self,
        document: &Document,
        state: &State,
        root: NodeId,
        more: &mut dyn FnMut(NodeId) -> bool,
    ) -> Option<NodeId> {
        let m = Matcher::new(document, Some(state));
        m.scope.set(document.element(root).map(|_| root));
        document.subtree(root).skip(1).find(|&id| {
            document.element(id).is_some() && m.matches_any(&self.list, id) && !more(id)
        })
    }

    /// The largest of the list, as (ids, classes, tags).
    pub fn specificity(&self) -> (u32, u32, u32) {
        let s = self.list.0.iter().map(|c| c.specificity).max().unwrap_or(0);
        (s >> 20, s >> 10 & 0x3ff, s & 0x3ff)
    }
}
