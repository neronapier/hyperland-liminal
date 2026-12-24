//! Addresses, and what a script asks the network for.
use super::{
    core::{Call, Data, Js, Obj, Table, class, make, members, option},
    event::{self, Place},
    feed::{self, Broken, Came, SharedTap},
    stream,
};
use crate::{
    protocol::{Answer, Fetch, PickedFile, Question, ToShell},
    state::{Purpose, decode_text},
    wire::Blob as Wire,
    world::World,
};
use lb_js::{Cx, ElemType, Error, Global, JsResult, Object, PropKey, Value};
use lb_net::{
    CacheMode, Credentials, Destination, Head, Headers, Mode, Redirect, ReferrerPolicy, Tainting,
    Url,
    mime::Mime,
    url::{form_parse, form_serialize},
};
use std::{rc::Rc, sync::Arc, time::Duration};

type Bytes = Arc<Vec<u8>>;

#[derive(Clone)]
pub enum Entry {
    Text(String),
    File(PickedFile),
}

pub enum Net {
    Url(Url),
    /// `URLSearchParams`.
    Params(Vec<(String, String)>),
    /// `fixed`: those of an answer cannot be changed.
    Headers {
        all: Headers,
        fixed: bool,
    },
    Form(Vec<(String, Entry)>),
    Blob {
        bytes: Bytes,
        kind: String,
    },
    /// `Request` and `Response`: the rest are fields.
    Body {
        body: Body,
        used: bool,
    },
    Xhr(Box<Xhr>),
    Source(Box<super::source::Source>),
    Socket(Box<super::socket::Socket>),
    Decoder {
        label: &'static encoding_rs::Encoding,
        fatal: bool,
        bom: bool,
        state: Option<Box<encoding_rs::Decoder>>,
    },
}

#[derive(Clone, Default)]
pub enum Body {
    #[default]
    None,
    Whole(Bytes),
    /// It is still arriving.
    Flow(SharedTap),
    /// A script has its `ReadableStream`, that is the field `stream`. It may have come from these bytes.
    Stream(Option<Bytes>),
}

impl From<Option<Bytes>> for Body {
    fn from(b: Option<Bytes>) -> Self {
        b.map_or(Self::None, Self::Whole)
    }
}

#[derive(Default)]
pub struct Xhr {
    method: String,
    url: Option<Url>,
    headers: Headers,
    blocking: bool,
    state: u8,
    ticket: Option<u64>,
    kind: Option<String>,
    head: Option<Head>,
    body: Bytes,
    sent: bool,
}

impl Net {
    pub fn size(&self) -> usize {
        match self {
            Self::Form(f) => f
                .iter()
                .map(|e| match &e.1 {
                    Entry::Text(t) => t.len(),
                    Entry::File(f) => f.data.0.len(),
                })
                .sum(),
            Self::Blob { bytes, .. }
            | Self::Body {
                body: Body::Whole(bytes),
                ..
            } => bytes.len(),
            Self::Source(s) => s.size(),
            Self::Xhr(x) => x.body.len(),
            _ => 0,
        }
    }
}

/// `?a=b`, or nothing.
pub fn with_mark(mark: char, text: Option<&str>) -> String {
    text.filter(|t| !t.is_empty())
        .map_or(String::new(), |t| format!("{mark}{t}"))
}

pub fn net_mut(cx: &mut Cx, o: impl Into<Value>) -> Option<&mut Net> {
    match &mut cx.host_mut::<Obj>(o)?.data {
        Data::Net(n) => Some(n),
        _ => None,
    }
}
pub fn net(cx: &Cx, v: impl Into<Value>) -> Option<&Net> {
    match &cx.host::<Obj>(v)?.data {
        Data::Net(n) => Some(n),
        _ => None,
    }
}

/// The variant that a member needs, or an error.
macro_rules! want {
    ($c:expr, $p:pat => $e:expr) => {
        match net_mut($c.cx, $c.me) {
            Some($p) => $e,
            _ => return Err($c.cx.type_error("Illegal invocation")),
        }
    };
}

