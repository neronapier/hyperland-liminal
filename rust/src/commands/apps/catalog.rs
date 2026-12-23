//! What can be installed: the programs described by AppStream and the rest of the packages of the repositories.
//!
//! Reading both takes half a second, so the result is kept in a file with a line per entry, made again when they change.
use super::pacman;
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
const FORMAT: &str = "3";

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
        if let Ok(text) = fs::read_to_string(&index)
            && let Some((first, rest)) = text.split_once('\n')
            && first == stamp
            && details.is_file()
        {
            return Ok(Catalog { entries: rest.lines().filter_map(Entry::read).collect(), details });
        }
        // Several windows or searches may arrive at once.
        let _turn = lock("apps-catalog");
        let (entries, more) = build(&db, &lang)?;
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
                (e.name, e.summary) = (name.to_string(), if lang == "es" { es } else { en }.to_string());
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
    // Those of the console are found like any other package.
    let kinds = ["desktop-application", "web-application"];
    let wanted = |n: &Node| n.has_tag_name("component") && n.attribute("type").is_some_and(|t| kinds.contains(&t));
    Ok(root.children().filter(wanted).filter_map(|c| component(c, lang, &source.join("icons").join(origin))).collect())
}

fn component(c: Node, lang: &str, icons: &Path) -> Option<(Entry, Value)> {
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
            (!file.contains('/')).then(|| (size, icons.join(format!("{size}x{size}")).join(file)))
        })
        .filter(|(_, p)| p.is_file())
        .max_by_key(|(size, _)| *size);
    let mut words: Vec<String> =
        c.children().filter(|n| n.has_tag_name("keywords")).flat_map(|k| k.children()).map(text).collect();
    words.extend(categories.iter().cloned());
    let words = plain(&words.join(" "));
    let entry = Entry {
        package: own("pkgname"),
        id: own("id"),
        name: translated("name"),
        summary: translated("summary"),
        icon: icon.map(|(_, p)| p.display().to_string()).unwrap_or_default(),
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
    let mut description = local(c, "description", lang).map(paragraphs).unwrap_or_default();
    // Those without a description repeat the line of the package, which says nothing new under the summary.
    if matches!(&description[..], [one] if one.chars().count() < 90) {
        description.clear();
    }
    let web = |kind: &str| {
        let url = c.children().find(|n| n.has_tag_name("url") && n.attribute("type") == Some(kind)).map(text).unwrap_or_default();
        if url.starts_with("https://") || url.starts_with("http://") { url } else { String::new() }
    };
    let developer = child("developer").and_then(|d| local(d, "name", lang)).map(text);
    let launch = c.children().find(|n| n.has_tag_name("launchable") && n.attribute("type") == Some("desktop-id")).map(text);
    let details = json!({
        "description": description,
        "screenshots": list("screenshots").into_iter().filter_map(|s| screenshot(s, lang)).take(8).collect::<Vec<_>>(),
        "homepage": web("homepage"),
        "license": own("project_license"),
        "developer": developer.unwrap_or_else(|| own("developer_name")),
        "desktop": launch.unwrap_or_default(),
    });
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
