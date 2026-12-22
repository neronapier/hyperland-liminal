//! `install`, `update`, `uninstall` and `doctor`: puts the files of the package in the user's
//! folders and undoes it. Paths are handled relative to the `dots` layout (`.config/foot/foot.ini`),
//! which is also the layout of the backups.
//!
//! State, in ~/.local/state/hyperland-liminal:
//! - `installed`: `<sha256>  <path>` of every file as we left it. A file with another hash is the user's.
//! - `options`: the --skip-* options of the last installation, so that `update` respects them.
//! - `undo`: system changes made, as `key<TAB>command<TAB>arguments…`.
//! - `backups/<date>`: files replaced after the first installation (those go to ~/ii-original-dots-backup).
use crate::util::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{ErrorKind, IsTerminal, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

const HELP: &str = "\
liminal install [opciones]     copia la configuración y prepara el sistema (repetible)
liminal update [--dry-run] [--follow-links]
                               aplica la versión nueva del paquete sin tocar lo que hayas modificado
liminal uninstall [-f] [--restore] [--dry-run] [--follow-links]
                               quita solo los archivos instalados que no hayas modificado
liminal doctor                 diagnóstico, sin datos privados

  -f, --force             no pregunta nada
  -F, --firstrun          actúa como en la primera instalación
      --dry-run           muestra lo que haría, sin cambiar nada
      --follow-links      escribe también a través de enlaces que salen de tu carpeta personal
      --skip-backup       no guarda copia de lo que sustituye
      --skip-allfiles     no copia archivos
      --skip-allsetups    no toca grupos, servicios ni ajustes
      --skip-quickshell   --skip-hyprland   --skip-hyprland-entry
      --skip-fish         --skip-fontconfig --skip-miscconf
      --core              equivale a --skip-fish --skip-fontconfig --skip-miscconf
      --fontset <nombre>  usa otro conjunto de fuentes (ar)
      --restore           al desinstalar, recupera sin preguntar la copia de seguridad original
";

const TMP: &str = ".liminal-tmp";
const FISH_CONFD: &str = ".config/fish/conf.d";
const LOCK_COLORS: &str = ".config/hypr/hyprlock/colors.conf";
/// Rewritten by the shell itself (colours and the options chosen in its settings): the ones in use stay.
const GENERATED: [&str; 4] = [
    LOCK_COLORS,
    ".config/hypr/hyprland/colors.lua",
    ".config/hypr/hyprland/shellOverrides/main.lua",
    ".config/fuzzel/fuzzel_theme.ini",
];

pub fn run(mut args: Vec<String>) -> Res<i32> {
    let cmd = args.remove(0);
    let mut a = Args(args);
    if a.flag(&["-h", "--help"]) {
        print!("{HELP}");
        return Ok(0);
    }
    // SAFETY: geteuid(2) cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return Err("no lo ejecutes como root ni con sudo".into());
    }
    let dry = a.flag(&["--dry-run"]);
    let force = a.flag(&["-f", "--force"]);
    let follow = a.flag(&["--follow-links"]);
    let mut t = Tree::load(dry, force)?;
    t.follow = follow;
    match cmd.as_str() {
        "install" => {
            t.first |= a.flag(&["-F", "--firstrun"]);
            t.backup = !a.flag(&["--skip-backup"]);
            let files = !a.flag(&["--skip-allfiles"]);
            let setups = !a.flag(&["--skip-allsetups"]);
            let skip = Skip::parse(&mut a)?;
            no_more(&a)?;
            let _lock = t.lock()?;
            install(t, &skip, files, setups)
        }
        "update" => {
            no_more(&a)?;
            let _lock = t.lock()?;
            update(t)
        }
        "uninstall" => {
            let restore = a.flag(&["--restore"]);
            no_more(&a)?;
            let _lock = t.lock()?;
            uninstall(t, restore)
        }
        _ => {
            no_more(&a)?;
            doctor(&t)
        }
    }
}

fn no_more(a: &Args) -> Res {
    if a.0.is_empty() { Ok(()) } else { Err(format!("opción desconocida: {}\n\n{HELP}", a.0.join(" "))) }
}

// ---------------------------------------------------------------- what goes where

#[derive(Default)]
struct Skip {
    quickshell: bool,
    hyprland: bool,
    entry: bool,
    fish: bool,
    fontconfig: bool,
    misc: bool,
    fontset: Option<String>,
}

impl Skip {
    fn parse(a: &mut Args) -> Res<Self> {
        let core = a.flag(&["--core"]);
        Ok(Skip {
            quickshell: a.flag(&["--skip-quickshell"]),
            hyprland: a.flag(&["--skip-hyprland"]),
            entry: a.flag(&["--skip-hyprland-entry"]),
            fish: a.flag(&["--skip-fish"]) | core,
            fontconfig: a.flag(&["--skip-fontconfig"]) | core,
            misc: a.flag(&["--skip-miscconf"]) | core,
            fontset: a.value(&["--fontset"])?,
        })
    }

