//! From tags to the tree, by section 13.2.6 of the HTML standard.
use crate::Options;
use crate::encoding;
use crate::names::{Name, Names, svg_attribute, svg_element};
use crate::stack::{Entry, Stack, is};
use crate::tokenizer::{Doctype, Next, Sink, State, Tag, Tokenizer};
use encoding_rs::Encoding;
use lb_dom::{Attribute, Document, Element, Namespace, NodeData, NodeId, QuirksMode, ShadowMode};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

/// What became of a token.
enum Outcome {
    Done(Next),
    /// To be processed again, by the mode there is now.
    Again,
}
use Outcome::{Again, Done};
const GO: Outcome = Done(Next::Go);

/// Formatting elements remembered at once. A page that leaves more open loses the oldest.
const MAX_FORMATTING: usize = 256;
/// How far from the top of the stack misnested formatting is put right. Farther, its end tag is ignored.
const MAX_ADOPTION: usize = 1024;
/// What the parser can add on its own (reopened formatting, copies for `<selectedcontent>`), in bytes: a fixed part
/// and some for each byte of the page. Without this, a page of a few MB could ask for a thousand million elements.
const FREE_COPIES: usize = 64 << 20;
const COPIES_PER_BYTE: usize = 16;
const NODE_COST: usize = 200;
/// `<html>` and `<body>` tags repeated for ever do not add attributes for ever.
const MAX_MERGED: usize = 1024;

struct Formatting {
    node: NodeId,
    name: Name,
    /// Whether it is in the stack of open elements.
    open: bool,
    /// Those of its tag. `None` while nobody but the parser may have touched the element, which still has them.
    attributes: Option<Vec<Attribute>>,
}

/// Where a `<template for>` puts its contents.
#[derive(Clone, Copy)]
struct Patch {
    target: NodeId,
    start: NodeId,
    end: Option<NodeId>,
}

type Place = (NodeId, Option<NodeId>);

pub(crate) struct Tree {
    scripting: bool,
    srcdoc: bool,
    shadow_roots: bool,
    max_depth: usize,
    names: Names,
    mode: Mode,
    original: Mode,
    stack: Stack,
    /// `None` is a marker.
    formatting: Vec<Option<Formatting>>,
    template_modes: Vec<Mode>,
    head: Option<NodeId>,
    form: Option<NodeId>,
    context: Option<Entry>,
    frameset_ok: bool,
    foster: bool,
    /// The next token, if it is a line break, does not count.
    skip_newline: bool,
    table_text: String,
    patches: HashMap<NodeId, Patch>,
    has_selected_content: bool,
    /// The `<select>` that already have their first option.
    chosen: HashSet<NodeId>,
    script: Option<NodeId>,
    encoding: Option<&'static Encoding>,
    copies: usize,
}

/// The tree and the document it is building, while there is text.
pub(crate) struct Builder<'a> {
    pub doc: &'a mut Document,
    pub tree: &'a mut Tree,
}

impl Tree {
    pub(crate) fn new(options: &Options) -> Self {
        Self {
            scripting: options.scripting,
            srcdoc: options.srcdoc,
            shadow_roots: options.shadow_roots,
            max_depth: options.max_depth.max(8),
            names: Names::default(),
            mode: Mode::Initial,
            original: Mode::Initial,
            stack: Stack::default(),
            formatting: vec![],
            template_modes: vec![],
            head: None,
            form: None,
            context: None,
            frameset_ok: true,
            foster: false,
            skip_newline: false,
            table_text: String::new(),
            patches: HashMap::new(),
            has_selected_content: false,
            chosen: HashSet::new(),
            script: None,
            encoding: None,
            copies: FREE_COPIES,
        }
    }

    /// Prepares both halves of the parser to start inside `context`. Returns the fragment that will have the result.
    pub(crate) fn for_fragment(
        options: &Options,
        doc: &mut Document,
        context: NodeId,
        tokenizer: &mut Tokenizer,
    ) -> (Self, NodeId) {
        let mut tree = Self::new(options);
        let fragment = doc.create(NodeData::Fragment);
        let context = doc.host(context).unwrap_or(context);
        let (name, namespace, html_text) = match doc.element(context) {
            Some(e) => (
                tree.names.get(&e.name.to_ascii_lowercase()),
                e.namespace,
                holds_html(e.attribute("encoding")),
            ),
            None => (Name::BODY, Namespace::Html, false),
        };
        if namespace == Namespace::Html {
            tokenizer.set(
                match name {
                    Name::TITLE | Name::TEXTAREA => State::Rcdata,
                    Name::STYLE | Name::XMP | Name::IFRAME | Name::NOEMBED | Name::NOFRAMES => {
                        State::Rawtext
                    }
                    Name::NOSCRIPT if options.scripting => State::Rawtext,
                    Name::SCRIPT => State::Script,
                    Name::PLAINTEXT => State::Plaintext,
                    _ => State::Data,
                },
                "",
            );
        }
        // The standard makes an `<html>` whose children end up in the fragment. The fragment can take its place.
        let root = Entry::new(fragment, Name::HTML, Namespace::Html, false);
        tree.stack.push(root);
        tree.context = Some(Entry::new(context, name, namespace, html_text));
        if name == Name::TEMPLATE && namespace == Namespace::Html {
            tree.template_modes.push(Mode::InTemplate);
        }
        tree.form = std::iter::once(context)
            .chain(doc.ancestors(context))
            .find(|n| {
                doc.element(*n)
                    .is_some_and(|e| e.namespace == Namespace::Html && e.name == "form")
            });
        tree.reset_mode();
        (tree, fragment)
    }

    pub(crate) fn held(&self) -> impl Iterator<Item = NodeId> + '_ {
        let patches = self.patches.values();
        self.stack
            .iter()
            .map(|e| e.node)
            .chain(self.formatting.iter().flatten().map(|f| f.node))
            .chain(self.head)
            .chain(self.form)
            .chain(self.context.map(|c| c.node))
            .chain(patches.flat_map(|p| [p.target, p.start].into_iter().chain(p.end)))
    }

    pub(crate) fn take_script(&mut self) -> Option<NodeId> {
        self.script.take()
    }
    pub(crate) fn take_encoding(&mut self) -> Option<&'static Encoding> {
        self.encoding.take()
    }

    /// Before script can touch the document: the attributes of the formatting tags are kept as they were written.
    pub(crate) fn freeze(&mut self, doc: &Document) {
        for f in self.formatting.iter_mut().rev().flatten() {
            if f.attributes.is_none() {
                let e = doc.element(f.node);
                f.attributes = Some(e.map(|e| e.attributes.clone()).unwrap_or_default());
            }
        }
    }

    /// The page has given this much text: it earns that many copies.
    pub(crate) fn earn(&mut self, bytes: usize) {
        self.copies = self.copies.saturating_add(bytes * COPIES_PER_BYTE);
    }
    fn afford(&mut self, bytes: usize) -> bool {
        match self.copies.checked_sub(bytes) {
            Some(rest) => {
                self.copies = rest;
                true
            }
            None => false,
        }
    }

    fn current(&self) -> Option<&Entry> {
        self.stack.top()
    }
    /// The *adjusted current node*.
    fn adjusted(&self) -> Option<&Entry> {
        match &self.context {
            Some(c) if self.stack.len() == 1 => Some(c),
            _ => self.stack.top(),
        }
    }
    fn current_is(&self, names: &[Name]) -> bool {
        self.current().is_some_and(|e| e.is_any(names))
    }
    fn in_template(&self) -> bool {
        self.stack.last(Name::TEMPLATE).is_some()
            || self.context.is_some_and(|c| c.is(Name::TEMPLATE))
    }
    fn scope(&self, names: &[Name]) -> Option<usize> {
        self.stack.in_scope(names, is::SCOPE)
    }
    fn table_scope(&self, names: &[Name]) -> Option<usize> {
        self.stack.in_scope(names, is::TABLE)
    }

    /// *Reset the insertion mode appropriately*.
    fn reset_mode(&mut self) {
        let last = self.stack.last_of(&[
            Name::TD,
            Name::TH,
            Name::TR,
            Name::TBODY,
            Name::THEAD,
            Name::TFOOT,
            Name::CAPTION,
            Name::COLGROUP,
            Name::TABLE,
            Name::TEMPLATE,
            Name::HEAD,
            Name::BODY,
            Name::FRAMESET,
        ]);
        let context = self.context;
        let (entry, is_context) = match last.filter(|p| *p > 0) {
            Some(p) => (self.stack.get(p).copied(), false),
            None => (context.or(self.stack.get(0).copied()), context.is_some()),
        };
        let name = entry
            .filter(|e| e.namespace == Namespace::Html)
            .map(|e| e.name);
        self.mode = match name {
            Some(Name::TD | Name::TH) if !is_context => Mode::InCell,
            Some(Name::TR) => Mode::InRow,
            Some(Name::TBODY | Name::THEAD | Name::TFOOT) => Mode::InTableBody,
            Some(Name::CAPTION) => Mode::InCaption,
            Some(Name::COLGROUP) => Mode::InColumnGroup,
            Some(Name::TABLE) => Mode::InTable,
            Some(Name::TEMPLATE) => self
                .template_modes
                .last()
                .copied()
                .unwrap_or(Mode::InTemplate),
            Some(Name::HEAD) if !is_context => Mode::InHead,
            Some(Name::FRAMESET) => Mode::InFrameset,
            Some(Name::HTML) if self.head.is_none() => Mode::BeforeHead,
            Some(Name::HTML) => Mode::AfterHead,
            _ => Mode::InBody,
        };
    }

    fn clear_to_marker(&mut self) {
        while let Some(Some(_)) = self.formatting.pop() {}
    }
    fn formatting_at(&self, node: NodeId) -> Option<usize> {
        let same = |f: &Option<Formatting>| f.as_ref().is_some_and(|f| f.node == node);
        self.formatting.iter().rposition(same)
    }
    /// The last one with this name after the last marker.
    fn formatting_named(&self, name: Name) -> Option<usize> {
        for (at, f) in self.formatting.iter().enumerate().rev() {
            if f.as_ref()?.name == name {
                return Some(at);
            }
        }
        None
    }

    fn unopen(&mut self, e: &Entry) {
        if e.has(is::FORMATTING)
            && let Some(at) = self.formatting_at(e.node)
            && let Some(f) = &mut self.formatting[at]
        {
            f.open = false;
        }
    }
}

fn holds_html(encoding: Option<&str>) -> bool {
    encoding.is_some_and(|e| {
        e.eq_ignore_ascii_case("text/html") || e.eq_ignore_ascii_case("application/xhtml+xml")
    })
}

