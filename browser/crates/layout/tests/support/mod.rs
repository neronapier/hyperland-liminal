//! Draws a page from the disk without the rest of the browser: with its sheets, images and fonts, and without scripts.
#![allow(dead_code)]
use lb_css::{Engine, Environment, FontSource, Origin, State, Stylesheet, Url, style};
use lb_dom::{Document, Namespace, NodeId};
use lb_gfx::{Image, Pixmap, Renderer};
use lb_layout::{Input, Layout, Picture, RealMetrics, Resources, Scroll, Size, svg_picture};
use lb_text::{FaceInfo, Family, Fonts, Generic};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub struct Page {
    pub document: Document,
    pub engine: Engine,
    pub fonts: Fonts,
    pub files: Files,
    pub viewport: Size,
}

/// What is asked by address, from the page at `page` and with `/` in `root`.
pub struct Files {
    page: PathBuf,
    root: PathBuf,
    fonts: Fonts,
    sources: HashMap<NodeId, String>,
    seen: RefCell<HashMap<PathBuf, Option<Picture>>>,
}

fn resolve(root: &Path, base: &Path, address: &str) -> Option<PathBuf> {
    let address = address.trim();
    let address = address.split(['?', '#']).next()?;
    if address.is_empty() || address.contains("://") || address.starts_with("//") {
        return None;
    }
    Some(match address.strip_prefix('/') {
        Some(a) => root.join(a),
        None => base.parent()?.join(address),
    })
}

