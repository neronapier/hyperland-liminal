//! How the classes of the web are written: each one is a table of members (`members!`), and what is common to all of
//! them (whose object it is, turning arguments and results into values) is here, only once.
use super::event::EventData;
use crate::{
    state::State,
    world::{Run, World},
};
use lb_dom::NodeId;
use lb_js::{
    Args, ClassId, ClassSpec, Cx, Error, ExceptionInfo, HostData, JsResult, Object, Tracer, Value,
};
use std::{
    cell::{Cell, RefMut},
    rc::Rc,
};

/// Someone who waits for an event.
#[derive(Clone)]
pub struct Listener {
    pub name: Rc<str>,
    pub call: Value,
    pub capture: bool,
    pub once: bool,
    pub passive: bool,
    /// Put with `onclick = …`: there is only one, and it can be read back.
    pub handler: bool,
    /// The text of the attribute it was made from.
    pub source: Option<Rc<str>>,
    pub gone: Rc<Cell<bool>>,
}

/// What an object of the web is.
pub enum Data {
    /// Only its listeners and its fields matter.
    Plain,
    Range(crate::ranges::Ends),
    Window,
    /// The window of another document: only messages go there.
    Peer(std::rc::Weak<World>),
    /// One of another process, by its number.
    Far(u64),
    /// `getContext("2d")`.
    Canvas(Rc<std::cell::RefCell<super::canvas::Context>>),
    /// `CanvasGradient` and `CanvasPattern`.
    Ink(super::canvas::Look),
    /// `Path2D`.
    Path(lb_gfx::Path),
    Node(NodeId),
    Event(Box<EventData>),
    List(super::lists::List),
    Style(super::style::Style),
    Net(super::net::Net),
    Observer(super::observer::Observer),
    /// `DataTransfer`.
    Clip(crate::events::Clip),
    Animation(crate::motion::Scripted),
    /// `KeyframeEffect`.
    Effect(Rc<std::cell::RefCell<crate::motion::Effect>>),
}

/// The data of every object of the web.
pub struct Obj {
    pub w: Rc<World>,
    pub data: Data,
    pub listeners: Vec<Listener>,
    /// Values that belong to it and are told apart by their name.
    pub fields: Vec<(&'static str, Value)>,
}

impl Obj {
    pub fn new(w: &Rc<World>, data: Data) -> Self {
        Self {
            w: w.clone(),
            data,
            listeners: vec![],
            fields: vec![],
        }
    }
    pub fn field(&self, name: &str) -> Option<Value> {
        self.fields.iter().find(|f| f.0 == name).map(|f| f.1)
    }
    pub fn set_field(&mut self, name: &'static str, v: Value) {
        match self.fields.iter_mut().find(|f| f.0 == name) {
            Some(f) => f.1 = v,
            None => self.fields.push((name, v)),
        }
    }
}

impl HostData for Obj {
    fn trace(&self, t: &mut Tracer) {
        self.listeners.iter().for_each(|l| t.value(l.call));
        self.fields.iter().for_each(|f| t.value(f.1));
        match &self.data {
            Data::Node(n) => super::node::trace_tree(&self.w, *n, t),
            Data::Window => super::node::trace_waiting(&self.w, t),
            Data::Event(e) => e.trace(t),
            Data::List(l) => l
                .nodes()
                .iter()
                .for_each(|n| super::node::trace_tree(&self.w, *n, t)),
            Data::Style(s) => {
                if let Some(n) = s.node() {
                    super::node::trace_tree(&self.w, n, t);
                }
            }
            Data::Range(r) => {
                let (a, b) = r.get();
                super::node::trace_tree(&self.w, a.node, t);
                super::node::trace_tree(&self.w, b.node, t);
            }
            Data::Observer(o) => o.trace(t),
            Data::Canvas(c) => c.borrow().trace(t),
            Data::Animation(crate::motion::Scripted { effect: e, .. }) | Data::Effect(e) => {
                if let Some(n) = e.borrow().target {
                    super::node::trace_tree(&self.w, n, t);
                }
            }
            Data::Plain
            | Data::Ink(_)
            | Data::Path(_)
            | Data::Peer(_)
            | Data::Far(_)
            | Data::Net(_)
            | Data::Clip(_) => {}
        }
    }
    fn heap_size(&self) -> usize {
        match &self.data {
            // The node counts too: a script that makes them without end has to find its limit.
            Data::Node(_) => 400,
            Data::Net(n) => 200 + n.size(),
            Data::Canvas(c) => 1000 + c.borrow().size(),
            Data::Clip(c) => {
                200 + c
                    .borrow()
                    .iter()
                    .map(|(k, t)| k.len() + t.len())
                    .sum::<usize>()
            }
            Data::Path(p) => 200 + p.segments.len() * 32,
            _ => 200,
        }
    }
}

/// A call to a member: the engine, the arguments and whose member it is.
pub struct Call<'a> {
    pub cx: &'a mut Cx,
    pub a: &'a Args,
    pub w: Rc<World>,
    pub me: Object,
}

