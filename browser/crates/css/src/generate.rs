//! What `::before`, `::after` and `::marker` draw: texts, counters and quotes.
use crate::counters::CounterStyles;
use crate::engine::{Changes, Damage, Piece, Pseudo, Styles};
use crate::style::{
    Atom, ComputedStyle, Content, ContentItem, Display, Image, ListStyleType, Quotes,
};
use lb_dom::{Document, Element, NodeId};
use std::collections::HashMap;
use std::sync::Arc;

/// Counters by name: each level with the element whose children can see it.
#[derive(Default)]
struct Counters {
    all: HashMap<Atom, Vec<Level>>,
    quotes: usize,
}

struct Level {
    /// The depth of the parent of who made it.
    depth: usize,
    value: i32,
    reversed: bool,
}

const LIST_ITEM: &str = "list-item";
/// Of the text of one box: a counter inside of a thousand lists is not to be read.
const MAX_TEXT: usize = 100_000;

impl Counters {
    fn reset(&mut self, name: &Atom, value: i32, reversed: bool, depth: usize) {
        let levels = self.all.entry(name.clone()).or_default();
        // A sibling that did the same leaves its place to this one.
        while levels.last().is_some_and(|l| l.depth >= depth) {
            levels.pop();
        }
        levels.push(Level {
            depth,
            value,
            reversed,
        });
    }
    fn current(&mut self, name: &Atom, depth: usize) -> &mut Level {
        let levels = self.all.entry(name.clone()).or_default();
        if levels.is_empty() {
            levels.push(Level {
                depth,
                value: 0,
                reversed: false,
            });
        }
        let last = levels.len() - 1;
        &mut levels[last]
    }
    /// Forgets what was made below.
    fn leave(&mut self, depth: usize) {
        for levels in self.all.values_mut() {
            while levels.last().is_some_and(|l| l.depth > depth) {
                levels.pop();
            }
        }
    }

    fn apply(&mut self, s: &ComputedStyle, depth: usize, count: impl Fn() -> i32) {
        let c = &s.content;
        for r in &c.counter_reset {
            let value = match r.value {
                Some(v) => v,
                None if r.reversed && *r.name == *LIST_ITEM => count(),
                None => 0,
            };
            self.reset(&r.name, value, r.reversed, depth);
        }
        let implicit = s.layout.display.is_list_item()
            && !c.counter_increment.iter().any(|i| *i.0 == *LIST_ITEM);
        if implicit {
            let l = self.current(&LIST_ITEM.into(), depth);
            l.value = l.value.saturating_add(if l.reversed { -1 } else { 1 });
        }
        for (name, by) in &c.counter_increment {
            let l = self.current(name, depth);
            l.value = l.value.saturating_add(*by);
        }
        for (name, to) in &c.counter_set {
            self.current(name, depth).value = *to;
        }
    }

    fn content(
        &mut self,
        items: &[ContentItem],
        e: &Element,
        s: &ComputedStyle,
        styles: &CounterStyles,
    ) -> Vec<Piece> {
        let mut out: Vec<Piece> = vec![];
        let mut text = String::new();
        for i in items {
            match i {
                ContentItem::Text(t) => text.push_str(t),
                ContentItem::Image(i) => {
                    if !text.is_empty() {
                        out.push(Piece::Text(std::mem::take(&mut text).into()));
                    }
                    out.push(Piece::Image(i.clone()));
                }
                ContentItem::Attribute(name, fallback) => {
                    text.push_str(e.attribute(name).or(fallback.as_deref()).unwrap_or(""));
                }
                ContentItem::Counter(name, style) => {
                    let value = self
                        .all
                        .get(name)
                        .and_then(|l| l.last())
                        .map_or(0, |l| l.value);
                    text.push_str(&styles.text(value, style));
                }
                ContentItem::Counters(name, between, style) => {
                    let levels = self.all.get(name).map_or(&[][..], Vec::as_slice);
                    if levels.is_empty() {
                        text.push_str(&styles.text(0, style));
                    }
                    for (n, l) in levels.iter().enumerate() {
                        if text.len() > MAX_TEXT {
                            break;
                        }
                        if n > 0 {
                            text.push_str(between);
                        }
                        text.push_str(&styles.text(l.value, style));
                    }
                }
                ContentItem::OpenQuote => {
                    text.push_str(&quote(&s.text.quotes, self.quotes, true));
                    self.quotes += 1;
                }
                ContentItem::CloseQuote => {
                    if self.quotes > 0 {
                        self.quotes -= 1;
                        text.push_str(&quote(&s.text.quotes, self.quotes, false));
                    }
                }
                ContentItem::NoOpenQuote => self.quotes += 1,
                ContentItem::NoCloseQuote => self.quotes = self.quotes.saturating_sub(1),
            }
        }
        if !text.is_empty() || out.is_empty() {
            out.push(Piece::Text(text.into()));
        }
        out
    }
}