    fn to_text(&self) -> String {
        let mut o: Vec<&str> = [
            (self.quickshell, "--skip-quickshell"),
            (self.hyprland, "--skip-hyprland"),
            (self.entry, "--skip-hyprland-entry"),
            (self.fish, "--skip-fish"),
            (self.fontconfig, "--skip-fontconfig"),
            (self.misc, "--skip-miscconf"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        if let Some(f) = &self.fontset {
            o.extend(["--fontset", f]);
        }
        o.iter().map(|l| format!("{l}\n")).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// The folder ends up exactly like ours.
    Sync,
    /// Overwrites, without deleting anything else.
    Over,
    /// The first time the user's file becomes `.old`; later it stays and ours is saved as `.new`.
    Own,
    /// Only copied when it does not exist.
    Custom,
}

struct Rule {
    src: PathBuf,
    rel: PathBuf,
    mode: Mode,
    skip: bool,
}

fn share() -> PathBuf {
    std::env::var_os("LIMINAL_SHARE").filter(|v| !v.is_empty()).map_or("/usr/share/hyperland-liminal".into(), PathBuf::from)
}

fn children(dir: &Path) -> Res<Vec<String>> {
    let mut v = vec![];
    for e in fs::read_dir(dir).map_err(|e| fail(dir, e))? {
        let name = e.map_err(|e| fail(dir, e))?.file_name();
        v.push(name.into_string().map_err(|n| format!("nombre no válido: {n:?}"))?);
    }
    v.sort();
    Ok(v)
}

fn rules(share: &Path, skip: &Skip) -> Res<Vec<Rule>> {
    let dots = share.join("dots");
    if !dots.join(".config").is_dir() {
        return Err(format!("no se encuentran los archivos del paquete en {}", dots.display()));
    }
    let mut v = vec![];
    let mut add = |rel: String, mode, skip| {
        let src = dots.join(&rel);
        if src.exists() {
            v.push(Rule { src, rel: rel.into(), mode, skip });
        }
    };
    for n in children(&dots.join(".config"))? {
        let rel = format!(".config/{n}");
        match n.as_str() {
            "quickshell" => add(rel, Mode::Sync, skip.quickshell),
            "fish" => add(rel, Mode::Sync, skip.fish),
            "fontconfig" => add(rel, Mode::Sync, skip.fontconfig),
            "hypr" => {
                for n in children(&dots.join(".config/hypr"))? {
                    let mode = match n.as_str() {
                        "hyprland" => Mode::Sync,
                        "custom" => Mode::Custom,
                        "hyprlock.conf" | "hypridle.conf" => Mode::Own,
                        _ => Mode::Over,
                    };
                    let entry = n == "hyprland.lua" && skip.entry;
                    add(format!("{rel}/{n}"), mode, skip.hyprland || entry);
                }
            }
            _ => {
                let mode = if dots.join(&rel).is_dir() { Mode::Sync } else { Mode::Over };
                add(rel, mode, skip.misc);
            }
        }
    }
    add(".local/share/konsole".into(), Mode::Over, skip.misc);
    add(".local/share/icons".into(), Mode::Over, false);
    if let Some(set) = &skip.fontset {
        let dir = share.join("dots-extra/fontsets");
        if !children(&dir)?.contains(set) {
            return Err(format!("no existe el conjunto de fuentes «{set}»; hay: {}", children(&dir)?.join(", ")));
        }
        for r in v.iter_mut().filter(|r| r.rel == Path::new(".config/fontconfig")) {
            r.src = dir.join(set);
        }
    }
    Ok(v)
}

/// (source, relative destination) of every file of a rule.
fn files(src: &Path, rel: &Path) -> Res<Vec<(PathBuf, PathBuf)>> {
    if !src.is_dir() {
        return Ok(vec![(src.into(), rel.into())]);
    }
    let mut v = vec![];
    for n in children(src)? {
        v.extend(files(&src.join(&n), &rel.join(&n))?);
    }
    Ok(v)
}

fn dest(rel: &Path) -> PathBuf {
    match (rel.strip_prefix(".config"), rel.strip_prefix(".local/share")) {
        (Ok(r), _) => config().join(r),
        (_, Ok(r)) => data().join(r),
        _ => home().join(rel),
    }
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}

fn fail(p: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", p.display())
}

// ---------------------------------------------------------------- files

#[derive(PartialEq, Debug)]
enum Now {
    Missing,
    Dir,
    File(String),
    /// Hash of what it leads to, if it is a file.
    Link(Option<String>),
    /// Sockets, pipes…
    Other,
}

fn hash(p: &Path) -> Res<String> {
    let data = fs::read(p).map_err(|e| fail(p, e))?;
    Ok(Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect())
}

fn look(p: &Path) -> Res<Now> {
    let t = match fs::symlink_metadata(p) {
        Ok(m) => m.file_type(),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(Now::Missing),
        Err(e) => return Err(fail(p, e)),
    };
    Ok(if t.is_symlink() {
        Now::Link(if p.is_file() { Some(hash(p)?) } else { None })
    } else if t.is_dir() {
        Now::Dir
    } else if t.is_file() {
        Now::File(hash(p)?)
    } else {
        Now::Other
    })
}

/// Copies a file or a link through a temporary name: an interruption never leaves half a file.
fn copy(from: &Path, to: &Path, keep_link: bool) -> Res {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| fail(d, e))?;
    }
    let tmp = with_suffix(to, TMP);
    let _ = fs::remove_file(&tmp);
    if keep_link && from.is_symlink() {
        fs::read_link(from).and_then(|l| std::os::unix::fs::symlink(l, &tmp))
    } else {
        fs::copy(from, &tmp).map(|_| ())
    }
    .and_then(|()| fs::rename(&tmp, to))
    .map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("no se pudo copiar {} a {}: {e}", from.display(), to.display())
    })
}

fn list(title: &str, v: &[PathBuf]) {
    if !v.is_empty() {
        println!("{title}");
        for p in v {
            println!("  {}", p.display());
        }
    }
}

fn ask(question: &str) -> bool {
    print!("{question} [s/N] ");
    let _ = std::io::stdout().flush();
    let mut l = String::new();
    let _ = std::io::stdin().read_line(&mut l);
    if !std::io::stdin().is_terminal() {
        println!();
    }
    matches!(l.trim().to_lowercase().as_str(), "s" | "si" | "sí" | "y" | "yes")
}

fn state_dir() -> PathBuf {
    state().join("hyperland-liminal")
}
fn first_backup() -> PathBuf {
    home().join("ii-original-dots-backup")
}
fn first_run_file() -> PathBuf {
    config().join("illogical-impulse/installed_true")
}

#[derive(Clone, Default)]
struct Tree {
    dry: bool,
    force: bool,
    /// Whether to ask before going through a link.
    may_ask: bool,
    follow: bool,
    backup: bool,
    first: bool,
    stamp: String,
    installed: BTreeMap<PathBuf, String>,
    /// Links already reported, and whether to go through them.
    links: BTreeMap<PathBuf, bool>,
    written: Vec<PathBuf>,
    replaced: Vec<PathBuf>,
    removed: Vec<PathBuf>,
    kept: Vec<PathBuf>,
    new: Vec<PathBuf>,
    blocked: Vec<PathBuf>,
    backups: Vec<PathBuf>,
}

fn parse_installed(text: &str) -> BTreeMap<PathBuf, String> {
    text.lines()
        .filter_map(|l| {
            let (h, p) = l.split_once("  ")?;
            let p = PathBuf::from(p);
            // Never trust a path that could leave the user's folders.
            let ok = h.len() == 64 && p.components().all(|c| matches!(c, Component::Normal(_)));
            ok.then(|| (p, h.to_owned()))
        })
        .collect()
}

