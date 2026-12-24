//! `window` and what hangs from it: where the page is, the history, storage, timers, messages…
use super::{
    TIME_LIMIT, change,
    core::{
        Call, Data, Js, Obj, Table, class, dom_error, exception, make, members, node_of, option,
    },
    event::{self, abort_error},
    far,
    node::{handlers, wrap},
};
use crate::{
    protocol::{Answer, Question, ToShell},
    state::attribute,
    world::World,
};
use lb_css::MediaList;
use lb_js::{Cx, Error, Exotic, JsResult, Object, PropDesc, PropKey, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
    time::Duration,
};

/// What each origin may keep, in bytes.
const QUOTA: usize = 5 << 20;
const MAX_CLONE_DEPTH: usize = 400;

/// What a page keeps, by its key.
pub type Items = BTreeMap<String, String>;
thread_local! {
    /// `sessionStorage` lasts as long as the tab, that is, as long as this process.
    static SESSION: RefCell<HashMap<String, Items>> = RefCell::default();
}

pub fn language() -> &'static str {
    let v = std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_default();
    if v.starts_with("es") { "es" } else { "en" }
}

/// A promise that is already refused.
pub fn refused(c: &mut Call, name: &str, message: &str) -> JsResult<Object> {
    let e = exception(c.cx, &c.w, name, message)?;
    let p = c.cx.new_promise();
    c.cx.reject_promise(p, e.into());
    Ok(p)
}

/// `img.decode()`: when the image is there.
pub fn decoded(c: &mut Call) -> JsResult<Object> {
    let n = c.node()?;
    let p = c.cx.new_promise();
    let slot = {
        let mut s = c.s();
        s.sync_image(n);
        s.shown.of_node.get(&n).map(|(k, _)| {
            (
                k.clone(),
                s.shown.images.get(k).is_some_and(|i| i.ready().is_some()),
            )
        })
    };
    match slot {
        Some((_, true)) => c.cx.resolve_promise(p, Value::UNDEFINED),
        Some((key, false))
            if c.w
                .state
                .borrow()
                .shown
                .images
                .get(&key)
                .is_some_and(crate::state::Slot::is_loading) =>
        {
            let h = c.cx.global_handle(p);
            c.w.web.images.borrow_mut().push((key, h));
        }
        _ => {
            let e = exception(
                c.cx,
                &c.w,
                "EncodingError",
                "The source image cannot be decoded.",
            )?;
            c.cx.reject_promise(p, e.into());
        }
    }
    Ok(p)
}

pub fn copy_selection(c: &mut Call) -> bool {
    let w = c.w.clone();
    let Some(all) = super::event::copying(&w, c.cx, "copy") else {
        return false;
    };
    let (text, html) = (all.text, all.html);
    w.state
        .borrow()
        .host
        .send(ToShell::Clipboard { text, html });
    true
}

impl Call<'_> {
    pub fn go_to(&mut self, text: &str, replace: bool) -> JsResult<()> {
        let url = self.s().resolve(text);
        let Some(url) = url else {
            return self.fail("SyntaxError", &format!("'{text}' is not a valid URL."));
        };
        // Before the page has finished, nobody would want to come back to it.
        let early =
            self.w.loader.borrow().phase != crate::load::Phase::Complete && !self.w.user_active();
        self.page().navigate(url, false, replace || early);
        Ok(())
    }

    fn change_place(&mut self, f: fn(&mut lb_net::Url, &str)) -> JsResult<()> {
        let v = self.str(0)?;
        let mut u = self.s().url.clone();
        f(&mut u, &v);
        if u != self.s().url || v.starts_with('#') {
            self.page().navigate(u, false, false);
        }
        Ok(())
    }

    fn entry(&mut self, replace: bool) -> JsResult<()> {
        let state = clone(self.cx, &self.w.clone(), self.arg(0))?;
        let text = self.cx.stringify_json(state).ok().flatten();
        let url = match self.null_str(2)? {
            Some(t) => {
                let u = self.s().resolve(&t);
                match u.filter(|u| {
                    let now = &self.w.state.borrow().url;
                    u.origin() == now.origin() || u.scheme() == "file" && u.path() == now.path()
                }) {
                    Some(u) => u,
                    None => {
                        return self.fail(
                            "SecurityError",
                            &format!("A history state object with URL '{t}' cannot be created."),
                        );
                    }
                }
            }
            None => self.s().url.clone(),
        };
        let kept = self.cx.global_handle(state);
        *self.w.web.history.borrow_mut() = Some(kept);
        if !replace {
            self.w.web.entries.set(self.w.web.entries.get() + 1);
        }
        let mut s = self.s();
        s.url = url.clone();
        s.host.send(ToShell::Entry {
            url,
            state: text,
            replace,
        });
        Ok(())
    }

    fn timer(&mut self, repeat: bool) -> JsResult<usize> {
        let f = self.arg(0);
        let f = if self.cx.is_callable(f) {
            f
        } else {
            // Text as code, from before functions were passed.
            let t = self.str(0)?;
            let ok = self.w.state.borrow().policies.allows_eval();
            if !ok {
                return Ok(0);
            }
            self.cx
                .eval_script(&format!("(function(){{{t}\n}})"), "setTimeout", 1)?
        };
        let ms = self.num(1)?;
        let ms = if ms.is_finite() {
            ms.clamp(0.0, 2_147_483_647.0)
        } else {
            0.0
        };
        let args = self.a.rest(2).to_vec();
        let args = self.cx.new_array(args);
        // Those that are inside each other slow down, as the standard asks, and the machine rests.
        let nested = self.w.web.timer_depth.get() + 1;
        let ms = if nested > 5 || repeat {
            ms.max(4.0)
        } else {
            ms
        };
        let t = super::Timer {
            call: self.cx.global_handle(f),
            args: self.cx.global_handle(args),
            every: repeat.then(|| Duration::from_micros((ms * 1000.0) as u64)),
            depth: nested,
        };
        Ok(self
            .w
            .web
            .add_timer(Duration::from_micros((ms * 1000.0) as u64), t))
    }

    fn storage(&mut self) -> JsResult<bool> {
        let v = self.field("local")?;
        Ok(self.cx.truthy(v))
    }
}

/// Reads or changes what is stored. `localStorage` is asked for the first time that it is needed.
fn with_items<R>(w: &World, local: bool, f: impl FnOnce(&mut Items) -> R) -> R {
    if local {
        let mut l = w.web.local.borrow_mut();
        let items = l.get_or_insert_with(|| {
            let s = w.state.borrow();
            match s.host.ask(Question::Storage { document: s.id }) {
                Answer::Items { items } => items.into_iter().collect(),
                _ => Items::new(),
            }
        });
        return f(items);
    }
    let origin = w.state.borrow().origin_text();
    SESSION.with(|s| f(s.borrow_mut().entry(origin).or_default()))
}

fn store(cx: &mut Cx, w: &Rc<World>, local: bool, key: &str, value: Option<&str>) -> JsResult<()> {
    let fits = with_items(w, local, |m| match value {
        Some(v) => {
            let old = m.get(key).map_or(0, |o| o.len() + key.len());
            let used: usize = m.iter().map(|(k, v)| k.len() + v.len()).sum();
            let fits = used - old + key.len() + v.len() <= QUOTA;
            if fits {
                m.insert(key.into(), v.into());
            }
            fits
        }
        None => {
            m.remove(key);
            true
        }
    });
    if !fits {
        return Err(dom_error(
            cx,
            w,
            "QuotaExceededError",
            "The quota has been exceeded.",
        ));
    }
    if local {
        let s = w.state.borrow();
        s.host.send(ToShell::Store {
            document: s.id,
            key: Some(key.into()),
            value: value.map(str::to_string),
        });
    }
    Ok(())
}

