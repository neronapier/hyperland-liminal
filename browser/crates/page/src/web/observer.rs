//! Those who watch the document: `MutationObserver`, `IntersectionObserver` and `ResizeObserver`.
use super::{
    core::{Call, Data, Js, Obj, Table, class, make, members},
    event,
    measure::rect_object,
};
use crate::world::World;
use lb_dom::NodeId;
use lb_gfx::Rect;
use lb_js::{Cx, JsResult, Object, Tracer, Value};
use std::rc::Rc;

#[derive(Clone, Default)]
pub struct Wanted {
    children: bool,
    attributes: bool,
    text: bool,
    below: bool,
    old_attribute: bool,
    old_text: bool,
    only: Option<Vec<String>>,
}

pub enum Observer {
    Mutation {
        call: Value,
        targets: Vec<(NodeId, Wanted)>,
        records: Vec<Record>,
    },
    /// With the margins and the thresholds; and of each one, how much was seen the last time.
    Intersection {
        call: Value,
        margin: [f32; 4],
        steps: Vec<f64>,
        targets: Vec<(NodeId, Option<(usize, bool)>)>,
    },
    Resize {
        call: Value,
        targets: Vec<(NodeId, Option<(f32, f32)>)>,
    },
}

impl Observer {
    pub fn trace(&self, t: &mut Tracer) {
        match self {
            Self::Mutation { call, .. }
            | Self::Intersection { call, .. }
            | Self::Resize { call, .. } => t.value(*call),
        }
    }
    fn nodes(&self) -> Vec<NodeId> {
        match self {
            Self::Mutation { targets, .. } => targets.iter().map(|t| t.0).collect(),
            Self::Intersection { targets, .. } => targets.iter().map(|t| t.0).collect(),
            Self::Resize { targets, .. } => targets.iter().map(|t| t.0).collect(),
        }
    }
}

/// A change. `MutationRecord`.
#[derive(Clone)]
pub struct Record {
    kind: &'static str,
    target: NodeId,
    added: Vec<NodeId>,
    removed: Vec<NodeId>,
    previous: Option<NodeId>,
    next: Option<NodeId>,
    name: Option<String>,
    old: Option<String>,
}

impl Record {
    pub fn children(
        target: NodeId,
        added: Vec<NodeId>,
        removed: Vec<NodeId>,
        previous: Option<NodeId>,
        next: Option<NodeId>,
    ) -> Self {
        Self {
            kind: "childList",
            target,
            added,
            removed,
            previous,
            next,
            name: None,
            old: None,
        }
    }
    pub fn attribute(target: NodeId, name: &str, old: Option<String>) -> Self {
        Self {
            kind: "attributes",
            name: Some(name.into()),
            old,
            ..Self::children(target, vec![], vec![], None, None)
        }
    }
    pub fn text(target: NodeId, old: String) -> Self {
        Self {
            kind: "characterData",
            old: Some(old),
            ..Self::children(target, vec![], vec![], None, None)
        }
    }
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::once(self.target).chain(self.added.iter().chain(&self.removed).copied())
    }
}

/// Tells a change to those who watch, who will find out when the script ends.
pub fn record(cx: &mut Cx, w: &Rc<World>, make: impl FnOnce() -> Record) {
    if w.web.watching.get() == 0 {
        return;
    }
    let r = make();
    let up: Vec<NodeId> = {
        let s = w.state.borrow();
        std::iter::once(r.target)
            .chain(s.doc.ancestors(r.target))
            .collect()
    };
    let all: Vec<Object> = w
        .web
        .observers
        .borrow()
        .iter()
        .filter_map(|o| o.get().as_object())
        .collect();
    let mut any = false;
    for o in all {
        let Some(Data::Observer(Observer::Mutation {
            targets, records, ..
        })) = cx.host_mut::<Obj>(o).map(|o| &mut o.data)
        else {
            continue;
        };
        let mut found = None;
        for (n, want) in targets.iter() {
            let near = *n == r.target || want.below && up.contains(n);
            let kind = match r.kind {
                "childList" => want.children,
                "attributes" => {
                    want.attributes
                        && want
                            .only
                            .as_ref()
                            .is_none_or(|l| l.iter().any(|x| Some(x) == r.name.as_ref()))
                }
                _ => want.text,
            };
            if near && kind {
                let old = if r.kind == "attributes" {
                    want.old_attribute
                } else {
                    want.old_text
                };
                found = Some(found.unwrap_or(false) || old);
            }
        }
        if let Some(old) = found {
            let mut r = r.clone();
            if !old {
                r.old = None;
            }
            records.push(r);
            any = true;
        }
    }
    if any && !w.web.told.replace(true) {
        cx.queue_microtask(|cx| {
            if let Some(w) = super::core::world(cx) {
                w.web.told.set(false);
                deliver(cx, &w);
            }
            Ok(())
        });
    }
}

