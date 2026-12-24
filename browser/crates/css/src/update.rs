//! Bringing the styles up to date: what has changed, what that can affect, and computing it again.
use crate::cascade::{
    Block, Level, Place, Shared, Uses, as_visited, compute, line_height, visited_colors,
};
use crate::context::{Context, Root};
use crate::declaration::Declarations;
use crate::engine::{Changes, Damage, Engine, Pseudo, State, generates};
use crate::hints;
use crate::matching::{Matcher, direction_is_of_text, text_is_rtl};
use crate::media::{Container, ContainerQuery};
use crate::rules::{
    ANY_ATTRIBUTE_STATE, Bloom, CHILDREN, DIRECTION, EMPTINESS, Facts, HAS, Index, LANGUAGE, Names,
    Reach, Rule, Traits, attribute_key, custom_key, state_key,
};
use crate::selectors::{List, PseudoClass, hash};
use crate::sheet::{Keyframes, Limit, Origin, Stylesheet, Within};
use crate::style::{ComputedStyle, ContainerType, Display, WritingMode};
use crate::table::{OfNode, Piece, Table, Words};
use crate::variables::Budget;
use lb_dom::{Document, Element, Namespace, NodeData, NodeId, QuirksMode};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

/// A rule, and the sheets it is from: 0 is the document, and the others each shadow tree.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct RuleRef {
    scope: u32,
    rule: u32,
}

/// All that reaches an element. Those that match the same rules share it.
#[derive(Default)]
struct Matched {
    /// From the weakest to the strongest.
    own: Box<[RuleRef]>,
    pseudos: Box<[(Pseudo, Box<[RuleRef]>)]>,
    inline: Option<Arc<Read>>,
    hints: Option<Arc<Read>>,
}

/// The declarations of an attribute.
struct Read {
    declarations: Declarations,
    traits: Traits,
}

type MatchedKey = (
    Box<[RuleRef]>,
    Box<[(Pseudo, Box<[RuleRef]>)]>,
    usize,
    usize,
);

/// What is known of an element from the last time.
struct Entry {
    id: NodeId,
    parent: Option<NodeId>,
    matched: Arc<Matched>,
    /// Its names and attributes: `[tag, id, classes, class…, attribute, value…]`.
    features: Piece,
    children: u64,
    uses: Uses,
    /// The place of the host of the shadow tree it is in: a slot can have what is put in it and what was already there.
    host: u32,
    /// How `Frame` was for it.
    blockify: bool,
    visited: bool,
    has_pseudos: bool,
    /// Those inside of it have no style, and if some `:has()` can see them `children` is of all of them.
    hidden: bool,
    /// In which update it was last seen.
    seen: u32,
}

impl OfNode for Entry {
    fn node(&self) -> NodeId {
        self.id
    }
}

fn names_of(f: &[u32]) -> Names {
    let count = f[2] as usize;
    Names {
        tag: f[0],
        id: f[1],
        classes: f[3..3 + count].to_vec(),
        attributes: f[3 + count..].iter().step_by(2).copied().collect(),
    }
}

/// Only to know if a value is still the same.
fn quick_hash(text: &str) -> u32 {
    let mut h = text.len() as u64;
    let mut add = |v: u64| h = (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    let (chunks, rest) = text.as_bytes().as_chunks::<8>();
    let last = rest.iter().fold(0, |last, b| last << 8 | u64::from(*b));
    chunks.iter().for_each(|c| add(u64::from_le_bytes(*c)));
    add(last);
    (h ^ h >> 32) as u32
}

/// In the place of an attribute, what the text inside says.
const OF_TEXT: &str = " text";
/// Those that pseudo-classes look at, without `dir` and `lang`.
const STATE_ATTRIBUTES: &[&str] = &[
    "checked",
    "contenteditable",
    "disabled",
    "href",
    "max",
    "min",
    "open",
    "placeholder",
    "readonly",
    "required",
    "selected",
    "type",
    "value",
    "xlink:href",
];

fn features(d: &Document, id: NodeId, e: &Element, out: &mut Vec<u32>) {
    out.clear();
    out.extend([hash(&e.name), e.attribute("id").map_or(0, hash), 0]);
    out.extend(e.classes().map(hash));
    out[2] = out.len() as u32 - 3;
    for a in &e.attributes {
        out.extend([hash(&a.name), quick_hash(&a.value)]);
    }
    if direction_is_of_text(e) {
        out.extend([hash(OF_TEXT), u32::from(text_is_rtl(d, id))]);
    } else if e.name == "textarea" {
        out.extend([hash(OF_TEXT), u32::from(d.text(id).is_empty())]);
    }
}

#[derive(Default)]
struct Rules {
    indexes: Vec<Index>,
    /// Which one is for what is inside of the shadow tree of each host.
    scopes: HashMap<NodeId, u32>,
}

impl Rules {
    /// There is some `:has()`.
    fn see_inside(&self) -> bool {
        self.indexes.iter().any(|i| i.reach_named(HAS).is_some())
    }
}

/// What there is in the elements without a style, that `:has()` and those beside them can also look at.
fn unseen(d: &Document, entries: &Table<Entry>) -> u64 {
    let mut h = crate::rules::Quick::default();
    let mut roots = vec![d.root()];
    let mut now = vec![];
    while let Some(root) = roots.pop() {
        for n in d.subtree(root) {
            let Some(e) = d.element(n) else { continue };
            roots.extend(d.shadow(n).map(|s| s.root));
            if entries.get(n).is_some() {
                continue;
            }
            features(d, n, e, &mut now);
            now.hash(&mut h);
            d.parent(n).hash(&mut h);
        }
    }
    h.finish()
}

/// What is kept from one update to the next.
#[derive(Default)]
pub(crate) struct Kept {
    rules: Option<Arc<Rules>>,
    entries: Table<Entry>,
    /// The features of all of them.
    words: Words,
    /// The document it was, the last time.
    version: Option<u64>,
    root: Option<NodeId>,
    root_font: Option<Root>,
    state: State,
    /// `:hover`, `:active`, `:focus-within` and `:target-within`: moving something in the page also changes them.
    chains: [Vec<NodeId>; 4],
    round: u32,
    containers_changed: bool,
    /// Of `unseen()`.
    unseen: u64,
    /// There is some shadow tree.
    shadows: bool,
    /// The attributes that go in the texts of `content`.
    asked: Vec<u32>,
    matched: HashMap<MatchedKey, Arc<Matched>>,
    inline: HashMap<Box<str>, Arc<Read>>,
    hints: HashMap<Box<str>, Arc<Read>>,
}

impl Kept {
    pub fn forget_rules(&mut self) {
        self.rules = None;
        self.matched.clear();
    }
    /// Whether some rule or some value looks at them.
    pub fn containers_changed(&mut self) -> bool {
        let rules = self
            .rules
            .as_ref()
            .is_some_and(|r| r.indexes.iter().any(|i| i.has_containers));
        self.containers_changed = rules || self.entries.iter().any(|e| e.uses.container);
        self.containers_changed
    }
    /// Those of the document go before those of any shadow tree.
    pub fn keyframes(&self, name: &str) -> Option<&Arc<Keyframes>> {
        self.rules
            .as_ref()?
            .indexes
            .iter()
            .find_map(|i| i.keyframes.get(name))
    }
    pub fn root_font(&self) -> Option<Root> {
        self.root_font
    }
}

/// The ones of the browser itself.
fn browser_sheets(quirks: bool) -> Vec<Arc<Stylesheet>> {
    static ALL: OnceLock<[Arc<Stylesheet>; 3]> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        [
            include_str!("browser.css"),
            include_str!("drawings.css"),
            include_str!("quirks.css"),
        ]
        .map(|t| Arc::new(Stylesheet::parse(t, Origin::Browser)))
    });
    all[..if quirks { 3 } else { 2 }].to_vec()
}

/// An element that has already been styled, for those below.
struct Frame {
    id: NodeId,
    style: Arc<ComputedStyle>,
    /// What it has, and its ancestors.
    bloom: Bloom,
    /// Its children are boxes of a flex or grid container.
    blockify: bool,
    /// Inside of a visited link.
    visited: bool,
    /// Those below have to be computed again even if they match the same.
    inherit_again: bool,
    changed: bool,
    match_again: bool,
    container: Option<Rc<Nearest>>,
}

/// An element with `container-type` or `container-name`, and the one it is in.
struct Nearest {
    id: NodeId,
    style: Arc<ComputedStyle>,
    parent: Option<Rc<Nearest>>,
}