fn data(address: &str) -> Option<Vec<u8>> {
    let (head, body) = address.trim().strip_prefix("data:")?.split_once(',')?;
    let mut plain = vec![];
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hex = |r| u8::from_str_radix(body.get(r)?, 16).ok();
        match b[i] {
            b'%' if hex(i + 1..i + 3).is_some() => {
                plain.extend(hex(i + 1..i + 3));
                i += 2;
            }
            c => plain.push(c),
        }
        i += 1;
    }
    if !head.ends_with(";base64") {
        return Some(plain);
    }
    let mut out = vec![];
    let (mut bits, mut n) = (0u32, 0);
    for c in plain {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

pub fn decode(bytes: &[u8], fonts: &Fonts) -> Option<Picture> {
    use image::ImageDecoder;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format();
    let reader = reader.ok().filter(|r| r.format().is_some());
    let Some(mut decoder) = reader.and_then(|r| r.into_decoder().ok()) else {
        let text = String::from_utf8_lossy(bytes);
        text.contains("<svg").then_some(())?;
        let document = lb_html::parse_str(&html_of(&text), &lb_html::Options::default());
        return svg_in(&document, fonts);
    };
    let turn = decoder.orientation().ok()?;
    let mut all = image::DynamicImage::from_decoder(decoder).ok()?;
    all.apply_orientation(turn);
    let all = all.into_rgba8();
    let image = Image {
        width: all.width(),
        height: all.height(),
        pixels: all.into_raw(),
    };
    Some(Picture::pixels(Arc::new(image), 1.0).turned(turn.to_exif()))
}

/// Without an XML parser, the drawing is taken out of an HTML page.
fn svg_in(page: &Document, fonts: &Fonts) -> Option<Picture> {
    let svg = page
        .subtree(page.root())
        .find(|n| page.element(*n).is_some_and(|e| e.name == "svg"))?;
    let mut alone = page.clone();
    let root = alone.root();
    let old: Vec<NodeId> = alone.children(root).collect();
    alone.detach(svg);
    old.into_iter().for_each(|n| alone.detach(n));
    alone.append(root, svg);
    svg_picture(&alone, fonts)
}

impl Files {
    fn load(&self, base: Option<&str>, address: &str) -> Option<Picture> {
        if let Some(d) = data(address) {
            return decode(&d, &self.fonts);
        }
        let base = base.map_or(self.page.clone(), PathBuf::from);
        let path = resolve(&self.root, &base, address)?;
        if let Some(p) = self.seen.borrow().get(&path) {
            return p.clone();
        }
        let p = std::fs::read(&path)
            .ok()
            .and_then(|b| decode(&b, &self.fonts));
        self.seen.borrow_mut().insert(path, p.clone());
        p
    }
}

impl Resources for Files {
    fn picture(&self, node: NodeId) -> Option<Picture> {
        self.load(None, self.sources.get(&node)?)
    }
    fn picture_at(&self, url: &Url) -> Option<Picture> {
        self.load(url.base.as_deref(), &url.text)
    }
}

/// XHTML enough for the HTML parser: what closes itself, closed.
fn html_of(text: &str) -> String {
    const EMPTY: [&str; 14] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr",
    ];
    let mut out = String::with_capacity(text.len());
    let text = text.replace("<svg:", "<").replace("</svg:", "</");
    let mut rest = &*text;
    if rest.trim_start().starts_with("<?xml") {
        rest = &rest[rest.find("?>").map_or(0, |i| i + 2)..];
    }
    while let Some(i) = rest.find("/>") {
        let head = &rest[..i];
        let name = head.rfind('<').map(|o| &head[o + 1..]);
        let name = name.and_then(|n| n.split(|c: char| c.is_whitespace()).next());
        out.push_str(head);
        match name {
            Some(n) if n.starts_with(|c: char| c.is_ascii_alphabetic()) && !EMPTY.contains(&n) => {
                out.push_str("></");
                out.push_str(n);
                out.push('>');
            }
            _ => out.push_str("/>"),
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out.replace("<![CDATA[", "").replace("]]>", "")
}

pub fn test_fonts() -> Fonts {
    fonts_with(None)
}

/// `mono` is the folder of a font where all the letters are as wide, and its name: there is none in the repository.
pub fn fonts_with(mono: Option<(&str, &str)>) -> Fonts {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts")];
    folders.extend(mono.map(|m| m.0.into()));
    Fonts::only(
        &folders,
        &[
            (Generic::Serif, "Noto Sans"),
            (Generic::SansSerif, "Noto Sans"),
            (Generic::Monospace, mono.map_or("Noto Sans", |m| m.1)),
        ],
    )
}

impl Page {
    pub fn open(path: &Path, root: &Path, viewport: Size, fonts: &Fonts) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let is = |ends: &[&str]| {
            path.extension()
                .is_some_and(|e| ends.iter().any(|x| e == *x))
        };
        let drawing = is(&["svg"]);
        let xml = drawing || is(&["xht", "xhtml"]);
        let document = if xml {
            let mut text = html_of(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}'));
            if drawing {
                // Its links would take the HTML parser out of the drawing.
                while let (Some(a), Some(b)) = (text.find("<metadata"), text.find("</metadata>"))
                    && a < b
                {
                    text.replace_range(a..b + 11, "");
                }
                // A drawing by itself fills the window.
                text = format!(
                    "<!DOCTYPE html><style>body{{margin:0;overflow:hidden}}body>svg{{display:block}}\
                     body>svg:not([width]){{width:100vw}}body>svg:not([height]){{height:100vh}}</style>{text}"
                );
            }
            let mut d = lb_html::parse_str(&text, &lb_html::Options::default());
            d.quirks = lb_dom::QuirksMode::NoQuirks;
            d
        } else {
            let o = lb_html::Options {
                shadow_roots: true,
                ..Default::default()
            };
            lb_html::parse(&bytes, None, &o).document
        };
        let fonts = fonts.for_page();
        let environment = Environment {
            width: viewport.width,
            height: viewport.height,
            metrics: Arc::new(RealMetrics(fonts.clone())),
            ..Environment::default()
        };
        let quirks = document.quirks == lb_dom::QuirksMode::Quirks;
        let mut sheets = vec![];
        let mut sources = HashMap::new();
        for n in document.subtree(document.root()) {
            let Some(e) = document.element(n) else {
                continue;
            };
            match (e.namespace, e.name.as_str()) {
                (_, "style") => sheets.push(sheet(
                    &document.text(n),
                    path,
                    root,
                    quirks,
                    e.attribute("media"),
                    0,
                )),
                (Namespace::Html, "link")
                    if e.attribute("rel")
                        .is_some_and(|r| r.eq_ignore_ascii_case("stylesheet")) =>
                {
                    let href = e.attribute("href").unwrap_or_default();
                    let from = match data(href) {
                        Some(d) => Some((d, path.to_owned())),
                        None => resolve(root, path, href)
                            .and_then(|p| Some((std::fs::read(&p).ok()?, p))),
                    };
                    if let Some((b, p)) = from {
                        let text = String::from_utf8_lossy(&b);
                        sheets.push(sheet(&text, &p, root, quirks, e.attribute("media"), 0));
                    }
                }
                (Namespace::Html, "img" | "input" | "object" | "embed") => {
                    let name = if e.name == "object" { "data" } else { "src" };
                    if let Some(s) = e.attribute(name) {
                        sources.insert(n, s.to_owned());
                    }
                }
                (Namespace::Html, "video") => {
                    if let Some(s) = e.attribute("poster") {
                        sources.insert(n, s.to_owned());
                    }
                }
                (Namespace::Svg, "image") => {
                    if let Some(s) = e.attribute("href").or(e.attribute("xlink:href")) {
                        sources.insert(n, s.to_owned());
                    }
                }
                _ => {}
            }
        }
        for f in sheets.iter().flat_map(|s| s.font_faces(&environment)) {
            face(&fonts, &f, path, root);
        }
        let mut engine = Engine::new(environment);
        engine.set_sheets(sheets);
        engine.update(&document, &State::default());
        Some(Self {
            files: Files {
                page: path.to_owned(),
                root: root.to_owned(),
                fonts: fonts.clone(),
                sources,
                seen: RefCell::default(),
            },
            document,
            engine,
            fonts,
            viewport,
        })
    }

    pub fn layout(&self) -> Layout {
        Layout::new(&self.input())
    }

    /// The one after `old`, once the styles know of the changes of the document.
    pub fn layout_after(&mut self, old: Layout) -> Layout {
        self.engine.update(&self.document, &State::default());
        old.after(&self.input())
    }

    /// Changes things here and there, and each time the layout made from the one before has to be the same as one made
    /// from nothing.
    pub fn shake(&mut self, times: usize, mut seed: u64) -> Result<(), String> {
        const STYLES: [&str; 16] = [
            "display:none",
            "float:left",
            "padding:7px",
            "position:absolute",
            "height:50%",
            "color:red",
            "overflow:hidden",
            "position:relative;filter:grayscale(1)",
            "display:flex",
            "margin-top:-10px",
            "clear:both",
            "width:50px",
            "display:inline",
            "font-size:30px",
            "min-height:100%",
            "columns:2",
        ];
        let mut any = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as usize % n.max(1)
        };
        let mut layout = self.layout();
        let mut seen = layout.display_list(&Scroll::default());
        let mut screen = self.paint(&layout);
        let mut told = vec![];
        for _ in 0..times {
            let d = &mut self.document;
            let all: Vec<NodeId> = d
                .subtree(d.root())
                .filter(|n| {
                    d.element(*n).is_some_and(|e| {
                        !["html", "head", "body", "style", "link", "title", "meta"]
                            .contains(&e.name.as_str())
                    })
                })
                .collect();
            if all.is_empty() {
                return Ok(());
            }
            let (a, b) = (all[any(all.len())], all[any(all.len())]);
            let what = any(6);
            let parent = d.parent(b);
            let inside = b == a || d.ancestors(b).any(|n| n == a);
            let name = d.element(a).map(|e| e.name.as_str().to_owned());
            told.push(format!("{what} {name:?}"));
            match (what, parent) {
                (0, _) => d.detach(a),
                (1, Some(p)) if !inside => _ = d.insert(p, a, Some(b)),
                (2, Some(p)) if all.len() < 3000 => {
                    let c = d.clone_node(a, true);
                    d.insert(p, c, Some(b));
                }
                (3, _) => d.insert_text(a, None, " palabras nuevas "),
                _ => {
                    let s = STYLES[any(STYLES.len())];
                    let old = d.element(a).and_then(|e| e.attribute("style"));
                    let new = format!("{};{s}", old.unwrap_or_default());
                    told.push(s.into());
                    d.set_attribute(a, "style", &new);
                }
            }
            layout = self.layout_after(layout);
            let fresh = self.layout();
            for n in self.document.subtree(self.document.root()) {
                let (x, y) = (layout.metrics(n), fresh.metrics(n));
                let near = match (&x, &y) {
                    (Some(x), Some(y)) => {
                        let (a, b) = (x.border, y.border);
                        let v = [a.x, a.y, a.width, a.height];
                        let w = [b.x, b.y, b.width, b.height];
                        v.iter()
                            .zip(w)
                            .all(|(v, w)| (v - w).abs() <= 0.02 + w.abs() * 1e-5)
                    }
                    (None, None) => true,
                    _ => false,
                };
                if !near {
                    let name = self.document.element(n).map(|e| e.name.as_str().to_owned());
                    return Err(format!("{told:?}: {name:?} {x:?} {y:?}"));
                }
            }
            let (x, y) = (self.paint(&layout), self.paint(&fresh));
            let (most, count) = differ(&x, &y);
            if count > 0 && most > 40 {
                return Err(format!("{told:?}: {count} points, up to {most}"));
            }
            // Drawing only the places that change leaves the same as drawing all of it.
            let list = layout.display_list(&Scroll::default());
            for zone in seen.damage(&list, 1.0) {
                Renderer::new().draw(&list, &mut screen, 1.0, Some(zone));
            }
            seen = list;
            let (most, count) = differ(&screen, &x);
            if count > 0 && most > 8 {
                return Err(format!("{told:?}: {count} points not drawn, up to {most}"));
            }
        }
        Ok(())
    }

    fn input(&self) -> Input<'_> {
        Input {
            document: &self.document,
            styles: self.engine.styles(),
            fonts: &self.fonts,
            resources: &self.files,
            viewport: self.viewport,
        }
    }

    pub fn draw(&self) -> Pixmap {
        self.paint(&self.layout())
    }

    pub fn paint(&self, layout: &Layout) -> Pixmap {
        let list = layout.display_list(&Scroll::default());
        let mut p = Pixmap::new(self.viewport.width as u32, self.viewport.height as u32);
        Renderer::new().draw(&list, &mut p, 1.0, None);
        p
    }

    pub fn find(&self, id: &str) -> NodeId {
        self.document
            .subtree(self.document.root())
            .find(|n| {
                self.document
                    .element(*n)
                    .is_some_and(|e| e.attribute("id") == Some(id))
            })
            .unwrap_or_else(|| panic!("#{id}"))
    }
}