impl Call<'_> {
    fn url_mut(&mut self, f: impl FnOnce(&mut Url)) -> JsResult<()> {
        want!(self, Net::Url(u) => f(u));
        // Its `searchParams` are always the same object, and say what the address says.
        if let Some(p) = self.field("searchParams")?.as_object() {
            let q = want!(self, Net::Url(u) => u.query().unwrap_or_default().to_string());
            if let Some(Net::Params(all)) = net_mut(self.cx, p) {
                *all = form_parse(&q);
            }
        }
        Ok(())
    }

    fn change_params<R>(&mut self, f: impl FnOnce(&mut Vec<(String, String)>) -> R) -> JsResult<R> {
        let (r, text) = want!(self, Net::Params(all) => {
            let r = f(all);
            (r, form_serialize(all.iter().map(|(k, v)| (k.as_str(), v.as_str()))))
        });
        if let Some(o) = self.field("url")?.as_object()
            && let Some(Net::Url(u)) = net_mut(self.cx, o)
        {
            u.set_query(&text);
        }
        Ok(r)
    }

    /// Pairs from an object, a list of pairs, or something that is walked.
    fn pairs(&mut self, v: Value) -> JsResult<Vec<(String, String)>> {
        let Some(o) = v.as_object() else {
            return Ok(vec![]);
        };
        match net(self.cx, v) {
            Some(Net::Params(p)) => return Ok(p.clone()),
            Some(Net::Headers { all, .. }) => return Ok(all.0.clone()),
            Some(Net::Form(f)) => {
                return Ok(f
                    .iter()
                    .filter_map(|(k, v)| {
                        if let Entry::Text(t) = v {
                            Some((k.clone(), t.clone()))
                        } else {
                            None
                        }
                    })
                    .collect());
            }
            _ => {}
        }
        let mut out = vec![];
        let it = self.cx.get(o, PropKey::Sym(lb_js::symbols::ITERATOR))?;
        if self.cx.is_callable(it) {
            let mut all = vec![];
            self.cx.iterate(v, |_, x| {
                all.push(x);
                Ok(true)
            })?;
            for x in all {
                let p = self.cx.list_from(x)?;
                let [k, v] = p[..] else {
                    return Err(self
                        .cx
                        .type_error("Each pair must be an iterable [name, value] tuple"));
                };
                out.push((self.cx.to_rust_string(k)?, self.cx.to_rust_string(v)?));
            }
            return Ok(out);
        }
        for k in self.cx.own_keys(o)? {
            if matches!(k, PropKey::Sym(_)) {
                continue;
            }
            let v = self.cx.get(o, k)?;
            let k = self.cx.key_value(k);
            out.push((self.cx.to_rust_string(k)?, self.cx.to_rust_string(v)?));
        }
        Ok(out)
    }

    /// What `for … of` goes through: a list of pairs, already made.
    fn walk_pairs(&mut self, how: &str) -> JsResult {
        let pairs: Vec<Value> = {
            let list = self.all_pairs()?;
            let mut out = vec![];
            for (k, v) in list {
                out.push(match how {
                    "keys" => k.js(self.cx, &self.w)?,
                    "values" => v,
                    _ => {
                        let k = k.js(self.cx, &self.w)?;
                        self.cx.new_array(vec![k, v]).into()
                    }
                });
            }
            out
        };
        let a = self.cx.new_array(pairs);
        let f = self.cx.get_str(a, "values")?;
        self.cx.call(f, a.into(), &[])
    }

    fn all_pairs(&mut self) -> JsResult<Vec<(String, Value)>> {
        let me = self.me;
        let list: Vec<(String, Entry)> = match net(self.cx, me) {
            Some(Net::Params(p)) => p
                .iter()
                .map(|(k, v)| (k.clone(), Entry::Text(v.clone())))
                .collect(),
            Some(Net::Form(p)) => p.clone(),
            Some(Net::Headers { all, .. }) => {
                let mut names: Vec<String> =
                    all.0.iter().map(|h| h.0.to_ascii_lowercase()).collect();
                names.sort();
                names.dedup();
                names
                    .into_iter()
                    .map(|n| {
                        let v = all.joined(&n).unwrap_or_default();
                        (n, Entry::Text(v))
                    })
                    .collect()
            }
            _ => return Err(self.cx.type_error("Illegal invocation")),
        };
        list.into_iter()
            .map(|(k, v)| Ok((k, self.entry_js(v)?)))
            .collect()
    }

    fn entry_js(&mut self, e: Entry) -> JsResult {
        match e {
            Entry::Text(t) => t.js(self.cx, &self.w),
            Entry::File(f) => self.file(&f),
        }
    }

    fn for_each(&mut self) -> JsResult<()> {
        let f = self.arg(0);
        for (k, v) in self.all_pairs()? {
            let k = k.js(self.cx, &self.w)?;
            self.cx.call(f, self.a.get(1), &[v, k, self.me.into()])?;
        }
        Ok(())
    }

    pub fn form_entry(&mut self, i: usize) -> JsResult<Entry> {
        let v = self.arg(i);
        if let Some(Net::Blob { bytes, kind }) = net(self.cx, v) {
            let plain = PickedFile {
                name: "blob".into(),
                kind: kind.clone(),
                modified: 0,
                data: crate::wire::Blob(bytes.clone()),
            };
            let mut f = self.picked(v)?.unwrap_or(plain);
            if let Some(n) = self.opt_str(i + 1)? {
                f.name = n;
            }
            return Ok(Entry::File(f));
        }
        self.str(i).map(Entry::Text)
    }

    /// A body as bytes, and the kind it has by itself.
    fn body_from(&mut self, v: Value) -> JsResult<(Option<Bytes>, Option<String>)> {
        if v.is_nullish() {
            return Ok((None, None));
        }
        match net(self.cx, v) {
            Some(Net::Blob { bytes, kind }) => {
                return Ok((
                    Some(bytes.clone()),
                    Some(kind.clone()).filter(|k| !k.is_empty()),
                ));
            }
            Some(Net::Params(p)) => {
                let t = form_serialize(p.iter().map(|(k, v)| (k.as_str(), v.as_str())));
                return Ok((
                    Some(Arc::new(t.into_bytes())),
                    Some("application/x-www-form-urlencoded;charset=UTF-8".into()),
                ));
            }
            Some(Net::Form(f)) => {
                let (kind, b) = multipart(f);
                return Ok((Some(Arc::new(b)), Some(kind)));
            }
            _ => {}
        }
        if let Some(b) = self.cx.bytes(v) {
            return Ok((Some(Arc::new(b.to_vec())), None));
        }
        let t = self.cx.to_rust_string(v)?;
        Ok((
            Some(Arc::new(t.into_bytes())),
            Some("text/plain;charset=UTF-8".into()),
        ))
    }

    /// `new Request(…)`, and also what `fetch` is given.
    fn request(&mut self, o: Object) -> JsResult<()> {
        let (first, init) = (self.arg(0), self.arg(1));
        let mut old: Vec<(&'static str, Value)> = vec![];
        let mut body = (Body::None, None);
        let mut headers = Headers::default();
        let url = if let (Some(Net::Body { body: b, .. }), Some(d)) =
            (net(self.cx, first), self.cx.host::<Obj>(first))
        {
            old = d.fields.clone();
            body.0 = match b {
                Body::Stream(b) => b.clone().map_or(Body::Stream(None), Body::Whole),
                b => b.clone(),
            };
            let h = d.field("headers");
            if let Some(Net::Headers { all, .. }) = h.and_then(|h| net(self.cx, h)) {
                headers = all.clone();
            }
            old.iter().find(|f| f.0 == "url").map(|f| f.1)
        } else {
            None
        };
        let url = match url {
            Some(u) => u,
            None => {
                let t = self.str(0)?;
                let u = self.s().resolve(&t);
                match u {
                    Some(u) => u.to_string().js(self.cx, &self.w)?,
                    None => {
                        return Err(self.cx.type_error(format!("Failed to parse URL from {t}")));
                    }
                }
            }
        };
        let mut fields = vec![("url", url)];
        for (k, d) in [
            ("method", "GET"),
            ("mode", "cors"),
            ("credentials", "same-origin"),
            ("cache", "default"),
            ("redirect", "follow"),
            ("referrerPolicy", ""),
            ("integrity", ""),
            ("referrer", "about:client"),
        ] {
            let mut v = option(self.cx, init, k)?;
            if v.is_undefined() {
                v = old
                    .iter()
                    .find(|f| f.0 == k)
                    .map_or(Value::UNDEFINED, |f| f.1);
            }
            let mut t = if v.is_undefined() {
                d.to_string()
            } else {
                self.cx.to_rust_string(v)?
            };
            if k == "method" {
                let up = t.to_ascii_uppercase();
                if matches!(
                    up.as_str(),
                    "GET" | "POST" | "PUT" | "DELETE" | "HEAD" | "OPTIONS"
                ) {
                    t = up;
                }
                if !lb_net::is_token(&t)
                    || matches!(
                        t.to_ascii_uppercase().as_str(),
                        "CONNECT" | "TRACE" | "TRACK"
                    )
                {
                    return Err(self
                        .cx
                        .type_error(format!("'{t}' is not a valid HTTP method.")));
                }
            }
            fields.push((k, t.js(self.cx, &self.w)?));
        }
        let signal = option(self.cx, init, "signal")?;
        let signal = if signal.is_undefined() {
            old.iter()
                .find(|f| f.0 == "signal")
                .map_or(Value::NULL, |f| f.1)
        } else {
            signal
        };
        fields.push(("signal", signal));
        let h = option(self.cx, init, "headers")?;
        if !h.is_undefined() {
            headers = Headers::default();
            for (k, v) in self.pairs(h)? {
                self.add_header(&mut headers, &k, &v)?;
            }
        }
        let b = option(self.cx, init, "body")?;
        if !b.is_nullish() {
            body = match stream::is(self, b)? {
                Some(s) => {
                    fields.push(("stream", s.into()));
                    // As others that cannot send them do: this is how a page finds out.
                    (Body::Stream(None), Some("text/plain;charset=UTF-8".into()))
                }
                None => {
                    let (b, k) = self.body_from(b)?;
                    (b.into(), k)
                }
            };
            let m = fields
                .iter()
                .find(|f| f.0 == "method")
                .map_or(Value::NULL, |f| f.1);
            let m = self.cx.to_rust_string(m)?;
            if m == "GET" || m == "HEAD" {
                return Err(self
                    .cx
                    .type_error("Request with GET/HEAD method cannot have body."));
            }
        }
        if let Some(k) = body.1.filter(|_| headers.get("content-type").is_none()) {
            headers.set("content-type", k);
        }
        let h = self.make(
            "Headers",
            Data::Net(Net::Headers {
                all: headers,
                fixed: false,
            }),
        )?;
        fields.push(("headers", h.into()));
        if let Some(d) = self.cx.host_mut::<Obj>(o) {
            d.fields = fields;
            d.data = Data::Net(Net::Body {
                body: body.0,
                used: false,
            });
        }
        Ok(())
    }

    fn add_header(&mut self, h: &mut Headers, k: &str, v: &str) -> JsResult<()> {
        let v = v.trim_matches([' ', '\t', '\r', '\n']);
        if !lb_net::is_token(k) || !lb_net::is_header_value(v) {
            return Err(self.cx.type_error(format!("Invalid header: '{k}'")));
        }
        match h.joined(k) {
            Some(old) => h.set(k, format!("{old}, {v}")),
            None => h.set(k, v),
        }
        Ok(())
    }

    /// The body of a `Request`, `Response` or `Blob`, that can only be taken once from the first two.
    fn take_body(&mut self) -> JsResult<Body> {
        let (w, stream) = (self.w.clone(), self.field("stream")?);
        if matches!(
            net(self.cx, self.me),
            Some(Net::Body {
                body: Body::Stream(_),
                ..
            })
        ) && stream::unusable(self.cx, &w, stream)?
        {
            return Err(self.cx.type_error("body stream already read"));
        }
        match net_mut(self.cx, self.me) {
            Some(Net::Blob { bytes, .. }) => Ok(Body::Whole(bytes.clone())),
            Some(Net::Body { body, used }) => {
                if *used && !matches!(body, Body::None) {
                    return Err(self.cx.type_error("body stream already read"));
                }
                *used = true;
                Ok(match body {
                    // Whoever reads it is now the only one that has it.
                    Body::Flow(_) => std::mem::replace(body, Body::Whole(Bytes::default())),
                    b => b.clone(),
                })
            }
            _ => Err(self.cx.type_error("Illegal invocation")),
        }
    }

    /// `body`: always the same object.
    fn body_stream(&mut self) -> JsResult {
        let (body, used) = want!(self, Net::Body { body, used } => (body.clone(), *used));
        let stream = match body {
            Body::None => return Ok(Value::NULL),
            Body::Stream(_) => return self.field("stream"),
            Body::Whole(ref b) => stream::of_bytes(self, b.clone())?,
            Body::Flow(ref t) => stream::of_tap(self, t.clone())?,
        };
        if used {
            // It was read whole. Nobody else can.
            stream::collect(self.cx, &self.w, stream)?;
        }
        let from = match body {
            Body::Whole(b) => Some(b),
            _ => None,
        };
        want!(self, Net::Body { body, .. } => *body = Body::Stream(from));
        self.set_field("stream", stream)?;
        Ok(stream)
    }

    fn body_used(&mut self) -> JsResult<bool> {
        let (body, used) = want!(self, Net::Body { body, used } => (body.clone(), *used));
        match body {
            Body::None => Ok(false),
            Body::Stream(_) if !used => {
                let s = self.field("stream")?;
                stream::disturbed(self.cx, &self.w, s)
            }
            _ => Ok(used),
        }
    }

    /// The promise of `text()`, `json()` and the like.
    fn read_as(&mut self, how: &'static str) -> JsResult<Object> {
        let kind = self.content_type()?;
        let (p, w) = (self.cx.new_promise(), self.w.clone());
        match self.take_body() {
            Ok(Body::None) => {
                let r = read_bytes(self.cx, &w, how, &kind, Bytes::default());
                settle(self.cx, p, r)?;
            }
            Ok(Body::Whole(b)) => {
                let r = read_bytes(self.cx, &w, how, &kind, b);
                settle(self.cx, p, r)?;
            }
            Ok(Body::Flow(tap)) => {
                let held = self.cx.global_handle(p);
                feed::collect(self.cx, &w, tap, vec![], move |cx, w, r| {
                    let r = match r {
                        Ok(b) => read_bytes(cx, w, how, &kind, b),
                        Err(e) => Err(Error::Throw(e.value(cx))),
                    };
                    if let Some(p) = held.get().as_object()
                        && let Err(e) = settle(cx, p, r)
                    {
                        event::report(cx, w, e);
                    }
                });
            }
            Ok(Body::Stream(_)) => {
                let s = self.field("stream")?;
                let all = stream::collect(self.cx, &w, s)?;
                return self.cx.promise_then(all, move |cx, r| {
                    let b = r.map_err(Error::Throw)?;
                    let b = cx.bytes(b).unwrap_or_default().to_vec();
                    let Some(w) = super::core::world(cx) else {
                        return Err(Error::Throw(Broken::Network.value(cx)));
                    };
                    read_bytes(cx, &w, how, &kind, b.into())
                });
            }
            Err(e) => settle(self.cx, p, Err(e))?,
        }
        Ok(p)
    }

    fn content_type(&mut self) -> JsResult<String> {
        if let Some(Net::Blob { kind, .. }) = net(self.cx, self.me) {
            return Ok(kind.clone());
        }
        let h = self.field("headers")?;
        Ok(match net(self.cx, h) {
            Some(Net::Headers { all, .. }) => all.get("content-type").unwrap_or_default().into(),
            _ => String::new(),
        })
    }

    fn blob_parts(&mut self) -> JsResult<(Bytes, String)> {
        let mut out = vec![];
        if self.arg(0).is_object() {
            for v in self.cx.list_from(self.arg(0))? {
                match self.body_from(v)?.0 {
                    Some(b) => out.extend_from_slice(&b),
                    None => out.extend_from_slice(self.cx.describe(v).as_bytes()),
                }
                self.cx.poll()?;
            }
        }
        Ok((Arc::new(out), String::new()))
    }

    fn xhr(&mut self) -> JsResult<&mut Xhr> {
        if !matches!(net(self.cx, self.me), Some(Net::Xhr(_))) {
            return Err(self.cx.type_error("Illegal invocation"));
        }
        match net_mut(self.cx, self.me) {
            Some(Net::Xhr(x)) => Ok(x),
            _ => Err(Error::Throw(Value::UNDEFINED)),
        }
    }
}

