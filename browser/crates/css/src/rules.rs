//! All the rules of a page in one table, ready to find those of an element without going through them all.
use crate::counters::CounterStyles;
use crate::custom::PropertyRule;
use crate::declaration::{Declarations, Property};
use crate::engine::{Environment, Pseudo};
use crate::selectors::{Combinator, Complex, Compound, List, PseudoClass, Simple, hash};
use crate::sheet::{Keyframes, Kind, Limit, Origin, Stylesheet, Within};
use crate::style::Atom;
use lb_dom::Namespace;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

/// For keys that are already a hash, or almost.
#[derive(Default)]
pub(crate) struct Quick(u64);
impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(u64::from(v));
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(23) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 ^= self.0 >> 29;
    }
}
pub(crate) type QuickMap<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

/// What a list of declarations has inside, to not look at it when there is nothing of interest.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Traits {
    pub normal: bool,
    pub important: bool,
    pub custom: bool,
    /// Something that has to know the direction of the text, or that says it.
    pub logical: bool,
}

impl Traits {
    pub fn of(d: &Declarations) -> Self {
        let mut t = Self::default();
        for d in &d.items {
            t.important |= d.important;
            t.normal |= !d.important;
            match &d.property {
                Property::Custom(_) => t.custom = true,
                Property::Logical(_) => t.logical = true,
                Property::Longhand(_) => {}
            }
        }
        t
    }
}

pub(crate) struct Rule {
    list: Arc<List>,
    place: u32,
    pub block: Arc<Declarations>,
    pub traits: Traits,
    pub limits: Option<Arc<Within>>,
    pub origin: Origin,
    /// Larger is stronger. Without a layer, the largest.
    pub layer: u32,
    pub specificity: u32,
    order: u32,
    /// What some ancestor has to have, or it is not worth trying.
    needs: [u32; 4],
}

impl Rule {
    pub fn selector(&self) -> &Complex {
        &self.list.0[self.place as usize]
    }
    pub fn may_match(&self, ancestors: &Bloom) -> bool {
        self.needs.iter().all(|h| *h == 0 || ancestors.has(*h))
    }
}

/// What the ancestors of an element have, with some false positives.
#[derive(Clone, Copy, Default)]
pub(crate) struct Bloom([u64; 8]);

impl Bloom {
    pub fn add(&mut self, h: u32) {
        self.0[(h >> 6 & 7) as usize] |= 1 << (h & 63);
        self.0[(h >> 15 & 7) as usize] |= 1 << (h >> 9 & 63);
    }
    fn has(&self, h: u32) -> bool {
        self.0[(h >> 6 & 7) as usize] >> (h & 63) & 1 == 1
            && self.0[(h >> 15 & 7) as usize] >> (h >> 9 & 63) & 1 == 1
    }
}

/// Places in `Index::rules`, by what the element has to have.
#[derive(Default)]
pub(crate) struct Buckets {
    ids: QuickMap<u32, Vec<Candidate>>,
    classes: QuickMap<u32, Vec<Candidate>>,
    tags: QuickMap<u32, Vec<Candidate>>,
    attributes: QuickMap<u32, Vec<Candidate>>,
    rest: Vec<Candidate>,
}

/// A rule, with the first thing it needs of the ancestors at hand: most are discarded without looking at the rule.
#[derive(Clone, Copy, PartialEq)]
struct Candidate {
    rule: u32,
    need: u32,
    wants: Facts,
}

/// What few elements have and many rules ask for.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Facts(u16);

impl Facts {
    pub const HTML: u16 = 1;
    pub const SVG: u16 = 1 << 1;
    pub const ROOT: u16 = 1 << 2;
    pub const HOVER: u16 = 1 << 3;
    pub const ACTIVE: u16 = 1 << 4;
    pub const FOCUS: u16 = 1 << 5;
    pub const FOCUS_WITHIN: u16 = 1 << 6;
    pub const VISITED: u16 = 1 << 7;
    pub const FULLSCREEN: u16 = 1 << 8;
    /// It can have that pseudo-element.
    pub const PLACEHOLDER: u16 = 1 << 9;
    pub const FILE: u16 = 1 << 10;
    pub const BACKDROP: u16 = 1 << 11;

    pub fn set(&mut self, what: u16, yes: bool) {
        if yes {
            self.0 |= what;
        }
    }

