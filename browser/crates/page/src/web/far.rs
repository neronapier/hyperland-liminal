//! Windows in another process: the one that opened this, and those that this one has opened. All that is said to them goes
//! through the main process, that knows who is who.
use super::{
    core::{Call, Data, Obj, Table, class, members},
    event, packed, window,
};
use crate::{
    protocol::{Answer, FRAMES, PARENT, Question, TOP, ToShell},
    state::next_number,
    wire::Blob,
    world::Run,
};
use lb_js::{Global, JsResult, Object, Value};
use lb_net::Url;
use std::cell::{Cell, RefCell};

/// The number of whoever opened this one.
pub const OPENER: u64 = 0;

#[derive(Default)]
pub struct Windows {
    /// Whether this one was opened by another.
    pub opened: Cell<bool>,
    /// Their number, the name they were given and their object. Those that are gone are not here.
    all: RefCell<Vec<(u64, String, Global)>>,
}

impl Windows {
    pub fn forget(&self) {
        self.all.borrow_mut().clear();
    }
    pub fn drop(&self, n: u64) {
        self.all.borrow_mut().retain(|f| f.0 != n);
    }
    fn is_there(&self, n: u64) -> bool {
        self.all.borrow().iter().any(|f| f.0 == n)
    }
}

/// The number of the window that `v` is, if it is one of another process.
pub fn number(c: &Call, v: Value) -> Option<u64> {
    match c.cx.host::<Obj>(v)?.data {
        Data::Far(n) => Some(n),
        _ => None,
    }
}

fn me(c: &Call) -> Option<u64> {
    number(c, c.me.into()).filter(|n| c.w.web.windows.is_there(*n))
}

fn add(c: &mut Call, n: u64, name: String) -> JsResult<Object> {
    let o = c.make("WindowProxy", Data::Far(n))?;
    let held = c.cx.global_handle(o);
    c.w.web.windows.all.borrow_mut().push((n, name, held));
    Ok(o)
}

/// The window of a frame of another process, or that of the page around this one.
pub fn frame(c: &mut Call, n: u64) -> JsResult {
    let known = |f: &&(u64, String, Global)| f.0 == n;
    let v =
        c.w.web
            .windows
            .all
            .borrow()
            .iter()
            .find(known)
            .map(|f| f.2.get());
    match v {
        Some(v) => Ok(v),
        None => add(c, n, String::new()).map(Value::from),
    }
}

/// `parent` or `top` of this window, if it is of another process.
pub fn around(c: &mut Call, top: bool) -> JsResult<Option<Value>> {
    let w = if top { c.w.outermost() } else { c.w.clone() };
    let depth = w.within.borrow().as_ref().map(|w| w.depth);
    match depth {
        // With only one around, it is the same window.
        Some(d) if top && d > 1 => frame(c, TOP).map(Some),
        Some(_) => frame(c, PARENT).map(Some),
        None => Ok(None),
    }
}

/// Many put `null` so as not to be known by those they open.
pub fn set_opener(c: &mut Call, v: Value) -> JsResult<()> {
    c.w.web.windows.opened.set(false);
    c.set_field("opener", v)
}

pub fn opener(c: &mut Call) -> JsResult {
    let own = c.field("opener")?;
    if !own.is_undefined() {
        return Ok(own);
    }
    let w = &c.w.web.windows;
    if !w.opened.get() {
        return Ok(Value::NULL);
    }
    let known = w
        .all
        .borrow()
        .iter()
        .find(|f| f.0 == OPENER)
        .map(|f| f.2.get());
    match known {
        Some(v) => Ok(v),
        None => add(c, OPENER, String::new()).map(Value::from),
    }
}

