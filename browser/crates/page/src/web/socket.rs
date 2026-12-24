//! `WebSocket`: the main process has the connection, and here are only its messages.
use super::{
    core::{Call, Data, Table, class, members},
    event,
    net::{Net, net, net_mut},
};
use crate::{
    protocol::ToShell,
    state::next_number,
    wire::Blob,
    world::{Run, World},
};
use lb_js::{Cx, JsResult, Object, Value};
use lb_net::{Error, Url};
use std::{rc::Rc, sync::Arc};

pub struct Socket {
    id: u64,
    url: Url,
    /// Connecting, open, closing, closed.
    state: u8,
    protocol: String,
    buffered: usize,
    /// Binary messages arrive as `ArrayBuffer` and not as `Blob`.
    raw: bool,
}

fn socket(cx: &mut Cx, o: Object) -> Option<&mut Socket> {
    match net_mut(cx, o) {
        Some(Net::Socket(s)) => Some(s),
        _ => None,
    }
}

fn seen<R>(c: &mut Call, f: impl FnOnce(&Socket) -> R) -> JsResult<R> {
    match net(c.cx, c.me) {
        Some(Net::Socket(s)) => Ok(f(s)),
        _ => Err(c.cx.type_error("Illegal invocation")),
    }
}

fn start(c: &mut Call) -> JsResult<Object> {
    let t = c.str(0)?;
    let v = c.arg(1);
    let protocols = if v.is_undefined() {
        vec![]
    } else if v.is_object() {
        let mut all = vec![];
        for v in c.cx.list_from(v)? {
            all.push(c.cx.to_rust_string(v)?);
        }
        all
    } else {
        vec![c.str(1)?]
    };
    let mut url = c.s().resolve(&t);
    if let Some(u) = &mut url {
        match u.scheme() {
            "http" => u.set_protocol("ws"),
            "https" => u.set_protocol("wss"),
            _ => {}
        }
    }
    let Some(url) = url.filter(|u| matches!(u.scheme(), "ws" | "wss") && u.fragment().is_none())
    else {
        return c.fail("SyntaxError", &format!("The URL '{t}' is invalid."));
    };
    let bad = |(i, p): (usize, &String)| !lb_net::is_token(p) || protocols[..i].contains(p);
    if protocols.iter().enumerate().any(bad) {
        return c.fail("SyntaxError", "The subprotocols are invalid or repeated.");
    }
    let s = Socket {
        id: next_number(),
        url: url.clone(),
        state: 0,
        protocol: String::new(),
        buffered: 0,
        raw: false,
    };
    let id = s.id;
    let o = c.build("WebSocket", Data::Net(Net::Socket(Box::new(s))))?;
    let held = c.cx.global_handle(o);
    c.w.web.sockets.borrow_mut().insert(id, held);
    let s = c.s();
    s.host.send(ToShell::Socket {
        id,
        document: s.id,
        url,
        protocols,
    });
    drop(s);
    Ok(o)
}

fn send(c: &mut Call) -> JsResult<()> {
    let v = c.arg(0);
    let (text, data) = if let Some(Net::Blob { bytes, .. }) = net(c.cx, v) {
        (false, bytes.clone())
    } else if let Some(b) = c.cx.bytes(v) {
        (false, Arc::new(b.to_vec()))
    } else {
        (true, Arc::new(c.str(0)?.into_bytes()))
    };
    let me = c.me;
    let (id, state) = seen(c, |s| (s.id, s.state))?;
    if state == 0 {
        return c.fail("InvalidStateError", "Still in CONNECTING state.");
    }
    if let Some(s) = socket(c.cx, me) {
        s.buffered += data.len();
    }
    if state == 1 {
        let data = Blob(data);
        c.s().host.send(ToShell::Say { id, text, data });
    }
    Ok(())
}

fn close(c: &mut Call) -> JsResult<()> {
    let code = match c.arg(0) {
        v if v.is_undefined() => None,
        v => Some(c.cx.to_number(v)?),
    };
    if code.is_some_and(|c| c != 1000.0 && !(3000.0..5000.0).contains(&c)) {
        let m = "The code must be either 1000, or between 3000 and 4999.";
        return c.fail("InvalidAccessError", m);
    }
    let reason = c.opt_str(1)?.unwrap_or_default();
    if reason.len() > 123 {
        return c.fail("SyntaxError", "The reason is longer than 123 bytes.");
    }
    let me = c.me;
    let (id, state) = seen(c, |s| (s.id, s.state))?;
    if state >= 2 {
        return Ok(());
    }
    if let Some(s) = socket(c.cx, me) {
        s.state = 2;
    }
    c.s().host.send(ToShell::Hang {
        id,
        code: code.map(|c| c as u16),
        reason,
    });
    Ok(())
}

