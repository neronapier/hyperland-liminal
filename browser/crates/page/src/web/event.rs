//! Events for scripts: their classes, who listens, and how they travel through the tree.
use super::{
    core::{Call, Data, Js, Listener, Obj, Table, class, dom_error, make, members, option},
    node,
};
use crate::{
    events::{Clip, Detail, Event, Mouse, Target},
    protocol::Mods,
    state::attribute,
    world::World,
};
use lb_dom::NodeId;
use lb_js::{Cx, Error, Fatal, JsResult, Object, Tracer, Value};
use std::{cell::Cell, rc::Rc};

/// Listeners that call each other without end, before the native stack is the one that complains.
const MAX_DEPTH: u32 = 60;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Window,
    Node(NodeId),
    Object(Object),
}

#[derive(Default)]
pub struct EventData {
    pub name: Rc<str>,
    pub bubbles: bool,
    pub cancelable: bool,
    pub composed: bool,
    pub trusted: bool,
    pub prevented: bool,
    pub stopped: bool,
    pub stopped_now: bool,
    /// The listener that is running promised not to cancel it.
    passive: bool,
    dispatching: bool,
    phase: u8,
    time: f64,
    target: Option<Place>,
    current: Option<Place>,
    path: Vec<(Place, Place)>,
}

impl EventData {
    pub fn trace(&self, t: &mut Tracer) {
        let all = self.path.iter().flat_map(|(a, b)| [*a, *b]);
        for p in all.chain(self.target).chain(self.current) {
            if let Place::Object(o) = p {
                t.object(o);
            }
        }
    }
}

impl Js for Place {
    fn js(self, cx: &mut Cx, w: &Rc<World>) -> JsResult {
        match self {
            Self::Window => Ok(cx.global().into()),
            Self::Node(n) => n.js(cx, w),
            Self::Object(o) => Ok(o.into()),
        }
    }
}

impl Call<'_> {
    pub fn event(&mut self) -> JsResult<&mut EventData> {
        if !matches!(self.obj()?.data, Data::Event(_)) {
            return Err(self.cx.type_error("Illegal invocation"));
        }
        match &mut self.obj()?.data {
            Data::Event(e) => Ok(e),
            _ => Err(Error::Throw(Value::UNDEFINED)),
        }
    }

    /// Where this object is in the path of an event.
    fn place(&mut self) -> JsResult<Place> {
        Ok(match self.obj()?.data {
            Data::Window => Place::Window,
            Data::Node(n) => Place::Node(n),
            _ => Place::Object(self.me),
        })
    }

    /// `new …Event(name, {…})`: what its class carries is taken from the dictionary, or is as said here.
    fn new_event(&mut self, class: &str, fields: &[(&'static str, Value)]) -> JsResult<Object> {
        let name = self.str(0)?;
        let mut flag = |n: &str| -> JsResult<bool> {
            let v = self.option(1, n)?;
            Ok(self.cx.truthy(v))
        };
        let e = EventData {
            bubbles: flag("bubbles")?,
            cancelable: flag("cancelable")?,
            composed: flag("composed")?,
            name: name.into(),
            time: self.w.web.now(),
            ..EventData::default()
        };
        let o = self.build(class, Data::Event(Box::new(e)))?;
        for (n, d) in fields {
            let given = self.option(1, n)?;
            let v = if given.is_undefined() { *d } else { given };
            if let Some(o) = self.cx.host_mut::<Obj>(o) {
                o.set_field(n, v);
            }
        }
        Ok(o)
    }
}

const ZERO: Value = Value::ZERO;
const NO: Value = Value::FALSE;
const NULL: Value = Value::NULL;
const UNDEFINED: Value = Value::UNDEFINED;
type Fields = &'static [(&'static str, Value)];
const UI: Fields = &[("view", NULL), ("detail", ZERO)];
const MODS: Fields = &[
    ("ctrlKey", NO),
    ("shiftKey", NO),
    ("altKey", NO),
    ("metaKey", NO),
];
const MOUSE: Fields = &[
    ("screenX", ZERO),
    ("screenY", ZERO),
    ("clientX", ZERO),
    ("clientY", ZERO),
    ("button", ZERO),
    ("buttons", ZERO),
    ("relatedTarget", NULL),
    ("movementX", ZERO),
    ("movementY", ZERO),
];

