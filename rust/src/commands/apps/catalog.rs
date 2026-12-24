//! What can be installed: the programs described by AppStream and the rest of the packages of the repositories.
//!
//! Reading both takes half a second, so the result is kept in a file with a line per entry, made again when they change.
use super::{flatpak, pacman};
use crate::util::*;
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const SOURCE: &str = "/usr/share/swcatalog";
/// Changes with the format of the files, so that an old one is not read.
const FORMAT: &str = "4";

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Entry {
    pub package: String,
    /// Identifier in AppStream; empty if it is a package without a description of its own.
    pub id: String,
    pub name: String,
    pub summary: String,
    pub icon: String,
    pub category: String,
    pub words: String,
    pub version: String,
    pub repo: String,
    pub download: u64,
    pub size: u64,
    /// What it is recognized by in the other place where it is, with spaces between them.
    pub same: String,
}

/// The first ones that are seen when opening the window.
/// Package, its main program, the name that everybody knows it by and what it is for, in Spanish and in English: AppStream often
/// names another program of the package first, or has no translation.
const FEATURED: [[&str; 5]; 25] = [
    ["vlc", "org.videolan.vlc", "VLC", "Reproduce casi cualquier vídeo o canción", "Plays almost any video or song"],
    [
        "libreoffice-fresh",
        "libreoffice-startcenter.desktop",
        "LibreOffice",
        "Textos, hojas de cálculo y presentaciones",
        "Documents, spreadsheets and presentations",
    ],
    ["gimp", "org.gimp.GIMP", "GIMP", "Retoca fotografías y crea imágenes", "Edit photographs and create images"],
    ["telegram-desktop", "org.telegram.desktop", "Telegram", "Mensajes, grupos y llamadas", "Messages, groups and calls"],
    ["chromium", "chromium.desktop", "Chromium", "Navegador web de código abierto", "Open source web browser"],
    [
        "obs-studio",
        "com.obsproject.Studio",
        "OBS Studio",
        "Graba la pantalla y emite en directo",
        "Record the screen and stream live",
    ],
    [
        "thunderbird",
        "net.thunderbird.Thunderbird",
        "Thunderbird",
        "Correo, calendario y contactos",
        "Mail, calendar and contacts",
    ],
    ["krita", "org.kde.krita", "Krita", "Dibujo y pintura digital", "Digital drawing and painting"],
    ["steam", "steam.desktop", "Steam", "Tienda y biblioteca de juegos", "Game store and library"],
    ["kdenlive", "org.kde.kdenlive.desktop", "Kdenlive", "Edición de vídeo", "Video editing"],
    [
        "inkscape",
        "org.inkscape.Inkscape",
        "Inkscape",
        "Dibujo vectorial, logotipos y carteles",
        "Vector drawing, logos and posters",
    ],
    ["audacity", "org.audacityteam.Audacity", "Audacity", "Graba y edita sonido", "Record and edit sound"],
    ["blender", "org.blender.Blender", "Blender", "Modelado, animación y render en 3D", "3D modelling, animation and rendering"],
    ["discord", "discord.desktop", "Discord", "Voz, vídeo y chat para comunidades", "Voice, video and chat for communities"],
    [
        "keepassxc",
        "org.keepassxc.KeePassXC.desktop",
        "KeePassXC",
        "Guarda las contraseñas en un archivo cifrado",
        "Keeps passwords in an encrypted file",
    ],
    ["code", "code-oss.desktop", "Code - OSS", "Editor de código", "Code editor"],
    ["qbittorrent", "org.qbittorrent.qBittorrent", "qBittorrent", "Descargas por BitTorrent", "BitTorrent downloads"],
    ["calibre", "calibre-gui.desktop", "calibre", "Organiza y convierte libros electrónicos", "Organize and convert e-books"],
    ["signal-desktop", "signal.desktop", "Signal", "Mensajes y llamadas cifrados", "Encrypted messages and calls"],
    ["godot", "org.godotengine.Godot", "Godot", "Motor para crear juegos en 2D y 3D", "Engine for making 2D and 3D games"],
    ["darktable", "org.darktable.darktable", "darktable", "Revelado de fotografías RAW", "RAW photo development"],
    ["okular", "org.kde.okular.desktop", "Okular", "Lee y anota documentos PDF", "Read and annotate PDF documents"],
    ["supertuxkart", "net.supertuxkart.SuperTuxKart", "SuperTuxKart", "Carreras de karts en 3D", "3D kart racing"],
    ["gcompris-qt", "org.kde.gcompris", "GCompris", "Juegos educativos para niños", "Educational games for children"],
    ["firefox", "org.mozilla.firefox", "Firefox", "Navegador web", "Web browser"],
];