impl Tree {
    fn load(dry: bool, force: bool) -> Res<Self> {
        let file = state_dir().join("installed");
        let text = match fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            Err(e) => return Err(fail(&file, e)),
        };
        Ok(Tree {
            dry,
            force,
            may_ask: !force && !dry,
            backup: true,
            first: !first_run_file().exists(),
            stamp: now("%Y%m%d-%H%M%S"),
            installed: parse_installed(&text),
            ..Default::default()
        })
    }

    fn lock(&self) -> Res<Option<fs::File>> {
        if self.dry {
            return Ok(None);
        }
        let p = state_dir().join("lock");
        fs::create_dir_all(state_dir()).map_err(|e| fail(&p, e))?;
        let f = fs::File::create(&p).map_err(|e| fail(&p, e))?;
        f.try_lock().map_err(|_| "ya hay otra instalación en marcha")?;
        Ok(Some(f))
    }

    /// A copy that only notes what would be done.
    fn rehearsal(&self) -> Self {
        Tree { dry: true, ..self.clone() }
    }

    /// Whether the way to `p` may be used: asks before leaving HOME through a link.
    fn allowed(&mut self, p: &Path) -> bool {
        let real = |p: PathBuf| fs::canonicalize(&p).unwrap_or(p);
        let mut roots = vec![home()];
        roots.extend([config(), data()].into_iter().filter(|d| !d.starts_with(home())));
        let mut ways: Vec<&Path> =
            p.ancestors().skip(1).filter(|a| roots.iter().any(|r| a.starts_with(r) && a != r)).collect();
        ways.reverse();
        let roots: Vec<PathBuf> = roots.into_iter().map(real).collect();
        for a in ways {
            if !a.is_symlink() {
                continue;
            }
            if let Some(&ok) = self.links.get(a) {
                if !ok {
                    return false;
                }
                continue;
            }
            let ok = match fs::canonicalize(a) {
                Err(_) => {
                    println!("Aviso: {} es un enlace roto; se omite lo que va dentro.", a.display());
                    false
                }
                Ok(to) if roots.iter().any(|r| to.starts_with(r)) => {
                    println!("Aviso: {} es un enlace; los cambios se hacen en {}.", a.display(), to.display());
                    true
                }
                Ok(to) => {
                    println!("Aviso: {} es un enlace que sale de tu carpeta personal, a {}.", a.display(), to.display());
                    let ok = self.follow || (self.may_ask && ask("¿Continuar a través de él?"));
                    if !ok {
                        println!("Se omite (--follow-links lo permite).");
                    }
                    ok
                }
            };
            self.links.insert(a.into(), ok);
            if !ok {
                return false;
            }
        }
        true
    }

    fn is_ours(&self, rel: &Path, now: &Now) -> bool {
        matches!(now, Now::File(h) if self.installed.get(rel) == Some(h))
    }

    /// Notes a file as installed. It goes to disk at once, so an interruption forgets nothing.
    fn record(&mut self, rel: &Path, h: &str) -> Res {
        if self.installed.get(rel).is_some_and(|o| o == h) {
            return Ok(());
        }
        self.installed.insert(rel.into(), h.into());
        if self.dry {
            return Ok(());
        }
        let p = state_dir().join("installed");
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&p)
            .and_then(|mut f| f.write_all(format!("{h}  {}\n", rel.display()).as_bytes()))
            .map_err(|e| fail(&p, e))
    }

    fn save_installed(&self) -> Res {
        let text: String = self.installed.iter().map(|(p, h)| format!("{h}  {}\n", p.display())).collect();
        write(&state_dir().join("installed"), text)
    }

    /// Backs up something of the user's that is about to be replaced. Existing copies are never overwritten.
    fn save(&mut self, rel: &Path, now: &Now) -> Res {
        if !self.backup || matches!(now, Now::Missing | Now::Dir | Now::Other) || self.is_ours(rel, now) {
            return Ok(());
        }
        let from = dest(rel);
        let original = first_backup();
        // A link inside an old backup could lead back to the live files.
        let direct = !rel.ancestors().skip(1).any(|a| original.join(a).is_symlink());
        let to = original.join(rel);
        let there = if direct { look(&to)? } else { Now::Other };
        if there == *now && !matches!(now, Now::Link(_)) {
            return Ok(());
        }
        let is_original = self.first && !self.installed.contains_key(rel);
        let base =
            if is_original && there == Now::Missing { original } else { state_dir().join("backups").join(&self.stamp) };
        if !self.backups.contains(&base) {
            self.backups.push(base.clone());
        }
        if self.dry {
            return Ok(());
        }
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&base).map_err(|e| fail(&base, e))?;
        copy(&from, &base.join(rel), true)
    }

    /// Leaves `src` in its place, whatever there was.
    fn put(&mut self, src: &Path, rel: &Path) -> Res {
        let to = dest(rel);
        let h = hash(src)?;
        let now = look(&to)?;
        match &now {
            Now::Dir => return Err(format!("{} es una carpeta y debería ser un archivo; muévela y repite", to.display())),
            // Links of the old installer, that copied those of the package as they were.
            Now::Link(Some(o)) if *o == h && src.is_symlink() => {
                if !self.dry {
                    copy(src, &to, false)?;
                }
                return self.record(rel, &h);
            }
            Now::File(o) | Now::Link(Some(o)) if *o == h => {
                let mode = |p: &Path| fs::metadata(p).map(|m| m.permissions().mode() & 0o111).unwrap_or(0);
                if mode(src) & !mode(&to) != 0 && !self.dry {
                    let m = fs::metadata(src).map_err(|e| fail(src, e))?;
                    fs::set_permissions(&to, m.permissions()).map_err(|e| fail(&to, e))?;
                }
                return self.record(rel, &h);
            }
            Now::Missing => self.written.push(rel.into()),
            _ => self.replaced.push(rel.into()),
        }
        self.save(rel, &now)?;
        if !self.dry {
            copy(src, &to, false)?;
        }
        self.record(rel, &h)
    }

    /// Keeps the user's file. Our version, if the user has not seen it yet, goes next to it as `.new`.
    fn keep(&mut self, src: &Path, rel: &Path) -> Res {
        let h = hash(src)?;
        if GENERATED.iter().any(|g| rel == Path::new(g)) {
            return self.record(rel, &h);
        }
        self.kept.push(rel.into());
        if self.installed.get(rel) != Some(&h) {
            let new = with_suffix(rel, ".new");
            self.put(src, &new)?;
            self.new.push(new);
        }
        self.record(rel, &h)
    }

    fn remove(&mut self, rel: &Path, p: &Path) -> Res {
        self.removed.push(rel.into());
        self.installed.remove(rel);
        if self.dry { Ok(()) } else { fs::remove_file(p).map_err(|e| fail(p, e)) }
    }

    /// Deletes a file or a whole folder, after backing it up. Never goes through links.
    fn clear(&mut self, rel: &Path) -> Res {
        let p = dest(rel);
        if rel.to_string_lossy().ends_with(TMP) {
            return if self.dry { Ok(()) } else { fs::remove_file(&p).map_err(|e| fail(&p, e)) };
        }
        let now = look(&p)?;
        if now != Now::Dir {
            self.save(rel, &now)?;
            return self.remove(rel, &p);
        }
        for e in fs::read_dir(&p).map_err(|e| fail(&p, e))? {
            self.clear(&rel.join(e.map_err(|e| fail(&p, e))?.file_name()))?;
        }
        if self.dry { Ok(()) } else { fs::remove_dir(&p).map_err(|e| fail(&p, e)) }
    }

    /// Deletes from a synchronised folder what is not in the source.
    fn prune(&mut self, src: &Path, rel: &Path) -> Res {
        let d = dest(rel);
        if !self.allowed(&d.join("_")) || !d.exists() {
            return Ok(());
        }
        if !d.is_dir() {
            return self.clear(rel);
        }
        for e in fs::read_dir(&d).map_err(|e| fail(&d, e))? {
            let name = e.map_err(|e| fail(&d, e))?.file_name();
            let (s, r) = (src.join(&name), rel.join(&name));
            let p = d.join(&name);
            if r == Path::new(FISH_CONFD) {
                continue;
            }
            if s.is_dir() && p.is_dir() {
                self.prune(&s, &r)?;
            } else if !s.is_file() || (p.is_dir() && !p.is_symlink()) {
                self.clear(&r)?;
            }
        }
        Ok(())
    }

    /// Whether the custom folder belongs to the user. After an interrupted first installation it only
    /// holds copies of ours, and the rest has to be completed.
    fn custom_is_users(&self, r: &Rule) -> Res<bool> {
        let d = dest(&r.rel);
        if look(&d)? == Now::Missing {
            return Ok(false);
        }
        if !self.first || !d.is_dir() {
            return Ok(true);
        }
        let mut there = vec![];
        find(&d, Path::new(""), &mut there)?;
        for rel in there {
            let ours = r.src.join(&rel);
            let same = ours.is_file() && look(&d.join(&rel))? == Now::File(hash(&ours)?);
            if !same && !rel.to_string_lossy().ends_with(TMP) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn install(&mut self, rules: &[Rule]) -> Res {
        for r in rules.iter().filter(|r| !r.skip) {
            match r.mode {
                Mode::Sync => self.prune(&r.src, &r.rel)?,
                Mode::Custom if self.custom_is_users(r)? => continue,
                _ => {}
            }
            for (src, rel) in files(&r.src, &r.rel)? {
                let p = dest(&rel);
                if !self.allowed(&p) {
                    self.blocked.push(rel);
                    continue;
                }
                let now = look(&p)?;
                let generated = GENERATED.iter().any(|g| rel == Path::new(g));
                // Before the first installation they could be from another desktop.
                if now != Now::Missing && (rel == Path::new(LOCK_COLORS) || generated && !self.first) {
                    continue;
                }
                let theirs = r.mode == Mode::Own
                    && now != Now::Missing
                    && !self.is_ours(&rel, &now)
                    && !matches!(&now, Now::File(h) | Now::Link(Some(h)) if *h == hash(&src)?);
                if theirs && !self.first {
                    self.keep(&src, &rel)?;
                    continue;
                }
                if theirs {
                    self.save(&rel, &now)?;
                    self.set_aside(&rel)?;
                }
                self.put(&src, &rel)?;
            }
            // The old configuration would win over hyprland.lua.
            let old = Path::new(".config/hypr/hyprland.conf");
            if r.rel == Path::new(".config/hypr/hyprland.lua") && self.allowed(&dest(old)) {
                let now = look(&dest(old))?;
                if now != Now::Missing {
                    self.save(old, &now)?;
                    self.set_aside(old)?;
                }
            }
        }
        self.orphans(rules)
    }

    /// Renames to `.old`, or `.old.1`… if taken.
    fn set_aside(&mut self, rel: &Path) -> Res {
        let p = dest(rel);
        let name = (0..)
            .map(|i| with_suffix(&p, &if i == 0 { ".old".to_owned() } else { format!(".old.{i}") }))
            .find(|n| !n.exists() && !n.is_symlink())
            .unwrap();
        if self.dry {
            return Ok(());
        }
        println!("{} pasa a llamarse {}", p.display(), name.display());
        fs::rename(&p, &name).map_err(|e| fail(&p, e))
    }

    /// Files we installed that the package no longer has.
    fn orphans(&mut self, rules: &[Rule]) -> Res {
        let mut expected = HashSet::new();
        for r in rules {
            for (_, rel) in files(&r.src, &r.rel)? {
                expected.insert(with_suffix(&rel, ".new"));
                expected.insert(rel);
            }
        }
        for rel in self.installed.keys().filter(|p| !expected.contains(*p)).cloned().collect::<Vec<_>>() {
            let p = dest(&rel);
            if !self.allowed(&p) {
                continue;
            }
            let now = look(&p)?;
            if self.is_ours(&rel, &now) {
                self.remove(&rel, &p)?;
                self.tidy(&p);
            } else if now != Now::Missing {
                self.kept.push(rel.clone());
            }
            self.installed.remove(&rel);
        }
        Ok(())
    }

    /// Removes the folders left empty above `p`, up to the base ones.
    fn tidy(&self, p: &Path) {
        for d in p.ancestors().skip(1) {
            let inside = [config(), data()].iter().any(|b| d.starts_with(b) && d != b);
            if self.dry || !inside || fs::remove_dir(d).is_err() {
                break;
            }
        }
    }

    fn update(&mut self, rules: &[Rule]) -> Res {
        for r in rules {
            let known = self.installed.keys().any(|p| p.starts_with(&r.rel));
            if !known && (r.skip || r.mode == Mode::Custom) {
                continue;
            }
            for (src, rel) in files(&r.src, &r.rel)? {
                let p = dest(&rel);
                if !self.allowed(&p) {
                    self.blocked.push(rel);
                    continue;
                }
                let h = hash(&src)?;
                let now = look(&p)?;
                let same = matches!(&now, Now::File(o) | Now::Link(Some(o)) if *o == h);
                if same || self.is_ours(&rel, &now) || (now == Now::Missing && !self.installed.contains_key(&rel)) {
                    self.put(&src, &rel)?;
                    // The user already has this version: the pending copy is no longer needed.
                    let new = with_suffix(&rel, ".new");
                    if self.installed.contains_key(&new) {
                        if self.is_ours(&new, &look(&dest(&new))?) {
                            self.remove(&new, &dest(&new))?;
                        }
                        self.installed.remove(&new);
                    }
                } else if now == Now::Missing {
                    // Deleted by the user.
                    self.kept.push(rel.clone());
                    self.record(&rel, &h)?;
                } else {
                    self.keep(&src, &rel)?;
                }
            }
        }
        self.orphans(rules)
    }

    fn report(&self) {
        println!(
            "Archivos: {} nuevos, {} sustituidos, {} retirados, {} tuyos conservados.",
            self.written.len(),
            self.replaced.len(),
            self.removed.len(),
            self.kept.len()
        );
        list("Conservados porque los has modificado o borrado:", &self.kept);
        list("Versión nueva guardada al lado, para que la compares:", &self.new);
        list("Omitidos por estar tras un enlace:", &self.blocked);
    }
}

// ---------------------------------------------------------------- install and update

fn install(mut t: Tree, skip: &Skip, with_files: bool, with_setups: bool) -> Res<i32> {
    let mut code = 0;
    if with_files {
        let rules = rules(&share(), skip)?;
        // The scripts that used it are only gone once these two are replaced.
        let venv = state().join("quickshell/.venv");
        let old_venv = !skip.quickshell && !skip.hyprland && !venv.is_symlink() && venv.join("pyvenv.cfg").is_file();

        let mut plan = t.rehearsal();
        plan.install(&rules)?;
        if t.dry {
            list("Nuevos:", &plan.written);
            list("Sustituidos:", &plan.replaced);
            list("Retirados:", &plan.removed);
        }
        plan.report();
        for b in &plan.backups {
            println!("Lo que se sustituye o retira se guarda antes en {}", b.display());
        }
        if !t.backup && plan.replaced.len() + plan.removed.len() > 0 {
            println!("SIN copia de seguridad (--skip-backup): lo sustituido y retirado se pierde.");
        }
        if old_venv {
            println!("Se borra el entorno de Python de la versión anterior, que ya no se usa: {}", venv.display());
        }
        if !t.dry {
            if !t.force && !ask("¿Copiar los archivos?") {
                return Err("cancelado; no se ha cambiado nada".into());
            }
            t.links = plan.links;
            write(&state_dir().join("options"), skip.to_text())?;
            t.install(&rules).map_err(|e| format!("{e}\nInstalación incompleta: corrige el problema y repite la orden."))?;
            t.save_installed()?;
            if old_venv {
                fs::remove_dir_all(&venv).map_err(|e| fail(&venv, e))?;
            }
            write(&first_run_file(), "")?;
            if !t.blocked.is_empty() {
                code = 1;
            }
        }
    }
    if !t.dry {
        advice(&old_references());
    }
    if with_setups && !setups(&t, with_files && !skip.misc)? {
        code = 1;
    }
    if !t.dry {
        reload();
        println!(
            "\nTerminado. Cierra la sesión y elige «Hyprland» (NO la opción UWSM).\n\
             Ctrl+Super+T cambia el fondo y Super+/ muestra los atajos."
        );
    }
    Ok(code)
}

fn reload() {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        quiet("hyprctl", &["reload"]);
    }
}

