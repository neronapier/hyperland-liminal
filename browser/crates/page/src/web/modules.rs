//! Modules: each one is asked for once, and a script runs when all that it needs has arrived.
use super::{event, net::send};
use crate::{
    events::{Event, Target},
    protocol::Fetch,
    world::{Run, World},
};
use lb_dom::NodeId;
use lb_js::{Cx, DynamicImport, Error, Global, JsResult, ModuleId, ModuleRequest, Value};
use lb_net::{Credentials, Destination, Mode, Url, mime};
use std::{collections::HashMap, rc::Rc};

/// Of a page. With more, it is not a program: it is an attack.
const MAX_MODULES: usize = 3000;

enum Module {
    Loading,
    /// Why; without a value, it could not be brought.
    Failed(Option<Global>),
    /// With the names of those it asks for, in order.
    Ready {
        id: ModuleId,
        needs: Vec<String>,
        tied: bool,
    },
}

enum Want {
    Script { node: NodeId, external: bool },
    Import(DynamicImport),
}

#[derive(Default)]
pub struct Modules {
    all: HashMap<String, Module>,
    waiting: Vec<(String, Want)>,
    /// `<script type="importmap">`: from what is written to where it is.
    map: Vec<(String, String)>,
    inline: usize,
    /// `nonce` of the scripts that had it, by their address: those that they ask for are allowed by it too.
    pub nonces: HashMap<String, String>,
}

impl Modules {
    /// Whether some `<script type="module">` is still to run.
    pub fn is_busy(&self) -> bool {
        self.waiting
            .iter()
            .any(|w| matches!(w.1, Want::Script { .. }))
    }
    pub fn held(&self) -> Vec<NodeId> {
        self.waiting
            .iter()
            .filter_map(|w| {
                if let Want::Script { node, .. } = w.1 {
                    Some(node)
                } else {
                    None
                }
            })
            .collect()
    }
}

pub fn set_map(cx: &mut Cx, w: &Rc<World>, text: &str) {
    let r = (|| -> JsResult<Vec<(String, String)>> {
        let v = cx.parse_json(text)?;
        let v = super::core::option(cx, v, "imports")?;
        let Some(o) = v.as_object() else {
            return Ok(vec![]);
        };
        let mut out = vec![];
        for k in cx.own_keys(o)? {
            let to = cx.get(o, k)?;
            if to.as_string().is_some() {
                let k = cx.key_value(k);
                out.push((cx.to_rust_string(k)?, cx.to_rust_string(to)?));
            }
        }
        // The longest beginning wins.
        out.sort_by_key(|e| std::cmp::Reverse(e.0.len()));
        Ok(out)
    })();
    match r {
        Ok(m) => w.web.modules.borrow_mut().map.extend(m),
        Err(e) => event::report(cx, w, e),
    }
}

/// Where a module is, seen from the one that asks for it.
pub fn resolve(w: &World, spec: &str, from: &str) -> Option<Url> {
    let s = w.state.borrow();
    let base = from.parse::<Url>().ok();
    let base = base
        .as_ref()
        .filter(|b| b.scheme() != "data")
        .unwrap_or(&s.url);
    let near = spec.starts_with('/') || spec.starts_with("./") || spec.starts_with("../");
    let own = if near {
        base.join(spec).ok()
    } else {
        spec.parse::<Url>().ok()
    };
    let shown = own.as_ref().map(ToString::to_string);
    let m = w.web.modules.borrow();
    for (k, to) in &m.map {
        // The keys that are addresses are compared as such.
        let key = if k.starts_with(['/', '.']) {
            s.resolve(k).map_or_else(|| k.clone(), |u| u.to_string())
        } else {
            k.clone()
        };
        for have in [Some(spec), shown.as_deref()].into_iter().flatten() {
            if have == key {
                return s.resolve(to);
            }
            if key.ends_with('/')
                && let Some(rest) = have.strip_prefix(&key)
            {
                return s.resolve(to)?.join(rest).ok();
            }
        }
    }
    own
}

fn is_json(r: &ModuleRequest) -> bool {
    r.attributes.iter().any(|(k, v)| k == "type" && v == "json")
}

