//! Colours for KDE/Qt apps, Kate and Konsole, ported from `kde-material-you-colors` 1.10.1.
//! Templates in `assets/kde` hold JSON pointers into the exported colours, as `{{/schemes/dark/primary}}`.
use crate::{
    colors,
    m3::{self, Scheme, Variant},
    util::*,
};
use material_colors::color::Rgb;
use serde_json::{Map, Value, json};
use sha1::{Digest, Sha1};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const SCHEMES: [(&str, &str, &str); 2] = [
    ("Light", include_str!("../assets/kde/light.colors"), include_str!("../assets/kde/light.theme")),
    ("Dark", include_str!("../assets/kde/dark.colors"), include_str!("../assets/kde/dark.theme")),
];
const VARIANTS: [&str; 9] = [
    "scheme-content",
    "scheme-expressive",
    "scheme-fidelity",
    "scheme-monochrome",
    "scheme-neutral",
    "scheme-tonal-spot",
    "scheme-vibrant",
    "scheme-rainbow",
    "scheme-fruit-salad",
];
/// Text states of the Breeze colour scheme.
const EXTRAS: [(&str, u32); 5] =
    [("link", 0x2980b9), ("visited", 0x9b59b6), ("negative", 0xda4453), ("neutral", 0xf67400), ("positive", 0x27ae60)];

pub fn run(args: Vec<String>) -> Res<i32> {
    let variant = Args(args).value(&["--scheme-variant"])?.unwrap_or_default();
    apply_variant(&variant)?;
    Ok(0)
}

/// Applies the generated colours to KDE/Qt apps. Called after a wallpaper change.
pub fn apply() -> Res {
    let chosen = setting_str("appearance.palette.type");
    if VARIANTS.contains(&chosen.as_str()) {
        return apply_variant(&chosen);
    }
    apply_variant(colors::scheme_for(Path::new(&setting_str("background.wallpaperPath"))))
}

/// Same as `apply`, with the scheme already chosen (`scheme-...`, or empty for the default).
pub fn apply_variant(variant: &str) -> Res {
    if !variant.is_empty() && !VARIANTS.contains(&variant) {
        return Err(format!("variante de esquema desconocida: {variant}"));
    }
    // Quick wallpaper changes overlap; taking turns and reading the colour afterwards lets the last one win.
    let runtime = env::var_os("XDG_RUNTIME_DIR").map_or_else(env::temp_dir, PathBuf::from);
    let _turn = fs::File::create(runtime.join("liminal-kde.lock")).and_then(|f| f.lock().map(|()| f));

    let source = fs::read_to_string(generated().join("color.txt")).unwrap_or_default().replace('\n', "");
    if source.is_empty() {
        return Ok(());
    }
    let seed = parse_color(&source).ok_or_else(|| format!("color no válido en color.txt: {source}"))?;
    let dark = output("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"])
        .is_some_and(|v| v.trim_matches('\'') == "prefer-dark");

    let conf = Ini::read(&config().join("kde-material-you-colors/config.conf"));
    let option = |k: &str| conf.get("CUSTOM", k).filter(|v| !v.is_empty());
    let number = |k: &str| option(k).and_then(|v| v.parse().ok()).filter(|v: &f64| v.is_finite()).unwrap_or(1.0);
    let custom = option("custom_colors_list")
        .and_then(|l| l.split_whitespace().map(parse_color).collect::<Option<Vec<_>>>())
        .filter(|l| l.len() >= 7);

    let palette = generate(
        &source,
        seed,
        Variant::parse(variant),
        custom.as_deref(),
        number("chroma_multiplier"),
        number("tone_multiplier"),
    );
    // Not `write`: in a shared folder it would follow links the kernel refuses to follow.
    let _ = fs::write(temp_file("", ".json"), pretty(&palette));

    write_schemes(&palette)?;
    apply_scheme(dark);
    if let Some(icons) = option(if dark { "iconsdark" } else { "iconslight" }) {
        let hidden = PathBuf::from("/usr/lib/plasma-changeicons");
        if let Some(p) = which("plasma-changeicons").or_else(|| is_exec(&hidden).then_some(hidden)) {
            quiet(&p.to_string_lossy(), &[icons]);
        }
    }
    konsole(&palette["pywal"][if dark { "dark" } else { "light" }])
}

