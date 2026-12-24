//! `screen`: the text of a picture of the screen, where it is, and its translation. Reading happens in this computer, with
//! tesseract; only the text that has been read goes to the translator, the same one the panel uses (`trans`).
use crate::{
    cli::{Command, opt},
    graphics::image_ops,
    util::*,
};
use image::{DynamicImage, GrayImage, ImageEncoder, codecs::png::*, imageops::FilterType as Scaling};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, sync::Mutex, time::Duration};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "screen read",
        args: "<captura>",
        about: "Lee en este equipo el texto de una captura y dónde está cada párrafo, en JSON",
        options: &[opt(&["--from"], "<idioma>", "en qué idioma está, como «ja»; si no se dice, prueba con los instalados")],
        needs: &["tesseract"],
        run: |a| {
            let picture = image_ops::open(Path::new(&a.rest[0]))?;
            answer(&read(&picture, a.value("--from").filter(|l| *l != "auto"))?)
        },
        ..Command::BASE
    },
    Command {
        name: "screen translate",
        args: "<idioma>",
        about: "Traduce la lista de textos en JSON de la entrada estándar; los envía al servicio de traducción del panel",
        options: &[opt(&["--from"], "<idioma>", "de qué idioma; si no se dice, lo adivina el servicio")],
        needs: &["trans"],
        run: |a| {
            let texts: Vec<String> = serde_json::from_value(stdin_json()?).map_err(|e| format!("entrada no válida: {e}"))?;
            answer(&json!(translate(&texts, a.value("--from").unwrap_or("auto"), &a.rest[0])?))
        },
        ..Command::BASE
    },
    Command {
        name: "screen languages",
        about: "Idiomas que se pueden leer de la pantalla: si están instalados, su paquete y lo que ocupa la descarga",
        run: |_| {
            let have = installed();
            let list = LANGUAGES.iter().map(|l| {
                let package = format!("tesseract-data-{}", l.data);
                json!({ "code": l.code, "package": package, "megabytes": l.megabytes, "installed": have.iter().any(|h| h == l.data) })
            });
            answer(&Value::Array(list.collect()))
        },
        ..Command::BASE
    },
];

struct Language {
    /// For the translator and the interface.
    code: &'static str,
    /// For tesseract, and the end of the name of its package.
    data: &'static str,
    /// As `osd` calls its letters.
    script: &'static str,
    megabytes: u32,
}

const fn language(code: &'static str, data: &'static str, script: &'static str, megabytes: u32) -> Language {
    Language { code, data, script, megabytes }
}

/// Where several share their letters, the first is the one to be offered.
const LANGUAGES: &[Language] = &[
    language("en", "eng", "Latin", 9),
    language("es", "spa", "Latin", 7),
    language("ja", "jpn", "Japanese", 14),
    language("zh-CN", "chi_sim", "Han", 18),
    language("zh-TW", "chi_tra", "Han", 24),
    language("ko", "kor", "Korean", 6),
    language("ru", "rus", "Cyrillic", 8),
    language("uk", "ukr", "Cyrillic", 5),
    language("ar", "ara", "Arabic", 2),
    language("he", "heb", "Hebrew", 2),
    language("hi", "hin", "Devanagari", 2),
    language("el", "ell", "Greek", 3),
    language("fr", "fra", "Latin", 5),
    language("de", "deu", "Latin", 6),
    language("it", "ita", "Latin", 6),
    language("pt", "por", "Latin", 6),
    language("nl", "nld", "Latin", 9),
    language("pl", "pol", "Latin", 7),
    language("tr", "tur", "Latin", 7),
    language("sv", "swe", "Latin", 6),
    language("cs", "ces", "Latin", 6),
    language("ro", "ron", "Latin", 4),
    language("hu", "hun", "Latin", 7),
    language("vi", "vie", "Latin", 4),
    language("id", "ind", "Latin", 4),
];

/// What tesseract can read. The first line of its list is a title.
fn installed() -> Vec<String> {
    let list = output("tesseract", &["--list-langs"]).unwrap_or_default();
    list.lines().skip(1).map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect()
}