fn settle(cx: &mut Cx, p: Object, r: JsResult) -> JsResult<()> {
    match r {
        Ok(v) => cx.resolve_promise(p, v),
        Err(Error::Throw(e)) => cx.reject_promise(p, e),
        Err(e) => return Err(e),
    }
    Ok(())
}

fn read_bytes(cx: &mut Cx, w: &Rc<World>, how: &str, kind: &str, b: Bytes) -> JsResult {
    match how {
        "text" => String::from_utf8_lossy(strip_mark(&b))
            .into_owned()
            .js(cx, w),
        "json" => cx.parse_json(&String::from_utf8_lossy(strip_mark(&b))),
        "arrayBuffer" => Ok(cx.new_array_buffer(b.to_vec()).into()),
        "bytes" => Ok(cx.new_typed_array(ElemType::U8, b.to_vec()).into()),
        "formData" => {
            let list = match Mime::parse(kind) {
                Some(m) if m.essence == "application/x-www-form-urlencoded" => {
                    form_parse(&String::from_utf8_lossy(&b))
                        .into_iter()
                        .map(|(k, v)| (k, Entry::Text(v)))
                        .collect()
                }
                _ => return Err(cx.type_error("Could not parse content as FormData.")),
            };
            Ok(make(cx, w, "FormData", Data::Net(Net::Form(list)))?.into())
        }
        _ => {
            let kind = kind.into();
            Ok(make(cx, w, "Blob", Data::Net(Net::Blob { bytes: b, kind }))?.into())
        }
    }
}

fn strip_mark(b: &[u8]) -> &[u8] {
    b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)
}

/// Each line break, as the standard wants them, no matter how it was written.
pub fn lines(s: &str) -> String {
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n")
}

/// What is going to be sent, after letting the page add or take away with the `formdata` event.
pub fn ask_entries(
    cx: &mut Cx,
    w: &Rc<World>,
    form: lb_dom::NodeId,
    all: Vec<(String, Entry)>,
) -> Vec<(String, Entry)> {
    if !w.web.is_heard("formdata") {
        return all;
    }
    let data = match make(cx, w, "FormData", Data::Net(Net::Form(all.clone()))) {
        Ok(o) => o,
        Err(_) => return all,
    };
    let e = crate::events::Event::bubbling("formdata").with(crate::events::Detail::FormData(
        crate::events::Held(cx.global_handle(data)),
    ));
    super::event::fire(w, cx, crate::events::Target::Node(form), &e);
    match net(cx, data) {
        Some(Net::Form(f)) => f.clone(),
        _ => all,
    }
}