fn deliver(cx: &mut Cx, w: &Rc<World>) {
    let all: Vec<Object> = w
        .web
        .observers
        .borrow()
        .iter()
        .filter_map(|o| o.get().as_object())
        .collect();
    for o in all {
        let (call, records) = match cx.host_mut::<Obj>(o).map(|o| &mut o.data) {
            Some(Data::Observer(Observer::Mutation { call, records, .. }))
                if !records.is_empty() =>
            {
                (*call, std::mem::take(records))
            }
            _ => continue,
        };
        match records_js(cx, w, records) {
            Ok(list) => {
                event::call(cx, w, call, o.into(), &[list.into(), o.into()]);
            }
            Err(e) => event::report(cx, w, e),
        }
    }
}

fn records_js(cx: &mut Cx, w: &Rc<World>, records: Vec<Record>) -> JsResult<Object> {
    let mut out = vec![];
    for r in records {
        let o = make(cx, w, "MutationRecord", Data::Plain)?;
        let nodes = |cx: &mut Cx, l: Vec<NodeId>| -> JsResult {
            Ok(make(
                cx,
                w,
                "NodeList",
                Data::List(super::lists::List::new(super::lists::Kind::Fixed(l.into()))),
            )?
            .into())
        };
        let fields = vec![
            ("type", r.kind.js(cx, w)?),
            ("target", r.target.js(cx, w)?),
            ("addedNodes", nodes(cx, r.added)?),
            ("removedNodes", nodes(cx, r.removed)?),
            ("previousSibling", r.previous.js(cx, w)?),
            ("nextSibling", r.next.js(cx, w)?),
            ("attributeName", r.name.js(cx, w)?),
            ("oldValue", r.old.js(cx, w)?),
        ];
        if let Some(d) = cx.host_mut::<Obj>(o) {
            d.fields = fields;
        }
        out.push(o.into());
    }
    Ok(cx.new_array(out))
}

impl Call<'_> {
    fn observer(&mut self) -> JsResult<&mut Observer> {
        if !matches!(self.obj()?.data, Data::Observer(_)) {
            return Err(self.cx.type_error("Illegal invocation"));
        }
        match &mut self.obj()?.data {
            Data::Observer(o) => Ok(o),
            _ => Err(lb_js::Error::Throw(Value::UNDEFINED)),
        }
    }

    fn callback(&mut self) -> JsResult {
        let f = self.arg(0);
        if self.cx.is_callable(f) {
            Ok(f)
        } else {
            Err(self.cx.type_error("parameter 1 is not of type 'Function'"))
        }
    }

    /// One with something to watch stays alive even if the script lets it go.
    fn hold(&mut self) {
        let mut all = self.w.web.observers.borrow_mut();
        let me = Value::from(self.me);
        if !all.iter().any(|o| o.get() == me) {
            all.push(self.cx.global_handle(me));
        }
        drop(all);
        self.count();
    }

    fn release(&mut self) -> JsResult<()> {
        if self.observer()?.nodes().is_empty() {
            let me = Value::from(self.me);
            self.w.web.observers.borrow_mut().retain(|o| o.get() != me);
        }
        self.count();
        Ok(())
    }

    fn count(&self) {
        let all = self.w.web.observers.borrow();
        let of = |f: fn(&Observer) -> bool| {
            all.iter()
                .filter(|o| matches!(self.cx.host::<Obj>(o.get()).map(|o| &o.data), Some(Data::Observer(o)) if f(o)))
                .count()
        };
        self.w
            .web
            .watching
            .set(of(|o| matches!(o, Observer::Mutation { .. })));
        self.w
            .web
            .measuring
            .set(of(|o| !matches!(o, Observer::Mutation { .. })));
    }
}