fn read(picture: &DynamicImage, from: Option<&str>) -> Res<Value> {
    let have = installed();
    let has = |data: &str| have.iter().any(|h| h == data);
    let mut with: Vec<&str> = match from {
        Some(code) => {
            let l = LANGUAGES.iter().find(|l| l.code == code).ok_or_else(|| format!("idioma no disponible: {code}"))?;
            if !has(l.data) {
                return Ok(json!({ "paragraphs": [], "missing": l.code }));
            }
            // Almost any screen has something in English, and Latin letters are not in the data of the others.
            if l.script == "Latin" { vec![l.data] } else { vec![l.data, "eng"] }
        }
        None => LANGUAGES.iter().map(|l| l.data).collect(),
    };
    with.retain(|l| has(l));
    if with.is_empty() {
        return Ok(json!({ "paragraphs": [], "missing": "en" }));
    }
    let scale = if picture.width() > 2600 { 1 } else { 2 };
    let mut clean = even(&picture.to_luma8());
    if scale > 1 {
        clean = image::imageops::resize(&clean, clean.width() * scale, clean.height() * scale, Scaling::CatmullRom);
    }
    let mut png = vec![];
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(&clean, clean.width(), clean.height(), image::ExtendedColorType::L8)
        .map_err(|e| e.to_string())?;
    // 11: loose text, in no order. A screen is not a page, and the paragraphs are put together here.
    let dpi = (96 * scale).to_string();
    let args = ["stdin", "stdout", "-l", &with.join("+"), "--psm", "11", "--dpi", &dpi, "tsv"];
    let (lines, letters) = std::thread::scope(|s| {
        let letters = s.spawn(|| if from.is_none() && has("osd") { letters(&png) } else { None });
        let lines = feed(Duration::from_secs(90), "tesseract", &args, &png);
        (lines, letters.join().ok().flatten())
    });
    let mut lines = lines_of(&String::from_utf8_lossy(&lines?), f64::from(scale));
    lines.iter_mut().for_each(|l| (l.ink, l.size) = (colors(picture, l).1, size(&l.text, l.h)));
    let described = |p: &Block| {
        let (ground, ink) = colors(picture, p);
        let (background, ink) = (super::image::hex(ground), super::image::hex(ink));
        json!({ "text": p.text, "x": p.x, "y": p.y, "w": p.w, "h": p.h, "lines": p.lines, "size": p.size, "room": room(picture, p, ground), "background": background, "ink": ink })
    };
    let paragraphs: Vec<Value> = paragraphs(lines).iter().map(described).collect();
    // Letters that cannot be read with what there is come out as nonsense, not as nothing.
    let known = |script: &str| LANGUAGES.iter().any(|l| l.script == script && has(l.data));
    let missing = letters.filter(|l| !known(l)).and_then(|l| LANGUAGES.iter().find(|x| x.script == l)).map(|l| l.code);
    Ok(json!({ "paragraphs": paragraphs, "missing": missing }))
}

/// Those of the original, so that the translation looks as if it had always been there; but always readable.
fn colors(picture: &DynamicImage, p: &Block) -> ([u8; 3], [u8; 3]) {
    let zone = format!("{},{},{},{}", p.x - 3., p.y - 3., p.w + 6., p.h + 6.);
    let Ok(cut) = super::shot::cut(picture, &zone) else { return ([0; 3], [255; 3]) };
    let (ground, mut ink) = super::image::ground_and_text(&cut);
    if contrast(ground, ink) < 4.5 {
        let (black, white) = ([0; 3], [255; 3]);
        ink = if contrast(ground, black) > contrast(ground, white) { black } else { white };
    }
    (ground, ink)
}

/// How much of the same background there is to the right, up to an edge or another text: a translation may be longer.
fn room(picture: &DynamicImage, p: &Block, ground: [u8; 3]) -> u32 {
    use image::GenericImageView;
    let (from, top, bottom) = ((p.x + p.w + 2.).max(0.) as u32, p.y.max(0.) as u32, (p.y + p.h).max(0.) as u32);
    let plain = |x: &u32| {
        (top..=bottom.min(picture.height() - 1)).step_by(2).all(|y| {
            let c = picture.get_pixel(*x, y).0;
            ground.iter().zip(c).all(|(a, b)| a.abs_diff(b) < 16)
        })
    };
    (from..picture.width()).take_while(plain).count() as u32
}

