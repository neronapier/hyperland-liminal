//! Thumbnails following the freedesktop specification, at the paths ThumbnailImage.qml looks up.
use super::files::uri;
use crate::{
    cli::{Args, Command, flag, opt},
    graphics::image_ops,
    util::*,
};
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use md5::{Digest, Md5};
use std::{
    fs,
    io::{Cursor, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Sizes of the specification.
const SIZES: [(&str, u32); 4] = [("normal", 128), ("large", 256), ("x-large", 512), ("xx-large", 1024)];

pub const COMMANDS: &[Command] = &[Command {
    name: "thumbnails",
    about: "Crea las miniaturas que faltan de un archivo o de una carpeta",
    options: &[
        opt(&["-f", "--file"], "<archivo>", "hace solo la de este archivo"),
        opt(&["-d", "--directory", "--img_dirs"], "<carpeta>", "hace las de esta carpeta, o de varias separadas por espacios"),
        opt(&["-s", "--size"], "<tamaño>", "normal (128), large (256), x-large (512) o xx-large (1024)"),
        flag(&["-r", "--recursive"], "entra en las subcarpetas"),
        flag(&["-i", "--only_images"], "sin vídeos"),
        opt(&["-w", "--workers"], "<n>", "cuántas se hacen a la vez; por defecto, una por núcleo"),
        flag(&["--machine_progress"], "imprime el progreso como lo lee la interfaz"),
    ],
    needs: &["ffmpeg", "magick"],
    run: thumbnails,
    ..Command::BASE
}];

fn thumbnails(a: Args) -> Res<i32> {
    let size = a.value("--size").unwrap_or("normal");
    let px = SIZES.iter().find(|s| s.0 == size).ok_or_else(|| format!("tamaño desconocido: {size}"))?.1;
    let cores = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let workers = a.number("--workers", cores)?.max(1);
    let (file, dirs) = (a.value("--file"), a.value("--directory"));
    if file.is_some() == dirs.is_some() {
        return Err("hace falta --file o --directory, y solo uno de los dos".into());
    }
    let cache = cache().join("thumbnails").join(size);
    fs::create_dir_all(&cache).map_err(|e| fail(&cache, e))?;

    if let Some(f) = file {
        let path = locate(f).filter(|p| p.is_file()).ok_or_else(|| format!("no existe el archivo {f}"))?;
        make(&path, &cache, px)?;
        return Ok(0);
    }
    let dirs = dirs.unwrap_or_default();
    // One folder, whose name may have spaces, or several separated by spaces.
    let list = match locate(dirs) {
        Some(d) => vec![d],
        None => dirs.split_whitespace().map(|d| locate(d).unwrap_or(d.into())).collect(),
    };
    for dir in list {
        if !dir.is_dir() {
            return Err(format!("no existe la carpeta {}", dir.display()));
        }
        let mut files = Vec::new();
        collect(&dir, a.flag("--recursive"), &mut files);
        files.sort();
        println!("Found {} files in the directory: {}", files.len(), dir.display());
        if a.flag("--only_images") {
            files.retain(|f| image_ops::kind(f) == Some(image_ops::Kind::Image));
            println!("Found {} images", files.len());
        }
        all(&files, &cache, px, workers, a.flag("--machine_progress"));
    }
    println!("Thumbnail Generation Completed!");
    Ok(0)
}

/// Absolute path of something that exists, given as a path or as a (maybe encoded) file URL.
fn locate(s: &str) -> Option<PathBuf> {
    let s = s.strip_prefix("file://").unwrap_or(s);
    [expand(s), PathBuf::from(decode(s))].into_iter().find(|p| p.exists()).and_then(|p| std::path::absolute(p).ok())
}

fn decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = s.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn collect(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_file() {
            out.push(path);
        } else if recursive && e.file_type().is_ok_and(|t| t.is_dir()) {
            collect(&path, true, out);
        }
    }
}

fn all(files: &[PathBuf], cache: &Path, px: u32, workers: usize, progress: bool) {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(0);
    std::thread::scope(|s| {
        for _ in 0..workers.min(files.len()) {
            s.spawn(|| {
                while let Some(f) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result = make(f, cache, px);
                    let mut done = done.lock().unwrap();
                    *done += 1;
                    if let Err(e) = result {
                        eprintln!("{e}");
                    }
                    if progress {
                        println!("PROGRESS {done}/{} FILE {}", files.len(), f.display());
                        let _ = std::io::stdout().flush();
                    }
                }
            });
        }
    });
}

/// Makes the thumbnail if it is missing and returns where it is. None for what has none.
pub fn thumbnail(path: &Path, size: &str) -> Res<Option<PathBuf>> {
    let px = SIZES.iter().find(|s| s.0 == size).ok_or_else(|| format!("tamaño desconocido: {size}"))?.1;
    let cache = cache().join("thumbnails").join(size);
    // The thumbnails themselves don't need another one.
    if path.starts_with(&cache) {
        return Ok(Some(path.into()));
    }
    fs::create_dir_all(&cache).map_err(|e| fail(&cache, e))?;
    make(path, &cache, px)?;
    Ok(Some(target(path, &cache)).filter(|t| t.exists()))
}

fn target(path: &Path, cache: &Path) -> PathBuf {
    let name: String = Md5::digest(uri::of(path)).iter().map(|b| format!("{b:02x}")).collect();
    cache.join(name + ".png")
}

fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

