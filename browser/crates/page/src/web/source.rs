//! `EventSource`: a server that tells things for as long as the page listens.
use super::{
    core::{Call, Table, class, members},
    event::{self},
    feed::{self, Came, Next, SharedTap},
    net::{Net, net, net_mut},
};
use crate::{protocol::Fetch, world::World};
use lb_js::{Cx, Error, Global, JsResult, Object, Value};
use lb_net::{CacheMode, Credentials, Destination, Mode, Url, mime::Mime};
use std::{rc::Rc, time::Duration};

/// One message, or one line, bigger than this is not a message.
const MAX: usize = 16 << 20;
/// Between one try and the next, whatever the server says.
const LEAST: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(300);

pub struct Source {
    url: Url,
    all: bool,
    state: u8,
    ticket: Option<u64>,
    tap: Option<SharedTap>,
    reader: Reader,
    failures: u32,
}

impl Source {
    pub fn size(&self) -> usize {
        self.reader.line.len() + self.reader.data.len()
    }
}

#[derive(Debug, PartialEq)]
struct Told {
    name: String,
    data: String,
}

/// Reads the lines of a server. A line may end in any of three ways, and come cut anywhere.
struct Reader {
    line: Vec<u8>,
    data: String,
    name: String,
    id: String,
    last_id: String,
    retry: Duration,
    after_cr: bool,
    begun: bool,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            line: vec![],
            data: String::new(),
            name: String::new(),
            id: String::new(),
            last_id: String::new(),
            retry: Duration::from_secs(3),
            after_cr: false,
            begun: false,
        }
    }
}

impl Reader {
    /// For another connection: only what the server said about itself stays.
    fn again(&mut self) {
        *self = Self {
            id: self.last_id.clone(),
            last_id: std::mem::take(&mut self.last_id),
            retry: self.retry,
            ..Self::default()
        };
    }

    /// `false`: too much for a message.
    fn read(&mut self, mut bytes: &[u8], out: &mut Vec<Told>) -> bool {
        while !bytes.is_empty() {
            if std::mem::take(&mut self.after_cr)
                && let Some(rest) = bytes.strip_prefix(b"\n")
            {
                bytes = rest;
                continue;
            }
            let at = bytes.iter().position(|b| matches!(b, b'\r' | b'\n'));
            let n = at.unwrap_or(bytes.len());
            if self.line.len() + self.data.len() + n > MAX {
                return false;
            }
            self.line.extend_from_slice(&bytes[..n]);
            let Some(at) = at else { return true };
            self.after_cr = bytes[at] == b'\r';
            bytes = &bytes[at + 1..];
            let line = std::mem::take(&mut self.line);
            let first = !std::mem::replace(&mut self.begun, true);
            let line = match line.strip_prefix(b"\xEF\xBB\xBF") {
                Some(l) if first => l,
                _ => &line,
            };
            out.extend(self.line(&String::from_utf8_lossy(line)));
        }
        true
    }

    fn line(&mut self, line: &str) -> Option<Told> {
        if line.is_empty() {
            self.last_id.clone_from(&self.id);
            let name = std::mem::take(&mut self.name);
            let mut data = std::mem::take(&mut self.data);
            // Each line of data brought its end.
            data.pop()?;
            let name = if name.is_empty() {
                "message".into()
            } else {
                name
            };
            return Some(Told { name, data });
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.name = value.into(),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
            }
            "id" if !value.contains('\0') => self.id = value.into(),
            "retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                let ms = value.parse().unwrap_or(u64::MAX);
                self.retry = Duration::from_millis(ms).clamp(LEAST, MOST);
            }
            _ => {}
        }
        None
    }
}

fn source(cx: &mut Cx, o: Object) -> Option<&mut Source> {
    match net_mut(cx, o) {
        Some(Net::Source(s)) => Some(s),
        _ => None,
    }
}

