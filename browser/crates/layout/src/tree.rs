//! From the document to boxes: which ones there are and which one is inside which, with the anonymous ones that the
//! standards ask for. Nothing is measured here.
use crate::{
    Resources, forms,
    inline::{Builder, Inline, inherit},
    replaced,
};
use lb_css::{
    ComputedStyle, Length, Piece, Pseudo, Styles,
    style::{
        BoxSizing, Content, ContentItem, Direction, Display, Float, Hyphens, Image, LengthOrAuto,
        LineBreak, ListPosition, Overflow, Position, Size, TextCase, TextOverflow, TextWrapMode,
        UserSelect, WhiteSpaceCollapse,
    },
};
use lb_dom::{Document, Namespace, NodeData, NodeId};
use lb_text::{Language, Speech};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// In the order of the document, that is the one in which things are painted when nothing else decides.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct BoxId(pub u32);

impl BoxId {
    pub const ROOT: Self = Self(0);
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// With blocks inside, or with lines if it has `inline`.
    Block,
    Flex,
    Grid,
    Table,
    Caption,
    ColumnGroup,
    Column,
    RowGroup,
    Row,
    Cell,
    /// Lives in the lines of its container.
    Inline,
    /// With a content that CSS does not lay out.
    Replaced(Replaced),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Replaced {
    Image,
    /// The image of a `::before`, or the one that stands for a whole element.
    Generated,
    Svg,
    /// `<iframe>`, `<object>`…: a frame that somebody else fills.
    Frame,
    Field,
    TextArea,
    Select,
    Check,
    Range,
    Progress,
    Meter,
    ColorField,
}

pub struct LayoutBox {
    /// The element; `None` in the anonymous ones.
    pub node: Option<NodeId>,
    pub pseudo: Option<Pseudo>,
    pub style: Arc<ComputedStyle>,
    pub kind: Kind,
    pub parent: Option<BoxId>,
    /// Those that are laid out as blocks, also floating or out of flow.
    pub children: Vec<BoxId>,
    pub inline: Option<Box<Inline>>,
    /// The one that floats to the left of a list item.
    pub marker: Option<BoxId>,
    /// The closest box that places what is `absolute` inside of this one, and the one for `fixed`.
    pub absolute_in: BoxId,
    pub fixed_in: BoxId,
    /// The name of its element, if it is of HTML.
    pub tag: Option<Box<str>>,
    /// If it is a piece of a generated content.
    pub image: Option<Image>,
}

impl LayoutBox {
    pub fn is_float(&self) -> bool {
        self.style.layout.float != Float::None && !self.is_out_of_flow()
    }
    pub fn is_out_of_flow(&self) -> bool {
        matches!(
            self.style.layout.position,
            Position::Absolute | Position::Fixed
        )
    }
    pub fn is_in_flow(&self) -> bool {
        !self.is_float() && !self.is_out_of_flow()
    }
    pub fn is_replaced(&self) -> bool {
        matches!(self.kind, Kind::Replaced(_))
    }
}

#[derive(Default)]
pub struct Tree {
    pub boxes: Vec<LayoutBox>,
    /// By node: the first box of each one.
    pub of_node: Vec<Option<BoxId>>,
    pub quirks: bool,
    /// The place of each text in the document.
    pub text_order: HashMap<NodeId, u32>,
    /// Those with `user-select: none`: neither marked nor copied.
    pub fixed_text: HashSet<NodeId>,
}

impl Tree {
    pub fn get(&self, id: BoxId) -> &LayoutBox {
        &self.boxes[id.index()]
    }
    /// The `overflow` of `<html>`, or else that of `<body>`, is that of the window: the box itself cuts nothing.
    fn free_viewport(&mut self) {
        let visible = |b: &LayoutBox| {
            let l = &b.style.layout;
            l.overflow_x == Overflow::Visible && l.overflow_y == Overflow::Visible
        };
        let Some(html) = self.get(BoxId::ROOT).children.first().copied() else {
            return;
        };
        let body = || {
            let mut all = self.get(html).children.iter().copied();
            all.find(|b| self.get(*b).tag.as_deref() == Some("body"))
        };
        let Some(id) = (if visible(self.get(html)) {
            body().filter(|b| !visible(self.get(*b)))
        } else {
            Some(html)
        }) else {
            return;
        };
        let mut s = (*self.get(id).style).clone();
        let l = Arc::make_mut(&mut s.layout);
        (l.overflow_x, l.overflow_y) = (Overflow::Visible, Overflow::Visible);
        self.boxes[id.index()].style = Arc::new(s);
    }

