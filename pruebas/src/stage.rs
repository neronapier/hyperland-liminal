//! A desktop with no screen for one combination of colours and language: its own home, session bus and compositor.
use crate::*;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs::File,
    os::unix::{
        fs::{DirBuilderExt, symlink},
        process::CommandExt,
    },
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub struct Look {
    pub colors: &'static str,
    pub language: &'static str,
    /// `ii` or `waffle`: the two families of panels.
    pub family: &'static str,
    pub size: [u32; 2],
}
/// A desktop monitor, and the screen of most small laptops.
pub const WIDE: [u32; 2] = [1600, 900];
pub const SMALL: [u32; 2] = [1366, 768];
impl Look {
    pub fn name(&self) -> String {
        let size = if self.size == WIDE { String::new() } else { format!("-{}", self.size[0]) };
        format!("{}-{}-{}{size}", self.family, self.colors, &self.language[..2])
    }
}

pub struct Stage {
    pub dir: PathBuf,
    pub look: Look,
    pub env: Vec<(&'static str, String)>,
    children: Vec<Child>,
    /// Controls that a screen reader could not name, with the page where they are.
    pub mute: RefCell<BTreeSet<String>>,
    /// Texts that fall on top of each other, if this is one of the languages where that is looked for.
    pub piled: Option<RefCell<BTreeSet<String>>>,
}

pub fn wait(ms: u64) {
    // A busy machine needs longer for the same: UMBRA_ESPERA=2 doubles every wait.
    let times = env::var("UMBRA_ESPERA").ok().and_then(|t| t.parse().ok()).unwrap_or(1.0_f64);
    sleep(Duration::from_millis((ms as f64 * times) as u64));
}
pub fn until(seconds: u64, mut what: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        if what() {
            return true;
        }
        sleep(Duration::from_millis(100));
    }
    false
}

/// The interface changes settings and starts programs: never in the session of whoever runs the tests.
fn apart() -> Res {
    let container = ["/run/.containerenv", "/.dockerenv"].iter().any(|p| Path::new(p).exists());
    let machine = || Command::new("systemd-detect-virt").arg("-q").status().is_ok_and(|s| s.success());
    if container || machine() { Ok(()) } else { Err("esto solo se ejecuta en un contenedor o en una máquina virtual".into()) }
}

