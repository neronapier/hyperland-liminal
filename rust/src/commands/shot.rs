//! `shot`: screenshots, and what is done with a region of one: copying it, drawing on it, searching it in the web or
//! reading its text.
use crate::{
    cli::{Args, Command, flag, opt},
    graphics::image_ops,
    util::*,
};
use image::{
    DynamicImage, ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "shot",
        about: "Copia una captura del monitor activo",
        options: &[
            flag(&["--save"], "la guarda también en la carpeta de capturas"),
            flag(&["--all"], "todos los monitores"),
            opt(&["--wait"], "<ms>", "espera antes, para que se cierre lo que la ha pedido"),
        ],
        needs: &["grim", "wl-copy"],
        notify: true,
        run: whole,
        ..Command::BASE
    },
    Command {
        name: "shot region",
        args: "<copy|edit|search|text>",
        about: "Elige una zona de la pantalla y la copia, la abre para dibujar encima, la busca o copia su texto",
        needs: &["slurp", "grim", "hyprpicker"],
        notify: true,
        run: |a| {
            let shot = choose()?;
            shot.map_or(Ok(1), |s| finish(&a, &a.rest[0], s))
        },
        ..Command::BASE
    },
    Command {
        name: "shot crop",
        args: "<captura> <x,y,ancho,alto> <copy|edit|search|text>",
        about: "Lo mismo con una zona de una captura ya hecha, que se borra",
        options: &[
            opt(&["--save"], "<carpeta>", "al copiarla, la guarda también ahí"),
            flag(&["--satty"], "dibuja con satty en vez de con swappy"),
            opt(&["--engine"], "<url>", "buscador de imágenes, al que se añade la dirección de la captura"),
        ],
        needs: &["wl-copy", "swappy", "tesseract", "xdg-open"],
        notify: true,
        run: |a| {
            let file = Path::new(&a.rest[0]);
            let bytes = fs::read(file).map_err(|e| fail(file, e))?;
            let _ = fs::remove_file(file);
            finish(&a, &a.rest[2], cut(&image(&bytes)?, &a.rest[1])?)
        },
    },
    Command {
        name: "shot lightness",
        args: "<monitor>",
        about: "Claridad media de lo que muestra un monitor, de 0 a 100",
        needs: &["grim"],
        run: |a| {
            println!("{}", lightness(&grim(&["-t", "ppm", "-o", &a.rest[0], "-"])?).ok_or("grim ha dado otra cosa")?);
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "snip-search",
        about: "Busca una zona de la pantalla en Google Lens; la sube a uguu.se, que es público",
        needs: &["slurp", "grim", "xdg-open"],
        notify: true,
        run: |_| {
            let Some(region) = chosen("slurp", &[]) else { return Ok(1) };
            search(&grim(&["-g", &region, "-"])?, LENS)
        },
        ..Command::BASE
    },
];

const LENS: &str = "https://lens.google.com/uploadbyurl?url=";

fn grim(args: &[&str]) -> Res<Vec<u8>> {
    let mut c = std::process::Command::new("grim");
    let shot = run_for(Duration::from_secs(15), c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()))?;
    if shot.status.success() { Ok(shot.stdout) } else { Err("grim no pudo capturar la pantalla".into()) }
}