fn connect(cx: &mut Cx, w: &Rc<World>, o: Object) {
    let Some(s) = source(cx, o).filter(|s| s.state != 2) else {
        return;
    };
    s.state = 0;
    s.reader.again();
    let mut f = Fetch {
        mode: Mode::Cors,
        credentials: if s.all {
            Credentials::Include
        } else {
            Credentials::SameOrigin
        },
        cache: CacheMode::NoStore,
        ..w.state
            .borrow()
            .request(s.url.clone(), Destination::Empty, None)
    };
    f.headers.set("accept", "text/event-stream");
    if !s.reader.last_id.is_empty() && lb_net::is_header_value(&s.reader.last_id) {
        f.headers.set("last-event-id", s.reader.last_id.clone());
    }
    let me = cx.global_handle(o);
    let ticket = feed::send(w, f, move |cx, w, r| {
        let Some(o) = me.get().as_object() else {
            return;
        };
        let Some(s) = source(cx, o).filter(|s| s.state == 0) else {
            return;
        };
        s.ticket = None;
        let (head, came) = match r {
            Ok(r) => r,
            // Forbidden, or without network: it is told, and only the second is worth another try.
            Err(lb_net::Error::Blocked(_)) => return fail(cx, w, o),
            Err(_) => return retry(cx, w, o),
        };
        let good = head.status == 200
            && (head.headers.get("content-type"))
                .and_then(Mime::parse)
                .is_some_and(|m| m.essence == "text/event-stream");
        if !good {
            (w.state.borrow()).console(3, &format!("{} no envía sucesos.", head.url));
            return fail(cx, w, o);
        }
        let tap = Came::tap(came);
        s.state = 1;
        s.failures = 0;
        s.tap = Some(tap.clone());
        event::tell(cx, w, o, "Event", "open", vec![]);
        listen(cx, w, me, tap, Rc::from(head.url.origin().to_string()));
    });
    if let Some(s) = source(cx, o) {
        s.ticket = ticket;
    }
    if ticket.is_none() {
        fail(cx, w, o);
    }
}

fn listen(cx: &mut Cx, w: &Rc<World>, me: Global, tap: SharedTap, origin: Rc<str>) {
    let Some(o) = me.get().as_object() else {
        return;
    };
    loop {
        let open = |cx: &mut Cx| source(cx, o).is_some_and(|s| s.state == 1);
        if !open(cx) {
            return;
        }
        match feed::next(w, &tap) {
            Next::Wait => {
                let again = tap.clone();
                return feed::wait(&tap, move |cx, w| listen(cx, w, me, again, origin));
            }
            Next::End(_) => return retry(cx, w, o),
            Next::Data(d) => {
                let mut all = vec![];
                let Some(s) = source(cx, o) else { return };
                let fits = s.reader.read(&d, &mut all);
                let id = s.reader.last_id.clone();
                for t in all {
                    if !open(cx) {
                        return;
                    }
                    let fields = vec![
                        ("data", cx.string(&t.data).into()),
                        ("origin", cx.string(&origin).into()),
                        ("lastEventId", cx.string(&id).into()),
                    ];
                    event::tell(cx, w, o, "MessageEvent", &t.name, fields);
                    event::settle(cx, w);
                }
                if !fits {
                    return fail(cx, w, o);
                }
            }
        }
    }
}

/// It will not be tried again.
fn fail(cx: &mut Cx, w: &Rc<World>, o: Object) {
    close(cx, w, o);
    event::tell(cx, w, o, "Event", "error", vec![]);
}

fn retry(cx: &mut Cx, w: &Rc<World>, o: Object) {
    let Some(s) = source(cx, o).filter(|s| s.state != 2) else {
        return;
    };
    s.state = 0;
    s.tap = None;
    let after = (s.reader.retry * 2u32.pow(s.failures.min(6))).min(MOST);
    s.failures += 1;
    let me = cx.global_handle(o);
    let f = cx.new_closure("", 0, move |cx, _| {
        if let (Some(o), Some(w)) = (me.get().as_object(), super::core::world(cx)) {
            connect(cx, &w, o);
        }
        Ok(Value::UNDEFINED)
    });
    let args = cx.new_array(vec![]);
    let t = super::Timer {
        call: cx.global_handle(f),
        args: cx.global_handle(args),
        every: None,
        depth: 0,
    };
    w.web.add_timer(after, t);
    event::tell(cx, w, o, "Event", "error", vec![]);
}

