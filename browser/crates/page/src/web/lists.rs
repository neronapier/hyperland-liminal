//! Lists that a page sees: of nodes, of attributes, of words, and `dataset`.
use super::{
    change,
    core::{Call, Data, Js, Obj, Table, class, make, members, node_of},
    node::wrap,
};
use crate::{
    forms,
    state::{State, attribute, has_attribute, tag},
    world::World,
};
use lb_dom::{Namespace, NodeId};
use lb_js::{Cx, Exotic, JsResult, Object, PropDesc, PropKey, Value};
use std::{cell::RefCell, rc::Rc};

pub enum Kind {
    Children(NodeId),
    Elements(NodeId),
    Tag(NodeId, String),
    Class(NodeId, Vec<String>),
    /// `getElementsByName`.
    Name(NodeId, String),
    /// `document.forms` and the like: names of elements, and the attribute they need.
    Of(NodeId, &'static [&'static str], &'static str),
    Controls(NodeId),
    Options(NodeId),
    Selected(NodeId),
    Rows(NodeId),
    Fixed(Rc<[NodeId]>),
    Attributes(NodeId),
    Tokens(NodeId, &'static str),
    Dataset(NodeId),
}

pub struct List {
    kind: Kind,
    /// What it had with the document as it was then.
    known: RefCell<Option<(u64, Rc<[NodeId]>)>>,
}

impl List {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            known: RefCell::default(),
        }
    }

    pub fn nodes(&self) -> Vec<NodeId> {
        match &self.kind {
            Kind::Fixed(all) => all.to_vec(),
            Kind::Children(n)
            | Kind::Elements(n)
            | Kind::Tag(n, _)
            | Kind::Class(n, _)
            | Kind::Name(n, _)
            | Kind::Of(n, ..)
            | Kind::Controls(n)
            | Kind::Options(n)
            | Kind::Selected(n)
            | Kind::Rows(n)
            | Kind::Attributes(n)
            | Kind::Tokens(n, _)
            | Kind::Dataset(n) => vec![*n],
        }
    }

    fn items(&self, s: &State) -> Rc<[NodeId]> {
        if let Kind::Fixed(all) = &self.kind {
            return all.clone();
        }
        let v = s.doc.version();
        // What is chosen can change without the document doing so.
        let fresh = matches!(self.kind, Kind::Selected(_));
        if let Some((k, all)) = self
            .known
            .borrow()
            .as_ref()
            .filter(|(k, _)| *k == v && !fresh)
        {
            debug_assert_eq!(*k, v);
            return all.clone();
        }
        let d = &s.doc;
        let below = |n: NodeId| d.subtree(n).skip(1).filter(|x| d.element(*x).is_some());
        let all: Rc<[NodeId]> = match &self.kind {
            Kind::Children(n) => d.children(*n).collect(),
            Kind::Elements(n) => d.children(*n).filter(|x| d.element(*x).is_some()).collect(),
            Kind::Tag(n, t) => {
                let lower = t.to_ascii_lowercase();
                below(*n)
                    .filter(|x| {
                        t == "*"
                            || d.element(*x).is_some_and(|e| {
                                if e.namespace == Namespace::Html {
                                    e.name == lower
                                } else {
                                    e.name == *t
                                }
                            })
                    })
                    .collect()
            }
            Kind::Class(_, names) if names.is_empty() => Rc::new([]),
            Kind::Class(n, names) => below(*n)
                .filter(|x| {
                    d.element(*x)
                        .is_some_and(|e| names.iter().all(|c| e.classes().any(|k| k == c)))
                })
                .collect(),
            Kind::Name(n, name) => below(*n)
                .filter(|x| attribute(d, *x, "name") == Some(name))
                .collect(),
            Kind::Of(n, tags, need) => below(*n)
                .filter(|x| {
                    tags.contains(&tag(d, *x)) && (need.is_empty() || has_attribute(d, *x, need))
                })
                .collect(),
            Kind::Controls(n) => s.controls(*n).into(),
            Kind::Options(n) => forms::options(d, *n).into(),
            Kind::Selected(n) => s.selected(*n).into(),
            Kind::Rows(n) => below(*n).filter(|x| tag(d, *x) == "tr").collect(),
            Kind::Fixed(_) | Kind::Attributes(_) | Kind::Tokens(..) | Kind::Dataset(_) => {
                Rc::new([])
            }
        };
        *self.known.borrow_mut() = Some((v, all.clone()));
        all
    }
}

fn words(s: &State, n: NodeId, name: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in attribute(&s.doc, n, name)
        .unwrap_or_default()
        .split_ascii_whitespace()
    {
        if !out.iter().any(|o| o == w) {
            out.push(w.into());
        }
    }
    out
}