pub fn world(cx: &Cx) -> Option<Rc<World>> {
    cx.host::<Obj>(cx.global()).map(|o| o.w.clone())
}

pub fn run<R: Js>(cx: &mut Cx, a: &Args, f: impl FnOnce(&mut Call) -> JsResult<R>) -> JsResult {
    // A function called without `this` is one of `window`.
    let me = a.this.as_object().unwrap_or_else(|| cx.global());
    let Some(w) = world(cx) else {
        return Err(cx.type_error("Illegal invocation"));
    };
    let mut c = Call { cx, a, w, me };
    let r = f(&mut c)?;
    let w = c.w;
    r.js(cx, &w)
}

impl Call<'_> {
    pub fn arg(&self, i: usize) -> Value {
        self.a.get(i)
    }
    pub fn str(&mut self, i: usize) -> JsResult<String> {
        if i >= self.a.len() {
            return Err(self.cx.type_error(format!("{} arguments required", i + 1)));
        }
        self.cx.to_rust_string(self.arg(i))
    }
    /// `None` if it was left out.
    pub fn opt_str(&mut self, i: usize) -> JsResult<Option<String>> {
        match self.arg(i) {
            v if v.is_undefined() => Ok(None),
            v => self.cx.to_rust_string(v).map(Some),
        }
    }
    /// `None` also for `null`.
    pub fn null_str(&mut self, i: usize) -> JsResult<Option<String>> {
        match self.arg(i) {
            v if v.is_nullish() => Ok(None),
            v => self.cx.to_rust_string(v).map(Some),
        }
    }
    pub fn yes(&self, i: usize) -> bool {
        self.cx.truthy(self.arg(i))
    }
    pub fn num(&mut self, i: usize) -> JsResult<f64> {
        self.cx.to_number(self.arg(i))
    }
    /// A finite number, or 0.
    pub fn real(&mut self, i: usize) -> JsResult<f64> {
        let v = self.num(i)?;
        Ok(if v.is_finite() { v } else { 0.0 })
    }
    pub fn index(&mut self, i: usize) -> JsResult<usize> {
        Ok(self.cx.to_uint32(self.arg(i))? as usize)
    }
    pub fn int(&mut self, i: usize) -> JsResult<i32> {
        self.cx.to_int32(self.arg(i))
    }
    pub fn obj(&mut self) -> JsResult<&mut Obj> {
        if self.cx.host::<Obj>(self.me).is_none() {
            return Err(self.cx.type_error("Illegal invocation"));
        }
        // It has just been found.
        match self.cx.host_mut::<Obj>(self.me) {
            Some(o) => Ok(o),
            None => Err(Error::Throw(Value::UNDEFINED)),
        }
    }
    pub fn node(&mut self) -> JsResult<NodeId> {
        match self.obj()?.data {
            Data::Node(n) => Ok(n),
            _ => Err(self.cx.type_error("Illegal invocation")),
        }
    }
    pub fn field(&mut self, name: &str) -> JsResult {
        Ok(self.obj()?.field(name).unwrap_or_default())
    }
    pub fn set_field(&mut self, name: &'static str, v: impl Into<Value>) -> JsResult<()> {
        let v = v.into();
        self.obj()?.set_field(name, v);
        Ok(())
    }
    pub fn opt_node_arg(&mut self, i: usize) -> JsResult<Option<NodeId>> {
        let v = self.arg(i);
        if v.is_nullish() {
            return Ok(None);
        }
        self.node_arg(i).map(Some)
    }
    pub fn node_arg(&mut self, i: usize) -> JsResult<NodeId> {
        node_of(self.cx, self.arg(i)).ok_or_else(|| {
            self.cx
                .type_error(format!("parameter {} is not of type 'Node'", i + 1))
        })
    }
    pub fn s(&self) -> RefMut<'_, State> {
        self.w.state.borrow_mut()
    }
    /// The same page, to do what the person could do.
    pub fn page(&mut self) -> Run<'_> {
        Run {
            w: self.w.clone(),
            cx: Some(self.cx),
        }
    }
    pub fn fail<T>(&mut self, name: &str, message: &str) -> JsResult<T> {
        Err(dom_error(self.cx, &self.w, name, message))
    }
    pub fn make(&mut self, class: &str, data: Data) -> JsResult<Object> {
        make(self.cx, &self.w, class, data)
    }
    /// What `new` returns, with the prototype of whoever inherits from the class.
    pub fn build(&mut self, class: &str, data: Data) -> JsResult<Object> {
        let id = class_id(self.cx, &self.w, class)?;
        self.cx.construct_host(self.a, id, Obj::new(&self.w, data))
    }
    /// A member of a dictionary; undefined if there is none.
    pub fn option(&mut self, i: usize, name: &str) -> JsResult {
        option(self.cx, self.arg(i), name)
    }
    pub fn option_str(&mut self, i: usize, name: &str) -> JsResult<Option<String>> {
        match self.option(i, name)? {
            v if v.is_undefined() => Ok(None),
            v => self.cx.to_rust_string(v).map(Some),
        }
    }
}

