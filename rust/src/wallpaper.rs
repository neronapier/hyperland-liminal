//! `wallpaper` changes the background and recolours everything from it; `colors` exposes the parts.
use crate::{ai, colors, image_ops, kde, m3::Variant, util::*};
use serde_json::Value;
use std::{
    fs,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::Duration,
};

const APP: &str = "Wallpaper switcher";
const TYPES: [&str; 8] = [
    "scheme-content",
    "scheme-expressive",
    "scheme-fidelity",
    "scheme-fruit-salad",
    "scheme-monochrome",
    "scheme-neutral",
    "scheme-rainbow",
    "scheme-tonal-spot",
];
const VIDEO_OPTS: &str = "no-audio loop hwdec=auto scale=bilinear interpolation=no video-sync=display-resample \
    panscan=1.0 video-scale-x=1.0 video-scale-y=1.0 video-align-x=0.5 video-align-y=0.5 load-scripts=no";

pub fn run(mut args: Vec<String>) -> Res<i32> {
    if args.remove(0) == "colors" {
        return colors_command(args);
    }
    match args.first().map(String::as_str) {
        Some("random") => random_wallpaper(args.get(1).map_or("", String::as_str)),
        Some("restore") => restore(),
        _ => switch(args),
    }
}

fn colors_command(mut args: Vec<String>) -> Res<i32> {
    let cmd = if args.is_empty() { String::new() } else { args.remove(0) };
    match cmd.as_str() {
        "generate" => colors::generate(args),
        "scheme-for" => {
            let mut a = Args(args);
            let number = a.flag(&["--colorfulness"]);
            match a.0.first().map(|p| colors::colorfulness(Path::new(p))) {
                Some(Ok(c)) if number => println!("{c:?}"),
                Some(Ok(c)) => println!("{}", colors::scheme_type(c)),
                _ => {
                    println!("scheme-tonal-spot");
                    return Ok(1);
                }
            }
            Ok(0)
        }
        "apply" => {
            colors::apply_terminals()?;
            colors::apply_editors()?;
            Ok(0)
        }
        _ => Err("uso: liminal colors generate|scheme-for|apply".into()),
    }
}

fn is_hex(c: &str) -> bool {
    let c = c.strip_prefix('#').unwrap_or(c);
    c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_video(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["mp4", "webm", "mkv", "avi", "mov"].iter().any(|v| e == *v))
}

/// Reports what failed and goes on: a broken step must not stop the others.
fn warn(r: Res) {
    if let Err(e) = r {
        eprintln!("liminal: {e}");
    }
}

/// False if it could not be saved.
fn save_setting(key: &str, value: &str) -> bool {
    if setting(key).as_ref().and_then(Value::as_str) == Some(value) {
        return true;
    }
    let done = set_setting(key, value.into());
    let ok = done.is_ok();
    warn(done);
    ok
}

fn enabled(key: &str) -> bool {
    setting(key) != Some(Value::Bool(false))
}

const PATH: &str = "background.wallpaperPath";
const ACCENT: &str = "appearance.palette.accentColor";

struct Options {
    image: Option<PathBuf>,
    /// `dark` or `light`.
    mode: Option<String>,
    scheme: String,
    /// Accent colour that replaces the image's.
    color: Option<String>,
    /// Whether the settings now hold this image and this colour.
    saved: bool,
}