fn is_blank(text: &str) -> bool {
    text.bytes()
        .all(|b| matches!(b, b'\t' | b'\n' | 0x0C | b'\r' | b' '))
}

/// The spaces at the start, and the rest.
fn split_blank(text: &str) -> (&str, &str) {
    let at = text
        .bytes()
        .position(|b| !matches!(b, b'\t' | b'\n' | 0x0C | b'\r' | b' '))
        .unwrap_or(text.len());
    text.split_at(at)
}

/// The same names and values, in any order.
fn same_attributes(a: &[Attribute], b: &[Attribute]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    if a == b {
        return true;
    }
    let sorted = |list: &[Attribute]| {
        let mut l: Vec<_> = list
            .iter()
            .map(|a| (a.name.clone(), a.value.clone()))
            .collect();
        l.sort_unstable();
        l
    };
    // Lengths first: comparing two long lists is only worth it when they look the same.
    let size = |l: &[Attribute]| -> usize { l.iter().map(|a| a.name.len() + a.value.len()).sum() };
    size(a) == size(b) && sorted(a) == sorted(b)
}

fn size_of_tag(attributes: &[Attribute]) -> usize {
    let texts = attributes.iter().map(|a| 48 + a.name.len() + a.value.len());
    NODE_COST + texts.sum::<usize>()
}

// The stack and the places.
impl Builder<'_> {
    fn pop(&mut self) {
        if let Some(e) = self.tree.stack.pop() {
            self.closed(&e);
        }
    }

    /// An element has left the stack: it has all its children.
    fn closed(&mut self, e: &Entry) {
        self.tree.unopen(e);
        if self.tree.has_selected_content && e.is(Name::OPTION) {
            self.show_selected(e.node);
        }
    }

    /// Until there are `len`.
    fn pop_to(&mut self, len: usize) {
        while self.tree.stack.len() > len {
            self.pop();
        }
    }
    fn pop_until_current(&mut self, names: &[Name]) {
        while self.tree.stack.len() > 1 && !self.tree.current_is(names) {
            self.pop();
        }
    }

    /// *Remove an element from the stack*, wherever it is.
    fn remove(&mut self, at: usize) {
        let mut removed = None;
        self.tree
            .stack
            .edit(at, |over| removed = Some(over.remove(0)));
        if let Some(e) = removed {
            self.closed(&e);
        }
    }

    fn implied_end_tags(&mut self, except: Option<Name>) {
        const IMPLIED: [Name; 10] = [
            Name::DD,
            Name::DT,
            Name::LI,
            Name::OPTGROUP,
            Name::OPTION,
            Name::P,
            Name::RB,
            Name::RP,
            Name::RT,
            Name::RTC,
        ];
        while let Some(e) = self.tree.current()
            && e.is_any(&IMPLIED)
            && Some(e.name) != except
        {
            self.pop();
        }
    }

    fn close_p(&mut self) {
        if let Some(at) = self.tree.stack.in_scope(&[Name::P], is::BUTTON) {
            self.pop_to(at);
        }
    }

    /// *The appropriate place for inserting a node*.
    fn place(&self) -> Place {
        let Some(current) = self.tree.current() else {
            return (self.doc.root(), None);
        };
        self.place_in(current, self.tree.stack.len() - 1)
    }

    /// The same, for the element at `at` in the stack.
    fn place_in(&self, target: &Entry, at: usize) -> Place {
        const TABLES: [Name; 5] = [Name::TABLE, Name::TBODY, Name::TFOOT, Name::THEAD, Name::TR];
        let (tree, mut target) = (&*self.tree, *target);
        if tree.foster && target.is_any(&TABLES) {
            let table = tree.stack.last(Name::TABLE);
            let template = tree.stack.last(Name::TEMPLATE);
            if template.is_some() && template > table {
                let Some(t) = template.and_then(|t| tree.stack.get(t)) else {
                    return (self.doc.root(), None);
                };
                target = *t;
            } else {
                let Some((at, table)) = table.and_then(|t| Some((t, tree.stack.get(t)?))) else {
                    let html = tree.stack.get(0).map(|e| e.node);
                    return (html.unwrap_or(self.doc.root()), None);
                };
                if let Some(parent) = self.doc.parent(table.node) {
                    return (parent, Some(table.node));
                }
                match at.checked_sub(1).and_then(|a| tree.stack.get(a)) {
                    Some(above) => target = *above,
                    None => return (self.doc.root(), None),
                }
            }
        }
        if target.is(Name::TEMPLATE) {
            if let Some(p) = tree.patches.get(&target.node) {
                let end = p.end.filter(|e| self.doc.parent(*e) == Some(p.target));
                return (p.target, end);
            }
            let contents = self.doc.element(target.node).and_then(|e| e.template);
            return (contents.unwrap_or(target.node), None);
        }
        // Too deep: next to the current element, instead of inside it.
        if at >= tree.max_depth
            && let Some(parent) = self.doc.parent(target.node)
            && parent != self.doc.root()
        {
            return (parent, None);
        }
        (target.node, None)
    }

    /// Puts a loose node in its place, unless the document would stop being one.
    fn put(&mut self, node: NodeId, (parent, before): Place) {
        if self.doc.parent(node).is_none()
            && !(parent == self.doc.root()
                && self.doc.element(node).is_some()
                && self.has_root_element())
        {
            self.doc.insert_before(parent, node, before);
        }
    }
    fn has_root_element(&self) -> bool {
        let root = self.doc.root();
        self.doc
            .children(root)
            .any(|n| self.doc.element(n).is_some())
    }

    fn create(&mut self, name: &str, namespace: Namespace, attributes: Vec<Attribute>) -> NodeId {
        self.doc.create(NodeData::Element(Element {
            namespace,
            name: name.into(),
            attributes,
            template: None,
        }))
    }

    /// *Insert an HTML element* for a tag, which loses its attributes.
    fn insert(&mut self, name: Name, tag: &mut Tag) -> NodeId {
        let node = self.create(
            &tag.name,
            Namespace::Html,
            std::mem::take(&mut tag.attributes),
        );
        self.insert_node(node, name)
    }
    /// The same, for a tag that is not written.
    fn insert_implied(&mut self, name: Name, text: &str) -> NodeId {
        let node = self.create(text, Namespace::Html, vec![]);
        self.insert_node(node, name)
    }
    fn insert_node(&mut self, node: NodeId, name: Name) -> NodeId {
        let place = self.place();
        if matches!(
            name,
            Name::INPUT
                | Name::BUTTON
                | Name::SELECT
                | Name::TEXTAREA
                | Name::FIELDSET
                | Name::OBJECT
                | Name::OUTPUT
                | Name::IMG
        ) {
            self.give_form(node, name, place.0);
        }
        self.put(node, place);
        self.tree
            .stack
            .push(Entry::new(node, name, Namespace::Html, false));
        node
    }
    /// For elements without contents.
    fn insert_void(&mut self, name: Name, tag: &mut Tag) {
        self.insert(name, tag);
        self.pop();
    }

    /// Notes the form of a control when it is not going to be inside it.
    fn give_form(&mut self, node: NodeId, name: Name, parent: NodeId) {
        let Some(form) = self.tree.form else { return };
        if self.tree.context.is_some() || self.tree.in_template() {
            return;
        }
        let named = self
            .doc
            .element(node)
            .is_some_and(|e| e.attribute("form").is_some());
        if named && name != Name::IMG {
            return;
        }
        let around = std::iter::once(parent).chain(self.doc.ancestors(parent));
        let mut top = parent;
        for n in around {
            if n == form {
                return;
            }
            top = n;
        }
        if self.doc.tree_root(form) == top {
            self.doc.set_form_owner(node, form);
        }
    }

    fn insert_foreign(&mut self, name: Name, namespace: Namespace, tag: &mut Tag) {
        let mut attributes = std::mem::take(&mut tag.attributes);
        let mut text = tag.name.as_str();
        if namespace == Namespace::Svg {
            text = svg_element(text).unwrap_or(text);
            for a in &mut attributes {
                if let Some(real) = svg_attribute(&a.name) {
                    a.name = real.into();
                }
            }
        } else if let Some(a) = attributes.iter_mut().find(|a| a.name == "definitionurl") {
            a.name = "definitionURL".into();
        }
        let encoding = attributes.iter().find(|a| a.name == "encoding");
        let html_text = holds_html(encoding.map(|a| a.value.as_str()));
        let node = self.create(text, namespace, attributes);
        self.put(node, self.place());
        self.tree
            .stack
            .push(Entry::new(node, name, namespace, html_text));
    }

    fn insert_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let (parent, before) = self.place();
        if parent != self.doc.root() {
            self.doc.insert_text(parent, before, text);
        }
    }

    fn end_script(&mut self) -> Outcome {
        let Some(script) = self.tree.current().map(|e| e.node) else {
            return GO;
        };
        self.pop();
        if self.tree.context.is_some() || !self.is_connected(script) {
            return GO;
        }
        self.tree.script = Some(script);
        Done(Next::Stop)
    }

    /// Whether it is in the document, also through shadow trees. What is in a template is not.
    fn is_connected(&self, node: NodeId) -> bool {
        let mut top = self.doc.tree_root(node);
        while let Some(host) = self.doc.host(top) {
            if self.doc.shadow(host).is_none_or(|s| s.root != top) {
                return false;
            }
            top = self.doc.tree_root(host);
        }
        top == self.doc.root()
    }
}