pub fn multipart(f: &[(String, Entry)]) -> (String, Vec<u8>) {
    let mark = format!(
        "----LiminalForm{:016x}{:016x}",
        super::random(),
        super::random()
    );
    let name = |s: &str| lines(s).replace("\r\n", "%0D%0A").replace('"', "%22");
    let mut out = vec![];
    for (k, e) in f {
        out.extend_from_slice(
            format!(
                "--{mark}\r\nContent-Disposition: form-data; name=\"{}\"",
                name(k)
            )
            .as_bytes(),
        );
        match e {
            Entry::Text(t) => out.extend_from_slice(format!("\r\n\r\n{}", lines(t)).as_bytes()),
            Entry::File(f) => {
                let kind = if f.kind.is_empty() {
                    "application/octet-stream"
                } else {
                    &f.kind
                };
                out.extend_from_slice(
                    format!(
                        "; filename=\"{}\"\r\nContent-Type: {kind}\r\n\r\n",
                        name(&f.name)
                    )
                    .as_bytes(),
                );
                out.extend_from_slice(&f.data.0);
            }
        }
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{mark}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={mark}"), out)
}

/// Those that a script may not set: they would lie to the server about who is asking.
fn forbidden(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("proxy-")
        || n.starts_with("sec-")
        || matches!(
            n.as_str(),
            "accept-charset"
                | "accept-encoding"
                | "access-control-request-headers"
                | "access-control-request-method"
                | "connection"
                | "content-length"
                | "cookie"
                | "cookie2"
                | "date"
                | "dnt"
                | "expect"
                | "host"
                | "keep-alive"
                | "origin"
                | "referer"
                | "set-cookie"
                | "te"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
                | "via"
                | "user-agent"
        )
}

type Arrived = Result<(Head, Wire), lb_net::Error>;

/// Asks for something, and `f` is called when it arrives.
pub fn send(
    w: &World,
    f: Fetch,
    done: impl FnOnce(&mut Cx, &Rc<World>, Arrived) + 'static,
) -> Option<u64> {
    let ticket = w.web.next_ticket();
    let id = w.state.borrow_mut().fetch(f, Purpose::Script2 { ticket })?;
    let done: super::Done = Box::new(|cx, w, r| {
        let whole = r.map(|(h, came)| match came {
            Came::Whole(b) => (h, Wire(b)),
            // It was not asked for like this.
            Came::Flow(_) => (h, Wire::default()),
        });
        done(cx, w, whole);
    });
    w.web.tickets.borrow_mut().insert(ticket, (id, done));
    Some(ticket)
}

pub fn cancel(w: &World, ticket: u64) {
    if let Some((id, _)) = w.web.tickets.borrow_mut().remove(&ticket) {
        let mut s = w.state.borrow_mut();
        s.pending.remove(&id);
        s.host.send(ToShell::Cancel { id });
    }
}

fn as_fetch(cx: &mut Cx, w: &World, r: Object) -> JsResult<Fetch> {
    let mut get = |k: &str| -> JsResult<String> {
        let v = cx
            .host::<Obj>(r)
            .and_then(|o| o.field(k))
            .unwrap_or_default();
        cx.to_rust_string(v)
    };
    let url = get("url")?;
    let (method, mode, cred) = (get("method")?, get("mode")?, get("credentials")?);
    let (cache, redirect, referrer) = (get("cache")?, get("redirect")?, get("referrerPolicy")?);
    let Ok(url) = url.parse::<Url>() else {
        return Err(cx.type_error("Failed to parse URL"));
    };
    let headers = cx.host::<Obj>(r).and_then(|o| o.field("headers"));
    let mut headers = match headers.and_then(|h| net(cx, h)) {
        Some(Net::Headers { all, .. }) => all.clone(),
        _ => Headers::default(),
    };
    headers.0.retain(|h| !forbidden(&h.0));
    let body = match net(cx, r) {
        Some(Net::Body { body, .. }) => match body {
            Body::Whole(b) | Body::Stream(Some(b)) => b.clone(),
            Body::None => Bytes::default(),
            _ => {
                return Err(
                    cx.type_error("A ReadableStream cannot be sent as the body of a request")
                );
            }
        },
        _ => Bytes::default(),
    };
    Ok(Fetch {
        method,
        headers,
        body: Wire(body),
        mode: match mode.as_str() {
            "no-cors" => Mode::NoCors,
            "same-origin" => Mode::SameOrigin,
            _ => Mode::Cors,
        },
        credentials: match cred.as_str() {
            "omit" => Credentials::Omit,
            "include" => Credentials::Include,
            _ => Credentials::SameOrigin,
        },
        redirect: match redirect.as_str() {
            "error" => Redirect::Error,
            "manual" => Redirect::Manual,
            _ => Redirect::Follow,
        },
        cache: match cache.as_str() {
            "no-store" => CacheMode::NoStore,
            "reload" => CacheMode::Reload,
            "no-cache" => CacheMode::NoCache,
            "force-cache" => CacheMode::ForceCache,
            "only-if-cached" => CacheMode::OnlyIfCached,
            _ => CacheMode::Default,
        },
        referrer: ReferrerPolicy::parse(&referrer),
        ..w.state.borrow().request(url, Destination::Empty, None)
    })
}

fn response(cx: &mut Cx, w: &Rc<World>, head: &Head, body: Body) -> JsResult<Object> {
    let hidden = matches!(head.tainting, Tainting::Opaque | Tainting::OpaqueRedirect);
    let mut headers = if hidden {
        Headers::default()
    } else {
        head.headers.clone()
    };
    headers
        .0
        .retain(|h| !h.0.eq_ignore_ascii_case("set-cookie"));
    let h = make(
        cx,
        w,
        "Headers",
        Data::Net(Net::Headers {
            all: headers,
            fixed: true,
        }),
    )?;
    let o = make(
        cx,
        w,
        "Response",
        Data::Net(Net::Body {
            body: if hidden || matches!(head.status, 204 | 205 | 304) {
                Body::None
            } else {
                body
            },
            used: false,
        }),
    )?;
    let status = if hidden { 0 } else { head.status };
    let kind = match head.tainting {
        Tainting::Basic => "basic",
        Tainting::Cors => "cors",
        Tainting::Opaque => "opaque",
        Tainting::OpaqueRedirect => "opaqueredirect",
    };
    let url = if hidden {
        String::new()
    } else {
        head.url.without_fragment().to_string()
    };
    let text = if hidden { "" } else { &head.status_text };
    let fields = vec![
        ("url", url.js(cx, w)?),
        ("status", Value::int(i32::from(status))),
        ("statusText", text.js(cx, w)?),
        ("headers", h.into()),
        ("type", kind.js(cx, w)?),
        ("redirected", Value::bool(head.redirected)),
    ];
    if let Some(d) = cx.host_mut::<Obj>(o) {
        d.fields = fields;
    }
    Ok(o)
}

/// What a request that failed says, that is always the same: the reason would tell what there is on other sites.
fn failed(cx: &mut Cx, w: &World, url: &str, e: &lb_net::Error) -> Value {
    w.state
        .borrow()
        .console(3, &format!("No se pudo pedir {url}: {e:?}"));
    match cx.type_error("Failed to fetch") {
        Error::Throw(v) => v,
        Error::Fatal(_) => Value::UNDEFINED,
    }
}

pub fn fetch(c: &mut Call) -> JsResult<Object> {
    let p = c.cx.new_promise();
    let made = c
        .make(
            "Request",
            Data::Net(Net::Body {
                body: Body::None,
                used: false,
            }),
        )
        .and_then(|r| {
            c.request(r)?;
            Ok((r, as_fetch(c.cx, &c.w, r)?))
        });
    let (r, f) = match made {
        Ok(m) => m,
        Err(Error::Throw(e)) => {
            c.cx.reject_promise(p, e);
            return Ok(p);
        }
        Err(e) => return Err(e),
    };
    let signal =
        c.cx.host::<Obj>(r)
            .and_then(|o| o.field("signal"))
            .and_then(Value::as_object);
    if let Some(s) = signal {
        let (on, why) = (
            option(c.cx, s.into(), "aborted")?,
            option(c.cx, s.into(), "reason")?,
        );
        if c.cx.truthy(on) {
            c.cx.reject_promise(p, why);
            return Ok(p);
        }
    }
    let (held, url) = (c.cx.global_handle(p), f.url.to_string());
    let ticket = feed::send(&c.w, f, move |cx, w, result| {
        let Some(p) = held.get().as_object() else {
            return;
        };
        let r = match result {
            Ok((head, Came::Whole(b))) => response(cx, w, &head, Body::Whole(b)),
            Ok((head, Came::Flow(t))) => response(cx, w, &head, Body::Flow(t)),
            Err(e) => Err(Error::Throw(failed(cx, w, &url, &e))),
        };
        match r {
            Ok(o) => cx.resolve_promise(p, o.into()),
            Err(Error::Throw(e)) => cx.reject_promise(p, e),
            Err(e) => event::report(cx, w, e),
        }
    });
    match (ticket, signal) {
        (Some(t), Some(s)) => {
            let h = (c.cx.global_handle(s), t, c.cx.global_handle(p));
            let web = &c.w.web;
            let mut all = web.signals.borrow_mut();
            // Those that have finished no longer matter.
            all.retain(|s| {
                web.tickets.borrow().contains_key(&s.1)
                    || web.feeds.borrow().values().any(|f| f.ticket == s.1)
            });
            all.push(h);
        }
        (None, _) => {
            let e = c.cx.type_error("Failed to fetch: too many requests");
            if let Error::Throw(e) = e {
                c.cx.reject_promise(p, e);
            }
        }
        _ => {}
    }
    Ok(p)
}

/// A signal has gone off: what was being asked for with it is no longer wanted.
pub fn aborted(cx: &mut Cx, w: &Rc<World>, signal: Object, reason: Value) {
    let me = Value::from(signal);
    let gone: Vec<(Global, u64, Global)> = {
        let mut all = w.web.signals.borrow_mut();
        let (gone, rest) = all.drain(..).partition(|s| s.0.get() == me);
        *all = rest;
        gone
    };
    for (_, ticket, p) in gone {
        if w.web.tickets.borrow().contains_key(&ticket) {
            cancel(w, ticket);
            if let Some(p) = p.get().as_object() {
                cx.reject_promise(p, reason);
            }
        } else {
            feed::abort(cx, w, ticket, reason);
        }
    }
}

pub fn beacon(c: &mut Call) -> JsResult<bool> {
    let t = c.str(0)?;
    let (body, kind) = c.body_from(c.arg(1))?;
    let mut s = c.s();
    let Some(u) = s.resolve(&t) else {
        return Ok(false);
    };
    let mut headers = Headers::default();
    // What a form could not send needs the permission of the other site.
    let simple = kind.as_deref().is_none_or(|k| {
        lb_net::mime::Mime::parse(k).is_some_and(|m| {
            matches!(
                m.essence.as_str(),
                "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"
            )
        })
    });
    if let Some(k) = kind {
        headers.set("content-type", k);
    }
    let f = Fetch {
        method: "POST".into(),
        body: Wire(body.unwrap_or_default()),
        headers,
        mode: if simple { Mode::NoCors } else { Mode::Cors },
        credentials: Credentials::Include,
        ..s.request(u, Destination::Empty, None)
    };
    Ok(s.fetch(f, Purpose::Script2 { ticket: 0 }).is_some())
}

// --- XMLHttpRequest.

fn xhr_tell(cx: &mut Cx, w: &Rc<World>, o: Object, name: &str) {
    let (done, total) = match net(cx, o) {
        Some(Net::Xhr(x)) => (
            x.body.len(),
            x.head
                .as_ref()
                .and_then(|h| h.headers.get("content-length")?.parse::<f64>().ok()),
        ),
        _ => return,
    };
    if name == "readystatechange" {
        return event::tell(cx, w, o, "Event", name, vec![]);
    }
    let total = total.filter(|t| *t >= done as f64).unwrap_or(0.0);
    let f = vec![
        ("lengthComputable", Value::bool(total > 0.0)),
        ("loaded", Value::from(done)),
        ("total", Value::number(total)),
    ];
    event::tell(cx, w, o, "ProgressEvent", name, f);
}

fn xhr_state(cx: &mut Cx, w: &Rc<World>, o: Object, state: u8) {
    if let Some(Net::Xhr(x)) = net_mut(cx, o) {
        x.state = state;
    }
    xhr_tell(cx, w, o, "readystatechange");
}

fn xhr_done(cx: &mut Cx, w: &Rc<World>, o: Object, result: Arrived) {
    let ok = result.is_ok();
    if let Some(Net::Xhr(x)) = net_mut(cx, o) {
        x.ticket = None;
        x.sent = false;
        if let Ok((h, b)) = result {
            x.head = Some(h);
            x.body = b.0;
        }
    }
    if ok {
        xhr_state(cx, w, o, 2);
        xhr_state(cx, w, o, 3);
        xhr_tell(cx, w, o, "progress");
    }
    xhr_state(cx, w, o, 4);
    xhr_tell(cx, w, o, if ok { "load" } else { "error" });
    xhr_tell(cx, w, o, "loadend");
}

fn xhr_send(c: &mut Call) -> JsResult<()> {
    let (body, kind) = c.body_from(c.arg(0))?;
    let v = c.field("withCredentials")?;
    let all = c.cx.truthy(v);
    let x = c.xhr()?;
    let (Some(url), 1, false) = (x.url.clone(), x.state, x.sent) else {
        return c.fail("InvalidStateError", "The object's state must be OPENED.");
    };
    x.sent = true;
    let (method, mut headers, blocking) = (x.method.clone(), x.headers.clone(), x.blocking);
    let has_body = body.is_some() && !matches!(method.as_str(), "GET" | "HEAD");
    if let Some(k) = kind.filter(|_| has_body && headers.get("content-type").is_none()) {
        headers.set("content-type", k);
    }
    let shown = url.to_string();
    let f = Fetch {
        method,
        headers,
        body: Wire(body.filter(|_| has_body).unwrap_or_default()),
        mode: Mode::Cors,
        credentials: if all {
            Credentials::Include
        } else {
            Credentials::SameOrigin
        },
        ..c.s().request(url, Destination::Empty, None)
    };
    let me = c.me;
    if blocking {
        let (host, document, here) = {
            let s = c.s();
            (s.host.clone(), s.id, s.of_this_process(&f))
        };
        let r = here.unwrap_or_else(|| match host.ask(Question::Fetch { document, fetch: f }) {
            Answer::Fetched { result } => result,
            _ => Err(lb_net::Error::Offline),
        });
        c.cx.restart_time(super::TIME_LIMIT);
        let bad = r.is_err();
        let w = c.w.clone();
        xhr_done(c.cx, &w, me, r);
        return if bad {
            c.fail("NetworkError", &format!("Failed to load '{shown}'."))
        } else {
            Ok(())
        };
    }
    let held = c.cx.global_handle(me);
    let ticket = send(&c.w, f, move |cx, w, r| {
        if let Err(e) = &r {
            failed(cx, w, &shown, e);
        }
        if let Some(o) = held.get().as_object() {
            xhr_done(cx, w, o, r);
        }
    });
    c.xhr()?.ticket = ticket;
    let w = c.w.clone();
    xhr_tell(c.cx, &w, me, "loadstart");
    if let Some(ms) = c.field("timeout")?.as_number().filter(|t| *t > 0.0) {
        let held = c.cx.global_handle(me);
        let f = c.cx.new_closure("", 0, move |cx, _| {
            let (Some(o), Some(w)) = (held.get().as_object(), super::core::world(cx)) else {
                return Ok(Value::UNDEFINED);
            };
            let now = if let Some(Net::Xhr(x)) = net_mut(cx, o) {
                x.ticket
            } else {
                None
            };
            if let Some(t) = now.filter(|t| Some(*t) == ticket) {
                cancel(&w, t);
                xhr_state(cx, &w, o, 4);
                xhr_tell(cx, &w, o, "timeout");
                xhr_tell(cx, &w, o, "loadend");
            }
            Ok(Value::UNDEFINED)
        });
        let args = c.cx.new_array(vec![]);
        let t = super::Timer {
            call: c.cx.global_handle(f),
            args: c.cx.global_handle(args),
            every: None,
            depth: 1,
        };
        c.w.web.add_timer(Duration::from_millis(ms as u64), t);
    }
    Ok(())
}

fn xhr_text(c: &mut Call) -> JsResult<String> {
    let x = c.xhr()?;
    let charset = x
        .head
        .as_ref()
        .and_then(|h| h.headers.get("content-type"))
        .and_then(Mime::parse)
        .and_then(|m| m.charset);
    Ok(decode_text(&x.body, charset.as_deref(), "UTF-8"))
}

/// The members of what has a body.
macro_rules! body {
    ($s:ident $c:ident) => {
        members!($s $c
            get "bodyUsed" { $c.body_used()? }
            get "body" { $c.body_stream()? }
            fun "formData" 0 { $c.read_as("formData")? }
            fun "blob" 0 { $c.read_as("blob")? }
        );
    };
}
macro_rules! readable {
    ($s:ident $c:ident) => {
        members!($s $c
            fun "text" 0 { $c.read_as("text")? }
            fun "arrayBuffer" 0 { $c.read_as("arrayBuffer")? }
            fun "bytes" 0 { $c.read_as("bytes")? }
        );
    };
}
macro_rules! pairs {
    ($s:ident $c:ident) => {
        members!($s $c
            iter { $c.walk_pairs("entries")? }
            fun "entries" 0 { $c.walk_pairs("entries")? }
            fun "keys" 0 { $c.walk_pairs("keys")? }
            fun "values" 0 { $c.walk_pairs("values")? }
            fun "forEach" 1 { $c.for_each()?; }
        );
    };
}

pub fn classes(t: &mut Table) {
    class!(t, "URL", "", |c| {
        new 1 {
            let (t, base) = (c.str(0)?, c.opt_str(1)?);
            let base = match base {
                Some(b) => match b.parse::<Url>() { Ok(b) => Some(b), Err(_) => return Err(c.cx.type_error("Invalid base URL")) },
                None => None,
            };
            match Url::parse(&t, base.as_ref()) {
                Ok(u) => c.build("URL", Data::Net(Net::Url(u)))?,
                Err(_) => return Err(c.cx.type_error(format!("Invalid URL: '{t}'"))),
            }
        }
        rw "href" { want!(c, Net::Url(u) => u.to_string()) } {
            let t = c.str(0)?;
            match t.parse::<Url>() { Ok(n) => c.url_mut(|u| *u = n)?, Err(_) => return Err(c.cx.type_error("Invalid URL")) }
        }
        get "origin" { want!(c, Net::Url(u) => u.origin().to_string()) }
        rw "protocol" { want!(c, Net::Url(u) => format!("{}:", u.scheme())) } { let v = c.str(0)?; c.url_mut(|u| u.set_protocol(&v))?; }
        rw "username" { want!(c, Net::Url(u) => u.username().to_string()) } { let v = c.str(0)?; c.url_mut(|u| u.set_username(&v))?; }
        rw "password" { want!(c, Net::Url(u) => u.password().to_string()) } { let v = c.str(0)?; c.url_mut(|u| u.set_password(&v))?; }
        rw "host" { want!(c, Net::Url(u) => u.host_and_port()) } { let v = c.str(0)?; c.url_mut(|u| u.set_host(&v))?; }
        rw "hostname" { want!(c, Net::Url(u) => u.hostname()) } { let v = c.str(0)?; c.url_mut(|u| u.set_hostname(&v))?; }
        rw "port" { want!(c, Net::Url(u) => u.port().map_or(String::new(), |p| p.to_string())) } { let v = c.str(0)?; c.url_mut(|u| u.set_port(&v))?; }
        rw "pathname" { want!(c, Net::Url(u) => u.path()) } { let v = c.str(0)?; c.url_mut(|u| u.set_path(&v))?; }
        rw "search" { want!(c, Net::Url(u) => with_mark('?', u.query())) } { let v = c.str(0)?; c.url_mut(|u| u.set_query(&v))?; }
        rw "hash" { want!(c, Net::Url(u) => with_mark('#', u.fragment())) } { let v = c.str(0)?; c.url_mut(|u| u.set_fragment(&v))?; }
        get "searchParams" {
            let old = c.field("searchParams")?;
            if old.is_undefined() {
                let q = want!(c, Net::Url(u) => form_parse(u.query().unwrap_or_default()));
                let p = c.make("URLSearchParams", Data::Net(Net::Params(q)))?;
                if let Some(d) = c.cx.host_mut::<Obj>(p) { d.fields = vec![("url", c.me.into())]; }
                c.set_field("searchParams", p)?;
                p.into()
            } else { old }
        }
        fun "toString" 0 { want!(c, Net::Url(u) => u.to_string()) }
        fun "toJSON" 0 { want!(c, Net::Url(u) => u.to_string()) }
        stat "canParse" 1 { let (t, b) = (c.str(0)?, c.opt_str(1)?); parse_with(&t, b.as_deref()).is_some() }
        stat "parse" 1 {
            let (t, b) = (c.str(0)?, c.opt_str(1)?);
            match parse_with(&t, b.as_deref()) { Some(u) => Some(c.make("URL", Data::Net(Net::Url(u)))?), None => None }
        }
        stat "createObjectURL" 1 {
            let v = c.arg(0);
            let Some(Net::Blob { bytes, kind }) = net(c.cx, v) else { return Err(c.cx.type_error("parameter 1 is not of type 'Blob'")) };
            let (bytes, kind) = (bytes.clone(), kind.clone());
            match super::blobs::make(&c.w, bytes, kind) { Some(u) => u, None => return c.fail("OperationError", "There are no random numbers.") }
        }
        stat "revokeObjectURL" 1 { let u = c.str(0)?; super::blobs::revoke(&c.w, &u); }
    });
    class!(t, "URLSearchParams", "", |c| {
        new 0 {
            let v = c.arg(0);
            let all = if v.is_undefined() { vec![] } else if v.is_object() { c.pairs(v)? } else {
                let t = c.str(0)?;
                form_parse(t.strip_prefix('?').unwrap_or(&t))
            };
            c.build("URLSearchParams", Data::Net(Net::Params(all)))?
        }
        get "size" { want!(c, Net::Params(p) => p.len()) }
        fun "get" 1 { let k = c.str(0)?; want!(c, Net::Params(p) => p.iter().find(|x| x.0 == k).map(|x| x.1.clone())) }
        fun "getAll" 1 { let k = c.str(0)?; want!(c, Net::Params(p) => p.iter().filter(|x| x.0 == k).map(|x| x.1.clone()).collect::<Vec<_>>()) }
        fun "has" 1 { let (k, v) = (c.str(0)?, c.opt_str(1)?); want!(c, Net::Params(p) => p.iter().any(|x| x.0 == k && v.as_ref().is_none_or(|v| x.1 == *v))) }
        fun "append" 2 { let e = (c.str(0)?, c.str(1)?); c.change_params(|p| p.push(e))?; }
        fun "set" 2 { let (k, v) = (c.str(0)?, c.str(1)?); c.change_params(|p| put(p, k, v))?; }
        fun "delete" 1 { let (k, v) = (c.str(0)?, c.opt_str(1)?); c.change_params(|p| p.retain(|x| x.0 != k || v.as_ref().is_some_and(|v| x.1 != *v)))?; }
        fun "sort" 0 { c.change_params(|p| p.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16())))?; }
        fun "toString" 0 { want!(c, Net::Params(p) => form_serialize(p.iter().map(|(k, v)| (k.as_str(), v.as_str())))) }
    } + pairs);
    class!(t, "Headers", "", |c| {
        new 0 {
            let mut all = Headers::default();
            for (k, v) in c.pairs(c.arg(0))? { c.add_header(&mut all, &k, &v)?; }
            c.build("Headers", Data::Net(Net::Headers { all, fixed: false }))?
        }
        fun "get" 1 { let k = c.str(0)?; want!(c, Net::Headers { all, .. } => all.joined(&k)) }
        fun "has" 1 { let k = c.str(0)?; want!(c, Net::Headers { all, .. } => all.get(&k).is_some()) }
        fun "getSetCookie" 0 { Vec::<String>::new() }
        fun "append" 2 {
            let (k, v) = (c.str(0)?, c.str(1)?);
            let mut h = c.own_headers()?;
            c.add_header(&mut h, &k, &v)?;
            want!(c, Net::Headers { all, .. } => *all = h);
        }
        fun "set" 2 {
            let (k, v) = (c.str(0)?, c.str(1)?);
            let mut h = c.own_headers()?;
            h.remove(&k);
            c.add_header(&mut h, &k, &v)?;
            want!(c, Net::Headers { all, .. } => *all = h);
        }
        fun "delete" 1 { let k = c.str(0)?; c.own_headers()?; want!(c, Net::Headers { all, .. } => all.remove(&k)); }
    } + pairs);
    class!(t, "FormData", "", |c| {
        new 0 {
            let form = c.opt_node_arg(0)?;
            let by = c.opt_node_arg(1)?;
            let mut all = form.map(|f| c.s().entries(f, by)).unwrap_or_default();
            if let Some(f) = form { all = ask_entries(c.cx, &c.w.clone(), f, all); }
            c.build("FormData", Data::Net(Net::Form(all)))?
        }
        fun "append" 2 { let (k, v) = (c.str(0)?, c.form_entry(1)?); want!(c, Net::Form(f) => f.push((k, v))); }
        fun "set" 2 {
            let (k, v) = (c.str(0)?, c.form_entry(1)?);
            want!(c, Net::Form(f) => {
                let at = f.iter().position(|x| x.0 == k);
                f.retain(|x| x.0 != k);
                f.insert(at.unwrap_or(f.len()).min(f.len()), (k, v));
            });
        }
        fun "get" 1 { let k = c.str(0)?; let e = want!(c, Net::Form(f) => f.iter().find(|x| x.0 == k).map(|x| x.1.clone())); match e { Some(e) => c.entry_js(e)?, None => Value::NULL } }
        fun "getAll" 1 {
            let k = c.str(0)?;
            let all: Vec<Entry> = want!(c, Net::Form(f) => f.iter().filter(|x| x.0 == k).map(|x| x.1.clone()).collect());
            all.into_iter().map(|e| c.entry_js(e)).collect::<JsResult<Vec<_>>>()?
        }
        fun "has" 1 { let k = c.str(0)?; want!(c, Net::Form(f) => f.iter().any(|x| x.0 == k)) }
        fun "delete" 1 { let k = c.str(0)?; want!(c, Net::Form(f) => f.retain(|x| x.0 != k)); }
    } + pairs);
    class!(t, "Blob", "", |c| {
        new 0 {
            let (bytes, _) = c.blob_parts()?;
            let kind = c.option_str(1, "type")?.unwrap_or_default().to_ascii_lowercase();
            c.build("Blob", Data::Net(Net::Blob { bytes, kind }))?
        }
        get "size" { want!(c, Net::Blob { bytes, .. } => bytes.len()) }
        get "type" { want!(c, Net::Blob { kind, .. } => kind.clone()) }
        fun "slice" 0 {
            let len = want!(c, Net::Blob { bytes, .. } => bytes.len()) as i64;
            let at = |v: i32| (if v < 0 { len + i64::from(v) } else { i64::from(v) }).clamp(0, len) as usize;
            let a = at(c.int(0)?);
            let b = if c.arg(1).is_undefined() { len as usize } else { at(c.int(1)?) };
            let kind = c.opt_str(2)?.unwrap_or_default();
            let bytes = want!(c, Net::Blob { bytes, .. } => Arc::new(bytes.get(a..b).unwrap_or_default().to_vec()));
            c.make("Blob", Data::Net(Net::Blob { bytes, kind }))?
        }
        fun "stream" 0 { let b = want!(c, Net::Blob { bytes, .. } => bytes.clone()); stream::of_bytes(c, b)? }
    } + readable);
    class!(t, "File", "Blob", |c| {
        new 2 {
            let (bytes, _) = c.blob_parts()?;
            let kind = c.option_str(2, "type")?.unwrap_or_default().to_ascii_lowercase();
            let name = { let t = c.str(1)?; c.cx.string(&t) };
            let when = c.option(2, "lastModified")?;
            let when = if when.is_undefined() {
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
            } else { c.cx.to_number(when)? };
            let o = c.build("File", Data::Net(Net::Blob { bytes, kind }))?;
            if let Some(d) = c.cx.host_mut::<Obj>(o) { d.fields = vec![("name", name.into()), ("lastModified", Value::number(when))]; }
            o
        }
        field "name", "lastModified";
    });
    class!(t, "FileReader", "EventTarget", |c| {
        new 0 { let o = c.build("FileReader", Data::Plain)?; if let Some(d) = c.cx.host_mut::<Obj>(o) { d.fields = vec![("result", Value::NULL), ("readyState", Value::ZERO), ("error", Value::NULL)]; } o }
        field "result", "readyState", "error";
        fun "readAsText" 1 { read_file(c, "text")?; }
        fun "readAsDataURL" 1 { read_file(c, "url")?; }
        fun "readAsArrayBuffer" 1 { read_file(c, "buffer")?; }
        fun "abort" 0 { }
        on "load", "loadstart", "loadend", "progress", "error", "abort";
    });
    class!(t, "Request", "", |c| {
        new 1 { let o = c.build("Request", Data::Net(Net::Body { body: Body::None, used: false }))?; c.request(o)?; o }
        field "url", "method", "mode", "credentials", "cache", "redirect", "referrer", "referrerPolicy", "integrity", "headers", "signal";
        get "destination" { "" }
        fun "clone" 0 { copy_message(c, "Request")? }
        fun "json" 0 { c.read_as("json")? }
    } + body + readable);
    class!(t, "Response", "", |c| {
        new 0 {
            let made = stream::is(c, c.arg(0))?;
            let (body, kind) = match made {
                Some(_) => (Body::Stream(None), None),
                None => { let (b, k) = c.body_from(c.arg(0))?; (b.into(), k) }
            };
            let v = c.option(1, "status")?;
            let status = if v.is_undefined() { 200.0 } else { c.cx.to_number(v)? };
            if !(200.0..=599.0).contains(&status) { return Err(c.cx.range_error("The status provided is outside the range [200, 599].")); }
            let text = c.option_str(1, "statusText")?.unwrap_or_default();
            let mut all = Headers::default();
            let h = c.option(1, "headers")?;
            for (k, v) in c.pairs(h)? { c.add_header(&mut all, &k, &v)?; }
            if let Some(k) = kind.filter(|_| all.get("content-type").is_none()) { all.set("content-type", k); }
            let h = c.make("Headers", Data::Net(Net::Headers { all, fixed: false }))?;
            let o = c.build("Response", Data::Net(Net::Body { body, used: false }))?;
            let w = c.w.clone();
            let mut fields = vec![("url", "".js(c.cx, &w)?), ("status", Value::number(status)), ("statusText", text.js(c.cx, &w)?),
                ("headers", h.into()), ("type", "default".js(c.cx, &w)?), ("redirected", Value::FALSE)];
            if let Some(s) = made { fields.push(("stream", s.into())); }
            if let Some(d) = c.cx.host_mut::<Obj>(o) { d.fields = fields; }
            o
        }
        field "url", "status", "statusText", "headers", "type", "redirected";
        get "ok" { let s = c.field("status")?.as_number().unwrap_or(0.0); (200.0..300.0).contains(&s) }
        fun "clone" 0 { copy_message(c, "Response")? }
        fun "json" 0 { c.read_as("json")? }
        stat "json" 1 {
            let t = c.cx.stringify_json(c.arg(0))?.unwrap_or_default();
            let head = Head { url: c.s().url.clone(), status: 200, status_text: String::new(), headers: Headers(vec![("content-type".into(), "application/json".into())]),
                tainting: Tainting::Basic, redirected: false, from_cache: false, security: None };
            response(c.cx, &c.w.clone(), &head, Body::Whole(Arc::new(t.into_bytes())))?
        }
    } + body + readable);
    class!(t, "XMLHttpRequestEventTarget", "EventTarget", |c| {
        on "load", "loadstart", "loadend", "progress", "error", "abort", "timeout";
    });
    class!(
        t,
        "XMLHttpRequestUpload",
        "XMLHttpRequestEventTarget",
        |c| {}
    );
    class!(t, "XMLHttpRequest", "XMLHttpRequestEventTarget", |c| {
        new 0 { c.build("XMLHttpRequest", Data::Net(Net::Xhr(Box::default())))? }
        num "UNSENT" = 0, "OPENED" = 1, "HEADERS_RECEIVED" = 2, "LOADING" = 3, "DONE" = 4;
        on "readystatechange";
        rw "timeout" { let v = c.field("timeout")?; if v.is_undefined() { Value::ZERO } else { v } } { let v = c.arg(0); c.set_field("timeout", v)?; }
        rw "withCredentials" { let v = c.field("withCredentials")?; c.cx.truthy(v) } { let v = c.yes(0); c.set_field("withCredentials", v)?; }
        rw "responseType" { let v = c.field("responseType")?; if v.is_undefined() { c.cx.string("").into() } else { v } } { let v = c.arg(0); c.set_field("responseType", v)?; }
        get "readyState" { u32::from(c.xhr()?.state) }
        get "upload" {
            let old = c.field("upload")?;
            if old.is_undefined() { let u = c.make("XMLHttpRequestUpload", Data::Plain)?; c.set_field("upload", u)?; u.into() } else { old }
        }
        get "status" { c.xhr()?.head.as_ref().map_or(0, |h| u32::from(h.status)) }
        get "statusText" { c.xhr()?.head.as_ref().map_or(String::new(), |h| h.status_text.clone()) }
        get "responseURL" { c.xhr()?.head.as_ref().map_or(String::new(), |h| h.url.without_fragment().to_string()) }
        get "responseText" { xhr_text(c)? }
        get "responseXML" { None::<bool> }
        get "response" {
            let kind = c.field("responseType")?;
            let kind = if kind.is_undefined() { String::new() } else { c.cx.to_rust_string(kind)? };
            let (done, body) = { let x = c.xhr()?; (x.state == 4 && x.head.is_some(), x.body.clone()) };
            match kind.as_str() {
                "" | "text" => { let t = xhr_text(c)?; t.js(c.cx, &c.w.clone())? }
                _ if !done => Value::NULL,
                _ => {
                    let old = c.field("made")?;
                    if !old.is_undefined() { return Ok(old); }
                    let v = match kind.as_str() {
                        "json" => c.cx.parse_json(&String::from_utf8_lossy(strip_mark(&body))).unwrap_or(Value::NULL),
                        "arraybuffer" => c.cx.new_array_buffer(body.to_vec()).into(),
                        "blob" => {
                            let kind = c.xhr()?.head.as_ref().and_then(|h| h.headers.get("content-type")).unwrap_or_default().to_string();
                            c.make("Blob", Data::Net(Net::Blob { bytes: body, kind }))?.into()
                        }
                        _ => Value::NULL,
                    };
                    c.set_field("made", v)?;
                    v
                }
            }
        }
        fun "open" 2 {
            let (method, t) = (c.str(0)?, c.str(1)?);
            let blocking = c.a.len() > 2 && !c.yes(2);
            let url = c.s().resolve(&t);
            if url.is_none() { return c.fail("SyntaxError", &format!("Failed to open '{t}': Invalid URL")); }
            if !lb_net::is_token(&method) { return c.fail("SyntaxError", &format!("'{method}' is not a valid HTTP method.")); }
            let old = c.xhr()?.ticket.take();
            if let Some(o) = old { cancel(&c.w, o); }
            **match net_mut(c.cx, c.me) { Some(Net::Xhr(x)) => x, _ => return Ok(()) } = Xhr { method: method.to_ascii_uppercase(), url, blocking, ..Xhr::default() };
            c.set_field("made", Value::UNDEFINED)?;
            xhr_state(c.cx, &c.w.clone(), c.me, 1);
        }
        fun "setRequestHeader" 2 {
            let (k, v) = (c.str(0)?, c.str(1)?);
            if c.xhr()?.state != 1 { return c.fail("InvalidStateError", "The object's state must be OPENED."); }
            if !forbidden(&k) {
                let mut h = std::mem::take(&mut c.xhr()?.headers);
                let r = c.add_header(&mut h, &k, &v);
                c.xhr()?.headers = h;
                r?;
            }
        }
        fun "overrideMimeType" 1 { let k = c.str(0)?; c.xhr()?.kind = Some(k); }
        fun "getResponseHeader" 1 { let k = c.str(0)?; c.xhr()?.head.as_ref().filter(|_| !k.eq_ignore_ascii_case("set-cookie")).and_then(|h| h.headers.joined(&k)) }
        fun "getAllResponseHeaders" 0 {
            let mut all: Vec<String> = c.xhr()?.head.as_ref().map(|h| h.headers.0.iter()
                .filter(|h| !h.0.eq_ignore_ascii_case("set-cookie")).map(|(k, v)| format!("{}: {v}\r\n", k.to_ascii_lowercase())).collect()).unwrap_or_default();
            all.sort();
            all.concat()
        }
        fun "send" 0 { xhr_send(c)?; }
        fun "abort" 0 {
            let t = c.xhr()?.ticket.take();
            if let Some(t) = t {
                cancel(&c.w, t);
                let w = c.w.clone();
                xhr_state(c.cx, &w, c.me, 4);
                xhr_tell(c.cx, &w, c.me, "abort");
                xhr_tell(c.cx, &w, c.me, "loadend");
                c.xhr()?.state = 0;
            }
        }
    });
    class!(t, "TextEncoder", "", |c| {
        new 0 { c.build("TextEncoder", Data::Plain)? }
        get "encoding" { "utf-8" }
        fun "encode" 0 { let t = c.opt_str(0)?.unwrap_or_default(); c.cx.new_typed_array(ElemType::U8, t.into_bytes()) }
        fun "encodeInto" 2 {
            let t = c.str(0)?;
            let to = c.arg(1);
            let Some(b) = c.cx.bytes_mut(to) else { return Err(c.cx.type_error("parameter 2 is not of type 'Uint8Array'")) };
            let (mut read, mut written) = (0, 0);
            for ch in t.chars() {
                if written + ch.len_utf8() > b.len() { break; }
                ch.encode_utf8(&mut b[written..]);
                written += ch.len_utf8();
                read += ch.len_utf16();
            }
            let o = c.cx.new_object();
            c.cx.set_str(o, "read", read)?;
            c.cx.set_str(o, "written", written)?;
            o
        }
    });
    class!(t, "TextDecoder", "", |c| {
        new 0 {
            let name = c.opt_str(0)?.unwrap_or_else(|| "utf-8".into());
            let Some(label) = encoding_rs::Encoding::for_label(name.as_bytes()) else {
                return Err(c.cx.range_error(format!("The encoding label provided ('{name}') is invalid.")));
            };
            let (f, b) = (c.option(1, "fatal")?, c.option(1, "ignoreBOM")?);
            let (fatal, bom) = (c.cx.truthy(f), c.cx.truthy(b));
            c.build("TextDecoder", Data::Net(Net::Decoder { label, fatal, bom, state: None }))?
        }
        get "encoding" { want!(c, Net::Decoder { label, .. } => label.name().to_ascii_lowercase()) }
        get "fatal" { want!(c, Net::Decoder { fatal, .. } => *fatal) }
        get "ignoreBOM" { want!(c, Net::Decoder { bom, .. } => *bom) }
        fun "decode" 0 {
            let v = c.arg(0);
            let bytes = c.cx.bytes(v).unwrap_or_default().to_vec();
            let more = c.option(1, "stream")?;
            let more = c.cx.truthy(more);
            let (text, bad) = want!(c, Net::Decoder { label, bom, state, .. } => {
                let mut d = state.take().unwrap_or_else(|| Box::new(if *bom { label.new_decoder_without_bom_handling() } else { label.new_decoder_with_bom_removal() }));
                let mut out = String::with_capacity(d.max_utf8_buffer_length(bytes.len()).unwrap_or(0));
                let (_, _, bad) = d.decode_to_string(&bytes, &mut out, !more);
                if more { *state = Some(d); }
                (out, bad)
            });
            let fatal = want!(c, Net::Decoder { fatal, .. } => *fatal);
            if bad && fatal { return Err(c.cx.type_error("The encoded data was not valid.")); }
            text
        }
    });
}