pub fn classes(t: &mut Table) {
    class!(t, "MutationRecord", "", |c| {
        field "type", "target", "addedNodes", "removedNodes", "previousSibling", "nextSibling", "attributeName", "oldValue";
        get "attributeNamespace" { None::<String> }
    });
    class!(t, "MutationObserver", "", |c| {
        new 1 { let call = c.callback()?; c.build("MutationObserver", Data::Observer(Observer::Mutation { call, targets: vec![], records: vec![] }))? }
        fun "observe" 2 {
            let n = c.node_arg(0)?;
            let mut has = [false; 6];
            for (i, k) in ["childList", "attributes", "characterData", "subtree", "attributeOldValue", "characterDataOldValue"].iter().enumerate() {
                let v = c.option(1, k)?;
                has[i] = c.cx.truthy(v);
            }
            let filter = c.option(1, "attributeFilter")?;
            let only = if filter.is_object() {
                let l = c.cx.list_from(filter)?;
                Some(l.into_iter().map(|v| c.cx.to_rust_string(v)).collect::<JsResult<Vec<_>>>()?)
            } else { None };
            let want = Wanted {
                children: has[0], attributes: has[1] || has[4] || only.is_some(), text: has[2] || has[5], below: has[3],
                old_attribute: has[4], old_text: has[5], only,
            };
            if !(want.children || want.attributes || want.text) {
                return Err(c.cx.type_error("The options object must set at least one of 'attributes', 'characterData', or 'childList' to true."));
            }
            if let Observer::Mutation { targets, .. } = c.observer()? {
                targets.retain(|t| t.0 != n);
                targets.push((n, want));
            }
            c.hold();
        }
        fun "disconnect" 0 {
            if let Observer::Mutation { targets, records, .. } = c.observer()? { targets.clear(); records.clear(); }
            c.release()?;
        }
        fun "takeRecords" 0 {
            let r = match c.observer()? { Observer::Mutation { records, .. } => std::mem::take(records), _ => vec![] };
            records_js(c.cx, &c.w.clone(), r)?
        }
    });
    class!(t, "IntersectionObserverEntry", "", |c| {
        field "target", "isIntersecting", "intersectionRatio", "boundingClientRect", "intersectionRect", "rootBounds", "time";
    });
    class!(t, "IntersectionObserver", "", |c| {
        new 1 {
            let call = c.callback()?;
            let margin = c.option_str(1, "rootMargin")?.unwrap_or_default();
            let v = c.option(1, "threshold")?;
            let mut steps = vec![];
            if v.is_object() { for x in c.cx.list_from(v)? { steps.push(c.cx.to_number(x)?); } }
            else if !v.is_undefined() { steps.push(c.cx.to_number(v)?); }
            if steps.is_empty() { steps.push(0.0); }
            if steps.iter().any(|s| !(0.0..=1.0).contains(s)) { return Err(c.cx.range_error("Threshold values must be numbers between 0.0 and 1.0")); }
            steps.sort_by(f64::total_cmp);
            let view = c.s().viewport();
            let parts: Vec<f32> = margin.split_ascii_whitespace().enumerate().map(|(i, p)| {
                let base = if i % 2 == 0 { view.height } else { view.width };
                p.strip_suffix('%').and_then(|x| x.parse::<f32>().ok()).map(|x| x / 100.0 * base)
                    .or_else(|| p.trim_end_matches("px").parse().ok()).unwrap_or(0.0)
            }).collect();
            let g = |i: usize| parts.get(i).copied();
            let top = g(0).unwrap_or(0.0);
            let right = g(1).unwrap_or(top);
            let margin = [top, right, g(2).unwrap_or(top), g(3).unwrap_or(right)];
            c.build("IntersectionObserver", Data::Observer(Observer::Intersection { call, margin, steps, targets: vec![] }))?
        }
        get "root" { None::<NodeId> }
        get "thresholds" { match c.observer()? { Observer::Intersection { steps, .. } => steps.clone(), _ => vec![] } }
        fun "observe" 1 { let n = c.node_arg(0)?; if let Observer::Intersection { targets, .. } = c.observer()? && !targets.iter().any(|t| t.0 == n) { targets.push((n, None)); } c.hold(); }
        fun "unobserve" 1 { let n = c.node_arg(0)?; if let Observer::Intersection { targets, .. } = c.observer()? { targets.retain(|t| t.0 != n); } c.release()?; }
        fun "disconnect" 0 { if let Observer::Intersection { targets, .. } = c.observer()? { targets.clear(); } c.release()?; }
        fun "takeRecords" 0 { Vec::<bool>::new() }
    });
    class!(t, "ResizeObserverEntry", "", |c| { field "target", "contentRect", "borderBoxSize", "contentBoxSize", "devicePixelContentBoxSize"; });
    class!(t, "ResizeObserver", "", |c| {
        new 1 { let call = c.callback()?; c.build("ResizeObserver", Data::Observer(Observer::Resize { call, targets: vec![] }))? }
        fun "observe" 1 { let n = c.node_arg(0)?; if let Observer::Resize { targets, .. } = c.observer()? && !targets.iter().any(|t| t.0 == n) { targets.push((n, None)); } c.hold(); }
        fun "unobserve" 1 { let n = c.node_arg(0)?; if let Observer::Resize { targets, .. } = c.observer()? { targets.retain(|t| t.0 != n); } c.release()?; }
        fun "disconnect" 0 { if let Observer::Resize { targets, .. } = c.observer()? { targets.clear(); } c.release()?; }
    });
    class!(t, "PerformanceObserver", "", |c| {
        new 1 { c.build("PerformanceObserver", Data::Plain)? }
        fun "observe" 0 { }
        fun "disconnect" 0 { }
        fun "takeRecords" 0 { Vec::<bool>::new() }
    });
}

