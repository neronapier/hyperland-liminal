// Escribe los avisos de las bibliotecas de Rust que lleva un programa: la lista, con su licencia, y los textos que trae cada una.
// Lo usan los PKGBUILD después de compilar, para que siempre correspondan al Cargo.lock del que sale el paquete:
//   rustc --edition 2024 -o avisos avisos.rs && cd <carpeta del programa> && avisos <paquete de cargo>
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const APACHE: &str = include_str!("../licenses/Apache-2.0.txt");
const NAMES: [&str; 6] = ["license", "licence", "copying", "copyright", "unlicense", "notice"];
/// Publicadas sin el texto; es el de la otra biblioteca del mismo repositorio.
const SIBLINGS: [(&str, &str); 1] = [("alloc-stdlib", "alloc-no-stdlib")];

struct Crate {
    name: String,
    version: String,
    license: String,
}

fn main() -> ExitCode {
    let Some(package) = env::args().nth(1) else {
        eprintln!("uso: avisos <paquete de cargo>");
        return ExitCode::FAILURE;
    };
    match notices(&package) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("avisos: {e}");
            ExitCode::FAILURE
        }
    }
}

fn notices(package: &str) -> Result<String, String> {
    let tree = Command::new("cargo")
        .args(["tree", "--locked", "--offline", "-e", "normal", "--prefix", "none", "-f", "{p}|{l}"])
        .args(["--target", "x86_64-unknown-linux-gnu", "-p", package])
        .output()
        .map_err(|e| format!("no se pudo ejecutar cargo: {e}"))?;
    if !tree.status.success() {
        return Err(String::from_utf8_lossy(&tree.stderr).into_owned());
    }
    let crates = parse(&String::from_utf8_lossy(&tree.stdout));
    let sources = sources()?;

    // El mismo texto, una sola vez, con todas las bibliotecas que lo usan.
    let mut texts: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for c in &crates {
        let id = format!("{} {}", c.name, c.version);
        for text in texts_of(c, &crates, &sources)? {
            let key = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let users = &mut texts.entry(key).or_insert((text, Vec::new())).1;
            if !users.contains(&id) {
                users.push(id.clone());
            }
        }
    }

    let title = format!("Bibliotecas de Rust enlazadas en `{package}`");
    let mut out = format!("{title}\n{}\n\n", "=".repeat(title.chars().count()));
    out += &format!(
        "{} paquetes de crates.io, según Cargo.lock, para x86_64-unknown-linux-gnu. Incluye las macros, que solo se usan\n\
         al compilar. Donde hay varias licencias unidas por OR se puede elegir una. El código fuente de cada una está en\n\
         https://crates.io/crates/<nombre>/<versión>. Los textos van después de la lista.\n\n",
        crates.len()
    );
    for c in &crates {
        out += &format!("{:<32} {}\n", format!("{} {}", c.name, c.version), c.license);
    }
    for (text, users) in texts.values() {
        out += &format!("\n{}\n{}\n{}\n\n{}\n", "=".repeat(78), users.join(", "), "-".repeat(78), text.trim_end());
    }
    Ok(out)
}

/// Las de crates.io: las nuestras llevan su ruta entre paréntesis.
fn parse(tree: &str) -> Vec<Crate> {
    let mut lines: Vec<&str> = tree.lines().map(|l| l.trim_end_matches(" (*)")).filter(|l| !l.contains("(/")).collect();
    lines.sort_unstable();
    lines.dedup();
    let crates = lines.into_iter().filter_map(|line| {
        let (package, license) = line.split_once('|')?;
        let mut words = package.split(' ');
        let name = words.next()?.to_owned();
        let version = words.next()?.strip_prefix('v')?.to_owned();
        Some(Crate { name, version, license: license.to_owned() })
    });
    crates.collect()
}

fn sources() -> Result<Vec<PathBuf>, String> {
    let home = env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".cargo")));
    let dir = home.ok_or("falta HOME")?.join("registry/src");
    let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(entries.flatten().map(|e| e.path()).collect())
}

fn texts_of(c: &Crate, all: &[Crate], sources: &[PathBuf]) -> Result<Vec<String>, String> {
    let folder = |name: &str, version: &str| sources.iter().map(|s| s.join(format!("{name}-{version}"))).find(|p| p.is_dir());
    let own = folder(&c.name, &c.version).ok_or(format!("falta el código de {} {}", c.name, c.version))?;
    let mut found = Vec::new();
    collect(&own, 0, &mut found)?;
    if found.is_empty()
        && let Some((_, sibling)) = SIBLINGS.iter().find(|(name, _)| *name == c.name)
        && let Some(s) = all.iter().find(|s| s.name == *sibling)
        && let Some(dir) = folder(&s.name, &s.version)
    {
        collect(&dir, 0, &mut found)?;
    }
    if found.is_empty() {
        // Sin texto propio y con varias licencias, elegimos la Apache-2.0, que no pide un aviso con el nombre del autor.
        let choices: Vec<&str> = c.license.split(" OR ").flat_map(|l| l.split('/')).collect();
        if c.license.contains(" AND ") || !choices.contains(&"Apache-2.0") {
            return Err(format!("{} {} ({}) no trae su licencia: hay que añadirla a mano", c.name, c.version, c.license));
        }
        found.push(APACHE.to_owned());
    }
    Ok(found)
}

fn collect(dir: &Path, depth: usize, found: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if path.is_dir() {
            if depth < 4 {
                collect(&path, depth + 1, found)?;
            }
        } else if NAMES.iter().any(|n| name.starts_with(n)) && !name.ends_with(".rs") {
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            found.push(String::from_utf8_lossy(&bytes).replace('\r', ""));
        }
    }
    Ok(())
}