fn update(mut t: Tree) -> Res<i32> {
    if t.first || t.installed.is_empty() {
        return Err("no consta una instalación completa; ejecuta antes «liminal install»".into());
    }
    let saved = fs::read_to_string(state_dir().join("options")).unwrap_or_default();
    let skip = Skip::parse(&mut Args(saved.lines().map(str::to_owned).collect()))?;
    let rules = rules(&share(), &skip)?;
    t.update(&rules)?;
    if t.dry {
        list("Nuevos:", &t.written);
        list("Sustituidos:", &t.replaced);
        list("Retirados:", &t.removed);
    } else {
        t.save_installed()?;
        reload();
    }
    t.report();
    advice(&old_references());
    Ok(if t.blocked.is_empty() { 0 } else { 1 })
}

// ---------------------------------------------------------------- scripts of older versions

/// Scripts that `liminal` replaces, by file name.
const REPLACED: [(&str, &str); 38] = [
    ("switchwall.sh", "wallpaper"),
    ("random_konachan_wall.sh", "wallpaper random konachan"),
    ("random_osu_wall.sh", "wallpaper random osu"),
    ("__restore_video_wallpaper.sh", "wallpaper restore"),
    ("generate_colors_material.py", "colors generate"),
    ("scheme_for_image.py", "colors scheme-for"),
    ("applycolor.sh", "colors apply"),
    ("material-code-set-color.sh", "colors apply"),
    ("kde-material-you-colors-wrapper.sh", "kde"),
    ("find-regions-venv.sh", "image regions"),
    ("find_regions.py", "image regions"),
    ("least-busy-region-venv.sh", "image least-busy"),
    ("least_busy_region.py", "image least-busy"),
    ("text-color-venv.sh", "image text-color"),
    ("text_color.py", "image text-color"),
    ("generate-thumbnails-magick.sh", "thumbnails"),
    ("thumbgen-venv.sh", "thumbnails"),
    ("thumbgen.py", "thumbnails"),
    ("hyprconfigurator.py", "hyprconfig"),
    ("gemini-translate.sh", "ai translate"),
    ("gemini-categorize-wallpaper.sh", "ai categorize-wallpaper"),
    ("show-installed-ollama-models.sh", "ai ollama-models"),
    ("show-loaded-ollama-models.sh", "ai loaded-models"),
    ("primary-buffer-query.sh", "ai primary-buffer"),
    ("token-from-key-venv.sh", "gcloud token"),
    ("token_from_key.py", "gcloud token"),
    ("is_unlocked.sh", "keyring is-unlocked"),
    ("try_lookup.sh", "keyring lookup"),
    ("unlock.sh", "keyring unlock"),
    ("recognize-music.sh", "music recognize"),
    ("record.sh", "record"),
    ("clean-gpu.sh", "gpu clean"),
    ("fuzzel-emoji.sh", "emoji"),
    ("launch_first_available.sh", "launch"),
    ("snip_to_search.sh", "snip-search"),
    ("start_geoclue_agent.sh", "geoclue-agent"),
    ("status.sh", "lock status"),
    ("check-capslock.sh", "lock capslock"),
];