fn make(path: &Path, cache: &Path, px: u32) -> Res {
    let kind = image_ops::kind(path);
    if kind.is_none() && !is_pdf(path) {
        return Ok(());
    }
    let (uri, out) = (uri::of(path), target(path, cache));
    let mtime = fs::metadata(path).map_err(|e| fail(path, e))?.mtime().to_string();
    if thumb_mtime(&out).as_deref() == Some(&mtime) {
        return Ok(());
    }
    let img = match kind {
        Some(image_ops::Kind::Image) => image_ops::open(path)?,
        Some(image_ops::Kind::Video) => frame(path, px)?,
        None => page(path, px)?,
    };
    let img = shrink(img, px);
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, ImageFormat::Png).map_err(|e| fail(path, e))?;
    write(&out, tag(&png.into_inner(), &[("Thumb::URI", &uri), ("Thumb::MTime", &mtime)]))?;
    // The specification asks for private thumbnails.
    fs::set_permissions(&out, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())
}

/// Fits the image in a square, without enlarging it.
fn shrink(img: DynamicImage, px: u32) -> DynamicImage {
    let img = if img.color().has_alpha() { img.to_rgba8().into() } else { DynamicImage::from(img.to_rgb8()) };
    if img.width() <= px && img.height() <= px { img } else { img.resize(px, px, FilterType::Triangle) }
}

fn frame(path: &Path, px: u32) -> Res<DynamicImage> {
    // «thumbnail» picks a representative frame, so a black intro is not chosen; scaling first saves memory.
    let filter = format!("scale='min({px},iw)':'min({px},ih)':force_original_aspect_ratio=decrease,thumbnail");
    let mut ffmpeg = std::process::Command::new("ffmpeg");
    ffmpeg.args(["-nostdin", "-v", "error", "-i"]).arg(path).args(["-vf", &filter]);
    ffmpeg.args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"]);
    let out = run_for(image_ops::LIMIT, ffmpeg.stdout(Stdio::piped()).stderr(Stdio::null()))?;
    image_ops::from_bytes(&out.stdout).ok_or_else(|| format!("no se pudo leer el vídeo {}", path.display()))
}

/// First page of a PDF, if the program that draws them is installed.
fn page(path: &Path, px: u32) -> Res<DynamicImage> {
    let mut c = std::process::Command::new("pdftoppm");
    c.args(["-png", "-singlefile", "-f", "1", "-l", "1", "-scale-to", &px.to_string()]).arg(path);
    let out = run_for(image_ops::LIMIT, c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()))?;
    image_ops::from_bytes(&out.stdout).ok_or_else(|| format!("no se pudo leer el PDF {}", path.display()))
}

/// Adds text chunks right after the PNG header, which always takes 25 bytes.
fn tag(png: &[u8], texts: &[(&str, &str)]) -> Vec<u8> {
    let (head, rest) = png.split_at(PNG_SIGNATURE.len() + 25);
    let mut out = head.to_vec();
    for (k, v) in texts {
        let body = [b"tEXt", k.as_bytes(), b"\0", v.as_bytes()].concat();
        out.extend((body.len() as u32 - 4).to_be_bytes());
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    out.extend(rest);
    out
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &b| (0..8).fold(crc ^ b as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())))
}

/// Modification time of the original written in an existing thumbnail.
fn thumb_mtime(file: &Path) -> Option<String> {
    let mut f = fs::File::open(file).ok()?;
    let mut sig = [0; 8];
    f.read_exact(&mut sig).ok()?;
    if sig != PNG_SIGNATURE {
        return None;
    }
    loop {
        let mut head = [0; 8];
        f.read_exact(&mut head).ok()?;
        let len = u32::from_be_bytes(head[..4].try_into().unwrap()) as u64;
        if &head[4..] == b"IDAT" {
            return None;
        }
        let mut body = Vec::new();
        Read::by_ref(&mut f).take(len + 4).read_to_end(&mut body).ok()?;
        if let Some(v) = body.strip_prefix(b"Thumb::MTime\0").filter(|_| &head[4..] == b"tEXt") {
            return String::from_utf8(v[..v.len().checked_sub(4)?].to_vec()).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_javascript() {
        // encodeURIComponent("Año nuevo & (1)!'*~.png") from a JavaScript engine.
        assert_eq!(uri::of(Path::new("/f/Año nuevo & (1)!'*~.png")), "file:///f/A%C3%B1o%20nuevo%20%26%20(1)!'*~.png");
        assert_eq!(uri::of(Path::new("/a+b,c;d=e@f:g$#?%[].jpg")), "file:///a%2Bb%2Cc%3Bd%3De%40f%3Ag%24%23%3F%25%5B%5D.jpg");
        assert_eq!(decode("/A%C3%B1o%20100%"), "/Año 100%");
    }

    #[test]
    fn metadata_round_trip() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(3, 2).write_to(&mut png, ImageFormat::Png).unwrap();
        let file = std::env::temp_dir().join(format!("liminal-thumb-{}.png", std::process::id()));
        fs::write(&file, png.get_ref()).unwrap();
        assert_eq!(thumb_mtime(&file), None);
        let tagged = tag(png.get_ref(), &[("Thumb::URI", "file:///x"), ("Thumb::MTime", "42")]);
        fs::write(&file, &tagged).unwrap();
        assert_eq!(thumb_mtime(&file).as_deref(), Some("42"));
        fs::remove_file(&file).unwrap();
        assert_eq!(image::load_from_memory(&tagged).unwrap().width(), 3);
    }

    #[test]
    fn never_enlarges() {
        let size = |w, h| {
            let i = shrink(DynamicImage::new_rgb8(w, h), 128);
            (i.width(), i.height())
        };
        assert_eq!(size(50, 20), (50, 20));
        assert_eq!(size(1920, 1080), (128, 72));
    }
}