/// `localStorage.name` as another way of writing `getItem('name')`.
struct Stored;
fn stored_name(cx: &mut Cx, o: Object, k: PropKey) -> Option<(Rc<World>, bool, String)> {
    if matches!(k, PropKey::Sym(_)) || cx.has_ordinary(o, k, true) {
        return None;
    }
    let v = cx.key_value(k);
    let name = cx.to_rust_string(v).ok()?;
    let d = cx.host::<Obj>(o)?;
    Some((d.w.clone(), d.field("local") == Some(Value::TRUE), name))
}
impl Exotic for Stored {
    fn get_own(&self, cx: &mut Cx, o: Object, k: PropKey) -> JsResult<Option<PropDesc>> {
        let Some((w, local, name)) = stored_name(cx, o, k) else {
            return Ok(None);
        };
        let v = with_items(&w, local, |m| m.get(&name).cloned());
        Ok(v.map(|v| PropDesc::data(cx.string(&v).into(), true, true, true)))
    }
    fn set(
        &self,
        cx: &mut Cx,
        o: Object,
        k: PropKey,
        v: Value,
        _: Value,
    ) -> JsResult<Option<bool>> {
        let Some((w, local, name)) = stored_name(cx, o, k) else {
            return Ok(None);
        };
        let v = cx.to_rust_string(v)?;
        store(cx, &w, local, &name, Some(&v))?;
        Ok(Some(true))
    }
    fn delete(&self, cx: &mut Cx, o: Object, k: PropKey) -> JsResult<Option<bool>> {
        let Some((w, local, name)) = stored_name(cx, o, k) else {
            return Ok(None);
        };
        store(cx, &w, local, &name, None)?;
        Ok(Some(true))
    }
    fn own_keys(&self, cx: &mut Cx, o: Object) -> JsResult<Vec<PropKey>> {
        let Some(d) = cx.host::<Obj>(o) else {
            return Ok(vec![]);
        };
        let (w, local) = (d.w.clone(), d.field("local") == Some(Value::TRUE));
        let names: Vec<String> = with_items(&w, local, |m| m.keys().cloned().collect());
        Ok(names.iter().map(|n| cx.key(n)).collect())
    }
}

/// `window.someId`: only what nobody else has defined.
struct NamedElements;
impl Exotic for NamedElements {
    fn get_own(&self, cx: &mut Cx, _: Object, k: PropKey) -> JsResult<Option<PropDesc>> {
        let PropKey::Str(t) = k else { return Ok(None) };
        let Some(w) = super::core::world(cx) else {
            return Ok(None);
        };
        let name = cx.text(t).to_string();
        let found = {
            let s = w.state.borrow();
            s.doc.by_id(&name).or_else(|| w.web.named(&s.doc, &name))
        };
        match found {
            Some(n) => Ok(Some(PropDesc::data(
                wrap(cx, &w, n)?.into(),
                true,
                false,
                true,
            ))),
            None => Ok(None),
        }
    }
}

/// A copy that shares nothing: `structuredClone` and messages.
pub fn clone(cx: &mut Cx, w: &Rc<World>, v: Value) -> JsResult {
    copy(cx, w, v, &mut HashMap::new(), 0)
}

fn copy(
    cx: &mut Cx,
    w: &Rc<World>,
    v: Value,
    seen: &mut HashMap<Value, Value>,
    depth: usize,
) -> JsResult {
    let Some(o) = v.as_object() else {
        if v.as_symbol().is_some() {
            return Err(dom_error(
                cx,
                w,
                "DataCloneError",
                "A symbol could not be cloned.",
            ));
        }
        return Ok(v);
    };
    if let Some(c) = seen.get(&v) {
        return Ok(*c);
    }
    if depth > MAX_CLONE_DEPTH {
        return Err(dom_error(
            cx,
            w,
            "DataCloneError",
            "The object is nested too deep to be cloned.",
        ));
    }
    cx.poll()?;
    let build = |cx: &mut Cx, name: &str, args: &[Value]| -> JsResult {
        let g = cx.global();
        let f = cx.get_str(g, name)?;
        cx.construct(f, args)
    };
    let kind = cx.class_name(o);
    Ok(match kind {
        "Function" | "Promise" | "WeakMap" | "WeakSet" | "Symbol" => {
            return Err(dom_error(
                cx,
                w,
                "DataCloneError",
                &format!("A {kind} could not be cloned."),
            ));
        }
        "Array" => {
            let items = cx.list_from(v)?;
            let new = cx.new_array(vec![]);
            seen.insert(v, new.into());
            for (i, x) in items.into_iter().enumerate() {
                let x = copy(cx, w, x, seen, depth + 1)?;
                cx.set(new, PropKey::Index(i as u32), x)?;
            }
            new.into()
        }
        "Map" | "Set" => {
            let new = build(cx, kind, &[])?;
            seen.insert(v, new);
            let add = cx.get_str(
                new.as_object().unwrap_or(o),
                if kind == "Map" { "set" } else { "add" },
            )?;
            for (k, x) in cx.collection_entries(o) {
                let (k, x) = (
                    copy(cx, w, k, seen, depth + 1)?,
                    copy(cx, w, x, seen, depth + 1)?,
                );
                cx.call(add, new, &[k, x])?;
            }
            new
        }
        "Date" | "Number" | "String" | "Boolean" => {
            let inner = cx.inner_value(o).unwrap_or_default();
            build(cx, kind, &[inner])?
        }
        "RegExp" => {
            let (s, f) = (cx.get_str(o, "source")?, cx.get_str(o, "flags")?);
            build(cx, kind, &[s, f])?
        }
        "ArrayBuffer" => {
            let b = cx.bytes(o).unwrap_or_default().to_vec();
            cx.new_array_buffer(b).into()
        }
        "Error" => {
            let (m, n) = (cx.get_str(o, "message")?, cx.get_str(o, "name")?);
            let new = build(cx, "Error", &[m])?;
            if let Some(e) = new.as_object() {
                cx.set_str(e, "name", n)?;
            }
            new
        }
        k if k.ends_with("Array") => {
            let b = cx.bytes(o).unwrap_or_default().to_vec();
            let b = cx.new_array_buffer(b);
            build(cx, k, &[b.into()])?
        }
        "Object" => {
            let new = cx.new_object();
            seen.insert(v, new.into());
            for k in cx.own_keys(o)? {
                if matches!(k, PropKey::Sym(_))
                    || cx.get_own_property(o, k)?.and_then(|d| d.enumerable) != Some(true)
                {
                    continue;
                }
                let x = cx.get(o, k)?;
                let x = copy(cx, w, x, seen, depth + 1)?;
                cx.set(new, k, x)?;
            }
            new.into()
        }
        // Files and pieces of bytes do not change: the same one will do.
        "Blob" | "File" | "MessagePort" | "DOMRect" => v,
        _ => {
            return Err(dom_error(
                cx,
                w,
                "DataCloneError",
                &format!("A {kind} could not be cloned."),
            ));
        }
    })
}

