//! `wallpaper` changes the background and recolours everything from it; `colors` exposes the parts.
use super::{ai, colors, kde};
use crate::{
    cli::{self, Args, Command, flag, opt},
    graphics::{
        image_ops::{self, Kind},
        m3::Variant,
    },
    util::*,
};
use serde_json::Value;
use std::{
    fs,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

const APP: &str = "Umbra";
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

pub const COMMANDS: &[Command] = &[
    Command {
        name: "wallpaper",
        args: "[imagen]",
        about: "Cambia el fondo (imagen o vídeo) y saca de él todos los colores; sin imagen, la pide",
        options: &[
            opt(&["--image"], "<archivo>", "igual que ponerla sin nombre"),
            opt(&["--mode"], "<dark|light>", "pasa a modo oscuro o claro"),
            opt(&["--type"], "<esquema>", "esquema de color (scheme-tonal-spot, auto…), en lugar del de los ajustes"),
            opt(
                &["--color"],
                "[#rrggbb|clear]",
                "usa este color en vez del fondo; clear lo quita y sin valor se elige en la pantalla",
            ),
            flag(&["--noswitch"], "conserva el fondo y vuelve a calcular los colores"),
        ],
        needs: &["matugen", "gsettings", "kdialog", "hyprpicker", "mpvpaper", "ffmpeg", "ffprobe", "magick"],
        notify: true,
        run: wallpaper,
    },
    Command {
        name: "wallpaper random",
        args: "<konachan|osu>",
        about: "Descarga un fondo al azar y lo pone",
        notify: true,
        run: random_wallpaper,
        ..Command::BASE
    },
    Command {
        name: "wallpaper restore",
        about: "Vuelve a reproducir el fondo de vídeo al iniciar la sesión",
        run: |_| restore(),
        ..Command::BASE
    },
];

fn is_hex(c: &str) -> bool {
    let c = c.strip_prefix('#').unwrap_or(c);
    c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_video(p: &Path) -> bool {
    image_ops::kind(p) == Some(Kind::Video)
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

pub fn enabled(key: &str) -> bool {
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

/// The colour given with `--color`: empty to go back to the wallpaper's, None if the user cancels.
fn chosen_color(value: Option<&str>) -> Option<String> {
    match value {
        Some("clear") => Some(String::new()),
        Some(c) if is_hex(c) => Some(c.to_owned()),
        // Not a colour: pick one from the screen.
        _ => chosen("hyprpicker", &["--no-fancy"]).filter(|c| is_hex(c)),
    }
}

/// Checked before touching anything, or the desktop would be left without wallpaper.
fn check(p: &Path) -> Res {
    if !p.is_file() {
        return Err(format!("no existe el archivo {}", p.display()));
    }
    if !is_video(p) {
        return image_ops::size(p).map(|_| ());
    }
    let probe = ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width", "-of", "csv=p=0"];
    let width = output("ffprobe", &[&probe, &[&*p.to_string_lossy()][..]].concat());
    width.filter(|w| !w.is_empty()).map(|_| ()).ok_or_else(|| format!("no se pudo leer el vídeo {}", p.display()))
}

/// Turns the arguments into what has to be applied, and saves it in the shell's settings.
/// None if the user cancels.
fn options(a: &Args) -> Res<Option<Options>> {
    let mode = a.value("--mode").filter(|m| !m.is_empty());
    if mode.is_some_and(|m| m != "dark" && m != "light") {
        return Err("--mode debe ser dark o light".into());
    }
    let noswitch = a.flag("--noswitch");
    let mut color = Some(setting_str(ACCENT));
    let mut saved = true;
    if a.flag("--color") {
        let Some(new) = chosen_color(a.value("--color")) else { return Ok(None) };
        saved &= save_setting(ACCENT, &new);
        color = Some(new);
    }

    let mut image = a.value("--image").or(a.arg(0)).filter(|p| !p.is_empty()).map(PathBuf::from);
    let mut color = color.filter(|c| is_hex(c));
    let current = Some(PathBuf::from(setting_str(PATH))).filter(|p| noswitch && !p.as_os_str().is_empty());
    if noswitch {
        image = image.or_else(|| current.clone());
    } else {
        if image.is_none() && color.is_none() {
            image = ask();
        }
        if let Some(p) = &image {
            if is_video(p) && !video_tools() {
                return Ok(None);
            }
            check(p)?;
            color = None;
        }
    }
    let image = image.map(|p| std::path::absolute(&p).unwrap_or(p));
    let image = image.map(|p| mode.and_then(|m| variant_for(&p, m)).unwrap_or(p));
    if color.is_none() {
        let Some(p) = &image else {
            println!("Aborted");
            return Ok(None);
        };
        if noswitch && is_video(p) && !video_tools() {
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
    let (mode, scheme) = (mode.map(str::to_owned), a.value("--type").unwrap_or_default().to_owned());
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
    chosen("kdialog", &["--getopenfilename", &dir, "--title", "Elegir fondo de pantalla"]).map(PathBuf::from)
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
    [format!("{name}-{mode}.{ext}"), format!("{name}.{ext}")].into_iter().map(|n| image.with_file_name(n)).find(|p| p.is_file())
}

fn wallpaper(a: Args) -> Res<i32> {
    let Some(mut o) = options(&a)? else { return Ok(0) };
    let out = generated();
    fs::create_dir_all(out.join("wallpaper")).map_err(|e| fail(&out, e))?;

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
    let source = match (o.color, frame) {
        (Some(c), _) => Source::Color(c),
        (None, Some(f)) => Source::Image(f),
        (None, None) => return Err("no hay color ni fondo de pantalla".into()),
    };
    recolor(&source, dark, &pick_scheme(o.scheme, o.image.as_deref()))
}

/// What the palette comes from.
enum Source {
    Color(String),
    Image(PathBuf),
}

/// Colours the shell, the applications and the terminals.
fn recolor(from: &Source, dark: bool, scheme: &str) -> Res<i32> {
    const THEMING: &str = "appearance.wallpaperTheming";
    if !enabled(&format!("{THEMING}.enableAppsAndShell")) {
        println!("App and shell theming disabled, skipping matugen and color generation");
        return Ok(0);
    }
    // Both read the whole image, so they do it at the same time. What follows writes some of the
    // same files as matugen and has to wait for it.
    let source = std::thread::scope(|s| {
        let source = s.spawn(|| match from {
            Source::Color(c) => colors::parse_hex(c),
            Source::Image(f) => colors::source_color(f),
        });
        warn(matugen(from, dark, scheme));
        source.join().expect("panic aborts")
    })?;
    let props = |k: &str| setting(&format!("{THEMING}.terminalGenerationProps.{k}"));
    let number = |k: &str, default: f64| props(k).and_then(|v| v.as_f64()).unwrap_or(default);
    let term = colors::Terminal {
        base: &shell_dir().join("scripts/colors/terminal/scheme-base.json"),
        harmony: number("harmony", 0.6),
        threshold: number("harmonizeThreshold", 100.0),
        fg_boost: number("termFgBoost", 0.35),
        blend: true,
    };
    let term_dark = dark || props("forceDarkMode") == Some(true.into());
    let scss = colors::scss(source, term_dark, Variant::parse(scheme), Some(term))?;
    write(&generated().join("material_colors.scss"), colors::print_scss(&scss))?;
    write(&generated().join("color.txt"), colors::hex(source))?;

    warn(colors::apply_terminals());
    warn(colors::apply_editors());
    if enabled(&format!("{THEMING}.enableQtApps")) {
        warn(kde::apply_variant(scheme));
    }
    warn(login_screen(from));
    Ok(0)
}

/// Leaves the wallpaper, small and blurred, and the colours where the login screen of Liminal OS reads them.
/// Only there does the folder exist: the system creates one for each user, with these two files, because their home is private.
fn login_screen(from: &Source) -> Res {
    // SAFETY: getuid(2) cannot fail.
    let dir = Path::new("/var/lib/liminal-os/login").join(unsafe { libc::getuid() }.to_string());
    if !dir.is_dir() {
        return Ok(());
    }
    let image = match from {
        Source::Image(f) => f.clone(),
        Source::Color(_) => {
            let current = PathBuf::from(setting_str(PATH));
            if is_video(&current) { setting_str("background.thumbnailPath").into() } else { current }
        }
    };
    if image.is_file() {
        let small = image_ops::open(&image)?.thumbnail(2048, 288).to_rgb8();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92)
            .encode_image(&image::imageops::blur(&small, 7.0))
            .map_err(|e| fail(&image, e))?;
        public(&dir.join("background.jpg"), &jpeg)?;
    }
    let colors = generated().join("colors.json");
    public(&dir.join("colors.json"), &fs::read(&colors).map_err(|e| fail(&colors, e))?)
}

/// Writes a file that everybody can read. In place: the folder belongs to root, who has already created it.
fn public(path: &Path, data: &[u8]) -> Res {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, data).map_err(|e| fail(path, e))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).map_err(|e| fail(path, e))
}

/// Fills the templates of the shell and the applications.
fn matugen(from: &Source, dark: bool, scheme: &str) -> Res {
    let mut cmd = std::process::Command::new("matugen");
    cmd.args(["--source-color-index", "0"]);
    match from {
        Source::Color(c) => cmd.args(["color", "hex", c]),
        Source::Image(f) => cmd.arg("image").arg(f),
    };
    cmd.args(["--mode", if dark { "dark" } else { "light" }, "--type", scheme]).stdin(std::process::Stdio::null());
    let done = run_for(image_ops::LIMIT, &mut cmd)?;
    if done.status.success() { Ok(()) } else { Err(format!("matugen: {}", done.status)) }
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
    if let Ok(answer) = ai::categorize(image, None, None) {
        let _ = write(&generated().join("wallpaper/category.txt"), answer + "\n");
    }
}

fn offer_upscale(image: &Path) {
    let monitors = monitors();
    let max = |k: &str| monitors.iter().filter_map(|m| m[k].as_u64()).max().unwrap_or(0);
    let (sw, sh) = (max("width"), max("height"));
    // Vector images have no resolution.
    let Some((w, h)) = Some(image)
        .filter(|p| p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("svg")))
        .and_then(|p| image_ops::size(p).ok())
    else {
        return;
    };
    if w as u64 >= sw && h as u64 >= sh {
        return;
    }
    let text = tr("The picture (%1) is smaller than the screen (%2)")
        .replace("%1", &format!("{w} × {h}"))
        .replace("%2", &format!("{sw} × {sh}"));
    if which("upscayl").is_none() {
        notify(APP, &tr("The wallpaper may look blurry"), &text);
        return;
    }
    // With an action, notify-send waits for an answer that may never come.
    let ask = ["300", "notify-send", &tr("The wallpaper may look blurry"), &text, "-A", "open_upscayl=Upscayl", "-a", APP];
    if chosen("timeout", &ask).as_deref() == Some("open_upscayl") {
        detach("upscayl", &[]);
    }
}

/// Whether video wallpapers can work. Both tools are dependencies of our package.
fn video_tools() -> bool {
    let missing: Vec<&str> = ["mpvpaper", "ffmpeg"].into_iter().filter(|t| which(t).is_none()).collect();
    if missing.is_empty() {
        return true;
    }
    let body = tr("Missing programs: %1. Reinstall Umbra to get them back").replace("%1", &missing.join(" "));
    eprintln!("{body}");
    notify(APP, &tr("The video cannot be used as a wallpaper"), &body);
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
    fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;
    let mut name = video.file_name().unwrap_or_default().to_owned();
    name.push(".jpg");
    let still = dir.join(name);
    let _ = fs::remove_file(&still);
    // -update: the name is a name, even with % in it.
    quiet_for(
        image_ops::LIMIT,
        "ffmpeg",
        &["-nostdin", "-y", "-i", &path, "-vframes", "1", "-update", "1", &still.to_string_lossy()],
    );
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

fn random_wallpaper(a: Args) -> Res<i32> {
    let site = a.rest[0].as_str();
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
        _ => return Err(format!("sitio desconocido: {site} (konachan u osu)")),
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
    wallpaper(cli::parse(&COMMANDS[0], vec!["--image".into(), to.to_string_lossy().into_owned()])?)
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
        assert_eq!(extension("https://a.b/c/d%20e.jpg?x=1.2"), Some("jpg"));
        assert_eq!(extension("https://a.b/c"), None);
    }
}