fn quote(q: &Quotes, level: usize, open: bool) -> Atom {
    match q {
        Quotes::None => "".into(),
        Quotes::Auto => match (level % 2, open) {
            (0, true) => "\u{201c}",
            (0, false) => "\u{201d}",
            (_, true) => "\u{2018}",
            (_, false) => "\u{2019}",
        }
        .into(),
        Quotes::Pairs(p) => match p.get(level.min(p.len().saturating_sub(1))) {
            Some((a, b)) => if open { a } else { b }.clone(),
            None => "".into(),
        },
    }
}

enum Step {
    Enter(NodeId, usize),
    /// Its `::after`, and out.
    Leave(NodeId, usize),
}

pub(crate) fn generate(
    document: &Document,
    styles: &mut Styles,
    names: &CounterStyles,
    changes: &mut Changes,
) {
    let mut new: HashMap<(NodeId, Pseudo), Vec<Piece>> = HashMap::new();
    let mut counters = Counters::default();
    let mut stack = vec![Step::Enter(document.root(), 0)];
    let mut dirty = 0;
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(id, depth) => {
                if let Some(e) = document.element(id) {
                    let Some(s) = styles.get(id).cloned() else {
                        continue;
                    };
                    if s.layout.display == Display::None {
                        continue;
                    }
                    if dirty > depth {
                        counters.leave(depth);
                    }
                    dirty = depth;
                    counters.apply(&s, depth, || count_items(document, styles, id));
                    if s.layout.display.is_list_item() {
                        let marker = styles
                            .pseudo(id, Pseudo::Marker)
                            .cloned()
                            .unwrap_or_else(|| s.clone());
                        let pieces = match &marker.content.content {
                            Content::Items(items, _) => counters.content(items, e, &marker, names),
                            Content::None => vec![],
                            Content::Normal => match (&s.text.list_image, &s.text.list_type) {
                                (Image::None, ListStyleType::None) => vec![],
                                (Image::None, style) => {
                                    let value = counters.current(&LIST_ITEM.into(), depth).value;
                                    vec![Piece::Text(names.marker(value, style).into())]
                                }
                                (i, _) => vec![Piece::Image(i.clone())],
                            },
                        };
                        if !pieces.is_empty() {
                            new.insert((id, Pseudo::Marker), pieces);
                        }
                    }
                    pseudo(
                        id,
                        e,
                        Pseudo::Before,
                        depth,
                        styles,
                        names,
                        &mut counters,
                        &mut new,
                    );
                    stack.push(Step::Leave(id, depth));
                }
                let children = crate::flat::flat_children(document, id);
                stack.extend(
                    children
                        .into_iter()
                        .rev()
                        .map(|c| Step::Enter(c, depth + 1)),
                );
            }
            Step::Leave(id, depth) => {
                if let Some(e) = document.element(id) {
                    if dirty > depth + 1 {
                        counters.leave(depth + 1);
                    }
                    pseudo(
                        id,
                        e,
                        Pseudo::After,
                        depth,
                        styles,
                        names,
                        &mut counters,
                        &mut new,
                    );
                    counters.leave(depth);
                    dirty = depth;
                }
            }
        }
    }
    let mut changed: Vec<NodeId> = vec![];
    for (k, v) in &new {
        if styles.generated.get(k) != Some(v) {
            changed.push(k.0);
        }
    }
    changed.extend(
        styles
            .generated
            .keys()
            .filter(|k| !new.contains_key(k))
            .map(|k| k.0),
    );
    styles.generated = new;
    if changed.is_empty() {
        return;
    }
    let mut known: HashMap<NodeId, usize> = changes
        .elements
        .iter()
        .enumerate()
        .map(|(n, c)| (c.0, n))
        .collect();
    for id in changed {
        // Those that are gone are no longer of interest.
        if styles.get(id).is_none() {
            continue;
        }
        match known.get(&id) {
            Some(n) => changes.elements[*n].1 = Damage::Boxes,
            None => {
                known.insert(id, changes.elements.len());
                changes.elements.push((id, Damage::Boxes));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pseudo(
    id: NodeId,
    e: &Element,
    which: Pseudo,
    depth: usize,
    styles: &Styles,
    names: &CounterStyles,
    counters: &mut Counters,
    out: &mut HashMap<(NodeId, Pseudo), Vec<Piece>>,
) {
    let Some(s): Option<Arc<ComputedStyle>> = styles.pseudo(id, which).cloned() else {
        return;
    };
    counters.apply(&s, depth + 1, || 0);
    if let Content::Items(items, _) = &s.content.content {
        let pieces = counters.content(items, e, &s, names);
        out.insert((id, which), pieces);
    }
}

/// Where a reversed list starts, so that it ends in 1.
fn count_items(document: &Document, styles: &Styles, list: NodeId) -> i32 {
    let is_list = |n: NodeId| {
        document
            .element(n)
            .is_some_and(|e| matches!(&*e.name, "ol" | "ul" | "menu"))
    };
    let item = |n: &NodeId| {
        styles
            .get(*n)
            .is_some_and(|s| s.layout.display.is_list_item())
    };
    // Those of a list inside are of that one.
    let own = |n: &NodeId| document.ancestors(*n).find(|a| is_list(*a)) == Some(list);
    document
        .subtree(list)
        .skip(1)
        .filter(item)
        .filter(own)
        .count() as i32
        + 1
}