    /// What an element has to have for this rule to be worth trying.
    fn wanted(c: &Complex) -> Self {
        let mut out = Self::default();
        for s in c.parts.first().iter().flat_map(|p| &p.simples) {
            out.0 |= match s {
                Simple::Namespace(Some(Namespace::Html)) => Self::HTML,
                Simple::Namespace(Some(Namespace::Svg)) => Self::SVG,
                Simple::State(s) => match s {
                    PseudoClass::Root => Self::ROOT,
                    PseudoClass::Hover => Self::HOVER,
                    PseudoClass::Active => Self::ACTIVE,
                    PseudoClass::Focus | PseudoClass::FocusVisible => Self::FOCUS,
                    PseudoClass::FocusWithin => Self::FOCUS_WITHIN,
                    PseudoClass::Visited => Self::VISITED,
                    PseudoClass::Fullscreen => Self::FULLSCREEN,
                    _ => 0,
                },
                _ => 0,
            };
        }
        out.0 |= match c.pseudo {
            Some(Pseudo::Placeholder) => Self::PLACEHOLDER,
            Some(Pseudo::FileSelectorButton) => Self::FILE,
            Some(Pseudo::Backdrop) => Self::BACKDROP,
            _ => 0,
        };
        out
    }
}

/// The names an element can be found by. Their hashes do not tell upper case.
#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct Names {
    pub tag: u32,
    pub id: u32,
    pub classes: Vec<u32>,
    pub attributes: Vec<u32>,
}

impl Buckets {
    fn add(&mut self, key: &Key, new: Candidate) {
        let list = match key {
            Key::Id(h) => self.ids.entry(*h).or_default(),
            Key::Class(h) => self.classes.entry(*h).or_default(),
            Key::Tag(h) => self.tags.entry(*h).or_default(),
            Key::Attribute(h) => self.attributes.entry(*h).or_default(),
            Key::Any => &mut self.rest,
        };
        if list.last().is_none_or(|c| c.rule != new.rule) {
            list.push(new);
        }
    }