/// Turns the arguments into what has to be applied, and saves it in the shell's settings.
fn options(args: Vec<String>) -> Res<Option<Options>> {
    let mut a = Args(args);
    let mode = a.value(&["--mode"])?.filter(|m| !m.is_empty());
    if mode.as_ref().is_some_and(|m| m != "dark" && m != "light") {
        return Err("--mode debe ser dark o light".into());
    }
    let scheme = a.value(&["--type"])?.unwrap_or_default();
    let given = a.value(&["--image"])?;
    let noswitch = a.flag(&["--noswitch"]);
    let mut color = Some(setting_str(ACCENT));
    let mut saved = true;
    if let Some(i) = a.0.iter().position(|x| x == "--color") {
        a.0.remove(i);
        let new = match a.0.get(i) {
            Some(c) if is_hex(c) => a.0.remove(i),
            Some(c) if c == "clear" => {
                a.0.remove(i);
                String::new()
            }
            other => {
                // Not a colour: pick one from the screen.
                if other.is_some_and(|c| !c.starts_with("--")) {
                    a.0.remove(i);
                }
                match output("hyprpicker", &["--no-fancy"]).filter(|c| is_hex(c)) {
                    Some(c) => c,
                    None => return Ok(None),
                }
            }
        };
        saved &= save_setting(ACCENT, &new);
        color = Some(new);
    }
    if let Some(x) = a.0.iter().find(|x| x.starts_with("--")) {
        return Err(format!("opción desconocida: {x}"));
    }

    let mut image = given.or_else(|| a.0.first().cloned()).filter(|p| !p.is_empty()).map(PathBuf::from);
    let mut color = color.filter(|c| is_hex(c));
    let current = Some(PathBuf::from(setting_str(PATH))).filter(|p| noswitch && !p.as_os_str().is_empty());
    if noswitch {
        image = image.or_else(|| current.clone());
    } else {
        if image.is_none() && color.is_none() {
            image = ask();
        }
        if let Some(p) = &image {
            // Checked before touching anything, or the desktop would be left without wallpaper.
            if !p.is_file() {
                return Err(format!("no existe el archivo {}", p.display()));
            }
            color = None;
        }
    }
    let image = image.map(|p| std::path::absolute(&p).unwrap_or(p));
    let image = image.map(|p| mode.as_deref().and_then(|m| variant_for(&p, m)).unwrap_or(p));
    if color.is_none() {
        let Some(p) = &image else {
            println!("Aborted");
            return Ok(None);
        };
        if is_video(p) && !video_tools() {
            return Ok(None);
        }
        if !noswitch {
            saved &= save_setting(ACCENT, "");
        }
        // Only a real change: another process may be saving a new wallpaper right now.
        if image != current {
            saved &= save_setting(PATH, &p.to_string_lossy());
        }
    }
    Ok(Some(Options { image, mode, scheme, color, saved }))
}

impl Options {
    /// Takes what other processes have saved in the meantime.
    fn refresh(&mut self) {
        if !self.saved || !shell_config().is_file() {
            return;
        }
        self.color = Some(setting_str(ACCENT)).filter(|c| is_hex(c));
        if let Some(p) = Some(setting_str(PATH)).filter(|p| !p.is_empty()) {
            self.image = Some(p.into());
        }
    }
}

fn gnome(key: &str, value: &str) -> bool {
    quiet("gsettings", &["set", "org.gnome.desktop.interface", key, value])
}

/// `prefer-dark`, `prefer-light` or `default`.
fn gnome_scheme() -> String {
    let now = output("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"]);
    now.unwrap_or_default().trim_matches('\'').to_owned()
}

fn ask() -> Option<PathBuf> {
    let base = pictures();
    let dirs = [base.join("Wallpapers/showcase"), base.join("Wallpapers"), base];
    let dir = dirs.iter().find(|d| d.is_dir())?.to_str()?.to_owned();
    output("kdialog", &["--getopenfilename", &dir, "--title", "Choose wallpaper"]).filter(|p| !p.is_empty()).map(PathBuf::from)
}

fn pick_scheme(mut scheme: String, image: Option<&Path>) -> String {
    if scheme.is_empty() {
        scheme = setting_str("appearance.palette.type");
    }
    if TYPES.contains(&scheme.as_str()) {
        return scheme;
    }
    if !scheme.is_empty() && scheme != "auto" {
        eprintln!("liminal: tipo de esquema no válido «{scheme}», se usa auto");
    }
    image.filter(|p| !is_video(p)).map_or("scheme-tonal-spot", colors::scheme_for).to_owned()
}