/// A style that can be good for another element.
struct Reusable {
    style: Arc<ComputedStyle>,
    uses: Uses,
    parent: Option<Arc<ComputedStyle>>,
    container: Option<NodeId>,
    _matched: Arc<Matched>,
}

#[derive(PartialEq, Eq, Hash)]
struct ReuseKey {
    matched: usize,
    groups: [usize; 5],
    pseudo: Option<Pseudo>,
    blockify: bool,
    visited: bool,
    header: bool,
}

/// Steps that the selectors of one rule, and of all of them, can take in an update: more is somebody looking for
/// trouble. After that, the rule does not count.
const RULE_STEPS: u64 = 4_000_000;
const ALL_STEPS: u64 = 400_000_000;

/// The last ones of a group of properties: different rules often end up in the same.
struct Recent<T>(Vec<Arc<T>>);

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self(vec![])
    }
}

impl<T: PartialEq> Recent<T> {
    const MANY: usize = 12;

    fn share(&mut self, new: &mut Arc<T>) {
        if Arc::strong_count(new) > 1 {
            return;
        }
        match self.0.iter().position(|old| **old == **new) {
            Some(n) => {
                *new = self.0[n].clone();
                self.0[..=n].rotate_right(1);
            }
            None => {
                self.0.truncate(Self::MANY - 1);
                self.0.insert(0, new.clone());
            }
        }
    }
}

#[derive(Default)]
struct Groups {
    font: Recent<crate::style::Font>,
    text: Recent<crate::style::Text>,
    layout: Recent<crate::style::Layout>,
    border: Recent<crate::style::Border>,
    background: Recent<crate::style::Background>,
    effects: Recent<crate::style::Effects>,
    content: Recent<crate::style::Generated>,
    motion: Recent<crate::style::Motion>,
}

impl Groups {
    fn share(&mut self, s: &mut ComputedStyle) {
        self.font.share(&mut s.font);
        self.text.share(&mut s.text);
        self.layout.share(&mut s.layout);
        self.border.share(&mut s.border);
        self.background.share(&mut s.background);
        self.effects.share(&mut s.effects);
        self.content.share(&mut s.content);
        self.motion.share(&mut s.motion);
    }
}

struct Updater<'a> {
    document: &'a Document,
    state: &'a State,
    containers: &'a HashMap<NodeId, (f32, f32)>,
    rules: &'a Rules,
    shared: Shared<'a>,
    /// For each group of rules, with its host.
    matchers: Vec<Matcher<'a>>,
    spent: RefCell<HashMap<RuleRef, u64>>,
    total: Cell<u64>,
    reusable: HashMap<ReuseKey, Reusable>,
    groups: Groups,
    root: Option<Root>,
    round: u32,
    quirks: bool,
    /// Of `chains()`.
    chains: [HashSet<NodeId>; 4],
    slots: HashMap<NodeId, NodeId>,
    /// What does not change is not even visited.
    shortcuts: bool,
    /// Something has been hidden, with all it had inside.
    gone: bool,
}

/// Instead of the number of an update.
const GONE: u32 = u32::MAX;
const MARKED: u8 = 1;
/// Something that hangs from it is marked.
const BELOW: u8 = 2;
/// Its children are others.
const MOVED: u8 = 4;

impl Engine {
    /// Whether some rule asks if a control is valid. With the rules of the last `update`.
    pub fn looks_at_validity(&self) -> bool {
        use PseudoClass::*;
        self.kept.rules.as_ref().is_some_and(|r| {
            r.indexes.iter().any(|i| {
                [Valid, Invalid, UserValid, UserInvalid]
                    .iter()
                    .any(|s| i.reach_named(state_key(*s)).is_some())
            })
        })
    }

    /// Brings the styles up to date with the document, the sheets and the state. It finds out by itself what has
    /// changed since the last time, and computes only what that can affect.
    pub fn update(&mut self, document: &Document, state: &State) -> Changes {
        let same_place = self.kept.root == Some(document.root()) && self.kept.version.is_some();
        let same_document = same_place && self.kept.version == Some(document.version());
        let everything = self.kept.rules.is_none() || !same_place;
        if same_document
            && !everything
            && !self.kept.containers_changed
            && self.kept.state == *state
        {
            return Changes::default();
        }
        let quirks = document.quirks == QuirksMode::Quirks;
        let rules = match &self.kept.rules {
            Some(r) if same_place => r.clone(),
            _ => {
                let r = Arc::new(self.make_rules(quirks));
                self.kept.matched.clear();
                self.kept.rules = Some(r.clone());
                r
            }
        };
        self.kept.round = (self.kept.round + 1) % GONE;
        let mut marks = vec![0; self.kept.entries.places()];
        let mut all = everything || self.kept.containers_changed;
        let mut shortcuts = false;
        // The texts of `content` can be others, or there can be other elements without a style.
        let (mut texts, mut others) = (all, all);
        let mut away = vec![];
        if !all {
            let mut m = Marker {
                document,
                rules: &rules,
                entries: &self.kept.entries,
                words: &self.kept.words,
                marks: &mut marks,
                marked: vec![],
                asked: &self.kept.asked,
                steps: 0,
                limit: 4 * self.kept.entries.len() + 10_000,
                everywhere: vec![],
                around: vec![],
                outer: vec![],
                moved: false,
                trees: self.kept.shadows,
                texts: false,
                away: vec![],
            };
            if !same_document {
                m.compare_document();
            }
            m.compare_state(&self.kept.state, state, &self.kept.chains);
            let mut other = false;
            if !same_document && self.kept.shadows {
                other = unseen(document, &self.kept.entries) != self.kept.unseen;
                if other {
                    m.apply_everywhere(HAS);
                }
            }
            m.finish();
            // Beside what is put in a slot there can be brothers that are not in any.
            all = m.steps > m.limit || (other && self.kept.shadows);
            let root = document.children(document.root());
            let same_root = root
                .filter(|n| document.element(*n).is_some())
                .take(1)
                .any(|n| {
                    let entry = self.kept.entries.get(n);
                    entry.is_some_and(|e| e.parent.is_none())
                });
            shortcuts = !m.trees && !all && same_root;
            texts = m.texts || m.moved || m.trees || all;
            others = other || m.moved || m.trees || all;
            away = m.away;
        }
        if shortcuts {
            for root in &away {
                self.kept.leave(document, *root);
            }
        }
        if everything {
            self.styles.elements.reserve(document.len());
            self.kept.entries.reserve(document.len());
        }
        let mut updater = Updater {
            document,
            state,
            containers: &self.containers,
            rules: &rules,
            shared: Shared {
                environment: &self.environment,
                registered: &rules.indexes[0].registered,
                budget: Budget(Cell::new(Budget::FULL)),
                parsed: Default::default(),
            },
            matchers: matchers(document, state, &rules, false),
            spent: Default::default(),
            total: Cell::new(0),
            reusable: HashMap::new(),
            groups: Groups::default(),
            root: None,
            round: self.kept.round,
            quirks,
            chains: chains(document, state).map(|c| c.into_iter().collect()),
            slots: HashMap::new(),
            shortcuts: false,
            gone: !away.is_empty(),
        };
        let mut changes = Changes::default();
        updater.shortcuts = shortcuts && self.shadow_sheets.is_empty();
        updater.walk(&mut self.styles, &mut self.kept, &marks, all, &mut changes);
        let shortcuts = updater.shortcuts;
        // What is no longer there, or is not shown.
        let round = self.kept.round;
        let gone = updater.gone;
        if !shortcuts || gone {
            let old = |e: &&Entry| match shortcuts {
                true => e.seen == GONE,
                false => e.seen != round,
            };
            let old = self.kept.entries.iter().filter(old);
            for (id, features, has_pseudos) in old
                .map(|e| (e.id, e.features, e.has_pseudos))
                .collect::<Vec<_>>()
            {
                if has_pseudos {
                    self.styles.forget_pseudos(id);
                }
                self.styles.elements.remove(id);
                self.kept.entries.remove(id);
                self.kept.words.forget(features);
            }
        }
        let boxes = changes.elements.iter().any(|c| c.1 == Damage::Boxes);
        if texts || boxes {
            self.kept.asked = crate::generate::generate(
                document,
                &mut self.styles,
                &rules.indexes[0].counters,
                &mut changes,
            );
        }
        if others || boxes {
            let mut nodes = document.subtree(document.root());
            self.kept.shadows = nodes.any(|n| document.shadow(n).is_some());
            if self.kept.shadows {
                self.kept.unseen = unseen(document, &self.kept.entries);
            }
        }
        self.kept.clean();
        self.kept.version = Some(document.version());
        self.kept.root = Some(document.root());
        self.kept.state = state.clone();
        self.kept.chains = chains(document, state);
        self.kept.containers_changed = false;
        changes
    }