/// Asks for one if nobody has yet. Gives the name it is kept under.
fn ask(w: &Rc<World>, r: &ModuleRequest, from: &str, kind: Destination) -> Option<String> {
    let url = resolve(w, &r.specifier, from)?;
    let json = is_json(r);
    let key = format!("{}{url}", if json { "json " } else { "" });
    let nonce = {
        let mut m = w.web.modules.borrow_mut();
        if m.all.contains_key(&key) {
            return Some(key);
        }
        if m.all.len() >= MAX_MODULES {
            return None;
        }
        m.all.insert(key.clone(), Module::Loading);
        let nonce = m.nonces.get(from).cloned().unwrap_or_default();
        if !nonce.is_empty() {
            m.nonces.insert(url.to_string(), nonce.clone());
        }
        nonce
    };
    let f = Fetch {
        mode: Mode::Cors,
        credentials: Credentials::SameOrigin,
        nonce,
        ..w.state.borrow().request(url, kind, None)
    };
    let name = key.clone();
    let sent = send(w, f, move |cx, w, result| {
        let text = match &result {
            Ok((h, b)) if h.ok() || h.status == 0 || h.url.scheme() == "file" => {
                let kind = mime::of(&h.headers, &b.0);
                let good = h.url.scheme() == "file"
                    || if json {
                        kind.essence.contains("json")
                    } else {
                        kind.is_script()
                    };
                good.then(|| {
                    (
                        String::from_utf8_lossy(&b.0).into_owned(),
                        h.url.to_string(),
                    )
                })
            }
            _ => None,
        };
        match text {
            Some((t, url)) => arrived(cx, w, &name, &t, &url, json, kind),
            None => {
                let why = match &result {
                    Ok((h, b)) => {
                        format!("{} {}", h.status, mime::of(&h.headers, &b.0).essence)
                    }
                    Err(e) => format!("{e:?}"),
                };
                w.state
                    .borrow()
                    .console(3, &format!("No se pudo traer el módulo {name}: {why}"));
                w.web
                    .modules
                    .borrow_mut()
                    .all
                    .insert(name, Module::Failed(None));
            }
        }
        go_on(cx, w);
    });
    if sent.is_none() {
        w.web
            .modules
            .borrow_mut()
            .all
            .insert(key.clone(), Module::Failed(None));
    }
    Some(key)
}

fn arrived(
    cx: &mut Cx,
    w: &Rc<World>,
    key: &str,
    text: &str,
    url: &str,
    json: bool,
    kind: Destination,
) {
    let made = if json {
        cx.parse_json(text)
            .map(|v| cx.new_value_module(url, &[("default", v)]))
    } else {
        cx.compile_module(text, url)
    };
    let m = match made {
        Ok(id) => {
            let mut needs = vec![];
            let mut bad = None;
            for r in cx.module_requests(id) {
                match ask(w, &r, url, kind) {
                    Some(k) => needs.push(k),
                    None => {
                        bad = Some(cx.type_error(format!(
                            "Failed to resolve module specifier '{}'",
                            r.specifier
                        )));
                        break;
                    }
                }
            }
            match bad {
                Some(e) => failed(cx, e),
                None => Module::Ready {
                    id,
                    needs,
                    tied: false,
                },
            }
        }
        Err(e) => failed(cx, e),
    };
    w.web.modules.borrow_mut().all.insert(key.into(), m);
}

fn failed(cx: &mut Cx, e: Error) -> Module {
    Module::Failed(match e {
        Error::Throw(v) => Some(cx.global_handle(v)),
        Error::Fatal(_) => None,
    })
}

pub fn start(cx: &mut Cx, w: &Rc<World>, node: NodeId, code: &str, name: &str, external: bool) {
    let key = if external {
        name.to_string()
    } else {
        let mut m = w.web.modules.borrow_mut();
        m.inline += 1;
        format!("inline {}", m.inline)
    };
    let known = w.web.modules.borrow().all.contains_key(&key);
    if !known {
        w.web
            .modules
            .borrow_mut()
            .all
            .insert(key.clone(), Module::Loading);
        arrived(cx, w, &key, code, name, false, Destination::Script);
    }
    w.web
        .modules
        .borrow_mut()
        .waiting
        .push((key, Want::Script { node, external }));
    go_on(cx, w);
}