/// `name-dark.jpg` or `name-light.jpg` next to the image, or `name.jpg` coming from the other one.
fn variant_for(image: &Path, mode: &str) -> Option<PathBuf> {
    let (stem, ext) = (image.file_stem()?.to_str()?, image.extension()?.to_str()?);
    let name = stem.strip_suffix("-dark").unwrap_or(stem);
    let name = name.strip_suffix("-light").unwrap_or(name);
    [format!("{name}-{mode}.{ext}"), format!("{name}.{ext}")]
        .into_iter()
        .map(|n| image.with_file_name(n))
        .find(|p| p.is_file())
}

fn switch(args: Vec<String>) -> Res<i32> {
    let Some(mut o) = options(args)? else { return Ok(0) };
    let out = generated();
    fs::create_dir_all(out.join("wallpaper")).map_err(|e| format!("{}: {e}", out.display()))?;

    if let Some(p) = o.image.clone().filter(|_| setting("background.widgets.clock.cookie.aiStyling") == Some(true.into())) {
        in_background(|| categorize(&p));
    }
    if let Some(p) = o.image.as_ref().filter(|p| o.color.is_none() && !is_video(p)) {
        in_background(|| offer_upscale(p));
    }
    let now = gnome_scheme();
    let mut dark = o.mode.as_deref().map_or(now == "prefer-dark", |m| m == "dark");
    let wanted = if dark { "prefer-dark" } else { "prefer-light" };
    let mode_saved = now == wanted || gnome("color-scheme", wanted);
    gnome("gtk-theme", if dark { "adw-gtk3-dark" } else { "adw-gtk3" });

    // Quick changes overlap. Everything above is already saved, so from here on processes take turns
    // and apply what is saved now, whoever saved it: the last change always wins.
    // Nothing below may fork without exec, or the child would keep the turn.
    let last = runtime_file("wallpaper.last");
    let me = std::process::id().to_string();
    let _ = fs::write(&last, &me);
    let _turn = lock("wallpaper");
    o.refresh();
    match gnome_scheme().as_str() {
        "prefer-dark" if mode_saved => dark = true,
        "prefer-light" if mode_saved => dark = false,
        _ => {}
    }
    let mode = if dark { "dark" } else { "light" };
    // What the colours come from: an accent, or an image (a frame if the wallpaper is a video).
    let mut frame = None;
    if o.color.is_none() {
        let image = o.image.clone().ok_or("no hay fondo de pantalla")?;
        frame = Some(if is_video(&image) {
            set_video(&image)?
        } else {
            stop_video();
            forget_video();
            image
        });
    }
    if fs::read_to_string(&last).is_ok_and(|l| l != me) {
        // A later process is waiting to apply the same.
        return Ok(0);
    }
    let scheme = pick_scheme(o.scheme, o.image.as_deref());

    const THEMING: &str = "appearance.wallpaperTheming";
    if !enabled(&format!("{THEMING}.enableAppsAndShell")) {
        println!("App and shell theming disabled, skipping matugen and color generation");
        return Ok(0);
    }

    let mut matugen = Command::new("matugen");
    matugen.args(["--source-color-index", "0"]);
    match (&o.color, &frame) {
        (Some(c), _) => matugen.args(["color", "hex", c]),
        (None, Some(f)) => matugen.arg("image").arg(f),
        (None, None) => unreachable!("sin color ni imagen"),
    };
    matugen.args(["--mode", mode, "--type", &scheme]);
    warn(match matugen.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("matugen: {s}")),
        Err(e) => Err(format!("matugen: {e}")),
    });

    let source = match (&o.color, &frame) {
        (Some(c), _) => colors::parse_hex(c)?,
        (None, Some(f)) => colors::source_color(f)?,
        (None, None) => unreachable!("sin color ni imagen"),
    };
    let props = |k: &str| setting(&format!("{THEMING}.terminalGenerationProps.{k}"));
    let number = |k: &str, default: f64| props(k).and_then(|v| v.as_f64()).unwrap_or(default);
    let term = colors::Terminal {
        base: &shell_dir().join("scripts/colors/terminal/scheme-base.json"),
        harmony: number("harmony", 0.8),
        threshold: number("harmonizeThreshold", 100.0),
        fg_boost: number("termFgBoost", 0.35),
        blend: true,
    };
    let term_dark = dark || props("forceDarkMode") == Some(true.into());
    let scss = colors::scss(source, term_dark, Variant::parse(&scheme), Some(term))?;
    write(&out.join("material_colors.scss"), colors::print_scss(&scss))?;
    write(&out.join("color.txt"), colors::hex(source))?;

    warn(colors::apply_terminals());
    warn(colors::apply_editors());
    if enabled(&format!("{THEMING}.enableQtApps")) {
        warn(kde::apply_variant(&scheme));
    }
    Ok(0)
}