pub fn attribute_object(
    cx: &mut Cx,
    w: &Rc<World>,
    n: NodeId,
    name: &str,
    value: &str,
) -> JsResult<Object> {
    let o = make(cx, w, "Attr", Data::Plain)?;
    let fields = [
        ("name", name.js(cx, w)?),
        ("value", value.js(cx, w)?),
        ("ownerElement", n.js(cx, w)?),
    ];
    if let Some(d) = cx.host_mut::<Obj>(o) {
        d.fields = fields.into();
    }
    Ok(o)
}

/// `data-some-thing` is `dataset.someThing`.
fn dashed(name: &str) -> String {
    let mut out = String::from("data-");
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}
fn camel(name: &str) -> Option<String> {
    let mut out = String::new();
    let mut up = false;
    for c in name.strip_prefix("data-")?.chars() {
        match (up, c) {
            (false, '-') => up = true,
            (true, 'a'..='z') => {
                out.push(c.to_ascii_uppercase());
                up = false;
            }
            (true, _) => {
                out.push('-');
                out.push(c);
                up = false;
            }
            _ => out.push(c),
        }
    }
    if up {
        out.push('-');
    }
    Some(out)
}

/// The members of these lists that are numbers or names.
pub struct Items;

fn text_of(cx: &mut Cx, k: PropKey) -> Option<String> {
    match k {
        PropKey::Sym(_) => None,
        k => {
            let v = cx.key_value(k);
            cx.to_rust_string(v).ok()
        }
    }
}

enum Found {
    Node(NodeId),
    Text(String, bool),
    Attribute(NodeId, String, String),
}

fn find(cx: &mut Cx, o: Object, k: PropKey) -> Option<Found> {
    let name = match k {
        PropKey::Index(_) => None,
        // The members of the class win over the names of the page, except in `dataset`.
        _ => Some(text_of(cx, k)?),
    };
    let shadowed = name.is_some() && cx.has_ordinary(o, k, true);
    let obj = cx.host::<Obj>(o)?;
    let Data::List(l) = &obj.data else {
        return None;
    };
    let s = obj.w.state.borrow();
    match (&l.kind, k, name) {
        (Kind::Dataset(n), k, name) => {
            let name = name.unwrap_or_else(|| {
                if let PropKey::Index(i) = k {
                    i.to_string()
                } else {
                    String::new()
                }
            });
            attribute(&s.doc, *n, &dashed(&name)).map(|v| Found::Text(v.into(), true))
        }
        (Kind::Tokens(n, a), PropKey::Index(i), _) => words(&s, *n, a)
            .into_iter()
            .nth(i as usize)
            .map(|t| Found::Text(t, false)),
        (Kind::Attributes(n), PropKey::Index(i), _) => {
            let a = s.doc.element(*n)?.attributes.get(i as usize)?;
            Some(Found::Attribute(*n, a.name.clone(), a.value.clone()))
        }
        (Kind::Attributes(n), _, Some(name)) if !shadowed => {
            let v = attribute(&s.doc, *n, &name)?;
            Some(Found::Attribute(*n, name.clone(), v.into()))
        }
        (_, PropKey::Index(i), _) => l.items(&s).get(i as usize).copied().map(Found::Node),
        (Kind::Children(_) | Kind::Fixed(_) | Kind::Tokens(..) | Kind::Attributes(_), ..) => None,
        (_, _, Some(name)) if !shadowed && !name.is_empty() => l
            .items(&s)
            .iter()
            .find(|n| {
                ["id", "name"]
                    .iter()
                    .any(|a| attribute(&s.doc, **n, a) == Some(&name))
            })
            .copied()
            .map(Found::Node),
        _ => None,
    }
}

impl Exotic for Items {
    fn get_own(&self, cx: &mut Cx, o: Object, k: PropKey) -> JsResult<Option<PropDesc>> {
        let Some(f) = find(cx, o, k) else {
            return Ok(None);
        };
        let Some(w) = cx.host::<Obj>(o).map(|o| o.w.clone()) else {
            return Ok(None);
        };
        let (v, writable) = match f {
            Found::Node(n) => (wrap(cx, &w, n)?.into(), false),
            Found::Text(t, w) => (cx.string(&t).into(), w),
            Found::Attribute(n, k, v) => (attribute_object(cx, &w, n, &k, &v)?.into(), false),
        };
        Ok(Some(PropDesc::data(v, writable, true, true)))
    }

    fn set(
        &self,
        cx: &mut Cx,
        o: Object,
        k: PropKey,
        v: Value,
        _: Value,
    ) -> JsResult<Option<bool>> {
        let Some(name) = text_of(cx, k) else {
            return Ok(None);
        };
        let (w, n) = match cx.host::<Obj>(o).map(|x| (&x.data, &x.w)) {
            Some((
                Data::List(List {
                    kind: Kind::Dataset(n),
                    ..
                }),
                w,
            )) => (w.clone(), *n),
            _ => return Ok(matches!(k, PropKey::Index(_)).then_some(false)),
        };
        let v = cx.to_rust_string(v)?;
        change::set_attribute(cx, &w, n, &dashed(&name), Some(&v))?;
        Ok(Some(true))
    }