/// Places in the user's own files that run a script of ours that is gone, with what to use instead.
fn old_references() -> Vec<String> {
    let mut out = vec![];
    let mut own = vec!["illogical-impulse/config.json".to_owned()];
    for dir in ["hypr", "hypr/custom", "fish/conf.d"] {
        let names = children(&config().join(dir)).unwrap_or_default();
        own.extend(names.iter().filter(|n| [".lua", ".conf", ".fish"].iter().any(|e| n.ends_with(e))).map(|n| format!("{dir}/{n}")));
    }
    for rel in own {
        let file = config().join(&rel);
        // Only versions from before the change to Lua read these.
        if let Some(name) = rel.strip_prefix("hypr/custom/").and_then(|n| n.strip_suffix(".conf")) {
            if !file.with_extension("lua").exists() {
                out.push(format!("{}: Hyprland ya no lo lee; pasa su contenido a {name}.lua", file.display()));
            }
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_default();
        out.extend(references(&text, |p| config().join(p).exists()).into_iter().filter_map(|(line, name, new)| {
            // The shell translates these by itself.
            let translated = name == "launch_first_available.sh" && (rel.ends_with("/variables.lua") || rel.ends_with(".json"));
            let new = new.map_or("ya no existe y no tiene equivalente".into(), |n| format!("usa «liminal {n}»"));
            (!translated).then(|| format!("{}:{line}: {name}: {new}", file.display()))
        }));
    }
    out
}

/// (line, script, command that replaces it) of the scripts of ours named in a text that do not exist.
fn references(text: &str, exists: impl Fn(&str) -> bool) -> Vec<(usize, String, Option<&'static str>)> {
    // By folder too: the user may have scripts with the same names elsewhere.
    let script = regex::Regex::new(concat!(
        r"(?:hypr/hyprland/scripts|hypr/hyprlock|hypr/custom/scripts|matugen/templates/kde",
        r"|quickshell/(?:ii|\$qsConfig|\$\{qsConfig\})/(?:scripts|services/gCloud|translations/tools))",
        r"/[\w./-]*\.(?:sh|py)\b"
    ))
    .expect("expresión fija");
    let mut out = vec![];
    for (i, l) in text.lines().enumerate().filter(|(_, l)| !["#", "--"].iter().any(|c| l.trim_start().starts_with(c))) {
        for path in script.find_iter(l).map(|m| m.as_str()) {
            let name = path.rsplit('/').next().unwrap_or(path);
            // This one is in the user's folder and is still there, but it plays the video of back then.
            let stale = name == "__restore_video_wallpaper.sh";
            if stale || !exists(&path.replace("${qsConfig}", "ii").replace("$qsConfig", "ii")) {
                out.push((i + 1, name.to_owned(), REPLACED.iter().find(|r| r.0 == name).map(|r| r.1)));
            }
        }
    }
    out
}

fn advice(old: &[String]) {
    if !old.is_empty() {
        println!("\nATENCIÓN: estos archivos tuyos usan cosas de versiones anteriores que ya no funcionan. Corrígelos a mano:");
        old.iter().for_each(|l| println!("  {l}"));
    }
}

// ---------------------------------------------------------------- system

struct Step {
    cmd: Vec<String>,
    stdin: Option<&'static str>,
    /// Identifies the change, and the command that reverts it.
    undo: Vec<(String, Vec<String>)>,
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| s.to_string()).collect()
}

