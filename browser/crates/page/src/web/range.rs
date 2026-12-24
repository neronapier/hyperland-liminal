//! Pieces of the document, and what the person has selected.
use super::{
    change,
    core::{Call, Data, Obj, Table, class, make, members},
    measure::rect_object,
    node::wrap,
};
use crate::{ranges::Ends, world::World};
use lb_dom::{NodeData, NodeId, Position};
use lb_html::{Options, parse_fragment};
use lb_js::{Cx, JsResult, Object, Value};
use lb_layout::TextPosition;
use std::rc::Rc;

/// `getSelection()` is one that follows what is selected in the page.
pub fn new(c: &mut Call, build: bool) -> JsResult<Object> {
    let ends = {
        let mut s = c.s();
        let start = Position {
            node: s.doc.root(),
            offset: 0,
        };
        s.editing.ranges.add((start, start))
    };
    let w = c.w.clone();
    if build {
        c.build("Range", Data::Range(ends))
    } else {
        make(c.cx, &w, "Range", Data::Range(ends))
    }
}

/// One that says what an order is going to change.
pub fn of_span(cx: &mut Cx, w: &Rc<World>, (a, b): crate::edit::Span) -> JsResult<Object> {
    let ends = {
        let mut s = w.state.borrow_mut();
        let ends = (s.to_dom(a), s.to_dom(b));
        s.editing.ranges.add(ends)
    };
    make(cx, w, "Range", Data::Range(ends))
}

pub fn selection(c: &mut Call) -> JsResult<Object> {
    c.w.web.single(c.cx, "Selection")
}

