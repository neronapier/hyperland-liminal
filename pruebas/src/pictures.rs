//! Pictures of a few screens that do not change on their own, compared with the ones that were approved. A caret that blinks, or an
//! edge drawn a little differently on another processor, is not a difference; a button that has moved or changed its colour is.
use crate::{
    stage::{Look, Stage, WIDE, until, wait},
    *,
};
use image::{RgbImage, imageops};

/// Each value is the average of a square of this many pixels.
const SQUARE: u32 = 4;
/// From here on, a square is another one: out of 255, in the channel that changes the most.
const OTHER: u8 = 20;
/// How much of the window may be another one: in one of 1100×750, about the area of an icon.
const ALLOWED: f64 = 0.0008;
/// And never fewer squares than these: the caret of a small window, which is there or not, would already be too much.
const CARET: f64 = 24.0;

struct Shot {
    name: &'static str,
    qml: &'static str,
    look: Look,
    open: &'static str,
    page: &'static str,
}
const CLEAR: Look = Look { family: "ii", colors: "claro", language: "es_MX", size: WIDE };
const DARK: Look = Look { family: "ii", colors: "oscuro", language: "en_US", size: WIDE };
const MIRRORED: Look = Look { family: "ii", colors: "claro", language: "he_HE", size: WIDE };
const SHARE: &str = r#"{"screens":[{"name":"HEADLESS-1","size":"1600 × 900"}],"windows":[]}"#;
const SHOTS: &[Shot] = &[
    Shot { name: "accesibilidad", qml: "settings.qml", look: CLEAR, open: "{}", page: "accessibility" },
    Shot { name: "accesibilidad", qml: "settings.qml", look: DARK, open: "{}", page: "accessibility" },
    Shot { name: "barra", qml: "settings.qml", look: DARK, open: "{}", page: "bar" },
    Shot { name: "calculadora", qml: "calculadora.qml", look: CLEAR, open: "{}", page: "" },
    Shot { name: "calculadora", qml: "calculadora.qml", look: DARK, open: "{}", page: "" },
    Shot { name: "compartir", qml: "compartir.qml", look: CLEAR, open: SHARE, page: "" },
    Shot { name: "bienvenida", qml: "welcome.qml", look: DARK, open: "{}", page: "" },
    Shot { name: "accesibilidad", qml: "settings.qml", look: MIRRORED, open: "{}", page: "accessibility" },
    Shot { name: "bienvenida", qml: "welcome.qml", look: MIRRORED, open: "{}", page: "" },
];

fn small(p: &RgbImage) -> RgbImage {
    imageops::thumbnail(p, p.width() / SQUARE, p.height() / SQUARE)
}

/// How much of this one may be different.
fn allowed(p: &RgbImage) -> f64 {
    ALLOWED.max(CARET / f64::from((p.width() / SQUARE) * (p.height() / SQUARE)).max(1.0))
}

/// The part that is different, from 0 to 1.
fn difference(a: &RgbImage, b: &RgbImage) -> f64 {
    if a.dimensions() != b.dimensions() {
        return 1.0;
    }
    let (a, b) = (small(a), small(b));
    let other = a.pixels().zip(b.pixels()).filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) >= OTHER));
    other.count() as f64 / f64::from(a.width() * a.height()).max(1.0)
}

fn load(p: &Path) -> Res<RgbImage> {
    image::open(p).map(|i| i.to_rgb8()).map_err(|e| format!("{}: {e}", p.display()))
}

/// Once it stays still, and only the window.
fn take(s: &Stage, shot: &Shot) -> Res<RgbImage> {
    let extra = [("LIMINAL_OPEN", shot.open.to_owned()), ("LIMINAL_SETTINGS_PAGE", shot.page.to_owned())];
    let _p = s.open(shot.name, shot.qml, &extra)?;
    if !until(25, || !s.windows().is_empty()) {
        return Err(format!("{}: la ventana no ha salido", shot.name));
    }
    let file = s.dir.join("foto.png");
    let mut last: Option<RgbImage> = None;
    for _ in 0..15 {
        wait(1000);
        s.picture(&file)?;
        let now = load(&file)?;
        if last.as_ref().is_some_and(|l| difference(l, &now) <= ALLOWED / 4.0) {
            // The list of pages grows with each one that is added: it would be a difference in all of them.
            let list = if shot.page.is_empty() { 0 } else { 256 };
            let [x, y, w, h] = s.windows().first().ok_or("la ventana se ha cerrado")?.1.map(|n| n.max(0) as u32);
            let left = if shot.look.name() == MIRRORED.name() { 0 } else { list }; // Reflejada, la lista está a la derecha
            return Ok(imageops::crop_imm(&now, x + left, y, w.saturating_sub(list), h).to_image());
        }
        last = Some(now);
    }
    Err(format!("{}: no se queda quieta", shot.name))
}

pub fn check(accept: bool) -> Res<bool> {
    let mut good = true;
    for look in [CLEAR, DARK, MIRRORED] {
        let s = Stage::new(look, false)?;
        for shot in SHOTS.iter().filter(|x| x.look.name() == look.name()) {
            let name = format!("{}-{}.png", shot.name, look.name());
            let now = take(&s, shot)?;
            let save = |p: PathBuf| now.save(&p).map_err(|e| format!("{}: {e}", p.display()));
            save(left(&name))?;
            let approved = own("imagenes").join(&name);
            if accept {
                let _ = fs::create_dir_all(own("imagenes"));
                save(approved)?;
                continue;
            }
            let part = difference(&load(&approved)?, &now);
            let same = part <= allowed(&now);
            good &= same;
            println!("{name}: {:.3} % distinto{}", part * 100.0, if same { "" } else { " — ha cambiado" });
        }
    }
    Ok(good)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn it_sees_a_button_and_not_a_caret() {
        let base = RgbImage::from_pixel(1100, 750, Rgb([30, 30, 30]));
        let with = |w: u32, h: u32| {
            let mut p = base.clone();
            (0..w)
                .flat_map(|x| (0..h).map(move |y| (x, y)))
                .for_each(|(x, y)| p.put_pixel(400 + x, 300 + y, Rgb([200, 180, 170])));
            p
        };
        assert!(difference(&base, &with(2, 20)) <= ALLOWED);
        assert!(difference(&base, &with(90, 36)) > ALLOWED);
        let calculator = RgbImage::new(360, 580);
        assert!((14.0 / 13050.0..150.0 / 13050.0).contains(&allowed(&calculator)));
        assert_eq!(difference(&base, &RgbImage::new(10, 10)), 1.0);
    }
}