pub fn import(cx: &mut Cx, w: &Rc<World>, import: DynamicImport) {
    match ask(
        w,
        &import.request,
        &import.referrer,
        Destination::AddedScript,
    ) {
        Some(key) => {
            w.web
                .modules
                .borrow_mut()
                .waiting
                .push((key, Want::Import(import)));
            // Not inside of the one that is asking.
            w.web.later(go_on);
        }
        None => {
            let e = cx.type_error(format!(
                "Failed to resolve module specifier '{}'",
                import.request.specifier
            ));
            cx.finish_import(&import, Err(e));
        }
    }
}

enum Graph {
    Waits,
    Failed(Option<Value>),
    Whole(ModuleId),
}

/// Looks at everything that a module needs, and ties it if it is all there.
fn look(cx: &mut Cx, w: &Rc<World>, key: &str) -> Graph {
    let mut m = w.web.modules.borrow_mut();
    let mut seen: Vec<String> = vec![key.into()];
    let mut known: std::collections::HashSet<String> = seen.iter().cloned().collect();
    let mut i = 0;
    let mut waits = false;
    while i < seen.len() {
        match m.all.get(&seen[i]) {
            Some(Module::Ready {
                needs, tied: false, ..
            }) => {
                for n in needs {
                    if known.insert(n.clone()) {
                        seen.push(n.clone());
                    }
                }
            }
            Some(Module::Ready { .. }) => {}
            Some(Module::Loading) => waits = true,
            Some(Module::Failed(e)) => return Graph::Failed(e.as_ref().map(Global::get)),
            None => return Graph::Failed(None),
        }
        i += 1;
    }
    if waits {
        return Graph::Waits;
    }
    let ids: HashMap<String, ModuleId> = seen
        .iter()
        .filter_map(|k| {
            if let Some(Module::Ready { id, .. }) = m.all.get(k) {
                Some((k.clone(), *id))
            } else {
                None
            }
        })
        .collect();
    for k in &seen {
        if let Some(Module::Ready { id, needs, tied }) = m.all.get_mut(k)
            && !std::mem::replace(tied, true)
        {
            for (i, n) in needs.iter().enumerate() {
                if let Some(to) = ids.get(n) {
                    cx.link_module(*id, i, *to);
                }
            }
        }
    }
    match ids.get(key) {
        Some(id) => Graph::Whole(*id),
        None => Graph::Failed(None),
    }
}

/// Runs those that were waiting and already have everything.
fn go_on(cx: &mut Cx, w: &Rc<World>) {
    loop {
        let keys: Vec<String> = w
            .web
            .modules
            .borrow()
            .waiting
            .iter()
            .map(|x| x.0.clone())
            .collect();
        let next = keys
            .iter()
            .enumerate()
            .find_map(|(i, k)| match look(cx, w, k) {
                Graph::Waits => None,
                g => Some((i, g)),
            });
        let Some((i, g)) = next else { return };
        let (_, want) = w.web.modules.borrow_mut().waiting.remove(i);
        finish(cx, w, want, g);
        event::settle(cx, w);
    }
}

fn finish(cx: &mut Cx, w: &Rc<World>, want: Want, g: Graph) {
    let fire = |cx: &mut Cx, node, name| {
        Run {
            w: w.clone(),
            cx: Some(cx),
        }
        .fire(Target::Node(node), Event::plain(name));
    };
    match (want, g) {
        (Want::Import(i), Graph::Whole(id)) => cx.finish_import(&i, Ok(id)),
        (Want::Import(i), g) => {
            let e = match g {
                Graph::Failed(Some(v)) => Error::Throw(v),
                _ => cx.type_error(format!(
                    "Failed to fetch dynamically imported module: {}",
                    i.request.specifier
                )),
            };
            cx.finish_import(&i, Err(e));
        }
        (Want::Script { node, external }, Graph::Whole(id)) => {
            let depth = w.web.depth.get();
            w.web.depth.set(depth + 1);
            // An error inside is that of its promise, that nobody listens to, and is told as such.
            let r = cx.evaluate_module(id);
            w.web.depth.set(depth);
            if let Err(e) = r {
                event::report(cx, w, e);
            }
            if external {
                fire(cx, node, "load");
            }
        }
        (Want::Script { node, .. }, g) => match g {
            Graph::Failed(Some(v)) => event::report(cx, w, Error::Throw(v)),
            _ => fire(cx, node, "error"),
        },
    }
}