fn main(e: &Entry) -> Option<&'static [&'static str; 5]> {
    FEATURED.iter().find(|f| f[0] == e.package && f[1] == e.id)
}

pub const CATEGORIES: [&str; 9] = ["internet", "office", "graphics", "media", "games", "education", "develop", "tools", "system"];

/// Many are in several: the most telling one goes first.
fn category(names: &[&str]) -> &'static str {
    let order = [
        ("Game", "games"),
        ("Graphics", "graphics"),
        ("Office", "office"),
        ("Education", "education"),
        ("Science", "education"),
        ("AudioVideo", "media"),
        ("Audio", "media"),
        ("Video", "media"),
        ("Development", "develop"),
        ("Network", "internet"),
        ("System", "system"),
        ("Settings", "system"),
    ];
    order.into_iter().find(|(n, _)| names.contains(n)).map_or("tools", |(_, c)| c)
}

impl Entry {
    fn line(&self) -> String {
        let clean = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = [
            &self.package,
            &self.id,
            &self.name,
            &self.summary,
            &self.icon,
            &self.category,
            &self.words,
            &self.version,
            &self.repo,
            &self.same,
        ];
        let mut s = text.iter().map(|t| clean(t)).collect::<Vec<_>>().join("\t");
        s += &format!("\t{}\t{}\n", self.download, self.size);
        s
    }

    fn read(line: &str) -> Option<Self> {
        let mut f = line.split('\t');
        let mut next = || f.next().map(str::to_owned);
        Some(Entry {
            package: next()?,
            id: next()?,
            name: next()?,
            summary: next()?,
            icon: next()?,
            category: next()?,
            words: next()?,
            version: next()?,
            repo: next()?,
            same: next()?,
            download: next()?.parse().ok()?,
            size: next()?.parse().ok()?,
        })
    }

    pub fn json(&self, installed: &HashMap<String, String>) -> Value {
        json!({
            "package": self.package, "id": self.id, "name": self.name, "summary": self.summary, "icon": self.icon,
            "category": self.category, "version": self.version, "repo": self.repo, "download": self.download, "size": self.size,
            "installed": installed.get(&self.package).cloned().unwrap_or_default(),
        })
    }
}

pub struct Catalog {
    pub entries: Vec<Entry>,
    details: PathBuf,
}

/// Lower case and without accents, to compare what is typed.
pub fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

fn stamp(paths: &[PathBuf]) -> String {
    let one = |p: &PathBuf| {
        let m = fs::metadata(p).ok()?;
        let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(format!("{}:{}:{}", p.display(), m.len(), t.as_millis()))
    };
    let all: Vec<String> = paths.iter().filter_map(one).collect();
    format!("{FORMAT} {} {}", env!("CARGO_PKG_VERSION"), all.join(" "))
}

fn files(dir: &Path, end: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).collect();
    v.retain(|p| p.to_string_lossy().ends_with(end));
    v.sort();
    v
}

impl Catalog {
    pub fn open(lang: &str) -> Res<Self> {
        let db = pacman::database();
        let sources = [files(&Path::new(SOURCE).join("xml"), ".xml.gz"), files(&db.join("sync"), ".db")].concat();
        let stamp = stamp(&sources);
        let dir = cache().join("liminal/apps");
        let lang: String = lang.chars().take_while(char::is_ascii_alphabetic).collect();
        let (index, details) = (dir.join(format!("{lang}.tsv")), dir.join(format!("{lang}.json")));
        Self::kept(index, details, stamp, || build(&db, &lang))
    }

