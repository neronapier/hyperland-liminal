//! Tests of the interface. `rust/README.md` explains how to run them.
mod access;
mod consent;
mod hyprland;
mod installer;
mod languages;
mod lint;
mod pictures;
mod soak;
mod stage;
mod texts;
mod windows;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

pub type Res<T = ()> = Result<T, String>;

const HELP: &str = "pruebas <orden> [opciones]

  textos                    Textos de la interfaz sin traducir en es_MX o en_US
  analisis [--aceptar]      qmllint; falla con lo que no esté en base/qmllint.txt
  ventanas [nombre…]        Abre cada ventana, en claro y oscuro, en español e inglés
  imagenes [--aceptar]      Compara unas pantallas con las de imagenes/
  idiomas [--aceptar] [combinación…]
                            Textos cortados o encimados en hebreo y alemán a 1366×768; falla con lo que no esté en
                            base/idiomas.txt. Con combinaciones (ii-claro-es_MX-1600x900) solo hace las capturas
  uso <minutos> [archivo]   Abre y cierra todo sin parar y anota la memoria

--aceptar da por bueno lo que hay ahora. Las cuatro últimas necesitan un contenedor o una máquina virtual.";

pub fn repo() -> PathBuf {
    let root = env::var_os("UMBRA_REPO").map(PathBuf::from);
    root.unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap_or(Path::new("/")).into())
}
pub fn shell() -> PathBuf {
    repo().join("dots/.config/quickshell/ii")
}
/// What belongs to these tests: the baseline, the reference pictures and the sample data.
pub fn own(what: &str) -> PathBuf {
    repo().join("pruebas").join(what)
}
/// What a run leaves behind to be looked at.
pub fn left(what: &str) -> PathBuf {
    let dir = env::var_os("UMBRA_SALIDA").map_or_else(|| own("salida"), PathBuf::from);
    let _ = fs::create_dir_all(&dir);
    dir.join(what)
}
pub fn read(p: &Path) -> Res<String> {
    fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}
pub fn write(p: &Path, text: impl AsRef<[u8]>) -> Res {
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(p, text).map_err(|e| format!("{}: {e}", p.display()))
}
/// Every file below `dir` with that ending, in order.
pub fn files(dir: &Path, ending: &str) -> Vec<PathBuf> {
    let mut all = vec![];
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            all.extend(files(&p, ending));
        } else if p.to_string_lossy().ends_with(ending) {
            all.push(p);
        }
    }
    all.sort();
    all
}

fn run(args: &[String]) -> Res<bool> {
    let accept = args.iter().any(|a| a == "--aceptar");
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).filter(|a| *a != "--aceptar").collect();
    match args.first().map(String::as_str) {
        Some("textos") => texts::check(),
        Some("analisis") => lint::check(accept),
        Some("ventanas") => windows::check(&rest),
        Some("imagenes") => pictures::check(accept),
        Some("idiomas") => languages::check(accept, &rest),
        Some("uso") => soak::run(&rest),
        _ => Err(HELP.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    // The installer calls `sudo -n liminal-setup …`: here that name leads to this program.
    if args[0].ends_with("sudo") {
        return installer::pretend(&args[1..]);
    }
    match run(&args[1..]) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
