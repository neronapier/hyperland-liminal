//! `Worker`: programs without a document. Each one has an engine of its own, and what is sent between them is copied.
//!
//! They run in the same thread as the page, taking turns with it: one that calculates a lot makes the page wait, up to
//! the time that any program has. What they ask for goes in the name of the document that started them.
use super::{
    core::{Call, Data, Obj, Table, class, members},
    event, net,
    packed::{Packed, pack, unpack},
};
use crate::{
    protocol::{Answer, Fetch, Question, ToShell, View},
    state::{State, next_number},
    world::World,
};
use lb_js::{Cx, Global, JsResult, Value};
use lb_net::{Destination, Head, Mode, Url, mime};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Of a document. The next ones say that they have failed.
const MAX_WORKERS: usize = 8;

#[derive(Default)]
pub struct Workers {
    all: RefCell<Vec<Hand>>,
    count: Cell<u64>,
}

struct Hand {
    number: u64,
    /// The `Worker` object, that cannot go away while its program lives.
    object: Global,
    world: Option<Rc<World>>,
    /// What was sent to it before it was here.
    early: Vec<Packed>,
}

/// In the world of a worker: the number it has in the one that started it.
#[derive(Default)]
pub struct Own {
    pub number: Cell<Option<u64>>,
    pub closing: Cell<bool>,
}

impl Workers {
    pub fn worlds(&self) -> Vec<Rc<World>> {
        let all = self.all.borrow();
        all.iter().filter_map(|h| h.world.clone()).collect()
    }

    /// Those that have to go: all of them, or only the ones that have asked for it with `close()`.
    pub fn take(&self, all: bool) -> Vec<Rc<World>> {
        let done = |h: &Hand| h.world.as_ref().is_some_and(|w| w.web.worker.closing.get());
        let mut mine = self.all.borrow_mut();
        let (out, stay) = std::mem::take(&mut *mine)
            .into_iter()
            .partition(|h| all || done(h));
        *mine = stay;
        out.into_iter().filter_map(|h| h.world).collect()
    }
}

/// What a worker has in place of a window. The rest of what a page has is taken away.
const GLOBAL: &str = r#"(() => {
    const gone = ("window document parent top frames opener frameElement length closed status history screen customElements " +
        "visualViewport localStorage sessionStorage event innerWidth innerHeight outerWidth outerHeight devicePixelRatio " +
        "scrollX scrollY pageXOffset pageYOffset screenX screenY screenLeft screenTop scrollTo scroll scrollBy " +
        "getComputedStyle getSelection matchMedia requestIdleCallback cancelIdleCallback alert confirm prompt open stop " +
        "print focus blur moveTo resizeTo clientInformation CSS Window WindowProperties WindowProxy History Screen Node " +
        "Text Comment Document DocumentFragment DocumentType ShadowRoot Element Attr NamedNodeMap CharacterData Image " +
        "Audio Option Range Selection TreeWalker NodeIterator NodeFilter NodeList DOMParser XMLSerializer DOMImplementation " +
        "MutationObserver IntersectionObserver ResizeObserver Storage VisualViewport XMLDocument Worker").split(" ");
    for (const k of Object.getOwnPropertyNames(globalThis))
        if (gone.includes(k) || /^(HTML|SVG|CSS)|^on(?!message|error|unhandled|rejection|online|offline)/.test(k))
            delete globalThis[k];
    class WorkerGlobalScope extends EventTarget { constructor() { throw new TypeError("Illegal constructor"); } }
    class DedicatedWorkerGlobalScope extends WorkerGlobalScope {}
    Object.defineProperty(DedicatedWorkerGlobalScope.prototype, Symbol.toStringTag,
        { value: "DedicatedWorkerGlobalScope", configurable: true });
    for (const [k, value] of Object.entries({ WorkerGlobalScope, DedicatedWorkerGlobalScope }))
        Object.defineProperty(globalThis, k, { value, writable: true, configurable: true });
    Object.setPrototypeOf(globalThis, DedicatedWorkerGlobalScope.prototype);
})()"#;

pub fn classes(t: &mut Table) {
    class!(t, "Worker", "EventTarget", |c| {
        new 1 { start(c)? }
        fun "postMessage" 1 {
            let v = c.arg(0);
            let p = pack(c.cx, &c.w.clone(), v)?;
            let number = number_of(c)?;
            let mut all = c.w.workers.all.borrow_mut();
            if let Some(h) = all.iter_mut().find(|h| h.number == number) {
                match &h.world {
                    Some(w) => give(w, p),
                    None => h.early.push(p),
                }
            }
        }
        fun "terminate" 0 {
            let number = number_of(c)?;
            let gone = {
                let mut all = c.w.workers.all.borrow_mut();
                all.iter().position(|h| h.number == number).map(|i| all.remove(i))
            };
            if let Some(w) = gone.and_then(|h| h.world) { w.leave(); }
        }
        on "message", "messageerror", "error";
    });
}