impl Stage {
    /// `reader`: as if a screen reader were on, which also takes memory.
    pub fn new(look: Look, reader: bool) -> Res<Stage> {
        apart()?;
        for tool in ["qs", "sway", "swaymsg", "grim", "dbus-daemon", "hyprctl", "liminal"] {
            let found = env::var_os("PATH").is_some_and(|p| env::split_paths(&p).any(|d| d.join(tool).exists()));
            if !found {
                return Err(format!("falta el programa «{tool}»"));
            }
        }
        let dir = env::temp_dir().join(format!("umbra-{}-{}", std::process::id(), look.name()));
        let _ = fs::remove_dir_all(&dir);
        let (home, run, bin) = (dir.join("casa"), dir.join("run"), dir.join("bin"));
        let place = dir.display().to_string();
        let fail = |e: std::io::Error| format!("{place}: {e}");
        fs::create_dir_all(&home).map_err(fail)?;
        fs::create_dir_all(&bin).map_err(fail)?;
        fs::DirBuilder::new().mode(0o700).create(&run).map_err(fail)?;
        // Here, `sudo` is only what the installer asks for.
        symlink(env::current_exe().map_err(fail)?, bin.join("sudo")).map_err(fail)?;
        fs::create_dir_all(home.join(".config/quickshell")).map_err(fail)?;
        symlink(shell(), home.join(".config/quickshell/ii")).map_err(fail)?;

        let wallpaper = shell().join("assets/images/liminal_wallpaper.jpg");
        let settings = json!({
            "language": { "ui": look.language }, "panelFamily": look.family, "sidebar": { "translator": { "enable": true } },
            "background": { "wallpaperPath": wallpaper }, "lock": { "security": { "unlockKeyring": false } },
        });
        let state = home.join(".local/state/quickshell");
        write(&home.join(".config/illogical-impulse/config.json"), settings.to_string())?;
        write(&state.join("user/generated/colors.json"), read(&own(&format!("datos/{}.json", look.colors)))?)?;
        write(&state.join("user/first_run.txt"), "-")?;
        write(&state.join("states.json"), "{}")?;
        write(&state.join("user/todo.json"), "[]")?;
        write(&home.join(".cache/quickshell/notifications/notifications.json"), "[]")?;
        write(&home.join("Documentos/Informe de Gonzales Alberto.txt"), "Texto de prueba.\n")?;
        write(&home.join("Imágenes/leer.txt"), "")?;
        fs::copy(&wallpaper, home.join("Imágenes/Fondo d'été $1.jpg")).map_err(fail)?;

        hyprland::serve(&run, look.size).map_err(fail)?;
        let path = format!("{}:{}", bin.display(), env::var("PATH").unwrap_or_default());
        let mut env = vec![
            ("HOME", home.display().to_string()),
            ("XDG_RUNTIME_DIR", run.display().to_string()),
            ("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}/bus", run.display())),
            ("HYPRLAND_INSTANCE_SIGNATURE", hyprland::SIGNATURE.into()),
            ("PATH", path),
            ("SWAYSOCK", run.join("sway.sock").display().to_string()),
            ("WLR_BACKENDS", "headless".into()),
            ("WLR_RENDERER", "pixman".into()),
            ("WLR_LIBINPUT_NO_DEVICES", "1".into()),
            ("LIBGL_ALWAYS_SOFTWARE", "1".into()),
            ("LP_NUM_THREADS", "2".into()),
            ("WAYLAND_DISPLAY", "wayland-1".into()),
            ("XDG_CURRENT_DESKTOP", "Hyprland".into()),
            ("XDG_SESSION_TYPE", "wayland".into()),
            ("LANG", format!("{}.UTF-8", look.language)),
            ("TZ", "UTC".into()),
            ("QS_DISABLE_CRASH_HANDLER", "1".into()),
            ("QT_IMAGEIO_MAXALLOC", "1536".into()),
        ];
        if reader {
            env.push(("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1".into()));
        }
        let mut stage = Stage { dir, look, env, children: vec![], mute: RefCell::default(), piled: None };
        let bus = format!("--address=unix:path={}/bus", run.display());
        let child =
            stage.command("dbus-daemon").args(["--session", "--nofork", "--nopidfile", &bus]).stderr(Stdio::null()).spawn();
        stage.children.push(child.map_err(fail)?);
        // The bus of the screen readers starts with the first question, and the programs look for it when they open.
        if !until(10, || access::Reader::new(&stage).is_ok()) {
            return Err("no arranca el bus de accesibilidad (falta at-spi2-core)".into());
        }
        let config = stage.dir.join("sway");
        write(
            &config,
            format!(
                "xwayland disable\noutput * mode {}x{} bg #202020 solid_color\ndefault_floating_border none\ndefault_border none\nfor_window [app_id=\".*\"] floating enable\nfocus_follows_mouse no\nseat * hide_cursor 0\n",
                look.size[0], look.size[1]
            ),
        )?;
        let log = File::create(stage.dir.join("sway.log")).map_err(fail)?;
        let copy = log.try_clone().map_err(fail)?;
        let child = stage.command("sway").arg("-c").arg(&config).env_remove("WAYLAND_DISPLAY").stdout(log).stderr(copy).spawn();
        stage.children.push(child.map_err(fail)?);
        if !until(20, || run.join("wayland-1").exists() && stage.sway(&["-t", "get_outputs"]).is_some()) {
            return Err(format!("sway no arranca:\n{}", read(&stage.dir.join("sway.log")).unwrap_or_default()));
        }
        Ok(stage)
    }

    pub fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.envs(self.env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).current_dir(&self.dir);
        c
    }
    pub fn bus(&self) -> String {
        format!("unix:path={}/run/bus", self.dir.display())
    }
    /// Whether this is one of the combinations where the names are checked: they do not depend on the colours.
    pub fn heard(&self) -> bool {
        self.look.name() == "ii-oscuro-es" || self.look.family == "waffle" || self.piled.is_some()
    }
    /// Writes down what a screen reader would not know how to say of what is on the screen.
    pub fn listen(&self, page: &str) -> Res {
        // Asking for all of them takes its time.
        if !self.heard() {
            return Ok(());
        }
        let reader = access::Reader::new(self)?;
        let mut items = vec![];
        until(8, || {
            items = reader.items();
            !items.is_empty()
        });
        if items.is_empty() {
            return Err(format!("«{page}» no enseña nada a los lectores de pantalla"));
        }
        let line = |i: &access::Item| {
            let mark = if i.focusable { "*" } else { "" };
            format!("{}{mark}{} «{}» {}", "  ".repeat(i.depth), i.role, i.name, i.description)
        };
        let list: Vec<_> = items.iter().map(line).collect();
        write(&left(&format!("{}-{}-lector.txt", self.look.name(), page.replace('/', "-"))), list.join("\n"))?;
        if let Some(piled) = &self.piled {
            let _ = self.picture(&left(&format!("{}-{}.png", self.look.name(), page.replace('/', "-"))));
            piled.borrow_mut().extend(access::piled(&items).into_iter().map(|m| format!("{page}\tuno encima de otro\t{m}")));
        }
        self.mute.borrow_mut().extend(access::mute(&items).into_iter().map(|m| format!("{page}: {m}")));
        Ok(())
    }
    /// A text of the interface in the language of this one.
    pub fn tr(&self, text: &str) -> String {
        let file = shell().join(format!("translations/{}.json", self.look.language));
        let all: Value = read(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        all[text].as_str().filter(|t| !t.is_empty()).unwrap_or(text).to_owned()
    }
    pub fn home(&self) -> PathBuf {
        self.dir.join("casa")
    }
    pub fn output(&self, program: &str, args: &[&str]) -> Option<String> {
        let out = self.command(program).args(args).stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }
    pub fn sway(&self, args: &[&str]) -> Option<String> {
        self.output("swaymsg", args)
    }
    /// The windows that are on the screen: name of the program and where they are.
    pub fn windows(&self) -> Vec<(String, [i64; 4])> {
        fn look(node: &Value, all: &mut Vec<(String, [i64; 4])>) {
            if let Some(id) = node["app_id"].as_str() {
                all.push((id.into(), ["x", "y", "width", "height"].map(|k| node["rect"][k].as_i64().unwrap_or(0))));
            }
            for kind in ["nodes", "floating_nodes"] {
                node[kind].as_array().into_iter().flatten().for_each(|n| look(n, all));
            }
        }
        let mut all = vec![];
        if let Some(tree) = self.sway(&["-t", "get_tree"]).and_then(|t| serde_json::from_str(&t).ok()) {
            look(&tree, &mut all);
        }
        all
    }
    /// Presses the button with one of those names and waits for the page to change. Without a graphics card there is no mouse
    /// either, so it goes the way of the screen readers.
    pub fn press(&self, names: &[&str]) -> Res {
        let reader = access::Reader::new(self)?;
        let texts = |all: &[access::Item]| all.iter().map(|i| (i.name.clone(), i.description.clone())).collect::<Vec<_>>();
        let before = reader.items();
        let button = before.iter().find(|i| i.focusable && names.contains(&i.name.as_str()));
        let button = button.ok_or_else(|| format!("no está el botón {names:?}"))?;
        reader.press(button).ok_or_else(|| format!("«{}» no se puede pulsar", button.name))?;
        if until(6, || texts(&reader.items()) != texts(&before)) {
            Ok(())
        } else {
            Err(format!("«{}» no hace nada", button.name))
        }
    }
    pub fn picture(&self, to: &Path) -> Res {
        self.output("grim", &[&to.to_string_lossy()]).map(|_| ()).ok_or_else(|| "grim no ha podido hacer la captura".into())
    }
    /// Opens a file of the interface, or another one with its whole path; its messages go to `<name>.log`.
    pub fn open(&self, name: &str, qml: &str, extra: &[(&str, String)]) -> Res<Program> {
        let log = self.dir.join(format!("{name}.log"));
        let file = File::create(&log).map_err(|e| e.to_string())?;
        let copy = file.try_clone().map_err(|e| e.to_string())?;
        let path = self.home().join(".config/quickshell/ii").join(qml);
        let mut c = self.command("qs");
        c.arg("--no-color").arg("-p").arg(&path).envs(extra.iter().map(|(k, v)| (k, v))).process_group(0);
        let child = c.stdout(file).stderr(copy).spawn().map_err(|e| format!("qs: {e}"))?;
        Ok(Program { child, log, path: path.display().to_string() })
    }
    /// Calls a function of a window that is open.
    pub fn call(&self, p: &Program, args: &[&str]) -> Option<String> {
        self.output("qs", &[&["-p", &p.path, "ipc", "call"], args].concat())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        for c in self.children.iter_mut().rev() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if env::var_os("UMBRA_CONSERVA").is_none() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

pub struct Program {
    child: Child,
    pub log: PathBuf,
    path: String,
}
impl Program {
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    /// With everything it has started.
    pub fn close(&mut self) {
        // SAFETY: the group is the one of this child, which nobody has waited for yet.
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGTERM) };
        if !until(5, || !self.alive()) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
impl Drop for Program {
    fn drop(&mut self) {
        self.close();
    }
}
