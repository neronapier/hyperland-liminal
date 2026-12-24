//! What there is of a document apart from its scripts: tree, styles, layout, what it has asked for and what the
//! person has done with it.
use crate::{
    images,
    protocol::{Answer, Fetch, Host, Question, ToShell, View},
    wire::Blob,
};
use lb_css::{Engine, Environment, MediaList, Stylesheet, style::ContainerType};
use lb_dom::{Document, NodeData, NodeId};
use lb_gfx::{DisplayList, PixelRect, Pixmap, Point, Renderer};
use lb_layout::{Input, Layout, Marks, Picture, Resources, Scroll, Size, TextPosition};
use lb_net::{
    CacheMode, Credentials, Destination, Head, Headers, Mode, Redirect, Request, Url,
    csp::{Inline, Policies},
    mime,
};
use lb_text::Fonts;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// Of a page, and all at once: a page with more is not waiting for an answer, it is attacking.
const MAX_REQUESTS: usize = 2000;
/// Imports inside imports.
const MAX_IMPORTS: usize = 200;
/// A style sheet that does not arrive does not keep the window blank for longer.
const PATIENCE: Duration = Duration::from_secs(3);

/// Who asked for what is on its way.
#[derive(Debug)]
pub enum Purpose {
    Sheet {
        key: String,
    },
    Image {
        key: String,
    },
    Font {
        info: Box<lb_text::FaceInfo>,
        rest: Vec<FontSource>,
    },
    Script {
        node: NodeId,
    },
    /// `<link rel=preload>` that is not a sheet: it only stays in the cache, and whoever listens finds out.
    Preload {
        node: NodeId,
    },
    /// That of the tab. Nothing waits for it.
    Icon,
    /// What an `<iframe>` shows.
    Frame {
        node: NodeId,
        key: String,
    },
    /// Something of a script: `fetch`, `XMLHttpRequest`, a module.
    Script2 {
        ticket: u64,
    },
}

#[derive(Clone, Debug)]
pub enum FontSource {
    Local(String),
    Url(Url),
}

pub enum Slot<T> {
    Loading,
    Ready(T),
    Failed,
}

impl<T> Slot<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(v) => Some(v),
            _ => None,
        }
    }
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
}

const MAX_CONTAINER_TURNS: usize = 4;

/// A `<style>` or a `<link rel=stylesheet>`.
pub struct Sheet {
    pub node: NodeId,
    /// Whose shadow tree it is in: it only counts inside.
    pub host: Option<NodeId>,
    /// Of its text or of its address: whether it is still the same.
    mark: u64,
    /// In `State::sheet_files`, if it comes from outside.
    pub key: Option<String>,
    /// The one of a `<style>`, or one that a script has changed.
    pub own: Option<Arc<Stylesheet>>,
}

#[derive(Clone, Default, Debug)]
pub struct Field {
    pub value: String,
    /// The person or a script have written in it: its attribute no longer counts.
    pub dirty: bool,
    /// Where the selection starts and where the caret is, in bytes.
    pub selection: (usize, usize),
    pub undo: Vec<(String, usize)>,
    pub redo: Vec<(String, usize)>,
    /// Value when it was entered, to know whether there has to be a `change`.
    pub before: String,
    /// The last one to write was the person: only then does its length matter.
    pub written: bool,
}

/// What layout asks for.
#[derive(Default)]
pub struct Shown {
    pub images: HashMap<String, Slot<Picture>>,
    pub of_node: HashMap<NodeId, (String, f32)>,
    /// Images of other sites: they can be seen, but what a canvas makes of them cannot be read.
    pub foreign: HashSet<String>,
    pub drawn: HashMap<NodeId, Picture>,
    pub fields: HashMap<NodeId, Field>,
    pub checked: HashMap<NodeId, bool>,
    pub files: HashMap<NodeId, crate::files::Chosen>,
    /// The dates that are being written.
    pub parts: HashMap<NodeId, crate::parts::Parts>,
    pub base: Option<Url>,
    pub focus: Option<NodeId>,
}

/// The address in a style: relative to its sheet, or to the document if it is inside of it.
pub fn css_url(u: &lb_css::Url, base: &Url) -> Option<Url> {
    match &u.base {
        Some(b) => b.parse::<Url>().ok()?.join(&u.text).ok(),
        None => base.join(&u.text).ok(),
    }
}

impl Shown {
    pub fn css_key(&self, u: &lb_css::Url) -> Option<String> {
        Some(
            css_url(u, self.base.as_ref()?)?
                .without_fragment()
                .to_string(),
        )
    }
}

impl Resources for Shown {
    fn picture(&self, node: NodeId) -> Option<Picture> {
        if let Some(p) = self.drawn.get(&node) {
            return Some(p.clone());
        }
        let (key, density) = self.of_node.get(&node)?;
        let mut p = self.images.get(key)?.ready()?.clone();
        if *density != 1.0 {
            p.width = p.width.map(|w| w / density);
            p.height = p.height.map(|h| h / density);
        }
        Some(p)
    }
    fn picture_at(&self, url: &lb_css::Url) -> Option<Picture> {
        self.images.get(&self.css_key(url)?)?.ready().cloned()
    }
    fn value(&self, node: NodeId) -> Option<String> {
        if let Some((_, f)) = self.files.get(&node) {
            return Some(match &f[..] {
                [one] => one.name.clone(),
                all if crate::web::window::language() == "es" => {
                    format!("{} archivos", all.len())
                }
                all => format!("{} files", all.len()),
            });
        }
        if let Some(p) = self.parts.get(&node) {
            return Some(p.text());
        }
        self.fields
            .get(&node)
            .filter(|f| f.dirty)
            .map(|f| f.value.clone())
    }
    fn editing(&self, node: NodeId) -> bool {
        self.focus == Some(node)
    }
    fn checked(&self, node: NodeId) -> Option<bool> {
        self.checked.get(&node).copied()
    }
}

/// The measures that styles need, from the real fonts.
struct Measurer(Fonts);

impl lb_css::FontMetrics for Measurer {
    fn measure(&self, font: &lb_css::style::Font) -> lb_css::Measures {
        let s = self.0.select(&crate::fonts::query(font));
        let m = s.metrics();
        lb_css::Measures {
            x_height: m.x_height,
            cap_height: m.cap_height,
            zero: m.zero,
            ideograph: m.ideograph,
            line_height: m.line_height(),
        }
    }
}