/// `#rrggbb`, `#rgb` or `r,g,b`.
fn parse_color(s: &str) -> Option<Rgb> {
    if let Some(h) = s.strip_prefix('#') {
        let full = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_owned() };
        return colors::parse_hex(&full).ok();
    }
    let v: Vec<u8> = s.split(',').map(|n| n.trim().parse().ok()).collect::<Option<_>>()?;
    let [r, g, b] = v[..] else { return None };
    Some(Rgb::new(r, g, b))
}

fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)
}

fn temp_file(kind: &str, extension: &str) -> PathBuf {
    let user = ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|v| env::var(v).ok().filter(|v| !v.is_empty()))
        .or_else(|| output("id", &["-un"]))
        .unwrap_or_default();
    env::temp_dir().join(format!("kde-material-you-colors-{kind}{user}{extension}"))
}

/// JSON indented with four spaces, like the original.
fn pretty(v: &Value) -> String {
    let two = format!("{v:#}");
    let lines: Vec<String> = two.lines().map(|l| format!("{}{l}", &l[..l.len() - l.trim_start().len()])).collect();
    lines.join("\n")
}

// ---------------------------------------------------------------- colours

/// All the colours, with the structure of the JSON the original exported.
fn generate(source: &str, seed: Rgb, variant: Variant, custom: Option<&[Rgb]>, chroma: f64, tone: f64) -> Value {
    let roles = |s: &Scheme| -> Value {
        s.adjusted(chroma, tone).into_iter().map(|(n, c)| (n.to_owned(), hex(c).into())).collect::<Map<_, _>>().into()
    };
    let tones = |p: &m3::Palette| -> Vec<Rgb> { (0..100).map(|t| p.tone(t as f64)).collect() };
    let list = |t: &[Rgb]| -> Value { t.iter().map(|c| hex(*c)).collect::<Vec<_>>().into() };

    let light = Scheme::new(m3::hct(seed), variant, false);
    let dark = Scheme::new(m3::hct(seed), variant, true);
    let extras: Map<String, Value> = EXTRAS
        .iter()
        .map(|&(name, value)| {
            let base = m3::fix_if_disliked(m3::hct(Rgb::from_u32(value)));
            let [light, dark] = [false, true].map(|d| Scheme::new(base, Variant::Vibrant, d));
            let extra = json!({
                "source": format!("#{value:06x}"),
                "value": hex(m3::rgb(&base)),
                "blended": true,
                "light": roles(&light),
                "dark": roles(&dark),
                "palette": list(&tones(&light.primary)),
            });
            (name.to_owned(), extra)
        })
        .collect();

    let (primary, secondary, tertiary, neutral) =
        (tones(&light.primary), tones(&light.secondary), tones(&light.tertiary), tones(&light.neutral));
    let schemes = json!({ "light": roles(&light), "dark": roles(&dark) });
    let terminal = |is_dark: bool| {
        let role = |mode: &str, n: &str| parse_color(schemes[mode][n].as_str().unwrap_or_default()).unwrap_or_default();
        let mode = if is_dark { "dark" } else { "light" };
        let bg = role(mode, "surface");
        let fg = secondary[if is_dark { 90 } else { 25 }];
        let accent = role(mode, "primary");
        let text = terminal_colors(is_dark, bg, custom, seed, [&primary, &tertiary, &neutral]);
        let edge = neutral[if is_dark { 99 } else { 1 }];

        let mut all = vec![bg];
        all.extend(text.iter().map(|c| blend(edge, *c, 0.95)));
        all.push(blend(bg, fg, 0.8));
        all.extend(text.iter().map(|c| blend(edge, *c, 0.82)));
        all.push(blend(bg, fg, 0.7));
        all.extend(text.iter().map(|c| blend(bg, *c, 0.7)));
        let numbered: Map<String, Value> =
            all.iter().enumerate().map(|(i, c)| (format!("color{i}"), hex(*c).into())).collect();
        json!({
            "wallpaper": source,
            "checksum": "",
            "alpha": "100",
            "special": {
                "background": hex(bg),
                "backgroundIntense": hex(blend(neutral[8], accent, 0.0)),
                "backgroundFaint": hex(blend(neutral[8], accent, 0.35)),
                "foreground": hex(blend(bg, fg, 0.98)),
                "foregroundIntense": hex(fg),
                "foregroundFaint": hex(blend(bg, fg, 0.88)),
                "cursor": schemes["dark"]["onSurface"],
            },
            "colors": numbered,
        })
    };
    let pywal = json!({ "light": terminal(false), "dark": terminal(true) });
    json!({
        "best": [hex(seed)],
        "seed": { "index": 0, "color": hex(seed) },
        "schemes": schemes,
        "palettes": {
            "primary": list(&primary),
            "secondary": list(&secondary),
            "tertiary": list(&tertiary),
            "neutral": list(&neutral),
            "neutralVariant": list(&tones(&light.neutral_variant)),
            "error": list(&tones(&light.error)),
        },
        "custom": extras,
        "extras": extras,
        "pywal": pywal,
    })
}