/// For showing, not for running.
fn shown(cmd: &[String]) -> String {
    let plain = |w: &String| !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || "-_./,=@:".contains(c));
    cmd.iter().map(|w| if plain(w) { w.clone() } else { format!("'{}'", w.replace('\'', "'\\''")) }).collect::<Vec<_>>().join(" ")
}

fn execute(cmd: &[String], stdin: Option<&str>) -> bool {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]);
    if stdin.is_some() {
        c.stdin(Stdio::piped()).stdout(Stdio::null());
    }
    let Ok(mut child) = c.spawn() else { return false };
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let _ = pipe.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

fn ini_value(text: &str, group: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            inside = l == format!("[{group}]");
        } else if let (true, Some((k, v))) = (inside, l.split_once('='))
            && k.trim() == key
        {
            return Some(v.trim().to_owned());
        }
    }
    None
}

/// Only what is not already done.
fn pending(misc_copied: bool) -> Res<Vec<Step>> {
    let mut v = vec![];
    let user = output("id", &["-un"]).ok_or("no se pudo averiguar el usuario con «id»")?;
    if output("getent", &["group", "i2c"]).is_none() {
        v.push(Step { cmd: words(&["sudo", "groupadd", "i2c"]), stdin: None, undo: vec![] });
    }
    let mine = output("id", &["-nG", &user]).unwrap_or_default();
    let missing: Vec<&str> = ["video", "i2c", "input"].into_iter().filter(|g| !mine.split_whitespace().any(|m| m == *g)).collect();
    if !missing.is_empty() {
        v.push(Step {
            cmd: words(&["sudo", "usermod", "-aG", &missing.join(","), &user]),
            stdin: None,
            undo: missing.iter().map(|g| (format!("group-{g}"), words(&["sudo", "gpasswd", "-d", &user, g]))).collect(),
        });
    }

    if Path::new("/run/systemd/system").is_dir() {
        let conf = "/etc/modules-load.d/i2c-dev.conf";
        let old = fs::read_to_string(conf);
        if !old.as_ref().is_ok_and(|t| t.lines().any(|l| l.trim() == "i2c-dev")) {
            let line = if old.as_ref().is_ok_and(|t| !t.is_empty() && !t.ends_with('\n')) { "\ni2c-dev\n" } else { "i2c-dev\n" };
            let undo = if old.is_err() { vec![("i2c-dev".into(), words(&["sudo", "rm", conf]))] } else { vec![] };
            v.push(Step { cmd: words(&["sudo", "tee", "-a", conf]), stdin: Some(line), undo });
        }
        // Without a session bus (ssh, su) `systemctl --user` does not work.
        let machine = format!("--machine={user}@.host");
        let user_ctl: Vec<&str> = if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty()) {
            vec!["systemctl", "--user"]
        } else {
            vec!["sudo", "systemctl", &machine, "--user"]
        };
        for (ctl, unit) in [(user_ctl, "ydotool"), (vec!["sudo", "systemctl"], "bluetooth")] {
            // Asking needs no privileges.
            let query = |what: &str| {
                let mut q: Vec<&str> = ctl.iter().copied().filter(|w| !["sudo", "systemctl"].contains(w)).collect();
                q.extend([what, "--quiet", unit]);
                quiet("systemctl", &q)
            };
            let enabled = query("is-enabled");
            if enabled && query("is-active") {
                continue;
            }
            let full = |rest: &[&str]| words(&[&ctl[..], rest].concat());
            let undo = if enabled { vec![] } else { vec![(unit.to_owned(), full(&["disable", "--now", unit]))] };
            v.push(Step { cmd: full(&["enable", "--now", unit]), stdin: None, undo });
        }
    } else {
        println!("Aviso: systemd no está en marcha; no se activan ydotool, bluetooth ni i2c-dev.");
    }

    let schema = "org.gnome.desktop.interface";
    for (key, value) in [("font-name", "Google Sans Flex Medium 11 @opsz=11,wght=500"), ("color-scheme", "prefer-dark")] {
        let old = output("gsettings", &["get", schema, key]);
        if old.as_deref().map(|o| o.trim_matches('\'')) != Some(value) {
            let undo = old.map(|o| (key.to_owned(), words(&["gsettings", "set", schema, key, &o]))).into_iter().collect();
            v.push(Step { cmd: words(&["gsettings", "set", schema, key, value]), stdin: None, undo });
        }
    }
    let kde = ["kwriteconfig6", "--file", "kdeglobals", "--group", "KDE", "--key", "widgetStyle"];
    let old = fs::read_to_string(config().join("kdeglobals")).ok().and_then(|t| ini_value(&t, "KDE", "widgetStyle"));
    if !misc_copied && old.as_deref() != Some("Darkly") {
        let back = old.unwrap_or("--delete".into());
        let undo = vec![("widgetStyle".into(), words(&[&kde[..], &[back.as_str()]].concat()))];
        v.push(Step { cmd: words(&[&kde[..], &["Darkly"]].concat()), stdin: None, undo });
    }
    Ok(v)
}