pub fn option(cx: &mut Cx, v: Value, name: &str) -> JsResult {
    match v.as_object() {
        Some(o) => cx.get_str(o, name),
        None => Ok(Value::UNDEFINED),
    }
}

pub fn node_of(cx: &Cx, v: Value) -> Option<NodeId> {
    match cx.host::<Obj>(v)?.data {
        Data::Node(n) => Some(n),
        _ => None,
    }
}

pub fn class_id(cx: &mut Cx, w: &World, name: &str) -> JsResult<ClassId> {
    let id = w.web.classes.borrow().get(name).copied();
    id.ok_or_else(|| cx.type_error(format!("{name} is not available")))
}

pub fn make(cx: &mut Cx, w: &Rc<World>, class: &str, data: Data) -> JsResult<Object> {
    let id = class_id(cx, w, class)?;
    Ok(cx.new_host(id, Obj::new(w, data)))
}

/// A `DOMException`.
pub fn dom_error(cx: &mut Cx, w: &Rc<World>, name: &str, message: &str) -> Error {
    match exception(cx, w, name, message) {
        Ok(o) => Error::Throw(o.into()),
        Err(e) => e,
    }
}

pub fn exception(cx: &mut Cx, w: &Rc<World>, name: &str, message: &str) -> JsResult<Object> {
    let mut o = Obj::new(w, Data::Plain);
    let (n, m) = (cx.string(name), cx.string(message));
    o.fields = vec![("name", n.into()), ("message", m.into())];
    let id = class_id(cx, w, "DOMException")?;
    Ok(cx.new_host(id, o))
}