impl Call<'_> {
    fn ends(&mut self) -> JsResult<Ends> {
        let me = self.me;
        match self.cx.host::<Obj>(me).map(|o| &o.data) {
            Some(Data::Range(r)) => Ok(r.clone()),
            _ => Err(self.cx.type_error("Illegal invocation")),
        }
    }

    fn end_of(&mut self, end: bool) -> JsResult<Position> {
        let (a, b) = self.ends()?.get();
        let p = if end { b } else { a };
        let s = self.s();
        // It may have gone to a node that nobody had.
        if !s.doc.is_alive(p.node) {
            return Ok(Position {
                node: s.doc.root(),
                offset: 0,
            });
        }
        Ok(Position {
            offset: p.offset.min(s.doc.length(p.node)),
            ..p
        })
    }

    fn set_place(&mut self, end: bool, p: Position) -> JsResult<()> {
        let ends = self.ends()?;
        let was = ends.get();
        let other = self.end_of(!end)?;
        let (a, b) = if end { (other, p) } else { (p, other) };
        // The end is never before the start.
        ends.set(if a == b || self.before(a, b) {
            (a, b)
        } else {
            (p, p)
        });
        // What is selected with it goes with it.
        let selects = {
            let s = self.s();
            let same = |(a, b): (TextPosition, TextPosition)| (s.to_dom(a), s.to_dom(b)) == was;
            std::ptr::eq(s.editing.ranges.chosen.as_ptr(), Rc::as_ptr(&ends))
                && s.sorted_selection().is_some_and(same)
        };
        if selects {
            let (a, b) = ends.get();
            self.select(a, b);
        }
        Ok(())
    }

    fn before(&self, a: Position, b: Position) -> bool {
        let of = |p: Position| TextPosition {
            node: p.node,
            offset: p.offset,
        };
        crate::edit::is_before(&self.s().doc, of(a), of(b))
    }

    fn beside(&mut self, end: bool, after: bool) -> JsResult<()> {
        let n = self.node_arg(0)?;
        let p = {
            let s = self.s();
            s.doc
                .parent(n)
                .and_then(|p| Some((p, s.doc.children(p).position(|x| x == n)?)))
        };
        match p {
            Some((p, i)) => self.set_place(
                end,
                Position {
                    node: p,
                    offset: i + usize::from(after),
                },
            ),
            None => self.fail("InvalidNodeTypeError", "the given Node has no parent."),
        }
    }

    /// The nodes that are whole inside, the topmost ones.
    fn whole(&mut self) -> JsResult<Vec<NodeId>> {
        let (a, b) = (self.end_of(false)?, self.end_of(true)?);
        let all: Vec<NodeId> = {
            let s = self.s();
            let mut top = a.node;
            while top != b.node && !s.doc.ancestors(b.node).any(|x| x == top) {
                match s.doc.parent(top) {
                    Some(p) => top = p,
                    None => return Ok(vec![]),
                }
            }
            s.doc.subtree(top).skip(1).collect()
        };
        let mut out: Vec<NodeId> = vec![];
        for n in all {
            let inside = {
                let s = self.s();
                if out.iter().any(|o| s.doc.ancestors(n).any(|x| x == *o)) {
                    continue;
                }
                let Some(p) = s.doc.parent(n) else { continue };
                let i = s.doc.children(p).position(|x| x == n).unwrap_or(0);
                (
                    Position { node: p, offset: i },
                    Position {
                        node: p,
                        offset: i + 1,
                    },
                )
            };
            if self.before(a, inside.0) && self.before(inside.1, b) {
                out.push(n);
            }
        }
        Ok(out)
    }

    fn range_text(&mut self) -> JsResult<String> {
        let (a, b) = (self.end_of(false)?, self.end_of(true)?);
        Ok(self.s().doc.text_between(a, b))
    }

    /// What is inside goes away, or is copied to a fragment.
    fn contents(&mut self, take: bool, copy: bool) -> JsResult<Option<NodeId>> {
        let (a, b) = (self.end_of(false)?, self.end_of(true)?);
        let whole = self.whole()?;
        let f = copy.then(|| self.s().doc.create(NodeData::Fragment));
        let slice = |c: &Self, p: Position, from: usize, to: usize| -> Option<(String, String)> {
            let s = c.s();
            let (NodeData::Text(t) | NodeData::Comment(t)) = &s.doc.node(p.node).data else {
                return None;
            };
            let (x, y) = (lb_dom::utf16_to_byte(t, from), lb_dom::utf16_to_byte(t, to));
            Some((t.get(x..y)?.to_string(), format!("{}{}", &t[..x], &t[y..])))
        };
        let same = a.node == b.node;
        let ends = if same {
            vec![(a, a.offset, b.offset)]
        } else {
            vec![(a, a.offset, usize::MAX), (b, 0, b.offset)]
        };
        for (i, (p, from, to)) in ends.iter().enumerate() {
            if i == 0 || !same {
                if i == 1 {
                    self.move_whole(&whole, f, take)?;
                }
                if let Some((inside, rest)) = slice(self, *p, *from, *to) {
                    if let Some(f) = f.filter(|_| !inside.is_empty()) {
                        let mut s = self.s();
                        let t = s.doc.create_text(&inside);
                        s.doc.append(f, t);
                    }
                    if take {
                        change::set_data(self.cx, &self.w, p.node, &rest);
                    }
                }
            }
        }
        if same {
            self.move_whole(&whole, f, take)?;
        }
        if take {
            self.set_place(false, a)?;
            self.set_place(true, a)?;
        }
        Ok(f)
    }

    fn move_whole(&mut self, whole: &[NodeId], into: Option<NodeId>, take: bool) -> JsResult<()> {
        for n in whole {
            match (into, take) {
                (Some(f), true) => change::insert(self.cx, &self.w, f, *n, None)?,
                (Some(f), false) => {
                    let mut s = self.s();
                    let x = s.doc.clone_node(*n, true);
                    s.doc.append(f, x);
                }
                (None, true) => change::remove(self.cx, &self.w, *n)?,
                (None, false) => {}
            }
        }
        Ok(())
    }

    fn insert_here(&mut self, n: NodeId) -> JsResult<()> {
        let (p, end) = (self.end_of(false)?, self.end_of(true)?);
        let many = match &self.s().doc.node(n).data {
            NodeData::Fragment => self.s().doc.length(n),
            _ => 1,
        };
        let (parent, before) = {
            let mut s = self.s();
            if matches!(s.doc.node(p.node).data, NodeData::Text(_)) {
                (s.doc.parent(p.node), s.split_text(p.node, p.offset))
            } else {
                (Some(p.node), s.doc.children(p.node).nth(p.offset))
            }
        };
        match parent {
            Some(up) => {
                change::insert(self.cx, &self.w, up, n, before)?;
                if p != end {
                    return Ok(());
                }
                // One without anything has now what is put in it.
                let offset = {
                    let s = self.s();
                    let all = s.doc.children(up);
                    before.map_or(s.doc.length(up), |b| all.take_while(|x| *x != b).count())
                };
                if many > 0 {
                    self.set_place(true, Position { node: up, offset })?;
                }
                Ok(())
            }
            None => self.fail("HierarchyRequestError", "The range has no parent"),
        }
    }

    /// The same place, with its text counted in bytes.
    fn exact(&mut self, p: Position) -> TextPosition {
        let s = self.s();
        TextPosition {
            node: p.node,
            offset: match &s.doc.node(p.node).data {
                NodeData::Text(t) => lb_dom::utf16_to_byte(t, p.offset),
                _ => p.offset.min(s.doc.length(p.node)),
            },
        }
    }

    fn select(&mut self, a: Position, b: Position) {
        let (a, b) = (self.exact(a), self.exact(b));
        let mut s = self.s();
        s.selection = Some((a, b));
        s.stale_paint = true;
    }

    fn collapse_to(&mut self, end: bool) -> JsResult<()> {
        let Some((a, b)) = self.s().sorted_selection() else {
            return self.fail("InvalidStateError", "There is nothing selected");
        };
        let p = if end { b } else { a };
        let mut s = self.s();
        s.selection = Some((p, p));
        s.stale_paint = true;
        Ok(())
    }

    fn selected(&mut self) -> Option<(TextPosition, TextPosition)> {
        self.s().selection
    }
}

