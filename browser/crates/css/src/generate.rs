//! What `::before`, `::after` and `::marker` draw: texts, counters and quotes.
use crate::counters::CounterStyles;
use crate::engine::{Changes, Damage, Piece, Pseudo, Styles};
use crate::rules::QuickMap;
use crate::selectors::hash;
use crate::style::{
    Atom, ComputedStyle, Content, ContentItem, Display, Image, ListStyleType, Quotes,
};
use lb_dom::{Document, Element, NodeId};
use std::collections::HashMap;

/// Counters by name: each level with the element whose children can see it.
#[derive(Default)]
struct Counters {
    all: HashMap<Atom, Vec<Level>>,
    quotes: usize,
    /// Where each `reversed()` without a number starts: it is only known after going through all that it counts.
    starts: HashMap<Source, i32>,
    /// Some were not known, and another walk is needed.
    unknown: bool,
    /// The names of the attributes that have been read.
    asked: Vec<u32>,
}

/// Who made a counter, and which one.
type Source = (NodeId, Option<Pseudo>, Atom);

struct Level {
    /// The depth of the parent of who made it.
    depth: usize,
    value: i32,
    reversed: bool,
    /// For a `reversed()` without a number.
    sum: Option<Sum>,
}

/// What is counted backwards, until something says a number.
struct Sum {
    source: Source,
    all: i32,
    last: i32,
    closed: bool,
}

impl Level {
    /// `then_set`: the element gives it a number too, and only that one is counted.
    fn add(&mut self, by: i32, then_set: bool) {
        self.value = self.value.saturating_add(by);
        if let Some(s) = self.sum.as_mut().filter(|s| !s.closed && by != 0) {
            s.last = by.saturating_neg();
            if !then_set {
                s.all = s.all.saturating_add(s.last);
            }
        }
    }
    fn set(&mut self, to: i32) {
        self.value = to;
        if let Some(s) = self.sum.as_mut().filter(|s| !s.closed) {
            s.all = s.all.saturating_add(to);
            s.closed = true;
        }
    }
}

const LIST_ITEM: &str = "list-item";
/// Of the text of one box: a counter inside of a thousand lists is not to be read.
const MAX_TEXT: usize = 100_000;
/// How far up the language is looked for.
const DEEPEST: usize = 2000;

impl Counters {
    fn reset(&mut self, name: &Atom, new: Level) {
        let levels = self.all.entry(name.clone()).or_default();
        // A sibling that did the same leaves its place to this one.
        drop_from(levels, new.depth, &mut self.starts);
        levels.push(new);
    }
    fn ask(&mut self, name: &str) {
        let h = hash(name);
        if !self.asked.contains(&h) {
            self.asked.push(h);
        }
    }
    fn current(&mut self, name: &str, depth: usize) -> &mut Level {
        if !self.all.contains_key(name) {
            self.all.insert(name.into(), vec![]);
        }
        let levels = self.all.get_mut(name).expect("just put");
        if levels.is_empty() {
            levels.push(Level {
                depth,
                value: 0,
                reversed: false,
                sum: None,
            });
        }
        let last = levels.len() - 1;
        &mut levels[last]
    }
    /// Forgets what was made below.
    fn leave(&mut self, depth: usize) {
        for levels in self.all.values_mut() {
            drop_from(levels, depth + 1, &mut self.starts);
        }
    }

    fn apply(&mut self, s: &ComputedStyle, depth: usize, id: NodeId, which: Option<Pseudo>) {
        let c = &s.content;
        for r in &c.counter_reset {
            let mut new = Level {
                depth,
                value: r.value.unwrap_or(0),
                reversed: r.reversed,
                sum: None,
            };
            if r.reversed && r.value.is_none() {
                let source = (id, which, r.name.clone());
                match self.starts.get(&source) {
                    Some(v) => new.value = *v,
                    None => {
                        self.unknown = true;
                        new.sum = Some(Sum {
                            source,
                            all: 0,
                            last: 0,
                            closed: false,
                        });
                    }
                }
            }
            self.reset(&r.name, new);
        }
        let implicit = s.layout.display.is_list_item()
            && !c.counter_increment.iter().any(|i| *i.0 == *LIST_ITEM);
        let sets = |name: &str| c.counter_set.iter().any(|s| *s.0 == *name);
        if implicit {
            let l = self.current(LIST_ITEM, depth);
            l.add(if l.reversed { -1 } else { 1 }, sets(LIST_ITEM));
        }
        for (name, by) in &c.counter_increment {
            self.current(name, depth).add(*by, sets(name));
        }
        for (name, to) in &c.counter_set {
            self.current(name, depth).set(*to);
        }
    }

