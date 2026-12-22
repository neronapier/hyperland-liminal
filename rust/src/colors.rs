//! Terminal palette, scheme choice and colours for terminals and code editors.
use crate::{
    image_ops::{self, Img, bicubic},
    m3::{self, Scheme, Variant},
    util::*,
};
use material_colors::{
    color::Rgb,
    hct::Hct,
    quantize::{Quantizer, QuantizerCelebi},
};
use std::{fs, path::Path};

pub fn hex(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c.red, c.green, c.blue)
}

pub fn parse_hex(s: &str) -> Res<Rgb> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return Err(format!("color no válido: {s}"));
    }
    u32::from_str_radix(h, 16).map(Rgb::from_u32).map_err(|_| format!("color no válido: {s}"))
}

/// Main colour of an image.
pub fn source_color(path: &Path) -> Res<Rgb> {
    let img = Img::rgb(&image_ops::open(path)?);
    let area = (img.w * img.h) as f64;
    let scale = if area > 16384.0 { (16384.0 / area).sqrt() } else { 1.0 };
    let side = |v: usize| m3::pyround(v as f64 * scale).max(1.0) as usize;
    let (w, h) = (side(img.w), side(img.h));
    let img = if w < img.w || h < img.h { img.resize_pillow(w, h, 2.0, bicubic) } else { img };
    let pixels: Vec<Rgb> = img.px.chunks_exact(3).map(|p| Rgb::new(p[0], p[1], p[2])).collect();
    let mut colors: Vec<(Rgb, u32)> = QuantizerCelebi::quantize(&pixels, 128).color_to_count.into_iter().collect();
    colors.sort_by_key(|c| c.0.as_u32());
    Ok(score(&colors))
}

fn score(colors: &[(Rgb, u32)]) -> Rgb {
    let total: f64 = colors.iter().map(|c| c.1 as f64).sum();
    let hcts: Vec<(Hct, f64)> = colors.iter().map(|c| (m3::hct(c.0), c.1 as f64)).collect();
    let mut by_hue = [0.0; 360];
    for (h, n) in &hcts {
        by_hue[h.get_hue() as usize % 360] += n;
    }
    let mut excited = [0.0; 360];
    for (hue, n) in by_hue.iter().enumerate() {
        for i in 0..30 {
            excited[(hue + 360 - 14 + i) % 360] += n / total;
        }
    }
    let mut best: Option<(f64, Hct)> = None;
    for (h, _) in hcts {
        let p = excited[m3::pyround(h.get_hue()) as usize % 360];
        if h.get_chroma() < 5.0 || p <= 0.01 {
            continue;
        }
        let weight = if h.get_chroma() < 48.0 { 0.1 } else { 0.3 };
        let s = p * 70.0 + (h.get_chroma() - 48.0) * weight;
        if best.as_ref().is_none_or(|b| s > b.0) {
            best = Some((s, h));
        }
    }
    best.map_or(Rgb::from_u32(0x4285F4), |b| m3::rgb(&b.1))
}

pub struct Terminal<'a> {
    pub base: &'a Path,
    pub harmony: f64,
    pub threshold: f64,
    pub fg_boost: f64,
}

/// `$name: value;` lines, the format the templates use.
pub fn scss(source: Rgb, dark: bool, variant: Variant, term: Option<Terminal>) -> Res<Vec<(String, String)>> {
    let scheme = Scheme::new(m3::hct(source), variant, dark);
    let mut out: Vec<(String, String)> =
        vec![("darkmode".into(), if dark { "True" } else { "False" }.into()), ("transparent".into(), "False".into())];
    let colors = scheme.colors();
    let get = |n: &str| colors.iter().find(|c| c.0 == n).map(|c| c.1).expect("color");
    out.extend(colors.iter().map(|(n, c)| (n.to_string(), hex(*c))));
    let fixed = if dark {
        ["#B5CCBA", "#213528", "#374B3E", "#D1E9D6"]
    } else {
        ["#4F6354", "#FFFFFF", "#D1E8D5", "#0C1F13"]
    };
    for (n, v) in ["success", "onSuccess", "successContainer", "onSuccessContainer"].iter().zip(fixed) {
        out.push((n.to_string(), v.into()));
    }
    let Some(t) = term else { return Ok(out) };
    let base = read_json(t.base).ok_or_else(|| format!("no se pudo leer {}", t.base.display()))?;
    let base = base[if dark { "dark" } else { "light" }].as_object().ok_or("esquema de terminal no válido")?.clone();
    let key = m3::hct(get("primary_paletteKeyColor"));
    let boost = |h: Hct, chroma: f64, tone: f64| {
        m3::rgb(&Hct::from(h.get_hue(), h.get_chroma() * chroma, h.get_tone() * tone))
    };
    for (name, value) in base {
        let c = match name.as_str() {
            "term0" => boost(m3::hct(get("surfaceContainerLow")), 1.2, 0.95),
            "term15" => boost(m3::hct(get("onSurface")), 3.0, 1.0),
            _ => {
                let from = m3::hct(parse_hex(value.as_str().unwrap_or_default())?);
                let turn = (m3::difference_degrees(from.get_hue(), key.get_hue()) * t.harmony).min(t.threshold);
                let hue = m3::sanitize(from.get_hue() + turn * m3::rotation_direction(from.get_hue(), key.get_hue()));
                let h = m3::hct(m3::rgb(&Hct::from(hue, from.get_chroma(), from.get_tone())));
                boost(h, 1.0, 1.0 + if dark { t.fg_boost } else { -t.fg_boost })
            }
        };
        out.push((name, hex(c)));
    }
    Ok(out)
}