/// Runs something slow, or that waits for the user, in a process that outlives us.
fn in_background(job: impl FnOnce()) {
    // SAFETY: called while this process has a single thread, so the child can run any code.
    unsafe {
        if libc::fork() != 0 {
            return;
        }
        libc::setsid();
        if let Ok(null) = fs::File::options().read(true).write(true).open("/dev/null") {
            (0..3).for_each(|fd| {
                libc::dup2(null.as_raw_fd(), fd);
            });
        }
        job();
        libc::_exit(0);
    }
}

/// Asks the AI module what the wallpaper shows; the clock widget uses the answer.
fn categorize(image: &Path) {
    let to = generated().join("wallpaper/category.txt");
    let tmp = to.with_extension("tmp");
    let Ok(f) = fs::File::create(&tmp) else { return };
    // The module prints its answer.
    // SAFETY: we are alone in the background process, whose output nobody else uses.
    unsafe { libc::dup2(f.as_raw_fd(), 1) };
    let done = ai::run(vec!["categorize-wallpaper".into(), image.to_string_lossy().into_owned()]);
    let answered = done == Ok(0) && fs::metadata(&tmp).is_ok_and(|m| m.len() > 1);
    let _ = if answered { fs::rename(&tmp, &to) } else { fs::remove_file(&tmp) };
}