    /// The programs of Flathub, if the user has asked for their list.
    pub fn flathub(lang: &str) -> Option<Self> {
        let list = flatpak::list_file();
        if !flatpak::list_there() {
            return None;
        }
        let dir = cache().join("liminal/apps");
        let lang: String = lang.chars().take_while(char::is_ascii_alphabetic).collect();
        let (index, details) = (dir.join(format!("flathub-{lang}.tsv")), dir.join(format!("flathub-{lang}.json")));
        let make = || {
            let found = read(&list, &lang)?;
            let (entries, more): (Vec<_>, Vec<_>) = found.into_iter().map(|(e, d)| (e.clone(), (e.id, d))).unzip();
            Ok((entries, more.into_iter().collect()))
        };
        Self::kept(index, details, stamp(std::slice::from_ref(&list)), make)
            .inspect_err(|e| eprintln!("liminal: {e}"))
            .ok()
            .filter(|c| !c.entries.is_empty())
    }

    fn kept(
        index: PathBuf,
        details: PathBuf,
        stamp: String,
        make: impl FnOnce() -> Res<(Vec<Entry>, Map<String, Value>)>,
    ) -> Res<Self> {
        if let Ok(text) = fs::read_to_string(&index)
            && let Some((first, rest)) = text.split_once('\n')
            && first == stamp
            && details.is_file()
        {
            return Ok(Catalog { entries: rest.lines().filter_map(Entry::read).collect(), details });
        }
        // Several windows or searches may arrive at once.
        let _turn = lock("apps-catalog");
        let (entries, more) = make()?;
        write(&details, serde_json::to_vec(&Value::Object(more)).map_err(|e| e.to_string())?)?;
        write(&index, stamp + "\n" + &entries.iter().map(Entry::line).collect::<String>())?;
        Ok(Catalog { entries, details })
    }

    /// Long description, screenshots and the rest of what only the page of a program shows.
    pub fn details(&self, id: &str) -> Value {
        let text = fs::read(&self.details).unwrap_or_default();
        let mut all: Value = serde_json::from_slice(&text).unwrap_or_default();
        all.get_mut(id).map(Value::take).unwrap_or_default()
    }

    pub fn by_package(&self) -> HashMap<&str, &Entry> {
        // Backwards, so that the first of each package stays.
        self.entries.iter().rev().map(|e| (e.package.as_str(), e)).collect()
    }

    /// The same program in another list.
    pub fn twin(&self, of: &Entry) -> Option<&Entry> {
        let known: HashSet<&str> = of.same.split(' ').filter(|k| !k.is_empty()).collect();
        self.entries.iter().find(|e| e.same.split(' ').any(|k| known.contains(k)))
    }

    /// Adds the programs of Flathub that are not here already. Of those in both places, the one of the system stays, unless the one
    /// that is installed is the other.
    pub fn with(mut self, flathub: Self, installed: &HashMap<String, String>) -> Self {
        let mut ours: HashMap<&str, usize> = HashMap::new();
        for (i, e) in self.entries.iter().enumerate() {
            for k in e.same.split(' ').filter(|k| !k.is_empty()) {
                ours.entry(k).or_insert(i);
            }
        }
        let has = |e: &Entry| installed.contains_key(&e.package);
        let (mut gone, mut new) = (HashSet::new(), vec![]);
        for e in flathub.entries {
            match e.same.split(' ').find_map(|k| ours.get(k)) {
                None => new.push(e),
                Some(&i) if has(&e) && !has(&self.entries[i]) => {
                    gone.insert(i);
                    new.push(e);
                }
                Some(_) => {}
            }
        }
        let mut i = 0..;
        self.entries.retain(|_| !gone.contains(&i.next().unwrap_or(0)));
        self.entries.extend(new);
        self
    }

    pub fn featured(&self) -> Vec<&Entry> {
        let by = self.by_package();
        FEATURED.iter().filter_map(|f| by.get(f[0]).copied()).filter(|e| !e.id.is_empty()).collect()
    }

    pub fn in_category(&self, category: &str) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.iter().filter(|e| e.category == category).collect();
        let rank = |e: &Entry| FEATURED.iter().position(|f| f[0] == e.package).unwrap_or(FEATURED.len());
        v.sort_by_cached_key(|e| (rank(e), plain(&e.name)));
        v
    }

    pub fn search(&self, text: &str, limit: usize) -> Vec<&Entry> {
        let text = plain(text.trim());
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return vec![];
        }
        let mut found: Vec<(i32, &Entry)> = self.entries.iter().filter_map(|e| Some((score(e, &text, &words)?, e))).collect();
        found.sort_by_cached_key(|(s, e)| (-s, e.name.len(), e.package.clone()));
        found.into_iter().take(limit).map(|f| f.1).collect()
    }
}