    pub fn candidates(&self, n: &Names, facts: Facts, ancestors: &Bloom, mut f: impl FnMut(u32)) {
        let mut list = |l: &[Candidate]| {
            for c in l {
                if c.wants.0 & !facts.0 == 0 && (c.need == 0 || ancestors.has(c.need)) {
                    f(c.rule);
                }
            }
        };
        let mut all = |m: &QuickMap<u32, Vec<Candidate>>, h: u32| {
            if let Some(l) = m.get(&h) {
                list(l);
            }
        };
        if n.id != 0 {
            all(&self.ids, n.id);
        }
        n.classes.iter().for_each(|c| all(&self.classes, *c));
        all(&self.tags, n.tag);
        if !self.attributes.is_empty() {
            n.attributes.iter().for_each(|a| all(&self.attributes, *a));
        }
        list(&self.rest);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Key {
    Id(u32),
    Class(u32),
    Tag(u32),
    Attribute(u32),
    Any,
}

/// Which elements can match differently when something changes in one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reach {
    pub itself: bool,
    pub descendants: bool,
    pub siblings: bool,
    pub siblings_descendants: bool,
    /// Because of `:has()` and the like, there is no telling where.
    pub everywhere: bool,
    /// What it is inside of, because of a `:has()` there, and what is before all that.
    pub around: bool,
    pub before: bool,
    /// What those that are not itself have to have.
    near: Targets,
    /// And those that are around, and those that can be everywhere.
    outer: Targets,
    far: Targets,
}

/// One of these names, or whatever.
#[derive(Clone, Debug, Default)]
struct Targets {
    names: Vec<u32>,
    any: bool,
}

impl Targets {
    fn add(&mut self, name: u32) {
        self.any |= name == 0;
        if !self.any && !self.names.contains(&name) {
            self.names.push(name);
            self.any = self.names.len() > MAX_TARGETS;
        }
    }
    /// The features are as `update` keeps them: `[tag, id, classes, class…, attribute, value…]`.
    fn fit(&self, features: &[u32]) -> bool {
        let (names, attributes) = features.split_at(3 + features[2] as usize);
        self.any
            || self.names.iter().any(|t| {
                names[..2].contains(t)
                    || names[3..].contains(t)
                    || attributes.iter().step_by(2).any(|a| a == t)
            })
    }
}

const MAX_TARGETS: usize = 48;

impl Reach {
    pub fn anything() -> Self {
        Self {
            near: Targets {
                any: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    pub fn is_target(&self, features: &[u32]) -> bool {
        self.near.fit(features)
    }
    pub fn is_outer_target(&self, features: &[u32]) -> bool {
        self.outer.fit(features)
    }
    pub fn is_far_target(&self, features: &[u32]) -> bool {
        self.far.fit(features)
    }
    fn add(&mut self, path: Path, targets: &[u32]) {
        let to = match path {
            Path::Itself => {
                self.itself = true;
                return;
            }
            Path::Descendants => {
                self.descendants = true;
                &mut self.near
            }
            Path::Siblings => {
                self.siblings = true;
                &mut self.near
            }
            Path::SiblingsDescendants => {
                self.siblings_descendants = true;
                &mut self.near
            }
            Path::Around => {
                self.around = true;
                &mut self.outer
            }
            Path::Before => {
                self.before = true;
                &mut self.outer
            }
            Path::Everywhere => {
                self.everywhere = true;
                &mut self.far
            }
        };
        targets.iter().for_each(|t| to.add(*t));
    }
    /// The near targets of them all. `None` if there are not any.
    pub fn of_all(all: &[&Self]) -> Option<Self> {
        let mut out = Self::default();
        for r in all {
            r.near.names.iter().for_each(|n| out.near.add(*n));
            out.near.any |= r.near.any;
        }
        (!all.is_empty()).then_some(out)
    }
}

/// Names for what changes, besides classes, ids and tags, that go with their own hash.
pub(crate) fn attribute_key(name: &str) -> u32 {
    hash(name) ^ 0x5bd1_e995
}
pub(crate) fn state_key(s: PseudoClass) -> u32 {
    hash(s.keyword()) ^ 0xa5a5_1e37
}
/// That of `:state(name)`.
pub(crate) fn custom_key(name: u32) -> u32 {
    name ^ 0x5a5a_c37d
}
/// The children of an element are others.
pub(crate) const CHILDREN: u32 = 1;
/// Whether an element is empty.
pub(crate) const EMPTINESS: u32 = 2;
/// An attribute that some pseudo-class looks at.
pub(crate) const ANY_ATTRIBUTE_STATE: u32 = 3;
/// What `:dir()` and `:lang()` look at.
pub(crate) const DIRECTION: u32 = 5;
pub(crate) const LANGUAGE: u32 = 6;
/// Something, whatever it is, under what `:has()` looks at.
pub(crate) const HAS: u32 = 4;

/// How far one part is from what the selector chooses.
#[derive(Clone, Copy, PartialEq)]
enum Path {
    Itself,
    Descendants,
    Siblings,
    SiblingsDescendants,
    /// Inside of the `:has()` of what the selector chooses.
    Around,
    /// The same, with `+` or `~` in it.
    Before,
    Everywhere,
}

impl Path {
    /// For what also changes in all that hangs from an element.
    fn below(self) -> Self {
        match self {
            Self::Around | Self::Before => Self::Everywhere,
            p => join(Self::Descendants, p),
        }
    }
    fn through(self, c: Option<Combinator>) -> Self {
        match (c, self) {
            (Some(Combinator::Next | Combinator::Later), Self::Itself) => Self::Siblings,
            (Some(Combinator::Child | Combinator::Descendant), Self::Itself) => Self::Descendants,
            (Some(Combinator::Child | Combinator::Descendant), Self::Siblings) => {
                Self::SiblingsDescendants
            }
            (_, p) => p,
        }
    }
}

#[derive(Default)]
pub(crate) struct Index {
    pub rules: Vec<Rule>,
    pub own: Buckets,
    pub pseudos: Buckets,
    /// `:host`: they are tried on the element the shadow tree hangs from.
    pub host: Vec<u32>,
    pub slotted: Vec<u32>,
    /// `::part()`: they are tried on what has a `part` in the shadow trees of here.
    pub parts: Vec<u32>,
    pub reaches: QuickMap<u32, Reach>,
    /// Some rule tells visited links apart.
    pub sees_visited: bool,
    pub has_containers: bool,
    pub keyframes: HashMap<Atom, Arc<Keyframes>>,
    pub registered: HashMap<Atom, Arc<PropertyRule>>,
    pub counters: CounterStyles,
}

struct Found {
    rule: Rule,
    /// `None`: outside of any.
    layer_name: Option<Atom>,
}

impl Index {
    pub fn new(sheets: &[&Arc<Stylesheet>], environment: &Environment) -> Self {
        let mut index = Self::default();
        let mut found: Vec<Found> = vec![];
        // Each layer with those it is inside of, in the order they appear.
        let mut layers: HashMap<Atom, u32> = HashMap::new();
        // `@keyframes`, `@property` and `@counter-style`, that also obey the layers.
        let mut named: Vec<(Origin, Option<Atom>, Kind)> = vec![];
        for sheet in sheets {
            sheet.visit(environment, &mut |item, layer| {
                if let Some(l) = &layer {
                    add_layer(l, &mut layers);
                }
                match &item.kind {
                    Kind::Style(list, block) => {
                        let traits = Traits::of(block);
                        let limits = item.within.as_ref().filter(|w| w.limits().next().is_some());
                        index.has_containers |= limits
                            .is_some_and(|l| l.limits().any(|l| matches!(l, Limit::Container(_))));
                        for (n, c) in list.0.iter().enumerate() {
                            found.push(Found {
                                layer_name: layer.clone(),
                                rule: Rule {
                                    list: list.clone(),
                                    place: n as u32,
                                    block: block.clone(),
                                    traits,
                                    limits: limits.cloned(),
                                    origin: sheet.origin,
                                    layer: u32::MAX,
                                    specificity: c.specificity,
                                    order: found.len() as u32,
                                    needs: needs(c),
                                },
                            });
                        }
                    }
                    kind @ (Kind::Keyframes(_) | Kind::Property(_) | Kind::CounterStyle(_)) => {
                        named.push((sheet.origin, layer.clone(), kind.clone()));
                    }
                    Kind::Layer | Kind::Import(_) | Kind::FontFace(_) => {}
                }
            });
        }
        // `a` is stronger than `a.b`, and what goes later is stronger than what goes before.
        let mut order: Vec<(Vec<u32>, &Atom)> =
            layers.keys().map(|l| (layer_path(l, &layers), l)).collect();
        order.sort();
        let order: HashMap<&Atom, u32> = order
            .iter()
            .enumerate()
            .map(|(n, l)| (l.1, n as u32))
            .collect();
        named.sort_by_key(|n| {
            (
                n.0,
                n.1.as_ref()
                    .and_then(|l| order.get(l))
                    .copied()
                    .unwrap_or(u32::MAX),
            )
        });
        for (_, _, kind) in named {
            match kind {
                Kind::Keyframes(k) => drop(index.keyframes.insert(k.name.clone(), k)),
                Kind::Property(p) => drop(index.registered.insert(p.name.clone(), p)),
                Kind::CounterStyle(c) => drop(index.counters.own.insert(c.name.clone(), c)),
                _ => {}
            }
        }
        for f in &mut found {
            if let Some(n) = f.layer_name.as_ref().and_then(|l| order.get(l)) {
                f.rule.layer = *n;
            }
        }
        index.rules = found.into_iter().map(|f| f.rule).collect();
        index
            .rules
            .sort_by_key(|r| (r.origin, r.layer, r.specificity, r.order));
        for n in 0..index.rules.len() {
            index.sort_out(n);
        }
        index
    }

    /// From here on the place of a rule says how strong it is, at least among normal declarations.
    fn sort_out(&mut self, n: usize) {
        let (list, place) = (self.rules[n].list.clone(), self.rules[n].place as usize);
        let c = &list.0[place];
        let Some(last) = c.parts.first() else { return };
        let place = n as u32;
        let mut keys = keys(last, 0);
        if keys.len() > 16 {
            keys = vec![Key::Any];
        }
        if last.simples.iter().any(|s| matches!(s, Simple::Never(..))) {
            return;
        }
        if c.slotted.is_some() {
            self.slotted.push(place);
        } else if c.part.is_some() {
            self.parts.push(place);
        } else if last.simples.iter().any(|s| matches!(s, Simple::Host(_))) {
            self.host.push(place);
        } else {
            let to = if c.pseudo.is_some() {
                &mut self.pseudos
            } else {
                &mut self.own
            };
            let new = Candidate {
                rule: place,
                need: self.rules[n].needs[0],
                wants: Facts::wanted(c),
            };
            keys.iter().for_each(|k| to.add(k, new));
        }
        let targets: Vec<u32> = if c.slotted.is_some() || c.part.is_some() {
            vec![0]
        } else {
            keys.iter().map(hash_of).collect()
        };
        self.reach(
            c,
            if c.part.is_some() {
                Path::Everywhere
            } else {
                Path::Itself
            },
            &targets,
            0,
        );
        if let Some(limits) = self.rules[n].limits.clone() {
            for l in limits.limits() {
                if let Limit::Scope(from, until) = l {
                    for l in [from, until].into_iter().flatten() {
                        for c in &l.0 {
                            self.reach(c, Path::Itself, &targets, 0);
                            self.reach(c, Path::Descendants, &targets, 0);
                        }
                    }
                }
            }
        }
    }

    fn reach(&mut self, c: &Complex, from: Path, targets: &[u32], depth: u32) {
        if depth > 40 {
            return;
        }
        // The parts go from right to left: each one is further.
        let mut steps: Vec<Option<Combinator>> = vec![];
        for part in &c.parts {
            // From this part to the right end, and then what there was outside.
            let mut path = Path::Itself;
            for s in steps.iter().rev() {
                path = path.through(*s);
            }
            let path = join(path, from);
            for s in &part.simples {
                self.reach_of(s, path, targets, depth);
            }
            // Longer than this, it is not worth telling apart.
            if steps.len() < 64 {
                steps.push(part.combinator);
            }
        }
        if let Some(l) = &c.slotted {
            l.0.iter()
                .for_each(|c| self.reach(c, from, targets, depth + 1));
        }
        if let Some(p) = &c.part {
            p.simples
                .iter()
                .for_each(|s| self.reach_of(s, Path::Itself, targets, depth));
        }
    }

    fn reach_of(&mut self, s: &Simple, path: Path, targets: &[u32], depth: u32) {
        let mut add =
            |key: u32, path: Path| self.reaches.entry(key).or_default().add(path, targets);
        match s {
            Simple::Id(_, h) | Simple::Class(_, h) => add(*h, path),
            Simple::Attribute(a) => add(attribute_key(&a.name), path),
            Simple::State(p) => {
                use PseudoClass::*;
                match p {
                    Root | Scope => {}
                    Empty => add(EMPTINESS, path),
                    Visited | Link => self.sees_visited = true,
                    _ => {
                        add(state_key(*p), path);
                        add(ANY_ATTRIBUTE_STATE, path);
                        add(ANY_ATTRIBUTE_STATE, path.below());
                    }
                }
                if matches!(p, Link | AnyLink) {
                    self.reaches.entry(attribute_key("href")).or_default();
                    self.reach_of(&href(), path, targets, depth);
                }
            }
            Simple::Custom(_, h) => add(custom_key(*h), path),
            Simple::Lang(_) => {
                add(LANGUAGE, path);
                add(LANGUAGE, path.below());
            }
            Simple::Dir(_) => {
                add(DIRECTION, path);
                add(DIRECTION, path.below());
            }
            Simple::Nth(n) => {
                // All the siblings are looked at again: it can depend on those after it.
                add(CHILDREN, path);
                if let Some(l) = &n.of {
                    l.0.iter()
                        .for_each(|c| self.reach(c, Path::Everywhere, targets, depth + 1));
                }
            }
            Simple::Is(l) | Simple::Where(l) | Simple::Not(l) | Simple::Parent(l) => {
                for c in &l.0 {
                    // What this looks at can be out of what `:has()` does.
                    let path = match path {
                        Path::Around | Path::Before if c.parts.len() > 1 => Path::Everywhere,
                        p => p,
                    };
                    self.reach(c, path, targets, depth + 1);
                }
            }
            Simple::Host(l) => {
                if let Some(l) = l {
                    l.0.iter()
                        .for_each(|c| self.reach(c, path, targets, depth + 1));
                }
            }
            Simple::Has(l) => {
                for c in &l.0 {
                    let beside = |p: &Compound| {
                        matches!(p.combinator, Some(Combinator::Next | Combinator::Later))
                    };
                    let path = match path {
                        Path::Itself if c.parts.iter().any(beside) => Path::Before,
                        Path::Itself => Path::Around,
                        _ => Path::Everywhere,
                    };
                    self.reaches.entry(HAS).or_default().add(path, targets);
                    self.reach(c, path, targets, depth + 1);
                }
            }
            Simple::Tag { .. } | Simple::Namespace(_) | Simple::Heading(_) | Simple::Never(..) => {}
        }
    }

    /// Whether some rule could notice that the children of an element are others.
    pub fn sees_children(&self) -> bool {
        self.reaches.contains_key(&CHILDREN)
            || self
                .reaches
                .values()
                .any(|r| r.siblings || r.siblings_descendants)
    }

    pub fn reach_named(&self, key: u32) -> Option<&Reach> {
        self.reaches.get(&key)
    }
}

fn href() -> Simple {
    Simple::Attribute(Box::new(crate::selectors::Attribute {
        name: "href".into(),
        exact: "href".into(),
        operator: crate::selectors::Operator::Exists,
        value: "".into(),
        ignore_case: None,
        any_namespace: false,
    }))
}

fn join(inner: Path, outer: Path) -> Path {
    match (inner, outer) {
        (Path::Everywhere, _) | (_, Path::Everywhere) => Path::Everywhere,
        (Path::Before, _) | (_, Path::Before) => Path::Before,
        (Path::Around, _) | (_, Path::Around) => Path::Around,
        (p, Path::Itself) | (Path::Itself, p) => p,
        (Path::Descendants, _) => Path::Descendants,
        (Path::Siblings, Path::Siblings) => Path::Siblings,
        (Path::Siblings, _) | (Path::SiblingsDescendants, _) => Path::SiblingsDescendants,
    }
}

fn hash_of(k: &Key) -> u32 {
    match k {
        Key::Id(h) | Key::Class(h) | Key::Tag(h) | Key::Attribute(h) => *h,
        Key::Any => 0,
    }
}

/// By what the elements of this part can be found: one of these.
fn keys(part: &Compound, depth: u32) -> Vec<Key> {
    let best = part.simples.iter().filter_map(|s| match s {
        Simple::Id(_, h) => Some((0, Key::Id(*h))),
        Simple::Class(_, h) => Some((1, Key::Class(*h))),
        Simple::Tag { hash, .. } => Some((3, Key::Tag(*hash))),
        Simple::Attribute(a) if !a.any_namespace && a.name == a.exact => {
            Some((4, Key::Attribute(hash(&a.name))))
        }
        _ => None,
    });
    let best = best.min_by_key(|b| b.0);
    if let Some((n, k)) = best
        && n < 4
    {
        return vec![k];
    }
    // `:is(.a, .b)`, and also the rule that this one is inside of.
    let inside = part.simples.iter().filter_map(|s| match s {
        Simple::Is(l) | Simple::Where(l) | Simple::Parent(l) if depth < 8 && l.0.len() <= 16 => {
            let all: Vec<Key> =
                l.0.iter()
                    .filter_map(|c| c.parts.first())
                    .flat_map(|p| keys(p, depth + 1))
                    .collect();
            (!all.contains(&Key::Any) && all.len() <= 16).then_some(all)
        }
        _ => None,
    });
    inside
        .min_by_key(Vec::len)
        .unwrap_or_else(|| vec![best.map_or(Key::Any, |b| b.1)])
}

fn needs(c: &Complex) -> [u32; 4] {
    let mut all = vec![];
    collect_needs(c, false, 0, &mut all);
    let mut out = [0; 4];
    out.iter_mut().zip(all).for_each(|(o, h)| *o = h);
    out
}

fn collect_needs(c: &Complex, mut ancestor: bool, depth: u32, out: &mut Vec<u32>) {
    for part in &c.parts {
        for s in &part.simples {
            match s {
                Simple::Id(_, h) | Simple::Class(_, h) | Simple::Tag { hash: h, .. }
                    if ancestor =>
                {
                    out.push(*h)
                }
                Simple::Is(l) | Simple::Where(l) | Simple::Parent(l)
                    if l.0.len() == 1 && depth < 8 =>
                {
                    collect_needs(&l.0[0], ancestor, depth + 1, out);
                }
                _ => {}
            }
        }
        if out.len() >= 4 {
            return;
        }
        ancestor = match part.combinator {
            Some(Combinator::Child | Combinator::Descendant) => true,
            // A sibling of an ancestor is not one.
            _ => false,
        };
    }
}

fn add_layer(name: &Atom, layers: &mut HashMap<Atom, u32>) {
    if layers.contains_key(name) {
        return;
    }
    for (n, _) in name.match_indices('.') {
        let count = layers.len() as u32;
        layers.entry(name[..n].into()).or_insert(count);
    }
    let count = layers.len() as u32;
    layers.insert(name.clone(), count);
}

fn layer_path(name: &Atom, layers: &HashMap<Atom, u32>) -> Vec<u32> {
    let ends = name.match_indices('.').map(|m| m.0).chain([name.len()]);
    ends.map(|n| layers.get(&name[..n]).copied().unwrap_or(0))
        .chain([u32::MAX])
        .collect()
}