pub fn classes(t: &mut Table) {
    class!(t, "WebSocket", "EventTarget", |c| {
        new 1 { start(c)? }
        num "CONNECTING" = 0, "OPEN" = 1, "CLOSING" = 2, "CLOSED" = 3;
        on "open", "message", "error", "close";
        get "url" { seen(c, |s| s.url.to_string())? }
        get "readyState" { seen(c, |s| u32::from(s.state))? }
        get "bufferedAmount" { seen(c, |s| s.buffered)? }
        get "extensions" { "" }
        get "protocol" { seen(c, |s| s.protocol.clone())? }
        rw "binaryType" { seen(c, |s| if s.raw { "arraybuffer" } else { "blob" })? } {
            let t = c.str(0)?;
            let me = c.me;
            if let Some(s) = socket(c.cx, me) {
                match t.as_str() {
                    "arraybuffer" => s.raw = true,
                    "blob" => s.raw = false,
                    _ => {}
                }
            }
        }
        fun "send" 1 { send(c)?; }
        fun "close" 0 { close(c)?; }
    });
}

/// What the main process tells of a socket.
pub enum News {
    Connected(String),
    Message(bool, Blob),
    Sent(usize),
    Closed {
        code: u16,
        reason: String,
        clean: bool,
        error: Option<Error>,
    },
}

impl Run<'_> {
    pub fn socket_news(&mut self, id: u64, news: News) {
        let Some(cx) = &mut self.cx else { return };
        let w = self.w.clone();
        let o = w.web.sockets.borrow().get(&id).map(|g| g.get());
        let Some(o) = o.and_then(Value::as_object) else {
            return;
        };
        let Some(s) = socket(cx, o) else { return };
        match news {
            News::Connected(protocol) => {
                if s.state != 0 {
                    return;
                }
                s.state = 1;
                s.protocol = protocol;
                event::tell(cx, &w, o, "Event", "open", vec![]);
            }
            News::Sent(n) => s.buffered = s.buffered.saturating_sub(n),
            News::Message(text, data) => {
                let bytes = u32::try_from(data.0.len()).unwrap_or(u32::MAX);
                (w.state.borrow().host).send(ToShell::Taken { id, bytes });
                let (open, raw, origin) = (s.state == 1, s.raw, s.url.origin().to_string());
                if open {
                    self::message(cx, &w, o, text, raw, data, &origin);
                }
            }
            News::Closed {
                code,
                reason,
                clean,
                error,
            } => {
                s.state = 3;
                w.web.sockets.borrow_mut().remove(&id);
                if let Some(e) = error {
                    let s = socket(cx, o).map(|s| s.url.to_string());
                    let t = format!("No se pudo conectar con {}: {e:?}", s.unwrap_or_default());
                    w.state.borrow().console(3, &t);
                }
                if !clean {
                    event::tell(cx, &w, o, "Event", "error", vec![]);
                }
                let reason = cx.string(&reason).into();
                let fields = vec![
                    ("wasClean", Value::bool(clean)),
                    ("code", Value::int(i32::from(code))),
                    ("reason", reason),
                ];
                event::tell(cx, &w, o, "CloseEvent", "close", fields);
            }
        }
        event::settle(cx, &w);
    }
}

fn message(cx: &mut Cx, w: &Rc<World>, o: Object, text: bool, raw: bool, data: Blob, from: &str) {
    let v: JsResult = if text {
        Ok(cx.string(&String::from_utf8_lossy(&data.0)).into())
    } else if raw {
        Ok(cx.new_array_buffer(data.0.to_vec()).into())
    } else {
        let b = Net::Blob {
            bytes: data.0,
            kind: String::new(),
        };
        super::core::make(cx, w, "Blob", Data::Net(b)).map(Value::from)
    };
    match v {
        Ok(v) => {
            let from = cx.string(from).into();
            let fields = vec![("data", v), ("origin", from)];
            event::tell(cx, w, o, "MessageEvent", "message", fields);
        }
        Err(e) => event::report(cx, w, e),
    }
}