    fn delete(&self, cx: &mut Cx, o: Object, k: PropKey) -> JsResult<Option<bool>> {
        let Some(name) = text_of(cx, k) else {
            return Ok(None);
        };
        let (w, n) = match cx.host::<Obj>(o).map(|x| (&x.data, &x.w)) {
            Some((
                Data::List(List {
                    kind: Kind::Dataset(n),
                    ..
                }),
                w,
            )) => (w.clone(), *n),
            _ => return Ok(None),
        };
        change::set_attribute(cx, &w, n, &dashed(&name), None)?;
        Ok(Some(true))
    }

    fn own_keys(&self, cx: &mut Cx, o: Object) -> JsResult<Vec<PropKey>> {
        let Some(obj) = cx.host::<Obj>(o) else {
            return Ok(vec![]);
        };
        let Data::List(l) = &obj.data else {
            return Ok(vec![]);
        };
        let s = obj.w.state.borrow();
        let names: Vec<String> = match &l.kind {
            Kind::Dataset(n) => s
                .doc
                .element(*n)
                .map(|e| e.attributes.iter().filter_map(|a| camel(&a.name)).collect())
                .unwrap_or_default(),
            _ => {
                let n = length(l, &s) as u32;
                return Ok((0..n).map(PropKey::Index).collect());
            }
        };
        drop(s);
        Ok(names.iter().map(|n| cx.key(n)).collect())
    }
}

fn length(l: &List, s: &State) -> usize {
    match &l.kind {
        Kind::Tokens(n, a) => words(s, *n, a).len(),
        Kind::Attributes(n) => s.doc.element(*n).map_or(0, |e| e.attributes.len()),
        _ => l.items(s).len(),
    }
}

impl Call<'_> {
    fn length(&mut self) -> JsResult<usize> {
        let o = self.obj()?;
        let Data::List(l) = &o.data else {
            return Err(self.cx.type_error("Illegal invocation"));
        };
        Ok(length(l, &o.w.state.borrow()))
    }

    /// Everything in it, for what arrays already know how to do.
    fn as_array(&mut self) -> JsResult<Object> {
        let n = self.length()? as u32;
        let mut all = vec![];
        for i in 0..n {
            all.push(self.cx.get(self.me, PropKey::Index(i))?);
        }
        Ok(self.cx.new_array(all))
    }

    fn array_method(&mut self, name: &str) -> JsResult {
        let a = self.as_array()?;
        let f = self.cx.get_str(a, name)?;
        self.cx.call(f, a.into(), self.a.slice())
    }

    fn token_list(&mut self) -> JsResult<(NodeId, &'static str)> {
        match &self.obj()?.data {
            Data::List(List {
                kind: Kind::Tokens(n, a),
                ..
            }) => Ok((*n, a)),
            _ => Err(self.cx.type_error("Illegal invocation")),
        }
    }

    /// The words given, that cannot be empty nor have blanks.
    fn given(&mut self, from: usize, to: usize) -> JsResult<Vec<String>> {
        let mut out = vec![];
        for i in from..to.min(self.a.len()) {
            let t = self.str(i)?;
            if t.is_empty() {
                return self.fail("SyntaxError", "The token provided must not be empty.");
            }
            if t.contains(|c: char| c.is_ascii_whitespace()) {
                return self.fail(
                    "InvalidCharacterError",
                    &format!("The token '{t}' has blanks."),
                );
            }
            out.push(t);
        }
        Ok(out)
    }

    fn write_words(&mut self, n: NodeId, a: &str, all: &[String]) -> JsResult<()> {
        if all.is_empty() && !has_attribute(&self.s().doc, n, a) {
            return Ok(());
        }
        change::set_attribute(self.cx, &self.w, n, a, Some(&all.join(" ")))
    }
}

macro_rules! walkable {
    ($s:ident $c:ident) => {
        members!($s $c
            get "length" { $c.length()? }
            iter { $c.array_method("values")? }
        );
    };
}
macro_rules! walk_methods {
    ($s:ident $c:ident) => {
        members!($s $c
            fun "forEach" 1 { $c.array_method("forEach")?; }
            fun "values" 0 { $c.array_method("values")? }
            fun "keys" 0 { $c.array_method("keys")? }
            fun "entries" 0 { $c.array_method("entries")? }
        );
    };
}
/// `item(i)`: null if there is none.
macro_rules! item {
    ($s:ident $c:ident) => {
        members!($s $c
            fun "item" 1 {
                let i = $c.index(0)?;
                let v = $c.cx.get($c.me, PropKey::Index(i as u32))?;
                if v.is_undefined() { Value::NULL } else { v }
            }
        );
    };
}