/// `window.open`.
pub fn open(c: &mut Call) -> JsResult {
    let text = c.opt_str(0)?.unwrap_or_default();
    let name = c.opt_str(1)?.unwrap_or_default();
    let features = c.opt_str(2)?.unwrap_or_default().to_ascii_lowercase();
    let text = if text.is_empty() {
        "about:blank"
    } else {
        &text
    };
    let Some(url) = c.s().resolve(text) else {
        return c.fail(
            "SyntaxError",
            &format!("Unable to open a window with invalid URL '{text}'."),
        );
    };
    match name.to_ascii_lowercase().as_str() {
        "_self" | "_top" | "_parent" => {
            c.go_to(text, false)?;
            return Ok(c.cx.global().into());
        }
        _ => {}
    }
    let blank = name.is_empty() || name.eq_ignore_ascii_case("_blank");
    let same = |f: &&(u64, String, Global)| !blank && f.0 != OPENER && f.1 == name;
    let known = (c.w.web.windows.all.borrow().iter().find(same)).map(|f| (f.0, f.2.get()));
    if let Some((peer, v)) = known {
        if text != "about:blank" {
            steer(c, peer, Some(url));
        }
        raise(c, peer);
        return Ok(v);
    }
    if !c.w.user_active() {
        c.s()
            .console(2, "La página no puede abrir una ventana sin que la toquen.");
        return Ok(Value::NULL);
    }
    let alone = features
        .split([',', ' '])
        .filter_map(|f| {
            let (k, v) = f.split_once('=').unwrap_or((f, "yes"));
            matches!(v, "yes" | "true" | "1").then_some(k)
        })
        .any(|k| matches!(k, "noopener" | "noreferrer"));
    if alone {
        c.page().navigate(url, true, false);
        return Ok(Value::NULL);
    }
    let (number, document) = (next_number(), c.s().id);
    let q = Question::OpenWindow {
        document,
        number,
        url,
    };
    if window::ask(c, q) != (Answer::Yes { yes: true }) {
        return Ok(Value::NULL);
    }
    add(c, number, if blank { String::new() } else { name }).map(Value::from)
}

fn steer(c: &Call, peer: u64, url: Option<Url>) {
    let s = c.s();
    s.host.send(ToShell::Steer {
        document: s.id,
        peer,
        url,
    });
}
fn raise(c: &Call, peer: u64) {
    let s = c.s();
    s.host.send(ToShell::Raise {
        document: s.id,
        peer,
    });
}

/// `None`: its own.
pub fn close(c: &Call, peer: Option<u64>) {
    let s = c.s();
    s.host.send(ToShell::Shut {
        document: s.id,
        peer,
    });
}

/// Whether it was for one of these. The page of the other one only gets it if it is of `targetOrigin`.
pub fn post(c: &mut Call) -> JsResult<bool> {
    let me_too = c.me.into();
    if number(c, me_too).is_none() {
        return Ok(false);
    }
    let data = packed::pack(c.cx, &c.w.clone(), c.arg(0))?;
    let Some(target) = window::target(c)? else {
        return c.fail("SyntaxError", "The target origin is not valid.");
    };
    let Some(data) = data.to_bytes() else {
        return c.fail(
            "DataCloneError",
            "The message is too big for another window.",
        );
    };
    if let Some(peer) = me(c) {
        let s = c.s();
        s.host.send(ToShell::Post {
            document: s.id,
            peer,
            target,
            data: Blob(data.into()),
        });
    }
    Ok(true)
}

pub fn is_closed(c: &Call) -> Option<bool> {
    number(c, c.me.into()).map(|n| !c.w.web.windows.is_there(n))
}

pub fn act(c: &mut Call, close_it: bool) {
    match me(c) {
        Some(n) if close_it => close(c, Some(n)),
        Some(n) => raise(c, n),
        None => {}
    }
}

/// `location` of one of these: always the same, as it is what is assigned to.
pub fn place(c: &mut Call) -> JsResult {
    let mine = c.me.into();
    let Some(n) = number(c, mine) else {
        return Ok(Value::UNDEFINED);
    };
    let old = c.field("location")?;
    if !old.is_undefined() {
        return Ok(old);
    }
    let o = c.make("FarLocation", Data::Far(n))?;
    c.set_field("location", o)?;
    Ok(o.into())
}