// Formatting.
impl Builder<'_> {
    fn push_formatting(&mut self, node: NodeId, name: Name) {
        let list = &self.tree.formatting;
        let start = list.iter().rposition(Option::is_none).map_or(0, |m| m + 1);
        let same_name = |f: &&(usize, &Formatting)| f.1.name == name;
        let entries = list[start..].iter().flatten().enumerate();
        if entries.clone().filter(|f| same_name(&f)).count() >= 3 {
            let own = self.doc.element(node).map(|e| e.attributes.as_slice());
            let mut same = entries.filter(|f| same_name(&f)).filter(|(_, f)| {
                let theirs = f
                    .attributes
                    .as_deref()
                    .or_else(|| self.doc.element(f.node).map(|e| e.attributes.as_slice()));
                same_attributes(own.unwrap_or_default(), theirs.unwrap_or_default())
            });
            let first = same.next().map(|(at, _)| at);
            if let Some(first) = first
                && same.count() >= 2
            {
                self.tree.formatting.remove(start + first);
            }
        }
        if self.tree.formatting.len() - start.min(self.tree.formatting.len()) >= MAX_FORMATTING {
            self.tree.formatting.remove(start);
        }
        self.tree.formatting.push(Some(Formatting {
            node,
            name,
            open: true,
            attributes: None,
        }));
    }

    /// Another element like the one a formatting tag made. `None` if the page has asked for too many.
    fn again(&mut self, at: usize) -> Option<NodeId> {
        let f = self.tree.formatting.get(at)?.as_ref()?;
        let old = self.doc.element(f.node)?;
        let attributes = f.attributes.as_ref().unwrap_or(&old.attributes).clone();
        let name = old.name.clone();
        if !self.tree.afford(size_of_tag(&attributes)) {
            return None;
        }
        Some(self.create(&name, Namespace::Html, attributes))
    }

    fn reconstruct(&mut self) {
        let list = &self.tree.formatting;
        let closed = |f: &Option<Formatting>| f.as_ref().is_some_and(|f| !f.open);
        if !list.last().is_some_and(closed) {
            return;
        }
        let from = list.iter().rposition(|f| !closed(f)).map_or(0, |p| p + 1);
        for at in from..self.tree.formatting.len() {
            let Some(node) = self.again(at) else {
                // Without credit, formatting is no longer reopened.
                self.tree.formatting.truncate(at);
                return;
            };
            if let Some(f) = &mut self.tree.formatting[at] {
                f.node = node;
                f.open = true;
                let name = f.name;
                self.insert_node(node, name);
            }
        }
    }

    /// The *adoption agency algorithm*: `<b><p></b></p>` becomes `<b></b><p><b></b></p>`.
    fn adopt(&mut self, name: Name) {
        if let Some(e) = self.tree.current()
            && e.is(name)
            && self.tree.formatting_at(e.node).is_none()
        {
            self.pop();
            return;
        }
        for _ in 0..8 {
            let Some(place) = self.tree.formatting_named(name) else {
                self.any_other_end(name);
                return;
            };
            let Some(f) = &self.tree.formatting[place] else {
                return;
            };
            let node = f.node;
            if !f.open {
                self.tree.formatting.remove(place);
                return;
            }
            let Some(at) = self.tree.stack.find(node, MAX_ADOPTION) else {
                self.tree.formatting.remove(place);
                return;
            };
            if Some(at) < self.tree.stack.limit(is::SCOPE) {
                return;
            }
            let furthest = (at + 1..self.tree.stack.len()).find(|n| {
                let e = self.tree.stack.get(*n);
                e.is_some_and(|e| e.has(is::SPECIAL))
            });
            let Some(furthest) = furthest else {
                self.pop_to(at);
                if let Some(place) = self.tree.formatting_at(node) {
                    self.tree.formatting.remove(place);
                }
                return;
            };
            if !self.adopt_once(at, furthest) {
                return;
            }
        }
    }

    /// `at`: the formatting element in the stack. `furthest`: the first special one over it.
    fn adopt_once(&mut self, at: usize, furthest: usize) -> bool {
        let entry = |b: &Self, n: usize| b.tree.stack.get(n).copied();
        let (Some(formatting), Some(block), Some(above)) = (
            entry(self, at),
            entry(self, furthest),
            entry(self, at.saturating_sub(1)),
        ) else {
            return false;
        };
        let mut last = block.node;
        // The place in the list where the new element will go: after this node.
        let mut bookmark = None;
        // What remains of the elements between the two, from bottom to top.
        let mut between = vec![];
        let mut removed = vec![];
        for (count, n) in (at + 1..furthest).rev().enumerate() {
            let Some(e) = entry(self, n) else { break };
            let place = self.tree.formatting_at(e.node);
            let Some(place) = place else {
                removed.push(e);
                continue;
            };
            if count >= 3 {
                self.tree.formatting.remove(place);
                removed.push(e);
                continue;
            }
            let Some(new) = self.again(place) else {
                return false;
            };
            if let Some(f) = &mut self.tree.formatting[place] {
                f.node = new;
            }
            if bookmark.is_none() {
                bookmark = Some(new);
            }
            between.push(e.with(new));
            self.doc.detach(last);
            self.doc.insert_before(new, last, None);
            last = new;
        }
        between.reverse();

        let place = self.place_in(&above, at.saturating_sub(1));
        self.doc.detach(last);
        // Taking it out may have changed what comes after it.
        self.put(last, place);

        let Some(list_at) = self.tree.formatting_at(formatting.node) else {
            return false;
        };
        let Some(new) = self.again(list_at) else {
            return false;
        };
        while let Some(c) = self.doc.first_child(block.node) {
            self.doc.detach(c);
            if !self.doc.insert_before(new, c, None) {
                break;
            }
        }
        self.doc.insert_before(block.node, new, None);

        let old = self.tree.formatting.remove(list_at);
        let to = bookmark
            .and_then(|b| self.tree.formatting_at(b))
            .map_or(list_at, |b| b + 1);
        let new_entry = old.map(|f| Formatting {
            node: new,
            open: true,
            ..f
        });
        self.tree.formatting.insert(to, new_entry);

        self.tree.stack.edit(at, |over| {
            let rest = over.split_off(furthest - at + 1);
            over.clear();
            over.extend(between);
            over.push(block);
            over.push(formatting.with(new));
            over.extend(rest);
        });
        for e in &removed {
            self.closed(e);
        }
        true
    }

    fn any_other_end(&mut self, name: Name) {
        if let Some(at) = self.tree.stack.in_scope(&[name], is::SPECIAL) {
            self.pop_to(at);
        }
    }
}

// `<select>` that shows its option, and templates that go somewhere else.
impl Builder<'_> {
    /// An `<option>` is complete: if it is the chosen one, its `<selectedcontent>` shows the same.
    fn show_selected(&mut self, option: NodeId) {
        let mut group = false;
        let mut select = None;
        let mut disabled = false;
        for a in self.doc.ancestors(option) {
            let Some(e) = self.doc.element(a) else { break };
            if e.namespace != Namespace::Html {
                continue;
            }
            match e.name.as_str() {
                "datalist" | "hr" | "option" | "selectedcontent" => return,
                "optgroup" if group => return,
                "optgroup" => {
                    group = true;
                    disabled = e.attribute("disabled").is_some();
                }
                "select" => {
                    select = Some(a);
                    break;
                }
                _ => {}
            }
        }
        let (Some(select), Some(o)) = (select, self.doc.element(option)) else {
            return;
        };
        disabled |= o.attribute("disabled").is_some();
        let selected = o.attribute("selected").is_some();
        let Some(s) = self.doc.element(select) else {
            return;
        };
        let size = s.attribute("size").and_then(|s| s.trim().parse().ok());
        let is_list = size.unwrap_or(1u32) > 1;
        if s.attribute("multiple").is_some()
            || !(selected || !disabled && !is_list && !self.tree.chosen.contains(&select))
        {
            return;
        }
        self.tree.chosen.insert(select);

        let mut shown = vec![];
        let mut at = self.doc.first_child(select);
        let mut looked = 0;
        while let Some(n) = at {
            looked += 8;
            let name = self.doc.element(n).map(|e| e.name.as_str());
            if name == Some("selectedcontent") {
                shown.push(n);
            }
            let inside = match name {
                Some("option" | "selectedcontent") => None,
                _ => self.doc.first_child(n),
            };
            at = inside.or_else(|| {
                std::iter::once(n)
                    .chain(self.doc.ancestors(n))
                    .take_while(|n| *n != select)
                    .find_map(|n| self.doc.next_sibling(n))
            });
        }
        let children: Vec<_> = self.doc.children(option).collect();
        let nodes = self.doc.subtree(option).map(|n| match self.doc.element(n) {
            Some(e) => size_of_tag(&e.attributes),
            None => NODE_COST + self.doc.text(n).len(),
        });
        let cost = nodes.sum::<usize>() * shown.len() + looked;
        if !self.tree.afford(cost) {
            return;
        }
        for s in shown {
            while let Some(old) = self.doc.first_child(s) {
                self.doc.detach(old);
                self.doc.release(old);
            }
            for c in &children {
                let copy = self.doc.clone_node(*c, true);
                self.doc.insert_before(s, copy, None);
            }
        }
    }

    fn start_template(&mut self, tag: &mut Tag) {
        self.tree.formatting.push(None);
        self.tree.frameset_ok = false;
        self.tree.mode = Mode::InTemplate;
        self.tree.template_modes.push(Mode::InTemplate);
        let host = self.tree.current().copied();
        let host_is_root = self.tree.stack.len() <= 1;
        let place = self.place();
        let node = self.create(
            &tag.name,
            Namespace::Html,
            std::mem::take(&mut tag.attributes),
        );
        self.tree
            .stack
            .push(Entry::new(node, Name::TEMPLATE, Namespace::Html, false));
        let shadow = tag_shadow(self.doc.element(node));
        if let Some(mode) = shadow {
            if self.tree.shadow_roots
                && !host_is_root
                && let Some(host) = host
                && self.shadow_template(node, host.node, mode)
            {
                return;
            }
        } else if let Some(name) = self.doc.element(node).and_then(|e| e.attribute("for")) {
            let name = name.to_owned();
            if self.start_patch(node, &name, place) {
                return;
            }
        }
        // Inserted before it has contents, which would make the document look for loops.
        self.put(node, place);
        self.doc.template_contents(node);
    }

    fn shadow_template(&mut self, template: NodeId, host: NodeId, mode: ShadowMode) -> bool {
        let has = |n: &str| {
            let e = self.doc.element(template);
            e.and_then(|e| e.attribute(n)).map(str::to_owned)
        };
        let (focus, clonable, serializable, slots) = (
            has("shadowrootdelegatesfocus").is_some(),
            has("shadowrootclonable").is_some(),
            has("shadowrootserializable").is_some(),
            has("shadowrootslotassignment"),
        );
        let Some(shadow) = self.doc.attach_shadow(host, mode) else {
            return false;
        };
        shadow.delegates_focus = focus;
        shadow.clonable = clonable;
        shadow.serializable = serializable;
        shadow.manual_slots = slots.is_some_and(|s| s.eq_ignore_ascii_case("manual"));
        let root = shadow.root;
        if let Some(e) = self.doc.element_mut(template) {
            e.template = Some(root);
        }
        true
    }

    /// *Prepare content patching*: what this template has goes where a `<?marker name=…?>` is.
    fn start_patch(&mut self, template: NodeId, name: &str, place: Place) -> bool {
        let (mut scope, _) = place;
        let is_body = |e: &Element| e.namespace == Namespace::Html && e.name == "body";
        if self.doc.element(scope).is_some_and(is_body)
            && self.tree.stack.get(1).is_some_and(|e| e.node == scope)
        {
            scope = self.doc.parent(scope).unwrap_or(scope);
        }
        if name.is_empty() {
            return false;
        }
        let Some((start, end)) = self.find_markers(scope, name) else {
            return false;
        };
        let Some(target) = self.doc.parent(start) else {
            return false;
        };
        let holder = if matches!(self.doc.node(target).data, NodeData::Fragment) {
            match self.doc.host(target) {
                Some(host) => Some(host),
                None => self.tree.context.map(|c| c.node),
            }
        } else {
            Some(target)
        };
        let mut inside = Namespace::Html;
        if let Some(e) = holder.and_then(|h| self.doc.element(h)) {
            let name = self.tree.names.get(&e.name.to_ascii_lowercase());
            let like = Entry::new(target, name, e.namespace, false);
            if like.has(is::TEXT_POINT)
                || e.namespace == Namespace::MathMl && name == Name::ANNOTATION_XML
            {
                return false;
            }
            if !like.has(is::HTML_POINT) {
                inside = e.namespace;
            }
        }
        if end != Some(start) {
            while let Some(n) = self.doc.next_sibling(start)
                && Some(n) != end
            {
                self.doc.detach(n);
            }
        }
        self.tree
            .patches
            .insert(template, Patch { target, start, end });
        let at = self.tree.stack.len() - 1;
        self.tree.stack.edit(at, |over| {
            if let Some(e) = over.first_mut() {
                e.inside = inside;
            }
        });
        let mode = if inside == Namespace::Html {
            Mode::InTemplate
        } else {
            Mode::InBody
        };
        self.tree.template_modes.pop();
        self.tree.template_modes.push(mode);
        self.tree.mode = mode;
        true
    }

    fn find_markers(&mut self, scope: NodeId, name: &str) -> Option<(NodeId, Option<NodeId>)> {
        let mut looked = 0;
        let instruction = |n: NodeId| match &self.doc.node(n).data {
            NodeData::ProcessingInstruction { target, data } => {
                Some((target.as_str(), data.as_str()))
            }
            _ => None,
        };
        let found = self.doc.subtree(scope).skip(1).find(|n| {
            looked += 8;
            instruction(*n).is_some_and(|(target, data)| {
                matches!(target, "marker" | "start")
                    && instruction_attribute(data, "name").as_deref() == Some(name)
            })
        });
        let range = found.map(|start| {
            if instruction(start).is_some_and(|i| i.0 == "marker") {
                return (start, Some(start));
            }
            let mut depth = 0;
            let mut at = self.doc.next_sibling(start);
            while let Some(n) = at {
                match instruction(n) {
                    Some(("start", _)) => depth += 1,
                    Some(("end", _)) if depth == 0 => break,
                    Some(("end", _)) => depth -= 1,
                    _ => {}
                }
                at = self.doc.next_sibling(n);
            }
            (start, at)
        });
        // Each search walks the document: they cannot be free.
        if self.tree.afford(looked) {
            range
        } else {
            None
        }
    }

    fn end_template(&mut self) {
        let Some(at) = self.tree.stack.last(Name::TEMPLATE) else {
            return;
        };
        if let Some(e) = self.tree.stack.get(at).copied()
            && let Some(p) = self.tree.patches.remove(&e.node)
        {
            self.doc.detach(p.start);
            if let Some(end) = p.end {
                self.doc.detach(end);
            }
        }
        self.pop_to(at);
        self.tree.clear_to_marker();
        self.tree.template_modes.pop();
        self.tree.reset_mode();
    }
}