/// Of the font, from the height of what is seen: that of «pay» is not that of «sea», nor that of «lot».
fn size(text: &str, h: f64) -> f64 {
    let has = |letters: &str| text.chars().any(|c| letters.contains(c));
    let up = text.chars().any(|c| c.is_uppercase() || c.is_numeric()) || has("bdfhijklt()áéíóúñ");
    h / match (text.chars().any(unspaced), up, has("gjpqy,;()")) {
        (true, ..) | (_, true, true) => 0.94,
        (_, true, false) => 0.74,
        (_, false, true) => 0.75,
        _ => 0.54,
    }
}

/// Of WCAG 2.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let light = |c: [u8; 3]| {
        let [r, g, b] =
            c.map(|v| f64::from(v) / 255.).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// Which alphabet most of it is in, if it is clear.
fn letters(png: &[u8]) -> Option<String> {
    let said = feed(Duration::from_secs(20), "tesseract", &["stdin", "stdout", "-l", "osd", "--psm", "0"], png).ok()?;
    script(&String::from_utf8_lossy(&said))
}

fn script(said: &str) -> Option<String> {
    let value = |name: &str| said.lines().find_map(|l| l.strip_prefix(name)).map(str::trim);
    let sure: f64 = value("Script confidence:")?.parse().ok()?;
    value("Script:").filter(|_| sure >= 1.).map(str::to_owned)
}