/// The screen stays still while choosing. None if it is cancelled.
fn choose() -> Res<Option<DynamicImage>> {
    let mut still = std::process::Command::new("hyprpicker");
    let still = still.args(["-r", "-z"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    std::thread::sleep(Duration::from_millis(200));
    let look = std::env::var("SLURP_ARGS").unwrap_or_default();
    let region = chosen("slurp", &look.split_whitespace().collect::<Vec<_>>());
    let shot = region.map(|r| image(&grim(&["-g", &r, "-l", "0", "-"])?)).transpose();
    if let Ok(mut still) = still {
        let _ = still.kill();
        let _ = still.wait();
    }
    shot
}

fn whole(a: Args) -> Res<i32> {
    std::thread::sleep(Duration::from_millis(a.number("--wait", 0)?));
    let monitor = if a.flag("--all") { None } else { Some(focused_monitor()?) };
    let mut args = vec!["-l", if a.flag("--save") { "6" } else { "1" }];
    args.extend(monitor.iter().flat_map(|m| ["-o", m.as_str()]));
    args.push("-");
    let png = grim(&args)?;
    to_clipboard(&png, "image/png")?;
    if !a.flag("--save") {
        notify("Umbra", &tr("Screenshot copied"), &tr("Paste it wherever you want with Ctrl + V."));
        return Ok(0);
    }
    let folder = folder_name();
    keep(&png, &pictures().join(&folder), "Screenshot_")?;
    let place = tr("It is in %1, inside your pictures folder.").replace("%1", &folder);
    notify("Umbra", &tr("Screenshot copied and saved"), &place);
    Ok(0)
}

/// In the language of the interface. The key is not the name itself, which other languages may not have translated.
fn folder_name() -> String {
    Some(tr("Name of the screenshots folder"))
        .filter(|n| n != "Name of the screenshots folder" && !n.contains('/'))
        .unwrap_or_else(|| "Screenshots".into())
}

fn keep(png: &[u8], dir: &Path, start: &str) -> Res<PathBuf> {
    let to = super::files::free_name(&dir.join(format!("{start}{}.png", now("%Y-%m-%d_%H.%M.%S"))));
    write(&to, png).map(|()| to)
}

fn image(bytes: &[u8]) -> Res<DynamicImage> {
    image_ops::from_bytes(bytes).ok_or_else(|| "la captura no se puede leer".into())
}

/// A region out of the picture is cut to what there is of it.
pub fn cut(img: &DynamicImage, region: &str) -> Res<DynamicImage> {
    let v: Vec<f64> = region.split(',').filter_map(|n| n.trim().parse().ok()).filter(|n: &f64| n.is_finite()).collect();
    let [x, y, w, h] = v[..] else { return Err(format!("zona no válida: {region}")) };
    let side = |at: f64, long: f64, most: u32| {
        let (from, to) = (at.round().clamp(0., most.into()), (at + long).round().clamp(0., most.into()));
        (from as u32, (to - from).max(0.) as u32)
    };
    let ((x, w), (y, h)) = (side(x, w, img.width()), side(y, h, img.height()));
    if w == 0 || h == 0 { Err("la zona está vacía".into()) } else { Ok(img.crop_imm(x, y, w, h)) }
}

/// Fast for what is only going to be pasted; smaller for what stays in the disk.
fn png(img: &DynamicImage, small: bool) -> Res<Vec<u8>> {
    let (mut out, level) = (vec![], if small { CompressionType::Default } else { CompressionType::Fast });
    let encoder = PngEncoder::new_with_quality(&mut out, level, FilterType::Adaptive);
    encoder.write_image(img.as_bytes(), img.width(), img.height(), img.color().into()).map_err(|e| e.to_string())?;
    Ok(out)
}

fn finish(a: &Args, what: &str, img: DynamicImage) -> Res<i32> {
    let option = |name| a.has(name).then(|| a.value(name)).flatten().filter(|v| !v.is_empty());
    let paste = || tr("Paste it wherever you want with Ctrl + V.");
    match what {
        "copy" => {
            let dir = option("--save").map(expand);
            let png = png(&img, dir.is_some())?;
            to_clipboard(&png, "image/png")?;
            if let Some(dir) = dir {
                keep(&png, &dir, "screenshot-")?;
                notify("Umbra", &tr("Screenshot copied and saved"), "");
            } else {
                notify("Umbra", &tr("Screenshot copied"), &paste());
            }
            Ok(0)
        }
        "edit" => {
            use std::os::unix::process::CommandExt;
            let editor = if a.has("--satty") && a.flag("--satty") { "satty" } else { "swappy" };
            let error = std::process::Command::new(editor).args(["-f", "-"]).stdin(input(&png(&img, false)?)?).exec();
            Err(format!("{editor}: {error}"))
        }
        "search" => search(&png(&img, true)?, option("--engine").unwrap_or(LENS)),
        "text" => {
            let text = read_text(&png(&img, false)?)?;
            if text.trim().is_empty() {
                notify("Umbra", &tr("No text found"), &tr("Choose a region with larger or clearer letters."));
                return Ok(1);
            }
            to_clipboard(text.as_bytes(), "text/plain")?;
            notify("Umbra", &tr("Text copied"), &paste());
            Ok(0)
        }
        _ => Err(format!("no existe «{what}»: copy, edit, search o text")),
    }
}

fn read_text(png: &[u8]) -> Res<String> {
    let languages = languages(&output("tesseract", &["--list-langs"]).unwrap_or_default());
    if languages.is_empty() {
        return Err("tesseract no tiene ningún idioma instalado (paquetes tesseract-data-…)".into());
    }
    let text = feed(Duration::from_secs(120), "tesseract", &["stdin", "stdout", "-l", &languages], png)?;
    Ok(String::from_utf8_lossy(&text).trim_end_matches(['\n', '\u{c}']).to_owned())
}

/// `eng+spa`. The first line is a title, and `osd` is not a language: it guesses which way the page is turned.
fn languages(list: &str) -> String {
    list.lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && *l != "osd").collect::<Vec<_>>().join("+")
}

fn lightness(ppm: &[u8]) -> Option<f64> {
    // `P6`, width, height, 255, and the pixels.
    let mut at = 0;
    let mut word = || {
        let from = at + ppm.get(at..)?.iter().position(|b| !b.is_ascii_whitespace())?;
        at = from + ppm[from..].iter().position(u8::is_ascii_whitespace)?;
        std::str::from_utf8(&ppm[from..at]).ok()
    };
    let (kind, w, h, most) = (word()?, word()?, word()?, word()?);
    let size = w.parse::<usize>().ok()?.checked_mul(h.parse().ok()?)?;
    let pixels = ppm.get(at + 1..).filter(|p| kind == "P6" && most == "255" && size > 0 && p.len() >= size * 3)?;
    let sum = pixels[..size * 3].as_chunks::<3>().0.iter().fold([0u64; 3], |s, p| [0, 1, 2].map(|c| s[c] + u64::from(p[c])));
    let light = 0.212656 * sum[0] as f64 + 0.715158 * sum[1] as f64 + 0.072186 * sum[2] as f64;
    Some(light / size as f64 / 2.55)
}

fn search(png: &[u8], engine: &str) -> Res<i32> {
    let link = upload("https://uguu.se/upload", png)?;
    detach("xdg-open", &[&format!("{engine}{link}")]);
    Ok(0)
}

fn upload(url: &str, png: &[u8]) -> Res<String> {
    let edge = format!("liminal{:016x}", random(usize::MAX));
    let head = format!(
        "--{edge}\r\nContent-Disposition: form-data; name=\"files[]\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\n"
    );
    let body = [head.as_bytes(), png, format!("\r\n--{edge}--\r\n").as_bytes()].concat();
    let mut res = http(60)
        .post(url)
        .header("Content-Type", format!("multipart/form-data; boundary={edge}"))
        .send(&body[..])
        .map_err(net(url))?;
    let v: Value = read_answer(url, res.body_mut())?;
    v["files"][0]["url"].as_str().map(str::to_owned).ok_or_else(|| "uguu.se no devolvió el enlace".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    #[test]
    fn regions_are_cut() {
        let img = DynamicImage::new_rgb8(100, 50);
        let size = |r: &str| cut(&img, r).map(|i| (i.width(), i.height()));
        assert_eq!(size("10,10,20,30"), Ok((20, 30)));
        assert_eq!(size("-5,40.4,20,30"), Ok((15, 10)));
        for bad in ["200,10,5,5", "1,1,0,5", "1,1,-4,5", "1,2,3", "a,1,2,3", "NaN,1,2,3", ""] {
            assert!(cut(&img, bad).is_err(), "{bad}");
        }
        let back = image(&png(&img, true).unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (100, 50));
    }

    #[test]
    fn how_light_a_screen_is() {
        let of = |px: &[u8]| lightness(&[format!("P6\n{} 1\n255\n", px.len() / 3).as_bytes(), px].concat());
        assert!((of(&[255; 9]).unwrap() - 100.).abs() < 0.01);
        assert!((of(&[0, 0, 0, 255, 255, 255]).unwrap() - 50.).abs() < 0.01);
        assert_eq!((lightness(b"P6 9 9 255 abc"), lightness(b""), lightness(b"P5 1 1 255 abc")), (None, None, None));
    }

    #[test]
    fn languages_that_can_be_read() {
        assert_eq!(languages("List of available languages in \"/usr/share/tessdata/\" (3):\neng\nosd\nspa\n"), "eng+spa");
        assert_eq!(languages(""), "");
    }

    #[test]
    fn uploads_as_a_form() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/upload", server.local_addr().unwrap());
        let seen = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let (mut got, mut buf) = (Vec::new(), [0; 4096]);
            while !got.ends_with(b"--\r\n") {
                let n = s.read(&mut buf).unwrap();
                got.extend(&buf[..n]);
            }
            let body = r#"{"files":[{"url":"https://ejemplo.test/a.png"}]}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
                .unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        assert_eq!(upload(&url, b"PNGDATA").unwrap(), "https://ejemplo.test/a.png");
        let seen = seen.join().unwrap();
        assert!(seen.contains("name=\"files[]\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--liminal"));
    }
}