/// The seven text colours: the user's, or shades of the wallpaper's sorted by luminance.
fn terminal_colors(
    dark: bool,
    bg: Rgb,
    custom: Option<&[Rgb]>,
    seed: Rgb,
    [primary, tertiary, neutral]: [&[Rgb]; 3],
) -> Vec<Rgb> {
    let readable = |c: Rgb| {
        let (towards, wanted) = if dark { (neutral[99], 2.5) } else { (neutral[10], 2.0) };
        let contrast = |c: Rgb| {
            let ratio = (luminance(c) + 0.05) / (luminance(bg) + 0.05);
            if dark { ratio } else { 1.0 / ratio }
        };
        if contrast(c) >= wanted {
            return blend(c, towards, 0.12);
        }
        let (mut ratio, mut new) = (0.0, c);
        while contrast(new) < wanted && ratio < 2.0 {
            ratio += 0.01;
            new = blend(c, towards, ratio);
        }
        new
    };
    let vivid = |c: Rgb| if dark { c } else { with_hsv(c, Some(1.0), None) };

    let own = [seed];
    let mut out: Vec<Rgb> = custom
        .unwrap_or(&own)
        .iter()
        .take(7)
        .map(|c| readable(lighten(vivid(*c), neutral[99])))
        .collect();
    let mut tone = 50;
    while out.len() < 7 {
        for c in [primary[tone], tertiary[tone]] {
            out.push(readable(if dark { lighten(c, neutral[99]) } else { vivid(c) }));
        }
        tone += 8;
    }
    out.truncate(7);
    if custom.is_none() {
        out.sort_by(|a, b| luminance(*a).total_cmp(&luminance(*b)));
    }
    out
}

fn linear(v: u8) -> f64 {
    let x = v as f64 / 255.0;
    if x >= 0.04045 { ((x + 0.055) / 1.055).powf(2.4) } else { x / 12.92 }
}

fn luminance(c: Rgb) -> f64 {
    0.2126 * linear(c.red) + 0.7152 * linear(c.green) + 0.0722 * linear(c.blue)
}

