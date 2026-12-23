//! What goes where, and the changes in the user's files.
use crate::{cli::Args, util::*};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{ErrorKind, IsTerminal, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};

pub(super) const TMP: &str = ".liminal-tmp";
pub(super) const FISH_CONFD: &str = ".config/fish/conf.d";
pub(super) const LOCK_COLORS: &str = ".config/hypr/hyprlock/colors.conf";
/// Rewritten by the shell itself (colours and the options chosen in its settings): the ones in use stay.
pub(super) const GENERATED: [&str; 4] = [
    LOCK_COLORS,
    ".config/hypr/hyprland/colors.lua",
    ".config/hypr/hyprland/shellOverrides/main.lua",
    ".config/fuzzel/fuzzel_theme.ini",
];

#[derive(Default)]
pub(super) struct Skip {
    pub(super) quickshell: bool,
    pub(super) hyprland: bool,
    pub(super) entry: bool,
    pub(super) fish: bool,
    pub(super) fontconfig: bool,
    pub(super) misc: bool,
    pub(super) fontset: Option<String>,
}

impl Skip {
    /// Reads the options of `liminal install`.
    pub(super) fn parse(a: &Args) -> Res<Self> {
        let core = a.flag("--core");
        Ok(Skip {
            quickshell: a.flag("--skip-quickshell"),
            hyprland: a.flag("--skip-hyprland"),
            entry: a.flag("--skip-hyprland-entry"),
            fish: a.flag("--skip-fish") || core,
            fontconfig: a.flag("--skip-fontconfig") || core,
            misc: a.flag("--skip-miscconf") || core,
            fontset: a.value("--fontset").map(str::to_owned),
        })
    }