impl Call<'_> {
    fn own_headers(&mut self) -> JsResult<Headers> {
        let (h, fixed) = want!(self, Net::Headers { all, fixed } => (all.clone(), *fixed));
        if fixed {
            Err(self.cx.type_error("Headers are immutable"))
        } else {
            Ok(h)
        }
    }
}

fn put(p: &mut Vec<(String, String)>, k: String, v: String) {
    let at = p.iter().position(|x| x.0 == k);
    p.retain(|x| x.0 != k);
    p.insert(at.unwrap_or(p.len()).min(p.len()), (k, v));
}

fn parse_with(t: &str, base: Option<&str>) -> Option<Url> {
    let base = match base {
        Some(b) => Some(b.parse::<Url>().ok()?),
        None => None,
    };
    Url::parse(t, base.as_ref()).ok()
}

fn copy_message(c: &mut Call, class: &str) -> JsResult<Object> {
    if c.body_used()? {
        return Err(c.cx.type_error("body is already used"));
    }
    let body = want!(c, Net::Body { body, .. } => body.clone());
    let (body, stream) = match body {
        Body::Flow(t) => (Body::Flow(feed::copy(&c.w, &t)), None),
        Body::Stream(b) => {
            let s = c.field("stream")?;
            if stream::unusable(c.cx, &c.w, s)? {
                return Err(c.cx.type_error("body is already used"));
            }
            let (one, other) = stream::tee(c.cx, &c.w, s)?;
            c.set_field("stream", one)?;
            (Body::Stream(b), Some(other))
        }
        b => (b, None),
    };
    let mut fields = c.obj()?.fields.clone();
    let h = c.field("headers")?;
    if let Some(Net::Headers { all, fixed }) = net(c.cx, h) {
        let new = Net::Headers {
            all: all.clone(),
            fixed: *fixed,
        };
        let new = c.make("Headers", Data::Net(new))?;
        fields
            .iter_mut()
            .filter(|f| f.0 == "headers")
            .for_each(|f| f.1 = new.into());
    }
    if let Some(s) = stream {
        fields.retain(|f| f.0 != "stream");
        fields.push(("stream", s));
    }
    let o = c.make(class, Data::Net(Net::Body { body, used: false }))?;
    if let Some(d) = c.cx.host_mut::<Obj>(o) {
        d.fields = fields;
    }
    Ok(o)
}

