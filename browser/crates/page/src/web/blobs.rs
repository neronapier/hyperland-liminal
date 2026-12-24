//! `blob:` addresses. What they lead to never leaves this process, and only those of the same origin can use them.
use crate::{state::State, wire::Blob, world::World};
use lb_net::{Head, Headers, Tainting, Url};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

struct Made {
    bytes: Arc<Vec<u8>>,
    kind: String,
    origin: String,
    /// The document that made it, that takes it away when it goes.
    by: usize,
}

thread_local! {
    static ALL: RefCell<HashMap<String, Made>> = RefCell::default();
}

/// Those without an origin do not share anything, not even among them.
fn holder(s: &State) -> String {
    if s.apart {
        format!("null {}", s.id)
    } else {
        s.origin_text()
    }
}

fn who(w: &World) -> usize {
    std::ptr::from_ref(w).addr()
}

/// `None` if there are no random numbers.
pub fn make(w: &World, bytes: Arc<Vec<u8>>, kind: String) -> Option<String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).ok()?;
    let id: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let (origin, shown) = {
        let s = w.state.borrow();
        (holder(&s), s.origin_text())
    };
    let (a, rest) = id.split_at(8);
    let (b, rest) = rest.split_at(4);
    let (c, rest) = rest.split_at(4);
    let (d, e) = rest.split_at(4);
    let url = format!("blob:{shown}/{a}-{b}-{c}-{d}-{e}");
    let made = Made {
        bytes,
        kind,
        origin,
        by: who(w),
    };
    ALL.with_borrow_mut(|all| all.insert(url.clone(), made));
    Some(url)
}

pub fn revoke(w: &World, url: &str) {
    let origin = holder(&w.state.borrow());
    ALL.with_borrow_mut(|all| {
        if all.get(url).is_some_and(|m| m.origin == origin) {
            all.remove(url);
        }
    });
}

pub fn forget(w: &World) {
    ALL.with_borrow_mut(|all| all.retain(|_, m| m.by != who(w)));
}

pub fn find(s: &State, url: &Url) -> Option<(Head, Blob)> {
    let key = url.without_fragment().to_string();
    let origin = holder(s);
    ALL.with_borrow(|all| {
        let m = all.get(&key).filter(|m| m.origin == origin)?;
        let mut headers = Headers::default();
        if !m.kind.is_empty() {
            headers.set("content-type", m.kind.clone());
        }
        headers.set("content-length", m.bytes.len().to_string());
        let head = Head {
            url: url.clone(),
            status: 200,
            status_text: "OK".into(),
            headers,
            tainting: Tainting::Basic,
            redirected: false,
            from_cache: false,
            security: None,
        };
        Some((head, Blob(m.bytes.clone())))
    })
}

/// The whole contents in the address, for whoever is outside of this process: a download, or another tab.
pub fn whole(s: &State, url: &Url) -> Option<Url> {
    let (head, body) = find(s, url)?;
    let kind = head.headers.get("content-type").unwrap_or_default();
    let kind = if kind.is_empty() {
        "application/octet-stream"
    } else {
        kind
    };
    let text = super::window::base64(&body.0);
    format!("data:{kind};base64,{text}").parse().ok()
}