/// None if some word is nowhere.
fn score(e: &Entry, text: &str, words: &[&str]) -> Option<i32> {
    let (name, summary) = (plain(&e.name), plain(&e.summary));
    let mut total = 0;
    for w in words {
        let starts = |s: &str| s.split(|c: char| !c.is_alphanumeric()).any(|p| p.starts_with(w));
        total += if starts(&name) || starts(&e.package) {
            60
        } else if name.contains(w) || e.package.contains(w) {
            35
        } else if starts(&e.words) {
            25
        } else if starts(&summary) {
            18
        } else {
            return None;
        };
    }
    total /= words.len() as i32;
    if name == text || e.package == text {
        total += 60;
    } else if name.starts_with(text) || e.package.starts_with(text) {
        total += 20;
    }
    // People look for programs; libraries come after them.
    total += if e.id.is_empty() { 0 } else { 30 };
    total += if FEATURED.iter().any(|f| f[0] == e.package) { 15 } else { 0 };
    Some(total)
}

fn read(f: &Path, lang: &str) -> Res<Vec<(Entry, Value)>> {
    let mut text = String::new();
    let file = fs::File::open(f).map_err(|e| fail(f, e))?;
    flate2::read::GzDecoder::new(file).read_to_string(&mut text).map_err(|e| fail(f, e))?;
    components(&text, lang, Path::new(SOURCE)).map_err(|e| fail(f, e))
}

fn build(db: &Path, lang: &str) -> Res<(Vec<Entry>, Map<String, Value>)> {
    let mut packages = pacman::repositories(db)?;
    let (mut entries, mut more, mut described) = (vec![], Map::new(), HashSet::new());
    for f in files(&Path::new(SOURCE).join("xml"), ".xml.gz") {
        // One that is damaged does not take the rest with it: without these, there are still the packages.
        let found = match read(&f, lang) {
            Ok(found) => found,
            Err(e) => {
                eprintln!("liminal: {e}");
                continue;
            }
        };
        for (mut e, d) in found {
            let Some(p) = packages.get(&e.package) else { continue };
            (e.version, e.repo, e.download, e.size) = (p.version.clone(), p.repo.clone(), p.download, p.size);
            if e.summary.is_empty() {
                e.summary = p.summary.clone();
            }
            if let Some([_, _, name, es, en]) = main(&e) {
                let summary = match lang {
                    "es" => es.to_string(),
                    "en" => en.to_string(),
                    // The translations have them with `/*keep*/`: `liminal i18n` does not see them here.
                    _ => tr(en),
                };
                (e.name, e.summary) = (name.to_string(), summary);
            }
            described.insert(e.package.clone());
            more.insert(e.id.clone(), d);
            entries.push(e);
        }
    }
    // The first one of each package is the one that represents it.
    entries.sort_by_key(|e| main(e).is_none());
    packages.retain(|name, _| !described.contains(name));
    let mut rest: Vec<Entry> = packages.into_values().collect();
    rest.sort_by(|a, b| a.package.cmp(&b.package));
    entries.append(&mut rest);
    Ok((entries, more))
}

type Node<'a> = roxmltree::Node<'a, 'a>;

/// The child in this language, or the one without any.
fn local<'a>(node: Node<'a>, tag: &str, lang: &str) -> Option<Node<'a>> {
    let of = |n: &Node| n.attribute(("http://www.w3.org/XML/1998/namespace", "lang")).unwrap_or_default().to_owned();
    let all: Vec<Node> = node.children().filter(|n| n.has_tag_name(tag)).collect();
    let find = |f: &dyn Fn(&str) -> bool| all.iter().copied().find(|n| f(&of(n)));
    find(&|l| l == lang).or_else(|| find(&|l| l.split('-').next() == Some(lang))).or_else(|| find(&|l| l.is_empty()))
}

