//! The colors of Umbra: those that the interface of the system leaves written for the programs or, without them, the
//! same that it starts with.
use lb_gfx::Color;
use lb_page::draw::{mix, rgb};
use std::{path::PathBuf, time::SystemTime};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub dark: bool,
    /// Behind the tabs.
    pub back: Color,
    /// Of the bar and of the tab that is being seen.
    pub bar: Color,
    pub field: Color,
    pub menu: Color,
    pub ink: Color,
    pub soft: Color,
    pub edge: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub error: Color,
    pub notice: Color,
    pub on_notice: Color,
}

const NAMES: [&str; 12] = [
    "background",
    "surface_container",
    "surface_container_highest",
    "surface_container_high",
    "on_surface",
    "on_surface_variant",
    "outline_variant",
    "primary",
    "on_primary",
    "error",
    "secondary_container",
    "on_secondary_container",
];

const DARK: [u32; 12] = [
    0x141313, 0x201f20, 0x363435, 0x2b2a2a, 0xe6e1e1, 0xcbc5ca, 0x49464a, 0xcbc4cb, 0x322f34,
    0xffb4ab, 0x4d4b4d, 0xece6e9,
];
const LIGHT: [u32; 12] = [
    0xf1eded, 0xfdf8f8, 0xebe7e7, 0xffffff, 0x1c1b1c, 0x49464a, 0xcbc5ca, 0x615d63, 0xffffff,
    0xba1a1a, 0xe6e1e4, 0x323032,
];

impl Theme {
    fn of(c: [u32; 12]) -> Self {
        let c = c.map(rgb);
        let ink = c[4];
        // Colors from a wallpaper: whatever comes, letters can be read.
        let soft = if contrast(c[5], c[2]) >= 4.5 {
            c[5]
        } else {
            mix(c[5], ink, 0.6)
        };
        Self {
            dark: luminance(c[0]) < 0.4,
            back: c[0],
            bar: c[1],
            field: c[2],
            menu: c[3],
            ink,
            soft,
            edge: c[6],
            accent: c[7],
            on_accent: c[8],
            error: c[9],
            notice: c[10],
            on_notice: c[11],
        }
    }

    pub fn plain(dark: bool) -> Self {
        Self::of(if dark { DARK } else { LIGHT })
    }

    /// From the file of Umbra. If any color is missing, its colors are not mixed with others.
    pub fn read(text: &str) -> Option<Self> {
        let all: serde_json::Value = serde_json::from_str(text).ok()?;
        let mut out = [0; 12];
        for (to, name) in out.iter_mut().zip(NAMES) {
            *to = u32::from_str_radix(all.get(name)?.as_str()?.strip_prefix('#')?, 16).ok()?;
        }
        Some(Self::of(out))
    }
}

pub fn luminance(c: Color) -> f32 {
    let l = |v: f32| {
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
}

pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// Where the interface of the system leaves its colors.
pub fn folder() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")));
    Some(state?.join("quickshell/user/generated"))
}

/// Looks at the file again only if it has changed.
#[derive(Default)]
pub struct Watcher {
    path: Option<PathBuf>,
    seen: Option<SystemTime>,
}

impl Watcher {
    pub fn new() -> Self {
        Self {
            path: folder().map(|f| f.join("colors.json")),
            seen: None,
        }
    }

    pub fn changed(&mut self) -> Option<Theme> {
        let path = self.path.as_ref()?;
        let time = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
        if self.seen.replace(time) == Some(time) {
            return None;
        }
        Theme::read(&std::fs::read_to_string(path).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_can_be_read() {
        for t in [Theme::plain(true), Theme::plain(false)] {
            for (name, ink, paper) in [
                ("barra", t.ink, t.bar),
                ("campo", t.ink, t.field),
                ("campo, secundario", t.soft, t.field),
                ("pestañas", t.soft, t.back),
                ("menú", t.soft, t.menu),
                ("botón", t.on_accent, t.accent),
                ("aviso", t.on_notice, t.notice),
                ("error", t.error, t.bar),
            ] {
                assert!(
                    contrast(ink, paper) >= 4.5,
                    "{name} {}: {}",
                    t.dark,
                    contrast(ink, paper)
                );
            }
        }
    }

    #[test]
    fn colors_of_the_system() {
        let json: serde_json::Map<String, serde_json::Value> = NAMES
            .iter()
            .zip(LIGHT)
            .map(|(n, c)| (n.to_string(), format!("#{c:06x}").into()))
            .collect();
        let text = serde_json::to_string(&json).unwrap();
        assert_eq!(Theme::read(&text), Some(Theme::plain(false)));
        assert_eq!(Theme::read("{\"background\": \"#fff\"}"), None);
    }
}