    fn make_rules(&self, quirks: bool) -> Rules {
        let browser = browser_sheets(quirks);
        let with = |own: &[Arc<Stylesheet>]| {
            let all: Vec<&Arc<Stylesheet>> = browser.iter().chain(own).collect();
            Index::new(&all, &self.environment)
        };
        let mut rules = Rules {
            indexes: vec![with(&self.sheets)],
            scopes: HashMap::new(),
        };
        // Many hosts are the same component.
        let mut known: HashMap<Vec<usize>, u32> = HashMap::new();
        for (host, sheets) in &self.shadow_sheets {
            let key = sheets.iter().map(|s| Arc::as_ptr(s) as usize).collect();
            let n = *known.entry(key).or_insert_with(|| {
                rules.indexes.push(with(sheets));
                rules.indexes.len() as u32 - 1
            });
            rules.scopes.insert(*host, n);
        }
        // Trees without sheets of their own only have those of the browser.
        rules.indexes.push(with(&[]));
        rules
    }
}

impl Kept {
    /// What was there is somewhere else, or nowhere: if nobody finds it again, it goes.
    fn leave(&mut self, d: &Document, root: NodeId) {
        let mut leave = |n: NodeId| {
            if let Some(e) = self.entries.get_mut(n) {
                e.seen = GONE;
            }
        };
        if d.is_alive(root) {
            d.subtree(root).for_each(leave);
        } else {
            leave(root);
        }
    }
    /// Lets go of what nobody uses.
    fn clean(&mut self) {
        self.words
            .tidy(self.entries.iter_mut().map(|e| &mut e.features));
        let used = self.entries.len();
        if self.matched.len() > 1000 + used {
            self.matched.retain(|_, m| Arc::strong_count(m) > 1);
        }
        for m in [&mut self.inline, &mut self.hints] {
            if m.len() > 1000 {
                m.retain(|_, r| Arc::strong_count(r) > 1);
            }
        }
    }
}