/// Defines a class that only adds what it carries.
macro_rules! carrier {
    ($t:expr, $n:literal, $p:literal, [$($base:expr),*], { $($f:literal = $d:expr),* }) => {
        class!($t, $n, $p, |c| {
            new 1 {
                let mut all: Vec<(&'static str, Value)> = vec![];
                $( all.extend($base); )*
                all.extend([$(($f, $d)),*] as [(&'static str, Value); _]);
                c.new_event($n, &all)?
            }
            field $($f),*;
        });
    };
}

pub fn classes(t: &mut Table) {
    class!(t, "EventTarget", "", |c| {
        new 0 { c.build("EventTarget", Data::Plain)? }
        fun "addEventListener" 2 { listen(c)? }
        fun "removeEventListener" 2 { unlisten(c)? }
        fun "dispatchEvent" 1 { send(c)? }
    });
    class!(t, "Event", "", |c| {
        new 1 { c.new_event("Event", &[])? }
        num "NONE" = 0, "CAPTURING_PHASE" = 1, "AT_TARGET" = 2, "BUBBLING_PHASE" = 3;
        get "type" { c.event()?.name.to_string() }
        get "target" { c.event()?.target }
        get "srcElement" { c.event()?.target }
        get "currentTarget" { c.event()?.current }
        get "eventPhase" { u32::from(c.event()?.phase) }
        get "bubbles" { c.event()?.bubbles }
        get "cancelable" { c.event()?.cancelable }
        get "composed" { c.event()?.composed }
        get "defaultPrevented" { c.event()?.prevented }
        get "isTrusted" { c.event()?.trusted }
        get "timeStamp" { c.event()?.time }
        rw "returnValue" { !c.event()?.prevented } { if !c.yes(0) { prevent(c)?; } }
        rw "cancelBubble" { c.event()?.stopped } { if c.yes(0) { c.event()?.stopped = true; } }
        fun "preventDefault" 0 { prevent(c)? }
        fun "stopPropagation" 0 { c.event()?.stopped = true; }
        fun "stopImmediatePropagation" 0 {
            let e = c.event()?;
            e.stopped = true;
            e.stopped_now = true;
        }
        fun "composedPath" 0 { c.event()?.path.iter().map(|p| p.0).collect::<Vec<_>>() }
        fun "initEvent" 3 { init(c)? }
    });
    class!(t, "CustomEvent", "Event", |c| {
        new 1 { c.new_event("CustomEvent", &[("detail", NULL)])? }
        field "detail";
        fun "initCustomEvent" 4 {
            init(c)?;
            let v = c.arg(3);
            c.set_field("detail", v)?;
        }
    });
    class!(t, "UIEvent", "Event", |c| {
        new 1 { c.new_event("UIEvent", UI)? }
        field "view", "detail";
        get "which" { c.field("which")? }
    });
    class!(t, "MouseEvent", "UIEvent", |c| {
        new 1 { c.new_event("MouseEvent", &[UI, MODS, MOUSE].concat())? }
        field "screenX", "screenY", "clientX", "clientY", "button", "buttons", "relatedTarget", "movementX",
            "movementY", "ctrlKey", "shiftKey", "altKey", "metaKey";
        get "x" { c.field("clientX")? }
        get "y" { c.field("clientY")? }
        get "pageX" { on_page(c, true)? }
        get "pageY" { on_page(c, false)? }
        get "offsetX" { inside(c, true)? }
        get "offsetY" { inside(c, false)? }
        get "layerX" { inside(c, true)? }
        get "layerY" { inside(c, false)? }
        get "which" {
            let b = c.field("button")?;
            c.cx.to_number(b)? + 1.0
        }
        fun "getModifierState" 1 { modifier(c)? }
    });
    carrier!(t, "PointerEvent", "MouseEvent", [UI, MODS, MOUSE], {
        "pointerId" = ZERO, "width" = Value::number(1.0), "height" = Value::number(1.0), "pressure" = ZERO,
        "tiltX" = ZERO, "tiltY" = ZERO, "twist" = ZERO, "tangentialPressure" = ZERO, "pointerType" = UNDEFINED,
        "isPrimary" = NO
    });
    class!(t, "WheelEvent", "MouseEvent", |c| {
        new 1 {
            let own = [("deltaX", ZERO), ("deltaY", ZERO), ("deltaZ", ZERO), ("deltaMode", ZERO)];
            c.new_event("WheelEvent", &[UI, MODS, MOUSE, &own].concat())?
        }
        num "DOM_DELTA_PIXEL" = 0, "DOM_DELTA_LINE" = 1, "DOM_DELTA_PAGE" = 2;
        field "deltaX", "deltaY", "deltaZ", "deltaMode";
    });
    class!(t, "KeyboardEvent", "UIEvent", |c| {
        new 1 {
            let empty = c.cx.string("").into();
            let own = [("key", empty), ("code", empty), ("location", ZERO), ("repeat", NO), ("isComposing", NO),
                ("keyCode", ZERO), ("charCode", ZERO)];
            c.new_event("KeyboardEvent", &[UI, MODS, &own].concat())?
        }
        num "DOM_KEY_LOCATION_STANDARD" = 0, "DOM_KEY_LOCATION_LEFT" = 1, "DOM_KEY_LOCATION_RIGHT" = 2,
            "DOM_KEY_LOCATION_NUMPAD" = 3;
        field "key", "code", "location", "repeat", "isComposing", "keyCode", "charCode", "ctrlKey", "shiftKey",
            "altKey", "metaKey";
        get "which" { c.field("keyCode")? }
        fun "getModifierState" 1 { modifier(c)? }
    });
    class!(t, "InputEvent", "UIEvent", |c| {
        new 1 {
            let empty = c.cx.string("").into();
            let own = [("data", NULL), ("inputType", empty), ("isComposing", NO), ("dataTransfer", NULL)];
            c.new_event("InputEvent", &[UI, &own].concat())?
        }
        field "data", "inputType", "isComposing", "dataTransfer";
        fun "getTargetRanges" 0 {
            let r = c.field("ranges")?;
            if r.is_undefined() { c.cx.new_array(vec![]).into() } else { r }
        }
    });
    carrier!(t, "CompositionEvent", "UIEvent", [UI], { "data" = NULL });
    carrier!(t, "FocusEvent", "UIEvent", [UI], { "relatedTarget" = NULL });
    carrier!(t, "SubmitEvent", "Event", [], { "submitter" = NULL });
    carrier!(t, "FormDataEvent", "Event", [], { "formData" = NULL });
    carrier!(t, "CloseEvent", "Event", [], { "wasClean" = NO, "code" = ZERO, "reason" = UNDEFINED });
    carrier!(t, "ProgressEvent", "Event", [], { "lengthComputable" = NO, "loaded" = ZERO, "total" = ZERO });
    carrier!(t, "AnimationPlaybackEvent", "Event", [], { "currentTime" = NULL, "timelineTime" = NULL });
    carrier!(t, "PopStateEvent", "Event", [], { "state" = NULL });
    carrier!(t, "HashChangeEvent", "Event", [], { "oldURL" = NULL, "newURL" = NULL });
    carrier!(t, "PageTransitionEvent", "Event", [], { "persisted" = NO });
    carrier!(t, "StorageEvent", "Event", [], {
        "key" = NULL, "oldValue" = NULL, "newValue" = NULL, "url" = NULL, "storageArea" = NULL
    });
    carrier!(t, "ErrorEvent", "Event", [], {
        "message" = UNDEFINED, "filename" = UNDEFINED, "lineno" = ZERO, "colno" = ZERO, "error" = UNDEFINED
    });
    carrier!(t, "PromiseRejectionEvent", "Event", [], { "promise" = NULL, "reason" = UNDEFINED });
    carrier!(t, "MessageEvent", "Event", [], {
        "data" = NULL, "origin" = UNDEFINED, "lastEventId" = UNDEFINED, "source" = NULL, "ports" = UNDEFINED
    });
    carrier!(t, "MediaQueryListEvent", "Event", [], { "media" = UNDEFINED, "matches" = NO });
    carrier!(t, "ToggleEvent", "Event", [], { "oldState" = UNDEFINED, "newState" = UNDEFINED });
    carrier!(t, "AnimationEvent", "Event", [], {
        "animationName" = UNDEFINED, "elapsedTime" = ZERO, "pseudoElement" = UNDEFINED
    });
    carrier!(t, "TransitionEvent", "Event", [], {
        "propertyName" = UNDEFINED, "elapsedTime" = ZERO, "pseudoElement" = UNDEFINED
    });
    carrier!(t, "ClipboardEvent", "Event", [], { "clipboardData" = NULL });
    carrier!(t, "DragEvent", "MouseEvent", [UI, MODS, MOUSE], {
        "dataTransfer" = NULL
    });
}

/// What goes to the clipboard, and if it is the page that has put it.
pub struct Copied {
    pub text: String,
    pub html: String,
    pub own: bool,
}

/// Lets the page put something else in what is going to be copied. `None`: there is nothing to copy.
pub fn copying(w: &Rc<World>, cx: &mut Cx, name: &'static str) -> Option<Copied> {
    let (text, target) = {
        let mut s = w.state.borrow_mut();
        let text = s.selected_text();
        (text, s.style_state.focus.or_else(|| s.body()))
    };
    let clip = Clip::default();
    let e = Event::cancelable(name).with(Detail::Clipboard(clip.clone()));
    let own = target.is_some_and(|t| !fire(w, cx, Target::Node(t), &e));
    let (text, html) = if own {
        let put = std::mem::take(&mut *clip.borrow_mut());
        let of = |kind| put.iter().find(|d| d.0 == kind).map(|d| d.1.clone());
        (
            of("text/plain").unwrap_or_default(),
            of("text/html").unwrap_or_default(),
        )
    } else if text.is_empty() {
        return None;
    } else {
        let html = w.state.borrow_mut().selected_html();
        (text, html.unwrap_or_default())
    };
    (!text.is_empty() || !html.is_empty()).then_some(Copied { text, html, own })
}

fn prevent(c: &mut Call) -> JsResult<()> {
    let e = c.event()?;
    if e.cancelable && !e.passive {
        e.prevented = true;
    }
    Ok(())
}

fn init(c: &mut Call) -> JsResult<()> {
    let (name, b, x) = (c.str(0)?, c.yes(1), c.yes(2));
    let e = c.event()?;
    if !e.dispatching {
        *e = EventData {
            name: name.into(),
            bubbles: b,
            cancelable: x,
            time: e.time,
            ..EventData::default()
        };
    }
    Ok(())
}

fn on_page(c: &mut Call, x: bool) -> JsResult<f64> {
    let v = c.field(if x { "clientX" } else { "clientY" })?;
    let p = c.s().scroll.page;
    Ok(c.cx.to_number(v)? + f64::from(if x { p.x } else { p.y }))
}

fn inside(c: &mut Call, x: bool) -> JsResult<f64> {
    let v = c.field(if x { "clientX" } else { "clientY" })?;
    let v = c.cx.to_number(v)?;
    let Some(Place::Node(n)) = c.event()?.target else {
        return Ok(v);
    };
    let mut s = c.s();
    s.relayout();
    let r = s.layout.bounding_rect(&s.scroll, n).unwrap_or_default();
    let b = s.layout.metrics(n).unwrap_or_default().border_widths;
    Ok(v - f64::from(if x { r.x + b[3] } else { r.y + b[0] }))
}

fn modifier(c: &mut Call) -> JsResult {
    let field = match c.str(0)?.as_str() {
        "Control" => "ctrlKey",
        "Shift" => "shiftKey",
        "Alt" => "altKey",
        "Meta" => "metaKey",
        _ => return Ok(NO),
    };
    c.field(field)
}

// --- Who listens.

/// `capture` as a boolean or in a dictionary.
fn capture_of(c: &mut Call) -> JsResult<bool> {
    let v = c.arg(2);
    let v = if v.is_object() {
        option(c.cx, v, "capture")?
    } else {
        v
    };
    Ok(c.cx.truthy(v))
}

fn listen(c: &mut Call) -> JsResult<()> {
    let name: Rc<str> = c.str(0)?.into();
    let (call, options) = (c.arg(1), c.arg(2));
    let capture = capture_of(c)?;
    let once = option(c.cx, options, "once")?;
    let passive = option(c.cx, options, "passive")?;
    let signal = option(c.cx, options, "signal")?;
    if !call.is_object() {
        return Ok(());
    }
    let l = Listener {
        once: c.cx.truthy(once),
        // A page that listens to the wheel at the top would make every scroll wait for it.
        passive: c.cx.truthy(passive)
            || passive.is_undefined()
                && matches!(&*name, "wheel" | "mousewheel" | "touchstart" | "touchmove")
                && matches!(c.place()?, Place::Window),
        name: name.clone(),
        call,
        capture,
        handler: false,
        source: None,
        gone: Rc::new(Cell::new(false)),
    };
    if let Some(s) = signal.as_object() {
        let aborted = c.cx.get_str(s, "aborted")?;
        if c.cx.truthy(aborted) {
            return Ok(());
        }
        let gone = l.gone.clone();
        if let Some(o) = c.cx.host_mut::<Obj>(s) {
            // It is enough to mark it: whoever goes through the list drops it.
            o.listeners.push(Listener {
                name: "abort".into(),
                gone,
                call: NULL,
                ..l.clone()
            });
        }
    }
    let all = &mut c.obj()?.listeners;
    all.retain(|x| !x.gone.get() || x.call.is_null());
    if !all
        .iter()
        .any(|x| x.name == l.name && x.call == call && x.capture == capture && !x.handler)
    {
        all.push(l);
        c.w.web.hears(&name);
    }
    Ok(())
}

fn unlisten(c: &mut Call) -> JsResult<()> {
    let name = c.str(0)?;
    let call = c.arg(1);
    let capture = capture_of(c)?;
    c.obj()?.listeners.retain(|l| {
        let it = !l.handler && *l.name == *name && l.call == call && l.capture == capture;
        if it {
            l.gone.set(true);
        }
        !it
    });
    Ok(())
}

pub fn get_handler(c: &mut Call, name: &'static str) -> JsResult {
    if let Data::Node(n) = c.obj()?.data {
        from_attribute(c.cx, &c.w.clone(), n, name)?;
    }
    let l = &c.obj()?.listeners;
    Ok(l.iter()
        .find(|l| l.handler && *l.name == *name)
        .map_or(NULL, |l| l.call))
}

pub fn set_handler(c: &mut Call, name: &'static str) -> JsResult<()> {
    let call = c.arg(0);
    let me = c.me;
    put_handler(c.cx, &c.w.clone(), me, name, call, None);
    Ok(())
}

fn put_handler(
    cx: &mut Cx,
    w: &World,
    on: Object,
    name: &str,
    call: Value,
    source: Option<Rc<str>>,
) {
    let callable = cx.is_callable(call);
    let Some(o) = cx.host_mut::<Obj>(on) else {
        return;
    };
    let old = o
        .listeners
        .iter()
        .position(|l| l.handler && *l.name == *name);
    if !callable && source.is_none() {
        // The attribute, if there is one, no longer counts: an empty source says so.
        if let Some(i) = old {
            o.listeners[i].gone.set(true);
            o.listeners.remove(i);
        }
        return;
    }
    let l = Listener {
        name: name.into(),
        call,
        capture: false,
        once: false,
        passive: false,
        handler: true,
        source,
        gone: Rc::default(),
    };
    match old {
        // It keeps its turn.
        Some(i) => o.listeners[i] = l,
        None => o.listeners.push(l),
    }
    w.web.hears(name);
}

/// `onclick="…"`: it becomes a function the first time it is needed, and again if its text changes.
fn from_attribute(cx: &mut Cx, w: &Rc<World>, n: NodeId, name: &str) -> JsResult<()> {
    let text: Rc<str> = {
        let s = w.state.borrow();
        match attribute(&s.doc, n, &format!("on{name}")) {
            Some(t) => t.into(),
            None => return Ok(()),
        }
    };
    let on = node::wrap(cx, w, n)?;
    let window = w.state.borrow().body() == Some(n) && of_window(name);
    let holder = if window { cx.global() } else { on };
    let current = cx.host::<Obj>(holder).is_some_and(|o| {
        o.listeners
            .iter()
            .any(|l| l.handler && *l.name == *name && l.source.as_ref().is_none_or(|s| *s == text))
    });
    if current {
        return Ok(());
    }
    {
        let s = w.state.borrow();
        if !s
            .policies
            .allows_inline(lb_net::csp::Inline::ScriptAttribute, "", &text)
        {
            s.console(
                3,
                "La política de seguridad de la página no permite este código en un atributo.",
            );
            return Ok(());
        }
    }
    let args = if name == "error" && window {
        "event,source,lineno,colno,error"
    } else {
        "event"
    };
    let code = format!("(function on{name}({args}){{with(document)with(this){{{text}\n}}}})");
    let file = w.state.borrow().url.to_string();
    let f = match cx.eval_script(&code, &file, 1) {
        Ok(f) => f,
        Err(e) => {
            report(cx, w, e);
            NULL
        }
    };
    put_handler(cx, w, holder, name, f, Some(text));
    Ok(())
}

/// Those that in `<body>` belong to the window.
fn of_window(name: &str) -> bool {
    matches!(
        name,
        "load"
            | "error"
            | "blur"
            | "focus"
            | "resize"
            | "scroll"
            | "beforeunload"
            | "unload"
            | "hashchange"
            | "popstate"
            | "message"
            | "storage"
            | "online"
            | "offline"
            | "pageshow"
            | "pagehide"
            | "unhandledrejection"
            | "rejectionhandled"
            | "languagechange"
            | "afterprint"
            | "beforeprint"
    )
}

// --- Sending them.

fn send(c: &mut Call) -> JsResult<bool> {
    let Some(ev) = c.arg(0).as_object() else {
        return Err(c.cx.type_error("parameter 1 is not of type 'Event'"));
    };
    let (busy, name) = match c.cx.host::<Obj>(ev).map(|o| &o.data) {
        Some(Data::Event(e)) => (e.dispatching, e.name.clone()),
        _ => return Err(c.cx.type_error("parameter 1 is not of type 'Event'")),
    };
    if busy {
        return c.fail("InvalidStateError", "The event is already being dispatched");
    }
    let to = c.place()?;
    let is_mouse = super::core::class_id(c.cx, &c.w.clone(), "MouseEvent")?;
    if let (Place::Node(n), "click", true) = (to, &*name, c.cx.is_instance(ev, is_mouse)) {
        // The click of a script also follows links and checks boxes.
        *c.w.web.made.borrow_mut() = Some(c.cx.global_handle(ev));
        let held = c.w.web.made.borrow().clone();
        c.page().click(n, Mouse::default());
        *c.w.web.made.borrow_mut() = None;
        if let Some(Data::Event(e)) = held
            .and_then(|h| h.get().as_object())
            .and_then(|o| c.cx.host::<Obj>(o))
            .map(|o| &o.data)
        {
            return Ok(!e.prevented);
        }
    }
    let w = c.w.clone();
    dispatch(c.cx, &w, to, ev)
}

/// An event of the engine. `false` if it has been cancelled.
pub fn fire(w: &Rc<World>, cx: &mut Cx, target: Target, event: &Event) -> bool {
    let place = match target {
        Target::Window => Place::Window,
        Target::Document => Place::Node(w.state.borrow().doc.root()),
        Target::Node(n) => Place::Node(n),
    };
    let made = if event.name == "click" {
        w.web.made.borrow_mut().take()
    } else {
        None
    };
    if made.is_none() && !heard(w, place, event) {
        return true;
    }
    let ev = match made.and_then(|m| m.get().as_object()) {
        Some(o) => Ok(o),
        None => create(cx, w, event),
    };
    match ev.and_then(|o| dispatch(cx, w, place, o)) {
        Ok(go) => go,
        Err(e) => {
            report(cx, w, e);
            true
        }
    }
}

/// Whether it is worth creating the event: most have nobody waiting for them.
fn heard(w: &World, place: Place, event: &Event) -> bool {
    if w.web.is_heard(event.name) {
        return true;
    }
    let Place::Node(n) = place else {
        let s = w.state.borrow();
        return s
            .body()
            .is_some_and(|b| attribute(&s.doc, b, &format!("on{}", event.name)).is_some());
    };
    let s = w.state.borrow();
    let name = format!("on{}", event.name);
    let mut up = std::iter::once(n).chain(s.doc.ancestors(n).filter(|_| event.bubbles));
    up.any(|a| attribute(&s.doc, a, &name).is_some())
}

/// An event of the engine as an object.
pub fn create(cx: &mut Cx, w: &Rc<World>, event: &Event) -> JsResult<Object> {
    let mut f: Vec<(&'static str, Value)> = vec![];
    let num = |v: f32| Value::number(f64::from(v));
    let mods = |f: &mut Vec<(&'static str, Value)>, m: &Mods| {
        f.extend([
            ("ctrlKey", Value::bool(m.ctrl)),
            ("shiftKey", Value::bool(m.shift)),
            ("altKey", Value::bool(m.alt)),
            ("metaKey", Value::bool(m.logo)),
        ]);
    };
    let global: Value = cx.global().into();
    let mouse = |cx: &mut Cx, f: &mut Vec<(&'static str, Value)>, m: &Mouse| -> JsResult<()> {
        let related = m.related.js(cx, w)?;
        f.extend([
            ("view", global),
            ("detail", Value::number(f64::from(m.clicks))),
            ("clientX", num(m.x)),
            ("clientY", num(m.y)),
            ("screenX", num(m.x)),
            ("screenY", num(m.y)),
            ("button", Value::number(f64::from(m.button))),
            ("buttons", Value::number(f64::from(m.buttons))),
            ("relatedTarget", related),
            ("movementX", num(m.moved.0)),
            ("movementY", num(m.moved.1)),
        ]);
        Ok(())
    };
    let text = |cx: &mut Cx, t: &Option<String>| match t {
        Some(t) => cx.string(t).into(),
        None => NULL,
    };
    let class = match &event.detail {
        Detail::None => match event.name {
            "input" => "InputEvent",
            "pageshow" | "pagehide" => "PageTransitionEvent",
            _ => "Event",
        },
        Detail::Ui => "UIEvent",
        Detail::Mouse(m) => {
            mouse(cx, &mut f, m)?;
            mods(&mut f, &m.mods);
            "MouseEvent"
        }
        Detail::Pointer(m) => {
            mouse(cx, &mut f, m)?;
            mods(&mut f, &m.mods);
            let kind = cx.string("mouse").into();
            f.extend([
                ("pointerId", Value::number(1.0)),
                ("width", Value::number(1.0)),
                ("height", Value::number(1.0)),
                (
                    "pressure",
                    Value::number(if m.buttons != 0 { 0.5 } else { 0.0 }),
                ),
                ("tiltX", ZERO),
                ("tiltY", ZERO),
                ("twist", ZERO),
                ("tangentialPressure", ZERO),
                ("pointerType", kind),
                ("isPrimary", Value::TRUE),
            ]);
            "PointerEvent"
        }
        Detail::Wheel { mouse: m, dx, dy } => {
            mouse(cx, &mut f, m)?;
            mods(&mut f, &m.mods);
            f.extend([
                ("deltaX", num(*dx)),
                ("deltaY", num(*dy)),
                ("deltaZ", ZERO),
                ("deltaMode", ZERO),
            ]);
            "WheelEvent"
        }
        Detail::Key {
            key,
            code,
            repeat,
            mods: m,
        } => {
            mods(&mut f, m);
            let (k, c) = (cx.string(key).into(), cx.string(code).into());
            // In `keypress` both are the letter that is written.
            let letter = match key.as_str() {
                _ if event.name != "keypress" => 0,
                "Enter" => 13,
                k => k.chars().next().map_or(0, u32::from),
            };
            let number = if letter > 0 {
                letter
            } else {
                key_code(key, code)
            };
            f.extend([
                ("view", global),
                ("detail", ZERO),
                ("key", k),
                ("code", c),
                (
                    "location",
                    Value::number(match code.as_str() {
                        c if c.starts_with("Numpad") => 3.0,
                        c if c.ends_with("Left") && c != "ArrowLeft" => 1.0,
                        c if c.ends_with("Right") && c != "ArrowRight" => 2.0,
                        _ => 0.0,
                    }),
                ),
                ("repeat", Value::bool(*repeat)),
                ("isComposing", NO),
                ("keyCode", Value::number(f64::from(number))),
                ("charCode", Value::number(f64::from(letter))),
            ]);
            "KeyboardEvent"
        }
        Detail::Composition(data) => {
            let d = cx.string(data).into();
            f.push(("data", d));
            "CompositionEvent"
        }
        Detail::Input {
            data,
            kind,
            composing,
            clip,
            ranges,
        } => {
            let t = match clip {
                Some(c) => make(cx, w, "DataTransfer", Data::Clip(c.clone()))?.into(),
                None => NULL,
            };
            let mut all = vec![];
            for r in ranges {
                all.push(super::range::of_span(cx, w, *r)?);
            }
            let all = all.js(cx, w)?;
            let (d, k) = (text(cx, data), cx.string(kind).into());
            f.extend([
                ("data", d),
                ("inputType", k),
                ("isComposing", Value::bool(*composing)),
                ("dataTransfer", t),
                ("ranges", all),
            ]);
            "InputEvent"
        }
        Detail::Focus { related } => {
            let r = related.js(cx, w)?;
            f.extend([("view", global), ("detail", ZERO), ("relatedTarget", r)]);
            "FocusEvent"
        }
        Detail::FormData(d) => {
            f.push(("formData", d.0.get()));
            "FormDataEvent"
        }
        Detail::Submit { submitter } => {
            let v = submitter.js(cx, w)?;
            f.push(("submitter", v));
            "SubmitEvent"
        }
        Detail::Progress { loaded, total } => {
            f.extend([
                ("lengthComputable", Value::bool(*total > 0.0)),
                ("loaded", Value::number(*loaded)),
                ("total", Value::number(*total)),
            ]);
            "ProgressEvent"
        }
        Detail::PopState { .. } => {
            f.push(("state", w.web.history_state(cx)));
            "PopStateEvent"
        }
        Detail::HashChange { old, new } => {
            let (o, n) = (cx.string(old).into(), cx.string(new).into());
            f.extend([("oldURL", o), ("newURL", n)]);
            "HashChangeEvent"
        }
        Detail::Storage { key, old, new, url } => {
            let (k, o, n) = (text(cx, key), text(cx, old), text(cx, new));
            let u = cx.string(url).into();
            f.extend([
                ("key", k),
                ("oldValue", o),
                ("newValue", n),
                ("url", u),
                ("storageArea", NULL),
            ]);
            "StorageEvent"
        }
        Detail::Clipboard(clip) => {
            let o = make(cx, w, "DataTransfer", Data::Clip(clip.clone()))?;
            f.push(("clipboardData", o.into()));
            "ClipboardEvent"
        }
        Detail::Motion {
            name,
            seconds,
            pseudo,
        } => {
            let animation = event.name.starts_with("animation");
            let place = match pseudo {
                Some(lb_css::Pseudo::Before) => "::before",
                Some(lb_css::Pseudo::After) => "::after",
                _ => "",
            };
            let (n, p) = (cx.string(name).into(), cx.string(place).into());
            let key = if animation {
                "animationName"
            } else {
                "propertyName"
            };
            f.extend([
                (key, n),
                ("elapsedTime", num(*seconds)),
                ("pseudoElement", p),
            ]);
            if animation {
                "AnimationEvent"
            } else {
                "TransitionEvent"
            }
        }
        Detail::Error {
            message,
            file,
            line,
            column,
        } => {
            let (m, n) = (cx.string(message).into(), cx.string(file).into());
            f.extend([
                ("message", m),
                ("filename", n),
                ("lineno", Value::number(f64::from(*line))),
                ("colno", Value::number(f64::from(*column))),
                ("error", NULL),
            ]);
            "ErrorEvent"
        }
    };
    let e = EventData {
        name: event.name.into(),
        bubbles: event.bubbles,
        cancelable: event.cancelable,
        composed: !matches!(
            event.detail,
            Detail::None | Detail::Progress { .. } | Detail::Submit { .. }
        ) || event.name == "input",
        trusted: true,
        time: w.web.now(),
        ..EventData::default()
    };
    let o = make(cx, w, class, Data::Event(Box::new(e)))?;
    if let Some(d) = cx.host_mut::<Obj>(o) {
        d.fields = f;
    }
    Ok(o)
}

/// An event with a name and fields, for whatever has no detail of its own.
pub fn simple(
    cx: &mut Cx,
    w: &Rc<World>,
    class: &str,
    name: &str,
    fields: Vec<(&'static str, Value)>,
    cancelable: bool,
) -> JsResult<Object> {
    let e = EventData {
        name: name.into(),
        cancelable,
        trusted: true,
        time: w.web.now(),
        ..EventData::default()
    };
    let o = make(cx, w, class, Data::Event(Box::new(e)))?;
    if let Some(d) = cx.host_mut::<Obj>(o) {
        d.fields = fields;
    }
    Ok(o)
}

/// Creates one and sends it to an object that is not of the document.
pub fn tell(
    cx: &mut Cx,
    w: &Rc<World>,
    to: Object,
    class: &str,
    name: &str,
    fields: Vec<(&'static str, Value)>,
) {
    let r = simple(cx, w, class, name, fields, false)
        .and_then(|e| dispatch(cx, w, Place::Object(to), e));
    if let Err(e) = r {
        report(cx, w, e);
    }
}

fn key_code(key: &str, code: &str) -> u32 {
    let mut c = key.chars();
    if let (Some(k), None) = (c.next(), c.next()) {
        return match k {
            'a'..='z' => k.to_ascii_uppercase() as u32,
            'A'..='Z' | '0'..='9' | ' ' => k as u32,
            _ => match code {
                c if c.starts_with("Digit") => c.bytes().last().map_or(0, u32::from),
                "Semicolon" => 186,
                "Equal" => 187,
                "Comma" => 188,
                "Minus" => 189,
                "Period" => 190,
                "Slash" => 191,
                "Backquote" => 192,
                "BracketLeft" => 219,
                "Backslash" => 220,
                "BracketRight" => 221,
                "Quote" => 222,
                _ => 0,
            },
        };
    }
    match key {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "Pause" => 19,
        "CapsLock" => 20,
        "Escape" => 27,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Insert" => 45,
        "Delete" => 46,
        "Meta" => 91,
        _ => match key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
            Some(n) if (1..=24).contains(&n) => 111 + n,
            _ => 0,
        },
    }
}

/// From the target up to the window, each with the target as seen from there: what is inside a shadow tree is not told.
fn path_of(w: &World, to: Place, e: &EventData) -> Vec<(Place, Place)> {
    let Place::Node(n) = to else {
        return vec![(to, to)];
    };
    let s = w.state.borrow();
    let mut out = vec![];
    let own = s.doc.tree_root(n);
    let (mut at, mut target) = (Some(n), n);
    while let Some(x) = at {
        out.push((Place::Node(x), Place::Node(target)));
        at = match s.doc.parent(x) {
            // What is shown in a slot goes up through it, and what is inside the shadow tree sees it as it is.
            Some(p) => Some(lb_css::assigned_slot(&s.doc, x).unwrap_or(p)),
            None => match super::change::shadow_host(&s.doc, x) {
                Some(h) if e.composed || x != own => {
                    if s.doc.tree_root(target) == x {
                        target = h;
                    }
                    Some(h)
                }
                _ => None,
            },
        };
    }
    if matches!(out.last(), Some((Place::Node(l), _)) if *l == s.doc.root()) && &*e.name != "load" {
        out.push((Place::Window, Place::Node(target)));
    }
    out
}

fn edit(cx: &mut Cx, ev: Object, f: impl FnOnce(&mut EventData)) {
    if let Some(Data::Event(e)) = cx.host_mut::<Obj>(ev).map(|o| &mut o.data) {
        f(e);
    }
}

pub fn dispatch(cx: &mut Cx, w: &Rc<World>, to: Place, ev: Object) -> JsResult<bool> {
    let path = match cx.host::<Obj>(ev).map(|o| &o.data) {
        Some(Data::Event(e)) => path_of(w, to, e),
        _ => return Ok(true),
    };
    cx.root(ev);
    let mut bubbles = false;
    edit(cx, ev, |e| {
        e.dispatching = true;
        e.stopped = false;
        e.stopped_now = false;
        e.path.clone_from(&path);
        bubbles = e.bubbles;
    });
    // Down, and then up: the target hears both times in its place.
    let last = path.len();
    let down = (0..last).rev().map(|i| (i, true));
    let up = (0..if bubbles { last } else { 0 }).map(|i| (i, false));
    let own = (!bubbles).then_some((0, false));
    for (i, capture) in down.chain(up).chain(own) {
        let (place, target) = path[i];
        let at_target = place == target;
        if !bubbles && !capture && !at_target {
            continue;
        }
        let mut stop = false;
        edit(cx, ev, |e| {
            stop = e.stopped;
            e.phase = if at_target {
                2
            } else if capture {
                1
            } else {
                3
            };
            e.target = Some(target);
            e.current = Some(place);
        });
        if stop {
            break;
        }
        call_listeners(cx, w, place, ev, capture)?;
    }
    let mut go = true;
    edit(cx, ev, |e| {
        e.dispatching = false;
        e.phase = 0;
        e.current = None;
        e.path = vec![];
        go = !e.prevented;
    });
    Ok(go)
}

fn call_listeners(
    cx: &mut Cx,
    w: &Rc<World>,
    place: Place,
    ev: Object,
    capture: bool,
) -> JsResult<()> {
    let name = match cx.host::<Obj>(ev).map(|o| &o.data) {
        Some(Data::Event(e)) => e.name.clone(),
        _ => return Ok(()),
    };
    let on = match place {
        Place::Window => {
            let body = w.state.borrow().body();
            if !capture && let Some(b) = body.filter(|_| of_window(&name)) {
                from_attribute(cx, w, b, &name)?;
            }
            cx.global()
        }
        Place::Node(n) => {
            if !capture {
                from_attribute(cx, w, n, &name)?;
            }
            // Without an object, nobody has been able to listen to it.
            match w.web.wrapper(n) {
                Some(o) => o,
                None => return Ok(()),
            }
        }
        Place::Object(o) => o,
    };
    let all: Vec<Listener> = match cx.host::<Obj>(on) {
        Some(o) => o
            .listeners
            .iter()
            .filter(|l| *l.name == *name && l.capture == capture)
            .cloned()
            .collect(),
        None => return Ok(()),
    };
    for l in all {
        if l.gone.get() {
            continue;
        }
        if l.call.is_null() && l.source.is_none() {
            // The signal of a listener: it has been cancelled.
            l.gone.set(true);
            continue;
        }
        if l.once {
            l.gone.set(true);
            if let Some(o) = cx.host_mut::<Obj>(on) {
                o.listeners.retain(|x| !Rc::ptr_eq(&x.gone, &l.gone));
            }
        }
        edit(cx, ev, |e| e.passive = l.passive);
        let r = if l.handler && &*name == "error" && place == Place::Window {
            // It has its own arguments, from before there were events.
            let f = |n: &str| {
                cx.host::<Obj>(ev)
                    .and_then(|o| o.field(n))
                    .unwrap_or_default()
            };
            let args = [
                f("message"),
                f("filename"),
                f("lineno"),
                f("colno"),
                f("error"),
            ];
            call(cx, w, l.call, on.into(), &args)
        } else if cx.is_callable(l.call) {
            call(cx, w, l.call, on.into(), &[ev.into()])
        } else if let Some(o) = l.call.as_object() {
            match cx.get_str(o, "handleEvent") {
                Ok(f) => call(cx, w, f, o.into(), &[ev.into()]),
                Err(e) => {
                    report(cx, w, e);
                    None
                }
            }
        } else {
            None
        };
        let mut stop = false;
        edit(cx, ev, |e| {
            e.passive = false;
            stop = e.stopped_now;
        });
        if let Some(r) = r.filter(|_| l.handler) {
            let cancels = if &*name == "error" && place == Place::Window {
                r == Value::TRUE
            } else {
                r == Value::FALSE
            };
            if cancels {
                edit(cx, ev, |e| e.prevented |= e.cancelable);
            }
        }
        if stop {
            break;
        }
    }
    Ok(())
}

// --- Running what the page gives.

/// Calls a function of the page: what it throws is told to the page, and afterwards its promises move on.
pub fn call(cx: &mut Cx, w: &Rc<World>, f: Value, this: Value, args: &[Value]) -> Option<Value> {
    if w.web.spent.get() {
        return None;
    }
    let depth = w.web.depth.get();
    if depth > MAX_DEPTH {
        w.state
            .borrow()
            .console(3, "Demasiados avisos de eventos unos dentro de otros.");
        return None;
    }
    w.web.depth.set(depth + 1);
    let r = cx.call(f, this, args);
    w.web.depth.set(depth);
    let r = match r {
        Ok(v) => Some(v),
        Err(e) => {
            report(cx, w, e);
            None
        }
    };
    settle(cx, w);
    r
}

/// The promises move on once no script is running.
pub fn settle(cx: &mut Cx, w: &Rc<World>) {
    if w.web.depth.get() == 0 {
        // Inside a job nobody has to start another turn of them.
        w.web.depth.set(1);
        let r = cx.run_jobs();
        w.web.depth.set(0);
        if let Err(f) = r {
            report(cx, w, Error::Fatal(f));
        }
    }
}

/// An error that nobody has caught: to `window.onerror` and to the console.
pub fn report(cx: &mut Cx, w: &Rc<World>, e: Error) {
    let v = match e {
        Error::Throw(v) => v,
        Error::Fatal(f) => {
            let place: String = cx
                .stopped_at()
                .iter()
                .map(|f| {
                    format!(
                        "\n    at {} ({}:{}:{})",
                        f.function, f.file, f.line, f.column
                    )
                })
                .collect();
            let text = match f {
                Fatal::Interrupted => {
                    &format!("Se detuvo un programa de la página: tardaba demasiado.{place}")
                }
                Fatal::OutOfMemory => {
                    w.web.spent.set(true);
                    "La página usó más memoria de la que se le permite y se detuvieron sus programas."
                }
            };
            w.state.borrow().console(3, text);
            return;
        }
    };
    let info = super::core::exception_info(cx, v);
    let (file, line, column) = info
        .stack
        .first()
        .map(|f| (f.file.clone(), f.line, f.column))
        .unwrap_or_default();
    if !w.web.reporting.replace(true) {
        if w.web.is_heard("error") {
            let what = if info.name.is_empty() {
                info.message.clone()
            } else {
                format!("{}: {}", info.name, info.message)
            };
            let text = cx.string(&format!("Uncaught {what}")).into();
            let name = cx.string(&file).into();
            let fields = vec![
                ("message", text),
                ("filename", name),
                ("lineno", Value::number(f64::from(line))),
                ("colno", Value::number(f64::from(column))),
                ("error", v),
            ];
            let go = simple(cx, w, "ErrorEvent", "error", fields, true)
                .and_then(|o| dispatch(cx, w, Place::Window, o));
            if go == Ok(false) {
                w.web.reporting.set(false);
                return;
            }
        }
        w.web.reporting.set(false);
    }
    let place = if file.is_empty() {
        String::new()
    } else {
        format!(" ({file}:{line}:{column})")
    };
    w.state.borrow().console(3, &format!("{info}{place}"));
    let first = info.to_string();
    let first = first.lines().next().unwrap_or_default();
    super::worker::uncaught(w, &format!("Uncaught {first}"));
}

/// `AbortSignal` and others that keep a node or an error as their reason.
pub fn abort_error(cx: &mut Cx, w: &Rc<World>) -> Value {
    match dom_error(cx, w, "AbortError", "The operation was aborted.") {
        Error::Throw(v) => v,
        Error::Fatal(_) => UNDEFINED,
    }
}