fn tag_shadow(e: Option<&Element>) -> Option<ShadowMode> {
    let mode = e?.attribute("shadowrootmode")?;
    if mode.eq_ignore_ascii_case("open") {
        Some(ShadowMode::Open)
    } else if mode.eq_ignore_ascii_case("closed") {
        Some(ShadowMode::Closed)
    } else {
        None
    }
}

/// `<?marker name="x"?>` writes its attributes like a tag, so it is read like one.
fn instruction_attribute(data: &str, name: &str) -> Option<String> {
    #[derive(Default)]
    struct First(Option<Vec<Attribute>>);
    impl Sink for First {
        fn text(&mut self, _: &str) {}
        fn null(&mut self) {}
        fn start(&mut self, tag: &mut Tag) -> Next {
            self.0 = Some(std::mem::take(&mut tag.attributes));
            Next::Stop
        }
        fn end(&mut self, _: &mut Tag) -> Next {
            Next::Go
        }
        fn comment(&mut self, _: String) {}
        fn instruction(&mut self, _: String, _: String) {}
        fn doctype(&mut self, _: Doctype) {}
        fn eof(&mut self) {}
        fn foreign(&self) -> bool {
            false
        }
    }
    let mut first = First::default();
    Tokenizer::new(false).feed(&format!("<a {data}>"), &mut first);
    let found = first.0?.into_iter().find(|a| a.name == name)?;
    Some(found.value)
}

const TABLE_PARTS: [Name; 9] = [
    Name::CAPTION,
    Name::COL,
    Name::COLGROUP,
    Name::TBODY,
    Name::TD,
    Name::TFOOT,
    Name::TH,
    Name::THEAD,
    Name::TR,
];