/// The two fields of a `DOMException`, or of a class of the page that extends it.
fn exception_fields(cx: &Cx, v: Value) -> Option<(Value, Value)> {
    let o = cx.host::<Obj>(v.as_object()?)?;
    let field = |name| o.fields.iter().find(|f| f.0 == name).map(|f| f.1);
    Some((field("name")?, field("message")?))
}
pub fn is_exception(cx: &Cx, v: Value) -> bool {
    exception_fields(cx, v).is_some()
}
/// `Cx::exception_info`, which does not run getters: those of a `DOMException` are looked at here.
pub fn exception_info(cx: &mut Cx, v: Value) -> ExceptionInfo {
    let mut info = cx.exception_info(v);
    if let Some((name, message)) = exception_fields(cx, v) {
        info.name = cx.to_rust_string(name).unwrap_or_default();
        info.message = cx.to_rust_string(message).unwrap_or_default();
    }
    info
}

/// What a member returns.
pub trait Js {
    fn js(self, cx: &mut Cx, w: &Rc<World>) -> JsResult;
}
macro_rules! direct {
    ($($t:ty),*) => { $(
        impl Js for $t {
            fn js(self, _: &mut Cx, _: &Rc<World>) -> JsResult { Ok(self.into()) }
        }
    )* };
}
direct!(Object, bool, i32, u32, usize, f64);
impl Js for Value {
    fn js(self, _: &mut Cx, _: &Rc<World>) -> JsResult {
        Ok(self)
    }
}
impl Js for f32 {
    fn js(self, _: &mut Cx, _: &Rc<World>) -> JsResult {
        Ok(Value::number(f64::from(self)))
    }
}
impl Js for () {
    fn js(self, _: &mut Cx, _: &Rc<World>) -> JsResult {
        Ok(Value::UNDEFINED)
    }
}
impl Js for &str {
    fn js(self, cx: &mut Cx, _: &Rc<World>) -> JsResult {
        Ok(cx.string(self).into())
    }
}
impl Js for String {
    fn js(self, cx: &mut Cx, _: &Rc<World>) -> JsResult {
        Ok(cx.string(&self).into())
    }
}
impl Js for NodeId {
    fn js(self, cx: &mut Cx, w: &Rc<World>) -> JsResult {
        super::node::wrap(cx, w, self).map(Value::from)
    }
}
impl<T: Js> Js for Option<T> {
    fn js(self, cx: &mut Cx, w: &Rc<World>) -> JsResult {
        match self {
            Some(v) => v.js(cx, w),
            None => Ok(Value::NULL),
        }
    }
}
impl<T: Js> Js for Vec<T> {
    fn js(self, cx: &mut Cx, w: &Rc<World>) -> JsResult {
        let all: JsResult<Vec<Value>> = self.into_iter().map(|v| v.js(cx, w)).collect();
        Ok(cx.new_array(all?).into())
    }
}

/// The classes as they are being defined.
pub struct Table<'a> {
    pub cx: &'a mut Cx,
    pub w: &'a Rc<World>,
}
impl Table<'_> {
    pub fn define(&mut self, name: &'static str, parent: &str, spec: ClassSpec) {
        let parent = self.w.web.classes.borrow().get(parent).copied();
        let spec = match parent {
            Some(p) => spec.inherits(p),
            None => spec,
        };
        // Any of them can be extended, as in `class extends HTMLButtonElement`.
        let extends =
            name != "HTMLElement" && name.starts_with("HTML") && name.ends_with("Element");
        let spec = if extends {
            spec.constructor(0, |cx, a| run(cx, a, super::node::custom_element))
        } else {
            spec
        };
        let id = self.cx.define_class(spec);
        self.w.web.classes.borrow_mut().insert(name, id);
        self.cx.install_class(id);
    }
}