/// The window of another document, seen from this one. Always the same object, as many compare it.
fn peer(cx: &mut Cx, w: &Rc<World>, of: Option<Rc<World>>) -> JsResult<Value> {
    let Some(of) = of else { return Ok(Value::NULL) };
    if Rc::ptr_eq(&of, w) {
        return Ok(cx.global().into());
    }
    let weak = Rc::downgrade(&of);
    let known = w
        .web
        .peers
        .borrow()
        .iter()
        .find(|p| p.0.ptr_eq(&weak))
        .map(|p| p.1.get());
    if let Some(v) = known {
        return Ok(v);
    }
    let v: Value = super::core::make(cx, w, "WindowProxy", Data::Peer(weak.clone()))?.into();
    let held = cx.global_handle(v);
    let mut all = w.web.peers.borrow_mut();
    all.retain(|p| p.0.strong_count() > 0);
    all.push((weak, held));
    Ok(v)
}

/// `contentWindow` of an `<iframe>`.
pub fn window_of(c: &mut Call, n: lb_dom::NodeId) -> JsResult<Value> {
    if let Some(f) = (c.w.away(n)).filter(|_| super::change::is_connected(&c.w, n)) {
        return far::frame(c, f);
    }
    let to =
        c.w.frame(n)
            .filter(|_| super::change::is_connected(&c.w, n));
    peer(c.cx, &c.w.clone(), to)
}

/// The origin that has to be on the other side: `*` is any. `None`: it is not one.
pub fn target(c: &mut Call) -> JsResult<Option<String>> {
    let options = c.arg(1);
    let target = match options.as_object() {
        Some(o) => c.cx.get_str(o, "targetOrigin")?,
        None => options,
    };
    if target.is_undefined() {
        return Ok(Some(c.s().origin_text()));
    }
    let t = c.cx.to_rust_string(target)?;
    Ok(match t.as_str() {
        "*" => Some(t),
        "/" => Some(c.s().origin_text()),
        t => t
            .parse::<lb_net::Url>()
            .ok()
            .map(|u| u.origin().to_string()),
    })
}

/// Each document has an engine of its own, so what is sent is copied from one to the other.
fn send_message(c: &mut Call, to: Rc<World>) -> JsResult<()> {
    let v = c.arg(0);
    let sent = super::packed::pack(c.cx, &c.w.clone(), v)?;
    let Some(target) = target(c)? else {
        return c.fail("SyntaxError", "The target origin is not valid.");
    };
    let own = c.s().origin_text();
    let there = to.state.borrow().origin_text();
    let right = target == "*" || target == there && there != "null";
    if !right {
        return Ok(());
    }
    let from = Rc::downgrade(&c.w);
    to.web.later(move |cx, w| {
        let sent = (|| {
            let data = super::packed::unpack(cx, w, &sent)?;
            let source = peer(cx, w, from.upgrade())?;
            let mut f = message(cx, w, data, source)?;
            let origin = own.js(cx, w)?;
            f.iter_mut()
                .filter(|x| x.0 == "origin")
                .for_each(|x| x.1 = origin);
            JsResult::Ok(f)
        })();
        let g = cx.global();
        if let Ok(f) = sent {
            event::tell(cx, w, g, "MessageEvent", "message", f);
        }
    });
    Ok(())
}

pub fn message(
    cx: &mut Cx,
    w: &Rc<World>,
    data: Value,
    from: Value,
) -> JsResult<Vec<(&'static str, Value)>> {
    let origin = w.state.borrow().origin_text().js(cx, w)?;
    let ports = cx.new_array(vec![]).into();
    let empty = "".js(cx, w)?;
    Ok(vec![
        ("data", data),
        ("origin", origin),
        ("lastEventId", empty),
        ("source", from),
        ("ports", ports),
    ])
}

/// What the console says of a value.
pub fn show(cx: &mut Cx, v: Value) -> String {
    let Some(o) = v.as_object() else {
        return match v.as_string() {
            Some(_) => cx.to_rust_string(v).unwrap_or_default(),
            None => cx.describe(v),
        };
    };
    if cx.class_name(o) == "Error" || super::core::is_exception(cx, v) {
        return super::core::exception_info(cx, v).to_string();
    }
    if let Some(n) = node_of(cx, v)
        && let Some(w) = super::core::world(cx)
    {
        let s = w.state.borrow();
        return s
            .doc
            .element(n)
            .map_or_else(|| "#node".into(), |e| format!("<{}>", e.name));
    }
    let mut t = match cx.stringify_json(v) {
        Ok(Some(t)) => t,
        _ => cx.describe(v),
    };
    if t.len() > 2000 {
        let end = (0..=2000)
            .rev()
            .find(|i| t.is_char_boundary(*i))
            .unwrap_or(0);
        t.truncate(end);
        t.push('…');
    }
    t
}

fn say(c: &mut Call, level: u8) {
    let mut parts: Vec<String> =
        c.a.slice()
            .to_vec()
            .into_iter()
            .map(|v| show(c.cx, v))
            .collect();
    // `%c` and the like say how to paint what follows: only the text matters.
    if let Some(f) = parts.first().cloned().filter(|f| f.contains('%')) {
        let mut rest = parts.drain(1..).collect::<Vec<_>>().into_iter();
        let mut out = String::new();
        let mut it = f.chars().peekable();
        while let Some(ch) = it.next() {
            match (ch, it.peek()) {
                ('%', Some('c')) => {
                    it.next();
                    rest.next();
                }
                ('%', Some('s' | 'd' | 'i' | 'f' | 'o' | 'O')) => {
                    it.next();
                    out += &rest.next().unwrap_or_default();
                }
                _ => out.push(ch),
            }
        }
        parts = std::iter::once(out).chain(rest).collect();
    }
    c.s().console(level, &parts.join(" "));
}

pub fn ask(c: &mut Call, q: Question) -> Answer {
    let host = c.s().host.clone();
    let a = host.ask(q);
    // The time that the person took does not count for the script.
    c.cx.restart_time(TIME_LIMIT);
    a
}

pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let v = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() {
                A[(v >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

fn location(c: &mut Call) -> JsResult<lb_net::Url> {
    Ok(c.s().url.clone())
}

pub fn classes(t: &mut Table) {
    class!(t, "WindowProperties", "EventTarget", |c| {
        exotic(NamedElements)
    });
    class!(t, "WindowProxy", "", |c| {
        get "closed" { match far::is_closed(c) { Some(is) => is, None => c.peer()?.is_none() } }
        get "window" { c.me }
        get "self" { c.me }
        get "frames" { c.me }
        get "parent" { if far::is_closed(c).is_some() { return Ok(c.me.into()); } let x = c.peer()?; if x.as_ref().is_some_and(|w| w.within.borrow().is_some()) { return far::frame(c, crate::protocol::PARENT); } let to = x.and_then(|w| w.outer()); peer(c.cx, &c.w.clone(), to)? }
        get "top" {
            if far::is_closed(c).is_some() {
                return Ok(c.me.into());
            }
            if let Some(v) = far::around(c, true)? {
                return Ok(v);
            }
            let to = c.peer()?.map(|w| w.outermost());
            peer(c.cx, &c.w.clone(), to)?
        }
        rw "location" { far::place(c)? } { far::go(c)?; }
        get "length" { c.peer()?.map_or(0, |w| w.frame_count()) }
        fun "postMessage" 1 { if !far::post(c)? && let Some(w) = c.peer()? { send_message(c, w)?; } }
        fun "focus" 0 { far::act(c, false); }
        fun "blur" 0 { }
        fun "close" 0 { far::act(c, true); }
    });
    class!(t, "Window", "EventTarget", |c| {
        get "window" { c.cx.global() }
        get "self" { c.cx.global() }
        get "frames" { c.cx.global() }
        get "parent" { if let Some(v) = far::around(c, false)? { return Ok(v); } let to = c.w.outer().unwrap_or_else(|| c.w.clone()); peer(c.cx, &c.w.clone(), Some(to))? }
        get "top" { if let Some(v) = far::around(c, true)? { return Ok(v); } let to = c.w.outermost(); peer(c.cx, &c.w.clone(), Some(to))? }
        rw "opener" { far::opener(c)? } { let v = c.arg(0); far::set_opener(c, v)?; }
        get "frameElement" { None::<bool> }
        get "length" { c.w.frame_count() }
        get "closed" { false }
        get "origin" { c.s().origin_text() }
        get "isSecureContext" { c.s().rights().origin().is_trustworthy() }
        get "crossOriginIsolated" { false }
        rw "name" { let v = c.field("name")?; if v.is_undefined() { c.cx.string("").into() } else { v } } { let v = c.arg(0); c.set_field("name", v)?; }
        rw "status" { "" } { let _ = c; }
        get "document" {  c.s().doc.root() }
        rw "location" { c.w.web.single(c.cx, "Location")? } { let t = c.str(0)?; c.go_to(&t, false)?; }
        get "history" { c.w.web.single(c.cx, "History")? }
        get "navigator" { c.w.web.single(c.cx, "Navigator")? }
        get "clientInformation" { c.w.web.single(c.cx, "Navigator")? }
        get "screen" { c.w.web.single(c.cx, "Screen")? }
        get "performance" { c.w.web.single(c.cx, "Performance")? }
        get "crypto" { c.w.web.single(c.cx, "Crypto")? }
        get "customElements" { c.w.web.single(c.cx, "CustomElementRegistry")? }
        get "visualViewport" { c.w.web.single(c.cx, "VisualViewport")? }
        get "localStorage" { storage_of(c, true)? }
        get "sessionStorage" { storage_of(c, false)? }
        get "event" { Value::UNDEFINED }
        get "innerWidth" { c.s().viewport().width.round() }
        get "innerHeight" { c.s().viewport().height.round() }
        get "outerWidth" { c.s().view.width.round() }
        get "outerHeight" { c.s().view.height.round() }
        get "devicePixelRatio" { let v = c.s().view; v.scale * v.zoom }
        get "scrollX" { c.s().scroll.page.x }
        get "scrollY" { c.s().scroll.page.y }
        get "pageXOffset" { c.s().scroll.page.x }
        get "pageYOffset" { c.s().scroll.page.y }
        get "screenX" { 0 }
        get "screenY" { 0 }
        get "screenLeft" { 0 }
        get "screenTop" { 0 }
        fun "scrollTo" 0 { super::measure::scroll_call(c, false)?; }
        fun "scroll" 0 { super::measure::scroll_call(c, false)?; }
        fun "scrollBy" 0 { super::measure::scroll_call(c, true)?; }
        fun "getComputedStyle" 1 { super::style::computed_style(c)? }
        fun "getSelection" 0 { super::range::selection(c)? }
        fun "matchMedia" 1 { match_media(c)? }
        fun "setTimeout" 1 { c.timer(false)? }
        fun "setInterval" 1 { c.timer(true)? }
        fun "clearTimeout" 0 { let i = c.index(0)?; c.w.web.drop_timer(i); }
        fun "clearInterval" 0 { let i = c.index(0)?; c.w.web.drop_timer(i); }
        fun "queueMicrotask" 1 { let f = c.arg(0); if !c.cx.is_callable(f) { return Err(c.cx.type_error("parameter 1 is not of type 'Function'")); } c.cx.queue_call(f, &[]); }
        fun "requestAnimationFrame" 1 {
            let f = c.arg(0);
            if !c.cx.is_callable(f) { return Err(c.cx.type_error("parameter 1 is not of type 'Function'")); }
            let h = c.cx.global_handle(f);
            c.w.web.add_frame(h)
        }
        fun "cancelAnimationFrame" 1 { let i = c.index(0)?; c.w.web.frames.borrow_mut().retain(|f| f.0 != i); }
        fun "requestIdleCallback" 1 {
            let f = c.arg(0);
            let f = c.cx.new_function_with("", 0, |cx, a| {
                let f = cx.capture(a, 0);
                let o = cx.new_object();
                cx.set_str(o, "didTimeout", false)?;
                cx.define_function(o, "timeRemaining", 0, |_, _| Ok(Value::int(10)));
                cx.call(f, Value::UNDEFINED, &[o.into()])
            }, vec![f]);
            let args = c.cx.new_array(vec![]);
            let t = super::Timer { call: c.cx.global_handle(f), args: c.cx.global_handle(args), every: None, depth: 1 };
            c.w.web.add_timer(Duration::from_millis(1), t)
        }
        fun "cancelIdleCallback" 1 { let i = c.index(0)?; c.w.web.drop_timer(i); }
        fun "alert" 0 { let text = c.opt_str(0)?.unwrap_or_default(); ask(c, Question::Alert { text }); }
        fun "confirm" 0 { let text = c.opt_str(0)?.unwrap_or_default(); ask(c, Question::Confirm { text }) == Answer::Yes { yes: true } }
        fun "prompt" 0 {
            let (text, value) = (c.opt_str(0)?.unwrap_or_default(), c.opt_str(1)?.unwrap_or_default());
            match ask(c, Question::Prompt { text, value }) { Answer::Text { text } => text, _ => None }
        }
        fun "open" 0 { far::open(c)? }
        fun "close" 0 { if c.w.outer().is_none() { far::close(c, None); } }
        fun "stop" 0 { }
        fun "print" 0 { }
        fun "focus" 0 { }
        fun "blur" 0 { }
        fun "moveTo" 0 { }
        fun "resizeTo" 0 { }
        fun "postMessage" 1 {
            let v = clone(c.cx, &c.w.clone(), c.arg(0))?;
            let v = c.cx.global_handle(v);
            c.w.web.later(move |cx, w| {
                let g = cx.global();
                if let Ok(f) = message(cx, w, v.get(), g.into()) { event::tell(cx, w, g, "MessageEvent", "message", f); }
            });
        }
        fun "structuredClone" 1 { clone(c.cx, &c.w.clone(), c.arg(0))? }
        fun "reportError" 1 { let e = c.arg(0); event::report(c.cx, &c.w.clone(), Error::Throw(e)); }
        fun "btoa" 1 {
            let t = c.str(0)?;
            let b: Option<Vec<u8>> = t.chars().map(|x| u8::try_from(x as u32).ok()).collect();
            match b { Some(b) => base64(&b), None => return c.fail("InvalidCharacterError", "The string contains characters outside of the Latin1 range.") }
        }
        fun "atob" 1 {
            let t = c.str(0)?;
            match lb_net::data::forgiving_base64(t.as_bytes()) {
                Some(b) => b.into_iter().map(char::from).collect::<String>(),
                None => return c.fail("InvalidCharacterError", "The string to be decoded is not correctly encoded."),
            }
        }
        fun "fetch" 1 { super::net::fetch(c)? }
        on "message", "messageerror", "beforeunload", "unload", "hashchange", "popstate", "storage", "online", "offline",
            "pageshow", "pagehide", "unhandledrejection", "rejectionhandled", "languagechange", "afterprint", "beforeprint";
    } + handlers);
    class!(t, "Location", "", |c| {
        rw "href" { location(c)?.to_string() } { let t = c.str(0)?; c.go_to(&t, false)?; }
        get "origin" { location(c)?.origin().to_string() }
        rw "protocol" { format!("{}:", location(c)?.scheme()) } { c.change_place(|u, v| u.set_protocol(v))?; }
        rw "host" { location(c)?.host_and_port() } { c.change_place(|u, v| u.set_host(v))?; }
        rw "hostname" { location(c)?.hostname() } { c.change_place(|u, v| u.set_hostname(v))?; }
        rw "port" { location(c)?.port().map_or(String::new(), |p| p.to_string()) } { c.change_place(|u, v| u.set_port(v))?; }
        rw "pathname" { location(c)?.path() } { c.change_place(|u, v| u.set_path(v))?; }
        rw "search" { super::net::with_mark('?', location(c)?.query()) } { c.change_place(|u, v| u.set_query(v))?; }
        rw "hash" { super::net::with_mark('#', location(c)?.fragment()) } { c.change_place(|u, v| u.set_fragment(v))?; }
        fun "assign" 1 { let t = c.str(0)?; c.go_to(&t, false)?; }
        fun "replace" 1 { let t = c.str(0)?; c.go_to(&t, true)?; }
        fun "reload" 0 { c.s().host.send(ToShell::Reload); }
        fun "toString" 0 { location(c)?.to_string() }
    });
    class!(t, "History", "", |c| {
        get "length" { c.w.web.entries.get() }
        get "state" { c.w.web.history_state(c.cx) }
        rw "scrollRestoration" { "auto" } { let _ = c; }
        fun "pushState" 2 { c.entry(false)?; }
        fun "replaceState" 2 { c.entry(true)?; }
        fun "back" 0 { c.s().host.send(ToShell::Go { steps: -1 }); }
        fun "forward" 0 { c.s().host.send(ToShell::Go { steps: 1 }); }
        fun "go" 0 { let steps = c.int(0)?; let s = c.s(); s.host.send(if steps == 0 { ToShell::Reload } else { ToShell::Go { steps } }); }
    });
    class!(t, "Navigator", "", |c| {
        get "userAgent" { lb_net::fetch::USER_AGENT }
        get "appVersion" { lb_net::fetch::USER_AGENT.trim_start_matches("Mozilla/") }
        get "appName" { "Netscape" }
        get "appCodeName" { "Mozilla" }
        get "product" { "Gecko" }
        get "productSub" { "20030107" }
        get "vendor" { "" }
        get "platform" { "Linux" }
        get "language" { language() }
        get "languages" { vec![language()] }
        get "onLine" { true }
        get "cookieEnabled" { true }
        get "doNotTrack" { None::<String> }
        get "globalPrivacyControl" { true }
        // The same for everybody: what the machine is like is nobody's business.
        get "hardwareConcurrency" { 4 }
        get "maxTouchPoints" { 0 }
        get "webdriver" { false }
        get "pdfViewerEnabled" { false }
        get "plugins" { Vec::<bool>::new() }
        get "mimeTypes" { Vec::<bool>::new() }
        get "userActivation" { let o = c.cx.new_object(); let on = c.w.user_active(); c.cx.set_str(o, "isActive", on)?; c.cx.set_str(o, "hasBeenActive", c.w.activated.get().is_some())?; o }
        get "clipboard" { c.w.web.single(c.cx, "Clipboard")? }
        fun "javaEnabled" 0 { false }
        fun "vibrate" 1 { false }
        fun "sendBeacon" 1 { super::net::beacon(c)? }
    });
    class!(t, "Clipboard", "EventTarget", |c| {
        fun "writeText" 1 {
            let text = c.str(0)?;
            if !c.w.user_active() { return Ok(refused(c, "NotAllowedError", "Write permission denied.")?.into()); }
            c.s().host.send(ToShell::Clipboard { text, html: String::new() });
            let p = c.cx.new_promise();
            c.cx.resolve_promise(p, Value::UNDEFINED);
            Value::from(p)
        }
        fun "readText" 0 { refused(c, "NotAllowedError", "Read permission denied.")? }
    });
    class!(t, "Screen", "", |c| {
        // The size of the window, not that of the screen: another thing that would tell this machine from others.
        get "width" { c.s().view.width.round() }
        get "height" { c.s().view.height.round() }
        get "availWidth" { c.s().view.width.round() }
        get "availHeight" { c.s().view.height.round() }
        get "availLeft" { 0 }
        get "availTop" { 0 }
        get "colorDepth" { 24 }
        get "pixelDepth" { 24 }
        get "orientation" {
            let old = c.field("orientation")?;
            if old.is_undefined() {
                let o = c.make("ScreenOrientation", Data::Plain)?;
                c.set_field("orientation", o)?;
                o.into()
            } else { old }
        }
    });
    class!(t, "ScreenOrientation", "EventTarget", |c| {
        get "type" { "landscape-primary" }
        get "angle" { 0 }
        fun "lock" 1 { refused(c, "NotSupportedError", "The screen cannot be turned")? }
        fun "unlock" 0 { }
        on "change";
    });
    class!(t, "VisualViewport", "EventTarget", |c| {
        get "width" { c.s().viewport().width }
        get "height" { c.s().viewport().height }
        get "scale" { 1 }
        get "offsetLeft" { 0 }
        get "offsetTop" { 0 }
        get "pageLeft" { c.s().scroll.page.x }
        get "pageTop" { c.s().scroll.page.y }
        on "resize", "scroll";
    });
    class!(t, "Performance", "EventTarget", |c| {
        fun "now" 0 { c.w.web.now() }
        get "timeOrigin" { c.w.web.origin_time() }
        get "timing" {
            let (o, t) = (c.cx.new_object(), c.w.web.origin_time());
            for (k, at) in STEPS { let x = c.w.web.steps.get()[at]; c.cx.set_str(o, k, if x > 0.0 { (t + x).round() } else { 0.0 })?; }
            for k in ["navigationStart", "fetchStart", "requestStart", "responseStart", "responseEnd", "domLoading"] { c.cx.set_str(o, k, t.round())?; }
            o
        }
        get "navigation" { let o = c.cx.new_object(); c.cx.set_str(o, "type", 0)?; c.cx.set_str(o, "redirectCount", 0)?; o }
        fun "mark" 1 { mark(c)? }
        fun "measure" 1 { span(c)? }
        fun "clearMarks" 0 { drop_entries(c, "mark")?; }
        fun "clearMeasures" 0 { drop_entries(c, "measure")?; }
        fun "clearResourceTimings" 0 { }
        fun "setResourceTimingBufferSize" 1 { }
        fun "getEntries" 0 { entries(c, None)? }
        fun "getEntriesByType" 1 { let t = c.str(0)?; entries(c, Some(("entryType", t)))? }
        fun "getEntriesByName" 1 { let t = c.str(0)?; entries(c, Some(("name", t)))? }
        fun "toJSON" 0 { c.cx.new_object() }
    });
    class!(t, "Crypto", "", |c| {
        fun "getRandomValues" 1 {
            let v = c.arg(0);
            let Some(b) = c.cx.bytes_mut(v) else { return Err(c.cx.type_error("parameter 1 is not of type 'ArrayBufferView'")) };
            if b.len() > 65536 { return c.fail("QuotaExceededError", "More than 65536 bytes were asked for."); }
            if getrandom::getrandom(b).is_err() { return c.fail("OperationError", "There are no random numbers."); }
            v
        }
        fun "randomUUID" 0 {
            let mut b = [0u8; 16];
            if getrandom::getrandom(&mut b).is_err() { return c.fail("OperationError", "There are no random numbers."); }
            b[6] = b[6] & 0x0f | 0x40;
            b[8] = b[8] & 0x3f | 0x80;
            let mut out = String::new();
            for (i, x) in b.iter().enumerate() {
                if matches!(i, 4 | 6 | 8 | 10) { out.push('-'); }
                out += &format!("{x:02x}");
            }
            out
        }
    });
    class!(t, "Storage", "", |c| {
        exotic (Stored)
        get "length" { let l = c.storage()?; with_items(&c.w, l, |m| m.len()) }
        fun "key" 1 { let (l, i) = (c.storage()?, c.index(0)?); with_items(&c.w, l, |m| m.keys().nth(i).cloned()) }
        fun "getItem" 1 { let (l, k) = (c.storage()?, c.str(0)?); with_items(&c.w, l, |m| m.get(&k).cloned()) }
        fun "setItem" 2 { let (l, k, v) = (c.storage()?, c.str(0)?, c.str(1)?); store(c.cx, &c.w, l, &k, Some(&v))?; }
        fun "removeItem" 1 { let (l, k) = (c.storage()?, c.str(0)?); store(c.cx, &c.w, l, &k, None)?; }
        fun "clear" 0 {
            let l = c.storage()?;
            with_items(&c.w, l, |m| m.clear());
            if l { let s = c.s(); s.host.send(ToShell::Store { document: s.id, key: None, value: None }); }
        }
    });
    class!(t, "MediaQueryList", "EventTarget", |c| {
        get "media" { c.field("media")? }
        get "matches" { let v = c.field("media")?; let t = c.cx.to_rust_string(v)?; matches(&c.w, &t) }
        fun "addListener" 1 { let f = c.arg(0); let k = c.cx.string("change"); let g = c.cx.get_str(c.me, "addEventListener")?; c.cx.call(g, c.me.into(), &[k.into(), f])?; }
        fun "removeListener" 1 { let f = c.arg(0); let k = c.cx.string("change"); let g = c.cx.get_str(c.me, "removeEventListener")?; c.cx.call(g, c.me.into(), &[k.into(), f])?; }
        on "change";
    });
    class!(t, "MessageChannel", "", |c| {
        new 0 {
            let (a, b) = (c.make("MessagePort", Data::Plain)?, c.make("MessagePort", Data::Plain)?);
            for (x, y) in [(a, b), (b, a)] { if let Some(d) = c.cx.host_mut::<Obj>(x) { d.set_field("peer", y.into()); } }
            let o = c.build("MessageChannel", Data::Plain)?;
            if let Some(d) = c.cx.host_mut::<Obj>(o) { d.fields = vec![("port1", a.into()), ("port2", b.into())]; }
            o
        }
        field "port1", "port2";
    });
    class!(t, "MessagePort", "EventTarget", |c| {
        fun "postMessage" 1 {
            let v = clone(c.cx, &c.w.clone(), c.arg(0))?;
            if let Some(p) = c.field("peer")?.as_object() {
                let (v, p) = (c.cx.global_handle(v), c.cx.global_handle(p));
                c.w.web.later(move |cx, w| {
                    if let (Some(p), Ok(f)) = (p.get().as_object(), message(cx, w, v.get(), Value::NULL)) {
                        event::tell(cx, w, p, "MessageEvent", "message", f);
                    }
                });
            }
        }
        fun "start" 0 { }
        fun "close" 0 { c.set_field("peer", Value::NULL)?; }
        on "message", "messageerror";
    });
    class!(t, "CustomElementRegistry", "", |c| {
        fun "define" 2 { define(c)?; }
        fun "get" 1 { let k = c.str(0)?; let d = c.w.web.custom.borrow().get(&k).map(|d| d.class.get()); d.unwrap_or_default() }
        fun "getName" 1 { let v = c.arg(0);  c.w.web.custom.borrow().iter().find(|(_, d)| d.class.get() == v).map(|d| d.0.clone()) }
        fun "whenDefined" 1 {
            let k = c.str(0)?;
            let p = c.cx.new_promise();
            let d = c.w.web.custom.borrow().get(&k).map(|d| d.class.get());
            match d {
                Some(d) => c.cx.resolve_promise(p, d),
                None => { let h = c.cx.global_handle(p); c.w.web.waiting_custom.borrow_mut().push((k, h)); }
            }
            p
        }
        fun "upgrade" 1 { let n = c.node_arg(0)?; if c.w.web.name_of_custom(&c.w.state.borrow().doc, n).is_some() { change::upgrade(c.cx, &c.w, n); } }
    });
    class!(t, "AbortSignal", "EventTarget", |c| {
        get "aborted" { let v = c.field("aborted")?; c.cx.truthy(v) }
        field "reason";
        fun "throwIfAborted" 0 { let (a, r) = (c.field("aborted")?, c.field("reason")?); if c.cx.truthy(a) { return Err(Error::Throw(r)); } }
        stat "abort" 0 {
            let s = c.make("AbortSignal", Data::Plain)?;
            let r = if c.arg(0).is_undefined() { abort_error(c.cx, &c.w.clone()) } else { c.arg(0) };
            abort(c.cx, &c.w, s, r);
            s
        }
        stat "timeout" 1 {
            let ms = c.real(0)?;
            let s = c.make("AbortSignal", Data::Plain)?;
            let f = c.cx.new_function_with("", 0, |cx, a| {
                let s = cx.capture(a, 0);
                if let (Some(s), Some(w)) = (s.as_object(), super::core::world(cx)) {
                    let e = exception(cx, &w, "TimeoutError", "The operation timed out.")?;
                    abort(cx, &w, s, e.into());
                }
                Ok(Value::UNDEFINED)
            }, vec![s.into()]);
            let args = c.cx.new_array(vec![]);
            let t = super::Timer { call: c.cx.global_handle(f), args: c.cx.global_handle(args), every: None, depth: 1 };
            c.w.web.add_timer(Duration::from_millis(ms as u64), t);
            s
        }
        stat "any" 1 {
            let all = c.cx.list_from(c.arg(0))?;
            let s = c.make("AbortSignal", Data::Plain)?;
            for x in all {
                let Some(o) = x.as_object() else { continue };
                let on = c.cx.get_str(o, "aborted")?;
                let r = c.cx.get_str(o, "reason")?;
                if c.cx.truthy(on) { abort(c.cx, &c.w, s, r); break; }
                let f = c.cx.new_function_with("", 0, |cx, a| {
                    let (from, to) = (cx.capture(a, 0), cx.capture(a, 1));
                    let r = option(cx, from, "reason")?;
                    if let (Some(s), Some(w)) = (to.as_object(), super::core::world(cx)) { abort(cx, &w, s, r); }
                    Ok(Value::UNDEFINED)
                }, vec![x, s.into()]);
                let k = c.cx.string("abort");
                let add = c.cx.get_str(o, "addEventListener")?;
                c.cx.call(add, x, &[k.into(), f.into()])?;
            }
            s
        }
        on "abort";
    });
    class!(t, "AbortController", "", |c| {
        new 0 {
            let s = c.make("AbortSignal", Data::Plain)?;
            let o = c.build("AbortController", Data::Plain)?;
            if let Some(d) = c.cx.host_mut::<Obj>(o) { d.fields = vec![("signal", s.into())]; }
            o
        }
        field "signal";
        fun "abort" 0 {
            let s = c.field("signal")?;
            let r = if c.arg(0).is_undefined() { abort_error(c.cx, &c.w.clone()) } else { c.arg(0) };
            if let Some(s) = s.as_object() { abort(c.cx, &c.w, s, r); }
        }
    });
    class!(t, "DOMException", "", |c| {
        new 0 {
            let (m, n) = (c.opt_str(0)?.unwrap_or_default(), c.opt_str(1)?.unwrap_or_else(|| "Error".into()));
            let (m, n) = (c.cx.string(&m), c.cx.string(&n));
            let o = c.build("DOMException", Data::Plain)?;
            if let Some(d) = c.cx.host_mut::<Obj>(o) { d.fields = vec![("name", n.into()), ("message", m.into())]; }
            o
        }
        field "name", "message";
        get "code" {
            let n = c.field("name")?;
            let n = c.cx.to_rust_string(n)?;
            ["", "IndexSizeError", "", "HierarchyRequestError", "WrongDocumentError", "InvalidCharacterError", "",
             "NoModificationAllowedError", "NotFoundError", "NotSupportedError", "InUseAttributeError", "InvalidStateError",
             "SyntaxError", "InvalidModificationError", "NamespaceError", "InvalidAccessError", "", "TypeMismatchError",
             "SecurityError", "NetworkError", "AbortError", "URLMismatchError", "QuotaExceededError", "TimeoutError",
             "InvalidNodeTypeError", "DataCloneError"].iter().position(|x| !x.is_empty() && *x == n).unwrap_or(0)
        }
    });
    class!(t, "Console", "", |c| {
        fun "log" 0 { say(c, 1); }
        fun "info" 0 { say(c, 1); }
        fun "debug" 0 { say(c, 0); }
        fun "warn" 0 { say(c, 2); }
        fun "error" 0 { say(c, 3); }
        fun "trace" 0 { say(c, 0); }
        fun "dir" 0 { say(c, 1); }
        fun "dirxml" 0 { say(c, 1); }
        fun "table" 0 { say(c, 1); }
        fun "group" 0 { say(c, 1); }
        fun "groupCollapsed" 0 { say(c, 1); }
        fun "groupEnd" 0 { }
        fun "assert" 0 { if !c.yes(0) { say(c, 3); } }
        fun "count" 0 { }
        fun "countReset" 0 { }
        fun "time" 0 { }
        fun "timeLog" 0 { }
        fun "timeEnd" 0 { }
        fun "timeStamp" 0 { }
        fun "clear" 0 { }
    });
}

fn storage_of(c: &mut Call, local: bool) -> JsResult {
    let field = if local {
        "localStorage"
    } else {
        "sessionStorage"
    };
    // A page without an address of its own has nowhere to keep things.
    let shut = {
        let s = c.s();
        s.apart || s.rights().origin().is_opaque() && s.rights().scheme() != "file"
    };
    if shut {
        return c.fail("SecurityError", "Access is denied for this document.");
    }
    let old = c.field(field)?;
    if !old.is_undefined() {
        return Ok(old);
    }
    let o = c.make("Storage", Data::Plain)?;
    if let Some(d) = c.cx.host_mut::<Obj>(o) {
        d.fields = vec![("local", Value::bool(local))];
    }
    c.set_field(field, o)?;
    Ok(o.into())
}

pub fn abort(cx: &mut Cx, w: &Rc<World>, s: Object, reason: Value) {
    let Some(d) = cx.host_mut::<Obj>(s) else {
        return;
    };
    if d.field("aborted") == Some(Value::TRUE) {
        return;
    }
    d.set_field("aborted", Value::TRUE);
    d.set_field("reason", reason);
    super::net::aborted(cx, w, s, reason);
    event::tell(cx, w, s, "Event", "abort", vec![]);
}

pub fn matches(w: &World, media: &str) -> bool {
    MediaList::parse(media).matches(w.state.borrow().engine.environment())
}

fn match_media(c: &mut Call) -> JsResult<Object> {
    let t = c.str(0)?;
    let text = MediaList::parse(&t).text().to_string();
    let now = matches(&c.w, &text);
    // The same one each time: a page that asks at every step does not fill the memory.
    let old =
        c.w.web
            .media
            .borrow()
            .iter()
            .find(|m| m.1 == text)
            .and_then(|m| m.0.get().as_object());
    if let Some(o) = old {
        return Ok(o);
    }
    let v = c.cx.string(&text);
    let o = c.make("MediaQueryList", Data::Plain)?;
    if let Some(d) = c.cx.host_mut::<Obj>(o) {
        d.fields = vec![("media", v.into())];
    }
    c.w.web
        .media
        .borrow_mut()
        .push((c.cx.global_handle(o), text, now));
    Ok(o)
}

/// The steps of a load that `performance` tells, and where each one is kept.
const STEPS: [(&str, usize); 6] = [
    ("domInteractive", 0),
    ("domContentLoadedEventStart", 1),
    ("domContentLoadedEventEnd", 2),
    ("domComplete", 3),
    ("loadEventStart", 3),
    ("loadEventEnd", 3),
];

fn entry(c: &mut Call, name: Value, kind: &str, start: f64, length: f64) -> JsResult<Object> {
    let (o, kind) = (c.cx.new_object(), c.cx.string(kind));
    c.cx.set_str(o, "name", name)?;
    c.cx.set_str(o, "entryType", kind)?;
    c.cx.set_str(o, "startTime", start)?;
    c.cx.set_str(o, "duration", length)?;
    c.cx.define_function(o, "toJSON", 0, |_, a| Ok(a.this));
    Ok(o)
}

fn mark(c: &mut Call) -> JsResult<Object> {
    let name = c.str(0)?;
    let name = c.cx.string(&name).into();
    let start = c.option(1, "startTime")?.as_number();
    let detail = c.option(1, "detail")?;
    let start = start.unwrap_or_else(|| c.w.web.now());
    let o = entry(c, name, "mark", start, 0.0)?;
    keep_entry(c, o, detail)
}

/// `measure(name, start, end)`, or with an object that says from where to where.
fn span(c: &mut Call) -> JsResult<Object> {
    let name = c.str(0)?;
    let name = c.cx.string(&name).into();
    let (one, two) = (c.arg(1), c.arg(2));
    let options = one.is_object();
    let (from, to, long, detail) = if options {
        (
            c.option(1, "start")?,
            c.option(1, "end")?,
            c.option(1, "duration")?.as_number(),
            c.option(1, "detail")?,
        )
    } else {
        (one, two, None, Value::UNDEFINED)
    };
    let (from, to) = (moment(c, from)?, moment(c, to)?);
    let end = to
        .or_else(|| Some(from? + long?))
        .unwrap_or_else(|| c.w.web.now());
    let start = from.or_else(|| Some(end - long?)).unwrap_or(0.0);
    let o = entry(c, name, "measure", start, end - start)?;
    keep_entry(c, o, detail)
}

/// A number, or the name of a mark.
fn moment(c: &mut Call, v: Value) -> JsResult<Option<f64>> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    if let Some(n) = v.as_number() {
        return Ok(Some(n));
    }
    let name = c.cx.to_rust_string(v)?;
    if let Some((_, i)) = STEPS.iter().find(|s| s.0 == name) {
        return Ok(Some(c.w.web.steps.get()[*i]));
    }
    if name == "navigationStart" {
        return Ok(Some(0.0));
    }
    let same = entries(c, Some(("name", name.clone())))?;
    for e in c.cx.list_from(same.into())?.into_iter().rev() {
        let kind = option(c.cx, e, "entryType")?;
        if c.cx.to_rust_string(kind)? == "mark" {
            return Ok(option(c.cx, e, "startTime")?.as_number());
        }
    }
    c.fail("SyntaxError", &format!("The mark '{name}' does not exist."))
}

fn kept(c: &mut Call) -> JsResult<Vec<Value>> {
    match c.field("entries")?.as_object() {
        Some(a) => c.cx.list_from(a.into()),
        None => Ok(vec![]),
    }
}

fn keep_entry(c: &mut Call, o: Object, detail: Value) -> JsResult<Object> {
    let detail = if detail.is_undefined() {
        Value::NULL
    } else {
        detail
    };
    c.cx.set_str(o, "detail", detail)?;
    let mut all = kept(c)?;
    // Whoever measures without end only keeps the last ones.
    if all.len() > 500 {
        all.drain(..250);
    }
    all.push(o.into());
    let all = c.cx.new_array(all);
    c.set_field("entries", all)?;
    Ok(o)
}

/// All those of a kind, or only the ones with a name.
fn drop_entries(c: &mut Call, kind: &str) -> JsResult<()> {
    let name = c.opt_str(0)?;
    let mut stay = vec![];
    for e in kept(c)? {
        let (k, n) = (option(c.cx, e, "entryType")?, option(c.cx, e, "name")?);
        let same = c.cx.to_rust_string(k)? == kind;
        if !same || name.is_some() && name != Some(c.cx.to_rust_string(n)?) {
            stay.push(e);
        }
    }
    let stay = c.cx.new_array(stay);
    c.set_field("entries", stay)
}

fn entries(c: &mut Call, only: Option<(&str, String)>) -> JsResult<Object> {
    let steps = c.w.web.steps.get();
    let url = c.s().url.to_string();
    let url = c.cx.string(&url).into();
    let first = entry(c, url, "navigation", 0.0, steps[3])?;
    for (k, at) in STEPS {
        c.cx.set_str(first, k, steps[at])?;
    }
    for k in ["fetchStart", "requestStart", "responseStart", "responseEnd"] {
        c.cx.set_str(first, k, 0)?;
    }
    let kind = c.cx.string("navigate");
    c.cx.set_str(first, "type", kind)?;
    let mut all = vec![first.into()];
    all.extend(kept(c)?);
    let mut out = vec![];
    for v in all {
        let keep = match &only {
            None => true,
            Some((k, want)) => {
                let x = option(c.cx, v, k)?;
                c.cx.to_rust_string(x)? == *want
            }
        };
        if keep {
            out.push(v);
        }
    }
    Ok(c.cx.new_array(out))
}

fn define(c: &mut Call) -> JsResult<()> {
    let (name, class) = (c.str(0)?, c.arg(1));
    let valid = name.contains('-')
        && name.starts_with(|x: char| x.is_ascii_lowercase())
        && !name.contains(|x: char| x.is_ascii_uppercase());
    if !valid {
        return c.fail(
            "SyntaxError",
            &format!("\"{name}\" is not a valid custom element name"),
        );
    }
    if !c.cx.is_constructor(class) {
        return Err(c.cx.type_error("parameter 2 is not a constructor"));
    }
    if c.w
        .web
        .custom
        .borrow()
        .iter()
        .any(|(k, d)| *k == name || d.class.get() == class)
    {
        return c.fail(
            "NotSupportedError",
            &format!("the name \"{name}\" has already been used with this registry"),
        );
    }
    let extends = c.option_str(2, "extends")?;
    let Some(f) = class.as_object() else {
        return Ok(());
    };
    let proto = c.cx.get_str(f, "prototype")?;
    let mut calls = vec![];
    for k in change::CALLS {
        let v = option(c.cx, proto, k)?;
        calls.push(c.cx.global_handle(v));
    }
    let list = c.cx.get_str(f, "observedAttributes")?;
    let mut observed = vec![];
    if list.is_object() {
        for v in c.cx.list_from(list)? {
            observed.push(c.cx.to_rust_string(v)?);
        }
    }
    let v = c.cx.get_str(f, "formAssociated")?;
    let control = c.cx.truthy(v);
    let list = c.cx.get_str(f, "disabledFeatures")?;
    let mut without = vec![];
    if list.is_object() {
        for v in c.cx.list_from(list)? {
            without.push(c.cx.to_rust_string(v)?);
        }
    }
    let Ok(calls) = calls.try_into() else {
        return Ok(());
    };
    let class = c.cx.global_handle(class);
    let value = class.get();
    c.w.web.custom.borrow_mut().insert(
        name.clone(),
        change::Definition {
            class,
            observed,
            calls,
            extends,
            control,
            internals: !without.iter().any(|f| f == "internals"),
            shadow: !without.iter().any(|f| f == "shadow"),
        },
    );
    c.w.web.looked.set(0);
    let w = c.w.clone();
    change::upgrade_all(c.cx, &w);
    let ready: Vec<_> = {
        let mut all = w.web.waiting_custom.borrow_mut();
        let (now, later) = all.drain(..).partition(|x| x.0 == name);
        *all = later;
        now
    };
    for (_, p) in ready {
        if let Some(p) = p.get().as_object() {
            c.cx.resolve_promise(p, value);
        }
    }
    Ok(())
}

impl super::Web {
    /// The only object of a class of which there is one for each page.
    pub fn single(&self, cx: &mut Cx, class: &'static str) -> JsResult<Object> {
        let g = cx.global();
        if let Some(o) = cx
            .host::<Obj>(g)
            .and_then(|o| o.field(class))
            .and_then(Value::as_object)
        {
            return Ok(o);
        }
        let Some(w) = super::core::world(cx) else {
            return Err(cx.type_error("Illegal invocation"));
        };
        let o = make(cx, &w, class, Data::Plain)?;
        if let Some(d) = cx.host_mut::<Obj>(g) {
            d.set_field(class, o.into());
        }
        Ok(o)
    }

    /// The first form, image or the like with that name.
    pub fn named(&self, doc: &lb_dom::Document, name: &str) -> Option<lb_dom::NodeId> {
        let v = doc.version();
        let mut known = self.names.borrow_mut();
        if known.0 != v {
            known.1 = doc
                .subtree(doc.root())
                .filter(|n| {
                    matches!(
                        crate::state::tag(doc, *n),
                        "form" | "img" | "iframe" | "embed" | "object"
                    )
                })
                .filter_map(|n| Some((attribute(doc, n, "name")?.to_string(), n)))
                .collect();
            known.0 = v;
        }
        known.1.iter().find(|(k, _)| k == name).map(|k| k.1)
    }

    pub fn now(&self) -> f64 {
        // Tenths of a millisecond: finer than that is only good for spying on the machine.
        (self.born.elapsed().as_micros() / 100) as f64 / 10.0
    }

    pub fn origin_time(&self) -> f64 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        (now.as_millis() as f64 - self.now()).round()
    }
}

impl Call<'_> {
    /// The other document, if it is still there.
    fn peer(&mut self) -> JsResult<Option<Rc<World>>> {
        match &self.obj()?.data {
            Data::Peer(w) => Ok(w.upgrade()),
            _ => Ok(None),
        }
    }
}