// The insertion modes.
impl Builder<'_> {
    /// Whether the token goes by the rules of foreign content.
    fn is_foreign(&self, start: Option<Name>, text: bool) -> bool {
        let Some(e) = self.tree.adjusted() else {
            return false;
        };
        if e.inside == Namespace::Html {
            return false;
        }
        if e.has(is::TEXT_POINT) {
            return !(text || start.is_some_and(|n| n != Name::MGLYPH && n != Name::MALIGNMARK));
        }
        if e.has(is::HTML_POINT) {
            return !(text || start.is_some());
        }
        !(start == Some(Name::SVG)
            && e.namespace == Namespace::MathMl
            && e.name == Name::ANNOTATION_XML)
    }

    fn raw(&mut self, name: Name, tag: &mut Tag, next: Next) -> Outcome {
        self.insert(name, tag);
        self.tree.original = self.tree.mode;
        self.tree.mode = Mode::Text;
        Done(next)
    }

    fn start_by(&mut self, mode: Mode, name: Name, tag: &mut Tag) -> Outcome {
        match mode {
            Mode::Initial => {
                if !self.tree.srcdoc {
                    self.doc.quirks = QuirksMode::Quirks;
                }
                self.tree.mode = Mode::BeforeHtml;
                Again
            }
            Mode::BeforeHtml => {
                if name != Name::HTML {
                    self.implied_html();
                    return Again;
                }
                let html =
                    self.create("html", Namespace::Html, std::mem::take(&mut tag.attributes));
                self.push_html(html);
                GO
            }
            Mode::BeforeHead => match name {
                Name::HTML => self.start_in_body(name, tag),
                Name::HEAD => {
                    self.tree.head = Some(self.insert(name, tag));
                    self.tree.mode = Mode::InHead;
                    GO
                }
                _ => {
                    self.implied_head();
                    Again
                }
            },
            Mode::InHead => self.start_in_head(name, tag),
            Mode::InHeadNoscript => match name {
                Name::HTML => self.start_in_body(name, tag),
                Name::BASEFONT
                | Name::BGSOUND
                | Name::LINK
                | Name::META
                | Name::NOFRAMES
                | Name::STYLE => self.start_in_head(name, tag),
                Name::HEAD | Name::NOSCRIPT => GO,
                _ => {
                    self.pop();
                    self.tree.mode = Mode::InHead;
                    Again
                }
            },
            Mode::AfterHead => self.start_after_head(name, tag),
            Mode::InBody => self.start_in_body(name, tag),
            // Raw text has no start tags.
            Mode::Text => GO,
            Mode::InTable => self.start_in_table(name, tag),
            Mode::InTableText => {
                self.flush_table_text();
                Again
            }
            Mode::InCaption => {
                if !TABLE_PARTS.contains(&name) {
                    return self.start_in_body(name, tag);
                }
                self.close_caption()
            }
            Mode::InColumnGroup => match name {
                Name::HTML => self.start_in_body(name, tag),
                Name::COL => {
                    self.insert_void(name, tag);
                    GO
                }
                Name::TEMPLATE => self.start_in_head(name, tag),
                _ => self.close_colgroup(),
            },
            Mode::InTableBody => match name {
                Name::TR => {
                    self.clear_to_body();
                    self.insert(name, tag);
                    self.tree.mode = Mode::InRow;
                    GO
                }
                Name::TH | Name::TD => {
                    self.clear_to_body();
                    self.insert_implied(Name::TR, "tr");
                    self.tree.mode = Mode::InRow;
                    Again
                }
                Name::CAPTION
                | Name::COL
                | Name::COLGROUP
                | Name::TBODY
                | Name::TFOOT
                | Name::THEAD => self.close_table_body(),
                _ => self.start_in_table(name, tag),
            },
            Mode::InRow => match name {
                Name::TH | Name::TD => {
                    self.pop_until_current(&[Name::TR, Name::TEMPLATE, Name::HTML]);
                    self.insert(name, tag);
                    self.tree.mode = Mode::InCell;
                    self.tree.formatting.push(None);
                    GO
                }
                _ if TABLE_PARTS.contains(&name) => self.close_row(),
                _ => self.start_in_table(name, tag),
            },
            Mode::InCell => {
                if !TABLE_PARTS.contains(&name) {
                    return self.start_in_body(name, tag);
                }
                self.close_cell()
            }
            Mode::InTemplate => {
                let mode = match name {
                    Name::BASE
                    | Name::BASEFONT
                    | Name::BGSOUND
                    | Name::LINK
                    | Name::META
                    | Name::NOFRAMES
                    | Name::SCRIPT
                    | Name::STYLE
                    | Name::TEMPLATE
                    | Name::TITLE => return self.start_in_head(name, tag),
                    Name::CAPTION | Name::COLGROUP | Name::TBODY | Name::TFOOT | Name::THEAD => {
                        Mode::InTable
                    }
                    Name::COL => Mode::InColumnGroup,
                    Name::TR => Mode::InTableBody,
                    Name::TD | Name::TH => Mode::InRow,
                    _ => Mode::InBody,
                };
                self.tree.template_modes.pop();
                self.tree.template_modes.push(mode);
                self.tree.mode = mode;
                Again
            }
            Mode::AfterBody | Mode::AfterAfterBody => {
                if name == Name::HTML {
                    return self.start_in_body(name, tag);
                }
                self.tree.mode = Mode::InBody;
                Again
            }
            Mode::InFrameset | Mode::AfterFrameset | Mode::AfterAfterFrameset => {
                match name {
                    Name::HTML => return self.start_in_body(name, tag),
                    Name::NOFRAMES => return self.start_in_head(name, tag),
                    Name::FRAMESET if mode == Mode::InFrameset => {
                        self.insert(name, tag);
                    }
                    Name::FRAME if mode == Mode::InFrameset => self.insert_void(name, tag),
                    _ => {}
                }
                GO
            }
        }
    }

    fn push_html(&mut self, html: NodeId) {
        self.put(html, (self.doc.root(), None));
        self.tree
            .stack
            .push(Entry::new(html, Name::HTML, Namespace::Html, false));
        self.tree.mode = Mode::BeforeHead;
    }
    fn implied_html(&mut self) {
        let html = self.create("html", Namespace::Html, vec![]);
        self.push_html(html);
    }
    fn implied_head(&mut self) {
        self.tree.head = Some(self.insert_implied(Name::HEAD, "head"));
        self.tree.mode = Mode::InHead;
    }
    fn implied_body(&mut self) {
        self.insert_implied(Name::BODY, "body");
        self.tree.frameset_ok = true;
        self.tree.mode = Mode::InBody;
    }

    fn start_in_head(&mut self, name: Name, tag: &mut Tag) -> Outcome {
        match name {
            Name::HTML => return self.start_in_body(name, tag),
            Name::BASE | Name::BASEFONT | Name::BGSOUND | Name::LINK => {
                self.insert_void(name, tag);
            }
            Name::META => {
                let declared = match tag.attribute("charset") {
                    Some(label) => Encoding::for_label(label.as_bytes()),
                    None => None,
                };
                let is_type = |t: &str| t.eq_ignore_ascii_case("content-type");
                let declared = declared.or_else(|| {
                    tag.attribute("http-equiv").filter(|t| is_type(t))?;
                    encoding::from_content(tag.attribute("content")?)
                });
                self.insert_void(name, tag);
                if declared.is_some() {
                    self.tree.encoding = declared;
                    return Done(Next::Stop);
                }
            }
            Name::TITLE => return self.raw(name, tag, Next::Rcdata),
            Name::NOFRAMES | Name::STYLE => return self.raw(name, tag, Next::Rawtext),
            Name::NOSCRIPT if self.tree.scripting => return self.raw(name, tag, Next::Rawtext),
            Name::NOSCRIPT => {
                self.insert(name, tag);
                self.tree.mode = Mode::InHeadNoscript;
            }
            Name::SCRIPT => {
                let outcome = self.raw(name, tag, Next::Script);
                if self.tree.context.is_some()
                    && let Some(script) = self.tree.current().map(|e| e.node)
                {
                    self.doc.set_script_started(script, true);
                }
                return outcome;
            }
            Name::TEMPLATE => self.start_template(tag),
            Name::HEAD => {}
            _ => {
                self.pop();
                self.tree.mode = Mode::AfterHead;
                return Again;
            }
        }
        GO
    }

    fn start_after_head(&mut self, name: Name, tag: &mut Tag) -> Outcome {
        match name {
            Name::HTML => return self.start_in_body(name, tag),
            Name::BODY => {
                self.insert(name, tag);
                self.tree.frameset_ok = false;
                self.tree.mode = Mode::InBody;
            }
            Name::FRAMESET => {
                self.insert(name, tag);
                self.tree.mode = Mode::InFrameset;
            }
            Name::BASE
            | Name::BASEFONT
            | Name::BGSOUND
            | Name::LINK
            | Name::META
            | Name::NOFRAMES
            | Name::SCRIPT
            | Name::STYLE
            | Name::TEMPLATE
            | Name::TITLE => {
                let Some(head) = self.tree.head else {
                    return GO;
                };
                self.tree
                    .stack
                    .push(Entry::new(head, Name::HEAD, Namespace::Html, false));
                let outcome = self.start_in_head(name, tag);
                // At most, the new element is over it.
                if let Some(at) = self.tree.stack.find(head, 8) {
                    self.remove(at);
                }
                return outcome;
            }
            Name::HEAD => {}
            _ => {
                self.implied_body();
                return Again;
            }
        }
        GO
    }

    fn merge_attributes(&mut self, node: NodeId, tag: &mut Tag) {
        let attributes = std::mem::take(&mut tag.attributes);
        let Some(e) = self.doc.element(node) else {
            return;
        };
        let known: HashSet<&str> = e.attributes.iter().map(|a| a.name.as_str()).collect();
        let room = MAX_MERGED.saturating_sub(known.len());
        let new: Vec<_> = attributes
            .into_iter()
            .filter(|a| !known.contains(a.name.as_str()))
            .take(room)
            .collect();
        if !new.is_empty()
            && let Some(e) = self.doc.element_mut(node)
        {
            e.attributes.extend(new);
        }
    }

    fn start_in_body(&mut self, name: Name, tag: &mut Tag) -> Outcome {
        const HEADINGS: [Name; 6] = [Name::H1, Name::H2, Name::H3, Name::H4, Name::H5, Name::H6];
        let in_select = |b: &Self| b.tree.scope(&[Name::SELECT]).is_some();
        match name {
            Name::HTML => {
                let html = self.tree.stack.get(0).map(|e| e.node);
                if let Some(html) = html
                    && self.tree.stack.last(Name::TEMPLATE).is_none()
                {
                    self.merge_attributes(html, tag);
                }
            }
            Name::BASE
            | Name::BASEFONT
            | Name::BGSOUND
            | Name::LINK
            | Name::META
            | Name::NOFRAMES
            | Name::SCRIPT
            | Name::STYLE
            | Name::TEMPLATE
            | Name::TITLE => return self.start_in_head(name, tag),
            Name::BODY => {
                if let Some(body) = self.tree.stack.get(1).filter(|e| e.is(Name::BODY))
                    && self.tree.stack.last(Name::TEMPLATE).is_none()
                {
                    let node = body.node;
                    self.tree.frameset_ok = false;
                    self.merge_attributes(node, tag);
                }
            }
            Name::FRAMESET => {
                if let Some(body) = self.tree.stack.get(1).filter(|e| e.is(Name::BODY))
                    && self.tree.frameset_ok
                {
                    let node = body.node;
                    self.doc.detach(node);
                    self.pop_to(1);
                    self.insert(name, tag);
                    self.tree.mode = Mode::InFrameset;
                }
            }
            Name::ADDRESS
            | Name::ARTICLE
            | Name::ASIDE
            | Name::BLOCKQUOTE
            | Name::CENTER
            | Name::DETAILS
            | Name::DIALOG
            | Name::DIR
            | Name::DIV
            | Name::DL
            | Name::FIELDSET
            | Name::FIGCAPTION
            | Name::FIGURE
            | Name::FOOTER
            | Name::HEADER
            | Name::HGROUP
            | Name::MAIN
            | Name::MENU
            | Name::NAV
            | Name::OL
            | Name::P
            | Name::SEARCH
            | Name::SECTION
            | Name::SUMMARY
            | Name::UL => {
                self.close_p();
                self.insert(name, tag);
            }
            _ if HEADINGS.contains(&name) => {
                self.close_p();
                if self.tree.current_is(&HEADINGS) {
                    self.pop();
                }
                self.insert(name, tag);
            }
            Name::PRE | Name::LISTING => {
                self.close_p();
                self.insert(name, tag);
                self.tree.skip_newline = true;
                self.tree.frameset_ok = false;
            }
            Name::FORM => {
                let template = self.tree.in_template();
                if self.tree.form.is_some() && !template {
                    return GO;
                }
                self.close_p();
                let form = self.insert(name, tag);
                if !template {
                    self.tree.form = Some(form);
                }
            }
            Name::LI | Name::DD | Name::DT => {
                self.tree.frameset_ok = false;
                let names: &[Name] = if name == Name::LI {
                    &[Name::LI]
                } else {
                    &[Name::DD, Name::DT]
                };
                if let Some(at) = self.tree.stack.in_scope(names, is::BLOCK) {
                    self.pop_to(at);
                }
                self.close_p();
                self.insert(name, tag);
            }
            Name::PLAINTEXT => {
                self.close_p();
                self.insert(name, tag);
                return Done(Next::Plaintext);
            }
            Name::BUTTON => {
                if let Some(at) = self.tree.scope(&[Name::BUTTON]) {
                    self.pop_to(at);
                }
                self.reconstruct();
                self.insert(name, tag);
                self.tree.frameset_ok = false;
            }
            Name::A => {
                if let Some(at) = self.tree.formatting_named(name)
                    && let Some(old) = self.tree.formatting[at].as_ref().map(|f| f.node)
                {
                    self.adopt(name);
                    if let Some(at) = self.tree.formatting_at(old) {
                        self.tree.formatting.remove(at);
                    }
                    if let Some(at) = self.tree.stack.find(old, MAX_ADOPTION) {
                        self.remove(at);
                    }
                }
                self.reconstruct();
                let node = self.insert(name, tag);
                self.push_formatting(node, name);
            }
            Name::B
            | Name::BIG
            | Name::CODE
            | Name::EM
            | Name::FONT
            | Name::I
            | Name::S
            | Name::SMALL
            | Name::STRIKE
            | Name::STRONG
            | Name::TT
            | Name::U => {
                self.reconstruct();
                let node = self.insert(name, tag);
                self.push_formatting(node, name);
            }
            Name::NOBR => {
                self.reconstruct();
                if self.tree.scope(&[name]).is_some() {
                    self.adopt(name);
                    self.reconstruct();
                }
                let node = self.insert(name, tag);
                self.push_formatting(node, name);
            }
            Name::APPLET | Name::MARQUEE | Name::OBJECT => {
                self.reconstruct();
                self.insert(name, tag);
                self.tree.formatting.push(None);
                self.tree.frameset_ok = false;
            }
            Name::TABLE => {
                if self.doc.quirks != QuirksMode::Quirks {
                    self.close_p();
                }
                self.insert(name, tag);
                self.tree.frameset_ok = false;
                self.tree.mode = Mode::InTable;
            }
            Name::AREA | Name::BR | Name::EMBED | Name::IMG | Name::KEYGEN | Name::WBR => {
                self.reconstruct();
                self.insert_void(name, tag);
                self.tree.frameset_ok = false;
            }
            Name::INPUT => {
                if self.tree.context.is_some_and(|c| c.is(Name::SELECT)) {
                    return GO;
                }
                if let Some(at) = self.tree.scope(&[Name::SELECT]) {
                    self.pop_to(at);
                }
                self.reconstruct();
                if !is_hidden(tag) {
                    self.tree.frameset_ok = false;
                }
                self.insert_void(name, tag);
            }
            Name::PARAM | Name::SOURCE | Name::TRACK => self.insert_void(name, tag),
            Name::HR => {
                self.close_p();
                if in_select(self) {
                    self.implied_end_tags(None);
                }
                self.insert_void(name, tag);
                self.tree.frameset_ok = false;
            }
            Name::IMAGE => {
                tag.name.clear();
                tag.name.push_str("img");
                return self.start_in_body(Name::IMG, tag);
            }
            Name::TEXTAREA => {
                self.tree.skip_newline = true;
                self.tree.frameset_ok = false;
                return self.raw(name, tag, Next::Rcdata);
            }
            Name::XMP => {
                self.close_p();
                self.reconstruct();
                self.tree.frameset_ok = false;
                return self.raw(name, tag, Next::Rawtext);
            }
            Name::IFRAME => {
                self.tree.frameset_ok = false;
                return self.raw(name, tag, Next::Rawtext);
            }
            Name::NOEMBED => return self.raw(name, tag, Next::Rawtext),
            Name::NOSCRIPT if self.tree.scripting => return self.raw(name, tag, Next::Rawtext),
            Name::SELECT => {
                if self.tree.context.is_some_and(|c| c.is(Name::SELECT)) {
                    return GO;
                }
                if let Some(at) = self.tree.scope(&[Name::SELECT]) {
                    self.pop_to(at);
                    return GO;
                }
                self.reconstruct();
                self.insert(name, tag);
                self.tree.frameset_ok = false;
            }
            Name::OPTION | Name::OPTGROUP => {
                if in_select(self) {
                    let except = (name == Name::OPTION).then_some(Name::OPTGROUP);
                    self.implied_end_tags(except);
                } else if self.tree.current_is(&[Name::OPTION]) {
                    self.pop();
                }
                self.reconstruct();
                self.insert(name, tag);
            }
            Name::RB | Name::RTC | Name::RP | Name::RT => {
                if self.tree.scope(&[Name::RUBY]).is_some() {
                    let except = matches!(name, Name::RP | Name::RT).then_some(Name::RTC);
                    self.implied_end_tags(except);
                }
                self.insert(name, tag);
            }
            Name::MATH | Name::SVG => {
                self.reconstruct();
                let namespace = if name == Name::SVG {
                    Namespace::Svg
                } else {
                    Namespace::MathMl
                };
                self.insert_foreign(name, namespace, tag);
                if tag.self_closing {
                    self.pop();
                }
            }
            Name::FRAME | Name::HEAD => {}
            _ if TABLE_PARTS.contains(&name) => {}
            _ => {
                self.tree.has_selected_content |= name == Name::SELECTEDCONTENT;
                self.reconstruct();
                self.insert(name, tag);
            }
        }
        GO
    }

    fn start_in_table(&mut self, name: Name, tag: &mut Tag) -> Outcome {
        match name {
            Name::CAPTION => {
                self.clear_to_table();
                self.tree.formatting.push(None);
                self.insert(name, tag);
                self.tree.mode = Mode::InCaption;
            }
            Name::COLGROUP => {
                self.clear_to_table();
                self.insert(name, tag);
                self.tree.mode = Mode::InColumnGroup;
            }
            Name::COL => {
                self.clear_to_table();
                self.insert_implied(Name::COLGROUP, "colgroup");
                self.tree.mode = Mode::InColumnGroup;
                return Again;
            }
            Name::TBODY | Name::TFOOT | Name::THEAD => {
                self.clear_to_table();
                self.insert(name, tag);
                self.tree.mode = Mode::InTableBody;
            }
            Name::TD | Name::TH | Name::TR => {
                self.clear_to_table();
                self.insert_implied(Name::TBODY, "tbody");
                self.tree.mode = Mode::InTableBody;
                return Again;
            }
            Name::TABLE => {
                if self.close_table() {
                    return Again;
                }
            }
            Name::STYLE | Name::SCRIPT | Name::TEMPLATE => return self.start_in_head(name, tag),
            Name::INPUT if is_hidden(tag) => self.insert_void(name, tag),
            Name::FORM => {
                let template = self.tree.in_template();
                if self.tree.form.is_some() && !template {
                    return GO;
                }
                let form = self.insert(name, tag);
                if !template {
                    self.tree.form = Some(form);
                }
                self.pop();
            }
            _ => {
                self.tree.foster = true;
                let outcome = self.start_in_body(name, tag);
                self.tree.foster = false;
                return outcome;
            }
        }
        GO
    }

    fn clear_to_table(&mut self) {
        self.pop_until_current(&[Name::TABLE, Name::TEMPLATE, Name::HTML]);
    }
    fn clear_to_body(&mut self) {
        self.pop_until_current(&[
            Name::TBODY,
            Name::TFOOT,
            Name::THEAD,
            Name::TEMPLATE,
            Name::HTML,
        ]);
    }
    fn close_table(&mut self) -> bool {
        let Some(at) = self.tree.table_scope(&[Name::TABLE]) else {
            return false;
        };
        self.pop_to(at);
        self.tree.reset_mode();
        true
    }
    fn close_caption(&mut self) -> Outcome {
        let Some(at) = self.tree.table_scope(&[Name::CAPTION]) else {
            return GO;
        };
        self.pop_to(at);
        self.tree.clear_to_marker();
        self.tree.mode = Mode::InTable;
        Again
    }
    fn close_colgroup(&mut self) -> Outcome {
        if !self.tree.current_is(&[Name::COLGROUP]) {
            return GO;
        }
        self.pop();
        self.tree.mode = Mode::InTable;
        Again
    }
    fn close_table_body(&mut self) -> Outcome {
        let bodies = [Name::TBODY, Name::THEAD, Name::TFOOT];
        if self.tree.table_scope(&bodies).is_none() {
            return GO;
        }
        self.clear_to_body();
        self.pop();
        self.tree.mode = Mode::InTable;
        Again
    }
    fn close_row(&mut self) -> Outcome {
        if self.tree.table_scope(&[Name::TR]).is_none() {
            return GO;
        }
        self.pop_until_current(&[Name::TR, Name::TEMPLATE, Name::HTML]);
        self.pop();
        self.tree.mode = Mode::InTableBody;
        Again
    }
    fn close_cell(&mut self) -> Outcome {
        let Some(at) = self.tree.table_scope(&[Name::TD, Name::TH]) else {
            return GO;
        };
        self.pop_to(at);
        self.tree.clear_to_marker();
        self.tree.mode = Mode::InRow;
        Again
    }

    fn end_by(&mut self, mode: Mode, name: Name) -> Outcome {
        const OUTER: [Name; 4] = [Name::HEAD, Name::BODY, Name::HTML, Name::BR];
        /// The parts of a table, without the three groups of rows.
        const OTHER: [Name; 5] = [
            Name::BODY,
            Name::CAPTION,
            Name::COL,
            Name::COLGROUP,
            Name::HTML,
        ];
        let is_group = matches!(name, Name::TBODY | Name::TFOOT | Name::THEAD);
        match mode {
            Mode::Initial => {
                if !self.tree.srcdoc {
                    self.doc.quirks = QuirksMode::Quirks;
                }
                self.tree.mode = Mode::BeforeHtml;
                Again
            }
            Mode::BeforeHtml if OUTER.contains(&name) => {
                self.implied_html();
                Again
            }
            Mode::BeforeHead if OUTER.contains(&name) => {
                self.implied_head();
                Again
            }
            Mode::BeforeHtml => GO,
            Mode::BeforeHead | Mode::InHead if name == Name::TEMPLATE => {
                self.end_template();
                GO
            }
            Mode::BeforeHead => GO,
            Mode::InHead => match name {
                Name::HEAD => {
                    self.pop();
                    self.tree.mode = Mode::AfterHead;
                    GO
                }
                Name::BODY | Name::HTML | Name::BR => {
                    self.pop();
                    self.tree.mode = Mode::AfterHead;
                    Again
                }
                _ => GO,
            },
            Mode::InHeadNoscript => match name {
                Name::NOSCRIPT | Name::BR => {
                    self.pop();
                    self.tree.mode = Mode::InHead;
                    if name == Name::BR { Again } else { GO }
                }
                _ => GO,
            },
            Mode::AfterHead => match name {
                Name::TEMPLATE => {
                    self.end_template();
                    GO
                }
                Name::BODY | Name::HTML | Name::BR => {
                    self.implied_body();
                    Again
                }
                _ => GO,
            },
            Mode::InBody => self.end_in_body(name),
            Mode::Text => {
                self.tree.mode = self.tree.original;
                if name == Name::SCRIPT {
                    return self.end_script();
                }
                self.pop();
                GO
            }
            Mode::InTable => self.end_in_table(name),
            Mode::InTableText => {
                self.flush_table_text();
                Again
            }
            Mode::InCaption => match name {
                Name::CAPTION => {
                    self.close_caption();
                    GO
                }
                Name::TABLE => self.close_caption(),
                Name::BODY | Name::COL | Name::COLGROUP | Name::HTML => GO,
                Name::TD | Name::TH | Name::TR => GO,
                _ if is_group => GO,
                _ => self.end_in_body(name),
            },
            Mode::InColumnGroup => match name {
                Name::COLGROUP => {
                    self.close_colgroup();
                    GO
                }
                Name::COL => GO,
                Name::TEMPLATE => {
                    self.end_template();
                    GO
                }
                _ => self.close_colgroup(),
            },
            Mode::InTableBody => match name {
                _ if is_group => {
                    if self.tree.table_scope(&[name]).is_some() {
                        self.close_table_body();
                    }
                    GO
                }
                Name::TABLE => self.close_table_body(),
                Name::TD | Name::TH | Name::TR => GO,
                _ if OTHER.contains(&name) => GO,
                _ => self.end_in_table(name),
            },
            Mode::InRow => match name {
                Name::TR => {
                    self.close_row();
                    GO
                }
                Name::TABLE => self.close_row(),
                _ if is_group => {
                    if self.tree.table_scope(&[name]).is_none() {
                        return GO;
                    }
                    self.close_row()
                }
                Name::TD | Name::TH => GO,
                _ if OTHER.contains(&name) => GO,
                _ => self.end_in_table(name),
            },
            Mode::InCell => match name {
                Name::TD | Name::TH => {
                    if let Some(at) = self.tree.table_scope(&[name]) {
                        self.pop_to(at);
                        self.tree.clear_to_marker();
                        self.tree.mode = Mode::InRow;
                    }
                    GO
                }
                _ if OTHER.contains(&name) => GO,
                Name::TABLE | Name::TR | Name::TBODY | Name::TFOOT | Name::THEAD => {
                    if self.tree.table_scope(&[name]).is_none() {
                        return GO;
                    }
                    self.close_cell()
                }
                _ => self.end_in_body(name),
            },
            Mode::InTemplate => {
                if name == Name::TEMPLATE {
                    self.end_template();
                }
                GO
            }
            Mode::AfterBody if name == Name::HTML => {
                if self.tree.context.is_none() {
                    self.tree.mode = Mode::AfterAfterBody;
                }
                GO
            }
            Mode::AfterBody | Mode::AfterAfterBody => {
                self.tree.mode = Mode::InBody;
                Again
            }
            Mode::InFrameset => {
                if name == Name::FRAMESET && self.tree.stack.len() > 1 {
                    self.pop();
                    if self.tree.context.is_none() && !self.tree.current_is(&[Name::FRAMESET]) {
                        self.tree.mode = Mode::AfterFrameset;
                    }
                }
                GO
            }
            Mode::AfterFrameset => {
                if name == Name::HTML {
                    self.tree.mode = Mode::AfterAfterFrameset;
                }
                GO
            }
            Mode::AfterAfterFrameset => GO,
        }
    }

    fn end_in_table(&mut self, name: Name) -> Outcome {
        match name {
            Name::TABLE => {
                self.close_table();
                GO
            }
            Name::BODY | Name::HTML => GO,
            _ if TABLE_PARTS.contains(&name) => GO,
            Name::TEMPLATE => {
                self.end_template();
                GO
            }
            _ => {
                self.tree.foster = true;
                let outcome = self.end_in_body(name);
                self.tree.foster = false;
                outcome
            }
        }
    }

    fn end_in_body(&mut self, name: Name) -> Outcome {
        match name {
            Name::TEMPLATE => self.end_template(),
            Name::BODY | Name::HTML => {
                if self.tree.scope(&[Name::BODY]).is_some() {
                    self.tree.mode = Mode::AfterBody;
                    if name == Name::HTML {
                        return Again;
                    }
                }
            }
            Name::ADDRESS
            | Name::ARTICLE
            | Name::ASIDE
            | Name::BLOCKQUOTE
            | Name::BUTTON
            | Name::CENTER
            | Name::DETAILS
            | Name::DIALOG
            | Name::DIR
            | Name::DIV
            | Name::DL
            | Name::FIELDSET
            | Name::FIGCAPTION
            | Name::FIGURE
            | Name::FOOTER
            | Name::HEADER
            | Name::HGROUP
            | Name::LISTING
            | Name::MAIN
            | Name::MENU
            | Name::NAV
            | Name::OL
            | Name::PRE
            | Name::SEARCH
            | Name::SECTION
            | Name::SELECT
            | Name::SUMMARY
            | Name::UL
            | Name::DD
            | Name::DT => {
                if let Some(at) = self.tree.scope(&[name]) {
                    self.pop_to(at);
                }
            }
            Name::FORM if !self.tree.in_template() => {
                let Some(form) = self.tree.form.take() else {
                    return GO;
                };
                // Only one can be open, except when script or tables have moved things.
                let at = self.tree.stack.last(name).filter(|p| {
                    let e = self.tree.stack.get(*p);
                    e.is_some_and(|e| e.node == form)
                });
                let limit = self.tree.stack.limit(is::SCOPE);
                if at.is_some() && at >= limit {
                    self.implied_end_tags(None);
                    if let Some(at) = self.tree.stack.last(name) {
                        self.remove(at);
                    }
                }
            }
            Name::FORM => {
                if let Some(at) = self.tree.scope(&[name]) {
                    self.pop_to(at);
                }
            }
            Name::P => {
                if self.tree.stack.in_scope(&[name], is::BUTTON).is_none() {
                    self.insert_implied(name, "p");
                }
                self.close_p();
            }
            Name::LI => {
                if let Some(at) = self.tree.stack.in_scope(&[name], is::LIST) {
                    self.pop_to(at);
                }
            }
            Name::H1 | Name::H2 | Name::H3 | Name::H4 | Name::H5 | Name::H6 => {
                let all = [Name::H1, Name::H2, Name::H3, Name::H4, Name::H5, Name::H6];
                if let Some(at) = self.tree.scope(&all) {
                    self.pop_to(at);
                }
            }
            Name::A
            | Name::B
            | Name::BIG
            | Name::CODE
            | Name::EM
            | Name::FONT
            | Name::I
            | Name::NOBR
            | Name::S
            | Name::SMALL
            | Name::STRIKE
            | Name::STRONG
            | Name::TT
            | Name::U => self.adopt(name),
            Name::APPLET | Name::MARQUEE | Name::OBJECT => {
                if let Some(at) = self.tree.scope(&[name]) {
                    self.pop_to(at);
                    self.tree.clear_to_marker();
                }
            }
            Name::BR => {
                self.reconstruct();
                self.insert_implied(name, "br");
                self.pop();
                self.tree.frameset_ok = false;
            }
            _ => self.any_other_end(name),
        }
        GO
    }

    /// `text` without U+0000.
    fn text_by(&mut self, mode: Mode, text: &str) {
        let (blank, rest) = split_blank(text);
        match mode {
            Mode::Initial | Mode::BeforeHtml | Mode::BeforeHead => {
                if rest.is_empty() {
                    return;
                }
                match mode {
                    Mode::Initial => {
                        if !self.tree.srcdoc {
                            self.doc.quirks = QuirksMode::Quirks;
                        }
                        self.tree.mode = Mode::BeforeHtml;
                    }
                    Mode::BeforeHtml => self.implied_html(),
                    _ => self.implied_head(),
                }
                self.text_by(self.tree.mode, rest);
            }
            Mode::InHead | Mode::InHeadNoscript | Mode::AfterHead => {
                self.insert_text(blank);
                if rest.is_empty() {
                    return;
                }
                if mode == Mode::AfterHead {
                    self.implied_body();
                } else {
                    self.pop();
                    self.tree.mode = if mode == Mode::InHead {
                        Mode::AfterHead
                    } else {
                        Mode::InHead
                    };
                }
                self.text_by(self.tree.mode, rest);
            }
            Mode::InBody | Mode::InCaption | Mode::InCell | Mode::InTemplate => {
                self.text_in_body(text);
            }
            Mode::Text => self.insert_text(text),
            Mode::InTable | Mode::InTableBody | Mode::InRow => {
                const PLACES: [Name; 6] = [
                    Name::TABLE,
                    Name::TBODY,
                    Name::TEMPLATE,
                    Name::TFOOT,
                    Name::THEAD,
                    Name::TR,
                ];
                if self.tree.current_is(&PLACES) {
                    self.tree.table_text.clear();
                    self.tree.original = self.tree.mode;
                    self.tree.mode = Mode::InTableText;
                    self.tree.table_text.push_str(text);
                } else {
                    self.fostered_text(text);
                }
            }
            Mode::InTableText => self.tree.table_text.push_str(text),
            Mode::InColumnGroup => {
                self.insert_text(blank);
                if !rest.is_empty() && matches!(self.close_colgroup(), Again) {
                    self.text_by(self.tree.mode, rest);
                }
            }
            Mode::AfterBody | Mode::AfterAfterBody => {
                self.text_in_body(blank);
                if !rest.is_empty() {
                    self.tree.mode = Mode::InBody;
                    self.text_in_body(rest);
                }
            }
            Mode::InFrameset | Mode::AfterFrameset => {
                let only: String = text
                    .chars()
                    .filter(|c| matches!(c, '\t' | '\n' | '\x0C' | ' '))
                    .collect();
                self.insert_text(&only);
            }
            Mode::AfterAfterFrameset => {
                let only: String = text
                    .chars()
                    .filter(|c| matches!(c, '\t' | '\n' | '\x0C' | ' '))
                    .collect();
                self.text_in_body(&only);
            }
        }
    }

    fn text_in_body(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.reconstruct();
        self.insert_text(text);
        if self.tree.frameset_ok && !is_blank(text) {
            self.tree.frameset_ok = false;
        }
    }

    fn fostered_text(&mut self, text: &str) {
        self.tree.foster = true;
        self.text_in_body(text);
        self.tree.foster = false;
    }

    fn flush_table_text(&mut self) {
        let text = std::mem::take(&mut self.tree.table_text);
        if is_blank(&text) {
            self.insert_text(&text);
        } else {
            self.fostered_text(&text);
        }
        self.tree.mode = self.tree.original;
        self.tree.table_text = text;
        self.tree.table_text.clear();
    }

    /// Before any token that is not text.
    fn before_token(&mut self) {
        self.tree.skip_newline = false;
        if self.tree.mode == Mode::InTableText {
            self.flush_table_text();
        }
    }

    fn eof_by(&mut self, mode: Mode) -> bool {
        match mode {
            Mode::Initial => {
                if !self.tree.srcdoc {
                    self.doc.quirks = QuirksMode::Quirks;
                }
                self.tree.mode = Mode::BeforeHtml;
            }
            Mode::BeforeHtml => self.implied_html(),
            Mode::BeforeHead => self.implied_head(),
            Mode::InHead => {
                self.pop();
                self.tree.mode = Mode::AfterHead;
            }
            Mode::InHeadNoscript => {
                self.pop();
                self.tree.mode = Mode::InHead;
            }
            Mode::AfterHead => self.implied_body(),
            Mode::Text => {
                if let Some(e) = self.tree.current().copied()
                    && e.name == Name::SCRIPT
                {
                    self.doc.set_script_started(e.node, true);
                }
                self.pop();
                self.tree.mode = self.tree.original;
            }
            Mode::InTableText => self.flush_table_text(),
            Mode::AfterBody
            | Mode::AfterAfterBody
            | Mode::InFrameset
            | Mode::AfterFrameset
            | Mode::AfterAfterFrameset => return false,
            _ => {
                if self.tree.template_modes.is_empty()
                    || self.tree.stack.last(Name::TEMPLATE).is_none()
                {
                    return false;
                }
                self.end_template();
            }
        }
        true
    }

    fn put_data(&mut self, data: NodeData) {
        let place = match self.tree.mode {
            Mode::Initial | Mode::BeforeHtml | Mode::AfterAfterBody | Mode::AfterAfterFrameset => {
                (self.doc.root(), None)
            }
            Mode::AfterBody => {
                let html = self.tree.stack.get(0).map(|e| e.node);
                (html.unwrap_or(self.doc.root()), None)
            }
            _ => self.place(),
        };
        let node = self.doc.create(data);
        self.put(node, place);
    }
}