pub fn classes(t: &mut Table) {
    class!(t, "NodeList", "", |c| { exotic(Items) }
        + walkable
        + walk_methods
        + item);
    class!(t, "RadioNodeList", "NodeList", |c| {});
    class!(t, "HTMLCollection", "", |c| {
        exotic (Items)
        fun "namedItem" 1 {
            let k = c.str(0)?;
            let k = c.cx.key(&k);
            match find(c.cx, c.me, k) { Some(Found::Node(n)) => Some(n), _ => None }
        }
    } + walkable + item);
    class!(t, "HTMLFormControlsCollection", "HTMLCollection", |c| {
        exotic(Items)
    });
    class!(t, "HTMLOptionsCollection", "HTMLCollection", |c| {
        exotic (Items)
        fun "add" 1 {
            let select = c.obj()?;
            let Data::List(List { kind: Kind::Options(n), .. }) = &select.data else { return Ok(()) };
            let n = *n;
            let (o, b) = (c.node_arg(0)?, node_of(c.cx, c.arg(1)));
            change::insert(c.cx, &c.w, n, o, b)?;
        }
    });
    class!(t, "Attr", "", |c| {
        field "ownerElement";
        get "name" { c.field("name")? }
        get "nodeName" { c.field("name")? }
        get "localName" { c.field("name")? }
        get "nodeType" { 2 }
        get "specified" { true }
        get "namespaceURI" { None::<String> }
        get "nodeValue" { c.field("value")? }
        rw "value" { c.field("value")? } {
            let v = c.arg(0);
            let (e, name) = (c.field("ownerElement")?, c.field("name")?);
            let (name, text) = (c.cx.to_rust_string(name)?, c.str(0)?);
            c.set_field("value", v)?;
            if let Some(n) = node_of(c.cx, e) { change::set_attribute(c.cx, &c.w, n, &name, Some(&text))?; }
        }
    });
    class!(t, "NamedNodeMap", "", |c| {
        exotic (Items)
        fun "getNamedItem" 1 {
            let k = c.str(0)?;
            let k = c.cx.key(&k);
            let v = c.cx.get(c.me, k)?;
            if c.cx.host::<Obj>(v).is_some() { v } else { Value::NULL }
        }
    } + walkable + item);
    class!(t, "DOMTokenList", "", |c| {
        exotic (Items)
        rw "value" { let (n, a) = c.token_list()?; attribute(&c.s().doc, n, a).unwrap_or_default().to_string() } {
            let ((n, a), v) = (c.token_list()?, c.str(0)?);
            change::set_attribute(c.cx, &c.w, n, a, Some(&v))?;
        }
        fun "toString" 0 { let (n, a) = c.token_list()?; attribute(&c.s().doc, n, a).unwrap_or_default().to_string() }
        fun "contains" 1 { let ((n, a), v) = (c.token_list()?, c.str(0)?); words(&c.s(), n, a).contains(&v) }
        fun "add" 0 {
            let ((n, a), new) = (c.token_list()?, c.given(0, usize::MAX)?);
            let mut all = words(&c.s(), n, a);
            for t in new { if !all.contains(&t) { all.push(t); } }
            c.write_words(n, a, &all)?;
        }
        fun "remove" 0 {
            let ((n, a), old) = (c.token_list()?, c.given(0, usize::MAX)?);
            let mut all = words(&c.s(), n, a);
            all.retain(|t| !old.contains(t));
            c.write_words(n, a, &all)?;
        }
        fun "toggle" 1 {
            let ((n, a), one) = (c.token_list()?, c.given(0, 1)?);
            let one = one.concat();
            let mut all = words(&c.s(), n, a);
            let has = all.contains(&one);
            let on = if c.a.len() > 1 && !c.arg(1).is_undefined() { c.yes(1) } else { !has };
            if on != has {
                if on { all.push(one); } else { all.retain(|t| *t != one); }
                c.write_words(n, a, &all)?;
            }
            on
        }
        fun "replace" 2 {
            let ((n, a), g) = (c.token_list()?, c.given(0, 2)?);
            let mut all = words(&c.s(), n, a);
            match (all.iter().position(|t| Some(t) == g.first()), g.get(1)) {
                (Some(i), Some(new)) => {
                    all[i].clone_from(new);
                    let mut seen = vec![];
                    all.retain(|t| { let first = !seen.contains(t); seen.push(t.clone()); first });
                    c.write_words(n, a, &all)?;
                    true
                }
                _ => false,
            }
        }
        fun "supports" 1 { matches!(c.str(0)?.as_str(), "stylesheet" | "icon" | "noopener" | "noreferrer") }
    } + walkable + walk_methods + item);
    class!(t, "DOMStringMap", "", |c| { exotic(Items) });
}
