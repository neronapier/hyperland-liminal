//! What is seen before the desktop: frames of the boot animation and backgrounds of the boot menus.
use crate::Res;
use resvg::{tiny_skia, usvg};
use std::{fs, path::Path};

const NIGHT: &str = "#14151f";
/// The door opens in half a second, at the 50 frames per second of Plymouth.
const FRAMES: usize = 26;

fn draw(file: &Path, w: u32, h: u32, view: &str, body: &str) -> Res {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}">{body}</svg>"#);
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())?;
    let mut map = tiny_skia::Pixmap::new(w, h).ok_or("tamaño no válido")?;
    let size = tree.size();
    let scale = tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, scale, &mut map.as_mut());
    map.save_png(file)?;
    Ok(())
}

const LIGHT: &str = r##"<defs><linearGradient id="a" x1="16" y1="44" x2="48" y2="60" gradientUnits="userSpaceOnUse"><stop stop-color="#ffb98a"/><stop offset="1" stop-color="#7d6f9e"/></linearGradient></defs>"##;

/// The mark with the door open to `t` (0 to 1): the light enters from the hinge, on the left.
fn door(t: f32) -> String {
    let w = 24.0 * t;
    let (r, f) = (12.0 + w, 28.0 + w);
    format!(
        r##"{LIGHT}<clipPath id="b"><path d="M12 0h{w}v42H12z"/></clipPath>
        <path fill="#23243a" d="M12 40V16a12 12 0 0 1 24 0v24z"/>
        <path fill="#ffb98a" clip-path="url(#b)" d="M12 40V16a12 12 0 0 1 24 0v24z"/>
        <path fill="url(#a)" d="M12 44H{r}L{f} 60H28z"/>"##
    )
}

fn plymouth(out: &Path) -> Res {
    for i in 0..FRAMES {
        let t = i as f32 / (FRAMES - 1) as f32;
        // Slow at both ends: something heavy that turns.
        let t = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 };
        draw(&out.join(format!("puerta-{i}.png")), 384, 384, "0 0 64 64", &door(t))?;
    }
    let halo = r##"<radialGradient id="g"><stop stop-color="#e08a78" stop-opacity=".34"/><stop offset=".3" stop-color="#c87f86" stop-opacity=".17"/>
        <stop offset=".62" stop-color="#8d6c90" stop-opacity=".05"/><stop offset="1" stop-color="#6d6a9c" stop-opacity="0"/></radialGradient><circle cx="50" cy="50" r="50" fill="url(#g)"/>"##;
    draw(&out.join("halo.png"), 512, 512, "0 0 100 100", halo)?;
    let field = |edge: &str| {
        format!(r##"<rect x="1" y="1" width="318" height="50" rx="25" fill="#1e1f2e" stroke="{edge}" stroke-width="1.500"/>"##)
    };
    draw(&out.join("campo.png"), 640, 104, "0 0 320 52", &field("#4a4b69"))?;
    draw(&out.join("campo-error.png"), 640, 104, "0 0 320 52", &field("#ff9d8f"))?;
    draw(&out.join("punto.png"), 20, 20, "0 0 10 10", r##"<circle cx="5" cy="5" r="4.500" fill="#f1e6e0"/>"##)?;
    let lock = r##"<path fill="none" stroke="#b9b5cf" stroke-width="2" d="M8 11V7.500a4 4 0 0 1 8 0V11"/><rect x="5" y="10.500" width="14" height="10" rx="2.500" fill="#b9b5cf"/>"##;
    draw(&out.join("candado.png"), 48, 48, "0 0 24 24", lock)?;
    let caps = r##"<path fill="none" stroke="#ffb98a" stroke-width="2" stroke-linejoin="round" d="M12 4l7 7.500h-3.500V16h-7v-4.500H5zM8.500 20h7"/>"##;
    draw(&out.join("mayus.png"), 48, 48, "0 0 24 24", caps)
}

/// What the request for the password of the disk says, in each language: `disco` the first time, and `error` when it was not that one.
/// At startup there is no language, and Plymouth would draw a square instead of each letter with an accent.
const WORDS: [(&str, &str, &str); 2] = [
    ("en", "Disk password or recovery key", "That is not right. The recovery key is typed with its dashes"),
    ("es", "Contraseña del disco o clave de recuperación", "No es correcta. La clave de recuperación se escribe con sus guiones"),
];

/// Letters of 11 points, three times as big: the animation makes them fit the screen.
fn words(out: &Path) -> Res {
    let mut options = usvg::Options::default();
    options.fontdb_mut().load_font_data(fs::read("/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf")?);
    for (language, disk, wrong) in WORDS {
        let dir = out.join(language);
        fs::create_dir_all(&dir)?;
        for (name, text) in [("disco", disk), ("error", wrong)] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="3000" height="60"><text x="2" y="44" font-family="Adwaita Sans" font-size="44" fill="#c7c2db">{text}</text></svg>"##
            );
            let tree = usvg::Tree::from_str(&svg, &options)?;
            let width = tree.root().abs_bounding_box().right().ceil() as u32 + 2;
            let mut map = tiny_skia::Pixmap::new(width, 60).ok_or("tamaño no válido")?;
            resvg::render(&tree, tiny_skia::Transform::identity(), &mut map.as_mut());
            map.save_png(dir.join(format!("{name}.png")))?;
        }
    }
    Ok(())
}

/// A night background with the mark in the upper part, `size` high, and its light around.
fn night(file: &Path, w: u32, h: u32, size: f32, y: f32) -> Res {
    let (wf, hf) = (w as f32, h as f32);
    let (x, y) = (wf / 2.0 - size / 2.0, hf * y - size / 2.0);
    let (cx, cy, r, k) = (wf / 2.0, y + size * 0.45, size * 2.6, size / 64.0);
    let body = format!(
        r##"<radialGradient id="g" gradientUnits="userSpaceOnUse" cx="{cx}" cy="{cy}" r="{r}"><stop stop-color="#5c4358"/><stop offset=".45" stop-color="#2a2537"/><stop offset="1" stop-color="{NIGHT}"/></radialGradient>
        <path fill="{NIGHT}" d="M0 0h{w}v{h}H0z"/><path fill="url(#g)" d="M0 0h{w}v{h}H0z"/><g transform="translate({x} {y}) scale({k})">{}</g>"##,
        door(1.0)
    );
    draw(file, w, h, &format!("0 0 {w} {h}"), &body)
}

fn grub(out: &Path) -> Res {
    night(&out.join("fondo.png"), 1920, 1080, 190.0, 0.29)?;
    // The three pieces of the selected entry: two round ends and what is stretched between them.
    let pill = r##"<rect width="60" height="52" rx="26" fill="#ffb98a"/>"##;
    draw(&out.join("sel_w.png"), 26, 52, "0 0 26 52", pill)?;
    draw(&out.join("sel_c.png"), 4, 52, "28 0 4 52", pill)?;
    draw(&out.join("sel_e.png"), 26, 52, "34 0 26 52", pill)
}

pub fn all(out: &Path) -> Res {
    for d in ["plymouth", "grub"] {
        fs::create_dir_all(out.join(d))?;
    }
    plymouth(&out.join("plymouth"))?;
    words(&out.join("frases"))?;
    grub(&out.join("grub"))?;
    night(&out.join("limine.png"), 1920, 1080, 170.0, 0.2)?;
    night(&out.join("syslinux.png"), 640, 480, 96.0, 0.27)
}