fn is_hidden(tag: &Tag) -> bool {
    tag.attribute("type")
        .is_some_and(|t| t.eq_ignore_ascii_case("hidden"))
}

// Foreign content.
impl Builder<'_> {
    /// Whether a start tag is HTML that forgot to close the SVG or the MathML.
    fn breaks_out(name: Name, tag: &Tag) -> bool {
        match name {
            Name::B
            | Name::BIG
            | Name::BLOCKQUOTE
            | Name::BODY
            | Name::BR
            | Name::CENTER
            | Name::CODE
            | Name::DD
            | Name::DIV
            | Name::DL
            | Name::DT
            | Name::EM
            | Name::EMBED
            | Name::H1
            | Name::H2
            | Name::H3
            | Name::H4
            | Name::H5
            | Name::H6
            | Name::HEAD
            | Name::HR
            | Name::I
            | Name::IMG
            | Name::LI
            | Name::LISTING
            | Name::MENU
            | Name::META
            | Name::NOBR
            | Name::OL
            | Name::P
            | Name::PRE
            | Name::RUBY
            | Name::S
            | Name::SMALL
            | Name::SPAN
            | Name::STRONG
            | Name::STRIKE
            | Name::SUB
            | Name::SUP
            | Name::TABLE
            | Name::TT
            | Name::U
            | Name::UL
            | Name::VAR => true,
            Name::FONT => ["color", "face", "size"]
                .iter()
                .any(|a| tag.attribute(a).is_some()),
            _ => false,
        }
    }

    /// `false` if the tag has to be ignored.
    fn leave_foreign(&mut self) -> bool {
        while let Some(e) = self.tree.current() {
            if e.is(Name::TEMPLATE) && e.inside != Namespace::Html {
                return false;
            }
            if e.has(is::HTML | is::TEXT_POINT | is::HTML_POINT) {
                break;
            }
            self.pop();
        }
        true
    }

    /// `None` if it has to go by the rules of HTML.
    fn start_foreign(&mut self, name: Name, tag: &mut Tag) -> Option<Outcome> {
        if Self::breaks_out(name, tag) {
            return if self.leave_foreign() { None } else { Some(GO) };
        }
        let namespace = self.tree.adjusted()?.inside;
        self.insert_foreign(name, namespace, tag);
        if tag.self_closing {
            if name == Name::SCRIPT && namespace == Namespace::Svg {
                return Some(self.end_script());
            }
            self.pop();
        }
        Some(GO)
    }

    fn end_foreign(&mut self, name: Name) -> Option<Outcome> {
        if matches!(name, Name::BR | Name::P) {
            return if self.leave_foreign() { None } else { Some(GO) };
        }
        let current = *self.tree.current()?;
        if name == Name::SCRIPT
            && current.name == Name::SCRIPT
            && current.namespace == Namespace::Svg
        {
            return Some(self.end_script());
        }
        if self.tree.stack.len() == 1 {
            return Some(GO);
        }
        let html = self.tree.stack.limit(is::HTML);
        if let Some(at) = self.tree.stack.last_foreign(name)
            && Some(at) > html
        {
            self.pop_to(at);
            return Some(GO);
        }
        // The nearest HTML element. A template that is being used inside SVG only ends with its own end tag.
        let nearest = html.and_then(|h| self.tree.stack.get(h));
        if nearest.is_some_and(|e| e.is(Name::TEMPLATE) && e.inside != Namespace::Html) {
            if name == Name::TEMPLATE {
                self.end_template();
            }
            return Some(GO);
        }
        None
    }
}