fn monitors() -> Vec<Value> {
    output_json("hyprctl", &["monitors", "-j"]).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

fn offer_upscale(image: &Path) {
    let monitors = monitors();
    let max = |k: &str| monitors.iter().filter_map(|m| m[k].as_u64()).max().unwrap_or(0);
    let (sw, sh) = (max("width"), max("height"));
    // Vector images have no resolution.
    let Some((w, h)) = Some(image).filter(|p| p.extension().is_none_or(|e| e != "svg")).and_then(image_ops::size) else {
        return;
    };
    if w as u64 >= sw && h as u64 >= sh {
        return;
    }
    let text = format!("Image resolution ({w}x{h}) is lower than screen resolution ({sw}x{sh})");
    if which("upscayl").is_none() {
        notify(APP, "Low resolution wallpaper", &format!("{text}. Upscayl (upscayl.org) can enlarge it"));
        return;
    }
    // With an action, notify-send waits for an answer that may never come.
    let ask = ["300", "notify-send", "Upscale?", &text, "-A", "open_upscayl=Open Upscayl", "-a", APP];
    if output("timeout", &ask).as_deref() == Some("open_upscayl") {
        detach("upscayl", &[]);
    }
}

/// Whether video wallpapers can work. Both tools are dependencies of our package.
fn video_tools() -> bool {
    let missing: Vec<&str> = ["mpvpaper", "ffmpeg"].into_iter().filter(|t| which(t).is_none()).collect();
    if missing.is_empty() {
        return true;
    }
    let body = format!("Missing programs: {}. Reinstall hyperland-liminal to get them back", missing.join(" "));
    eprintln!("{body}");
    notify(APP, "Can't switch to video wallpaper", &body);
    false
}

/// Holds the path of the video wallpaper, for `wallpaper restore` at login.
fn video_file() -> PathBuf {
    state().join("quickshell/user/video_wallpaper.txt")
}

fn forget_video() {
    let _ = fs::remove_file(video_file());
}

fn stop_video() {
    for pid in pids_of("mpvpaper") {
        signal(pid, libc::SIGKILL);
    }
}

fn play_video(video: &str) {
    stop_video();
    for m in monitors() {
        if let Some(name) = m["name"].as_str() {
            detach("mpvpaper", &["-o", VIDEO_OPTS, name, video]);
            sleep(Duration::from_millis(100));
        }
    }
}

/// Plays a video as wallpaper and returns a still of it.
fn set_video(video: &Path) -> Res<PathBuf> {
    let path = video.to_string_lossy();
    play_video(&path);
    let dir = state().join("quickshell/user/video_thumbnails");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut name = video.file_name().unwrap_or_default().to_owned();
    name.push(".jpg");
    let still = dir.join(name);
    let _ = fs::remove_file(&still);
    // -update: the name is a name, even with % in it.
    quiet("ffmpeg", &["-y", "-i", &path, "-vframes", "1", "-update", "1", &still.to_string_lossy()]);
    save_setting("background.thumbnailPath", &still.to_string_lossy());
    if !still.is_file() {
        forget_video();
        return Err(format!("no se pudo sacar una imagen de {path}"));
    }
    write(&video_file(), path.as_bytes())?;
    Ok(still)
}

fn restore() -> Res<i32> {
    // Without the file, the video may have been set by the old scripts, which had their own way to restore it.
    let current = || Some(setting_str(PATH)).filter(|p| is_video(Path::new(p)));
    if let Some(video) = fs::read_to_string(video_file()).ok().or_else(current) {
        if !Path::new(&video).is_file() {
            return Err(format!("no existe el vídeo {video}"));
        }
        play_video(&video);
    }
    Ok(0)
}

fn random_wallpaper(site: &str) -> Res<i32> {
    let agent = setting_str("networking.userAgent");
    let (link, agent) = match site {
        "konachan" => {
            let page = 1 + random(1000);
            let url = format!("https://konachan.net/post.json?tags=rating%3Asafe&limit=1&page={page}");
            (get_json(&url, &agent)?[0]["file_url"].clone(), agent.as_str())
        }
        "osu" => {
            let v = get_json("https://osu.ppy.sh/api/v2/seasonal-backgrounds", "")?;
            let n = v["backgrounds"].as_array().map_or(0, Vec::len);
            (v["backgrounds"][random(n)]["url"].clone(), "")
        }
        _ => return Err("uso: liminal wallpaper random konachan|osu".into()),
    };
    let link = link.as_str().ok_or_else(|| format!("{site} no devolvió ninguna imagen"))?;
    let ext = extension(link).ok_or_else(|| format!("enlace inesperado: {link}"))?;
    let dir = pictures().join("Wallpapers");
    let mut to = dir.join(format!("random_wallpaper.{ext}"));
    // Another name than the current one, so the shell sees a change.
    if setting_str(PATH) == to.to_string_lossy() {
        to = dir.join(format!("random_wallpaper-1.{ext}"));
    }
    download(link, &to, agent)?;
    switch(vec!["--image".into(), to.to_string_lossy().into_owned()])
}

fn extension(url: &str) -> Option<&str> {
    let ext = url.split(['?', '#']).next()?.rsplit('/').next()?.rsplit_once('.')?.1;
    (ext.len() <= 4 && !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_checks() {
        assert!(is_hex("#A1b2C3") && is_hex("a1b2c3") && !is_hex("#abc") && !is_hex("clear") && !is_hex("ñbcde"));
        assert!(is_video(Path::new("/a b/c.x.mp4")) && !is_video(Path::new("/mp4")) && !is_video(Path::new("a.jpg")));
        assert_eq!(extension("https://a.b/c/d%20e.jpg?x=1.2"), Some("jpg"));
        assert_eq!(extension("https://a.b/c"), None);
    }
}