fn read_undo() -> Vec<Vec<String>> {
    let text = fs::read_to_string(state_dir().join("undo")).unwrap_or_default();
    text.lines().map(|l| l.split('\t').map(str::to_owned).collect::<Vec<_>>()).filter(|w| w.len() > 1).collect()
}

fn write_undo(v: &[Vec<String>]) -> Res {
    write(&state_dir().join("undo"), v.iter().map(|w| w.join("\t") + "\n").collect::<String>())
}

/// Returns false if something was left undone.
fn setups(t: &Tree, misc_copied: bool) -> Res<bool> {
    let steps = pending(misc_copied)?;
    if steps.is_empty() {
        println!("Sistema: todo estaba ya configurado.");
        return Ok(true);
    }
    println!("\nCambios en el sistema:");
    for s in &steps {
        println!("  {}", shown(&s.cmd));
    }
    if t.dry {
        return Ok(true);
    }
    if !t.force && !ask("¿Hacerlos?") {
        println!("Omitidos. Se pueden hacer después con «liminal install --skip-allfiles».");
        return Ok(true);
    }
    let mut undo = read_undo();
    let mut failed = vec![];
    for s in &steps {
        // Before running it, so that an interruption does not lose it. The oldest value is the user's.
        for (key, cmd) in &s.undo {
            if !undo.iter().any(|u| u[0] == *key) {
                undo.push([std::slice::from_ref(key), cmd].concat());
            }
        }
        write_undo(&undo)?;
        if !execute(&s.cmd, s.stdin) {
            failed.push(shown(&s.cmd));
        }
    }
    if !failed.is_empty() {
        println!("Han fallado estas órdenes; repite con «liminal install --skip-allfiles»:");
        failed.iter().for_each(|f| println!("  {f}"));
    }
    Ok(failed.is_empty())
}

// ---------------------------------------------------------------- uninstall

fn uninstall(mut t: Tree, restore: bool) -> Res<i32> {
    if t.installed.is_empty() {
        return Err("no consta ningún archivo instalado; no se borra nada".into());
    }
    let mut ours = vec![];
    for rel in t.installed.keys().cloned().collect::<Vec<_>>() {
        let p = dest(&rel);
        if !t.allowed(&p) {
            t.blocked.push(rel);
            continue;
        }
        match look(&p)? {
            Now::Missing => {}
            now if t.is_ours(&rel, &now) => ours.push((rel, p)),
            _ => t.kept.push(rel),
        }
    }
    println!("Se borran {} archivos instalados que no has modificado.", ours.len());
    list("Se conservan, porque han cambiado desde la instalación:", &t.kept);
    list("Se omiten por estar tras un enlace:", &t.blocked);
    if t.dry {
        list("Se borrarían:", &ours.into_iter().map(|o| o.0).collect::<Vec<_>>());
        return Ok(0);
    }
    if !t.force && !ask("¿Borrarlos?") {
        return Err("cancelado; no se ha cambiado nada".into());
    }
    for (rel, p) in ours {
        t.remove(&rel, &p)?;
        t.tidy(&p);
    }

    let mut left = vec![];
    let undo = read_undo();
    if !undo.is_empty() {
        println!("\nCambios que la instalación hizo en el sistema:");
        for u in undo {
            let cmd = &u[1..];
            if t.force {
                println!("  para revertirlo: {}", shown(cmd));
                left.push(u);
            } else if !ask(&format!("¿Revertir con «{}»?", shown(cmd))) || !execute(cmd, None) {
                left.push(u);
            }
        }
    }

    restore_backup(&mut t, restore)?;

    // What is behind a link that was not followed stays on the list, for another try.
    let blocked: HashSet<PathBuf> = t.blocked.iter().cloned().collect();
    t.installed.retain(|p, _| blocked.contains(p));
    write_undo(&left)?;
    t.save_installed()?;
    let mut done = vec![first_run_file(), config().join("illogical-impulse/installed_listfile")];
    if left.is_empty() {
        done.push(state_dir().join("undo"));
    }
    if t.installed.is_empty() {
        done.extend(["installed", "options", "lock"].map(|f| state_dir().join(f)));
    }
    for f in done {
        let _ = fs::remove_file(f);
    }
    let _ = fs::remove_dir(state_dir());
    let later = state_dir().join("backups");
    if later.is_dir() {
        println!("Hay copias de archivos sustituidos en actualizaciones en {}", later.display());
    }
    println!("Terminado. Tus ajustes de la interfaz siguen en {}", shell_config().display());
    println!("Los paquetes se quitan aparte, con pacman.");
    Ok(if t.installed.is_empty() { 0 } else { 1 })
}

/// Brings back the original files whose place is free. Never overwrites.
fn restore_backup(t: &mut Tree, yes: bool) -> Res {
    let base = first_backup();
    let mut back = vec![];
    for top in [".config", ".local/share"] {
        find(&base.join(top), Path::new(top), &mut back)?;
    }
    back.retain(|rel| matches!(look(&dest(rel)), Ok(Now::Missing)));
    if back.is_empty() {
        return Ok(());
    }
    println!("\nLa copia de seguridad original está en {}", base.display());
    println!("Contiene {} archivos que ahora no existen en tu carpeta.", back.len());
    if !yes && (t.force || !ask("¿Recuperarlos?")) {
        println!("No se recuperan; puedes copiarlos a mano.");
        return Ok(());
    }
    let mut n = 0;
    for rel in back {
        if t.allowed(&dest(&rel)) {
            copy(&base.join(&rel), &dest(&rel), true)?;
            n += 1;
        }
    }
    println!("Recuperados {n} archivos. La copia sigue en su sitio.");
    Ok(())
}