fn number_of(c: &mut Call) -> JsResult<u64> {
    Ok(c.field("number")?.as_number().unwrap_or_default() as u64)
}

/// A message for the program of a worker.
fn give(w: &Rc<World>, p: Packed) {
    w.web.later(move |cx, w| {
        let global = cx.global();
        arrive(cx, w, global, &p);
    });
}

fn arrive(cx: &mut Cx, w: &Rc<World>, to: lb_js::Object, p: &Packed) {
    let r = unpack(cx, w, p).map(|v| {
        let ports = cx.new_array(vec![]).into();
        let empty: Value = cx.string("").into();
        vec![
            ("data", v),
            ("origin", empty),
            ("lastEventId", empty),
            ("source", Value::NULL),
            ("ports", ports),
        ]
    });
    match r {
        Ok(f) => event::tell(cx, w, to, "MessageEvent", "message", f),
        Err(e) => event::report(cx, w, e),
    }
}

fn start(c: &mut Call) -> JsResult<lb_js::Object> {
    let text = c.str(0)?;
    let module = c.option_str(1, "type")?.as_deref() == Some("module");
    let name = c.option_str(1, "name")?.unwrap_or_default();
    let (url, same) = {
        let s = c.s();
        let url = s.resolve(&text);
        let same = url.as_ref().is_some_and(|u| {
            matches!(u.scheme(), "blob" | "data") || !s.apart && u.origin() == s.rights().origin()
        });
        (url, same)
    };
    let Some(url) = url else {
        return c.fail(
            "SyntaxError",
            &format!("The address '{text}' is not valid."),
        );
    };
    if !same {
        return c.fail(
            "SecurityError",
            &format!("Script at '{url}' cannot be accessed from this origin."),
        );
    }
    let object = c.build("Worker", Data::Plain)?;
    let number = c.w.workers.count.get() + 1;
    c.w.workers.count.set(number);
    if let Some(o) = c.cx.host_mut::<Obj>(object) {
        o.fields.push(("number", Value::number(number as f64)));
    }
    let hand = Hand {
        number,
        object: c.cx.global_handle(object),
        world: None,
        early: vec![],
    };
    let fits = c.w.workers.all.borrow().len() < MAX_WORKERS;
    c.w.workers.all.borrow_mut().push(hand);
    let f = Fetch {
        mode: Mode::SameOrigin,
        credentials: lb_net::Credentials::SameOrigin,
        ..c.s().request(url, Destination::Worker, None)
    };
    let sent = fits.then(|| {
        net::send(&c.w, f, move |cx, w, result| {
            let good = result.ok().filter(|(h, b)| {
                h.ok()
                    && (matches!(h.url.scheme(), "blob" | "data")
                        || mime::of(&h.headers, &b.0).is_script())
            });
            match good {
                Some((head, body)) => begin(w, number, &head, &body.0, &name, module),
                None => failed(cx, w, number, "Failed to load the script of the worker."),
            }
        })
    });
    if sent.flatten().is_none() {
        c.w.web
            .later(move |cx, w| failed(cx, w, number, "There are too many workers."));
    }
    Ok(object)
}

/// It could not start: whoever made it finds out, and it is not kept.
fn failed(cx: &mut Cx, w: &Rc<World>, number: u64, why: &str) {
    let object = tell_error(cx, w, number, why);
    w.workers.all.borrow_mut().retain(|h| h.number != number);
    drop(object);
}

fn tell_error(cx: &mut Cx, w: &Rc<World>, number: u64, why: &str) -> Option<Global> {
    let object = {
        let all = w.workers.all.borrow();
        let o = all.iter().find(|h| h.number == number)?.object.get();
        cx.global_handle(o)
    };
    let message = cx.string(why).into();
    let fields = vec![("message", message), ("error", Value::NULL)];
    event::tell(
        cx,
        w,
        object.get().as_object()?,
        "ErrorEvent",
        "error",
        fields,
    );
    Some(object)
}

