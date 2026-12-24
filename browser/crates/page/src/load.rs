//! From the bytes of a document to a page that has finished loading, with its scripts in the order the standard says.
use crate::{
    events::{Event, Target},
    protocol::ToShell,
    state::{Purpose, attribute, decode_text, has_attribute, tag},
    wire::Blob,
    world::Run,
};
use lb_dom::{Namespace, NodeId};
use lb_html::{Options, Parser, Step};
use lb_net::{Destination, Head, Url, csp::Inline, mime};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Debug, Default)]
pub enum Phase {
    /// There is nothing yet.
    #[default]
    Empty,
    Parsing,
    /// Everything is read. The scripts with `defer` and the modules run now.
    Deferred,
    /// `DOMContentLoaded` has gone out; images and other things are missing.
    Loading,
    Complete,
}

impl Phase {
    /// `document.readyState`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Empty | Self::Parsing => "loading",
            Self::Deferred | Self::Loading => "interactive",
            Self::Complete => "complete",
        }
    }
}

/// A script that has not run yet.
pub struct Script {
    /// `None`: it has not arrived. `Some(None)`: it will not.
    code: Option<Option<String>>,
    name: String,
    module: bool,
    /// It has an address: whoever listens finds out when it has run.
    external: bool,
}

#[derive(Default)]
pub struct Loader {
    pub phase: Phase,
    pub parser: Option<Parser>,
    bytes: Blob,
    scripts: HashMap<NodeId, Script>,
    /// The parser does not go on until this one has run.
    blocked: Option<NodeId>,
    deferred: VecDeque<NodeId>,
    /// Added by a script with `async = false`: among them, in order.
    ordered: VecDeque<NodeId>,
    /// In any order.
    free: Vec<NodeId>,
    /// `document.currentScript`.
    pub current: Option<NodeId>,
    progress: f32,
}

impl Loader {
    /// A script that `document.write` has written and that has to arrive before going on.
    pub fn block(&mut self, n: NodeId) {
        self.blocked = Some(n);
        if let Some(p) = &mut self.parser {
            p.script_waits();
        }
    }

    /// The nodes that are not in the document, perhaps, and are still needed.
    pub fn held(&self) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = self.scripts.keys().copied().collect();
        out.extend(self.parser.iter().flat_map(Parser::held));
        out.extend(self.current.iter().chain(&self.blocked));
        out.extend(self.deferred.iter().chain(&self.ordered).chain(&self.free));
        out
    }
}

/// What a document that is not HTML is seen as.
fn wrap(kind: &str, head: &Head, body: &[u8]) -> Option<String> {
    let e = lb_net::fetch::escape_html;
    let url = e(&head.url.to_string());
    let last = head
        .url
        .path()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    let name = e(&String::from_utf8_lossy(&lb_net::url::percent_decode(
        last.as_bytes(),
    )));
    if kind.starts_with("image/") {
        return Some(format!(
            "<!doctype html><meta name=color-scheme content=dark><title>{name}</title><style>html,body{{height:100%;margin:0;\
             background:#131316}}body{{display:flex}}img{{margin:auto;max-width:100%;max-height:100vh}}</style>\
             <img src=\"{url}\" alt=\"{name}\">"
        ));
    }
    let text = kind.starts_with("text/") && !matches!(kind, "text/html" | "text/xml")
        || matches!(
            kind,
            "application/json" | "application/javascript" | "application/x-javascript"
        )
        || kind.ends_with("+json");
    text.then(|| {
        let charset = head
            .headers
            .get("content-type")
            .and_then(mime::Mime::parse)
            .and_then(|m| m.charset);
        let text = decode_text(body, charset.as_deref(), "UTF-8");
        format!(
            "<!doctype html><meta name=color-scheme content=\"light dark\"><title>{name}</title>\
             <style>pre{{white-space:pre-wrap;overflow-wrap:break-word}}</style><pre>\n{}</pre>",
            e(&text)
        )
    })
}