/// Before each frame: whoever has come into view, and whoever has changed its size.
pub fn measure(cx: &mut Cx, w: &Rc<World>) {
    if w.web.measuring.get() == 0 {
        return;
    }
    let now = {
        let mut s = w.state.borrow_mut();
        s.relayout();
        (
            s.layout_turn,
            s.scroll.page,
            s.scroll.nodes.values().map(|p| p.x + p.y).sum::<f32>(),
            w.web.observers.borrow().iter().count(),
        )
    };
    // Nothing has moved, and nobody new is watching.
    let targets: usize = w
        .web
        .observers
        .borrow()
        .iter()
        .filter_map(|o| match cx.host::<Obj>(o.get()).map(|o| &o.data) {
            Some(Data::Observer(o)) => Some(o.nodes().len()),
            _ => None,
        })
        .sum();
    if w.web.measured.replace(Some((now, targets))) == Some((now, targets)) {
        return;
    }
    let all: Vec<Object> = w
        .web
        .observers
        .borrow()
        .iter()
        .filter_map(|o| o.get().as_object())
        .collect();
    for o in all {
        if let Err(e) = measure_one(cx, w, o) {
            event::report(cx, w, e);
        }
    }
}

fn measure_one(cx: &mut Cx, w: &Rc<World>, o: Object) -> JsResult<()> {
    let time = w.web.now();
    let mut changes: Vec<(NodeId, Rect, Rect, f64, bool)> = vec![];
    let mut view = Rect::default();
    let (call, resize) = {
        let Some(Data::Observer(obs)) = cx.host_mut::<Obj>(o).map(|o| &mut o.data) else {
            return Ok(());
        };
        let s = w.state.borrow();
        match obs {
            Observer::Mutation { .. } => return Ok(()),
            Observer::Intersection {
                call,
                margin: [t, r, b, l],
                steps,
                targets,
            } => {
                let v = s.viewport();
                view = Rect::new(-*l, -*t, v.width + *l + *r, v.height + *t + *b);
                for (n, last) in targets {
                    let rect = s.layout.bounding_rect(&s.scroll, *n);
                    let own = rect.unwrap_or_default();
                    let seen = own.intersect(&view);
                    let touches = rect.is_some()
                        && own.x <= view.right()
                        && own.right() >= view.x
                        && own.y <= view.bottom()
                        && own.bottom() >= view.y;
                    let area = f64::from(own.width * own.height);
                    let ratio = if area > 0.0 {
                        (f64::from(seen.width * seen.height) / area).min(1.0)
                    } else {
                        f64::from(u8::from(touches))
                    };
                    let step = steps.iter().filter(|x| ratio >= **x).count();
                    let now = (if touches { step } else { 0 }, touches);
                    if *last != Some(now) {
                        *last = Some(now);
                        changes.push((
                            *n,
                            own,
                            if touches { seen } else { Rect::default() },
                            ratio,
                            touches,
                        ));
                    }
                }
                (*call, false)
            }
            Observer::Resize { call, targets } => {
                for (n, last) in targets {
                    let m = s.layout.metrics(*n).unwrap_or_default();
                    let pad = s.engine.styles().get(*n).map_or([0.0; 4], |st| {
                        let p = &st.layout.padding;
                        let base = m.client.width;
                        [
                            p.top.resolve(base),
                            p.right.resolve(base),
                            p.bottom.resolve(base),
                            p.left.resolve(base),
                        ]
                    });
                    let size = (
                        (m.client.width - pad[1] - pad[3]).max(0.0),
                        (m.client.height - pad[0] - pad[2]).max(0.0),
                    );
                    // The first time it is always told, unless there is nothing.
                    if *last != Some(size) && (last.is_some() || size != (0.0, 0.0)) {
                        *last = Some(size);
                        let inner = Rect::new(pad[3], pad[0], size.0, size.1);
                        changes.push((*n, inner, m.border, 0.0, false));
                    }
                }
                (*call, true)
            }
        }
    };
    if changes.is_empty() {
        return Ok(());
    }
    let mut out = vec![];
    for (n, a, b, ratio, touches) in changes {
        let target = n.js(cx, w)?;
        let first = rect_object(cx, w, a)?.into();
        let (class, fields) = if resize {
            let size = |cx: &mut Cx, x: f32, y: f32| -> JsResult {
                let o = cx.new_object();
                cx.set_str(o, "inlineSize", f64::from(x))?;
                cx.set_str(o, "blockSize", f64::from(y))?;
                Ok(cx.new_array(vec![o.into()]).into())
            };
            let (inner, outer) = (size(cx, a.width, a.height)?, size(cx, b.width, b.height)?);
            (
                "ResizeObserverEntry",
                vec![
                    ("target", target),
                    ("contentRect", first),
                    ("borderBoxSize", outer),
                    ("contentBoxSize", inner),
                    ("devicePixelContentBoxSize", inner),
                ],
            )
        } else {
            let (seen, root) = (
                rect_object(cx, w, b)?.into(),
                rect_object(cx, w, view)?.into(),
            );
            (
                "IntersectionObserverEntry",
                vec![
                    ("target", target),
                    ("boundingClientRect", first),
                    ("intersectionRect", seen),
                    ("rootBounds", root),
                    ("isIntersecting", Value::bool(touches)),
                    ("intersectionRatio", Value::number(ratio)),
                    ("time", Value::number(time)),
                ],
            )
        };
        let e = make(cx, w, class, Data::Plain)?;
        if let Some(d) = cx.host_mut::<Obj>(e) {
            d.fields = fields;
        }
        out.push(e.into());
    }
    let list = cx.new_array(out);
    event::call(cx, w, call, o.into(), &[list.into(), o.into()]);
    Ok(())
}

/// The nodes that observers have, for the collector of the document.
pub fn held(cx: &Cx, w: &World) -> Vec<NodeId> {
    let all = w.web.observers.borrow();
    all.iter()
        .filter_map(|o| match cx.host::<Obj>(o.get()).map(|o| &o.data) {
            Some(Data::Observer(Observer::Mutation {
                records, targets, ..
            })) => Some(
                records
                    .iter()
                    .flat_map(Record::nodes)
                    .chain(targets.iter().map(|t| t.0))
                    .collect::<Vec<_>>(),
            ),
            Some(Data::Observer(o)) => Some(o.nodes()),
            _ => None,
        })
        .flatten()
        .collect()
}