    fn content(
        &mut self,
        items: &[ContentItem],
        e: &Element,
        s: &ComputedStyle,
        styles: &CounterStyles,
        language: &dyn Fn() -> String,
    ) -> Vec<Piece> {
        let mut out: Vec<Piece> = vec![];
        let mut text = String::new();
        if s.text.quotes == Quotes::Auto
            && items
                .iter()
                .any(|i| matches!(i, ContentItem::OpenQuote | ContentItem::CloseQuote))
        {
            self.ask("lang");
            self.ask("xml:lang");
        }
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
                    self.ask(name);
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
                    text.push_str(&quote(&s.text.quotes, self.quotes, true, language));
                    self.quotes += 1;
                }
                ContentItem::CloseQuote => {
                    if self.quotes > 0 {
                        self.quotes -= 1;
                        text.push_str(&quote(&s.text.quotes, self.quotes, false, language));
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

/// Takes away the levels from this depth, and keeps what the `reversed()` ones add up to.
fn drop_from(levels: &mut Vec<Level>, depth: usize, starts: &mut HashMap<Source, i32>) {
    while levels.last().is_some_and(|l| l.depth >= depth) {
        if let Some(s) = levels.pop().and_then(|l| l.sum) {
            starts.insert(s.source, s.all.saturating_add(s.last));
        }
    }
}

/// Those of the first level and those of the ones inside, as CLDR says.
fn quotes_of(language: &str) -> [&'static str; 4] {
    let tag = language.to_ascii_lowercase().replace('_', "-");
    let (main, rest) = tag.split_once('-').unwrap_or((&tag, ""));
    match (main, rest) {
        ("fr", "ch") | ("de", "ch" | "li") => ["«", "»", "‹", "›"],
        ("fr", _) => ["«", "»", "«", "»"],
        ("es" | "it" | "ca" | "eu" | "ast" | "el", _) | ("pt", "pt") => ["«", "»", "“", "”"],
        ("ru" | "uk" | "be", _) => ["«", "»", "„", "“"],
        ("no" | "nb" | "nn", _) => ["«", "»", "‘", "’"],
        ("de" | "cs" | "sk" | "sl" | "is", _) => ["„", "“", "‚", "‘"],
        ("lt" | "bg", _) => ["„", "“", "„", "“"],
        ("et", _) => ["„", "“", "«", "»"],
        ("pl" | "ro", _) => ["„", "”", "«", "»"],
        ("hu", _) => ["„", "”", "»", "«"],
        ("hr", _) => ["„", "“", "‚", "‘"],
        ("sr", _) => ["„", "”", "’", "’"],
        ("fi" | "sv", _) => ["”", "”", "’", "’"],
        ("nl", _) => ["‘", "’", "‘", "’"],
        ("ja", _) | ("zh", "tw" | "hk" | "mo" | "hant") => ["「", "」", "『", "』"],
        _ => ["“", "”", "‘", "’"],
    }
}

fn quote(q: &Quotes, level: usize, open: bool, language: &dyn Fn() -> String) -> Atom {
    match q {
        Quotes::None => "".into(),
        Quotes::Auto => {
            let all = quotes_of(&language());
            all[level % 2 * 2 + usize::from(!open)].into()
        }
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

/// The attributes that the texts are made of, by their hashes.
pub(crate) fn generate(
    document: &Document,
    styles: &mut Styles,
    names: &CounterStyles,
    changes: &mut Changes,
) -> Vec<u32> {
    let mut counters = Counters::default();
    let mut new = walk(document, styles, names, &mut counters);
    if counters.unknown {
        counters.leave(0);
        let starts = std::mem::take(&mut counters.starts);
        let mut counters = Counters {
            starts,
            ..Counters::default()
        };
        new = walk(document, styles, names, &mut counters);
    }
    publish(styles, new, changes);
    counters.asked
}

type Pieces = QuickMap<(NodeId, Pseudo), Vec<Piece>>;

fn walk(
    document: &Document,
    styles: &Styles,
    names: &CounterStyles,
    counters: &mut Counters,
) -> Pieces {
    let mut new = Pieces::default();
    let mut stack = vec![Step::Enter(document.root(), 0)];
    let mut dirty = 0;
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(id, depth) => {
                if let Some(e) = document.element(id) {
                    let Some(s) = styles.own(id) else {
                        continue;
                    };
                    if s.layout.display == Display::None {
                        continue;
                    }
                    if dirty > depth {
                        counters.leave(depth);
                    }
                    dirty = depth;
                    // It has no box that can count.
                    if s.layout.display != Display::Contents {
                        counters.apply(s, depth, id, None);
                    }
                    if s.layout.display.is_list_item() {
                        let own = styles.own_pseudo(id, Pseudo::Marker);
                        if let Some(marker) = own {
                            counters.apply(marker, depth + 1, id, Some(Pseudo::Marker));
                        }
                        let marker = own.unwrap_or(s);
                        let pieces = match &marker.content.content {
                            Content::Items(items, _) => {
                                counters
                                    .content(items, e, marker, names, &|| language(document, id))
                            }
                            Content::None => vec![],
                            Content::Normal => plain_marker(s, names, counters, depth),
                        };
                        if !pieces.is_empty() {
                            new.insert((id, Pseudo::Marker), pieces);
                        }
                    }
                    pseudo(
                        document,
                        id,
                        e,
                        Pseudo::Before,
                        depth,
                        styles,
                        names,
                        counters,
                        &mut new,
                    );
                    stack.push(Step::Leave(id, depth));
                }
                // What is in `display: contents` is where that was.
                let seen = styles.own(id).map(|s| s.layout.display);
                let inner = depth + usize::from(seen != Some(Display::Contents));
                let start = stack.len();
                let mut add = |c: NodeId| {
                    if document.element(c).is_some() {
                        stack.push(Step::Enter(c, inner));
                    }
                };
                if document.shadow(id).is_some()
                    || document.element(id).is_some_and(|e| e.name == "slot")
                {
                    let children = crate::flat::flat_children(document, id);
                    children.into_iter().for_each(&mut add);
                } else {
                    document.children(id).for_each(&mut add);
                }
                stack[start..].reverse();
            }
            Step::Leave(id, depth) => {
                if let Some(e) = document.element(id) {
                    if dirty > depth + 1 {
                        counters.leave(depth + 1);
                    }
                    pseudo(
                        document,
                        id,
                        e,
                        Pseudo::After,
                        depth,
                        styles,
                        names,
                        counters,
                        &mut new,
                    );
                    counters.leave(depth);
                    dirty = depth;
                }
            }
        }
    }
    new
}

fn publish(styles: &mut Styles, new: Pieces, changes: &mut Changes) {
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
        if styles.own(id).is_none() {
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
    document: &Document,
    id: NodeId,
    e: &Element,
    which: Pseudo,
    depth: usize,
    styles: &Styles,
    names: &CounterStyles,
    counters: &mut Counters,
    out: &mut Pieces,
) {
    let Some(s) = styles.own_pseudo(id, which) else {
        return;
    };
    counters.apply(s, depth + 1, id, Some(which));
    if s.layout.display.is_list_item() {
        let pieces = plain_marker(s, names, counters, depth + 1);
        if !pieces.is_empty() {
            let marker = match which {
                Pseudo::Before => Pseudo::BeforeMarker,
                _ => Pseudo::AfterMarker,
            };
            out.insert((id, marker), pieces);
        }
    }
    if let Content::Items(items, _) = &s.content.content {
        let pieces = counters.content(items, e, s, names, &|| language(document, id));
        out.insert((id, which), pieces);
    }
}

fn plain_marker(
    s: &ComputedStyle,
    names: &CounterStyles,
    counters: &mut Counters,
    depth: usize,
) -> Vec<Piece> {
    match (&s.text.list_image, &s.text.list_type) {
        (Image::None, ListStyleType::None) => vec![],
        (Image::None, style) => {
            let value = counters.current(LIST_ITEM, depth).value;
            vec![Piece::Text(names.marker(value, style).into())]
        }
        (i, _) => vec![Piece::Image(i.clone())],
    }
}

/// The one that is spoken around an element.
fn language(document: &Document, id: NodeId) -> String {
    let around = document.parent(id).into_iter();
    let all = around.flat_map(|p| std::iter::once(p).chain(document.ancestors(p)));
    let found = all.take(DEEPEST).find_map(|n| {
        let e = document.element(n)?;
        e.attribute("lang").or_else(|| e.attribute("xml:lang"))
    });
    found.unwrap_or_default().to_owned()
}