/// Files and links under `dir`, without following links.
fn find(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Res {
    if dir.is_symlink() || !dir.is_dir() {
        return Ok(());
    }
    for e in fs::read_dir(dir).map_err(|e| fail(dir, e))? {
        let e = e.map_err(|e| fail(dir, e))?;
        let r = rel.join(e.file_name());
        match e.file_type().map_err(|e| fail(dir, e))? {
            t if t.is_dir() => find(&e.path(), &r, out)?,
            t if t.is_file() || t.is_symlink() => out.push(r),
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- doctor

const PROGRAMS: [&str; 37] = [
    "bluetoothctl", "brightnessctl", "cava", "cliphist", "ddcutil", "dolphin", "eza", "fc-list", "fish", "fuzzel",
    "gsettings", "hyprctl", "hypridle", "hyprlock", "hyprpicker", "hyprshot", "hyprsunset", "kdialog", "kitty",
    "kwriteconfig6", "magick", "matugen", "nmcli", "notify-send", "pavucontrol-qt", "playerctl", "qalc", "qs", "slurp",
    "songrec", "starship", "swappy", "tesseract", "trans", "wf-recorder", "wl-copy", "ydotool",
];

fn doctor(t: &Tree) -> Res<i32> {
    let mut bad = false;
    println!("liminal {}", env!("CARGO_PKG_VERSION"));
    let os = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let id = os.lines().find_map(|l| l.strip_prefix("ID=")).unwrap_or("desconocido");
    println!("sistema: {}, núcleo {}", id.trim_matches('"'), output("uname", &["-r"]).unwrap_or_default());
    for p in ["liminal", "hyprland", "quickshell", "qt6-base", "matugen"] {
        println!("paquete: {}", output("pacman", &["-Q", p]).unwrap_or_else(|| format!("{p} (no instalado)")));
    }

    let missing: Vec<&str> = PROGRAMS.into_iter().filter(|p| which(p).is_none()).collect();
    if !missing.is_empty() {
        bad = true;
        println!("faltan programas: {}", missing.join(", "));
    }
    if output("fc-list", &["Google Sans Flex"]).is_none_or(|o| o.is_empty()) {
        bad = true;
        println!("falta la fuente Google Sans Flex");
    }
    let groups = output("id", &["-nG"]).unwrap_or_default();
    for g in ["video", "i2c", "input"] {
        if !groups.split_whitespace().any(|x| x == g) {
            bad = true;
            println!("la sesión no tiene el grupo {g} (tras instalar hay que cerrarla)");
        }
    }
    for (scope, unit) in [("--user", "ydotool"), ("--system", "bluetooth")] {
        if !quiet("systemctl", &[scope, "is-active", "--quiet", unit]) {
            bad = true;
            println!("servicio parado: {unit}");
        }
    }

    if t.first || t.installed.is_empty() {
        println!("instalación: no consta completa; ejecuta «liminal install»");
        return Ok(1);
    }
    let (mut changed, mut gone) = (vec![], vec![]);
    for rel in t.installed.keys() {
        match look(&dest(rel)) {
            Ok(Now::Missing) => gone.push(rel.clone()),
            Ok(now) if t.is_ours(rel, &now) => {}
            _ => changed.push(rel.clone()),
        }
    }
    println!("instalación: {} archivos, {} modificados, {} borrados", t.installed.len(), changed.len(), gone.len());
    list("modificados (los colores y ajustes que cambia la interfaz son normales):", &changed);
    list("borrados:", &gone);
    let old = old_references();
    bad |= !old.is_empty();
    advice(&old);
    if state().join("quickshell/.venv/pyvenv.cfg").exists() {
        println!("queda el entorno de Python antiguo; «liminal install» lo retira");
    }
    Ok(bad as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_list_rejects_foreign_paths() {
        let h = "a".repeat(64);
        let text = format!("{h}  .config/a b\n{h}  /etc/passwd\n{h}  .config/../../x\ncorto  .config/x\n{h}  .config/cor");
        let v = parse_installed(&text);
        assert_eq!(v.keys().map(|p| p.to_str().unwrap()).collect::<Vec<_>>(), [".config/a b", ".config/cor"]);
    }

    #[test]
    fn options_survive_a_round_trip() {
        let mut a = Args(words(&["--core", "--fontset", "ar"]));
        let text = Skip::parse(&mut a).unwrap().to_text();
        assert!(a.0.is_empty());
        let again = Skip::parse(&mut Args(text.lines().map(str::to_owned).collect())).unwrap();
        assert!(again.fish && again.misc && again.fontconfig && !again.quickshell);
        assert_eq!(again.fontset.as_deref(), Some("ar"));
    }

    #[test]
    fn ini_only_looks_in_its_group() {
        let t = "[A]\nwidgetStyle=x\n[KDE]\nother=1\nwidgetStyle = Darkly\n";
        assert_eq!(ini_value(t, "KDE", "widgetStyle").as_deref(), Some("Darkly"));
        assert_eq!(ini_value(t, "B", "widgetStyle"), None);
    }

    #[test]
    fn old_scripts_are_found() {
        let text = "\
exec ~/.config/quickshell/$qsConfig/scripts/videos/record.sh --sound
-- exec ~/.config/quickshell/ii/scripts/videos/record.sh
exec ~/bin/record.sh
cmd[update:250] ${XDG_CONFIG_HOME:-$HOME/.config}/hypr/hyprlock/status.sh
a ~/.config/hypr/custom/scripts/__restore_video_wallpaper.sh; ~/.config/hypr/hyprland/scripts/mio.sh
~/.config/hypr/custom/scripts/mio.sh";
        let found = references(text, |p| ["hypr/hyprlock/status.sh", "hypr/custom/scripts/mio.sh"].contains(&p));
        let found: Vec<_> = found.iter().map(|(l, n, c)| (*l, n.as_str(), *c)).collect();
        let restore = (5, "__restore_video_wallpaper.sh", Some("wallpaper restore"));
        assert_eq!(found, [(1, "record.sh", Some("record")), restore, (5, "mio.sh", None)]);
    }

    #[test]
    fn shown_commands_are_quoted() {
        assert_eq!(shown(&words(&["a", "b c", "d'e", ""])), r"a 'b c' 'd'\''e' ''");
    }
}
