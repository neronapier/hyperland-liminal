//! `install`, `update`, `uninstall` and `doctor`: puts the files of the package in the user's
//! folders and undoes it. Paths are handled relative to the `dots` layout (`.config/foot/foot.ini`),
//! which is also the layout of the backups.
//!
//! State, in ~/.local/state/hyperland-liminal:
//! - `installed`: `<sha256>  <path>` of every file as we left it. A file with another hash is the user's.
//! - `options`: the --skip-* options of the last installation, so that `update` respects them.
//! - `build`: fingerprint of the package those files came from.
//! - `undo`: system changes made, as `key<TAB>command<TAB>arguments…`.
//! - `backups/<date>`: files replaced after the first installation (those go to ~/ii-original-dots-backup).
mod doctor;
mod old;
mod system;
mod tree;

use crate::{
    cli::{self, Args, Command, Opt, flag, opt},
    util::*,
};
use std::{collections::HashSet, fs, path::Path, path::PathBuf};
use system::{execute, read_undo, setups, shown, write_undo};
use tree::*;

const FORCE: Opt = flag(&["-f", "--force"], "no pregunta nada");
const DRY: Opt = flag(&["--dry-run"], "muestra lo que haría, sin cambiar nada");
const FOLLOW: Opt = flag(&["--follow-links"], "escribe también a través de enlaces que salen de tu carpeta personal");

pub const COMMANDS: &[Command] = &[INSTALL, UPDATE, UNINSTALL, DOCTOR];

const INSTALL: Command = Command {
    name: "install",
    about: "Copia la configuración y prepara el sistema; se puede repetir",
    options: &[
        FORCE,
        flag(&["-F", "--firstrun"], "actúa como en la primera instalación"),
        DRY,
        FOLLOW,
        flag(&["--skip-backup"], "no guarda copia de lo que sustituye"),
        flag(&["--skip-allfiles"], "no copia archivos"),
        flag(&["--skip-allsetups"], "no toca grupos, servicios ni ajustes"),
        flag(&["--skip-quickshell"], "no copia la interfaz"),
        flag(&["--skip-hyprland"], "no copia la configuración de Hyprland"),
        flag(&["--skip-hyprland-entry"], "no copia hyprland.lua"),
        flag(&["--skip-fish"], "no copia la configuración de fish"),
        flag(&["--skip-fontconfig"], "no copia la configuración de fuentes"),
        flag(&["--skip-miscconf"], "no copia la configuración de los demás programas"),
        flag(&["--core"], "equivale a --skip-fish --skip-fontconfig --skip-miscconf"),
        opt(&["--fontset"], "<nombre>", "usa otro conjunto de fuentes (ar)"),
    ],
    run: |a| {
        let mut t = start(&a)?;
        t.first |= a.flag("--firstrun");
        t.backup = !a.flag("--skip-backup");
        let _lock = t.lock(false)?;
        install(t, &Skip::parse(&a)?, !a.flag("--skip-allfiles"), !a.flag("--skip-allsetups"))
    },
    ..Command::BASE
};

const UPDATE: Command = Command {
    name: "update",
    about: "Aplica la versión nueva del paquete sin tocar lo que hayas modificado",
    options: &[
        FORCE,
        DRY,
        FOLLOW,
        flag(&["--if-new"], "no hace nada si el paquete es el mismo de la última vez; para el inicio de sesión"),
    ],
    run: |a| {
        if a.flag("--if-new") && (!state_dir().join("installed").is_file() || same_build(&share(), &state_dir())) {
            return Ok(0);
        }
        let _lock = start(&a)?.lock(a.flag("--if-new"))?;
        // Another one may have done it while this one waited for its turn
        if a.flag("--if-new") && same_build(&share(), &state_dir()) {
            return Ok(0);
        }
        update(start(&a)?)
    },
    ..Command::BASE
};

const UNINSTALL: Command = Command {
    name: "uninstall",
    about: "Quita solo los archivos instalados que no hayas modificado",
    options: &[FORCE, flag(&["--restore"], "recupera sin preguntar la copia de seguridad original"), DRY, FOLLOW],
    run: |a| {
        let t = start(&a)?;
        let _lock = t.lock(false)?;
        uninstall(t, a.flag("--restore"))
    },
    ..Command::BASE
};