pub fn classes(t: &mut Table) {
    class!(t, "Range", "", |c| {
        new 0 { new(c, true)? }
        num "START_TO_START" = 0, "START_TO_END" = 1, "END_TO_END" = 2, "END_TO_START" = 3;
        get "startContainer" { c.end_of(false)?.node }
        get "startOffset" { c.end_of(false)?.offset }
        get "endContainer" { c.end_of(true)?.node }
        get "endOffset" { c.end_of(true)?.offset }
        get "collapsed" { let (a, b) = (c.end_of(false)?, c.end_of(true)?); a == b }
        get "commonAncestorContainer" {
            let (a, b) = (c.end_of(false)?.node, c.end_of(true)?.node);
            let s = c.s();
            let up: Vec<NodeId> = std::iter::once(b).chain(s.doc.ancestors(b)).collect();
            std::iter::once(a).chain(s.doc.ancestors(a)).find(|x| up.contains(x))
        }
        fun "setStart" 2 { let (node, offset) = (c.node_arg(0)?, c.index(1)?); c.set_place(false, Position { node, offset })?; }
        fun "setEnd" 2 { let (node, offset) = (c.node_arg(0)?, c.index(1)?); c.set_place(true, Position { node, offset })?; }
        fun "setStartBefore" 1 { c.beside(false, false)?; }
        fun "setStartAfter" 1 { c.beside(false, true)?; }
        fun "setEndBefore" 1 { c.beside(true, false)?; }
        fun "setEndAfter" 1 { c.beside(true, true)?; }
        fun "selectNode" 1 { c.beside(false, false)?; c.beside(true, true)?; }
        fun "selectNodeContents" 1 {
            let node = c.node_arg(0)?;
            let offset = c.s().doc.length(node);
            c.set_place(true, Position { node, offset })?;
            c.set_place(false, Position { node, offset: 0 })?;
            c.set_place(true, Position { node, offset })?;
        }
        fun "collapse" 0 { let to = c.yes(0); let p = c.end_of(!to)?; c.set_place(to, p)?; }
        fun "cloneRange" 0 {
            let ends = (c.end_of(false)?, c.end_of(true)?);
            let new = c.s().editing.ranges.add(ends);
            c.make("Range", Data::Range(new))?
        }
        fun "toString" 0 { c.range_text()? }
        fun "deleteContents" 0 { c.contents(true, false)?; }
        fun "extractContents" 0 { c.contents(true, true)? }
        fun "cloneContents" 0 { c.contents(false, true)? }
        fun "insertNode" 1 { let n = c.node_arg(0)?; c.insert_here(n)?; }
        fun "surroundContents" 1 {
            let n = c.node_arg(0)?;
            let f = c.contents(true, true)?;
            c.insert_here(n)?;
            if let Some(f) = f { change::insert(c.cx, &c.w, n, f, None)?; }
            let at = { let s = c.s(); s.doc.parent(n).and_then(|p| Some((p, s.doc.children(p).position(|x| x == n)?))) };
            if let Some((node, offset)) = at {
                c.set_place(false, Position { node, offset })?;
                c.set_place(true, Position { node, offset: offset + 1 })?;
            }
        }
        fun "createContextualFragment" 1 {
            let html = c.str(0)?;
            let p = c.end_of(false)?;
            let mut s = c.s();
            let around = std::iter::once(p.node).chain(s.doc.ancestors(p.node)).find(|n| s.doc.element(*n).is_some());
            let Some(around) = around.or(s.body()) else { return Ok(Value::NULL) };
            let o = Options { scripting: s.scripting, ..Options::default() };
            let f = parse_fragment(&mut s.doc, around, &html, &o);
            // Unlike those of `innerHTML`, its scripts do run.
            let scripts: Vec<NodeId> = s.doc.subtree(f).filter(|n| crate::state::tag(&s.doc, *n) == "script").collect();
            scripts.into_iter().for_each(|n| s.doc.set_script_started(n, false));
            drop(s);
            let w = c.w.clone();
            wrap(c.cx, &w, f)?.into()
        }
        fun "getBoundingClientRect" 0 {
            let all = rects(c)?;
            let r = all.into_iter().reduce(|a, b| a.union(&b)).unwrap_or_default();
            rect_object(c.cx, &c.w, r)?
        }
        fun "getClientRects" 0 { let all = rects(c)?; let w = c.w.clone(); all.into_iter().map(|r| rect_object(c.cx, &w, r)).collect::<JsResult<Vec<_>>>()? }
        fun "compareBoundaryPoints" 2 {
            let how = c.int(0)?;
            let other = c.arg(1).as_object().unwrap_or(c.me);
            let me = c.end_of(matches!(how, 1 | 2))?;
            let mine = std::mem::replace(&mut c.me, other);
            let it = c.end_of(matches!(how, 2 | 3))?;
            c.me = mine;
            if me == it { 0 } else if c.before(me, it) { -1 } else { 1 }
        }
        fun "detach" 0 { }
    });
    class!(t, "Selection", "", |c| {
        get "rangeCount" { usize::from(c.selected().is_some()) }
        get "isCollapsed" { c.selected().is_none_or(|(a, b)| a == b) }
        get "type" { match c.selected() { None => "None", Some((a, b)) if a == b => "Caret", _ => "Range" } }
        get "anchorNode" { c.selected().map(|x| c.s().to_dom(x.0).node) }
        get "anchorOffset" { c.selected().map_or(0, |x| c.s().to_dom(x.0).offset) }
        get "focusNode" { c.selected().map(|x| c.s().to_dom(x.1).node) }
        get "direction" {
            let (a, b) = c.selected().unzip();
            if a == b { "none" } else if a.zip(b).is_some_and(|(a, b)| crate::edit::is_before(&c.s().doc, a, b)) { "forward" } else { "backward" }
        }
        get "focusOffset" { c.selected().map_or(0, |x| c.s().to_dom(x.1).offset) }
        fun "toString" 0 { let mut s = c.s(); s.relayout(); s.selected_text() }
        fun "getRangeAt" 1 {
            let Some((a, b)) = c.selected() else { return c.fail("IndexSizeError", "0 is not a valid index.") };
            let r = new(c, false)?;
            let me = std::mem::replace(&mut c.me, r);
            let (a, b) = { let s = c.s(); (s.to_dom(a), s.to_dom(b)) };
            let (a, b) = if c.before(a, b) { (a, b) } else { (b, a) };
            c.set_place(true, b)?;
            c.set_place(false, a)?;
            c.set_place(true, b)?;
            let ends = c.ends()?;
            c.s().editing.ranges.chosen = Rc::downgrade(&ends);
            c.me = me;
            r
        }
        fun "removeAllRanges" 0 { let mut s = c.s(); s.selection = None; s.stale_paint = true; }
        fun "empty" 0 { let mut s = c.s(); s.selection = None; s.stale_paint = true; }
        fun "addRange" 1 {
            let Some(r) = c.arg(0).as_object() else { return Ok(Value::UNDEFINED) };
            let me = std::mem::replace(&mut c.me, r);
            let (a, b, ends) = (c.end_of(false)?, c.end_of(true)?, c.ends()?);
            c.me = me;
            if c.selected().is_none() {
                c.select(a, b);
                c.s().editing.ranges.chosen = Rc::downgrade(&ends);
            }
            Value::UNDEFINED
        }
        fun "removeRange" 1 { let mut s = c.s(); s.selection = None; s.stale_paint = true; }
        fun "setPosition" 1 {
            match c.opt_node_arg(0)? {
                Some(node) => { let p = Position { node, offset: c.index(1)? }; c.select(p, p); }
                None => { let mut s = c.s(); s.selection = None; s.stale_paint = true; }
            }
        }
        fun "collapseToStart" 0 { c.collapse_to(false)?; }
        fun "collapseToEnd" 0 { c.collapse_to(true)?; }
        fun "deleteFromDocument" 0 {
            let r = new(c, false)?;
            let Some((a, b)) = c.s().sorted_selection() else { return Ok(Value::UNDEFINED) };
            let (a, b) = { let s = c.s(); (s.to_dom(a), s.to_dom(b)) };
            let me = std::mem::replace(&mut c.me, r);
            c.set_place(true, b)?;
            c.set_place(false, a)?;
            c.contents(true, false)?;
            c.me = me;
            Value::UNDEFINED
        }
        fun "modify" 3 {
            let (how, way, by) = (c.str(0)?, c.str(1)?, c.str(2)?);
            c.s().modify_selection(how == "extend", matches!(way.as_str(), "forward" | "right"), &by);
        }
        fun "collapse" 1 {
            match c.opt_node_arg(0)? {
                Some(node) => { let p = Position { node, offset: c.index(1)? }; c.select(p, p); }
                None => c.s().selection = None,
            }
        }
        fun "extend" 1 {
            let p = Position { node: c.node_arg(0)?, offset: c.index(1)? };
            let from = c.selected().map(|x| c.s().to_dom(x.0)).unwrap_or(p);
            c.select(from, p);
        }
        fun "selectAllChildren" 1 {
            let node = c.node_arg(0)?;
            let offset = c.s().doc.length(node);
            c.select(Position { node, offset: 0 }, Position { node, offset });
        }
        fun "setBaseAndExtent" 4 {
            let a = Position { node: c.node_arg(0)?, offset: c.index(1)? };
            let b = Position { node: c.node_arg(2)?, offset: c.index(3)? };
            c.select(a, b);
        }
        fun "containsNode" 1 {
            let (n, part) = (c.node_arg(0)?, c.yes(1));
            let s = c.s();
            let Some((a, b)) = s.sorted_selection() else { return Ok(false) };
            let Some(up) = s.doc.parent(n) else { return Ok(false) };
            let i = s.doc.children(up).position(|x| x == n).unwrap_or(0);
            let (from, to) = (TextPosition { node: up, offset: i }, TextPosition { node: up, offset: i + 1 });
            let before = |x, y| crate::edit::is_before(&s.doc, x, y);
            if part { before(from, b) && before(a, to) } else { before(a, from) && before(to, b) }
        }
    });
}

fn rects(c: &mut Call) -> JsResult<Vec<lb_gfx::Rect>> {
    let (a, b) = (c.end_of(false)?, c.end_of(true)?);
    let (a, b) = (c.exact(a), c.exact(b));
    let mut s = c.s();
    s.relayout();
    let only = a != b;
    let (a, b) = (s.shown_place(a, only), s.shown_place(b, only));
    Ok(if a == b {
        s.layout.caret(&s.scroll, a).into_iter().collect()
    } else {
        s.layout.selection(&s.scroll, a, b)
    })
}