/// Mixes two colours in Oklab.
fn blend(a: Rgb, b: Rgb, ratio: f64) -> Rgb {
    let lms = |c: Rgb| {
        let (r, g, b) = (linear(c.red), linear(c.green), linear(c.blue));
        [
            (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt(),
            (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt(),
            (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt(),
        ]
    };
    let (a, b) = (lms(a), lms(b));
    let mix = |i: usize| {
        let x = a[i] * (1.0 - ratio) + b[i] * ratio;
        x * x * x
    };
    let (l, m, s) = (mix(0), mix(1), mix(2));
    let channel = |x: f64| {
        // The misplaced parenthesis is the original's; kept so the colours don't change.
        let v = if x >= 0.0031308 { 1.055 * (x.powf(1.0 / 2.4) - 0.055) } else { 12.92 * x };
        m3::pyround(v * 255.0).clamp(0.0, 255.0) as u8
    };
    Rgb::new(
        channel(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
        channel(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
        channel(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
    )
}

/// Brightens very dark colours and moves them a little towards `to`.
fn lighten(c: Rgb, to: Rgb) -> Rgb {
    let l = luminance(c);
    blend(if l < 0.2 { with_hsv(c, None, Some(255.0 * (1.0 - l))) } else { c }, to, 0.2)
}

/// Replaces the HSV saturation (0-1) or value (0-255).
fn with_hsv(c: Rgb, saturation: Option<f64>, value: Option<f64>) -> Rgb {
    let (r, g, b) = (c.red as f64, c.green as f64, c.blue as f64);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (mut h, mut s) = (0.0, 0.0);
    if max != min {
        let range = max - min;
        let (rc, gc, bc) = ((max - r) / range, (max - g) / range, (max - b) / range);
        s = range / max;
        h = if r == max {
            bc - gc
        } else if g == max {
            2.0 + rc - bc
        } else {
            4.0 + gc - rc
        };
        h = (h / 6.0).rem_euclid(1.0);
    }
    let (s, v) = (saturation.unwrap_or(s), value.unwrap_or(max));
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Rgb::new(r as u8, g as u8, b as u8)
}

// ---------------------------------------------------------------- files

fn render(template: &str, colors: &Value) -> Res<String> {
    let mut parts = template.split("{{");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (path, rest) = part.split_once("}}").ok_or("plantilla sin cerrar")?;
        let color = colors.pointer(path).and_then(Value::as_str).ok_or_else(|| format!("plantilla: falta {path}"))?;
        out += color.trim_start_matches('#');
        out += rest;
    }
    Ok(out)
}

fn scheme_path(name: &str, suffix: &str) -> PathBuf {
    data().join(format!("color-schemes/MaterialYou{name}{suffix}.colors"))
}

fn write_schemes(colors: &Value) -> Res {
    for (name, scheme, theme) in SCHEMES {
        let mode = name.to_lowercase();
        let text = render(scheme, colors)?;
        for suffix in ["2", ""] {
            write(&scheme_path(name, suffix), &text)?;
        }
        let mut darker = Ini::parse(&text);
        let bg = colors["pywal"][&mode]["special"]["background"].as_str().unwrap_or_default();
        for section in ["Colors:Header][Inactive", "Colors:Header"] {
            darker.set(section, "BackgroundNormal", bg);
        }
        for n in ["", "2"] {
            darker.set("General", "Name", &format!("Material You {name} (darker titlebar{n})"));
            write(&scheme_path(name, &format!("_darker_titlebar{n}")), darker.text())?;
        }
        let theme_file = data().join(format!("org.kde.syntax-highlighting/themes/material-you-{mode}.theme"));
        write(&theme_file, render(theme, colors)?)?;
    }
    Ok(())
}

fn apply_scheme(dark: bool) {
    let name = if dark { "Dark" } else { "Light" };
    let set = |suffix: &str| quiet("plasma-apply-colorscheme", &[&scheme_path(name, suffix).to_string_lossy()]);
    // Plasma ignores a scheme that is already in use, so go through its copy first.
    set("2");
    let globals = config().join("kdeglobals");
    if !set("") || !globals.is_file() {
        return;
    }
    // An unreadable kdeglobals is left alone instead of being replaced by an almost empty one.
    if let (Ok(scheme), Ok(text)) = (fs::read(scheme_path(name, "")), fs::read_to_string(&globals)) {
        let hash: String = Sha1::digest(&scheme).iter().map(|b| format!("{b:02x}")).collect();
        let mut ini = Ini::parse(&text);
        ini.set("General", "ColorSchemeHash", &hash);
        let _ = write(&globals, ini.text());
    }
}

/// Minimal KDE-style configuration file: keeps order, drops comments.
#[derive(Default)]
struct Ini(Vec<(String, Vec<(String, Option<String>)>)>);

impl Ini {
    fn read(path: &Path) -> Self {
        Self::parse(&fs::read_to_string(path).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let mut ini = Self::default();
        let mut section = String::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#', ';'])) {
            if let Some((name, _)) = line.strip_prefix('[').and_then(|l| l.rsplit_once(']')) {
                section = name.to_owned();
                ini.section(name);
            } else {
                match line.split_once('=') {
                    Some((k, v)) => ini.put(&section, k.trim(), Some(v.trim())),
                    None => ini.put(&section, line, None),
                }
            }
        }
        ini
    }

    fn section(&mut self, name: &str) -> &mut Vec<(String, Option<String>)> {
        let i = self.0.iter().position(|s| s.0 == name).unwrap_or_else(|| {
            self.0.push((name.to_owned(), vec![]));
            self.0.len() - 1
        });
        &mut self.0[i].1
    }

    fn put(&mut self, section: &str, key: &str, value: Option<&str>) {
        let value = value.map(str::to_owned);
        let keys = self.section(section);
        match keys.iter_mut().find(|k| k.0 == key) {
            Some(k) => k.1 = value,
            None => keys.push((key.to_owned(), value)),
        }
    }

    fn set(&mut self, section: &str, key: &str, value: &str) {
        self.put(section, key, Some(value));
    }

    fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.0.iter().find(|s| s.0 == section)?.1.iter().find(|k| k.0 == key)?.1.as_deref()
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for (name, keys) in &self.0 {
            if !name.is_empty() {
                out += &format!("[{name}]\n");
            }
            for (k, v) in keys {
                out += &v.as_ref().map_or_else(|| format!("{k}\n"), |v| format!("{k}={v}\n"));
            }
            out.push('\n');
        }
        out
    }
}

// ---------------------------------------------------------------- Konsole

fn konsole(colors: &Value) -> Res {
    let dir = data().join("konsole");
    let file = dir.join("MaterialYou.colorscheme");
    let mut scheme = Ini::read(&file);
    let mut set = |section: &str, color: &Value| {
        let c = color.as_str().and_then(parse_color).unwrap_or_default();
        scheme.set(section, "Color", &format!("{},{},{}", c.red, c.green, c.blue));
    };
    let ground = |set: &mut dyn FnMut(&str, &Value), section: &str, key: &str| {
        for suffix in ["", "Intense", "Faint"] {
            set(&format!("{section}{suffix}"), &colors["special"][format!("{key}{suffix}")]);
        }
    };
    ground(&mut set, "Background", "background");
    for i in 0..8 {
        for (n, suffix) in ["", "Intense", "Faint"].iter().enumerate() {
            set(&format!("Color{i}{suffix}"), &colors["colors"][format!("color{}", i + n * 8)]);
        }
    }
    ground(&mut set, "Foreground", "foreground");
    scheme.set("General", "Description", "MaterialYou");
    scheme.set("General", "Opacity", "1.0");
    scheme.set("General", "Blur", "false");
    write(&file, scheme.text())?;
    scheme.set("General", "Description", "MaterialYouAlt");
    write(&dir.join("MaterialYouAlt.colorscheme"), scheme.text())?;

    let name = default_profile(&config().join("konsolerc"))?;
    let path = dir.join(format!("{name}.profile"));
    let mut profile = Ini::read(&path);
    if !path.exists() {
        profile.set("General", "Name", &name);
        profile.set("General", "Parent", "FALLBACK/");
    }
    profile.set("Appearance", "ColorScheme", "MaterialYou");
    write(&path, profile.text())?;
    // Twin profile: open sessions only reload their colours when they change profile.
    let mut twin = Ini::default();
    twin.set("Appearance", "ColorScheme", "MaterialYouAlt");
    twin.set("General", "Name", "TempMyou");
    twin.set("General", "Parent", &name);
    write(&dir.join("TempMyou.profile"), twin.text())?;
    reload_konsole(&name);
    Ok(())
}

/// Name of Konsole's default profile; sets one when there is none.
fn default_profile(rc: &Path) -> Res<String> {
    const NAME: &str = "Profile 1";
    let entry = format!("DefaultProfile={NAME}.profile");
    let mut text = match fs::read_to_string(rc) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", rc.display())),
    };
    let current = text.lines().filter_map(|l| l.strip_prefix("DefaultProfile=")).next_back();
    match current.map(|v| v.trim().replace(".profile", "")) {
        Some(name) if !name.is_empty() => return Ok(name),
        Some(_) => text = text.replace("DefaultProfile=", &entry),
        None if text.contains("[Desktop Entry]") => {
            text = text.replace("[Desktop Entry]", &format!("[Desktop Entry]\n{entry}\n"));
        }
        None => {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text += &format!("[Desktop Entry]\n{entry}\n");
        }
    }
    write(rc, text)?;
    Ok(NAME.to_owned())
}

/// Calls a D-Bus method and returns its first result.
fn dbus(service: &str, path: &str, interface: &str, method: &str, args: &[&str]) -> Option<Value> {
    let call = ["--user", "--json=short", "--timeout=5", "call", service, path, interface, method];
    let out = output("busctl", &[&call, args].concat())?;
    serde_json::from_str::<Value>(&out).ok()?["data"].get(0).cloned()
}

fn reload_konsole(profile: &str) {
    const SESSION: &str = "org.kde.konsole.Session";
    let bus = "org.freedesktop.DBus";
    let names = dbus(bus, "/org/freedesktop/DBus", bus, "ListNames", &[]).unwrap_or_default();
    let services = names.as_array().into_iter().flatten().filter_map(Value::as_str);
    let node = regex::Regex::new(r#"<node name="([^"/]+)""#).expect("expresión fija");
    for service in services.filter(|s| s.contains("org.kde.konsole")) {
        let xml = dbus(service, "/Sessions", "org.freedesktop.DBus.Introspectable", "Introspect", &[]).unwrap_or_default();
        for session in node.captures_iter(xml.as_str().unwrap_or_default()) {
            let path = format!("/Sessions/{}", &session[1]);
            let Some(current) = dbus(service, &path, SESSION, "profile", &[]) else { continue };
            let new = if current == profile { "TempMyou" } else { profile };
            dbus(service, &path, SESSION, "setProfile", &["s", new]);
            let _ = fs::write(temp_file("konsole-profile-", ""), new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_renders() {
        let seed = Rgb::from_u32(0x3f7ab5);
        let colors = generate("#3f7ab5", seed, Variant::TonalSpot, None, 1.0, 1.0);
        for (name, scheme, theme) in SCHEMES {
            assert!(!render(scheme, &colors).unwrap().contains("{{"), "{name}");
            assert!(serde_json::from_str::<Value>(&render(theme, &colors).unwrap()).is_ok(), "{name}");
        }
    }

    #[test]
    fn ini_keeps_order_and_foreign_keys() {
        let mut ini = Ini::parse("suelta=1\n[A][Inactive]\nx = 1\n# nota\n\n[B]\nruta[$e]=a=b\nsola\n");
        ini.set("A][Inactive", "x", "2");
        ini.set("C", "n", "3");
        assert_eq!(ini.text(), "suelta=1\n\n[A][Inactive]\nx=2\n\n[B]\nruta[$e]=a=b\nsola\n\n[C]\nn=3\n\n");
    }

    #[test]
    fn colours_are_parsed_or_rejected() {
        assert_eq!(parse_color("#0af"), Some(Rgb::from_u32(0x00aaff)));
        assert_eq!(parse_color("1,2,3"), Some(Rgb::new(1, 2, 3)));
        for bad in ["", "azul", "#12", "1,2", "1,2,300", "#ñé"] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
    }
}