fn begin(w: &Rc<World>, number: u64, head: &Head, body: &[u8], name: &str, module: bool) {
    let state = {
        let s = w.state.borrow();
        let view = View {
            visible: false,
            focused: false,
            ..s.view
        };
        // One written in its own address is of nobody: it does not get the rights of the page.
        let apart = s.apart || head.url.scheme() == "data";
        let id = if apart { next_number() } else { s.id };
        if apart {
            s.host.send(ToShell::Apart {
                document: id,
                of: s.id,
            });
        }
        let host = crate::frames::inside(w, &s);
        let mut n = State::new(host, id, head.clone(), &s.fonts, view, true);
        // The rules of whoever started it, besides those that come with it.
        let own = std::mem::replace(&mut n.policies, s.policies.clone());
        if matches!(head.url.scheme(), "http" | "https") {
            n.policies.0.extend(own.0);
        }
        n.apart = apart;
        n.writer = Some(s.rights().clone());
        n
    };
    let root = w.state.borrow().doc.root();
    let new = World::inside(state, Rc::downgrade(w), root);
    let early = {
        let mut all = w.workers.all.borrow_mut();
        let Some(h) = all.iter_mut().find(|h| h.number == number) else {
            return;
        };
        h.world = Some(new.clone());
        std::mem::take(&mut h.early)
    };
    new.web.worker.number.set(Some(number));
    new.start_scripts(None);
    let code = String::from_utf8_lossy(body);
    let code = code.trim_start_matches('\u{feff}');
    let shown = head.url.to_string();
    let name = name.to_string();
    new.run(|r| {
        if let Some(cx) = r.cx.as_mut() {
            let (global, name) = (cx.global(), cx.string(&name));
            cx.define_value(global, "name", name);
        }
        if module {
            r.run_module(root, code, &shown, true);
        } else {
            r.run_script(code, &shown);
        }
    });
    early.into_iter().for_each(|p| give(&new, p));
}

/// Changes a window that has just been made into what a worker has.
pub fn strip(cx: &mut Cx) -> JsResult<()> {
    cx.eval_script(GLOBAL, "", 1)?;
    let global = cx.global();
    cx.define_function(global, "postMessage", 1, |cx, a| {
        let Some(w) = super::core::world(cx) else {
            return Ok(Value::UNDEFINED);
        };
        let p = pack(cx, &w, a.get(0))?;
        if let (Some(up), Some(number)) = (w.outer(), w.web.worker.number.get()) {
            up.web.later(move |cx, w| {
                let all = w.workers.all.borrow();
                let object = all
                    .iter()
                    .find(|h| h.number == number)
                    .map(|h| h.object.get());
                drop(all);
                if let Some(o) = object.and_then(Value::as_object) {
                    arrive(cx, w, o, &p);
                }
            });
        }
        Ok(Value::UNDEFINED)
    });
    cx.define_function(global, "close", 0, |cx, _| {
        if let Some(w) = super::core::world(cx) {
            w.web.worker.closing.set(true);
        }
        Ok(Value::UNDEFINED)
    });
    cx.define_function(global, "importScripts", 0, |cx, a| {
        for i in 0..a.len() {
            let t = cx.to_rust_string(a.get(i))?;
            import(cx, &t)?;
        }
        Ok(Value::UNDEFINED)
    });
    Ok(())
}

fn import(cx: &mut Cx, text: &str) -> JsResult<()> {
    let Some(w) = super::core::world(cx) else {
        return Ok(());
    };
    let refuse = |cx: &mut Cx, name: &str| {
        let why = format!("The script at '{text}' failed to load.");
        Err(super::core::dom_error(cx, &w, name, &why))
    };
    let Some(url) = w.state.borrow().resolve(text) else {
        return refuse(cx, "SyntaxError");
    };
    let result = fetch_now(&w, url);
    cx.restart_time(super::TIME_LIMIT);
    match result {
        Some((head, body)) if head.ok() => {
            let code = String::from_utf8_lossy(&body.0).into_owned();
            cx.eval_script(
                code.trim_start_matches('\u{feff}'),
                &head.url.to_string(),
                1,
            )?;
            Ok(())
        }
        _ => refuse(cx, "NetworkError"),
    }
}

fn fetch_now(w: &Rc<World>, url: Url) -> Option<(Head, crate::wire::Blob)> {
    let (host, document, fetch) = {
        let s = w.state.borrow();
        let f = s.request(url, Destination::Script, None);
        if let Some(r) = s.of_this_process(&f) {
            return r.ok();
        }
        (s.host.clone(), s.id, f)
    };
    match host.ask(Question::Fetch { document, fetch }) {
        Answer::Fetched { result } => result.ok(),
        _ => None,
    }
}

/// An error that nobody has attended to in the program of a worker.
pub fn uncaught(w: &Rc<World>, text: &str) {
    if let (Some(up), Some(number)) = (w.outer(), w.web.worker.number.get()) {
        let text = text.to_string();
        up.web.later(move |cx, w| {
            tell_error(cx, w, number, &text);
        });
    }
}
