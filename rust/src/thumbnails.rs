//! Thumbnails following the freedesktop specification, at the paths ThumbnailImage.qml looks up.
use crate::{image_ops, util::*};
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use md5::{Digest, Md5};
use std::{
    fs,
    io::{Cursor, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn run(args: Vec<String>) -> Res<i32> {
    let mut a = Args(args);
    let size = a.value(&["-s", "--size"])?.unwrap_or("normal".into());
    let px = match size.as_str() {
        "normal" => 128,
        "large" => 256,
        "x-large" => 512,
        "xx-large" => 1024,
        _ => {
            eprintln!("Invalid size: {size} (normal, large, x-large, xx-large)");
            return Ok(2);
        }
    };
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let workers = a.number(&["-w", "--workers"], cores)?.max(1);
    let only_images = a.flag(&["-i", "--only_images"]);
    let recursive = a.flag(&["-r", "--recursive"]);
    let progress = a.flag(&["--machine_progress"]);
    let file = a.value(&["-f", "--file"])?;
    let dirs = a.value(&["-d", "--img_dirs", "--directory"])?;
    if !a.0.is_empty() || file.is_some() == dirs.is_some() {
        eprintln!("Usage: liminal thumbnails [--size SIZE] [--workers N] [--only_images] [--recursive] [--machine_progress] --file PATH | --directory PATH");
        return Ok(1);
    }
    let cache = cache().join("thumbnails").join(&size);
    fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;

    if let Some(f) = file {
        let Some(path) = locate(&f).filter(|p| p.is_file()) else {
            println!("File not found: {f}");
            return Ok(2);
        };
        make(&path, &cache, px)?;
        return Ok(0);
    }
    let dirs = dirs.unwrap();
    // One folder, whose name may have spaces, or several separated by spaces.
    let list = match locate(&dirs) {
        Some(d) => vec![d],
        None => dirs.split_whitespace().map(|d| locate(d).unwrap_or(d.into())).collect(),
    };
    for dir in list {
        if !dir.is_dir() {
            println!("Directory not found: {}", dir.display());
            return Ok(2);
        }
        let mut files = Vec::new();
        collect(&dir, recursive, &mut files);
        files.sort();
        println!("Found {} files in the directory: {}", files.len(), dir.display());
        if only_images {
            files.retain(|f| kind(f) == Some(Kind::Image));
            println!("Found {} images", files.len());
        }
        all(&files, &cache, px, workers, progress);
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

#[derive(PartialEq, Debug)]
enum Kind {
    Image,
    Video,
}

fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "avif" | "bmp" | "svg" | "gif" | "tif" | "tiff" | "jxl" | "heic" | "heif" => Some(Kind::Image),
        "mp4" | "webm" | "mkv" | "avi" | "mov" | "m4v" | "ogv" | "wmv" | "flv" | "mpg" | "mpeg" => Some(Kind::Video),
        _ => None,
    }
}

/// Same encoding as JavaScript's encodeURIComponent on each path component.
fn uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.!~*'()".contains(&b) {
            s.push(b as char);
        } else {
            s += &format!("%{b:02X}");
        }
    }
    s
}

fn make(path: &Path, cache: &Path, px: u32) -> Res {
    let Some(kind) = kind(path) else { return Ok(()) };
    let uri = uri(path);
    let name: String = Md5::digest(&uri).iter().map(|b| format!("{b:02x}")).collect();
    let out = cache.join(name + ".png");
    let mtime = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.mtime().to_string();
    if thumb_mtime(&out).as_deref() == Some(&mtime) {
        return Ok(());
    }
    let img = match kind {
        Kind::Image => image_ops::open(path)?,
        Kind::Video => frame(path, px)?,
    };
    let img = shrink(img, px);
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, ImageFormat::Png).map_err(|e| format!("{}: {e}", path.display()))?;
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
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-vf", &filter, "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"])
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    image_ops::from_bytes(&out.stdout).ok_or_else(|| format!("no se pudo leer el vídeo {}", path.display()))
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
        assert_eq!(uri(Path::new("/f/Año nuevo & (1)!'*~.png")), "file:///f/A%C3%B1o%20nuevo%20%26%20(1)!'*~.png");
        assert_eq!(uri(Path::new("/a+b,c;d=e@f:g$#?%[].jpg")), "file:///a%2Bb%2Cc%3Bd%3De%40f%3Ag%24%23%3F%25%5B%5D.jpg");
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