fn close(cx: &mut Cx, w: &Rc<World>, o: Object) {
    let Some(s) = source(cx, o) else { return };
    s.state = 2;
    let (ticket, tap) = (s.ticket.take(), s.tap.take());
    if let Some(t) = ticket {
        super::net::cancel(w, t);
    }
    if let Some(t) = tap {
        feed::stop(w, &t);
    }
}

fn start(c: &mut Call) -> JsResult<Object> {
    let t = c.str(0)?;
    let all = c.option(1, "withCredentials")?;
    let all = c.cx.truthy(all);
    let url = c.s().resolve(&t);
    let Some(url) = url else {
        return c.fail(
            "SyntaxError",
            &format!("Cannot open an EventSource to '{t}'."),
        );
    };
    let s = Source {
        url,
        all,
        state: 0,
        ticket: None,
        tap: None,
        reader: Reader::default(),
        failures: 0,
    };
    let o = c.build(
        "EventSource",
        super::core::Data::Net(Net::Source(Box::new(s))),
    )?;
    let w = c.w.clone();
    connect(c.cx, &w, o);
    Ok(o)
}

/// The variant is always this one, unless someone calls the member on another object.
fn seen<R>(c: &mut Call, f: impl FnOnce(&Source) -> R) -> JsResult<R> {
    match net(c.cx, c.me) {
        Some(Net::Source(s)) => Ok(f(s)),
        _ => Err::<R, Error>(c.cx.type_error("Illegal invocation")),
    }
}

pub fn classes(t: &mut Table) {
    class!(t, "EventSource", "EventTarget", |c| {
        new 1 { start(c)? }
        num "CONNECTING" = 0, "OPEN" = 1, "CLOSED" = 2;
        on "open", "message", "error";
        get "url" { seen(c, |s| s.url.to_string())? }
        get "readyState" { seen(c, |s| u32::from(s.state))? }
        get "withCredentials" { seen(c, |s| s.all)? }
        fun "close" 0 { seen(c, |_| ())?; let w = c.w.clone(); close(c.cx, &w, c.me); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pieces: &[&[u8]]) -> (Vec<(String, String)>, Reader) {
        let (mut r, mut out) = (Reader::default(), vec![]);
        for p in pieces {
            assert!(r.read(p, &mut out));
        }
        (out.into_iter().map(|t| (t.name, t.data)).collect(), r)
    }

    #[test]
    fn lines_can_come_cut_anywhere() {
        let text = "\u{FEFF}: nada\r\nevent: aviso\ndata: uno\rdata:dos ñ\r\nid: 7\n\ndata\n\nretry: 9000\nretry: x1\n\nid: 9\ndata: sin acabar";
        let want = vec![
            ("aviso".to_string(), "uno\ndos ñ".to_string()),
            ("message".to_string(), String::new()),
        ];
        let b = text.as_bytes();
        for n in 1..b.len() {
            let pieces: Vec<&[u8]> = b.chunks(n).collect();
            let (all, r) = read(&pieces);
            assert_eq!(all, want, "de {n} en {n}");
            assert_eq!((r.last_id.as_str(), r.retry.as_secs()), ("7", 9));
        }
    }

    #[test]
    fn a_hostile_server_finds_limits() {
        let mut r = Reader::default();
        let piece = vec![b'a'; 1 << 20];
        let fits = (0..40).take_while(|_| r.read(&piece, &mut vec![])).count();
        assert_eq!(fits, 16);
        let mut r = Reader::default();
        let line = [b"data:", &piece[..], b"\n"].concat();
        assert!((0..40).any(|_| !r.read(&line, &mut vec![])));
        let (_, r) = read(&[b"retry: 0\nretry: 99999999999999999999999\nid: a\0b\n\n"]);
        assert_eq!((r.retry, r.last_id.as_str()), (MOST, ""));
        let (_, r) = read(&[b"retry: 0\n"]);
        assert_eq!(r.retry, LEAST);
    }
}