fn text(node: Node) -> String {
    let all: String = node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn components(xml: &str, lang: &str, source: &Path) -> Result<Vec<(Entry, Value)>, roxmltree::Error> {
    let options = roxmltree::ParsingOptions { nodes_limit: u32::MAX, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(xml, options)?;
    let root = doc.root_element();
    let origin = root.attribute("origin").unwrap_or_default();
    let icons = if origin == "flatpak" { None } else { Some(source.join("icons").join(origin)) };
    // Those of the console are found like any other package.
    let kinds = ["desktop-application", "web-application"];
    let wanted = |n: &Node| n.has_tag_name("component") && n.attribute("type").is_some_and(|t| kinds.contains(&t));
    Ok(root.children().filter(wanted).filter_map(|c| component(c, lang, icons.as_deref())).collect())
}

/// Where the icons of Flathub are. Those of Arch come in a package.
const ICONS: &str = "https://dl.flathub.org/repo/appstream/x86_64/icons";

/// Without a folder of icons, it is of Flathub.
fn component(c: Node, lang: &str, icons: Option<&Path>) -> Option<(Entry, Value)> {
    let child = |tag: &str| c.children().find(|n| n.has_tag_name(tag));
    let own = |tag: &str| child(tag).map(text).unwrap_or_default();
    let list =
        |tag: &str| -> Vec<Node> { child(tag).into_iter().flat_map(|n| n.children()).filter(|n| n.is_element()).collect() };
    let translated = |tag: &str| local(c, tag, lang).map(text).unwrap_or_default();

    let categories: Vec<String> = list("categories").into_iter().map(text).collect();
    let names: Vec<&str> = categories.iter().map(String::as_str).collect();
    let icon = c
        .children()
        .filter(|n| n.has_tag_name("icon") && n.attribute("type") == Some("cached"))
        .filter_map(|n| {
            let size = n.attribute("width")?.parse::<u32>().ok()?;
            let file = text(n);
            if file.contains('/') {
                return None;
            }
            let Some(icons) = icons else { return Some((size, format!("{ICONS}/{size}x{size}/{file}"))) };
            let path = icons.join(format!("{size}x{size}")).join(file);
            path.is_file().then(|| (size, path.display().to_string()))
        })
        .max_by_key(|(size, _)| *size);
    let mut words: Vec<String> =
        c.children().filter(|n| n.has_tag_name("keywords")).flat_map(|k| k.children()).map(text).collect();
    words.extend(categories.iter().cloned());
    let words = plain(&words.join(" "));
    let web = |kind: &str| {
        let url = c.children().find(|n| n.has_tag_name("url") && n.attribute("type") == Some(kind)).map(text).unwrap_or_default();
        if url.starts_with("https://") || url.starts_with("http://") { url } else { String::new() }
    };
    let launch = c.children().find(|n| n.has_tag_name("launchable") && n.attribute("type") == Some("desktop-id")).map(text);
    let id = own("id");
    let mut same: Vec<String> = list("provides")
        .into_iter()
        .filter(|n| n.has_tag_name("id"))
        .map(text)
        .chain([id.clone()])
        .chain(launch.clone())
        .collect();
    same = same.iter().map(|s| s.trim_end_matches(".desktop").to_lowercase()).collect();
    let base = c.children().find(|n| n.has_tag_name("name") && n.attributes().len() == 0).map(text).unwrap_or_default();
    let squeezed = |s: &str| plain(s).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let base = squeezed(&base);
    // The same name with the same website, for those that changed their identifier in one of the two.
    if let Some(site) = web("homepage").split('/').nth(2).filter(|s| !s.is_empty()) {
        same.push(format!("{base}@{}", site.trim_start_matches("www.").to_lowercase()));
    }
    // `discord.desktop` in Arch, without a website, is `com.discordapp.Discord`. Not between two complete identifiers: there are
    // many different calculators called Calculator.
    let short = id.trim_end_matches(".desktop");
    if short.rsplit('.').next().is_some_and(|last| squeezed(last) == base) && (icons.is_none() || !short.contains('.')) {
        same.push(format!("={base}"));
    }
    let entry = Entry {
        package: if icons.is_some() { own("pkgname") } else { id.clone() },
        id,
        same: same.join(" "),
        repo: if icons.is_some() { String::new() } else { flatpak::REPO.into() },
        version: list("releases").first().and_then(|r| r.attribute("version")).unwrap_or_default().into(),
        name: translated("name"),
        summary: translated("summary"),
        icon: icon.map(|(_, p)| p).unwrap_or_default(),
        category: category(&names).into(),
        // Some repeat the same word in a hundred languages.
        words: words
            .split_whitespace()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(120)
            .collect::<Vec<_>>()
            .join(" "),
        ..Default::default()
    };
    if entry.package.is_empty() || entry.id.is_empty() || entry.name.is_empty() {
        return None;
    }
    if icons.is_none() && !flatpak::valid(&entry.id) {
        return None;
    }
    let mut description = local(c, "description", lang).map(paragraphs).unwrap_or_default();
    // Those without a description repeat the line of the package, which says nothing new under the summary.
    if matches!(&description[..], [one] if one.chars().count() < 90) {
        description.clear();
    }
    let developer = child("developer").and_then(|d| local(d, "name", lang)).map(text);
    let mut details = json!({
        "description": description,
        "screenshots": list("screenshots").into_iter().filter_map(|s| screenshot(s, lang)).take(8).collect::<Vec<_>>(),
        "homepage": web("homepage"),
        "license": own("project_license"),
        "developer": developer.unwrap_or_else(|| own("developer_name")),
        "desktop": launch.unwrap_or_default(),
    });
    if icons.is_none() {
        // Whether whoever publishes it has proved to be its author, and how.
        let marks: HashMap<&str, String> = list("custom")
            .into_iter()
            .filter_map(|n| Some((n.attribute("key")?.strip_prefix("flathub::verification::")?, text(n))))
            .collect();
        let mark = |k: &str| marks.get(k).cloned().unwrap_or_default();
        details["verified"] = (mark("verified") == "true").into();
        details["by"] = [mark("website"), mark("login_name")].into_iter().find(|b| !b.is_empty()).unwrap_or_default().into();
    }
    Some((entry, details))
}

fn paragraphs(description: Node) -> Vec<String> {
    let mut v = vec![];
    for n in description.children().filter(|n| n.is_element()) {
        if n.has_tag_name("ul") || n.has_tag_name("ol") {
            let items = n.children().filter(|i| i.is_element()).map(|i| format!("•  {}", text(i)));
            v.push(items.collect::<Vec<_>>().join("\n"));
        } else {
            v.push(text(n));
        }
    }
    v.retain(|p| !p.is_empty());
    v
}

fn screenshot(s: Node, lang: &str) -> Option<Value> {
    let number = |n: &Node, a: &str| n.attribute(a).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let mut images: Vec<(u32, u32, String)> = s
        .children()
        .filter(|n| n.has_tag_name("image"))
        .map(|n| (number(&n, "width"), number(&n, "height"), text(n)))
        .filter(|i| i.2.starts_with("https://"))
        .collect();
    images.sort();
    let small = images.iter().find(|i| i.0 >= 600).or(images.last())?;
    let large = images.iter().find(|i| i.0 >= 1200).or(images.last())?;
    let caption = local(s, "caption", lang).map(text).unwrap_or_default();
    Some(json!({ "small": small.2, "large": large.2, "width": small.0, "height": small.1, "caption": caption }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<components origin="x"><component type="desktop-application"><id>org.x.Foto</id>
        <name>Photo</name><name xml:lang="es-MX">Fotografía</name><name xml:lang="en-GB">Foto GB</name><summary>See	photos</summary>
        <pkgname>foto</pkgname><categories><category>Qt</category><category>Graphics</category><category>Network</category></categories>
        <keywords><keyword>Imágenes</keyword></keywords><description><p>Uno
          dos.</p><ul><li>a</li><li>b</li></ul></description>
        <icon type="cached" width="64">../../mal.png</icon><url type="homepage">javascript:alert(1)</url>
        <screenshots><screenshot><image width="752" height="423">https://x/2</image><image width="224" height="126">https://x/1</image></screenshot>
        <screenshot><image width="752">file:///etc/passwd</image></screenshot></screenshots></component>
        <component type="font"><id>f</id><name>F</name><pkgname>f</pkgname></component></components>"#;

    #[test]
    fn appstream() {
        let all = components(XML, "es", Path::new("/no")).unwrap();
        assert_eq!(all.len(), 1);
        let (e, d) = &all[0];
        assert_eq!((e.name.as_str(), e.category.as_str(), e.icon.as_str()), ("Fotografía", "graphics", ""));
        assert_eq!(Entry::read(e.line().trim_end()).unwrap(), Entry { summary: "See photos".into(), ..e.clone() });
        assert_eq!(d["description"], json!(["Uno dos.", "•  a\n•  b"]));
        assert_eq!((d["homepage"].as_str(), d["screenshots"].as_array().map(Vec::len)), (Some(""), Some(1)));
        assert_eq!(d["screenshots"][0]["small"], "https://x/2");
        assert_eq!(components(XML, "fr", Path::new("/no")).unwrap()[0].0.name, "Photo");
    }

    #[test]
    fn flathub() {
        const HUB: &str = r#"<components origin="flatpak"><component type="desktop-application"><id>org.x.Foto</id><name>Photo</name>
            <icon type="cached" width="64" height="64">org.x.Foto.png</icon><icon type="cached" width="128">org.x.Foto.png</icon>
            <releases><release version="2.1"/><release version="2.0"/></releases>
            <custom><value key="flathub::verification::verified">true</value><value key="flathub::verification::website">x.org</value></custom>
            </component><component type="desktop-application"><id>com.y.Otro</id><name>Otro</name><url type="homepage">https://www.y.com/a</url>
            <launchable type="desktop-id">otro.desktop</launchable></component>
            <component type="desktop-application"><id>--malo</id><name>Malo</name></component></components>"#;
        let hub = || {
            let all = components(HUB, "es", Path::new("/no")).unwrap();
            assert_eq!(all[0].1["verified"], true);
            assert_eq!((all[0].1["by"].as_str(), all[1].1["verified"].as_bool()), (Some("x.org"), Some(false)));
            Catalog { entries: all.into_iter().map(|a| a.0).collect(), details: PathBuf::new() }
        };
        let e = &hub().entries;
        assert_eq!(e.len(), 2);
        assert_eq!((&*e[0].package, &*e[0].version, &*e[0].repo), ("org.x.Foto", "2.1", "flathub"));
        assert!(e[0].icon.ends_with("/128x128/org.x.Foto.png") && e[1].same == "com.y.otro otro otro@y.com =otro");
        assert_eq!(Entry::read(e[1].line().trim_end()).unwrap(), e[1]);

        // The one that is in both places is only seen once, from the place where it is installed.
        let arch =
            || Catalog { entries: vec![components(XML, "es", Path::new("/no")).unwrap().remove(0).0], details: PathBuf::new() };
        let seen = |installed: &[&str]| {
            let installed = installed.iter().map(|i| (i.to_string(), "1".to_string())).collect();
            arch().with(hub(), &installed).entries.iter().map(|e| e.package.clone()).collect::<Vec<_>>()
        };
        assert_eq!(seen(&[]), ["foto", "com.y.Otro"]);
        assert_eq!(seen(&["org.x.Foto"]), ["org.x.Foto", "com.y.Otro"]);
        assert_eq!(seen(&["org.x.Foto", "foto"]), ["foto", "com.y.Otro"]);
        assert_eq!(hub().twin(&arch().entries[0]).unwrap().id, "org.x.Foto");
    }

    #[test]
    fn programs_before_libraries() {
        let e = |package: &str, id: &str, name: &str, summary: &str| Entry {
            package: package.into(),
            id: id.into(),
            name: name.into(),
            summary: summary.into(),
            ..Default::default()
        };
        let entries = vec![
            e("libvlc", "", "libvlc", "library"),
            e("vlc", "org.vlc", "VLC", "Reproductor de vídeo"),
            e("otro", "o", "Otro", "Edición de vídeo"),
        ];
        let c = Catalog { entries, details: PathBuf::new() };
        let names = |t: &str| c.search(t, 9).iter().map(|e| e.package.as_str()).collect::<Vec<_>>();
        assert_eq!(names("vlc"), ["vlc", "libvlc"]);
        assert_eq!(names(" EDICION  video "), ["otro"]);
        assert!(names("").is_empty() && names("nada").is_empty());
    }
}