fn read_file(c: &mut Call, how: &'static str) -> JsResult<()> {
    let v = c.arg(0);
    let Some(Net::Blob { bytes, kind }) = net(c.cx, v) else {
        return Err(c.cx.type_error("parameter 1 is not of type 'Blob'"));
    };
    let (bytes, kind) = (bytes.clone(), kind.clone());
    c.set_field("readyState", 1)?;
    let me = c.cx.global_handle(c.me);
    c.w.web.later(move |cx, w| {
        let Some(o) = me.get().as_object() else {
            return;
        };
        let r = match how {
            "text" => cx
                .string(&String::from_utf8_lossy(strip_mark(&bytes)))
                .into(),
            "buffer" => cx.new_array_buffer(bytes.to_vec()).into(),
            _ => {
                let kind = if kind.is_empty() {
                    "application/octet-stream"
                } else {
                    &kind
                };
                cx.string(&format!(
                    "data:{kind};base64,{}",
                    super::window::base64(&bytes)
                ))
                .into()
            }
        };
        if let Some(d) = cx.host_mut::<Obj>(o) {
            d.set_field("result", r);
            d.set_field("readyState", Value::int(2));
        }
        for n in ["load", "loadend"] {
            let r = event::simple(cx, w, "ProgressEvent", n, vec![], false)
                .and_then(|e| event::dispatch(cx, w, Place::Object(o), e));
            if let Err(e) = r {
                event::report(cx, w, e);
            }
        }
    });
    Ok(())
}