const DOCTOR: Command = Command {
    name: "doctor",
    about: "Diagnóstico, sin datos privados",
    run: |_| {
        not_root()?;
        doctor::doctor(&Tree::load(false, false)?)
    },
    ..Command::BASE
};

fn not_root() -> Res {
    // SAFETY: geteuid(2) cannot fail.
    if unsafe { libc::geteuid() } == 0 { Err("no lo ejecutes como root ni con sudo".into()) } else { Ok(()) }
}

/// The package brings a fingerprint of its files. Older or newer, a different one means that the user's have to follow:
/// going back to a copy of the system must also bring back its interface.
fn same_build(share: &Path, state: &Path) -> bool {
    let read = |dir: &Path| fs::read_to_string(dir.join("build")).ok();
    read(share).is_none_or(|new| read(state).is_some_and(|old| old == new))
}

/// The interface in use is not the one of the package: it was updated, or the system went back to an earlier copy.
/// It changes the next time that the session starts.
pub fn outdated() -> bool {
    state_dir().join("installed").is_file() && !same_build(&share(), &state_dir())
}

fn save_build() -> Res {
    match fs::read_to_string(share().join("build")) {
        Ok(build) => write(&state_dir().join("build"), build),
        Err(_) => Ok(()),
    }
}

fn start(a: &Args) -> Res<Tree> {
    not_root()?;
    let mut t = Tree::load(a.flag("--dry-run"), a.flag("--force"))?;
    t.follow = a.flag("--follow-links");
    Ok(t)
}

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
            save_build()?;
            if old_venv {
                fs::remove_dir_all(&venv).map_err(|e| fail(&venv, e))?;
            }
            if t.first && !skip.hyprland {
                first_keyboard()?;
            }
            write(&first_run_file(), "")?;
            if !t.blocked.is_empty() {
                code = 1;
            }
        }
    }
    if !t.dry {
        old::advice(&old::old_references());
    }
    if with_setups && !setups(&t, with_files && !skip.misc)? {
        code = 1;
    }
    if !t.dry {
        if with_files && !skip.quickshell {
            first_wallpaper();
        }
        reload();
        println!(
            "\nTerminado. Cierra la sesión y elige «Hyprland» (NO la opción UWSM).\n\
             Ctrl+Super+T cambia el fondo y Super+/ muestra los atajos."
        );
    }
    Ok(code)
}

/// The shell creates its settings when it starts, and would do it at the same time as the wallpaper is saved in them
/// for the first time, losing it. With both ready beforehand, the first session already starts with its background and colours.
fn first_wallpaper() {
    let image = shell_dir().join("assets/images/liminal_wallpaper.jpg");
    if shell_config().exists() || !image.is_file() {
        return;
    }
    let settings = serde_json::json!({ "background": { "wallpaperPath": image } });
    let done = write_json(&shell_config(), &settings).and_then(|()| {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new(me);
        cmd.arg("wallpaper").arg(&image).stdin(std::process::Stdio::null());
        let done = run_for(std::time::Duration::from_secs(120), &mut cmd)?;
        if done.status.success() { Ok(()) } else { Err(format!("liminal wallpaper: {}", done.status)) }
    });
    if let Err(e) = done {
        println!("Aviso: no se han podido preparar los colores del fondo: {e}");
    }
}

/// The keyboard chosen for the system: a password may not be typed with another one.
fn first_keyboard() -> Res {
    let file = config().join("hypr/custom/general.lua");
    let system = fs::read_to_string("/etc/vconsole.conf").unwrap_or_default();
    match (fs::read_to_string(&file), keyboard(&system)) {
        (Ok(old), Some(lua)) if !old.contains("kb_layout") => write(&file, format!("{old}\n{lua}")),
        _ => Ok(()),
    }
}