    pub(super) fn to_text(&self) -> String {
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
pub(super) enum Mode {
    /// The folder ends up exactly like ours.
    Sync,
    /// Overwrites, without deleting anything else.
    Over,
    /// The first time the user's file becomes `.old`; later it stays and ours is saved as `.new`.
    Own,
    /// Only copied when it does not exist.
    Custom,
}

pub(super) struct Rule {
    src: PathBuf,
    rel: PathBuf,
    mode: Mode,
    skip: bool,
}

pub(super) fn share() -> PathBuf {
    std::env::var_os("LIMINAL_SHARE").filter(|v| !v.is_empty()).map_or("/usr/share/hyperland-liminal".into(), PathBuf::from)
}

pub(super) fn children(dir: &Path) -> Res<Vec<String>> {
    let mut v = vec![];
    for e in fs::read_dir(dir).map_err(|e| fail(dir, e))? {
        let name = e.map_err(|e| fail(dir, e))?.file_name();
        v.push(name.into_string().map_err(|n| format!("nombre no válido: {n:?}"))?);
    }
    v.sort();
    Ok(v)
}

pub(super) fn rules(share: &Path, skip: &Skip) -> Res<Vec<Rule>> {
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
    // In the user's folder it goes before the one from Dolphin.
    add(".local/share/dbus-1".into(), Mode::Over, skip.misc);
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
pub(super) fn files(src: &Path, rel: &Path) -> Res<Vec<(PathBuf, PathBuf)>> {
    if !src.is_dir() {
        return Ok(vec![(src.into(), rel.into())]);
    }
    let mut v = vec![];
    for n in children(src)? {
        v.extend(files(&src.join(&n), &rel.join(&n))?);
    }
    Ok(v)
}

pub(super) fn dest(rel: &Path) -> PathBuf {
    match (rel.strip_prefix(".config"), rel.strip_prefix(".local/share")) {
        (Ok(r), _) => config().join(r),
        (_, Ok(r)) => data().join(r),
        _ => home().join(rel),
    }
}

pub(super) fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}

#[derive(PartialEq, Debug)]
pub(super) enum Now {
    Missing,
    Dir,
    File(String),
    /// Hash of what it leads to, if it is a file.
    Link(Option<String>),
    /// Sockets, pipes…
    Other,
}

pub(super) fn hash(p: &Path) -> Res<String> {
    let data = fs::read(p).map_err(|e| fail(p, e))?;
    Ok(Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect())
}

pub(super) fn look(p: &Path) -> Res<Now> {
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
pub(super) fn copy(from: &Path, to: &Path, keep_link: bool) -> Res {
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

pub(super) fn list(title: &str, v: &[PathBuf]) {
    if !v.is_empty() {
        println!("{title}");
        for p in v {
            println!("  {}", p.display());
        }
    }
}

pub(super) fn ask(question: &str) -> bool {
    print!("{question} [s/N] ");
    let _ = std::io::stdout().flush();
    let mut l = String::new();
    let _ = std::io::stdin().read_line(&mut l);
    if !std::io::stdin().is_terminal() {
        println!();
    }
    matches!(l.trim().to_lowercase().as_str(), "s" | "si" | "sí" | "y" | "yes")
}

pub(super) fn state_dir() -> PathBuf {
    state().join("hyperland-liminal")
}
pub(super) fn first_backup() -> PathBuf {
    home().join("ii-original-dots-backup")
}
pub(super) fn first_run_file() -> PathBuf {
    config().join("illogical-impulse/installed_true")
}

#[derive(Clone, Default)]
pub(super) struct Tree {
    pub(super) dry: bool,
    pub(super) force: bool,
    /// Whether to ask before going through a link.
    pub(super) may_ask: bool,
    pub(super) follow: bool,
    pub(super) backup: bool,
    pub(super) first: bool,
    pub(super) stamp: String,
    pub(super) installed: BTreeMap<PathBuf, String>,
    /// Links already reported, and whether to go through them.
    pub(super) links: BTreeMap<PathBuf, bool>,
    pub(super) written: Vec<PathBuf>,
    pub(super) replaced: Vec<PathBuf>,
    pub(super) removed: Vec<PathBuf>,
    pub(super) kept: Vec<PathBuf>,
    pub(super) new: Vec<PathBuf>,
    pub(super) blocked: Vec<PathBuf>,
    pub(super) backups: Vec<PathBuf>,
}

pub(super) fn parse_installed(text: &str) -> BTreeMap<PathBuf, String> {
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
    pub(super) fn load(dry: bool, force: bool) -> Res<Self> {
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

    /// `wait`: up to ten seconds for the one that is under way.
    pub(super) fn lock(&self, wait: bool) -> Res<Option<fs::File>> {
        if self.dry {
            return Ok(None);
        }
        let p = state_dir().join("lock");
        fs::create_dir_all(state_dir()).map_err(|e| fail(&p, e))?;
        let f = fs::File::create(&p).map_err(|e| fail(&p, e))?;
        for _ in 0..if wait { 100 } else { 1 } {
            if f.try_lock().is_ok() {
                return Ok(Some(f));
            }
            if wait {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        Err("ya hay otra instalación en marcha".into())
    }

    /// A copy that only notes what would be done.
    pub(super) fn rehearsal(&self) -> Self {
        Tree { dry: true, ..self.clone() }
    }

    /// Whether the way to `p` may be used: asks before leaving HOME through a link.
    pub(super) fn allowed(&mut self, p: &Path) -> bool {
        let real = |p: PathBuf| fs::canonicalize(&p).unwrap_or(p);
        let mut roots = vec![home()];
        roots.extend([config(), data()].into_iter().filter(|d| !d.starts_with(home())));
        let mut ways: Vec<&Path> = p.ancestors().skip(1).filter(|a| roots.iter().any(|r| a.starts_with(r) && a != r)).collect();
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

    pub(super) fn is_ours(&self, rel: &Path, now: &Now) -> bool {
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

    pub(super) fn save_installed(&self) -> Res {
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
        let base = if is_original && there == Now::Missing { original } else { state_dir().join("backups").join(&self.stamp) };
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

    pub(super) fn remove(&mut self, rel: &Path, p: &Path) -> Res {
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

    pub(super) fn install(&mut self, rules: &[Rule]) -> Res {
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
    pub(super) fn tidy(&self, p: &Path) {
        for d in p.ancestors().skip(1) {
            let inside = [config(), data()].iter().any(|b| d.starts_with(b) && d != b);
            if self.dry || !inside || fs::remove_dir(d).is_err() {
                break;
            }
        }
    }

    pub(super) fn update(&mut self, rules: &[Rule]) -> Res {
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

    pub(super) fn report(&self) {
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

/// Files and links under `dir`, without following links.
pub(super) fn find(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Res {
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
        let read = |l: Vec<String>| Skip::parse(&crate::cli::parse(&super::super::INSTALL, l).unwrap()).unwrap();
        let text = read(["--core", "--fontset", "ar"].map(str::to_owned).to_vec()).to_text();
        let again = read(text.lines().map(str::to_owned).collect());
        assert!(again.fish && again.misc && again.fontconfig && !again.quickshell);
        assert_eq!(again.fontset.as_deref(), Some("ar"));
    }
}