pub fn go(c: &mut Call) -> JsResult<()> {
    let t = c.str(0)?;
    let Some(u) = c.s().resolve(&t) else {
        return c.fail("SyntaxError", &format!("'{t}' is not a valid URL."));
    };
    if let Some(n) = me(c) {
        steer(c, n, Some(u));
    }
    Ok(())
}

/// Where it is, if it is of the same origin.
fn read(c: &mut Call) -> JsResult<Url> {
    let answer = match me(c) {
        Some(peer) => {
            let document = c.s().id;
            window::ask(c, Question::Where { document, peer })
        }
        // What there is where a window was.
        None => Answer::Text {
            text: Some("about:blank".into()),
        },
    };
    match answer {
        Answer::Text { text: Some(t) } => t.parse().map_err(|_| c.cx.type_error("Invalid URL")),
        _ => c.fail(
            "SecurityError",
            "Permission denied to access a window of another origin.",
        ),
    }
}

pub fn classes(t: &mut Table) {
    class!(t, "FarLocation", "", |c| {
        rw "href" { read(c)?.to_string() } { go(c)?; }
        get "origin" { read(c)?.origin().to_string() }
        get "protocol" { format!("{}:", read(c)?.scheme()) }
        get "host" { read(c)?.host_and_port() }
        get "hostname" { read(c)?.hostname() }
        get "pathname" { read(c)?.path() }
        get "search" { let u = read(c)?; super::net::with_mark('?', u.query()) }
        get "hash" { let u = read(c)?; super::net::with_mark('#', u.fragment()) }
        fun "assign" 1 { go(c)?; }
        fun "replace" 1 { go(c)?; }
        fun "reload" 0 { if let Some(n) = me(c) { steer(c, n, None); } }
        fun "toString" 0 { read(c)?.to_string() }
    });
}

impl Run<'_> {
    /// Something that a window of another process has said to this document.
    pub fn posted(&mut self, peer: u64, origin: &str, data: &[u8]) {
        let Some(cx) = &mut self.cx else { return };
        let w = self.w.clone();
        let Some(p) = packed::Packed::from_bytes(data) else {
            return;
        };
        let from = w
            .web
            .windows
            .all
            .borrow()
            .iter()
            .find(|f| f.0 == peer)
            .map(|f| f.2.get());
        let sent = (|| {
            let from = match from {
                Some(v) => v,
                // Nobody had asked for it until now.
                None if peer == OPENER && w.web.windows.opened.get() => {
                    let g = cx.global();
                    cx.get_str(g, "opener")?
                }
                None if peer >= FRAMES => {
                    let o = super::core::make(cx, &w, "WindowProxy", Data::Far(peer))?;
                    let held = cx.global_handle(o);
                    let mut all = w.web.windows.all.borrow_mut();
                    all.push((peer, String::new(), held));
                    o.into()
                }
                None => return Ok(None),
            };
            let from = cx.global_handle(from);
            let v = packed::unpack(cx, &w, &p)?;
            let mut f = window::message(cx, &w, v, from.get())?;
            let origin = cx.string(origin).into();
            (f.iter_mut().filter(|x| x.0 == "origin")).for_each(|x| x.1 = origin);
            JsResult::Ok(Some(f))
        })();
        let g = cx.global();
        match sent {
            Ok(Some(f)) => event::tell(cx, &w, g, "MessageEvent", "message", f),
            Ok(None) => {}
            Err(e) => event::report(cx, &w, e),
        }
        event::settle(cx, &w);
    }

    pub fn window_gone(&mut self, peer: u64) {
        if peer == OPENER {
            self.w.web.windows.opened.set(false);
        }
        self.w.web.windows.all.borrow_mut().retain(|f| f.0 != peer);
    }
}