/// Members of a class. `c` is the `Call`; each body gives something that is `Js`, and may use `?`.
///
/// `get`, `rw` (reads and writes), `fun` with how many arguments, `stat` (of the class), `new`, `iter`, `num`
/// (constants), and what is only an attribute with another name: `text`, `flag`, `int`, `link`. `on`: handlers.
/// `field`: what an event or a similar thing carries.
macro_rules! members {
    ($s:ident $c:ident) => {};
    ($s:ident $c:ident get $n:literal $b:block $($r:tt)*) => {
        $s = $s.getter($n, |cx, a| $crate::web::core::run(cx, a, |$c| { let _ = &$c; Ok($b) }));
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident rw $n:literal $g:block $p:block $($r:tt)*) => {
        $s = $s.accessor($n,
            |cx, a| $crate::web::core::run(cx, a, |$c| { let _ = &$c; Ok($g) }),
            |cx, a| $crate::web::core::run(cx, a, |$c| { let _ = &$c; $p; Ok(()) }));
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident fun $n:literal $l:literal $b:block $($r:tt)*) => {
        $s = $s.method($n, $l, |cx, a| $crate::web::core::run(cx, a, |$c| { let _ = &$c; Ok($b) }));
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident stat $n:literal $l:literal $b:block $($r:tt)*) => {
        $s = $s.static_method($n, $l, |cx, a| $crate::web::core::run(cx, a, |$c| { let _ = &$c; Ok($b) }));
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident new $l:literal $b:block $($r:tt)*) => {
        $s = $s.constructor($l, |cx, a| $crate::web::core::run(cx, a, |$c| Ok($b)));
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident iter $b:block $($r:tt)*) => {
        $s = $s.symbol_method(lb_js::symbols::ITERATOR, 0, |cx, a| $crate::web::core::run(cx, a, |$c| Ok($b)));
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident num $($n:literal = $v:literal),*; $($r:tt)*) => {
        $( $s = $s.constant($n, f64::from($v)); )*
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident text $($n:literal = $a:literal),*; $($r:tt)*) => {
        $( $s = $s.accessor($n,
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::get_text(c, $a)),
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::set_text(c, $a))); )*
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident flag $($n:literal = $a:literal),*; $($r:tt)*) => {
        $( $s = $s.accessor($n,
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::get_flag(c, $a)),
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::set_flag(c, $a))); )*
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident int $($n:literal = $a:literal or $d:literal),*; $($r:tt)*) => {
        $( $s = $s.accessor($n,
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::get_int(c, $a, $d)),
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::set_text(c, $a))); )*
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident link $($n:literal = $a:literal),*; $($r:tt)*) => {
        $( $s = $s.accessor($n,
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::get_link(c, $a)),
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::node::set_text(c, $a))); )*
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident on $($n:literal),*; $($r:tt)*) => {
        $( $s = $s.accessor(concat!("on", $n),
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::event::get_handler(c, $n)),
            |cx, a| $crate::web::core::run(cx, a, |c| $crate::web::event::set_handler(c, $n))); )*
        members!($s $c $($r)*);
    };
    ($s:ident $c:ident field $($n:literal),*; $($r:tt)*) => {
        $( $s = $s.getter($n, |cx, a| $crate::web::core::run(cx, a, |c| c.field($n))); )*
        members!($s $c $($r)*);
    };
}

/// `class!(table, "Name", "Parent", |c| { members } + shared)`. Before the members, `exotic (…)` if it has some that
/// are not fixed; after them, the macros with the members it shares with other classes.
macro_rules! class {
    ($t:expr, $n:literal, $p:literal, |$c:ident| { exotic ($x:expr) $($m:tt)* } $(+ $more:ident)*) => {
        class!(@ $t, $n, $p, $c, lb_js::ClassSpec::new($n).exotic($x), { $($m)* } $($more)*)
    };
    ($t:expr, $n:literal, $p:literal, |$c:ident| { $($m:tt)* } $(+ $more:ident)*) => {
        class!(@ $t, $n, $p, $c, lb_js::ClassSpec::new($n), { $($m)* } $($more)*)
    };
    (@ $t:expr, $n:literal, $p:literal, $c:ident, $s:expr, { $($m:tt)* } $($more:ident)*) => {{
        #[allow(unused_mut)]
        let mut s = $s;
        members!(s $c $($m)*);
        $( $more!(s $c); )*
        $t.define($n, $p, s);
    }};
}
pub(crate) use {class, members};