    pub fn of(&self, node: NodeId) -> Option<BoxId> {
        // The index can be of another node by now; the whole id cannot.
        let id = self.of_node.get(node.index()).copied().flatten()?;
        (self.get(id).node == Some(node)).then_some(id)
    }
}

/// `contenteditable`, if the element says something of it.
pub fn says_editable(doc: &Document, n: NodeId) -> Option<bool> {
    let t = doc.element(n)?.attribute("contenteditable")?.trim();
    match t.to_ascii_lowercase().as_str() {
        "" | "true" | "plaintext-only" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// The outermost element that is written in as a whole, of the one where `n` is.
pub fn editing_host(doc: &Document, n: NodeId) -> Option<NodeId> {
    let mut host = None;
    for a in std::iter::once(n).chain(doc.ancestors(n)) {
        match says_editable(doc, a) {
            Some(true) => host = Some(a),
            Some(false) => break,
            None => {}
        }
    }
    host
}

fn is_empty(doc: &Document, n: NodeId) -> bool {
    doc.children(n).all(|c| match &doc.node(c).data {
        NodeData::Text(t) => t.trim_ascii().is_empty(),
        NodeData::Element(_) => false,
        _ => true,
    })
}

/// If its children are placed with respect to it although they are out of flow.
pub fn holds_absolute(s: &ComputedStyle) -> bool {
    s.is_positioned() || holds_fixed(s)
}
pub fn holds_fixed(s: &ComputedStyle) -> bool {
    let e = &s.effects;
    s.is_transformed()
        || e.perspective.is_some()
        || !e.filter.is_empty()
        || !e.backdrop_filter.is_empty()
        || s.layout.contain.layout
        || s.layout.contain.paint
        || e.will_change
            .iter()
            .any(|w| matches!(&**w, "transform" | "perspective" | "filter"))
}

/// What is open while the document is traversed.
struct Open {
    kind: OpenKind,
    style: Arc<ComputedStyle>,
    /// The box where the children go: in an inline, that of its container.
    target: BoxId,
    /// Made up to follow the rules of tables.
    anonymous: bool,
    /// Only in containers: lines not yet put in their place.
    lines: Option<Builder>,
    /// Only in containers: the inlines open inside, that go on after a block.
    inlines: Vec<BoxId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenKind {
    Container,
    Inline(BoxId),
    Contents,
}

pub struct TreeBuilder<'a> {
    document: &'a Document,
    styles: &'a Styles,
    resources: &'a dyn Resources,
    tree: Tree,
    open: Vec<Open>,
    /// The `::first-letter` that nobody has taken yet: whose it is, its style, and how many were open.
    letter: Option<(NodeId, Arc<ComputedStyle>, usize)>,
    /// Some spaces after an anonymous table: they count if there is text after them.
    spaces: bool,
}

enum Step {
    Enter(NodeId),
    Leave(NodeId, usize),
}

impl<'a> TreeBuilder<'a> {
    /// `inside` is the `<foreignObject>` whose content is laid out by itself, instead of the whole document.
    pub fn build(
        document: &'a Document,
        styles: &'a Styles,
        resources: &'a dyn Resources,
        inside: Option<NodeId>,
    ) -> Tree {
        let given = inside.and_then(|n| styles.get(n));
        let initial = match given {
            Some(s) => s.anonymous(Display::Block),
            None => ComputedStyle::initial().anonymous(Display::Block),
        };
        let initial = Arc::new(initial);
        let mut b = Self {
            document,
            styles,
            resources,
            tree: Tree {
                boxes: vec![],
                of_node: vec![],
                quirks: document.quirks == lb_dom::QuirksMode::Quirks,
                text_order: HashMap::new(),
                fixed_text: HashSet::new(),
            },
            open: vec![],
            letter: None,
            spaces: false,
        };
        b.push_box(None, None, initial.clone(), Kind::Block, None);
        b.open.push(Open {
            kind: OpenKind::Container,
            style: initial,
            target: BoxId::ROOT,
            anonymous: false,
            lines: None,
            inlines: vec![],
        });
        let mut steps: Vec<Step> = vec![];
        let children = |steps: &mut Vec<Step>, n: NodeId| {
            let all = lb_css::flat_children(document, n);
            steps.extend(all.into_iter().rev().map(Step::Enter));
        };
        children(&mut steps, inside.unwrap_or(document.root()));
        // If the text inside of each one that is open can be selected.
        let mut selects = vec![true];
        while let Some(s) = steps.pop() {
            let can = selects.last() != Some(&false);
            match s {
                Step::Enter(n) => match &document.node(n).data {
                    NodeData::Text(t) => {
                        b.text(n, t);
                        if !can {
                            b.tree.fixed_text.insert(n);
                        }
                    }
                    NodeData::Element(_) => {
                        if let Some(depth) = b.enter(n) {
                            steps.push(Step::Leave(n, depth));
                            children(&mut steps, n);
                            let how = styles.get(n).map(|s| s.layout.user_select);
                            selects.push(match how.unwrap_or(UserSelect::Auto) {
                                _ if says_editable(document, n) == Some(true) => true,
                                UserSelect::Auto => can,
                                how => how != UserSelect::None,
                            });
                        }
                    }
                    _ => {}
                },
                Step::Leave(n, depth) => {
                    selects.pop();
                    b.generated(n, Pseudo::After);
                    b.leave(depth);
                }
            }
        }
        b.close_to(0);
        b.first_lines();
        if inside.is_none() {
            b.tree.free_viewport();
        }
        b.tree
    }

    /// `::first-line` goes to the lines where it is seen, that can be those of a block inside.
    fn first_lines(&mut self) {
        for n in 0..self.tree.boxes.len() {
            let b = &self.tree.boxes[n];
            let field = b.parent.is_some_and(|p| self.tree.get(p).is_replaced());
            let block = matches!(b.kind, Kind::Block | Kind::Cell | Kind::Caption);
            if !block || b.pseudo.is_some() || field {
                continue;
            }
            let Some(style) = b
                .node
                .and_then(|n| self.styles.pseudo(n, Pseudo::FirstLine))
            else {
                continue;
            };
            let mut at = BoxId(n as u32);
            let found = loop {
                let b = self.tree.get(at);
                if let Some(i) = &b.inline {
                    break i.has_content;
                }
                let mut inside = b
                    .children
                    .iter()
                    .filter(|c| self.tree.get(**c).is_in_flow());
                match inside.next() {
                    Some(c) if self.tree.get(*c).kind == Kind::Block => at = *c,
                    _ => break false,
                }
            };
            if !found {
                continue;
            }
            let block = self.tree.boxes[n].style.clone();
            let inner = self.tree.get(at).style.clone();
            let dress = |s: &ComputedStyle| inherit(s, &inner, &block, style);
            let mut line = dress(&inner).anonymous(Display::Inline);
            line.background = style.background.clone();
            line.content = style.content.clone();
            let line = Arc::new(line);
            let Some(mut inline) = self.tree.boxes[at.index()].inline.take() else {
                continue;
            };
            let id = match &inline.first {
                Some(f) => {
                    self.tree.boxes[f.id.index()].style = line.clone();
                    f.id
                }
                None => {
                    let pseudo = Some(Pseudo::FirstLine);
                    self.push_box(None, pseudo, line.clone(), Kind::Inline, Some(at))
                }
            };
            inline.set_first(id, &line, &|b| self.tree.get(b).style.clone(), &dress);
            self.tree.boxes[at.index()].inline = Some(inline);
        }
    }

    fn push_box(
        &mut self,
        node: Option<NodeId>,
        pseudo: Option<Pseudo>,
        style: Arc<ComputedStyle>,
        kind: Kind,
        parent: Option<BoxId>,
    ) -> BoxId {
        let id = BoxId(self.tree.boxes.len() as u32);
        let (absolute_in, fixed_in) = parent.map_or((id, id), |p| {
            let b = self.tree.get(p);
            // An inline can be the one that places, but it cannot be transformed.
            let boxed = b.kind != Kind::Inline;
            (
                if holds_absolute(&b.style) && (boxed || b.style.is_positioned()) {
                    p
                } else {
                    b.absolute_in
                },
                if boxed && holds_fixed(&b.style) {
                    p
                } else {
                    b.fixed_in
                },
            )
        });
        if let (Some(n), None) = (node, pseudo) {
            let v = &mut self.tree.of_node;
            if v.len() <= n.index() {
                v.resize(n.index() + 1, None);
            }
            v[n.index()].get_or_insert(id);
        }
        let tag = node
            .filter(|_| pseudo.is_none())
            .and_then(|n| self.document.element(n))
            .filter(|e| e.namespace == Namespace::Html)
            .map(|e| e.name.as_str().into());
        self.tree.boxes.push(LayoutBox {
            node,
            tag,
            pseudo,
            style,
            kind,
            parent,
            children: vec![],
            inline: None,
            marker: None,
            absolute_in,
            fixed_in,
            image: None,
        });
        id
    }

    /// The container in which things are being put now.
    fn container(&self) -> usize {
        self.open
            .iter()
            .rposition(|o| o.kind == OpenKind::Container)
            .unwrap_or(0)
    }

    fn target(&self) -> BoxId {
        self.open[self.container()].target
    }

    /// The box that a new child has as its parent: the innermost inline or the container.
    fn parent_box(&self) -> BoxId {
        for o in self.open.iter().rev() {
            match o.kind {
                OpenKind::Inline(b) => return b,
                OpenKind::Container => return o.target,
                OpenKind::Contents => {}
            }
        }
        BoxId::ROOT
    }

    fn style_now(&self) -> Arc<ComputedStyle> {
        self.open
            .last()
            .map_or_else(Default::default, |o| o.style.clone())
    }

    /// Closes the anonymous table boxes that do not admit this child, and opens those it needs.
    fn make_room(&mut self, child: Option<Kind>) {
        // What is opened here is not closed again here, or it would never end.
        let mut opened = false;
        loop {
            let i = self.container();
            let (kind, anonymous) = (
                self.tree.get(self.open[i].target).kind,
                self.open[i].anonymous,
            );
            let internal = matches!(
                child,
                Some(
                    Kind::Row
                        | Kind::RowGroup
                        | Kind::Cell
                        | Kind::Caption
                        | Kind::Column
                        | Kind::ColumnGroup
                )
            );
            let fits = match kind {
                Kind::Table => matches!(
                    child,
                    Some(
                        Kind::Row
                            | Kind::RowGroup
                            | Kind::Caption
                            | Kind::Column
                            | Kind::ColumnGroup
                    )
                ),
                Kind::RowGroup => child == Some(Kind::Row),
                Kind::Row => child == Some(Kind::Cell),
                Kind::ColumnGroup => true,
                _ => !internal,
            };
            if fits {
                self.spaces = false;
                return;
            }
            // In a real table, the text that follows a loose cell goes in the same row.
            let same_row = kind == Kind::Row && !internal && {
                let real = self.open[..i]
                    .iter()
                    .rev()
                    .find(|o| o.kind == OpenKind::Container && !o.anonymous);
                real.is_some_and(|o| {
                    matches!(self.tree.get(o.target).kind, Kind::Table | Kind::RowGroup)
                })
            };
            if anonymous
                && !same_row
                && !opened
                && i + 1 == self.open.len()
                && !(kind == Kind::Table && child == Some(Kind::Cell))
            {
                self.close_top();
                if self.spaces && kind == Kind::Table {
                    self.spaces = false;
                    if matches!(child, None | Some(Kind::Inline)) {
                        let style = self.style_now();
                        let i = self.container();
                        self.lines(i).text(None, " ", &style);
                    }
                }
                continue;
            }
            opened = true;
            let (kind, display) = match kind {
                Kind::Table | Kind::RowGroup => (Kind::Row, Display::TableRow),
                Kind::Row => (Kind::Cell, Display::TableCell),
                _ if i + 1 < self.open.len() => (Kind::Table, Display::InlineTable),
                _ => (Kind::Table, Display::Table),
            };
            let style = Arc::new(self.style_now().anonymous(display));
            let id = self.push_box(None, None, style.clone(), kind, Some(self.parent_box()));
            self.attach(id);
            self.open.push(Open {
                kind: OpenKind::Container,
                style,
                target: id,
                anonymous: true,
                lines: None,
                inlines: vec![],
            });
        }
    }

    /// Puts a box in the current container: in its lines or among its blocks.
    fn attach(&mut self, id: BoxId) {
        let i = self.container();
        let target = self.open[i].target;
        let b = self.tree.get(id);
        let (inline, moved) = (b.style.layout.display.is_inline(), !b.is_in_flow());
        let items = matches!(self.tree.get(target).kind, Kind::Flex | Kind::Grid);
        if items {
            self.finish_lines(i);
            self.tree.boxes[target.index()].children.push(id);
        } else if moved {
            match &mut self.open[i].lines {
                Some(l) if l.has_items() => l.moved(id, b.is_float()),
                _ => self.tree.boxes[target.index()].children.push(id),
            }
        } else if inline {
            self.lines(i).atomic(id);
        } else {
            self.finish_lines(i);
            self.tree.boxes[target.index()].children.push(id);
        }
    }

    fn lines(&mut self, i: usize) -> &mut Builder {
        let o = &mut self.open[i];
        if o.lines.is_none() {
            let mut l = Builder::new(&o.style);
            for b in &o.inlines {
                l.open(*b, &self.tree.get(*b).style, false);
            }
            o.lines = Some(l);
        }
        o.lines.get_or_insert_with(|| Builder::new(&o.style))
    }

    /// What there was in lines becomes an anonymous block, because a block comes now.
    fn finish_lines(&mut self, i: usize) {
        let Some(mut l) = self.open[i].lines.take() else {
            return;
        };
        for b in self.open[i].inlines.iter().rev() {
            l.close(*b, &self.tree.get(*b).style, false);
        }
        let target = self.open[i].target;
        let items = matches!(self.tree.get(target).kind, Kind::Flex | Kind::Grid);
        if !l.is_worth_it() || (items && l.is_blank()) {
            return;
        }
        let around = &self.tree.get(target).style;
        let mut style = around.anonymous(Display::Block);
        // Only the first line of the container is indented.
        let after = (self.tree.get(target).children.iter()).any(|c| self.tree.get(*c).is_in_flow());
        if after && !items && !style.text.indent.each_line {
            Arc::make_mut(&mut style.text).indent = Default::default();
        }
        // It does not inherit, but it is there where the lines of its container are cut.
        if around.layout.text_overflow != TextOverflow::Clip
            && around.layout.overflow_x != Overflow::Visible
            && !items
        {
            let l = Arc::make_mut(&mut style.layout);
            l.text_overflow = around.layout.text_overflow.clone();
        }
        let style = Arc::new(style);
        let id = self.push_box(None, None, style, Kind::Block, Some(target));
        self.tree.boxes[id.index()].inline = Some(Box::new(l.finish()));
        self.tree.boxes[target.index()].children.push(id);
    }

    fn close_top(&mut self) {
        let last = self.open.len() - 1;
        match self.open[last].kind {
            OpenKind::Contents => {}
            OpenKind::Inline(b) => {
                let i = self.container();
                let style = self.tree.get(b).style.clone();
                self.lines(i).close(b, &style, true);
                self.open[i].inlines.pop();
            }
            OpenKind::Container => {
                let target = self.open[last].target;
                let alone = self.tree.get(target).children.is_empty()
                    && self.tree.get(target).kind != Kind::Flex
                    && self.tree.get(target).kind != Kind::Grid;
                if alone {
                    if let Some(l) = self.open[last].lines.take()
                        && l.is_worth_it()
                    {
                        self.tree.boxes[target.index()].inline = Some(Box::new(l.finish()));
                    }
                } else {
                    self.finish_lines(last);
                }
            }
        }
        self.open.pop();
    }

    fn close_to(&mut self, depth: usize) {
        while self.open.len() > depth {
            self.close_top();
        }
        self.letter.take_if(|l| l.2 > depth);
    }

    /// Closes the element that was opened there. The anonymous boxes that `display: contents` needed stay for what
    /// comes after it.
    fn leave(&mut self, depth: usize) {
        if self.open.get(depth).map(|o| o.kind) != Some(OpenKind::Contents) {
            return self.close_to(depth);
        }
        while self.open.len() > depth + 1 && self.open.last().is_some_and(|o| !o.anonymous) {
            self.close_top();
        }
        self.open.remove(depth);
        self.letter.take_if(|l| l.2 > depth);
    }

    fn text(&mut self, node: NodeId, text: &str) {
        if text.is_empty() {
            return;
        }
        let style = self.style_now();
        let i = self.container();
        let kind = self.tree.get(self.open[i].target).kind;
        let blank = text
            .bytes()
            .all(|b| matches!(b, b' ' | b'\n' | b'\t' | b'\r' | 12));
        match kind {
            Kind::Table | Kind::RowGroup | Kind::Row if blank => {
                self.spaces = self.open[i].anonymous;
                return;
            }
            Kind::ColumnGroup | Kind::Column => return,
            _ => {}
        }
        self.make_room(None);
        let n = self.tree.text_order.len() as u32;
        self.tree.text_order.insert(node, n);
        self.write(Some(node), text, &style);
    }

    /// Of the text of a node, if its words can be cut by themselves.
    fn language(&self, node: Option<NodeId>, style: &ComputedStyle) -> Option<Language> {
        if style.text.hyphens != Hyphens::Auto {
            return None;
        }
        Language::from_tag(self.tag(node)?)
    }

    fn tag(&self, node: Option<NodeId>) -> Option<&str> {
        let d = self.document;
        d.ancestors(node?).take(2000).find_map(|n| {
            let e = d.element(n)?;
            e.attribute("lang").or_else(|| e.attribute("xml:lang"))
        })
    }

    /// What a text is written in, if it changes something of it.
    fn speech(&self, node: Option<NodeId>, text: &str, style: &ComputedStyle) -> Speech {
        let far = |c: char| c >= '\u{2e80}';
        let matters = style.text.transform.case != TextCase::None
            || style.text.line_break == LineBreak::Loose
            || text.contains(far);
        let tag = matters.then(|| self.tag(node)).flatten();
        tag.map_or(Speech::Other, Speech::from_tag)
    }

    /// Text in the current lines, with its first letter apart if somebody wants it.
    fn write(&mut self, node: Option<NodeId>, text: &str, style: &Arc<ComputedStyle>) {
        let mut from = 0;
        if let Some((owner, letter, depth)) = self.letter.clone()
            && self.is_first_line(depth)
            && let Some(range) = first_letter(text)
        {
            self.letter = None;
            let i = self.container();
            self.lines(i).text(node, &text[..range.start], style);
            let open = self.open.len();
            self.open_box(owner, Some(Pseudo::FirstLetter), letter, None);
            let style = self.style_now();
            let i = self.container();
            let l = self.lines(i);
            l.before = range.start;
            l.text(node, &text[range.clone()], &style);
            l.before = 0;
            self.close_to(open);
            from = range.end;
        }
        let i = self.container();
        let language = self.language(node, style);
        let speech = self.speech(node, text, style);
        let around = self.parent_box();
        // Inside of `display: contents` its letters can be of another size, and that has to be seen in its line.
        let apart = self
            .open
            .last()
            .is_some_and(|o| o.kind == OpenKind::Contents)
            && self.tree.get(around).style.font != style.font
            && !text.trim().is_empty();
        let apart = apart.then(|| {
            let s = Arc::new(style.anonymous(Display::Inline));
            let id = self.push_box(None, None, s.clone(), Kind::Inline, Some(around));
            (id, s)
        });
        let l = self.lines(i);
        if let Some((id, s)) = &apart {
            l.open(*id, s, true);
        }
        (l.before, l.language, l.speech) = (from, language, speech);
        l.text(node, &text[from..], style);
        (l.before, l.language, l.speech) = (0, None, Speech::Other);
        if let Some((id, s)) = &apart {
            l.close(*id, s, true);
        }
    }

    /// If what is written now is in the first line of what was open at that depth: not in a float or in something
    /// that is a single thing in the line.
    fn is_first_line(&self, depth: usize) -> bool {
        self.open.len() >= depth
            && self.open[depth..].iter().all(|o| {
                let b = self.tree.get(o.target);
                o.kind != OpenKind::Container
                    || (b.kind == Kind::Block
                        && b.is_in_flow()
                        && !b.style.layout.display.is_inline())
            })
    }

    /// If there is something inside to go through, where it has been opened: the anonymous boxes made for it stay for
    /// what comes next.
    fn enter(&mut self, node: NodeId) -> Option<usize> {
        let style = self.styles.get(node).cloned()?;
        let e = self.document.element(node)?;
        if e.namespace == Namespace::Html && style.layout.display != Display::None {
            let i = self.container();
            match e.name.as_str() {
                "br" if style.layout.display != Display::Contents => {
                    self.make_room(None);
                    let i2 = self.container();
                    let edited = editing_host(self.document, node).is_some();
                    if edited {
                        self.lines(i2).trim_space();
                        self.place(node, i2, &style);
                    }
                    self.push_box(
                        Some(node),
                        None,
                        style.clone(),
                        Kind::Inline,
                        Some(self.parent_box()),
                    );
                    self.lines(i2).line_break(style.layout.clear);
                    return None;
                }
                "wbr" => {
                    self.lines(i).text(None, "\u{200b}", &style);
                    return None;
                }
                _ => {}
            }
        }
        // Without its image, and without a place kept for it, its text is all there is.
        let alt = match e.name.as_str() {
            "img" if e.attribute("width").is_none() && e.attribute("height").is_none() => {
                e.attribute("alt").unwrap_or_default().trim()
            }
            _ => "",
        };
        let instead = match &style.content.content {
            Content::Items(items, _) if style.layout.display != Display::Contents => {
                match &items[..] {
                    [ContentItem::Image(i)] => replaced::instead(self.resources, i, &style),
                    _ => None,
                }
            }
            _ => None,
        };
        let inside = match style.layout.display {
            Display::None => return None,
            _ if instead.is_some() => Some(Replaced::Generated),
            _ => match e.name.as_str() {
                "object" | "embed" if self.resources.picture(node).is_some() => {
                    Some(Replaced::Image)
                }
                "img" if !alt.is_empty() && self.resources.picture(node).is_none() => None,
                _ => replaced_kind(self.document, node),
            },
        };
        let has_children = inside.is_none();
        let n = self.tree.boxes.len();
        self.open_box(node, None, style, inside);
        if instead.is_some()
            && let Some(b) = (self.tree.boxes[n..].iter_mut())
                .find(|b| b.kind == Kind::Replaced(Replaced::Generated))
        {
            b.image = instead;
        }
        let depth = self.open.len() - 1;
        if e.namespace == Namespace::Html && has_children {
            let label = match e.name.as_str() {
                "optgroup" => e.attribute("label").unwrap_or_default(),
                "option" => e.attribute("label").unwrap_or_default(),
                "img" => alt,
                _ => "",
            };
            if !label.is_empty() {
                let style = self.style_now();
                let i = self.container();
                self.lines(i).text(None, label, &style);
                if e.name == "option" {
                    self.close_top();
                    return None;
                }
            }
        }
        // What can be written in has a line, and a place for the caret, before there is anything.
        if has_children
            && says_editable(self.document, node) == Some(true)
            && self.open[depth].kind == OpenKind::Container
            && self.tree.get(self.open[depth].target).kind != Kind::Table
            && is_empty(self.document, node)
        {
            let style = self.style_now();
            self.place(node, depth, &style);
        }
        if has_children {
            self.generated(node, Pseudo::Before);
        }
        has_children.then_some(depth)
    }

    /// Where the caret can be although there is no text.
    fn place(&mut self, node: NodeId, container: usize, style: &Arc<ComputedStyle>) {
        let n = self.tree.text_order.len() as u32;
        self.tree.text_order.insert(node, n);
        self.lines(container).field(node, "", style);
    }

    /// Opens it, unless it is replaced: then it is already finished.
    fn open_box(
        &mut self,
        node: NodeId,
        pseudo: Option<Pseudo>,
        style: Arc<ComputedStyle>,
        replaced: Option<Replaced>,
    ) {
        let l = &style.layout;
        let display = l.display;
        if display == Display::Contents && replaced.is_none() {
            let target = self.target();
            self.open.push(Open {
                kind: OpenKind::Contents,
                style,
                target,
                anonymous: false,
                lines: None,
                inlines: vec![],
            });
            return;
        }
        let kind = match (replaced, display) {
            (Some(r), _) => Kind::Replaced(r),
            (_, Display::Flex | Display::InlineFlex) => Kind::Flex,
            (_, Display::Grid | Display::InlineGrid) => Kind::Grid,
            (_, Display::Table | Display::InlineTable) => Kind::Table,
            (_, Display::TableCaption) => Kind::Caption,
            (_, Display::TableColumnGroup) => Kind::ColumnGroup,
            (_, Display::TableColumn) => Kind::Column,
            (_, Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup) => {
                Kind::RowGroup
            }
            (_, Display::TableRow) => Kind::Row,
            (_, Display::TableCell) => Kind::Cell,
            (
                _,
                Display::Inline
                | Display::InlineListItem
                | Display::Ruby
                | Display::RubyBase
                | Display::RubyText
                | Display::RubyBaseContainer
                | Display::RubyTextContainer
                | Display::Math,
            ) => Kind::Inline,
            _ => Kind::Block,
        };
        self.make_room(Some(kind));
        let parent = self.parent_box();
        let id = self.push_box(Some(node), pseudo, style.clone(), kind, Some(parent));
        if kind == Kind::Inline {
            let i = self.container();
            self.lines(i).open(id, &style, true);
            let mark = display.is_list_item() && replaced.is_none();
            let around = style.clone();
            self.open[i].inlines.push(id);
            let target = self.open[i].target;
            self.open.push(Open {
                kind: OpenKind::Inline(id),
                style,
                target,
                anonymous: false,
                lines: None,
                inlines: vec![],
            });
            if mark {
                self.marker(node, pseudo, id, &around);
            }
            return;
        }
        self.attach(id);
        if kind == Kind::Inline || replaced.is_some() {
            // It is the first thing of the line, and it is not a letter.
            self.letter.take_if(|l| l.2 <= self.open.len());
        }
        if let Some(r) = replaced {
            if matches!(r, Replaced::Field | Replaced::TextArea | Replaced::Select) {
                self.field(node, id, r, &style);
            }
            if r == Replaced::Range {
                self.slider(node, id, &style);
            }
            return;
        }
        self.open.push(Open {
            kind: OpenKind::Container,
            style: style.clone(),
            target: id,
            anonymous: false,
            lines: None,
            inlines: vec![],
        });
        if display.is_list_item() {
            self.marker(node, pseudo, id, &style);
        }
        if pseudo.is_none()
            && matches!(kind, Kind::Block | Kind::Cell | Kind::Caption)
            && let Some(s) = self.styles.pseudo(node, Pseudo::FirstLetter)
        {
            self.letter = Some((node, s.clone(), self.open.len()));
        }
    }

    /// The pieces of a `<input type="range">` that a page has given its own styles: the track, with the thumb inside.
    fn slider(&mut self, node: NodeId, id: BoxId, style: &ComputedStyle) {
        let piece = |p| self.styles.pseudo(node, p).cloned();
        let (track, thumb) = (piece(Pseudo::SliderTrack), piece(Pseudo::SliderThumb));
        if track.is_none() && thumb.is_none() {
            return;
        }
        let block = |s: Option<Arc<ComputedStyle>>| {
            let mut s = s.map_or_else(|| style.anonymous(Display::FlowRoot), |s| (*s).clone());
            let l = Arc::make_mut(&mut s.layout);
            l.display = Display::FlowRoot;
            l.position = Position::Relative;
            l.float = Default::default();
            s
        };
        let (track, mut thumb) = (block(track), block(thumb));
        let px = |v: f32| LengthOrAuto::Length(Length::px(v));
        let side = |l: &Length| l.resolve(0.0).max(0.0);
        let width = match &thumb.layout.width {
            Size::Length(w) => w.resolve(0.0).max(0.0),
            _ => 16.0,
        };
        let edges = if thumb.layout.box_sizing == BoxSizing::BorderBox {
            0.0
        } else {
            side(&thumb.layout.padding.left)
                + side(&thumb.layout.padding.right)
                + side(&thumb.border.width.left)
                + side(&thumb.border.width.right)
        };
        let mut at = forms::done(self.document, self.resources, node);
        if style.text.direction == Direction::Rtl {
            at = 1.0 - at;
        }
        let l = Arc::make_mut(&mut thumb.layout);
        l.width = Size::Length(Length::px(width));
        if l.height == Size::Auto {
            l.height = Size::Length(Length::px(width));
        }
        // As far as it can go without coming out by either side.
        l.inset.left = LengthOrAuto::Length(Length::percent(at));
        l.inset.right = LengthOrAuto::Auto;
        l.margin.left = px(-at * (width + edges));
        l.margin.right = LengthOrAuto::Auto;
        let mut out = id;
        for (p, s) in [(Pseudo::SliderTrack, track), (Pseudo::SliderThumb, thumb)] {
            let b = self.push_box(Some(node), Some(p), Arc::new(s), Kind::Block, Some(out));
            self.tree.boxes[out.index()].children.push(b);
            out = b;
        }
    }

    /// The box with the text of a field, that is cut and scrolls by itself.
    fn field(&mut self, node: NodeId, id: BoxId, kind: Replaced, style: &ComputedStyle) {
        let mut s = style.anonymous(Display::FlowRoot);
        let area = kind == Replaced::TextArea;
        let l = Arc::make_mut(&mut s.layout);
        let overflow = if area {
            style.layout.overflow_y
        } else {
            Overflow::Hidden
        };
        (l.overflow_x, l.overflow_y) = (overflow, overflow);
        let d = self.document;
        if !area
            && (kind == Replaced::Select
                || !self.resources.editing(node)
                || forms::value(d, self.resources, node).is_empty())
        {
            l.text_overflow = style.layout.text_overflow.clone();
        }
        if !area {
            let t = Arc::make_mut(&mut s.text);
            (t.white_space, t.wrap) = (WhiteSpaceCollapse::Preserve, TextWrapMode::NoWrap);
        }
        let s = Arc::new(s);
        let inner = self.push_box(Some(node), None, s.clone(), Kind::Block, Some(id));
        self.tree.boxes[id.index()].children.push(inner);
        let depth = self.open.len();
        self.open.push(Open {
            kind: OpenKind::Container,
            style: s.clone(),
            target: inner,
            anonymous: false,
            lines: None,
            inlines: vec![],
        });
        let d = self.document;
        if kind == Replaced::Select {
            let text = forms::chosen(d, self.resources, node);
            // Never empty, or it would have no baseline.
            let text = if text.is_empty() { "\u{200b}" } else { &text };
            self.lines(depth).text(None, text, &s);
        } else if let Some(label) = forms::button_label(d, node) {
            self.lines(depth).text(None, &label, &s);
        } else if forms::kind(d, node) == "file" && !area {
            if let Some(b) = self
                .styles
                .pseudo(node, Pseudo::FileSelectorButton)
                .cloned()
            {
                self.open_box(node, Some(Pseudo::FileSelectorButton), b.clone(), None);
                let i = self.container();
                self.lines(i).text(None, forms::file_button(d, node), &b);
                self.close_to(depth + 1);
            }
            let name = self.resources.value(node).filter(|v| !v.is_empty());
            let name = name.unwrap_or_else(|| forms::no_file().into());
            self.lines(depth).text(None, &name, &s);
        } else {
            let n = self.tree.text_order.len() as u32;
            self.tree.text_order.insert(node, n);
            let value = forms::value(d, self.resources, node);
            let l = self.lines(depth);
            l.masked = !area && forms::kind(d, node) == "password";
            l.field(node, &value, &s);
            l.masked = false;
            if value.is_empty() {
                let hint = forms::hint(d, node);
                let faint = self.styles.pseudo(node, Pseudo::Placeholder);
                let faint = faint.map_or_else(
                    || s.clone(),
                    |p| {
                        let mut p = p.anonymous(Display::Inline);
                        let t = Arc::make_mut(&mut p.text);
                        (t.white_space, t.wrap) = (s.text.white_space, s.text.wrap);
                        Arc::new(p)
                    },
                );
                self.lines(depth).text(None, &hint, &faint);
            }
        }
        self.close_to(depth);
    }

    fn marker(
        &mut self,
        node: NodeId,
        of: Option<Pseudo>,
        item: BoxId,
        style: &Arc<ComputedStyle>,
    ) {
        let which = match of {
            None => Pseudo::Marker,
            Some(Pseudo::Before) => Pseudo::BeforeMarker,
            Some(Pseudo::After) => Pseudo::AfterMarker,
            Some(_) => return,
        };
        let pieces = self.styles.generated(node, which);
        let s = match (of, self.styles.pseudo(node, which)) {
            (None, None) => return,
            (_, Some(s)) => s.clone(),
            (Some(_), None) => Arc::new(style.anonymous(Display::Inline)),
        };
        if pieces.is_empty() {
            return;
        }
        let inside = self.tree.get(item).kind == Kind::Inline;
        if inside || style.text.list_position == ListPosition::Inside {
            let depth = self.open.len();
            let mut inline = (*s).clone();
            Arc::make_mut(&mut inline.text).white_space = WhiteSpaceCollapse::Preserve;
            Arc::make_mut(&mut inline.layout).display = Display::Inline;
            self.open_box(node, Some(which), Arc::new(inline), None);
            self.pieces(node, which);
            self.close_to(depth);
            return;
        }
        let mut block = (*s).clone();
        // The space after the number is part of it.
        let text = Arc::make_mut(&mut block.text);
        (text.white_space, text.wrap) = (WhiteSpaceCollapse::Preserve, TextWrapMode::NoWrap);
        Arc::make_mut(&mut block.layout).display = Display::InlineBlock;
        let block = Arc::new(block);
        let id = self.push_box(
            Some(node),
            Some(which),
            block.clone(),
            Kind::Block,
            Some(item),
        );
        self.tree.boxes[item.index()].marker = Some(id);
        let depth = self.open.len();
        self.open.push(Open {
            kind: OpenKind::Container,
            style: block,
            target: id,
            anonymous: false,
            lines: None,
            inlines: vec![],
        });
        self.pieces(node, which);
        self.close_to(depth);
    }

    fn generated(&mut self, node: NodeId, pseudo: Pseudo) {
        let Some(style) = self.styles.pseudo(node, pseudo).cloned() else {
            return;
        };
        // Those of the element have to be closed first, but not the element itself.
        while self.open.last().is_some_and(|o| o.anonymous) {
            self.close_top();
        }
        let depth = self.open.len();
        self.open_box(node, Some(pseudo), style, None);
        self.pieces(node, pseudo);
        self.close_to(depth);
    }

    fn pieces(&mut self, node: NodeId, pseudo: Pseudo) {
        let styles = self.styles;
        for p in styles.generated(node, pseudo) {
            match p {
                Piece::Text(t) => {
                    self.make_room(None);
                    let style = self.style_now();
                    if is_marker(pseudo) {
                        let i = self.container();
                        self.lines(i).text(None, t, &style);
                    } else {
                        self.write(None, t, &style);
                    }
                }
                Piece::Image(image) => {
                    let style = Arc::new(self.style_now().anonymous(Display::Inline));
                    let parent = self.parent_box();
                    let id = self.push_box(
                        None,
                        None,
                        style,
                        Kind::Replaced(Replaced::Generated),
                        Some(parent),
                    );
                    self.tree.boxes[id.index()].image = Some(image.clone());
                    self.attach(id);
                }
            }
        }
    }
}

pub fn is_marker(p: Pseudo) -> bool {
    matches!(
        p,
        Pseudo::Marker | Pseudo::BeforeMarker | Pseudo::AfterMarker
    )
}

/// The first letter with the punctuation around it, that goes with it. `None` if it does not start with one.
fn first_letter(text: &str) -> Option<std::ops::Range<usize>> {
    use lb_text::unicode_segmentation::UnicodeSegmentation;
    let start = text.len()
        - text
            .trim_start_matches([' ', '\t', '\n', '\r', '\u{c}'])
            .len();
    let mut end = None;
    for (i, g) in text[start..].grapheme_indices(true).take(64) {
        let c = g.chars().next()?;
        let joins = lb_text::joins_first_letter(c, end.is_some());
        if c.is_whitespace() || (end.is_some() && !joins) {
            break;
        }
        if !joins || end.is_some() {
            end = Some(start + i + g.len());
        }
    }
    end.map(|e| start..e)
}

/// `None` for normal elements.
fn replaced_kind(document: &Document, node: NodeId) -> Option<Replaced> {
    let e = document.element(node)?;
    if e.namespace == Namespace::Svg {
        return (e.name == "svg").then_some(Replaced::Svg);
    }
    if e.namespace != Namespace::Html {
        return None;
    }
    Some(match e.name.as_str() {
        "img" | "video" | "canvas" => Replaced::Image,
        "iframe" | "embed" => Replaced::Frame,
        "textarea" => Replaced::TextArea,
        // With several rows its options are boxes.
        "select" if forms::rows(document, node).is_some() => return None,
        "select" => Replaced::Select,
        "progress" => Replaced::Progress,
        "meter" => Replaced::Meter,
        "input" => match e
            .attribute("type")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "checkbox" | "radio" => Replaced::Check,
            "range" => Replaced::Range,
            "color" => Replaced::ColorField,
            "image" => Replaced::Image,
            _ => Replaced::Field,
        },
        _ => return None,
    })
}