thread_local! {
    static NO_SCRIPTS: Arc<Stylesheet> =
        Arc::new(Stylesheet::parse("noscript{display:none!important}", lb_css::Origin::Browser));
    /// The number of the last request. Pages inside others share it: the answers come all together.
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

pub fn next_number() -> u64 {
    NEXT.set(NEXT.get() + 1);
    NEXT.get()
}

pub type Reply = Result<(Head, crate::wire::Blob), lb_net::Error>;

/// What was taken out of the file of an image and has not been drawn for this long is let go: at its size on the
/// screen, it is kept apart.
const UNUSED_PIXELS: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(200);

pub struct State {
    /// Answers that did not have to go out to look for.
    pub ready: Vec<(u64, Reply)>,
    pub host: Rc<dyn Host>,
    /// Its number, to tell its messages from those of the one before.
    pub id: u64,
    pub head: Head,
    pub url: Url,
    pub base: Url,
    pub encoding: &'static str,
    pub doc: Document,
    pub scripting: bool,
    /// In a sandbox: it is not of any origin.
    pub apart: bool,
    /// The one that wrote it, if it is an `<iframe srcdoc>`: its origin is that one's.
    pub writer: Option<Url>,
    /// And where its addresses start from.
    pub outer_base: Option<Url>,
    pub policies: Policies,
    pub fonts: Fonts,

    pub engine: Engine,
    pub style_state: lb_css::State,
    pub said: HashMap<NodeId, crate::forms::Said>,
    pub sheets: Vec<Sheet>,
    /// Those whose shadow tree has sheets of its own.
    shadow_hosts: HashSet<NodeId>,
    pub(crate) sheet_files: HashMap<String, Slot<Arc<Stylesheet>>>,
    /// The address of each `<link rel=preload>`, that is asked for once.
    preloads: HashMap<NodeId, String>,
    /// The `<link>` that have what they asked for because it was here already, and if it is any good.
    pub(crate) links_ready: Vec<(NodeId, bool)>,
    pub(crate) sheets_changed: bool,
    /// Sheets with a `media` attribute: the one that arrived, the attribute and the result, always the same one so
    /// that the rules are not made again.
    limited: Vec<(Arc<Stylesheet>, String, Arc<Stylesheet>)>,
    /// Those of `new CSSStyleSheet()`, and who uses which.
    pub(crate) made_sheets: Vec<Arc<Stylesheet>>,
    pub(crate) adopted: Vec<(Option<NodeId>, Vec<u64>)>,
    pub shown: Shown,
    faces: HashSet<String>,
    seen_meta: HashSet<NodeId>,
    synced: u64,

    pub layout: Layout,
    laid: u64,
    /// Something that layout depends on and is not in the document has changed.
    pub stale_layout: bool,
    pub motions: crate::motion::Motions,
    /// Which layout this is: one more each time it is made again.
    pub layout_turn: u64,
    pub stale_style: bool,
    pub stale_paint: bool,

    pub view: View,
    pub scroll: Scroll,
    pub glide: Option<Glide>,
    pub selection: Option<(TextPosition, TextPosition)>,
    pub caret_on: bool,
    pub editing: crate::edit::Editing,
    /// The caret has moved: what is around has to scroll until it is seen.
    pub follow_caret: bool,
    pub found: Vec<(TextPosition, TextPosition)>,

    pub pending: HashMap<u64, Purpose>,
    pub born: Instant,
    pub title: String,
    pub icon: Option<Url>,
    pub refresh: Option<(Instant, Url)>,

    renderer: Renderer,
    /// The layout, the place and the moment when the images around were last made ready.
    looked: (u64, f32, Option<Instant>),
    /// How many broken images there were the last time that they were looked for.
    broken_seen: u64,
    pub pixmap: Pixmap,
    list: DisplayList,
    pub overlay: Option<DisplayList>,
    /// How far it was when it was left, coming back to it.
    pub restore: Option<Point>,
    /// The `#fragment` it was opened with: what loads on top moves it, and it has to go on being seen.
    pub aim: Option<String>,
    pub(crate) scrollers: Vec<NodeId>,
    pub(crate) videos: Vec<NodeId>,
    told_caret: Option<lb_gfx::Rect>,
}

/// Scrolling on its way to where it has to stop.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    pub node: Option<NodeId>,
    pub from: Point,
    pub to: Point,
    pub start: Instant,
    pub time: Duration,
}

pub fn attribute<'a>(doc: &'a Document, node: NodeId, name: &str) -> Option<&'a str> {
    doc.element(node)?.attribute(name)
}

pub fn has_attribute(doc: &Document, node: NodeId, name: &str) -> bool {
    attribute(doc, node, name).is_some()
}

pub fn tag(doc: &Document, node: NodeId) -> &str {
    doc.element(node).map_or("", |e| e.name.as_str())
}