/// `None` if it is the default one, or if nobody has chosen any.
fn keyboard(vconsole: &str) -> Option<String> {
    let value = |key: &str| {
        let v = vconsole.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=')).unwrap_or_default();
        v.trim().trim_matches(['"', '\'']).to_owned()
    };
    let v = ["XKBMODEL", "XKBLAYOUT", "XKBVARIANT", "XKBOPTIONS"].map(value);
    let [model, layout, variant, options] = &v;
    let odd = v.iter().any(|v| v.contains(|c: char| !c.is_ascii_alphanumeric() && !"_-,:+()".contains(c)));
    let default = layout == "us" && variant.is_empty() && options.is_empty() && ["", "pc105"].contains(&&**model);
    (!layout.is_empty() && !odd && !default).then(|| {
        format!(
            "hl.config({{ input = {{ kb_model = \"{model}\", kb_layout = \"{layout}\", kb_variant = \"{variant}\", kb_options = \"{options}\" }} }})\n"
        )
    })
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
    let skip = Skip::parse(&cli::parse(&INSTALL, saved.lines().map(str::to_owned).collect())?)?;
    let rules = rules(&share(), &skip)?;
    t.update(&rules)?;
    if !t.dry && !skip.hyprland {
        safer_lock(&config().join("hypr/hypridle.conf"))?;
    }
    if t.dry {
        list("Nuevos:", &t.written);
        list("Sustituidos:", &t.replaced);
        list("Retirados:", &t.removed);
    } else {
        t.save_installed()?;
        save_build()?;
        reload();
    }
    t.report();
    old::advice(&old::old_references());
    Ok(if t.blocked.is_empty() { 0 } else { 1 })
}

/// The old order to lock did not check that the screen ended up locked. In a file that the user has changed, only that line
/// is renewed, and only if it is still the one that came with it.
fn safer_lock(file: &Path) -> Res {
    const OLD: &str =
        "$lock_cmd = hyprctl dispatch 'hl.dsp.global(\"quickshell:lock\")' & pidof qs quickshell hyprlock || hyprlock";
    let Ok(text) = fs::read_to_string(file) else { return Ok(()) };
    if file.is_symlink() || !text.lines().any(|l| l == OLD) {
        return Ok(());
    }
    println!("La orden de bloqueo de {} se ha cambiado por la nueva; el resto sigue igual.", file.display());
    let new: Vec<&str> = text.split('\n').map(|l| if l == OLD { "$lock_cmd = liminal lock now" } else { l }).collect();
    write(file, new.join("\n"))
}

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
        done.extend(["installed", "options", "build", "lock"].map(|f| state_dir().join(f)));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_order_to_lock_is_renewed() {
        let dir = std::env::temp_dir().join(format!("liminal-lock-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("hypridle.conf");
        let old = "$lock_cmd = hyprctl dispatch 'hl.dsp.global(\"quickshell:lock\")' & pidof qs quickshell hyprlock || hyprlock";
        for (before, after) in [
            (format!("{old}\n# mine\n  timeout = 42"), "$lock_cmd = liminal lock now\n# mine\n  timeout = 42".to_owned()),
            ("$lock_cmd = swaylock\n".into(), "$lock_cmd = swaylock\n".into()),
            (format!("# {old}\n"), format!("# {old}\n")),
        ] {
            fs::write(&f, before).unwrap();
            safer_lock(&f).unwrap();
            assert_eq!(fs::read_to_string(&f).unwrap(), after);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn follows_the_package_in_both_directions() {
        let base = std::env::temp_dir().join(format!("liminal-build-{}", std::process::id()));
        let (share, state) = (base.join("share"), base.join("state"));
        for d in [&share, &state] {
            fs::create_dir_all(d).unwrap();
        }
        assert!(same_build(&share, &state), "a package without a fingerprint changes nothing");
        fs::write(share.join("build"), "b\n").unwrap();
        assert!(!same_build(&share, &state), "installed before there were fingerprints");
        for (old, same) in [("a\n", false), ("b\n", true), ("c\n", false)] {
            fs::write(state.join("build"), old).unwrap();
            assert_eq!(same_build(&share, &state), same);
        }
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn system_keyboard() {
        let lua = keyboard("KEYMAP=la-latin1\nXKBMODEL=pc105\nXKBLAYOUT=\"latam\"\n").unwrap();
        assert!(lua.contains(r#"kb_layout = "latam", kb_variant = "", kb_options = "" }"#));
        assert!(keyboard("XKBLAYOUT=us,ru\nXKBVARIANT=,\nXKBOPTIONS=grp:alt_shift_toggle\n").is_some());
        for none in ["", "KEYMAP=es\n", "XKBMODEL=pc105\nXKBLAYOUT=us\n", "XKBLAYOUT=es\"x\\y\n"] {
            assert_eq!(keyboard(none), None);
        }
    }
}