/// Every text in black over white, whatever its colors: how far each point is from the background nearest to it. Tesseract
/// chooses a single threshold, and a screen has light and dark windows, buttons and menus at once.
fn even(gray: &GrayImage) -> GrayImage {
    const TILE: u32 = 8;
    /// Farther than this from any plain background, it is a photograph.
    const REACH: u8 = 40;
    let (w, h) = gray.dimensions();
    let shade = |i: usize| gray.as_raw()[i];
    let beside = |i: usize| {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let step = move |dx: i64, dy: i64| {
            let (x, y) = (i64::from(x) + dx, i64::from(y) + dy);
            (x >= 0 && y >= 0 && x < w.into() && y < h.into()).then(|| (y * i64::from(w) + x) as usize)
        };
        [step(-1, 0), step(1, 0), step(0, -1), step(0, 1)].into_iter().flatten()
    };
    // A background is a surface without jumps, larger than any letter; a gradient too.
    let mut ground: Vec<Option<(u8, u8)>> = vec![None; (w * h) as usize];
    let mut seen = vec![false; ground.len()];
    let (mut stack, mut surface) = (vec![], vec![]);
    for first in 0..ground.len() {
        if seen[first] {
            continue;
        }
        seen[first] = true;
        stack.push(first);
        let (mut left, mut right, mut top, mut bottom) = (w, 0, h, 0);
        while let Some(i) = stack.pop() {
            surface.push(i);
            let (x, y) = (i as u32 % w, i as u32 / w);
            (left, right, top, bottom) = (left.min(x), right.max(x), top.min(y), bottom.max(y));
            for n in beside(i) {
                if !seen[n] && shade(n).abs_diff(shade(i)) <= 2 {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        if right >= left + 48 && bottom >= top + 14 && surface.len() >= 700 {
            surface.iter().for_each(|&i| ground[i] = Some((shade(i), 0)));
        }
        surface.clear();
    }
    let mut edge: std::collections::VecDeque<usize> = (0..ground.len()).filter(|&i| ground[i].is_some()).collect();
    while let Some(i) = edge.pop_front() {
        let Some((from, far)) = ground[i].filter(|g| g.1 < REACH) else { continue };
        for n in beside(i) {
            if ground[n].is_none() {
                ground[n] = Some((from, far + 1));
                edge.push_back(n);
            }
        }
    }
    let far = |i: usize| ground[i].map_or(0, |g| g.0.abs_diff(shade(i)));
    let mut out = GrayImage::from_fn(w, h, |x, y| image::Luma([far((y * w + x) as usize)]));
    let (cols, rows) = (w.div_ceil(TILE) as usize, h.div_ceil(TILE) as usize);
    let mut strongest = vec![0u8; cols * rows];
    for (x, y, p) in out.enumerate_pixels() {
        let at = (y / TILE) as usize * cols + (x / TILE) as usize;
        strongest[at] = strongest[at].max(p[0]);
    }
    // Faint text counts as much as the rest, but not the noise.
    let most: Vec<u32> = (0..cols * rows)
        .map(|at| {
            let (col, row) = (at % cols, at / cols);
            let near = (row.saturating_sub(2)..(row + 3).min(rows))
                .flat_map(|r| (col.saturating_sub(2)..(col + 3).min(cols)).map(move |c| (r, c)));
            near.map(|(r, c)| u32::from(strongest[r * cols + c])).max().unwrap_or(0).max(48)
        })
        .collect();
    for (x, y, p) in out.enumerate_pixels_mut() {
        let most = most[(y / TILE) as usize * cols + (x / TILE) as usize];
        p[0] = 255 - (u32::from(p[0]) * 255 / most).min(255) as u8;
    }
    without_lines(out)
}

/// The edges of a button or a box would be read with its text, or leave it unread: thin and longer than any letter.
fn without_lines(mut img: GrayImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let ink: Vec<bool> = img.pixels().map(|p| p[0] < 200).collect();
    let is = |x: u32, y: u32| ink[(y * w + x) as usize];
    // Along the line, and how many points of it make a line.
    for (across, long) in [(false, 40), (true, 28)] {
        let (length, others) = if across { (h, w) } else { (w, h) };
        let at = |along: u32, side: u32| if across { (side, along) } else { (along, side) };
        for side in 0..others {
            let there = |along: u32, side: u32| {
                let (x, y) = at(along, side);
                is(x, y)
            };
            let thin = |along: u32| {
                let before = (1..=3).take_while(|&d| side >= d && there(along, side - d)).count();
                let after = (1..=3).take_while(|&d| side + d < others && there(along, side + d)).count();
                before + after < 3
            };
            let mut from = 0;
            while from < length {
                let run = (from..length).take_while(|&a| there(a, side)).count() as u32;
                if run >= long && (from..from + run).filter(|&a| thin(a)).count() as u32 * 10 >= run * 8 {
                    for along in (from..from + run).filter(|&a| thin(a)) {
                        let (x, y) = at(along, side);
                        img.put_pixel(x, y, image::Luma([255]));
                    }
                }
                from += run + 1;
            }
        }
    }
    img
}

#[derive(Clone, Debug, PartialEq)]
struct Block {
    text: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// Height of its letters, and of how many lines it is.
    letter: f64,
    lines: usize,
    ink: [u8; 3],
    /// Size of the font.
    size: f64,
}

/// Chinese, Japanese and similar scripts do not put spaces between words.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

fn join(text: &mut String, more: &str) {
    let tight = |c: Option<char>| c.is_some_and(unspaced);
    if !text.is_empty() && !(tight(text.chars().next_back()) && tight(more.chars().next())) {
        text.push(' ');
    }
    text.push_str(more);
}

/// The lines tesseract has found, cut where there is a gap: it joins two columns that are at the same height.
fn lines_of(tsv: &str, scale: f64) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    let (mut line, mut sure) = (String::new(), vec![]);
    // An icon that looks like a letter is not as close to the text as a word.
    let apart = |before: &str| if before.chars().count() < 3 && !before.chars().any(unspaced) { 0.6 } else { 1.6 };
    for row in tsv.lines().skip(1) {
        let v: Vec<&str> = row.splitn(12, '\t').collect();
        let [level, page, block, par, number, _, x, y, w, h, conf, text] = v[..] else { continue };
        let text = text.trim();
        // An edge or an icon beside the text, not part of it.
        let stroke = |t: &str| t.chars().all(|c| "|¦_~=\\©®@°".contains(c));
        if level != "5" || stroke(text) {
            continue;
        }
        let size: Vec<f64> = [x, y, w, h].iter().filter_map(|n| n.parse::<f64>().ok()).map(|n| n / scale).collect();
        let [x, y, w, h] = size[..] else { continue };
        let conf: f64 = conf.parse().unwrap_or(0.);
        // A word this doubtful is a drawing. Its box would also stretch the paragraph.
        if conf < 30. || h < 4. || h > 300. {
            continue;
        }
        let id = [page, block, par, number].join(" ");
        let here = out.last_mut().filter(|l| id == line && x - (l.x + l.w) < apart(&l.text) * l.letter.max(h) && x > l.x);
        if let Some(l) = here {
            join(&mut l.text, text);
            let (right, bottom) = ((x + w).max(l.x + l.w), (y + h).max(l.y + l.h));
            l.y = l.y.min(y);
            (l.w, l.h) = (right - l.x, bottom - l.y);
            l.letter = l.h;
            if let Some((total, letters)) = sure.last_mut() {
                (*total, *letters) = (*total + conf * text.chars().count() as f64, *letters + text.chars().count());
            }
        } else {
            out.push(Block { text: text.into(), x, y, w, h, letter: h, lines: 1, ink: [0; 3], size: 0. });
            sure.push((conf * text.chars().count() as f64, text.chars().count()));
        }
        line = id;
    }
    let mut sure = sure.iter().map(|(total, letters)| total / (*letters).max(1) as f64);
    out.retain(|l| sure.next().is_some_and(|s| s >= 55.) && is_text(&l.text));
    out
}

/// Not an icon, a clock or the edge of a window.
fn is_text(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let all = text.chars().filter(|c| !c.is_whitespace()).count();
    letters * 2 > all && (letters >= 2 || text.chars().any(unspaced))
}

/// Joins the lines that are a single sentence cut to fit. The rest, such as the entries of a menu, stay apart.
fn paragraphs(mut lines: Vec<Block>) -> Vec<Block> {
    lines.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut out: Vec<(Block, Block)> = vec![]; // Each paragraph, and its last line
    for l in lines {
        let found = out.iter_mut().rev().find(|(p, last)| {
            let (gap, size) = (l.y - (last.y + last.h), last.letter.max(l.letter));
            let same = size / last.letter.min(l.letter) < 1.5 && gap > -0.4 * size && gap < 0.95 * size;
            let aligned = (l.x - p.x).abs() < 1.2 * size;
            // If its first word fitted in the line before, the line was ended on purpose.
            let first = l.text.split_whitespace().next().map_or(0, |w| w.chars().count());
            let word = if l.text.chars().next().is_some_and(unspaced) {
                size
            } else {
                l.w * first as f64 / l.text.chars().count().max(1) as f64
            };
            let right = (p.x + p.w).max(l.x + l.w);
            // A title and what is written under it, smaller and fainter, are two things.
            let color = last.ink.iter().zip(l.ink).all(|(a, b)| a.abs_diff(b) < 40);
            same && aligned && color && last.x + last.w + word + 0.3 * size > right - 0.5 * size
        });
        if let Some((p, last)) = found {
            join(&mut p.text, &l.text);
            let (right, bottom) = ((p.x + p.w).max(l.x + l.w), (p.y + p.h).max(l.y + l.h));
            (p.x, p.y) = (p.x.min(l.x), p.y.min(l.y));
            (p.w, p.h, p.lines) = (right - p.x, bottom - p.y, p.lines + 1);
            p.size = p.size.min(l.size);
            *last = l;
        } else {
            out.push((l.clone(), l));
        }
    }
    // As it is read: what is at the same height, from left to right
    let mut all: Vec<Block> = out.into_iter().map(|(p, _)| p).collect();
    all.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut start = 0;
    while start < all.len() {
        let (y, letter) = (all[start].y, all[start].letter);
        let end = start + all[start..].iter().take_while(|p| p.y - y < 0.5 * letter.min(p.letter)).count().max(1);
        all[start..end].sort_by(|a, b| a.x.total_cmp(&b.x));
        start = end;
    }
    all
}

/// What fits in one request: the text travels in the address.
const REQUEST: usize = 3500;

/// Several requests at once, each with several texts, one per line: the service keeps the lines.
fn translate(texts: &[String], from: &str, to: &str) -> Res<Vec<String>> {
    let texts: Vec<String> = texts.iter().map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let weight = |t: &str| t.bytes().map(|b| if b.is_ascii_alphanumeric() { 1 } else { 3 }).sum::<usize>() + 3;
    let mut groups: Vec<Vec<usize>> = vec![];
    let mut size = usize::MAX;
    for (i, t) in texts.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
        size = size.saturating_add(weight(t));
        match groups.last_mut() {
            Some(g) if size <= REQUEST => g.push(i),
            _ => {
                groups.push(vec![i]);
                size = weight(t);
            }
        }
    }
    let out = Mutex::new((texts.clone(), 0));
    let next = Mutex::new(groups.iter());
    let store = |at: &[usize], said: Vec<String>| {
        let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
        out.1 += 1;
        for (i, t) in at.iter().zip(said) {
            // Only its accents or its full stop have been corrected: it was already in that language.
            if bare(&t) != bare(&texts[*i]) {
                out.0[*i] = t;
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..groups.len().min(4) {
            s.spawn(|| {
                loop {
                    let Some(group) = next.lock().unwrap_or_else(|e| e.into_inner()).next() else { break };
                    let ask = |at: &[usize]| {
                        let lines: Vec<&str> = at.iter().map(|&i| texts[i].as_str()).collect();
                        ask(&lines.join("\n"), from, to).filter(|said| said.len() == at.len())
                    };
                    if let Some(said) = ask(group) {
                        store(group, said);
                    } else if group.len() > 1 {
                        for one in group.chunks(1) {
                            // The first silence is enough to know there is no service.
                            let Some(said) = ask(one) else { break };
                            store(one, said);
                        }
                    }
                }
            });
        }
    });
    let (out, done) = out.into_inner().unwrap_or_else(|e| e.into_inner());
    if done == 0 && !groups.is_empty() { Err("el servicio de traducción no responde".into()) } else { Ok(out) }
}

/// Without what the reader gets wrong most.
fn bare(text: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ê' => 'e',
        'í' | 'ì' | 'î' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    };
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).map(plain).collect()
}