fn mark(parts: &[&str]) -> u64 {
    let mut h = DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

impl State {
    pub fn new(
        host: Rc<dyn Host>,
        id: u64,
        head: Head,
        fonts: &Fonts,
        view: View,
        scripting: bool,
    ) -> Self {
        NEXT.set(NEXT.get().max(id << 32));
        let mut policies = Policies::default();
        for h in head.headers.all("content-security-policy") {
            policies.add(h, false);
        }
        let fonts = fonts.for_page();
        let mut s = Self {
            ready: vec![],
            host,
            id,
            url: head.url.clone(),
            base: head.url.clone(),
            head,
            encoding: "UTF-8",
            doc: Document::new(),
            scripting: scripting && policies.sandbox_allows("allow-scripts"),
            apart: !policies.sandbox_allows("allow-same-origin"),
            writer: None,
            outer_base: None,
            policies,
            engine: Engine::new(environment(&view, &fonts)),
            fonts,
            style_state: lb_css::State::default(),
            sheets: vec![],
            shadow_hosts: HashSet::new(),
            sheet_files: HashMap::new(),
            preloads: HashMap::new(),
            links_ready: vec![],
            sheets_changed: true,
            limited: vec![],
            made_sheets: vec![],
            adopted: vec![],
            shown: Shown::default(),
            said: HashMap::new(),
            faces: HashSet::new(),
            seen_meta: HashSet::new(),
            synced: u64::MAX,
            layout: Layout::default(),
            laid: u64::MAX,
            stale_layout: true,
            motions: Default::default(),
            layout_turn: 0,
            stale_style: true,
            stale_paint: true,
            view,
            scroll: Scroll::default(),
            glide: None,
            selection: None,
            caret_on: true,
            editing: Default::default(),
            follow_caret: false,
            found: vec![],
            pending: HashMap::new(),
            born: Instant::now(),
            title: String::new(),
            icon: None,
            refresh: None,
            renderer: Renderer::new(),
            looked: (0, 0.0, None),
            broken_seen: 0,
            pixmap: Pixmap::default(),
            list: DisplayList::default(),
            overlay: None,
            restore: None,
            aim: None,
            scrollers: vec![],
            videos: vec![],
            told_caret: None,
        };
        s.shown.base = Some(s.base.clone());
        s
    }

    pub fn viewport(&self) -> Size {
        Size {
            width: (self.view.width / self.view.zoom).max(1.0),
            height: (self.view.height / self.view.zoom).max(1.0),
        }
    }

    pub fn set_view(&mut self, view: View) {
        if view == self.view {
            return;
        }
        let same = View {
            visible: self.view.visible,
            focused: self.view.focused,
            ..view
        } == self.view;
        self.view = view;
        if !same {
            self.engine.set_environment(environment(&view, &self.fonts));
            // Fonts that are only for some windows.
            self.sheets_changed = true;
            self.stale_style = true;
            self.stale_layout = true;
        }
        self.stale_paint = true;
    }

    /// For photos of whole pages: there is more room to lay out and draw, but for the styles the window is as it was. If
    /// not, whatever measures `100vh` would grow too.
    pub fn show_more(&mut self, height: f32) {
        self.view.height = height;
        self.stale_layout = true;
        self.stale_paint = true;
    }

    // --- Asking for things.

    pub fn origin_text(&self) -> String {
        if self.apart {
            "null".into()
        } else {
            self.rights().origin().to_string()
        }
    }

    /// The address whose permissions it has.
    pub fn rights(&self) -> &Url {
        self.writer.as_ref().unwrap_or(&self.url)
    }

    pub fn resolve(&self, text: &str) -> Option<Url> {
        self.base.join(text).ok()
    }

    pub fn fetch(&mut self, fetch: Fetch, purpose: Purpose) -> Option<u64> {
        self.ask(fetch, purpose, false)
    }
    /// Its answer comes in pieces.
    pub fn fetch_flow(&mut self, fetch: Fetch, purpose: Purpose) -> Option<u64> {
        self.ask(fetch, purpose, true)
    }
    fn ask(&mut self, fetch: Fetch, purpose: Purpose, flows: bool) -> Option<u64> {
        if self.pending.len() >= MAX_REQUESTS {
            return None;
        }
        let id = next_number();
        self.pending.insert(id, purpose);
        if let Some(r) = self.of_this_process(&fetch) {
            self.ready.push((id, r));
            return Some(id);
        }
        let document = self.id;
        self.host.send(if flows {
            ToShell::Flow {
                id,
                document,
                fetch,
            }
        } else {
            ToShell::Fetch {
                id,
                document,
                fetch,
            }
        });
        Some(id)
    }

    /// The answer to what is asked of a `blob:`, that nobody else knows.
    pub fn of_this_process(&self, f: &Fetch) -> Option<Reply> {
        if f.url.scheme() != "blob" {
            return None;
        }
        let allowed =
            self.policies
                .allows_request(f.destination, &f.url, self.rights(), &f.nonce, false);
        Some(if !allowed {
            Err(lb_net::Error::Blocked(lb_net::Blocked::Csp))
        } else {
            crate::web::blobs::find(self, &f.url).ok_or(lb_net::Error::InvalidUrl)
        })
    }

    /// What an element loads: with `crossorigin`, asking for permission to read it.
    pub fn request(&self, url: Url, destination: Destination, node: Option<NodeId>) -> Fetch {
        let get = |n: &str| node.and_then(|x| attribute(&self.doc, x, n));
        let font = destination == Destination::Font;
        let (mode, credentials) = match get("crossorigin") {
            Some(c) if c.eq_ignore_ascii_case("use-credentials") => {
                (Mode::Cors, Credentials::Include)
            }
            Some(_) => (Mode::Cors, Credentials::SameOrigin),
            None if font => (Mode::Cors, Credentials::SameOrigin),
            None => (Mode::NoCors, Credentials::Include),
        };
        let r = Request::get(url);
        Fetch {
            url: r.url,
            method: r.method,
            headers: Headers::default(),
            body: Blob::default(),
            destination,
            mode,
            credentials,
            redirect: Redirect::Follow,
            cache: CacheMode::Default,
            referrer: get("referrerpolicy").and_then(lb_net::ReferrerPolicy::parse),
            nonce: get("nonce").unwrap_or_default().into(),
            by: None,
        }
    }

    pub fn cookies(&self) -> String {
        match self.host.ask(Question::Cookies { document: self.id }) {
            Answer::Text { text } => text.unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn load_image(&mut self, url: &Url, node: Option<NodeId>) -> String {
        let key = url.without_fragment().to_string();
        if !self.shown.images.contains_key(&key) {
            self.shown.images.insert(key.clone(), Slot::Loading);
            let f = self.request(url.clone(), Destination::Image, node);
            if self.fetch(f, Purpose::Image { key: key.clone() }).is_none() {
                self.shown.images.insert(key.clone(), Slot::Failed);
            }
        }
        key
    }

    pub fn image_arrived(&mut self, key: &str, result: Option<(&Head, &[u8])>) -> bool {
        let picture = result.filter(|(_, b)| !b.is_empty()).and_then(|(h, b)| {
            images::decode(b, &mime::of(&h.headers, b).essence, 1.0, &self.fonts)
        });
        if result.is_some_and(|(h, _)| h.tainting == lb_net::Tainting::Opaque) {
            self.shown.foreign.insert(key.into());
        }
        let ok = picture.is_some();
        self.shown
            .images
            .insert(key.into(), picture.map_or(Slot::Failed, Slot::Ready));
        self.stale_layout = true;
        ok
    }

    /// The photos that have turned out to be broken are like those that never came: with their `alt`.
    pub(crate) fn drop_broken(&mut self) {
        let now = lb_gfx::broken_images();
        if std::mem::replace(&mut self.broken_seen, now) == now {
            return;
        }
        for slot in self.shown.images.values_mut() {
            if let Slot::Ready(p) = slot
                && let lb_layout::Content::Pixels(i) = &p.content
                && i.is_broken()
            {
                *slot = Slot::Failed;
                self.stale_layout = true;
            }
        }
    }

    pub fn sheet_arrived(&mut self, key: &str, result: Option<(&Head, &[u8])>) -> bool {
        let quirks = self.doc.quirks == lb_dom::QuirksMode::Quirks;
        let good = result.filter(|(h, _)| {
            let kind = h.headers.get("content-type").and_then(mime::Mime::parse);
            let css = kind.as_ref().is_none_or(|m| m.essence == "text/css");
            (h.ok() || h.url.scheme() != "http" && h.status == 200)
                && (css || (quirks && h.url.origin() == self.url.origin()))
        });
        if result.is_some_and(|(h, _)| h.tainting == lb_net::Tainting::Opaque) {
            self.shown.foreign.insert(key.into());
        }
        let slot = match good {
            Some((h, b)) => {
                let charset = h
                    .headers
                    .get("content-type")
                    .and_then(mime::Mime::parse)
                    .and_then(|m| m.charset);
                let text = decode_text(b, charset.as_deref(), self.encoding);
                let url = Some(h.url.to_string().into());
                Slot::Ready(Arc::new(Stylesheet::parse_from(
                    &text,
                    lb_css::Origin::Author,
                    url,
                    quirks,
                )))
            }
            None => Slot::Failed,
        };
        let ok = slot.ready().is_some();
        self.sheet_files.insert(key.into(), slot);
        self.sheets_changed = true;
        self.stale_style = true;
        ok
    }

    pub fn sheets_loading(&self) -> bool {
        (self.sheet_files.iter())
            .filter(|(_, s)| s.is_loading())
            // Nothing waits for one that is only being brought forward.
            .any(|(k, _)| {
                !self.preloads.values().any(|p| p == k) || !self.links_to_sheet(k).is_empty()
            })
    }

    pub fn is_loading(&self) -> bool {
        self.pending
            .values()
            .any(|p| !matches!(p, Purpose::Script2 { .. } | Purpose::Icon))
    }

    /// Whether what there is can already be shown without everything jumping afterwards.
    pub fn can_paint(&self) -> bool {
        !self.sheets_loading() || self.born.elapsed() > PATIENCE
    }

    // --- What the document says.

    /// Goes through the document for what it needs from outside. It costs little, so it is done after any change
    /// instead of following each one.
    pub fn sync(&mut self) {
        if self.synced == self.doc.version() {
            return;
        }
        self.synced = self.doc.version();
        let mut nodes = vec![];
        let mut trees = vec![(None, self.doc.root())];
        while let Some((host, root)) = trees.pop() {
            for n in self.doc.subtree(root) {
                if let Some(s) = self.doc.shadow(n) {
                    trees.push((Some(n), s.root));
                }
                let wanted = match tag(&self.doc, n) {
                    "style" | "link" | "img" | "input" | "video" => true,
                    "base" | "meta" | "title" => host.is_none(),
                    _ => false,
                };
                if wanted {
                    nodes.push((host, n));
                }
            }
        }
        let base = nodes
            .iter()
            .filter(|n| tag(&self.doc, n.1) == "base")
            .find_map(|n| attribute(&self.doc, n.1, "href"))
            .and_then(|h| self.url.join(h).ok())
            .filter(|b| {
                !matches!(b.scheme(), "data" | "javascript")
                    && self.policies.allows("base-uri", b, &self.url, "", false)
            })
            .unwrap_or_else(|| self.outer_base.as_ref().unwrap_or(&self.url).clone());
        if base != self.base {
            self.shown.base = Some(base.clone());
            self.base = base;
        }
        self.videos = (nodes.iter().map(|n| n.1))
            .filter(|n| tag(&self.doc, *n) == "video")
            .collect();
        let marks = |l: &[Sheet]| l.iter().map(|s| (s.node, s.mark)).collect::<Vec<_>>();
        // Before those that stay are taken from the list.
        let before = marks(&self.sheets);
        let (mut sheets, mut title, mut icon) = (vec![], None, None);
        for (host, n) in nodes {
            match tag(&self.doc, n) {
                "style" => sheets.extend(self.sync_style(n).map(|s| Sheet { host, ..s })),
                "link" => {
                    let rel = attribute(&self.doc, n, "rel")
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let has = |w: &str| rel.split_ascii_whitespace().any(|r| r == w);
                    if has("stylesheet") && !has("alternate") {
                        sheets.extend(self.sync_link(n).map(|s| Sheet { host, ..s }));
                    } else if has("preload") {
                        self.sync_preload(n);
                    } else if has("icon") && host.is_none() {
                        icon = attribute(&self.doc, n, "href")
                            .and_then(|h| self.resolve(h))
                            .or(icon);
                    }
                }
                "img" => self.sync_image(n),
                "input" => {
                    if attribute(&self.doc, n, "type")
                        .is_some_and(|t| t.eq_ignore_ascii_case("image"))
                    {
                        self.sync_image(n);
                    }
                }
                "video" => {
                    if let Some(u) = attribute(&self.doc, n, "poster").and_then(|p| self.resolve(p))
                    {
                        let key = self.load_image(&u, Some(n));
                        self.shown.of_node.insert(n, (key, 1.0));
                    }
                }
                "meta" => self.sync_meta(n),
                "title"
                    if title.is_none()
                        && self
                            .doc
                            .element(n)
                            .is_some_and(|e| e.namespace == lb_dom::Namespace::Html) =>
                {
                    title = Some(self.doc.text(n));
                }
                _ => {}
            }
        }
        let now = marks(&sheets);
        if now != before {
            self.sheets_changed = true;
            for s in &sheets {
                let slot = s.key.as_ref().and_then(|k| self.sheet_files.get(k));
                if let Some(slot) = slot.filter(|s| !s.is_loading())
                    && !before.contains(&(s.node, s.mark))
                {
                    self.links_ready.push((s.node, slot.ready().is_some()));
                }
            }
        }
        self.sheets = sheets;
        let title = title
            .unwrap_or_default()
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title != self.title {
            self.title.clone_from(&title);
            self.host.send(ToShell::Title { title });
        }
        if let Some(url) = icon
            && self.icon.as_ref() != Some(&url)
        {
            self.ask_icon(url);
        }
    }

    pub fn ask_icon(&mut self, url: Url) {
        self.icon = Some(url.clone());
        let f = self.request(url, Destination::Image, None);
        self.fetch(f, Purpose::Icon);
    }

    pub fn icon_arrived(&mut self, result: Option<(&Head, &[u8])>) {
        const SIDE: u32 = 32;
        let Some(p) = result
            .filter(|(h, b)| (h.ok() || h.url.scheme() != "http") && !b.is_empty())
            .and_then(|(h, b)| {
                images::decode(b, &mime::of(&h.headers, b).essence, 1.0, &self.fonts)
            })
        else {
            return;
        };
        if let lb_layout::Content::Pixels(i) = &p.content
            && i.pixels().is_empty()
        {
            return;
        }
        let side = SIDE as f32;
        let full = lb_gfx::Rect::new(0.0, 0.0, side, side);
        let mut list = DisplayList::default();
        match p.content {
            lb_layout::Content::Pixels(image) => list.items.push(lb_gfx::Item::Image {
                rect: full,
                source: lb_gfx::Rect::new(0.0, 0.0, image.width as f32, image.height as f32),
                image,
                sampling: lb_gfx::Sampling::Smooth,
            }),
            lb_layout::Content::Drawing(d, size) => {
                let k = side / size.width.max(size.height).max(1.0);
                list.items.push(lb_gfx::Item::PushLayer {
                    opacity: 1.0,
                    transform: lb_gfx::Transform::scale(k, k),
                    blend: lb_gfx::Blend::Normal,
                    filters: vec![],
                });
                list.items.extend(d.items.iter().cloned());
                list.items.push(lb_gfx::Item::Pop);
            }
        }
        let mut out = Pixmap::new(SIDE, SIDE);
        self.renderer.draw(&list, &mut out, 1.0, None);
        let pixels: Vec<u8> = out.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        self.host.send(ToShell::Icon {
            pixels: Blob(pixels.into()),
        });
    }

    fn sync_style(&mut self, n: NodeId) -> Option<Sheet> {
        let kind = attribute(&self.doc, n, "type").unwrap_or_default();
        if !kind.is_empty() && !kind.eq_ignore_ascii_case("text/css") {
            return None;
        }
        let text = self.doc.text(n);
        let media = attribute(&self.doc, n, "media")
            .unwrap_or_default()
            .to_string();
        let mark = mark(&[&text, &media]);
        if let Some(i) = self
            .sheets
            .iter()
            .position(|s| s.node == n && s.mark == mark)
        {
            return Some(self.sheets.swap_remove(i));
        }
        let nonce = attribute(&self.doc, n, "nonce").unwrap_or_default();
        if !self.policies.allows_inline(Inline::Style, nonce, &text) {
            return None;
        }
        self.sheets_changed = true;
        // Some libraries make the element again with the same text each time they draw.
        let same = self
            .sheets
            .iter()
            .find(|s| s.key.is_none() && s.mark == mark)
            .and_then(|s| s.own.clone());
        let own = same.unwrap_or_else(|| {
            Arc::new(Stylesheet::parse_from(
                &text,
                lb_css::Origin::Author,
                None,
                self.doc.quirks == lb_dom::QuirksMode::Quirks,
            ))
        });
        Some(Sheet {
            node: n,
            host: None,
            mark,
            key: None,
            own: Some(own),
        })
    }

    fn sync_link(&mut self, n: NodeId) -> Option<Sheet> {
        if has_attribute(&self.doc, n, "disabled") {
            return None;
        }
        let href = attribute(&self.doc, n, "href").filter(|h| !h.trim().is_empty())?;
        let url = self.resolve(href)?;
        let media = attribute(&self.doc, n, "media").unwrap_or_default();
        let key = url.without_fragment().to_string();
        let mark = mark(&[&key, media]);
        if let Some(i) = self
            .sheets
            .iter()
            .position(|s| s.node == n && s.mark == mark && s.own.is_some())
        {
            return Some(self.sheets.swap_remove(i));
        }
        self.load_sheet(&url, Some(n));
        Some(Sheet {
            node: n,
            host: None,
            mark,
            key: Some(key),
            own: None,
        })
    }

    /// Pages use it to load a sheet without stopping: in its `load` it becomes one.
    fn sync_preload(&mut self, n: NodeId) {
        let kind = match attribute(&self.doc, n, "as").map(str::to_ascii_lowercase) {
            Some(k) if k == "style" => Destination::Style,
            Some(k) if k == "script" => Destination::Script,
            Some(k) if k == "image" => Destination::Image,
            Some(k) if k == "font" => Destination::Font,
            Some(k) if k == "fetch" => Destination::Empty,
            _ => return,
        };
        let href = attribute(&self.doc, n, "href").filter(|h| !h.trim().is_empty());
        let Some(url) = href.and_then(|h| self.resolve(h)) else {
            return;
        };
        let env = self.engine.environment();
        let media = attribute(&self.doc, n, "media");
        // Only for the cache it is not worth it: it will be asked for when it is needed.
        let heard = has_attribute(&self.doc, n, "onload") || kind == Destination::Style;
        if !heard
            || self.preloads.len() > MAX_IMPORTS
            || media.is_some_and(|m| !MediaList::parse(m).matches(env))
        {
            return;
        }
        let key = url.without_fragment().to_string();
        if self.preloads.insert(n, key.clone()).as_ref() == Some(&key) {
            return;
        }
        if kind == Destination::Style {
            match self.sheet_files.get(&key) {
                Some(s) if !s.is_loading() => {
                    self.links_ready.push((n, s.ready().is_some()));
                }
                Some(_) => {}
                None => self.load_sheet(&url, Some(n)),
            }
            return;
        }
        let mut f = self.request(url, kind, Some(n));
        if kind == Destination::Font || has_attribute(&self.doc, n, "crossorigin") {
            f.mode = lb_net::Mode::Cors;
        }
        if self.fetch(f, Purpose::Preload { node: n }).is_none() {
            self.links_ready.push((n, false));
        }
    }

    fn load_sheet(&mut self, url: &Url, node: Option<NodeId>) {
        let key = url.without_fragment().to_string();
        if self.sheet_files.contains_key(&key) || self.sheet_files.len() > MAX_IMPORTS {
            return;
        }
        self.sheet_files.insert(key.clone(), Slot::Loading);
        let f = self.request(url.clone(), Destination::Style, node);
        if self.fetch(f, Purpose::Sheet { key: key.clone() }).is_none() {
            self.sheet_files.insert(key, Slot::Failed);
        }
    }

    pub fn sync_image(&mut self, n: NodeId) {
        let env = self.engine.environment();
        let get = |x: NodeId, a: &str| attribute(&self.doc, x, a);
        let source = lb_css::picture_source(&self.doc, n, env);
        let chosen = source.and_then(|s| {
            images::choose(
                get(s, "srcset").unwrap_or_default(),
                get(s, "sizes"),
                None,
                env,
            )
        });
        let chosen = chosen.or_else(|| {
            images::choose(
                get(n, "srcset").unwrap_or_default(),
                get(n, "sizes"),
                get(n, "src"),
                env,
            )
        });
        let Some((url, density)) = chosen.and_then(|(u, d)| Some((self.resolve(&u)?, d))) else {
            self.shown.of_node.remove(&n);
            return;
        };
        let key = self.load_image(&url, Some(n));
        self.shown.of_node.insert(n, (key, density));
    }

    fn sync_meta(&mut self, n: NodeId) {
        if !self.seen_meta.insert(n) {
            return;
        }
        let content = attribute(&self.doc, n, "content")
            .unwrap_or_default()
            .to_string();
        let name = attribute(&self.doc, n, "name").unwrap_or_default();
        if name.eq_ignore_ascii_case("referrer")
            && let Some(policy) = lb_net::ReferrerPolicy::parse(&content)
        {
            self.host.send(ToShell::Referrer {
                document: self.id,
                policy,
            });
        }
        match attribute(&self.doc, n, "http-equiv")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "content-security-policy" => {
                self.policies.add(&content, true);
                self.host.send(ToShell::Policy {
                    document: self.id,
                    text: content,
                });
            }
            "refresh" => {
                let (time, rest) = content.split_once([';', ',']).unwrap_or((&content, ""));
                let rest = rest.trim();
                let target = match rest.split_once('=') {
                    Some((k, v)) if k.trim().eq_ignore_ascii_case("url") => {
                        v.trim().trim_matches(['"', '\''])
                    }
                    _ => rest,
                };
                if let Ok(t) = time.trim().parse::<f32>()
                    && t >= 0.0
                    && let Some(u) = self.resolve(target)
                    && u.scheme() != "javascript"
                {
                    self.refresh =
                        Some((Instant::now() + Duration::from_secs_f32(t.min(86_400.0)), u));
                }
            }
            _ => {}
        }
    }

    // --- Styles, layout and painting.

    /// The sheets in order, with those they import inside, and the shadow tree they are in.
    fn collect_sheets(&mut self) -> Vec<(Option<NodeId>, Arc<Stylesheet>)> {
        type Root = (
            Option<NodeId>,
            Option<String>,
            Option<Arc<Stylesheet>>,
            Option<String>,
        );
        let roots: Vec<Root> = self
            .sheets
            .iter()
            .map(|s| {
                let media = attribute(&self.doc, s.node, "media").filter(|m| !m.trim().is_empty());
                (
                    s.host,
                    s.key.clone(),
                    s.own.clone(),
                    media.map(str::to_string),
                )
            })
            .collect();
        let mut left = MAX_IMPORTS;
        let before = std::mem::take(&mut self.limited);
        let mut out = vec![];
        for (host, key, own, media) in roots {
            let file = || {
                self.sheet_files
                    .get(key.as_ref()?)
                    .and_then(Slot::ready)
                    .cloned()
            };
            let sheet = own.or_else(file);
            let Some(sheet) = sheet else { continue };
            let mut sheet = self.with_imports(sheet, &mut key.into_iter().collect(), &mut left);
            if let Some(media) = media {
                let known = before
                    .iter()
                    .find(|(s, m, _)| Arc::ptr_eq(s, &sheet) && *m == media)
                    .map(|(_, _, limited)| limited.clone());
                let limited = known.unwrap_or_else(|| {
                    let mut limited = Stylesheet::clone(&sheet);
                    limited.media = Some(MediaList::parse(&media));
                    Arc::new(limited)
                });
                self.limited.push((sheet, media, limited.clone()));
                sheet = limited;
            }
            out.push((host, sheet));
        }
        for (host, ids) in &self.adopted {
            out.extend(
                ids.iter()
                    .filter_map(|i| Some((*host, self.made_sheets.get(*i as usize)?.clone()))),
            );
        }
        out
    }

    fn with_imports(
        &mut self,
        mut sheet: Arc<Stylesheet>,
        path: &mut Vec<String>,
        left: &mut usize,
    ) -> Arc<Stylesheet> {
        let wanted: Vec<(usize, Url)> = sheet
            .imports()
            .into_iter()
            .filter(|(_, i)| !i.unsupported)
            .filter_map(|(n, i)| Some((n, css_url(&i.url, &self.base)?)))
            .collect();
        for (n, url) in wanted {
            let key = url.without_fragment().to_string();
            if path.contains(&key) || path.len() > 16 || *left == 0 {
                continue;
            }
            *left -= 1;
            self.load_sheet(&url, None);
            if let Some(s) = self.sheet_files.get(&key).and_then(Slot::ready).cloned() {
                path.push(key);
                let s = self.with_imports(s, path, left);
                path.pop();
                Arc::make_mut(&mut sheet).set_import(n, s);
            }
        }
        sheet
    }

    fn load_faces(&mut self, sheets: &[Arc<Stylesheet>]) {
        for s in sheets {
            for f in s.font_faces(self.engine.environment()) {
                let (info, sources) = crate::fonts::face(&f, &self.base);
                if self.faces.insert(format!("{info:?}{sources:?}")) {
                    self.next_face(Box::new(info), sources);
                }
            }
        }
    }

    pub fn next_face(&mut self, info: Box<lb_text::FaceInfo>, mut sources: Vec<FontSource>) {
        while !sources.is_empty() {
            match sources.remove(0) {
                FontSource::Local(name) => {
                    if self.fonts.add_local((*info).clone(), &name) {
                        self.fonts_changed();
                        return;
                    }
                }
                FontSource::Url(u) => {
                    let f = self.request(u, Destination::Font, None);
                    self.fetch(
                        f,
                        Purpose::Font {
                            info,
                            rest: sources,
                        },
                    );
                    return;
                }
            }
        }
    }

    pub fn font_arrived(
        &mut self,
        info: Box<lb_text::FaceInfo>,
        rest: Vec<FontSource>,
        body: Option<&[u8]>,
    ) {
        let ok = body
            .and_then(|b| lb_text::unwrap_font(b.to_vec()))
            .is_some_and(|d| self.fonts.add((*info).clone(), d));
        if ok {
            self.fonts_changed();
        } else {
            self.next_face(info, rest);
        }
    }

    fn fonts_changed(&mut self) {
        self.engine
            .set_environment(environment(&self.view, &self.fonts));
        self.stale_style = true;
        self.stale_layout = true;
    }

    /// Styles up to date with the document.
    pub fn restyle(&mut self) {
        self.sync();
        if self.sheets_changed {
            let sheets = self.collect_sheets();
            let (inside, sheets): (Vec<_>, Vec<_>) =
                sheets.into_iter().partition(|s| s.0.is_some());
            let mut sheets: Vec<_> = sheets.into_iter().map(|s| s.1).collect();
            if self.scripting {
                // With scripts, what it has is only text, that nobody has to see.
                sheets.push(NO_SCRIPTS.with(Arc::clone));
            }
            self.load_faces(&sheets);
            self.engine.set_sheets(sheets);
            let mut hosts: HashMap<NodeId, Vec<Arc<Stylesheet>>> =
                self.shadow_hosts.drain().map(|h| (h, vec![])).collect();
            for (host, sheet) in inside {
                hosts.extend(host.filter(|h| !hosts.contains_key(h)).map(|h| (h, vec![])));
                if let Some(l) = host.and_then(|h| hosts.get_mut(&h)) {
                    l.push(sheet);
                }
            }
            for (host, sheets) in hosts {
                if !sheets.is_empty() {
                    self.shadow_hosts.insert(host);
                }
                self.engine.set_shadow_sheets(host, sheets);
            }
            self.sheets_changed = false;
        }
        if !self.stale_style && self.laid == self.doc.version() {
            return;
        }
        self.stale_style = false;
        self.style_state.checked.clone_from(&self.shown.checked);
        self.update_styles();
    }

    fn update_styles(&mut self) {
        if self.engine.looks_at_validity() {
            self.sync_validity();
        }
        self.stale_style = false;
        let known = self.engine.looks_at_validity();
        let changes = self.engine.update(&self.doc, &self.style_state);
        if !known && self.engine.looks_at_validity() && self.sync_validity() {
            // The sheets that ask for it have just arrived.
            self.styles_changed(&changes);
            self.stale_layout = true;
            return self.update_styles();
        }
        self.styles_changed(&changes);
        if self.laid != self.doc.version() || !changes.elements.is_empty() {
            self.stale_layout = true;
            self.laid = self.doc.version();
            for (_, _, u) in self.engine.styles().images() {
                if let Some(url) = self.shown.css_key(&u).and_then(|k| k.parse().ok()) {
                    self.load_image(&url, None);
                }
            }
        }
    }

    /// Everything up to date, for whoever asks for measures.
    pub fn relayout(&mut self) {
        self.restyle();
        let focus = self.style_state.focus;
        if self.shown.focus != focus {
            // A field cuts with an ellipsis what does not fit only while nobody writes in it.
            let field = |n| crate::forms::is_text_field(&self.doc, n);
            self.stale_layout |= self.shown.focus.is_some_and(field) || focus.is_some_and(field);
            self.shown.focus = focus;
        }
        if !std::mem::take(&mut self.stale_layout) {
            return;
        }
        let start = Instant::now();
        // Each time can change the size of the ones inside; a page could make it go on forever.
        for _ in 0..MAX_CONTAINER_TURNS {
            self.compose();
            let sizes = self.container_sizes();
            if !self.engine.set_container_sizes(sizes) {
                break;
            }
            self.update_styles();
            if !std::mem::take(&mut self.stale_layout) {
                break;
            }
        }
        if std::mem::take(&mut self.stale_layout) {
            self.compose();
        }
        self.find_scrollers();
        self.stale_paint = true;
        self.clamp_scroll();
        self.motions.spent += start.elapsed();
    }

    fn compose(&mut self) {
        self.stale_layout = false;
        self.layout_turn += 1;
        self.layout = std::mem::take(&mut self.layout).after(&Input {
            document: &self.doc,
            styles: self.engine.styles(),
            fonts: &self.fonts,
            resources: &self.shown,
            viewport: self.viewport(),
        });
    }

    /// Of the content of the elements that `@container` can ask about.
    fn container_sizes(&self) -> HashMap<NodeId, (f32, f32)> {
        let styles = self.engine.styles();
        let mut out = HashMap::new();
        let mut trees = vec![self.doc.root()];
        while let Some(root) = trees.pop() {
            for n in self.doc.subtree(root) {
                trees.extend(self.doc.shadow(n).map(|s| s.root));
                let Some(s) = styles
                    .get(n)
                    .filter(|s| s.layout.container_type != ContainerType::Normal)
                else {
                    continue;
                };
                let Some(m) = self.layout.metrics(n) else {
                    continue;
                };
                let p = |l: &lb_css::Length| l.resolve(m.client.width);
                let pad = &s.layout.padding;
                out.insert(
                    n,
                    (
                        (m.client.width - p(&pad.left) - p(&pad.right)).max(0.0),
                        (m.client.height - p(&pad.top) - p(&pad.bottom)).max(0.0),
                    ),
                );
            }
        }
        out
    }

    pub fn max_scroll(&self) -> Point {
        let (page, view) = (self.layout.page_size(), self.viewport());
        Point {
            x: (page.width - view.width).max(0.0),
            y: (page.height - view.height).max(0.0),
        }
    }

    pub fn clamp_scroll(&mut self) {
        let max = self.max_scroll();
        self.scroll.page.x = self.scroll.page.x.clamp(0.0, max.x);
        self.scroll.page.y = self.scroll.page.y.clamp(0.0, max.y);
    }

    /// Draws what has changed. `None` if everything is as it was.
    pub fn paint(&mut self) -> Option<Vec<PixelRect>> {
        // Before counting: it counts by itself.
        self.relayout();
        let start = Instant::now();
        let d = self.paint_now();
        self.motions.spent += start.elapsed();
        d
    }

    fn paint_now(&mut self) -> Option<Vec<PixelRect>> {
        self.relayout();
        let scale = self.view.scale * self.view.zoom;
        let (w, h) = (
            (self.view.width * self.view.scale).round().max(1.0) as u32,
            (self.view.height * self.view.scale).round().max(1.0) as u32,
        );
        let resized = (self.pixmap.width, self.pixmap.height) != (w, h);
        if !std::mem::take(&mut self.stale_paint) && !resized {
            return None;
        }
        let list = self.make_list();
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: w as i32,
            height: h as i32,
        };
        let damage = if resized {
            self.pixmap = Pixmap::new(w, h);
            vec![whole]
        } else {
            // What moves can end up partly outside.
            let all = self.list.damage(&list, scale);
            all.into_iter()
                .filter_map(|d| crate::draw::overlap(d, whole))
                .collect()
        };
        for zone in &damage {
            self.renderer
                .draw(&list, &mut self.pixmap, scale, Some(*zone));
        }
        self.list = list;
        lb_gfx::forget_pixels(UNUSED_PIXELS);
        self.look_ahead(w, h, scale);
        (!damage.is_empty()).then_some(damage)
    }

    /// The images of the next windows, in the direction it is moving, are made ready before they are seen.
    fn look_ahead(&mut self, w: u32, h: u32, scale: f32) {
        let (y, high) = (self.scroll.page.y, self.view.height / self.view.zoom);
        let (turn, from, at) = self.looked;
        let moved = y - from;
        let far = moved.abs() >= high / 4.0;
        // While it loads there is a new layout every moment: not each time.
        if !far && (turn == self.layout_turn || at.is_some_and(|t| t.elapsed() < LOOK_AGAIN)) {
            return;
        }
        self.looked = (self.layout_turn, y, Some(Instant::now()));
        let way = if moved < 0.0 { -high } else { high };
        let end = self.layout.page_size().height;
        let next = |n: f32| {
            let mut s = self.scroll.clone();
            s.page.y = y + way * n;
            let any = s.page.y > -high && s.page.y < end;
            any.then(|| self.layout.display_list_with(&s, &Marks::default()))
        };
        let lists: Vec<_> = [1.0, 2.0].into_iter().filter_map(next).collect();
        self.renderer.prepare(&lists, w, h, scale);
    }

    /// The same for one inside another: only if something has changed.
    pub fn list_for_frame(&mut self) -> Option<DisplayList> {
        self.relayout();
        std::mem::take(&mut self.stale_paint).then(|| self.make_list())
    }

    fn make_list(&self) -> DisplayList {
        let marks = Marks {
            selection: self.shown_selection().filter(|(a, b)| a != b),
            // The text keeps its color, so what is behind has to go well with light and with dark.
            selection_color: Some(lb_gfx::Color {
                a: 0.45,
                ..crate::draw::rgb(0x3b_82f6)
            }),
            caret: self.caret(),
        };
        let mut list = self.layout.display_list_with(&self.scroll, &marks);
        if let Some((at, long)) = self.editing.composing {
            let end = TextPosition {
                offset: at.offset + long,
                ..at
            };
            let color = self.ink_of(at.node);
            for r in self.layout.selection(&self.scroll, at, end) {
                list.items.push(lb_gfx::Item::Fill {
                    rect: lb_gfx::Rect::new(r.x, r.bottom() - 2.0, r.width, 1.0),
                    corners: Default::default(),
                    paint: lb_gfx::Paint::Solid(color),
                });
            }
        }
        self.draw_play_buttons(&mut list);
        self.draw_bars(&mut list);
        if let Some(o) = &self.overlay {
            list.items.extend(o.items.iter().cloned());
        }
        list
    }

    pub fn redraw(&mut self) {
        self.pixmap = Pixmap::default();
        self.stale_paint = true;
    }

    fn caret_place(&self) -> Option<TextPosition> {
        let (_, at) = self.selection?;
        if self.view.focused
            && let Some(f) = self.style_state.focus
            && !self.shown.fields.contains_key(&at.node)
            && self.host_of(at.node) == Some(f)
        {
            return Some(self.shown_place(at, false));
        }
        (self.view.focused
            && self.shown.fields.contains_key(&at.node)
            && self.style_state.focus == Some(at.node)
            && crate::forms::is_text_field(&self.doc, at.node))
        .then_some(at)
    }
    pub fn has_caret(&self) -> bool {
        self.caret_place().is_some()
    }
    fn caret(&self) -> Option<TextPosition> {
        // With something selected, it is not known at which of the ends to write.
        let range = self.selection.is_some_and(|(a, b)| a != b);
        self.caret_place().filter(|_| self.caret_on && !range)
    }

    fn ink_of(&self, n: NodeId) -> lb_gfx::Color {
        let of = self.doc.element(n).map(|_| n).or(self.doc.parent(n));
        let c = of.and_then(|n| self.engine.styles().get(n));
        c.map_or(crate::draw::rgb(0), |s| {
            let c = s.color(&s.text.color);
            lb_gfx::Color {
                r: c.r,
                g: c.g,
                b: c.b,
                a: c.a,
            }
        })
    }

    /// Whatever is around the caret scrolls until it is seen.
    pub fn show_caret(&mut self) {
        if !std::mem::take(&mut self.follow_caret) {
            return;
        }
        self.relayout();
        let Some(at) = self.caret_place() else { return };
        let around: Vec<NodeId> = std::iter::once(at.node)
            .chain(self.doc.ancestors(at.node))
            .collect();
        for n in around {
            let most = self.max_scroll_of(Some(n));
            if most.x <= 0.0 && most.y <= 0.0 {
                continue;
            }
            let (Some(r), Some(all), Some(m)) = (
                self.layout.caret(&self.scroll, at),
                self.layout.bounding_rect(&self.scroll, n),
                self.layout.metrics(n),
            ) else {
                continue;
            };
            // What is written in a field is cut by its padding too.
            let field = crate::forms::is_text_field(&self.doc, n);
            let pad = self.engine.styles().get(n).filter(|_| field).map(|s| {
                let p = &s.layout.padding;
                [&p.top, &p.right, &p.bottom, &p.left].map(|l| l.resolve(all.width))
            });
            let pad = pad.unwrap_or_default();
            let (left, top) = (
                all.x + m.border_widths[3] + pad[3],
                all.y + m.border_widths[0] + pad[0],
            );
            let (wide, tall) = (
                m.client.width - pad[1] - pad[3],
                m.client.height - pad[0] - pad[2],
            );
            let by = |a: f32, b: f32, from: f32, to: f32| {
                if a < from {
                    a - from
                } else {
                    (b - to).max(0.0)
                }
            };
            let old = self.scroll_of(Some(n));
            let to = lb_gfx::Point {
                x: old.x + by(r.x, r.right() + 2.0, left, left + wide),
                y: old.y + by(r.y, r.bottom(), top, top + tall),
            };
            if to != old {
                self.scroll_to(Some(n), to);
                self.relayout();
            }
        }
        if let Some(r) = self.layout.caret(&self.scroll, at) {
            self.show_rect(r);
        }
    }

    /// For the input method, that puts its window next to it.
    pub fn tell_caret(&mut self) {
        let rect = self
            .caret_place()
            .and_then(|p| self.layout.caret(&self.scroll, p));
        if rect != self.told_caret {
            self.told_caret = rect;
            let z = self.view.zoom;
            let rect = rect.map(|r| (r.x * z, (r.y * z, (r.width * z, r.height * z))));
            self.host.send(ToShell::Caret { rect });
        }
    }

    pub fn console(&self, level: u8, text: &str) {
        self.host.send(ToShell::Console {
            level,
            text: text.into(),
        });
    }

    /// Those that wait for an address, also only to have it ready.
    pub fn links_to(&self, key: &str) -> Vec<NodeId> {
        let mut out = self.links_to_sheet(key);
        let early = self.preloads.iter().filter(|p| p.1 == key);
        out.extend(early.map(|p| *p.0).filter(|n| self.doc.is_alive(*n)));
        out.sort_unstable();
        out.dedup();
        out
    }

    fn links_to_sheet(&self, key: &str) -> Vec<NodeId> {
        self.sheets
            .iter()
            .filter(|s| s.key.as_deref() == Some(key))
            .map(|s| s.node)
            .collect()
    }

    /// The nodes that something here points to, even if they are out of the document.
    pub fn held(&self) -> Vec<NodeId> {
        let st = &self.style_state;
        let mut out: Vec<NodeId> = [st.hover, st.active, st.focus, st.target]
            .into_iter()
            .flatten()
            .collect();
        out.extend(self.selection.iter().flat_map(|(a, b)| [a.node, b.node]));
        out.extend(self.editing.held());
        out.extend(self.pending.values().filter_map(|p| match p {
            Purpose::Script { node } | Purpose::Preload { node } => Some(*node),
            _ => None,
        }));
        out
    }

    /// After `Document::collect`: what was known of nodes that no longer exist.
    pub fn forget_dead(&mut self) {
        let d = &self.doc;
        self.shown.of_node.retain(|n, _| d.is_alive(*n));
        self.shown.drawn.retain(|n, _| d.is_alive(*n));
        self.shown.fields.retain(|n, _| d.is_alive(*n));
        self.shown.files.retain(|n, _| d.is_alive(*n));
        self.shown.parts.retain(|n, _| d.is_alive(*n));
        self.shown.checked.retain(|n, _| d.is_alive(*n));
        self.scroll.nodes.retain(|n, _| d.is_alive(*n));
        self.seen_meta.retain(|n| d.is_alive(*n));
        let st = &mut self.style_state;
        st.checked.retain(|n, _| d.is_alive(*n));
        st.empty_field.retain(|n, _| d.is_alive(*n));
        st.custom.retain(|n, _| d.is_alive(*n));
        self.said.retain(|n, _| d.is_alive(*n));
        for set in [
            &mut st.visited,
            &mut st.indeterminate,
            &mut st.invalid,
            &mut st.user_touched,
            &mut st.associated,
        ] {
            set.retain(|n| d.is_alive(*n));
        }
        self.found
            .retain(|(a, b)| d.is_alive(a.node) && d.is_alive(b.node));
    }

    // --- Shortcuts to the document.

    pub fn document_element(&self) -> Option<NodeId> {
        self.doc
            .children(self.doc.root())
            .find(|n| matches!(self.doc.node(*n).data, NodeData::Element(_)))
    }
    pub fn child_of_root(&self, name: &str) -> Option<NodeId> {
        self.doc
            .children(self.document_element()?)
            .find(|n| tag(&self.doc, *n) == name)
    }
    pub fn body(&self) -> Option<NodeId> {
        self.child_of_root("body")
    }
}

pub fn environment(v: &View, fonts: &Fonts) -> Environment {
    Environment {
        width: v.width / v.zoom,
        height: v.height / v.zoom,
        scale: v.scale * v.zoom,
        dark: v.dark,
        reduced_motion: v.reduced_motion,
        metrics: Arc::new(Measurer(fonts.clone())),
        ..Environment::default()
    }
}

/// The text of a sheet or of a script: a mark at its start rules, then the header, then the page.
pub fn decode_text(bytes: &[u8], charset: Option<&str>, page: &str) -> String {
    let e = charset
        .and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes()))
        .or_else(|| encoding_rs::Encoding::for_label(page.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    e.decode(bytes).0.into_owned()
}