fn matchers<'a>(
    d: &'a Document,
    state: &'a State,
    rules: &Rules,
    reveal: bool,
) -> Vec<Matcher<'a>> {
    rules
        .indexes
        .iter()
        .map(|_| {
            let mut m = Matcher::new(d, Some(state));
            m.reveal_visited = reveal;
            m
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------- what has changed

/// Changes inside of `:has()`: with more, it is quicker to look at the whole page.
const MANY: usize = 100;

struct Marker<'a> {
    document: &'a Document,
    rules: &'a Rules,
    entries: &'a Table<Entry>,
    words: &'a Words,
    marks: &'a mut Vec<u8>,
    marked: Vec<NodeId>,
    /// See `Kept::asked`.
    asked: &'a [u32],
    /// Looking for what is affected can cost more than doing it all.
    steps: usize,
    limit: usize,
    everywhere: Vec<&'a Reach>,
    /// What changed inside of some `:has()`.
    around: Vec<(&'a Reach, NodeId)>,
    /// Those of `around` that can be anywhere, because there is no telling what has changed, or it is a lot.
    outer: Vec<&'a Reach>,
    /// Some element has other children.
    moved: bool,
    /// There are shadow trees, and no shortcuts.
    trees: bool,
    /// What `content` takes from an attribute can be another thing.
    texts: bool,
    /// Those that are not where they were.
    away: Vec<NodeId>,
}

/// Its element children, those of its shadow tree, and whether it is empty.
fn signature(d: &Document, id: NodeId) -> u64 {
    let mut h = crate::rules::Quick::default();
    let mut empty = true;
    if let Some(s) = d.shadow(id) {
        d.children(s.root)
            .filter(|c| d.element(*c).is_some())
            .for_each(|c| c.hash(&mut h));
        h.write_u64(1);
    }
    for c in d.children(id) {
        match &d.node(c).data {
            NodeData::Element(_) => {
                c.hash(&mut h);
                empty = false;
            }
            NodeData::Text(t) => empty &= t.is_empty(),
            _ => {}
        }
    }
    h.finish() << 1 | u64::from(empty)
}

/// All that there is in an element whose children have no style.
fn hidden_signature(d: &Document, id: NodeId) -> u64 {
    let mut h = crate::rules::Quick::default();
    let mut now = vec![];
    for n in d.subtree(id).skip(1) {
        match &d.node(n).data {
            NodeData::Element(e) => {
                features(d, n, e, &mut now);
                now.hash(&mut h);
            }
            NodeData::Text(t) => t.is_empty().hash(&mut h),
            _ => {}
        }
        d.parent(n).hash(&mut h);
    }
    h.finish()
}

/// Those that are under the pointer, being pressed, with the focus inside and with the target inside.
fn chains(d: &Document, s: &State) -> [Vec<NodeId>; 4] {
    [s.hover, s.active, s.focus, s.target].map(|n| {
        n.filter(|n| d.is_alive(*n)).map_or(vec![], |n| {
            std::iter::once(n).chain(d.ancestors(n)).collect()
        })
    })
}

impl<'a> Marker<'a> {
    fn mark(&mut self, id: NodeId) {
        self.mark_as(id, MARKED);
    }

    fn mark_as(&mut self, id: NodeId, what: u8) {
        if let Some(m) = self.marks.get_mut(id.index())
            && *m & what == 0
        {
            *m |= what;
            self.marked.push(id);
        }
    }

    fn mark_if(&mut self, id: NodeId, r: &Reach) {
        let entry = self.entries.get(id);
        if entry.is_some_and(|e| r.is_target(self.words.get(e.features))) {
            self.mark(id);
        }
    }

    /// All that hangs from it, shadow trees included.
    fn below(&mut self, id: NodeId, r: &Reach) {
        let mut roots = vec![id];
        while let Some(root) = roots.pop() {
            roots.extend(self.document.shadow(root).map(|s| s.root));
            for n in self.document.subtree(root).skip(1) {
                self.steps += 1;
                if self.steps > self.limit {
                    return;
                }
                self.mark_if(n, r);
                roots.extend(self.document.shadow(n).map(|s| s.root));
            }
        }
    }

    fn apply_everywhere(&mut self, key: u32) {
        let rules = self.rules;
        for r in rules.indexes.iter().filter_map(|i| i.reach_named(key)) {
            self.look_everywhere(r);
            self.outer.push(r);
        }
    }

    fn look_everywhere(&mut self, r: &'a Reach) {
        if !self.everywhere.iter().any(|e| std::ptr::eq(*e, r)) {
            self.everywhere.push(r);
        }
    }

    /// Those that see `id`, or what it has inside, in their `:has()`.
    fn look_around(&mut self, r: &'a Reach, id: NodeId) {
        if r.everywhere {
            self.look_everywhere(r);
        }
        let last = self
            .around
            .last()
            .is_some_and(|l| std::ptr::eq(l.0, r) && l.1 == id);
        if (r.around || r.before) && !last {
            self.around.push((r, id));
        }
    }

    fn mark_around(&mut self, r: &Reach, id: NodeId) {
        let d = self.document;
        if r.before {
            // It can be among its children who sees that one is no longer there.
            d.children(id).for_each(|c| self.mark_outer(c, r));
        }
        for n in std::iter::once(id).chain(d.ancestors(id)) {
            self.mark_outer(n, r);
            if r.before {
                let before = std::iter::successors(d.previous_sibling(n), |s| {
                    (self.steps <= self.limit)
                        .then(|| d.previous_sibling(*s))
                        .flatten()
                });
                let before: Vec<NodeId> = before.collect();
                before.into_iter().for_each(|s| self.mark_outer(s, r));
            }
        }
    }

    fn mark_outer(&mut self, id: NodeId, r: &Reach) {
        self.steps += 1;
        let entry = self.entries.get(id);
        if entry.is_some_and(|e| r.is_outer_target(self.words.get(e.features))) {
            self.mark(id);
        }
    }

    fn apply(&mut self, key: u32, id: NodeId) {
        let rules = self.rules;
        for index in &rules.indexes {
            let Some(r) = index.reach_named(key) else {
                continue;
            };
            if r.itself {
                self.mark(id);
            }
            self.look_around(r, id);
            if r.descendants {
                self.below(id, r);
            }
            if r.siblings || r.siblings_descendants {
                let mut at = self.document.next_sibling(id);
                while let Some(n) = at {
                    self.steps += 1;
                    if self.steps > self.limit {
                        return;
                    }
                    if r.siblings {
                        self.mark_if(n, r);
                    }
                    if r.siblings_descendants {
                        self.below(n, r);
                    }
                    at = self.document.next_sibling(n);
                }
            }
        }
    }

    fn compare_document(&mut self) {
        let mut now = vec![];
        let entries = self.entries;
        let sees_children: Vec<bool> = self
            .rules
            .indexes
            .iter()
            .map(Index::sees_children)
            .collect();
        let see_inside = self.rules.see_inside();
        for entry in entries.iter() {
            if self.steps > self.limit {
                return;
            }
            let id = entry.id;
            // A place that is empty now, or that has another thing.
            let Some(e) = self.document.element(id) else {
                self.away.push(id);
                continue;
            };
            let parent = entry.parent.unwrap_or(self.document.root());
            if self.document.parent(id) != Some(parent) {
                self.away.push(id);
            }
            features(self.document, id, e, &mut now);
            let before = self.words.get(entry.features);
            if *now != *before {
                self.compare_features(id, before, &now);
            }
            self.trees |= self.document.shadow(id).is_some();
            if entry.hidden && see_inside {
                let children = hidden_signature(self.document, id);
                if children != entry.children {
                    self.mark_as(id, MOVED);
                    self.apply(HAS, id);
                    self.apply(EMPTINESS, id);
                }
                continue;
            }
            let children = signature(self.document, id);
            if children != entry.children {
                self.moved = true;
                self.mark_as(id, MOVED);
                self.apply(HAS, id);
                // Which legend is the first says what is disabled.
                if e.name == "fieldset" {
                    self.below(id, &Reach::anything());
                }
                if children & 1 != entry.children & 1 {
                    self.apply(EMPTINESS, id);
                }
                if sees_children.iter().any(|s| *s) {
                    self.compare_children(id);
                }
            }
        }
    }

    fn compare_children(&mut self, id: NodeId) {
        let rules = self.rules;
        let all = rules.indexes.iter().flat_map(|i| &i.reaches);
        let deep: Vec<&Reach> = all
            .filter(|(k, r)| r.siblings_descendants || (**k == CHILDREN && r.descendants))
            .map(|r| r.1)
            .collect();
        let deep = Reach::of_all(&deep);
        let shadow = self.document.shadow(id).map(|s| s.root);
        for parent in [Some(id), shadow].into_iter().flatten() {
            for c in self.document.children(parent) {
                self.steps += 1;
                self.mark(c);
                if let Some(r) = &deep {
                    self.below(c, r);
                }
            }
        }
        let children = rules.indexes.iter();
        for r in children.filter_map(|i| i.reach_named(CHILDREN)) {
            self.look_around(r, id);
        }
    }

    fn compare_features(&mut self, id: NodeId, before: &[u32], now: &[u32]) {
        self.mark(id);
        let (a, b) = (names_of(before), names_of(now));
        let mut keys: Vec<u32> = vec![];
        if a.id != b.id {
            keys.extend([a.id, b.id]);
        }
        keys.extend(a.classes.iter().filter(|c| !b.classes.contains(c)));
        keys.extend(b.classes.iter().filter(|c| !a.classes.contains(c)));
        let pairs = |f: &[u32]| -> Vec<(u32, u32)> {
            f[3 + f[2] as usize..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| (p[0], p[1]))
                .collect()
        };
        let (x, y) = (pairs(before), pairs(now));
        let changed: HashSet<u32> = x
            .iter()
            .filter(|p| !y.contains(p))
            .chain(y.iter().filter(|p| !x.contains(p)))
            .map(|p| p.0)
            .collect();
        keys.extend(changed.iter().map(|h| h ^ attribute_key("") ^ hash("")));
        self.texts |= changed.iter().any(|h| self.asked.contains(h));
        let any = |names: &[&str]| names.iter().any(|n| changed.contains(&hash(n)));
        if any(STATE_ATTRIBUTES) || any(&[OF_TEXT]) {
            keys.push(ANY_ATTRIBUTE_STATE);
        }
        if any(&["dir", OF_TEXT]) {
            keys.push(DIRECTION);
        }
        if any(&["lang", "xml:lang"]) {
            keys.push(LANGUAGE);
        }
        // What a table says of its cells.
        let plain = [hash("class"), hash("id"), hash("style")];
        if a.tag == hash("table") && changed.iter().any(|h| !plain.contains(h)) {
            self.below(id, &Reach::anything());
        }
        keys.into_iter().for_each(|k| self.apply(k, id));
    }

    fn compare_state(&mut self, a: &State, b: &State, before: &[Vec<NodeId>; 4]) {
        use PseudoClass::*;
        let d = self.document;
        let mut flips: Vec<(NodeId, PseudoClass)> = vec![];
        let now = chains(d, b);
        for ((x, y), s) in before
            .iter()
            .zip(&now)
            .zip([Hover, Active, FocusWithin, TargetWithin])
        {
            if x != y {
                let (x, y): (HashSet<_>, HashSet<_>) = (x.iter().collect(), y.iter().collect());
                flips.extend(x.symmetric_difference(&y).map(|n| (**n, s)));
            }
        }
        if a.focus != b.focus || a.focus_visible != b.focus_visible {
            flips.extend(
                a.focus
                    .iter()
                    .chain(&b.focus)
                    .flat_map(|n| [(*n, Focus), (*n, FocusVisible)]),
            );
        }
        if a.target != b.target {
            flips.extend(a.target.iter().chain(&b.target).map(|n| (*n, Target)));
        }
        let sets: [(&HashSet<NodeId>, &HashSet<NodeId>, &[PseudoClass]); 7] = [
            (&a.indeterminate, &b.indeterminate, &[Indeterminate]),
            (
                &a.invalid,
                &b.invalid,
                &[Valid, Invalid, UserValid, UserInvalid],
            ),
            (&a.user_touched, &b.user_touched, &[UserValid, UserInvalid]),
            (&a.fullscreen, &b.fullscreen, &[Fullscreen]),
            (&a.modal, &b.modal, &[Modal]),
            (&a.popover_open, &b.popover_open, &[PopoverOpen]),
            (&a.undefined, &b.undefined, &[Defined]),
        ];
        for (x, y, names) in sets {
            flips.extend(
                x.symmetric_difference(y)
                    .flat_map(|n| names.iter().map(|s| (*n, *s))),
            );
        }
        for (x, y, s) in [
            (&a.checked, &b.checked, Checked),
            (&a.empty_field, &b.empty_field, PlaceholderShown),
        ] {
            let differs = |n: &&NodeId| x.get(*n) != y.get(*n);
            flips.extend(x.keys().chain(y.keys()).filter(differs).map(|n| (*n, s)));
        }
        flips.extend(
            a.associated
                .symmetric_difference(&b.associated)
                .flat_map(|n| [Enabled, Disabled, Valid].map(|s| (*n, s))),
        );
        let none = vec![];
        let named: HashSet<NodeId> = a.custom.keys().chain(b.custom.keys()).copied().collect();
        for id in named.into_iter().filter(|n| d.is_alive(*n)) {
            let (x, y) = (
                a.custom.get(&id).unwrap_or(&none),
                b.custom.get(&id).unwrap_or(&none),
            );
            let lone = |x: &Vec<Box<str>>, y: &Vec<Box<str>>| -> Vec<u32> {
                x.iter()
                    .filter(|n| !y.contains(n))
                    .map(|n| custom_key(hash(n)))
                    .collect()
            };
            for key in lone(x, y).into_iter().chain(lone(y, x)) {
                self.apply(key, id);
            }
        }
        for (id, s) in flips {
            if d.is_alive(id) {
                self.apply(state_key(s), id);
            }
        }
        let links: Vec<NodeId> = a
            .visited
            .symmetric_difference(&b.visited)
            .copied()
            .collect();
        for id in links.into_iter().filter(|n| d.is_alive(*n)) {
            self.mark(id);
            self.below(id, &Reach::anything());
        }
    }

    fn finish(&mut self) {
        let around = std::mem::take(&mut self.around);
        let many = around.len() > MANY;
        for (r, id) in around {
            if self.trees || many {
                if !self.outer.iter().any(|e| std::ptr::eq(*e, r)) {
                    self.outer.push(r);
                }
            } else if self.steps <= self.limit {
                self.mark_around(r, id);
            }
        }
        let all = std::mem::take(&mut self.everywhere);
        for e in self.entries.iter() {
            if all.is_empty() && self.outer.is_empty() {
                break;
            }
            let outer = &self.outer;
            let f = self.words.get(e.features);
            if all.iter().any(|r| r.is_far_target(f)) || outer.iter().any(|r| r.is_outer_target(f))
            {
                self.mark(e.id);
            }
        }
        if self.trees || self.steps > self.limit {
            return;
        }
        // The way to each one from the root.
        for id in std::mem::take(&mut self.marked) {
            for a in self.document.ancestors(id) {
                match self.marks.get_mut(a.index()) {
                    Some(m) if *m & BELOW == 0 => *m |= BELOW,
                    Some(_) => break,
                    // Those that are not elements.
                    None => {}
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------- styling

struct Work {
    id: NodeId,
    frame: Option<Rc<Frame>>,
    /// Which sheets it sees, and the host of the shadow tree it is in.
    scope: u32,
    host: Option<NodeId>,
}

impl<'a> Updater<'a> {
    fn walk(
        &mut self,
        styles: &mut crate::Styles,
        kept: &mut Kept,
        marks: &[u8],
        all: bool,
        changes: &mut Changes,
    ) {
        let d = self.document;
        let root = d.children(d.root()).find(|n| d.element(*n).is_some());
        let mut stack: Vec<Work> = root
            .into_iter()
            .map(|id| Work {
                id,
                frame: None,
                scope: 0,
                host: None,
            })
            .collect();
        let mut buffer = vec![];
        let mut root_changed = false;
        while let Some(work) = stack.pop() {
            let id = work.id;
            let Some(e) = d.element(id) else { continue };
            let parent = work.frame.as_ref();
            let parent_id = parent.map(|f| f.id);
            let n = id.index();
            let mut old = kept.entries.take(id);
            // Another one had this place before.
            if let Some(o) = old.take_if(|o| o.id != id) {
                kept.words.forget(o.features);
                if o.has_pseudos {
                    styles.forget_pseudos(o.id);
                }
            }
            let mut has_pseudos = old.as_ref().is_some_and(|o| o.has_pseudos);
            let host = work.host.map_or(u32::MAX, |h| h.index() as u32);
            if let Some(o) = old.take_if(|e| e.parent != parent_id || e.host != host) {
                kept.words.forget(o.features);
            }
            let old_style = styles.own(id).cloned();
            let marked = marks.get(n).is_some_and(|m| *m & MARKED != 0);
            let again = all
                || marked
                || old.is_none()
                || old_style.is_none()
                || parent.is_some_and(|p| p.match_again);
            let inherit = root_changed
                || parent.is_some_and(|p| {
                    p.inherit_again
                        || (p.changed
                            && old
                                .as_ref()
                                .is_some_and(|o| o.uses.parent || o.uses.container))
                });
            let names;
            let matched;
            if again {
                features(d, id, e, &mut buffer);
                names = names_of(&buffer);
                matched = self.find(&work, e, &names, kept);
            } else {
                let Some(o) = &old else { continue };
                matched = o.matched.clone();
                names = names_of(kept.words.get(o.features));
            }
            let same_rules = old
                .as_ref()
                .is_some_and(|o| Arc::ptr_eq(&o.matched, &matched));
            let visited = parent.is_some_and(|p| p.visited) && !is_link(e)
                || self.state.visited.contains(&id);
            let blockify = parent.is_some_and(|p| p.blockify);
            let same_place = old
                .as_ref()
                .is_some_and(|o| o.blockify == blockify && o.visited == visited);
            let compute = all
                || inherit
                || !same_rules
                || !same_place
                || (visited && marked)
                || old_style.is_none();
            let match_below = old.is_none() || parent.is_some_and(|p| p.match_again);
            let mut style;
            let mut uses = old.as_ref().map_or(Uses::default(), |o| o.uses);
            let mut damage = None;
            if compute {
                changes.computed += 1;
                (style, uses) = self.style(&work, e, &matched, None, visited, kept, &names);
                match &old_style {
                    Some(o) if Arc::ptr_eq(o, &style) => {}
                    Some(o) if **o == *style => style = o.clone(),
                    Some(o) => {
                        damage = Some(damage_between(o, &style));
                        if style.has_transitions() {
                            changes.before.push((id, None, o.clone()));
                        }
                    }
                    None => damage = Some(Damage::Boxes),
                }
                let before = has_pseudos;
                has_pseudos = false;
                let new = self.pseudos(&work, e, &matched, &style, visited, kept, &names);
                if before || !new.is_empty() {
                    for p in Pseudo::ALL {
                        let now = new.iter().find(|x| x.0 == *p).map(|x| &x.1);
                        let was = styles.pseudos.get(&(id, *p));
                        if was.map(Arc::as_ref) == now.map(Arc::as_ref) {
                            has_pseudos |= now.is_some();
                            continue;
                        }
                        let shown = |s: &&Arc<ComputedStyle>| generates(*p, s);
                        let change = match (was.filter(shown), now.filter(shown)) {
                            (None, None) => None,
                            (Some(a), Some(b)) => Some(damage_between(a, b)),
                            _ => Some(Damage::Boxes),
                        };
                        damage = damage.max(change);
                        if let (Some(a), Some(b)) = (was.filter(shown), now.filter(shown))
                            && b.has_transitions()
                        {
                            changes.before.push((id, Some(*p), a.clone()));
                        }
                        match now {
                            Some(s) => styles.pseudos.insert((id, *p), s.clone()),
                            None => styles.pseudos.remove(&(id, *p)),
                        };
                        has_pseudos |= now.is_some();
                    }
                }
            } else {
                match old_style.clone() {
                    Some(s) => style = s,
                    None => continue,
                }
            }
            if let Some(damage) = damage {
                changes.elements.push((id, damage));
            }
            // What those below need to know.
            let changed = old_style.as_ref().is_none_or(|o| !Arc::ptr_eq(o, &style));
            let inherit_again = changed
                && old_style
                    .as_ref()
                    .is_none_or(|o| inherits_differently(o, &style));
            if parent.is_none() {
                let font = &style.font;
                let now = Root {
                    size: font.size,
                    line_height: line_height(font, self.shared.environment),
                    measures: self.shared.environment.metrics.measure(font),
                };
                root_changed = kept.root_font != Some(now);
                kept.root_font = Some(now);
                self.root = Some(now);
            }
            let mut bloom = parent.map_or(Bloom::default(), |p| p.bloom);
            bloom.add(names.tag);
            if names.id != 0 {
                bloom.add(names.id);
            }
            names.classes.iter().for_each(|c| bloom.add(*c));
            let display = style.layout.display;
            let mut container = parent.and_then(|p| p.container.clone());
            if style.layout.container_type != ContainerType::Normal
                || !style.layout.container_name.is_empty()
            {
                container = Some(Rc::new(Nearest {
                    id,
                    style: style.clone(),
                    parent: container,
                }));
            }
            // Without a name to look for, any element is a container for `style()`.
            let frame = Rc::new(Frame {
                id,
                bloom,
                blockify: match display {
                    Display::Contents => blockify,
                    d => d.is_flex_or_grid(),
                },
                visited,
                inherit_again: inherit_again
                    || (inherit && display == Display::Contents && changed),
                changed,
                match_again: match_below,
                container,
                style: style.clone(),
            });
            if changed {
                styles.elements.put((id, style));
            }
            // What it passes down without being its own, as through `display: contents`.
            let passes = old
                .as_ref()
                .is_none_or(|o| o.blockify != blockify || o.visited != visited);
            let mark = marks.get(n).copied().unwrap_or(0);
            // What is inside of `<defs>` and the like is not shown there, but drawings use it from elsewhere.
            let hidden = display == Display::None && !has_drawings(d, id);
            let children = match &old {
                Some(o) if self.shortcuts && mark & MOVED == 0 && o.hidden == hidden => o.children,
                _ if hidden && self.rules.see_inside() => hidden_signature(d, id),
                _ => signature(d, id),
            };
            let features = match old {
                Some(o) if !again || *kept.words.get(o.features) == *buffer => o.features,
                o => {
                    if let Some(o) = o {
                        kept.words.forget(o.features);
                    }
                    kept.words.add(&buffer)
                }
            };
            kept.entries.put(Entry {
                id,
                parent: parent_id,
                matched,
                features,
                children,
                uses,
                host,
                blockify,
                visited,
                has_pseudos,
                hidden,
                seen: self.round,
            });
            if hidden {
                if self.shortcuts && changed {
                    for n in d.subtree(id).skip(1) {
                        if let Some(e) = kept.entries.get_mut(n) {
                            e.seen = GONE;
                            self.gone = true;
                        }
                    }
                }
                continue;
            }
            if self.shortcuts && !passes && !frame.inherit_again && !match_below && !root_changed {
                if mark & (BELOW | MOVED) == 0 && !changed {
                    continue;
                }
                let start = stack.len();
                for c in d.children(id) {
                    if d.element(c).is_none() {
                        continue;
                    }
                    let entry = kept.entries.get(c);
                    let same = entry.is_some_and(|o| {
                        o.id == c
                            && o.seen != GONE
                            && !(changed && (o.uses.parent || o.uses.container))
                    });
                    if !same || marks.get(c.index()).is_some_and(|m| *m != 0) {
                        stack.push(Work {
                            id: c,
                            frame: Some(frame.clone()),
                            scope: work.scope,
                            host: work.host,
                        });
                    }
                }
                stack[start..].reverse();
                continue;
            }
            self.push_children(&work, e, &frame, &mut stack);
        }
    }

    fn push_children(
        &mut self,
        work: &Work,
        e: &Element,
        frame: &Rc<Frame>,
        stack: &mut Vec<Work>,
    ) {
        let d = self.document;
        let id = work.id;
        let start = stack.len();
        let mut add = |id: NodeId, scope: u32, host: Option<NodeId>| {
            if d.element(id).is_some() {
                stack.push(Work {
                    id,
                    frame: Some(frame.clone()),
                    scope,
                    host,
                });
            }
        };
        if let Some(s) = d.shadow(id) {
            let bare = self.rules.indexes.len() as u32 - 1;
            let scope = self.rules.scopes.get(&id).copied().unwrap_or(bare);
            d.children(s.root).for_each(|c| add(c, scope, Some(id)));
        } else if let (Some(host), "slot") = (work.host, &*e.name) {
            let assigned = crate::flat::assigned_nodes(d, id);
            if assigned.is_empty() {
                d.children(id).for_each(|c| add(c, work.scope, work.host));
            } else {
                // They are of the tree of the host.
                let (scope, outer) = self.scope_of(host);
                for c in assigned {
                    self.slots.insert(c, id);
                    add(c, scope, outer);
                }
            }
        } else {
            d.children(id).for_each(|c| add(c, work.scope, work.host));
        }
        stack[start..].reverse();
    }

    /// Which sheets an element sees, and the host of the tree it is in.
    fn scope_of(&self, id: NodeId) -> (u32, Option<NodeId>) {
        match self.document.host(self.document.tree_root(id)) {
            Some(h) => (
                self.rules
                    .scopes
                    .get(&h)
                    .copied()
                    .unwrap_or(self.rules.indexes.len() as u32 - 1),
                Some(h),
            ),
            None => (0, None),
        }
    }

    fn try_rule(
        &self,
        m: &Matcher,
        at: RuleRef,
        rule: &Rule,
        id: NodeId,
        work: &Work,
    ) -> Option<u32> {
        let spent = self.spent.borrow();
        let steps = if spent.is_empty() {
            0
        } else {
            spent.get(&at).copied().unwrap_or(0)
        };
        drop(spent);
        if steps > RULE_STEPS || (self.total.get() > ALL_STEPS && steps > 1000) {
            return None;
        }
        let mut proximity = u32::MAX;
        let fits = match &rule.limits {
            Some(l) => {
                proximity = self.within(m, l, rule, id, work)?;
                true
            }
            None => m.matches(rule.selector(), id) == Ok(true),
        };
        let used = u64::from(m.spent());
        self.total.set(self.total.get() + used);
        if used > 64 {
            *self.spent.borrow_mut().entry(at).or_default() += used;
        }
        fits.then_some(proximity)
    }

    /// With `@scope` and `@container` around. How far the root of the scope is, or a very large number.
    fn within(
        &self,
        m: &Matcher,
        limits: &Within,
        rule: &Rule,
        id: NodeId,
        work: &Work,
    ) -> Option<u32> {
        let mut scopes: Vec<(&Option<List>, &Option<List>)> = vec![];
        for l in limits.limits() {
            match l {
                Limit::Scope(from, until) => scopes.push((from, until)),
                Limit::Container(q) => {
                    if !self.in_container(q, work) {
                        return None;
                    }
                }
                Limit::Media(_) => {}
            }
        }
        if scopes.is_empty() {
            return (m.matches(rule.selector(), id) == Ok(true)).then_some(u32::MAX);
        }
        let d = self.document;
        let line: Vec<NodeId> = std::iter::once(id)
            .chain(d.ancestors(id).filter(|n| d.element(*n).is_some()))
            .collect();
        let top = line.len().checked_sub(1)?;
        let before = m.scope.get();
        // The innermost says how far it is; the others only have to be there.
        let find = |from: &Option<List>,
                    until: &Option<List>,
                    last: bool,
                    start: usize|
         -> Option<usize> {
            (start..line.len()).find(|&n| {
                let is_root = match from {
                    Some(l) => m.matches_any(l, line[n]),
                    None => n == top,
                };
                if !is_root {
                    return false;
                }
                m.scope.set(Some(line[n]));
                let cut = until
                    .as_ref()
                    .is_some_and(|l| line[..=n].iter().any(|x| m.matches_any(l, *x)));
                !cut && (!last || m.matches(rule.selector(), id) == Ok(true))
            })
        };
        let found = find(scopes[0].0, scopes[0].1, true, 0);
        let mut ok = found;
        for (from, until) in &scopes[1..] {
            ok = ok.and_then(|n| find(from, until, false, n));
        }
        m.scope.set(before);
        ok.and(found).map(|n| n as u32)
    }

    fn in_container(&self, q: &ContainerQuery, work: &Work) -> bool {
        let mut at = work.frame.as_ref().and_then(|f| f.container.clone());
        let mut plain = None;
        if q.needs == (false, false) && q.name.is_none() {
            // `style()` alone asks the parent.
            plain = work.frame.as_ref().map(|f| (f.id, f.style.clone()));
        }
        while plain.is_none() {
            let Some(c) = at.take() else { return false };
            let l = &c.style.layout;
            let named = q.name.as_ref().is_none_or(|n| l.container_name.contains(n));
            let vertical = c.style.text.writing_mode != WritingMode::HorizontalTb;
            let has = match l.container_type {
                ContainerType::Size => (true, true),
                ContainerType::InlineSize => (!vertical, vertical),
                ContainerType::Normal => (false, false),
            };
            if named && (!q.needs.0 || has.0) && (!q.needs.1 || has.1) {
                plain = Some((c.id, c.style.clone()));
            } else {
                at = c.parent.clone();
            }
        }
        let Some((id, style)) = plain else {
            return false;
        };
        let mut context = Context::without_element(self.shared.environment, &style.font);
        context.root = self.root;
        context.vertical = style.text.writing_mode != WritingMode::HorizontalTb;
        q.matches(&Container {
            size: self.containers.get(&id).copied(),
            context,
            custom: &style.custom,
        })
    }

    fn facts(&self, m: &Matcher, work: &Work, e: &Element) -> Facts {
        let (d, s, id) = (self.document, self.state, work.id);
        let mut f = Facts::default();
        f.set(Facts::HTML, e.namespace == Namespace::Html);
        f.set(Facts::SVG, e.namespace == Namespace::Svg);
        f.set(Facts::ROOT, d.parent(id) == Some(d.root()));
        let [hover, active, focus, _] = &self.chains;
        f.set(Facts::HOVER, hover.contains(&id));
        f.set(Facts::ACTIVE, active.contains(&id));
        f.set(Facts::FOCUS_WITHIN, focus.contains(&id));
        f.set(Facts::FOCUS, s.focus == Some(id));
        f.set(Facts::VISITED, m.reveal_visited && s.visited.contains(&id));
        f.set(Facts::FULLSCREEN, s.fullscreen.contains(&id));
        f.set(Facts::PLACEHOLDER, fits(Pseudo::Placeholder, e));
        f.set(Facts::FILE, fits(Pseudo::FileSelectorButton, e));
        f.set(Facts::BACKDROP, fits(Pseudo::Backdrop, e));
        f
    }

    fn collect(
        &self,
        m: &Matcher,
        work: &Work,
        e: &Element,
        names: &Names,
        out: &mut Vec<(Level, RuleRef, u32, Option<Pseudo>)>,
    ) {
        let index = &self.rules.indexes[work.scope as usize];
        let facts = self.facts(m, work, e);
        let bloom = work.frame.as_ref().map_or(Bloom::default(), |f| f.bloom);
        let mut test = |n: u32| {
            let rule = &index.rules[n as usize];
            if !rule.may_match(&bloom) {
                return;
            }
            let at = RuleRef {
                scope: work.scope,
                rule: n,
            };
            if let Some(p) = self.try_rule(m, at, rule, work.id, work) {
                out.push((Level::of(rule.origin), at, p, rule.selector().pseudo));
            }
        };
        index.own.candidates(names, facts, &bloom, &mut test);
        index.pseudos.candidates(names, facts, &bloom, &mut test);
    }

    /// The rules that a shadow tree has for its host, or for what is put in its slots.
    fn collect_shadow(
        &self,
        reveal: bool,
        work: &Work,
        out: &mut Vec<(Level, RuleRef, u32, Option<Pseudo>)>,
    ) {
        let mut tries = vec![];
        if let Some(scope) = self.rules.scopes.get(&work.id) {
            tries.push((*scope, work.id, None));
        }
        if let Some(slot) = self.slots.get(&work.id) {
            let (scope, host) = self.scope_of(*slot);
            tries.extend(host.map(|h| (scope, h, Some(*slot))));
        }
        for (scope, host, slot) in tries {
            let index = &self.rules.indexes[scope as usize];
            let mut m = Matcher::new(self.document, Some(self.state));
            m.reveal_visited = reveal;
            m.host = Some(host);
            for n in if slot.is_some() {
                &index.slotted
            } else {
                &index.host
            } {
                let rule = &index.rules[*n as usize];
                let at = RuleRef { scope, rule: *n };
                let fits = match (slot, &rule.selector().slotted) {
                    (Some(slot), Some(l)) => {
                        let outside = &self.matchers[0];
                        self.try_rule(&m, at, rule, slot, work)
                            .filter(|_| outside.matches_any(l, work.id))
                    }
                    (None, None) => self.try_rule(&m, at, rule, work.id, work),
                    _ => None,
                };
                if let Some(p) = fits {
                    out.push((Level::Shadow, at, p, rule.selector().pseudo));
                }
            }
        }
    }

    /// The rules of outside for something with `part` in a shadow tree.
    fn collect_parts(
        &self,
        reveal: bool,
        work: &Work,
        out: &mut Vec<(Level, RuleRef, u32, Option<Pseudo>)>,
    ) {
        let Some(inside) = work.host else { return };
        let (scope, host) = self.scope_of(inside);
        let index = &self.rules.indexes[scope as usize];
        if index.parts.is_empty() {
            return;
        }
        let mut m = Matcher::new(self.document, Some(self.state));
        m.reveal_visited = reveal;
        m.host = host;
        for n in &index.parts {
            let rule = &index.rules[*n as usize];
            let at = RuleRef { scope, rule: *n };
            let Some(part) = &rule.selector().part else {
                continue;
            };
            if m.is_part(part, work.id)
                && let Some(p) = self.try_rule(&m, at, rule, inside, work)
            {
                out.push((Level::Part, at, p, rule.selector().pseudo));
            }
        }
    }

    fn find(&mut self, work: &Work, e: &Element, names: &Names, kept: &mut Kept) -> Arc<Matched> {
        let (own, pseudos) = self.match_rules(work, e, names, false);
        let read = |map: &mut HashMap<Box<str>, Arc<Read>>,
                    text: &str,
                    f: &dyn Fn(&str) -> Declarations| {
            if let Some(r) = map.get(text) {
                return Some(r.clone());
            }
            let declarations = f(text);
            let r = Arc::new(Read {
                traits: Traits::of(&declarations),
                declarations,
            });
            map.insert(text.into(), r.clone());
            Some(r)
        };
        let quirks = self.quirks;
        let inline = e
            .attribute("style")
            .filter(|t| !t.trim().is_empty())
            .and_then(|t| {
                read(&mut kept.inline, t, &|t| {
                    Declarations::parse_with(t, quirks)
                })
            });
        let hints = hints::text(self.document, work.id, e, self.shared.environment);
        let hints = if hints.is_empty() {
            None
        } else {
            read(&mut kept.hints, &hints, &|t| hints::read(t, quirks))
        };
        let at = |r: &Option<Arc<Read>>| r.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize);
        let key = (own, pseudos, at(&inline), at(&hints));
        if let Some(m) = kept.matched.get(&key) {
            return m.clone();
        }
        let m = Arc::new(Matched {
            own: key.0.clone(),
            pseudos: key.1.clone(),
            inline,
            hints,
        });
        kept.matched.insert(key, m.clone());
        m
    }

    #[allow(clippy::type_complexity)]
    fn match_rules(
        &self,
        work: &Work,
        e: &Element,
        names: &Names,
        reveal: bool,
    ) -> (Box<[RuleRef]>, Box<[(Pseudo, Box<[RuleRef]>)]>) {
        let mut found = vec![];
        let special;
        // The one of the document remembers what it has counted.
        let m = if reveal || work.host.is_some() {
            let mut m = Matcher::new(self.document, Some(self.state));
            m.reveal_visited = reveal;
            m.host = work.host;
            special = m;
            &special
        } else {
            &self.matchers[0]
        };
        self.collect(m, work, e, names, &mut found);
        if !self.rules.scopes.is_empty() {
            self.collect_shadow(reveal, work, &mut found);
        }
        if work.host.is_some() && e.attribute("part").is_some() {
            self.collect_parts(reveal, work, &mut found);
        }
        found.retain(|f| f.3.is_none_or(|p| fits(p, e)));
        let strength = |r: &RuleRef| {
            let rule = &self.rules.indexes[r.scope as usize].rules[r.rule as usize];
            (rule.layer, rule.specificity)
        };
        if found.iter().any(|f| f.2 != u32::MAX) {
            // The nearest scope wins, before the order.
            found.sort_by_key(|f| (f.3, f.0, strength(&f.1), std::cmp::Reverse(f.2), f.1.rule));
        } else {
            found.sort_by_key(|f| (f.3, f.0, f.1.rule));
        }
        found.dedup_by_key(|f| (f.1, f.3));
        let own = found
            .iter()
            .filter(|f| f.3.is_none())
            .map(|f| f.1)
            .collect();
        let mut pseudos: Vec<(Pseudo, Box<[RuleRef]>)> = vec![];
        for group in found.chunk_by(|a, b| a.3 == b.3) {
            if let Some(p) = group[0].3 {
                pseudos.push((p, group.iter().map(|f| f.1).collect()));
            }
        }
        (own, pseudos.into())
    }

    fn blocks<'m>(&self, rules: &[RuleRef], matched: Option<&'m Matched>) -> Vec<Block<'m>>
    where
        'a: 'm,
    {
        let mut out: Vec<Block<'m>> = Vec::with_capacity(rules.len() + 2);
        let all: &'a Rules = self.rules;
        let attribute = |r: &'m Arc<Read>, level| Block {
            declarations: &r.declarations,
            traits: r.traits,
            level,
            layer: u32::MAX,
        };
        let hints = matched
            .and_then(|m| m.hints.as_ref())
            .map(|r| attribute(r, Level::Hints));
        let mut hints = hints.into_iter();
        let inline = matched
            .and_then(|m| m.inline.as_ref())
            .map(|r| attribute(r, Level::Inline));
        let mut inline = inline.into_iter();
        for r in rules {
            let rule = &all.indexes[r.scope as usize].rules[r.rule as usize];
            let mut level = Level::of(rule.origin);
            if rule.selector().slotted.is_some() || is_host(rule) {
                level = Level::Shadow;
            }
            if level > Level::Hints {
                out.extend(hints.by_ref());
            }
            if rule.selector().part.is_some() {
                level = Level::Part;
                out.extend(inline.by_ref());
            }
            out.push(Block {
                declarations: &rule.block,
                traits: rule.traits,
                level,
                layer: rule.layer,
            });
        }
        out.extend(hints);
        out.extend(inline);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn style(
        &mut self,
        work: &Work,
        e: &Element,
        matched: &Arc<Matched>,
        pseudo: Option<(Pseudo, &Arc<ComputedStyle>)>,
        visited: bool,
        kept: &mut Kept,
        names: &Names,
    ) -> (Arc<ComputedStyle>, Uses) {
        let frame = work.frame.as_ref();
        let parent = pseudo.map(|p| p.1).or_else(|| frame.map(|f| &f.style));
        let header = pseudo.is_none() && e.name == "th";
        let blockify = match pseudo {
            Some((_, s)) => s.layout.display.is_flex_or_grid(),
            None => frame.is_some_and(|f| f.blockify),
        };
        let container = frame.and_then(|f| f.container.as_ref());
        let container_id = container.map(|c| c.id);
        let key = parent.map(|p| ReuseKey {
            matched: Arc::as_ptr(matched) as usize,
            groups: [
                Arc::as_ptr(&p.font) as usize,
                Arc::as_ptr(&p.text) as usize,
                Arc::as_ptr(&p.svg) as usize,
                Arc::as_ptr(&p.custom) as usize,
                p.visited.as_ref().map_or(0, |v| Arc::as_ptr(v) as usize),
            ],
            pseudo: pseudo.map(|p| p.0),
            blockify,
            visited,
            header,
        });
        if let Some(r) = key.as_ref().and_then(|k| self.reusable.get(k)) {
            let same_parent = r
                .parent
                .as_ref()
                .zip(parent)
                .is_some_and(|(a, b)| Arc::ptr_eq(a, b));
            if (!r.uses.parent || same_parent) && (!r.uses.container || r.container == container_id)
            {
                return (r.style.clone(), r.uses);
            }
        }
        let rules: &[RuleRef] = match pseudo {
            Some((p, _)) => matched
                .pseudos
                .iter()
                .find(|x| x.0 == p)
                .map_or(&[], |x| &x.1),
            None => &matched.own,
        };
        let mut place = Place {
            parent: parent.map(|p| &**p),
            root: self.root,
            container: self.container_sizes(container),
            blockify,
            is_header_cell: header,
        };
        let from = if pseudo.is_none() {
            Some(&**matched)
        } else {
            None
        };
        let blocks = self.blocks(rules, from);
        let (mut style, mut uses) = compute(&blocks, &place, &self.shared);
        drop(blocks);
        let parent_visited = parent.is_some_and(|p| p.visited.is_some());
        if visited && (parent_visited || self.rules.indexes.iter().any(|i| i.sees_visited)) {
            // As if everybody could see that the link is visited; only the colors are kept.
            let revealed = parent.map(|p| as_visited(p));
            place.parent = revealed.as_ref();
            let (own, pseudos) = self.match_rules(work, e, names, true);
            let rules: &[RuleRef] = match pseudo {
                Some((p, _)) => pseudos.iter().find(|x| x.0 == p).map_or(&[], |x| &x.1),
                None => &own,
            };
            let (seen, _) = compute(&self.blocks(rules, from), &place, &self.shared);
            style.visited = Some(Arc::new(visited_colors(&seen)));
            uses.parent = true;
        }
        let _ = kept;
        self.groups.share(&mut style);
        let style = Arc::new(style);
        if let Some(key) = key {
            let r = Reusable {
                style: style.clone(),
                uses,
                parent: parent.cloned(),
                container: container_id,
                _matched: matched.clone(),
            };
            self.reusable.insert(key, r);
        }
        (style, uses)
    }

    /// For `cqw` and `cqh`: in each axis, the nearest one that has a size in it.
    fn container_sizes(&self, nearest: Option<&Rc<Nearest>>) -> (Option<f32>, Option<f32>) {
        let mut out = (None, None);
        let mut at = nearest.cloned();
        while let Some(c) = at {
            let vertical = c.style.text.writing_mode != WritingMode::HorizontalTb;
            let has = match c.style.layout.container_type {
                ContainerType::Size => (true, true),
                ContainerType::InlineSize => (!vertical, vertical),
                ContainerType::Normal => (false, false),
            };
            if let Some((w, h)) = self.containers.get(&c.id) {
                if has.0 {
                    out.0 = out.0.or(Some(*w));
                }
                if has.1 {
                    out.1 = out.1.or(Some(*h));
                }
            }
            if out.0.is_some() && out.1.is_some() {
                break;
            }
            at = c.parent.clone();
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn pseudos(
        &mut self,
        work: &Work,
        e: &Element,
        matched: &Arc<Matched>,
        style: &Arc<ComputedStyle>,
        visited: bool,
        kept: &mut Kept,
        names: &Names,
    ) -> Vec<(Pseudo, Arc<ComputedStyle>)> {
        let mut out = vec![];
        if style.layout.display == Display::None {
            return out;
        }
        for (p, _) in &matched.pseudos {
            if *p == Pseudo::Marker && !style.layout.display.is_list_item() {
                continue;
            }
            let (s, _) = self.style(work, e, matched, Some((*p, style)), visited, kept, names);
            out.push((*p, s));
        }
        out
    }
}

fn is_host(rule: &Rule) -> bool {
    let first = rule.selector().parts.first();
    first.is_some_and(|p| {
        p.simples
            .iter()
            .any(|s| matches!(s, crate::selectors::Simple::Host(_)))
    })
}

fn has_drawings(d: &Document, id: NodeId) -> bool {
    d.subtree(id).any(|n| {
        d.element(n)
            .is_some_and(|e| e.namespace == lb_dom::Namespace::Svg)
    })
}

fn is_link(e: &Element) -> bool {
    matches!(&*e.name, "a" | "area")
        && (e.attribute("href").is_some() || e.attribute("xlink:href").is_some())
}

/// Only some elements have these.
fn fits(p: Pseudo, e: &Element) -> bool {
    match p {
        Pseudo::Placeholder => matches!(&*e.name, "input" | "textarea"),
        Pseudo::FileSelectorButton => {
            e.name == "input"
                && e.attribute("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("file"))
        }
        Pseudo::Backdrop => e.name == "dialog" || e.attribute("popover").is_some(),
        Pseudo::Before | Pseudo::After => !matches!(
            &*e.name,
            "br" | "img"
                | "input"
                | "textarea"
                | "select"
                | "iframe"
                | "video"
                | "canvas"
                | "embed"
        ),
        _ => true,
    }
}

/// If those below would get something else.
fn inherits_differently(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    a.font != b.font
        || a.text != b.text
        || a.svg != b.svg
        || a.custom != b.custom
        || a.visited != b.visited
        || a.layout.display != b.layout.display
}

impl ComputedStyle {
    /// The one of something inside without any rule.
    pub fn inherited(&self) -> Self {
        Self {
            font: self.font.clone(),
            text: self.text.clone(),
            svg: self.svg.clone(),
            custom: self.custom.clone(),
            ..Self::default()
        }
    }

    /// What has to be done again if a box goes from this style to that one.
    pub fn damage(&self, to: &Self) -> Damage {
        damage_between(self, to)
    }
}

fn damage_between(a: &ComputedStyle, b: &ComputedStyle) -> Damage {
    let (x, y) = (&*a.layout, &*b.layout);
    let boxes = x.display != y.display
        || x.position != y.position
        || x.float != y.float
        || x.inline_before != y.inline_before
        || x.content_visibility != y.content_visibility
        || x.contain != y.contain
        || x.columns != y.columns
        || x.appearance != y.appearance
        || a.content.content != b.content.content
        || a.content.counter_increment != b.content.counter_increment
        || a.content.counter_reset != b.content.counter_reset
        || a.content.counter_set != b.content.counter_set;
    if boxes || a.is_transformed() != b.is_transformed() {
        return Damage::Boxes;
    }
    if a.text != b.text {
        let (x, y) = (&*a.text, &*b.text);
        let boxes = x.list_type != y.list_type
            || x.list_position != y.list_position
            || x.list_image != y.list_image
            || x.quotes != y.quotes
            || x.direction != y.direction
            || x.writing_mode != y.writing_mode
            || x.white_space != y.white_space
            || x.transform != y.transform;
        if boxes {
            return Damage::Boxes;
        }
        // Whatever only changes what is painted.
        let mut z = x.clone();
        z.color = y.color.clone();
        z.dark = y.dark;
        z.color_scheme = y.color_scheme.clone();
        z.shadow = y.shadow.clone();
        z.emphasis_color = y.emphasis_color.clone();
        z.fill_color = y.fill_color.clone();
        z.stroke_color = y.stroke_color.clone();
        z.pointer_events = y.pointer_events;
        z.cursor = y.cursor.clone();
        z.caret_color = y.caret_color.clone();
        z.accent_color = y.accent_color.clone();
        z.scrollbar_color = y.scrollbar_color.clone();
        z.underline_offset = y.underline_offset.clone();
        z.underline_position = y.underline_position;
        z.skip_ink = y.skip_ink;
        z.image_rendering = y.image_rendering;
        if x.visibility != crate::style::Visibility::Collapse
            && y.visibility != crate::style::Visibility::Collapse
        {
            z.visibility = y.visibility;
        }
        if z != *y {
            return Damage::Layout;
        }
    }
    let layout = a.font != b.font
        || a.layout != b.layout
        || a.flex != b.flex
        || a.grid != b.grid
        || a.shape != b.shape
        || a.border.width != b.border.width;
    if layout {
        Damage::Layout
    } else {
        Damage::Paint
    }
}