fn sheet(
    text: &str,
    from: &Path,
    root: &Path,
    quirks: bool,
    media: Option<&str>,
    depth: u8,
) -> Arc<Stylesheet> {
    let wrapped;
    let text = match media {
        Some(m) if !m.trim().is_empty() => {
            wrapped = format!("@media {m} {{ {text} }}");
            &wrapped
        }
        _ => text,
    };
    let url: Arc<str> = from.to_string_lossy().into();
    let mut s = Stylesheet::parse_from(text, Origin::Author, Some(url), quirks);
    if depth < 8 {
        let found: Vec<(usize, Arc<Stylesheet>)> = s
            .imports()
            .into_iter()
            .filter_map(|(n, i)| {
                let p = resolve(root, from, &i.url.text)?;
                let b = std::fs::read(&p).ok()?;
                let text = String::from_utf8_lossy(&b).into_owned();
                Some((n, sheet(&text, &p, root, quirks, None, depth + 1)))
            })
            .collect();
        for (n, i) in found {
            s.set_import(n, i);
        }
    }
    Arc::new(s)
}

fn face(fonts: &Fonts, f: &lb_css::FontFace, page: &Path, root: &Path) {
    let info = FaceInfo {
        family: f.family.to_string(),
        weight: f.weight,
        italic: f.style != style::FontStyle::Normal,
        stretch: f.stretch,
        ranges: f.unicode_range.clone(),
    };
    for s in &f.sources {
        let FontSource::Url { url, .. } = s else {
            continue;
        };
        let bytes = data(&url.text).or_else(|| {
            let base = url.base.as_deref().map_or(page.to_owned(), PathBuf::from);
            std::fs::read(resolve(root, &base, &url.text)?).ok()
        });
        let Some(b) = bytes else { continue };
        let Some(b) = lb_text::unwrap_font(b) else {
            continue;
        };
        if fonts.add(info.clone(), b) {
            return;
        }
    }
}

pub fn save(p: &Pixmap, to: &Path) {
    let Ok(file) = std::fs::File::create(to) else {
        return;
    };
    let mut e = png::Encoder::new(file, p.width, p.height);
    e.set_color(png::ColorType::Rgb);
    if let Ok(mut w) = e.write_header() {
        let bytes: Vec<u8> = p
            .pixels
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
            .collect();
        let _ = w.write_image_data(&bytes);
    }
}

/// How many points are different, and by how much at most.
pub fn differ(a: &Pixmap, b: &Pixmap) -> (u32, usize) {
    let (mut most, mut count) = (0, 0);
    for (x, y) in a.pixels.iter().zip(&b.pixels) {
        if x == y {
            continue;
        }
        count += 1;
        for s in [16, 8, 0] {
            most = most.max((x >> s & 255).abs_diff(y >> s & 255));
        }
    }
    (most, count)
}

pub fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let t = Instant::now();
    let v = f();
    (v, t.elapsed())
}

pub fn ahem() -> Family {
    Family::Name("Ahem".into())
}
