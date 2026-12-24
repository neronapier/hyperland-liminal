//! Which fonts there are and which one a style asks for. The folders are read directly, and the preferences come from
//! the files of fontconfig, without its library.
use crate::{Face, FaceInfo, Family, Fonts, Generic, Query, lock};
use harfrust::{
    Font, Tag,
    font::{Blob, Source as Origin, attribute::Style},
};
use skrifa::raw::types::NameId;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

/// A font file cannot be larger than this.
const MOST_BYTES: u64 = 256 << 20;

pub(crate) enum Place {
    File(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

/// A face that can be used, not loaded yet.
pub(crate) struct Source {
    pub place: Place,
    pub index: u32,
    /// In lower case, with every name it has.
    pub families: Vec<String>,
    pub full_names: Vec<String>,
    pub weight: (f32, f32),
    pub stretch: (f32, f32),
    pub slanted: bool,
    pub axes: Vec<([u8; 4], f32, f32, f32)>,
    pub ranges: Vec<(u32, u32)>,
    /// Of its page: it goes before those of the system.
    pub coverage: OnceLock<Vec<(u32, u32)>>,
    data: OnceLock<Option<Arc<Vec<u8>>>>,
    /// Those already loaded, by what changes in them.
    faces: Mutex<HashMap<FaceKey, Option<Arc<Face>>>>,
}

type FaceKey = (Vec<([u8; 4], u32)>, u32, u32);

fn name_list(font: &Font, ids: &[NameId]) -> Vec<String> {
    let names = font.names();
    let mut out: Vec<String> = vec![];
    for id in ids {
        let Some(n) = names.get(*id) else { continue };
        for l in n.iter() {
            let s: String = l
                .name()
                .chars()
                .take(200)
                .collect::<String>()
                .to_lowercase();
            if !s.is_empty() && !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

/// Reads only the tables that are asked for, not the whole file.
fn lazy(path: &Path, index: u32) -> Option<Font> {
    let file = File::open(path).ok()?;
    let mut head = [0u8; 12];
    file.read_exact_at(&mut head, 0).ok()?;
    let be = |b: &[u8]| b.iter().fold(0u64, |a, v| a << 8 | *v as u64);
    let mut start = 0;
    if &head[..4] == b"ttcf" {
        if index as u64 >= be(&head[8..12]) {
            return None;
        }
        let mut o = [0u8; 4];
        file.read_exact_at(&mut o, 12 + 4 * index as u64).ok()?;
        start = be(&o);
        file.read_exact_at(&mut head, start).ok()?;
    }
    if ![0x0001_0000, 0x4f54_544f, 0x7472_7565].contains(&be(&head[..4])) {
        return None;
    }
    let mut directory = vec![0u8; be(&head[4..6]).min(512) as usize * 16];
    file.read_exact_at(&mut directory, start + 12).ok()?;
    let read = move |tag: Tag| -> Option<Blob> {
        let r = directory
            .as_chunks::<16>()
            .0
            .iter()
            .find(|r| r[..4] == tag.to_be_bytes())?;
        let (at, len) = (be(&r[8..12]), be(&r[12..16]));
        if len > MOST_BYTES {
            return None;
        }
        // Bounded by what the file has before asking for the memory.
        if at + len > file.metadata().ok()?.len() {
            return None;
        }
        let mut data = vec![0; len as usize];
        file.read_exact_at(&mut data, at).ok()?;
        Some(data.into())
    };
    let read: Arc<dyn Fn(Tag) -> Option<Blob> + Send + Sync> = Arc::new(read);
    Font::new(Origin::from(read), 0)
}

fn count(path: &Path) -> u32 {
    let mut b = [0u8; 12];
    match File::open(path).and_then(|f| f.read_exact_at(&mut b, 0)) {
        Ok(()) if &b[..4] == b"ttcf" => u32::from_be_bytes([b[8], b[9], b[10], b[11]]).min(256),
        Ok(()) => 1,
        Err(_) => 0,
    }
}

impl Source {
    fn describe(font: &Font, place: Place, index: u32) -> Self {
        let a = font.default_attributes();
        let axes: Vec<_> = font
            .axes()
            .iter()
            .take(64)
            .map(|x| {
                (
                    x.tag().to_be_bytes(),
                    x.min_value(),
                    x.default_value(),
                    x.max_value(),
                )
            })
            .collect();
        let range = |tag: &[u8; 4], v: f32, k: f32| {
            axes.iter()
                .find(|x| x.0 == *tag)
                .map_or((v, v), |x| (x.1 * k, x.3 * k))
        };
        Self {
            place,
            index,
            families: name_list(
                font,
                &[NameId::TYPOGRAPHIC_FAMILY_NAME, NameId::FAMILY_NAME],
            ),
            full_names: name_list(font, &[NameId::FULL_NAME, NameId::POSTSCRIPT_NAME]),
            weight: range(b"wght", a.weight.value(), 1.0),
            stretch: range(b"wdth", a.width.ratio(), 0.01),
            slanted: a.style != Style::Normal,
            axes,
            ranges: vec![],
            coverage: OnceLock::new(),
            data: OnceLock::new(),
            faces: Mutex::default(),
        }
    }

    fn from_file(path: &Path, index: u32) -> Option<Self> {
        let font = lazy(path, index)?;
        let s = Self::describe(&font, Place::File(path.into()), index);
        (!s.families.is_empty()).then_some(s)
    }

    pub fn from_bytes(info: FaceInfo, data: Vec<u8>) -> Option<Self> {
        let data = Arc::new(data);
        let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(Shared(data.clone()));
        let font = Font::new(Blob::from(shared), 0)?;
        if font.num_glyphs() == 0 {
            return None;
        }
        let s = Self::describe(&font, Place::Bytes(data), 0);
        Some(s.with(info))
    }

    fn with(mut self, info: FaceInfo) -> Self {
        self.families = vec![info.family.to_lowercase()];
        self.weight = info.weight;
        self.stretch = info.stretch;
        self.slanted = info.italic;
        self.ranges = info.ranges;
        self
    }

    /// The same font with what an `@font-face` says of it.
    pub fn renamed(&self, info: FaceInfo) -> Option<Self> {
        let s = match &self.place {
            Place::File(p) => Self::from_file(p, self.index)?,
            Place::Bytes(b) => return Self::from_bytes(info, b.to_vec()),
        };
        Some(s.with(info))
    }

    pub fn data(&self) -> Option<Arc<Vec<u8>>> {
        self.data
            .get_or_init(|| match &self.place {
                Place::Bytes(b) => Some(b.clone()),
                Place::File(p) => {
                    let small = std::fs::metadata(p).is_ok_and(|m| m.len() <= MOST_BYTES);
                    small.then(|| std::fs::read(p).ok().map(Arc::new)).flatten()
                }
            })
            .clone()
    }

    fn coverage(&self) -> &[(u32, u32)] {
        self.coverage.get_or_init(|| {
            let font = match &self.place {
                Place::File(p) => lazy(p, self.index),
                Place::Bytes(b) => {
                    let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(Shared(b.clone()));
                    Font::new(Blob::from(shared), 0)
                }
            };
            let Some(font) = font else { return vec![] };
            let mut all: Vec<u32> = font
                .charmap()
                .unicodes()
                .filter(|(_, g)| g.to_u32() != 0)
                .map(|(c, _)| c)
                .take(0x11_0000)
                .collect();
            all.sort_unstable();
            let mut out: Vec<(u32, u32)> = vec![];
            for c in all {
                match out.last_mut() {
                    Some(l) if c <= l.1 + 1 => l.1 = c,
                    _ => out.push((c, c)),
                }
            }
            out.shrink_to_fit();
            out
        })
    }

    pub fn covers(&self, c: char) -> bool {
        let inside = |r: &[(u32, u32)]| r.iter().any(|(a, b)| (*a..=*b).contains(&(c as u32)));
        if !self.ranges.is_empty() && !inside(&self.ranges) {
            return false;
        }
        let all = self.coverage();
        let i = all.partition_point(|r| r.1 < c as u32);
        all.get(i).is_some_and(|r| r.0 <= c as u32)
    }

    /// With the weight, the slant and the axes that the style asks for.
    pub fn face(&self, q: &Query) -> Option<Arc<Face>> {
        let axis = |t: &[u8; 4]| self.axes.iter().find(|a| a.0 == *t);
        let mut v: Vec<([u8; 4], f32)> = vec![];
        let mut set = |tag: &[u8; 4], value: f32| {
            if let Some(a) = axis(tag) {
                v.retain(|x| x.0 != *tag);
                v.push((*tag, value.clamp(a.1, a.3)));
            }
        };
        let slanted = q.italic || q.oblique.is_some();
        // What `@font-face` says it has limits what is asked of its axes.
        set(
            b"wght",
            q.weight
                .clamp(self.weight.0, self.weight.1.max(self.weight.0)),
        );
        set(
            b"wdth",
            q.stretch
                .clamp(self.stretch.0, self.stretch.1.max(self.stretch.0))
                * 100.0,
        );
        if q.optical_size {
            set(b"opsz", q.size);
        }
        let mut real_slant = self.slanted;
        if slanted && !self.slanted {
            if axis(b"ital").is_some_and(|a| a.3 >= 1.0) && q.oblique.is_none() {
                set(b"ital", 1.0);
                real_slant = true;
            } else if axis(b"slnt").is_some_and(|a| a.1 < 0.0) {
                set(b"slnt", -q.oblique.unwrap_or(14.0));
                real_slant = true;
            }
        }
        for (t, x) in &q.variations {
            set(t, *x);
        }
        let has_weight = axis(b"wght").map_or(self.weight.1, |a| a.3.min(self.weight.1));
        let bold = q.fake_bold && q.weight >= 600.0 && has_weight < 550.0;
        let slant = if slanted && !real_slant && q.fake_slant {
            q.oblique
                .unwrap_or(14.0)
                .clamp(-60.0, 60.0)
                .to_radians()
                .tan()
        } else {
            0.0
        };
        let embolden: f32 = if bold { 1.0 / 28.0 } else { 0.0 };
        let key = (
            v.iter().map(|(t, x)| (*t, x.to_bits())).collect(),
            embolden.to_bits(),
            slant.to_bits(),
        );
        let mut faces = lock(&self.faces);
        if let Some(f) = faces.get(&key) {
            return f.clone();
        }
        let face = self
            .data()
            .and_then(|d| Face::new(d, self.index, v, embolden, slant))
            .map(Arc::new);
        if faces.len() > 500 {
            faces.clear();
        }
        faces.insert(key, face.clone());
        face
    }

    /// How far it is from what is asked, by the rules of CSS: width first, then slant and then weight.
    fn distance(&self, q: &Query) -> (u32, u32, u32) {
        let out = |v: f32, (a, b): (f32, f32)| {
            if v < a {
                a - v
            } else if v > b {
                v - b
            } else {
                0.0
            }
        };
        let mut width = out(q.stretch, self.stretch) * 1000.0;
        // Narrower ones look for a narrower one first, and wider ones for a wider one.
        let narrower = self.stretch.1 < q.stretch;
        if width > 0.0 && (q.stretch <= 1.0) != narrower {
            width += 10_000.0;
        }
        let slanted = q.italic || q.oblique.is_some();
        let can = self.slanted
            || self
                .axes
                .iter()
                .any(|a| (a.0 == *b"slnt" && a.1 < 0.0) || (a.0 == *b"ital" && a.3 > 0.0));
        let slant = if slanted {
            u32::from(!can) * 2 + u32::from(!self.slanted)
        } else {
            u32::from(self.slanted)
        };
        let w = out(q.weight, self.weight);
        let lighter = self.weight.1 < q.weight;
        let weight = if w == 0.0 {
            0.0
        } else if (400.0..=500.0).contains(&q.weight) {
            // Up to 500, then the lighter ones, then the bolder ones.
            if !lighter && self.weight.0 <= 500.0 {
                w
            } else if lighter {
                1000.0 + w
            } else {
                3000.0 + w
            }
        } else if (q.weight < 400.0) == lighter {
            w
        } else {
            2000.0 + w
        };
        (width as u32, slant, weight as u32)
    }
}

/// `Arc<Vec<u8>>` seen as bytes by whoever only accepts `dyn AsRef<[u8]>`.
pub(crate) struct Shared(pub Arc<Vec<u8>>);
impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub(crate) struct System {
    pub sources: Vec<Arc<Source>>,
    pub families: HashMap<String, Vec<usize>>,
    /// What goes instead of each name, in order of preference.
    preferred: HashMap<String, Vec<String>>,
    /// One for each family, to look for loose letters.
    pub samples: OnceLock<Vec<usize>>,
}

fn generic_name(g: Generic) -> &'static str {
    match g {
        Generic::Serif => "serif",
        Generic::SansSerif => "sans-serif",
        Generic::Monospace => "monospace",
        Generic::Cursive => "cursive",
        Generic::Fantasy => "fantasy",
        Generic::SystemUi => "system-ui",
        Generic::Emoji => "emoji",
        Generic::Math => "math",
    }
}

/// Families with the same metrics, or that pages take for granted, and what usually replaces them.
const SAME: &[(&str, &[&str])] = &[
    ("arial", &["liberation sans", "arimo", "helvetica"]),
    (
        "helvetica",
        &["liberation sans", "arimo", "nimbus sans", "arial"],
    ),
    ("helvetica neue", &["liberation sans", "arimo", "arial"]),
    ("times new roman", &["liberation serif", "tinos", "times"]),
    ("times", &["liberation serif", "tinos", "nimbus roman"]),
    ("courier new", &["liberation mono", "cousine", "courier"]),
    ("courier", &["liberation mono", "cousine", "nimbus mono ps"]),
    ("georgia", &["gelasio"]),
    ("cambria", &["caladea"]),
    ("calibri", &["carlito"]),
    ("arial narrow", &["liberation sans narrow"]),
    ("verdana", &["dejavu sans"]),
];

const GENERICS: &[(&str, &[&str])] = &[
    (
        "sans-serif",
        &[
            "noto sans",
            "dejavu sans",
            "liberation sans",
            "adwaita sans",
            "cantarell",
        ],
    ),
    ("serif", &["noto serif", "dejavu serif", "liberation serif"]),
    (
        "monospace",
        &[
            "noto sans mono",
            "dejavu sans mono",
            "liberation mono",
            "adwaita mono",
            "hack",
        ],
    ),
    ("system-ui", &["sans-serif"]),
    ("cursive", &["comic neue", "sans-serif"]),
    ("fantasy", &["sans-serif"]),
    (
        "math",
        &[
            "noto sans math",
            "stix two math",
            "dejavu math tex gyre",
            "serif",
        ],
    ),
    (
        "emoji",
        &[
            "noto color emoji",
            "twemoji",
            "twitter color emoji",
            "joypixels",
        ],
    ),
];

impl System {
    pub fn installed() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let or = |k: &str, d: &str| std::env::var_os(k).map_or_else(|| home.join(d), PathBuf::from);
        let folders = [
            or("XDG_DATA_HOME", ".local/share").join("fonts"),
            home.join(".fonts"),
            "/usr/local/share/fonts".into(),
            "/usr/share/fonts".into(),
        ];
        let mut s = Self::scan(&folders);
        let mut files = vec![or("XDG_CONFIG_HOME", ".config").join("fontconfig/fonts.conf")];
        for folder in [
            or("XDG_CONFIG_HOME", ".config").join("fontconfig/conf.d"),
            "/etc/fonts/conf.d".into(),
        ] {
            let mut list: Vec<PathBuf> = std::fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "conf"))
                .collect();
            list.sort();
            files.extend(list);
        }
        for f in files {
            if let Ok(text) = std::fs::read_to_string(f) {
                read_preferences(&text, &mut s.preferred);
            }
        }
        s.complete();
        s
    }

    pub fn from_folders(folders: &[PathBuf], generics: &[(Generic, &str)]) -> Self {
        let mut s = Self::scan(folders);
        for (g, n) in generics {
            s.preferred
                .entry(generic_name(*g).into())
                .or_default()
                .push(n.to_lowercase());
        }
        s.complete();
        s
    }

    fn complete(&mut self) {
        for (list, first) in [(SAME, true), (GENERICS, false)] {
            for (name, others) in list {
                let l = self.preferred.entry((*name).into()).or_default();
                let mut new: Vec<String> = others.iter().map(|o| (*o).into()).collect();
                if first {
                    new.append(l);
                    *l = new;
                } else {
                    l.append(&mut new);
                }
            }
        }
    }

    fn scan(folders: &[PathBuf]) -> Self {
        let mut files = vec![];
        let mut seen = HashSet::new();
        let mut pending: Vec<(PathBuf, u32)> =
            folders.iter().rev().map(|f| (f.clone(), 0)).collect();
        while let Some((folder, depth)) = pending.pop() {
            // The same folder can be reached by two links.
            let real = folder.canonicalize().unwrap_or_else(|_| folder.clone());
            if depth > 12 || !seen.insert(real) {
                continue;
            }
            let mut entries: Vec<_> = std::fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            entries.sort();
            for p in entries {
                let kind = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_lowercase);
                if p.is_dir() {
                    pending.push((p, depth + 1));
                } else if matches!(kind.as_deref(), Some("ttf" | "otf" | "ttc" | "otc")) {
                    files.push(p);
                }
            }
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let part = files.len().div_ceil(threads).max(1);
        let sources: Vec<Arc<Source>> = std::thread::scope(|s| {
            let work: Vec<_> = files
                .chunks(part)
                .map(|files| {
                    s.spawn(move || {
                        files
                            .iter()
                            .flat_map(|f| {
                                (0..count(f)).filter_map(|i| Source::from_file(f, i).map(Arc::new))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            work.into_iter()
                .flat_map(|w| w.join().unwrap_or_default())
                .collect()
        });
        let mut families: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, s) in sources.iter().enumerate() {
            for f in &s.families {
                families.entry(f.clone()).or_default().push(i);
            }
        }
        Self {
            sources,
            families,
            preferred: HashMap::new(),
            samples: OnceLock::new(),
        }
    }

    /// The installed families for a name, already looked up in the preferences.
    fn resolve(&self, name: &str) -> Vec<&Vec<usize>> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        let mut pending = vec![name.to_string()];
        while let Some(n) = pending.pop() {
            if !seen.insert(n.clone()) || seen.len() > 200 {
                continue;
            }
            if let Some(f) = self.families.get(&n) {
                out.push(f);
                // Something installed with that very name needs no substitute.
                if out.len() == 1 && n == name {
                    return out;
                }
            }
            if let Some(p) = self.preferred.get(&n) {
                pending.extend(p.iter().rev().cloned());
            }
        }
        out
    }
}

/// `<alias>` and the usual form of `<match>`: what to use instead of a family.
fn read_preferences(xml: &str, out: &mut HashMap<String, Vec<String>>) {
    let mut inside: Vec<&str> = vec![];
    let (mut name, mut list) = (String::new(), vec![]);
    let mut skip = false;
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        let text = rest[..i].trim();
        let top = inside.last().copied().unwrap_or_default();
        let within = |t: &str| inside.contains(&t);
        if !text.is_empty() && (top == "family" || top == "string") {
            let text = text.to_lowercase();
            if within("prefer") || within("edit") {
                list.push(text);
            } else if inside.ends_with(&["alias", "family"]) {
                name = text;
            } else if within("test") {
                // With several, or if it asks for the opposite, it is not a mere substitution.
                skip |= !name.is_empty();
                name = text;
            }
        }
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix("!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        let Some(e) = rest.find('>') else { break };
        let tag = &rest[..e];
        rest = &rest[e + 1..];
        if let Some(close) = tag.strip_prefix('/') {
            if matches!(close, "alias" | "match") {
                if !name.is_empty() && !list.is_empty() && !skip {
                    out.entry(std::mem::take(&mut name))
                        .or_default()
                        .append(&mut list);
                }
                (name, list, skip) = (String::new(), vec![], false);
            }
            inside.pop();
        } else if !tag.starts_with(['?', '!']) && !tag.ends_with('/') {
            let word = tag.split_whitespace().next().unwrap_or_default();
            // Conditions on something other than the family are for special cases.
            let other = |k: &str| tag.contains("name=") && !tag.contains(&format!("name=\"{k}\""));
            if (word == "test" || word == "edit")
                && (other("family") || tag.contains("not_eq") || tag.contains("append"))
                || word == "match" && tag.contains("target=\"font\"")
            {
                skip = true;
            }
            inside.push(word);
        }
    }
}

impl Fonts {
    /// The faces of a family that fit the style best. A name can give several families, one after the other.
    pub(crate) fn family(&self, family: &Family, q: &Query) -> Vec<Vec<Arc<Source>>> {
        let name = match family {
            Family::Name(n) => n.to_lowercase(),
            Family::Generic(g) => generic_name(*g).into(),
        };
        if let Family::Name(_) = family {
            let page: Vec<Arc<Source>> = lock(&self.0.page)
                .iter()
                .rev()
                .filter(|s| s.families.contains(&name))
                .cloned()
                .collect();
            if let Some(best) = page.iter().map(|s| s.distance(q)).min() {
                let fit = |s: &Arc<Source>| s.distance(q) == best;
                return vec![page.into_iter().filter(fit).collect()];
            }
        }
        self.0
            .system
            .resolve(&name)
            .into_iter()
            .filter_map(|list| {
                let s = list.iter().map(|i| &self.0.system.sources[*i]);
                s.min_by_key(|s| s.distance(q)).map(|s| vec![s.clone()])
            })
            .collect()
    }

    pub(crate) fn candidates(&self, q: &Query) -> Vec<Vec<Arc<Source>>> {
        let mut out = vec![];
        for f in &q.families {
            out.extend(self.family(f, q));
        }
        out
    }

    /// Any font with this letter, the most suitable one.
    pub(crate) fn replacement(&self, c: char, q: &Query, emoji: bool) -> Option<Arc<Face>> {
        let sys = &self.0.system;
        if emoji {
            for list in self.family(&Family::Generic(Generic::Emoji), q) {
                for s in list {
                    if s.covers(c) {
                        return s.face(q);
                    }
                }
            }
        }
        let serif = q
            .families
            .iter()
            .any(|f| matches!(f, Family::Generic(Generic::Serif)));
        let mono = q
            .families
            .iter()
            .any(|f| matches!(f, Family::Generic(Generic::Monospace)));
        let samples = sys.samples.get_or_init(|| {
            let mut one: HashMap<&str, usize> = HashMap::new();
            let plain = Query::default();
            for (i, s) in sys.sources.iter().enumerate() {
                let Some(f) = s.families.first() else {
                    continue;
                };
                let e = one.entry(f).or_insert(i);
                if s.distance(&plain) < sys.sources[*e].distance(&plain) {
                    *e = i;
                }
            }
            let mut v: Vec<_> = one.into_values().collect();
            v.sort_unstable();
            v
        });
        let language = q.language.to_lowercase();
        let mut order: Vec<(u32, usize)> = samples
            .iter()
            .map(|i| {
                let f = sys.sources[*i].families[0].as_str();
                (rank(f, serif, mono, &language), *i)
            })
            .collect();
        order.sort_unstable();
        // Icon fonts put drawings where they want: only for what nobody else has.
        let found = order
            .iter()
            .map(|(_, i)| *i)
            .find(|i| sys.sources[*i].covers(c))?;
        let family = &sys.sources[found].families[0];
        let list = &sys.families[family];
        let mut fit: Vec<_> = list.iter().map(|i| &sys.sources[*i]).collect();
        fit.sort_by_key(|s| s.distance(q));
        fit.into_iter().find(|s| s.covers(c))?.face(q)
    }
}

fn rank(family: &str, serif: bool, mono: bool, language: &str) -> u32 {
    let has = |s: &str| family.contains(s);
    if ["nerd", "icon", "awesome", "powerline", "symbols nerd"]
        .iter()
        .any(|s| has(s))
    {
        return 1000;
    }
    let mut r = 100;
    if family.starts_with("noto ") {
        r -= 60;
    } else if family.starts_with("dejavu") {
        r -= 40;
    }
    if has("mono") != mono {
        r += 10;
    }
    if has("serif") != serif {
        r += 10;
    }
    if has("emoji") {
        r += 30;
    }
    if has("cjk") {
        // The same character is written in a different way in each place.
        let wanted = if language.starts_with("ko") {
            "kr"
        } else if ["zh-hant", "zh-tw"].iter().any(|l| language.starts_with(l)) {
            "tc"
        } else if language.starts_with("zh-hk") {
            "hk"
        } else if language.starts_with("zh") {
            "sc"
        } else {
            "jp"
        };
        r += u32::from(!family.ends_with(wanted)) * 5;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_of_fontconfig() {
        let mut p = HashMap::new();
        read_preferences(
            r#"<?xml version="1.0"?><fontconfig><!-- <alias> -->
            <alias><family>serif</family><prefer><family>Uno</family> <!-- x --> <family>Dos</family></prefer></alias>
            <match target="pattern"><test name="family"><string>system-ui</string></test>
              <edit name="family" mode="prepend"><string>Tres</string></edit></match>
            <match target="font"><test name="family"><string>uno</string></test>
              <edit name="rgba" mode="assign"><const>none</const></edit></match>
            <alias><family>dos</family><default><family>serif</family></default><prefer><family>x</family></prefer></alias>
            <match><test compare="not_eq" name="family"><string>serif</string></test>
              <edit name="family" mode="append_last"><string>y</string></edit></match></fontconfig>"#,
            &mut p,
        );
        assert_eq!(p["serif"], ["uno", "dos"]);
        assert_eq!(p["system-ui"], ["tres"]);
        assert_eq!(p["dos"], ["x"]);
        assert_eq!(p.len(), 3);
        read_preferences("<alias><family>a</family", &mut p);
        read_preferences("</alias></x><<>>", &mut p);
        assert_eq!(p.len(), 3);
    }
}