impl Run<'_> {
    pub fn load(&mut self, head: &Head, body: Blob) {
        let kind = mime::of(&head.headers, &body.0);
        let (bytes, charset) = match wrap(&kind.essence, head, &body.0) {
            Some(t) => (Blob(t.into_bytes().into()), Some("utf-8".to_string())),
            None => (body, kind.charset),
        };
        let scripting = self.w.state.borrow().scripting;
        let mut l = self.w.loader.borrow_mut();
        l.parser = Some(parser(scripting, charset.as_deref(), &bytes.0));
        l.bytes = bytes;
        l.phase = Phase::Parsing;
    }

    /// Goes on until it has to wait for something.
    pub fn advance(&mut self) {
        loop {
            self.run_free();
            let phase = self.w.loader.borrow().phase;
            let more = match phase {
                Phase::Empty | Phase::Complete => false,
                Phase::Parsing => self.parse(),
                Phase::Deferred => self.next_deferred(),
                Phase::Loading => self.finish(),
            };
            if !more {
                break;
            }
        }
        self.tell_progress();
    }

    fn tell_progress(&mut self) {
        let s = self.w.state.borrow();
        let mut l = self.w.loader.borrow_mut();
        let left = s.pending.len() as f32;
        let now = match l.phase {
            Phase::Empty => 0.0,
            Phase::Complete => 1.0,
            _ => 0.4 + 0.5 / (1.0 + left / 4.0),
        };
        // It never goes back, and it is not told for nothing.
        if now >= l.progress + 0.02 || now == 1.0 && l.progress < 1.0 {
            l.progress = now;
            s.host.send(ToShell::Progress { value: now });
        }
    }

    fn sheets_loading(&mut self) -> bool {
        let mut s = self.w.state.borrow_mut();
        s.sync();
        s.sheets_loading()
    }

    fn arrived(&self, n: NodeId) -> bool {
        self.w
            .loader
            .borrow()
            .scripts
            .get(&n)
            .is_none_or(|s| s.code.is_some())
    }

    /// One step of the parser. `false` if it has to wait.
    fn parse(&mut self) -> bool {
        let blocked = self.w.loader.borrow().blocked;
        if let Some(n) = blocked {
            if !self.arrived(n) || self.sheets_loading() {
                return false;
            }
            {
                let mut l = self.w.loader.borrow_mut();
                l.blocked = None;
                if let Some(p) = &mut l.parser {
                    p.script_ready();
                }
            }
            self.execute(n);
            return true;
        }
        let step = {
            let mut l = self.w.loader.borrow_mut();
            let Some(p) = &mut l.parser else { return false };
            p.run(&mut self.w.state.borrow_mut().doc)
        };
        if let Some(cx) = &mut self.cx {
            crate::web::change::upgrade_all(cx, &self.w);
        }
        match step {
            Step::Script(n) => {
                if self.prepare(n, true) {
                    let mut l = self.w.loader.borrow_mut();
                    l.blocked = Some(n);
                    if let Some(p) = &mut l.parser {
                        p.script_waits();
                    }
                }
                true
            }
            Step::NeedInput => false,
            Step::Finished => {
                let again = {
                    let mut l = self.w.loader.borrow_mut();
                    let better = l.parser.as_ref().and_then(Parser::better_encoding);
                    let mut s = self.w.state.borrow_mut();
                    s.encoding = l.parser.as_ref().map_or("UTF-8", Parser::encoding);
                    // Only if nobody has seen the first attempt.
                    match better.filter(|_| self.cx.is_none()) {
                        Some(e) => {
                            s.doc = lb_dom::Document::new();
                            l.parser = Some(parser(s.scripting, Some(e), &l.bytes.0));
                            true
                        }
                        None => {
                            l.parser = None;
                            l.bytes = Blob::default();
                            false
                        }
                    }
                };
                if !again {
                    self.set_phase(Phase::Deferred);
                }
                true
            }
        }
    }

    fn set_phase(&mut self, p: Phase) {
        let before = std::mem::replace(&mut self.w.loader.borrow_mut().phase, p);
        if before.name() != p.name() {
            match p {
                Phase::Complete => self.w.web.step(3),
                _ if self.w.web.steps.get()[0] == 0.0 => self.w.web.step(0),
                _ => {}
            }
            self.fire(Target::Document, Event::plain("readystatechange"));
        }
    }

    fn next_deferred(&mut self) -> bool {
        if self.w.web.modules.borrow().is_busy() {
            return false;
        }
        let next = self.w.loader.borrow().deferred.front().copied();
        match next {
            Some(n) => {
                if !self.arrived(n) || self.sheets_loading() {
                    return false;
                }
                self.w.loader.borrow_mut().deferred.pop_front();
                self.execute(n);
            }
            None => {
                self.w.loader.borrow_mut().phase = Phase::Loading;
                self.w.web.step(1);
                self.fire(Target::Document, Event::bubbling("DOMContentLoaded"));
                self.w.web.step(2);
                let mut s = self.w.state.borrow_mut();
                if s.scroll.page == lb_gfx::Point::default()
                    && let Some(f) = s.url.fragment().map(str::to_string)
                {
                    s.aim = Some(f);
                }
            }
        }
        true
    }

    fn finish(&mut self) -> bool {
        {
            self.w.sync_frames();
            // Images of the styles are only asked for once these are known.
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let l = self.w.loader.borrow();
            if s.is_loading()
                || self.w.frames_loading()
                || self.w.web.modules.borrow().is_busy()
                || !l.free.is_empty()
                || !l.ordered.is_empty()
            {
                return false;
            }
        }
        self.set_phase(Phase::Complete);
        self.fire(Target::Window, Event::plain("load"));
        self.fire(Target::Window, Event::plain("pageshow"));
        let mut s = self.w.state.borrow_mut();
        if s.icon.is_none()
            && matches!(s.url.scheme(), "http" | "https")
            && let Ok(u) = s.url.join("/favicon.ico")
        {
            s.ask_icon(u);
        }
        true
    }

    /// Those that wait for nobody.
    fn run_free(&mut self) {
        loop {
            let next = {
                let mut l = self.w.loader.borrow_mut();
                let ready =
                    |l: &Loader, n: &NodeId| l.scripts.get(n).is_none_or(|s| s.code.is_some());
                if let Some(i) = l.free.iter().position(|n| ready(&l, n)) {
                    Some(l.free.remove(i))
                } else if l.ordered.front().is_some_and(|n| ready(&l, n)) {
                    l.ordered.pop_front()
                } else {
                    None
                }
            };
            let Some(n) = next else { return };
            self.execute(n);
        }
    }

    /// Reads a `<script>`: runs it, or asks for it and puts it in its queue. `true` if the parser has to wait for it.
    pub fn prepare(&mut self, n: NodeId, from_parser: bool) -> bool {
        if self.cx.is_none() {
            return false;
        }
        let mut s = self.w.state.borrow_mut();
        let Some(e) = s.doc.element(n) else {
            return false;
        };
        if s.doc.script_started(n)
            || e.namespace != Namespace::Html && e.namespace != Namespace::Svg
        {
            return false;
        }
        let kind = e.attribute("type").map(|t| t.trim().to_ascii_lowercase());
        let module = match kind.as_deref() {
            None => {
                let l = e
                    .attribute("language")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                (l.is_empty() || l.starts_with("javascript")).then_some(false)
            }
            Some("module") => Some(true),
            Some("importmap") => {
                let text = s.doc.text(n);
                s.doc.set_script_started(n, true);
                drop(s);
                if let Some(cx) = &mut self.cx {
                    crate::web::modules::set_map(cx, &self.w, &text);
                }
                return false;
            }
            Some(t) if t.is_empty() || mime::Mime::parse(t).is_some_and(|m| m.is_script()) => {
                Some(false)
            }
            Some(_) => None,
        };
        let Some(module) = module else { return false };
        if !module && e.attribute("nomodule").is_some() {
            return false;
        }
        let src = e.attribute("src").map(str::to_string);
        let is_async = e.attribute("async").is_some();
        let defer = e.attribute("defer").is_some();
        let text = s.doc.text(n);
        if src.is_none() && text.is_empty() {
            return false;
        }
        s.doc.set_script_started(n, true);
        let name = s.url.to_string();
        let Some(src) = src else {
            let nonce = attribute(&s.doc, n, "nonce")
                .unwrap_or_default()
                .to_string();
            if !s.policies.allows_inline(Inline::Script, &nonce, &text) {
                s.console(
                    3,
                    "La política de seguridad de la página no permite este script.",
                );
                return false;
            }
            drop(s);
            let script = Script {
                code: Some(Some(text)),
                name,
                module,
                external: false,
            };
            self.w.loader.borrow_mut().scripts.insert(n, script);
            if module {
                self.queue(n, from_parser, is_async);
                return false;
            }
            // It may ask for styles that are still on their way.
            if from_parser && self.sheets_loading() {
                return true;
            }
            self.execute(n);
            return false;
        };
        let url = s.resolve(src.trim()).filter(|_| !src.trim().is_empty());
        let (asked, name) = match url {
            Some(u) => {
                let name = u.to_string();
                let kind = if from_parser {
                    Destination::Script
                } else {
                    Destination::AddedScript
                };
                let mut f = s.request(u, kind, Some(n));
                if module {
                    f.mode = lb_net::Mode::Cors;
                    if !has_attribute(&s.doc, n, "crossorigin") {
                        f.credentials = lb_net::Credentials::SameOrigin;
                    }
                }
                (s.fetch(f, Purpose::Script { node: n }).is_some(), name)
            }
            None => (false, src),
        };
        drop(s);
        let script = Script {
            code: (!asked).then_some(None),
            name,
            module,
            external: true,
        };
        self.w.loader.borrow_mut().scripts.insert(n, script);
        if from_parser && !module && !is_async && !defer {
            return true;
        }
        self.queue(n, from_parser, is_async);
        false
    }

    fn queue(&mut self, n: NodeId, from_parser: bool, is_async: bool) {
        let forced = self.w.web.in_order.borrow().contains(&n);
        let mut l = self.w.loader.borrow_mut();
        if is_async || (!from_parser && !forced) {
            l.free.push(n);
        } else if from_parser {
            l.deferred.push_back(n);
        } else {
            l.ordered.push_back(n);
        }
    }

    pub fn script_arrived(&mut self, n: NodeId, result: Option<(&Head, &[u8])>) {
        let page = self.w.state.borrow().encoding;
        let code = result
            .filter(|(h, _)| h.ok() || h.status == 0 || h.url.scheme() == "file")
            .map(|(h, b)| {
                let charset = h
                    .headers
                    .get("content-type")
                    .and_then(mime::Mime::parse)
                    .and_then(|m| m.charset);
                decode_text(b, charset.as_deref(), page)
            });
        if let Some(s) = self.w.loader.borrow_mut().scripts.get_mut(&n) {
            s.code = Some(code);
        }
    }

    fn execute(&mut self, n: NodeId) {
        let Some(script) = self.w.loader.borrow_mut().scripts.remove(&n) else {
            return;
        };
        let Some(Some(code)) = script.code else {
            self.fire(Target::Node(n), Event::plain("error"));
            return;
        };
        let nonce = attribute(&self.w.state.borrow().doc, n, "nonce").map(str::to_string);
        if let Some(nonce) = nonce.filter(|n| !n.is_empty()) {
            let mut m = self.w.web.modules.borrow_mut();
            m.nonces.insert(script.name.clone(), nonce);
        }
        if script.module {
            self.run_module(n, &code, &script.name, script.external);
            return;
        }
        let before = self.w.loader.borrow_mut().current.replace(n);
        self.run_script(&code, &script.name);
        self.w.loader.borrow_mut().current = before;
        if script.external {
            self.fire(Target::Node(n), Event::plain("load"));
        }
    }

    /// An answer to what was asked for.
    pub fn arrived_reply(&mut self, id: u64, result: Result<(Head, Blob), lb_net::Error>) {
        let Some(purpose) = self.w.state.borrow_mut().pending.remove(&id) else {
            return;
        };
        let good = result.as_ref().ok().map(|(h, b)| (h, b.0.as_slice()));
        match purpose {
            Purpose::Sheet { key } => {
                let (ok, nodes) = {
                    let mut s = self.w.state.borrow_mut();
                    (s.sheet_arrived(&key, good), s.links_to(&key))
                };
                for n in nodes {
                    self.fire(
                        Target::Node(n),
                        Event::plain(if ok { "load" } else { "error" }),
                    );
                }
            }
            Purpose::Image { key } => {
                let (ok, nodes) = {
                    let mut s = self.w.state.borrow_mut();
                    let ok = s.image_arrived(&key, good);
                    let nodes: Vec<NodeId> = s
                        .shown
                        .of_node
                        .iter()
                        .filter(|(n, (k, _))| {
                            *k == key && s.doc.is_alive(**n) && tag(&s.doc, **n) != "video"
                        })
                        .map(|(n, _)| *n)
                        .collect();
                    (ok, nodes)
                };
                for n in nodes {
                    self.fire(
                        Target::Node(n),
                        Event::plain(if ok { "load" } else { "error" }),
                    );
                }
                self.image_waits(&key, ok);
            }
            Purpose::Font { info, rest } => {
                self.w.state.borrow_mut().font_arrived(
                    info,
                    rest,
                    good.filter(|(h, _)| h.ok()).map(|g| g.1),
                );
            }
            Purpose::Script { node } => self.script_arrived(node, good),
            Purpose::Frame { node, key } => self.w.frame_arrived(id, node, &key, result),
            Purpose::Preload { node } => {
                let ok = good.is_some_and(|(h, _)| {
                    h.ok() || h.tainting == lb_net::Tainting::Opaque || h.url.scheme() != "http"
                });
                self.link_told(node, ok);
            }
            Purpose::Icon => self.w.state.borrow_mut().icon_arrived(good),
            Purpose::Script2 { ticket } => self.ticket_arrived(ticket, result),
        }
    }

    fn link_told(&mut self, n: NodeId, ok: bool) {
        self.fire(
            Target::Node(n),
            Event::plain(if ok { "load" } else { "error" }),
        );
    }

    /// The `<link>` whose sheet was already here.
    pub fn tell_links(&mut self) {
        let ready = std::mem::take(&mut self.w.state.borrow_mut().links_ready);
        for (n, ok) in ready {
            if self.w.state.borrow().doc.is_alive(n) {
                self.link_told(n, ok);
            }
        }
    }

    pub fn refresh_due(&mut self) -> Option<Url> {
        let mut s = self.w.state.borrow_mut();
        let (at, _) = s.refresh.as_ref()?;
        (*at <= std::time::Instant::now())
            .then(|| s.refresh.take())?
            .map(|r| r.1)
    }
}

fn parser(scripting: bool, charset: Option<&str>, bytes: &[u8]) -> Parser {
    let mut p = Parser::new(
        Options {
            scripting,
            shadow_roots: true,
            ..Options::default()
        },
        charset,
    );
    p.push(bytes);
    p.end();
    p
}