impl Sink for Builder<'_> {
    fn text(&mut self, text: &str) {
        let mut text = text;
        if std::mem::take(&mut self.tree.skip_newline) {
            text = text.strip_prefix('\n').unwrap_or(text);
        }
        if text.is_empty() {
            return;
        }
        if self.is_foreign(None, true) {
            self.insert_text(text);
            if !is_blank(text) {
                self.tree.frameset_ok = false;
            }
            return;
        }
        self.text_by(self.tree.mode, text);
    }

    fn null(&mut self) {
        self.tree.skip_newline = false;
        if self.is_foreign(None, true) {
            self.insert_text("\u{FFFD}");
            return;
        }
        // Ignored wherever there can be text. Before the body it is one more character, which opens it.
        match self.tree.mode {
            Mode::Initial
            | Mode::BeforeHtml
            | Mode::BeforeHead
            | Mode::InHead
            | Mode::InHeadNoscript
            | Mode::AfterHead => {
                while !matches!(self.tree.mode, Mode::InBody) {
                    if !self.eof_by(self.tree.mode) {
                        break;
                    }
                }
            }
            Mode::AfterBody | Mode::AfterAfterBody => self.tree.mode = Mode::InBody,
            Mode::InColumnGroup => {
                self.close_colgroup();
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: &mut Tag) -> Next {
        self.before_token();
        let name = self.tree.names.get(&tag.name);
        if self.is_foreign(Some(name), false)
            && let Some(Done(next)) = self.start_foreign(name, tag)
        {
            return next;
        }
        loop {
            if let Done(next) = self.start_by(self.tree.mode, name, tag) {
                return next;
            }
        }
    }

    fn end(&mut self, tag: &mut Tag) -> Next {
        self.before_token();
        let name = self.tree.names.get(&tag.name);
        if self.is_foreign(None, false)
            && let Some(Done(next)) = self.end_foreign(name)
        {
            return next;
        }
        loop {
            if let Done(next) = self.end_by(self.tree.mode, name) {
                return next;
            }
        }
    }

    fn comment(&mut self, text: String) {
        self.before_token();
        self.put_data(NodeData::Comment(text));
    }

    fn instruction(&mut self, target: String, data: String) {
        self.before_token();
        self.put_data(NodeData::ProcessingInstruction { target, data });
    }

    fn doctype(&mut self, d: Doctype) {
        self.before_token();
        if self.tree.mode != Mode::Initial {
            return;
        }
        self.tree.mode = Mode::BeforeHtml;
        if !self.tree.srcdoc {
            self.doc.quirks = quirks(&d);
        }
        let root = self.doc.root();
        let taken = self.doc.children(root).any(|n| {
            matches!(
                self.doc.node(n).data,
                NodeData::Doctype { .. } | NodeData::Element(_)
            )
        });
        if !taken {
            let node = self.doc.create(NodeData::Doctype {
                name: d.name.unwrap_or_default(),
                public_id: d.public.unwrap_or_default(),
                system_id: d.system.unwrap_or_default(),
            });
            self.doc.append(root, node);
        }
    }

    fn eof(&mut self) {
        self.before_token();
        while self.eof_by(self.tree.mode) {}
        self.pop_to(0);
        self.tree.formatting.clear();
        self.tree.head = None;
        self.tree.form = None;
    }

    fn foreign(&self) -> bool {
        let e = self.tree.adjusted();
        e.is_some_and(|e| e.inside != Namespace::Html)
    }
}

fn quirks(d: &Doctype) -> QuirksMode {
    const QUIRKS: [&str; 55] = [
        "+//silmaril//dtd html pro v0r11 19970101//",
        "-//as//dtd html 3.0 aswedit + extensions//",
        "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
        "-//ietf//dtd html 2.0 level 1//",
        "-//ietf//dtd html 2.0 level 2//",
        "-//ietf//dtd html 2.0 strict level 1//",
        "-//ietf//dtd html 2.0 strict level 2//",
        "-//ietf//dtd html 2.0 strict//",
        "-//ietf//dtd html 2.0//",
        "-//ietf//dtd html 2.1e//",
        "-//ietf//dtd html 3.0//",
        "-//ietf//dtd html 3.2 final//",
        "-//ietf//dtd html 3.2//",
        "-//ietf//dtd html 3//",
        "-//ietf//dtd html level 0//",
        "-//ietf//dtd html level 1//",
        "-//ietf//dtd html level 2//",
        "-//ietf//dtd html level 3//",
        "-//ietf//dtd html strict level 0//",
        "-//ietf//dtd html strict level 1//",
        "-//ietf//dtd html strict level 2//",
        "-//ietf//dtd html strict level 3//",
        "-//ietf//dtd html strict//",
        "-//ietf//dtd html//",
        "-//metrius//dtd metrius presentational//",
        "-//microsoft//dtd internet explorer 2.0 html strict//",
        "-//microsoft//dtd internet explorer 2.0 html//",
        "-//microsoft//dtd internet explorer 2.0 tables//",
        "-//microsoft//dtd internet explorer 3.0 html strict//",
        "-//microsoft//dtd internet explorer 3.0 html//",
        "-//microsoft//dtd internet explorer 3.0 tables//",
        "-//netscape comm. corp.//dtd html//",
        "-//netscape comm. corp.//dtd strict html//",
        "-//o'reilly and associates//dtd html 2.0//",
        "-//o'reilly and associates//dtd html extended 1.0//",
        "-//o'reilly and associates//dtd html extended relaxed 1.0//",
        "-//sq//dtd html 2.0 hotmetal + extensions//",
        "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
        "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
        "-//spyglass//dtd html 2.0 extended//",
        "-//sun microsystems corp.//dtd hotjava html//",
        "-//sun microsystems corp.//dtd hotjava strict html//",
        "-//w3c//dtd html 3 1995-03-24//",
        "-//w3c//dtd html 3.2 draft//",
        "-//w3c//dtd html 3.2 final//",
        "-//w3c//dtd html 3.2//",
        "-//w3c//dtd html 3.2s draft//",
        "-//w3c//dtd html 4.0 frameset//",
        "-//w3c//dtd html 4.0 transitional//",
        "-//w3c//dtd html experimental 19960712//",
        "-//w3c//dtd html experimental 970421//",
        "-//w3c//dtd w3 html//",
        "-//w3o//dtd w3 html 3.0//",
        "-//webtechs//dtd mozilla html 2.0//",
        "-//webtechs//dtd mozilla html//",
    ];
    let public = d.public.as_deref().map(str::to_ascii_lowercase);
    let system = d.system.as_deref().map(str::to_ascii_lowercase);
    let begins = |p: &str| public.as_deref().is_some_and(|id| id.starts_with(p));
    let html4 = begins("-//w3c//dtd html 4.01 frameset//")
        || begins("-//w3c//dtd html 4.01 transitional//");
    let no_system = system.as_deref().unwrap_or_default().is_empty();
    if d.force_quirks
        || d.name.as_deref() != Some("html")
        || matches!(
            public.as_deref(),
            Some(
                "-//w3o//dtd w3 html strict 3.0//en//"
                    | "-/w3c/dtd html 4.0 transitional/en"
                    | "html"
            )
        )
        || system.as_deref() == Some("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd")
        || QUIRKS.iter().any(|p| begins(p))
        || html4 && no_system
    {
        QuirksMode::Quirks
    } else if html4
        || begins("-//w3c//dtd xhtml 1.0 frameset//")
        || begins("-//w3c//dtd xhtml 1.0 transitional//")
    {
        QuirksMode::LimitedQuirks
    } else {
        QuirksMode::NoQuirks
    }
}