pub fn print_scss(v: &[(String, String)]) -> String {
    v.iter().map(|(n, c)| format!("${n}: {c};\n")).collect()
}

/// Hasler and Süsstrunk's colourfulness.
pub fn colorfulness(path: &Path) -> Res<f64> {
    let mut img = Img::rgb(&image_ops::open(path)?);
    let m = img.w.max(img.h);
    if m > 128 {
        let s = 128.0 / m as f64;
        img = img.resize_area(((img.w as f64 * s) as usize).max(1), ((img.h as f64 * s) as usize).max(1));
    }
    let n = (img.w * img.h) as f64;
    let stats = |f: &dyn Fn(f64, f64, f64) -> f64| {
        let v: Vec<f64> = img.px.chunks_exact(3).map(|p| f(p[0] as f64, p[1] as f64, p[2] as f64)).collect();
        let mean = v.iter().sum::<f64>() / n;
        (mean, v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n)
    };
    let (rg, vrg) = stats(&|r, g, _| (r - g).abs());
    let (yb, vyb) = stats(&|r, g, b| (0.5 * (r + g) - b).abs());
    Ok((vrg + vyb).sqrt() + 0.3 * (rg * rg + yb * yb).sqrt())
}

pub fn scheme_for(path: &Path) -> &'static str {
    match colorfulness(path) {
        Ok(c) if c < 40.0 => "scheme-neutral",
        _ => "scheme-tonal-spot",
    }
}

fn load_scss() -> Vec<(String, String)> {
    fs::read_to_string(generated().join("material_colors.scss"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (n, v) = l.trim_end_matches(';').split_once(": ")?;
            Some((n.to_owned(), v.trim_start_matches('#').to_owned()))
        })
        .collect()
}

/// Fills a `$name #` template.
fn fill(template: &str, colors: &[(String, String)]) -> String {
    colors.iter().fold(template.to_owned(), |t, (n, v)| t.replace(&format!("{n} #"), v))
}

/// Recolours open terminals and kitty.
pub fn apply_terminals() -> Res {
    if shell_config().is_file() && setting("appearance.wallpaperTheming.enableTerminal") != Some(true.into()) {
        return Ok(());
    }
    let colors = load_scss();
    let (from, to) = (shell_dir().join("scripts/colors/terminal"), generated().join("terminal"));
    if let Ok(t) = fs::read_to_string(from.join("kitty-theme.conf")) {
        write(&to.join("kitty-theme.conf"), fill(&t, &colors))?;
        for pid in pids_of("kitty") {
            signal(pid, libc::SIGUSR1);
        }
    }
    if let Ok(t) = fs::read_to_string(from.join("sequences.txt")) {
        let seq = fill(&t, &colors).replace("$alpha", "100");
        write(&to.join("sequences.txt"), &seq)?;
        send_to_terminals(seq.as_bytes());
    }
    Ok(())
}

fn send_to_terminals(seq: &[u8]) {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let Ok(dir) = fs::read_dir("/dev/pts") else { return };
    for e in dir.flatten() {
        if e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())) {
            // Non-blocking: a stopped terminal must not hang the wallpaper change.
            let flags = libc::O_NONBLOCK | libc::O_NOCTTY;
            if let Ok(mut f) = fs::OpenOptions::new().write(true).custom_flags(flags).open(e.path()) {
                let _ = f.write_all(seq);
            }
        }
    }
}

/// Accent colour for VS Code and its forks (Material Code extension).
pub fn apply_editors() -> Res {
    let Ok(color) = fs::read_to_string(generated().join("color.txt")) else { return Ok(()) };
    for app in ["Code", "VSCodium", "Code - OSS", "Code - Insiders", "Cursor", "Antigravity", "Windsurf"] {
        let file = config().join(app).join("User/settings.json");
        if let Ok(t) = fs::read_to_string(&file) {
            if let Some(new) = set_editor_color(&t, color.trim()) {
                write(&file, new)?;
            }
        }
    }
    Ok(())
}

/// Edits the text, not the parsed JSON: these files may have comments.
fn set_editor_color(text: &str, color: &str) -> Option<String> {
    const KEY: &str = "\"material-code.primaryColor\"";
    if let Some(k) = text.find(KEY) {
        let from = k + KEY.len();
        let colon = from + text[from..].find(':')?;
        let open = colon + text[colon..].find('"')? + 1;
        let close = open + text[open..].find('"')?;
        return Some(format!("{}{color}{}", &text[..open], &text[close..]));
    }
    let end = text.rfind('}')?;
    let body = text[..end].trim_end();
    let comma = if body.ends_with(['{', ',']) { "" } else { "," };
    Some(format!("{body}{comma}\n  {KEY}: \"{color}\"\n{}", &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_settings() {
        let f = |t| set_editor_color(t, "#AABBCC").unwrap();
        assert_eq!(f("{\n  \"a\": 1\n}\n"), "{\n  \"a\": 1,\n  \"material-code.primaryColor\": \"#AABBCC\"\n}\n");
        assert_eq!(f("{}"), "{\n  \"material-code.primaryColor\": \"#AABBCC\"\n}");
        assert_eq!(f("{ // x\n\"material-code.primaryColor\" : \"#000000\", \"b\": 2}"),
            "{ // x\n\"material-code.primaryColor\" : \"#AABBCC\", \"b\": 2}");
    }

    #[test]
    fn templates() {
        let c = vec![("$term1".to_owned(), "112233".to_owned()), ("$term11".to_owned(), "445566".to_owned())];
        assert_eq!(fill("a #$term1 # b #$term11 #", &c), "a #112233 b #445566");
    }
}