fn ask(text: &str, from: &str, to: &str) -> Option<Vec<String>> {
    let mut c = std::process::Command::new("trans");
    c.args(["-brief", "-no-bidi", "-source", from, "-target", to, "--", text]);
    let done = run_for(Duration::from_secs(20), c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
    let said = String::from_utf8_lossy(&done.stdout).trim_end().to_owned();
    (done.status.success() && !said.is_empty()).then(|| said.lines().map(|l| l.trim().to_owned()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(line: u32, x: u32, y: u32, w: u32, text: &str) -> String {
        format!("5\t1\t1\t1\t{line}\t1\t{x}\t{y}\t{w}\t20\t95\t{text}\n")
    }

    fn read_as(words: &[String]) -> Vec<String> {
        let tsv = format!("level\tpage_num\n{}", words.concat());
        paragraphs(lines_of(&tsv, 1.)).into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn a_sentence_cut_in_lines_is_one() {
        let words = [
            word(1, 10, 10, 100, "The house"),
            word(1, 118, 10, 180, "on the hill was"),
            word(2, 10, 38, 280, "painted white last"),
            word(3, 10, 66, 60, "year."),
            word(4, 10, 94, 280, "Another paragraph"),
        ];
        assert_eq!(read_as(&words), ["The house on the hill was painted white last year.", "Another paragraph"]);
    }

    #[test]
    fn columns_and_menus_stay_apart() {
        let columns = [
            word(1, 10, 10, 200, "First column goes"),
            word(1, 300, 10, 200, "Second column goes"),
            word(2, 10, 38, 200, "on down here"),
            word(2, 300, 38, 200, "on there too"),
        ];
        assert_eq!(read_as(&columns), ["First column goes on down here", "Second column goes on there too"]);
        let menu = [word(1, 10, 10, 40, "Open"), word(2, 10, 50, 150, "Save as another"), word(3, 10, 90, 40, "Quit")];
        assert_eq!(read_as(&menu), ["Open", "Save as another", "Quit"]);
        // The cells of a table are never read at exactly the same height, and it is copied in this order
        let table = [word(1, 10, 12, 80, "Customer"), word(1, 300, 10, 150, "What they bought"), word(1, 600, 11, 60, "Status")];
        assert_eq!(read_as(&table), ["Customer", "What they bought", "Status"]);
    }

    #[test]
    fn what_is_not_text_is_left_out() {
        let words =
            [word(1, 10, 10, 40, "|"), word(2, 10, 60, 40, "12:45"), word(3, 10, 110, 40, "x"), word(4, 10, 160, 40, "日")];
        assert_eq!(read_as(&words), ["日"]);
        assert!(lines_of("level\n5\t1\t1\n\u{c}", 1.).is_empty());
        let japanese = [word(1, 10, 10, 40, "日本"), word(1, 52, 10, 40, "語"), word(1, 98, 10, 40, "Linux")];
        assert_eq!(read_as(&japanese), ["日本語 Linux"]);
    }

    #[test]
    fn translations_can_always_be_read() {
        assert!((contrast([0; 3], [255; 3]) - 21.).abs() < 0.01);
        let gray = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(80, 30, image::Rgb([120, 120, 120])));
        let p = Block { text: String::new(), x: 5., y: 5., w: 60., h: 12., letter: 12., lines: 1, ink: [0; 3], size: 0. };
        assert_eq!(colors(&gray, &p), ([120; 3], [0; 3]));
        assert_eq!(colors(&gray, &Block { x: 500., ..p }).0, [0; 3]);
    }

    #[test]
    fn a_title_an_icon_and_what_is_under_are_apart() {
        let tsv = [
            "level\n",
            &word(1, 10, 10, 200, "External disk of"),
            &word(2, 10, 34, 210, "500 GB and 12 hours"),
            &word(3, 0, 90, 10, "8"),
            &word(3, 24, 90, 200, "It is too hot"),
        ];
        let mut lines = lines_of(&tsv.concat(), 1.);
        lines[0].ink = [90; 3];
        assert_eq!(
            paragraphs(lines).iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
            ["External disk of", "500 GB and 12 hours", "It is too hot"]
        );
        assert_eq!(bare("Configuracion"), bare("Configuración."));
    }

    #[test]
    fn room_and_size() {
        let shade = |x: u32| if x < 100 { 200 } else { 20 };
        let button = DynamicImage::ImageLuma8(GrayImage::from_fn(200, 40, |x, _| image::Luma([shade(x)])));
        let p = Block { text: String::new(), x: 10., y: 10., w: 50., h: 14., letter: 14., lines: 1, ink: [0; 3], size: 0. };
        assert_eq!(room(&button, &p, [200; 3]), 38);
        assert_eq!(room(&button, &Block { x: 500., y: 90., ..p }, [200; 3]), 0);
        let same = [size("sea", 8.6), size("Sea", 11.8), size("Say", 15.)];
        assert!(same.iter().all(|s| (s - 16.).abs() < 0.1), "{same:?}");
    }

    #[test]
    fn alphabets() {
        let said =
            |script, sure| format!("Page number: 0\nOrientation confidence: 9\nScript: {script}\nScript confidence: {sure}\n");
        assert_eq!(script(&said("Japanese", "2.31")).as_deref(), Some("Japanese"));
        assert_eq!((script(&said("Latin", "0.2")), script("")), (None, None));
    }

    #[test]
    fn the_box_of_a_button_is_removed() {
        let edge = |x: u32, y: u32| {
            (10..=109).contains(&x) && (10..=49).contains(&y) && ([10, 109].contains(&x) || [10, 49].contains(&y))
        };
        let letter = |x: u32, y: u32| (40..43).contains(&x) && (20..34).contains(&y);
        let img = GrayImage::from_fn(120, 60, |x, y| image::Luma([if edge(x, y) || letter(x, y) { 0 } else { 255 }]));
        let out = without_lines(img);
        assert_eq!((out.get_pixel(60, 10)[0], out.get_pixel(10, 30)[0], out.get_pixel(41, 25)[0]), (255, 255, 0));
    }

    /// Light over dark, dark over light and faint, in the same picture.
    #[test]
    fn every_text_ends_up_black_over_white() {
        // With a dark button in the light half.
        let shade = |x: u32, y: u32| if x < 100 || ((110..=170).contains(&x) && (15..=40).contains(&y)) { 20 } else { 240 };
        let mut img = GrayImage::from_fn(200, 60, |x, y| image::Luma([shade(x, y)]));
        for y in 20..30 {
            for (x, shade) in [(40, 230), (41, 230), (150, 240), (151, 240), (180, 180), (181, 180)] {
                img.put_pixel(x, y, image::Luma([shade]));
            }
        }
        let out = even(&img);
        for x in [40, 150, 180] {
            assert!(out.get_pixel(x, 25)[0] < 160, "{x}: {}", out.get_pixel(x, 25)[0]);
        }
        for x in [20, 95, 99, 100, 105, 130] {
            assert_eq!(out.get_pixel(x, 25)[0], 255, "{x}");
        }
        even(&GrayImage::new(1, 1));
    }
}
