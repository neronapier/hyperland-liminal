//! Programs: searching, installing, removing and updating them, and going back if something fails.
//! What the window reads and the format of the events is explained in the README.
mod catalog;
pub mod copies;
mod kernel;
pub mod menu;
mod pacman;
mod root;

pub use kernel::LENT;

use crate::{
    cli::{Command, Opt, flag, opt},
    util::*,
};
use catalog::{CATEGORIES, Catalog, Entry};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process,
    time::{Duration, Instant},
};

/// Lost when the computer is turned off: the operation in progress and the list of copies.
const RUN: &str = "/run/liminal/apps";
/// Part of the system, so it goes back with it.
const STATE: &str = "/var/lib/liminal";

const LANG: Opt = opt(&["--lang"], "<es|en>", "idioma de los nombres y las descripciones");
const INSTALL: &[Opt] = &[
    flag(&["--update"], "actualiza también el sistema, si lo instalado es antiguo"),
    flag(&["--multilib"], "activa antes el repositorio de 32 bits (Steam); incluye --update"),
    flag(&["--no-copy"], "sin copia para volver atrás"),
];
const UPDATE: &[Opt] = &[flag(&["--no-copy"], "sin copia para volver atrás")];

pub const COMMANDS: &[Command] = &[
    Command {
        name: "apps open",
        args: "[página]",
        about: "Abre la ventana: explore, installed, updates, copies, category/<una> o package/<paquete>",
        needs: &["qs"],
        notify: true,
        run: |a| super::launch::window("programas.qml", "programs", "LIMINAL_APPS_PAGE", a.arg(0).unwrap_or_default()),
        ..Command::BASE
    },
    Command {
        name: "apps exists",
        args: "<programa>",
        about: "Si se puede ejecutar escribiendo ese nombre; responde con el código de salida",
        run: |a| Ok(i32::from(which(&a.rest[0]).is_none())),
        ..Command::BASE
    },
    Command {
        name: "apps explore",
        about: "Programas destacados y categorías, en JSON",
        options: &[LANG],
        run: |a| explore(&lang(&a)),
        ..Command::BASE
    },
    Command {
        name: "apps search",
        args: "[texto...]",
        about: "Busca programas y paquetes, en JSON",
        options: &[
            LANG,
            opt(&["--category"], "<categoría>", "todos los de una categoría"),
            opt(&["--limit"], "<n>", "cuántos como mucho (60)"),
        ],
        run: |a| search(&a.rest.join(" "), a.value("--category"), a.number("--limit", 60)?, &lang(&a)),
        ..Command::BASE
    },
    Command {
        name: "apps show",
        args: "<paquete>",
        about: "Ficha de un programa, en JSON",
        options: &[LANG, opt(&["--id"], "<id>", "cuál, si el paquete trae varios")],
        run: |a| show(&a.rest[0], a.value("--id"), &lang(&a)),
        ..Command::BASE
    },
    Command {
        name: "apps installed",
        about: "Programas instalados, en JSON",
        options: &[LANG, flag(&["--all"], "también los paquetes sin ventana")],
        run: |a| installed(a.flag("--all"), &lang(&a)),
        ..Command::BASE
    },
    Command {
        name: "apps updates",
        about: "Actualizaciones pendientes, en JSON",
        options: &[LANG, flag(&["--cached"], "sin volver a preguntar a los repositorios")],
        needs: &["unshare", "pacman"],
        run: |a| updates(a.flag("--cached"), &lang(&a)),
        ..Command::BASE
    },
    Command {
        name: "apps plan",
        args: "<install|remove> <paquete...>",
        about: "Qué cambiaría al instalar o quitar, en JSON",
        run: |a| plan(&a.rest[0], &a.rest[1..]),
        ..Command::BASE
    },
    Command {
        name: "apps status",
        about: "Copias, operaciones a medias y si conviene reiniciar, en JSON",
        run: |_| status(),
        ..Command::BASE
    },
    Command {
        name: "apps install",
        args: "<paquete...>",
        about: "Instala, pidiendo permiso; un suceso JSON por línea",
        options: INSTALL,
        needs: &["pkexec"],
        run: |a| change("install-packages", &a),
        ..Command::BASE
    },
    Command {
        name: "apps remove",
        args: "<paquete...>",
        about: "Quita programas y lo que solo usaban ellos",
        options: UPDATE,
        run: |a| change("remove-packages", &a),
        ..Command::BASE
    },
    Command {
        name: "apps update",
        about: "Actualiza todo el sistema",
        options: UPDATE,
        run: |a| change("update-system", &a),
        ..Command::BASE
    },
    Command {
        name: "apps repair",
        about: "Termina una operación que se cortó a medias",
        options: UPDATE,
        run: |a| change("repair-system", &a),
        ..Command::BASE
    },
    Command {
        name: "apps restore",
        args: "<copia>",
        about: "Vuelve a una copia del sistema",
        run: |a| change("restore-copy", &a),
        ..Command::BASE
    },
    Command {
        name: "apps forget",
        args: "<copia>",
        about: "Borra una copia del sistema",
        run: |a| change("forget-copy", &a),
        ..Command::BASE
    },
    Command { name: "apps watch", about: "Sigue la operación en marcha", run: |_| follow(), ..Command::BASE },
    Command {
        name: "apps cancel",
        about: "Cancela la operación en marcha, si aún está descargando",
        run: |_| send("cancel"),
        ..Command::BASE
    },
    Command {
        name: "apps answer",
        args: "<pregunta> <opción>",
        about: "Responde a una pregunta de la operación en marcha",
        run: |a| match (a.rest[0].parse::<u32>(), a.rest[1].parse::<u32>()) {
            (Ok(q), Ok(n)) => send(&format!("answer {q} {n}")),
            _ => Err("la pregunta y la opción son números".into()),
        },
        ..Command::BASE
    },
    Command {
        name: "apps notice",
        about: "Avisa si se ha arrancado una copia, si algo quedó a medias o, una vez por semana, si hay actualizaciones",
        needs: &["notify-send"],
        run: |_| notice(),
        ..Command::BASE
    },
    Command {
        name: "apps guard",
        about: "Falla y avisa si apagar o suspender ahora dejaría a medias el sistema o el firmware",
        run: |_| Ok(i32::from(!safe())),
        ..Command::BASE
    },
    Command {
        name: "root-copies",
        about: "Pone al día la lista de copias (lo hace un servicio)",
        run: |_| root::refresh(),
        ..Command::BASE
    },
    Command {
        name: "root-kernel",
        args: "<packages|begin|end|modules|prove|menu|loader> [de] [a]",
        about: "Conserva el núcleo anterior mientras cambia (lo hacen pacman y un servicio)",
        run: |a| kernel::command(&a),
        ..Command::BASE
    },
    Command {
        name: "root-work",
        args: "<operación> [qué...]",
        about: "Hace el trabajo de las anteriores (lo hace un servicio)",
        options: INSTALL,
        run: |a| root::work(&a),
        ..Command::BASE
    },
];

fn lang(a: &crate::cli::Args) -> String {
    a.value("--lang").map_or_else(language, str::to_owned).to_lowercase()
}

/// The one chosen for the desktop, which may not be the one of the system.
pub fn language() -> String {
    let chosen = setting_str("language.ui");
    if chosen.is_empty() || chosen == "auto" { std::env::var("LANG").unwrap_or_default() } else { chosen }
}

fn print(v: &Value) -> Res<i32> {
    println!("{v}");
    Ok(0)
}

fn list(entries: &[&Entry]) -> Vec<Value> {
    let versions = pacman::versions();
    entries.iter().map(|e| e.json(&versions)).collect()
}

fn explore(lang: &str) -> Res<i32> {
    let c = Catalog::open(lang)?;
    let count = |k: &str| c.entries.iter().filter(|e| e.category == k).count();
    let categories: Vec<Value> =
        CATEGORIES.iter().map(|k| json!({ "key": k, "count": count(k) })).filter(|v| v["count"] != 0).collect();
    print(&json!({ "categories": categories, "featured": list(&c.featured()), "packages": c.entries.len() }))
}

fn search(text: &str, category: Option<&str>, limit: usize, lang: &str) -> Res<i32> {
    let c = Catalog::open(lang)?;
    let found = category.map_or_else(|| c.search(text, limit), |k| c.in_category(k));
    print(&json!({ "text": text, "items": list(&found) }))
}

fn show(package: &str, id: Option<&str>, lang: &str) -> Res<i32> {
    let c = Catalog::open(lang)?;
    let entry = c.entries.iter().find(|e| e.package == package && id.is_none_or(|i| i.is_empty() || e.id == i));
    let entry = entry.ok_or_else(|| format!("no existe el paquete {package}"))?;
    let versions = pacman::versions();
    let mut v = entry.json(&versions);
    if !versions.contains_key(package) {
        // With the components that it needs and are not there yet.
        let by = c.by_package();
        let needed = pacman::targets(&pacman::database(), "-S", &[package.to_owned()]).unwrap_or_default();
        let new: Vec<_> =
            needed.iter().filter(|t| !versions.contains_key(&t.name)).filter_map(|t| by.get(t.name.as_str())).collect();
        if !new.is_empty() {
            v["download"] = new.iter().map(|e| e.download).sum::<u64>().into();
            v["size"] = new.iter().map(|e| e.size).sum::<u64>().into();
        }
    }
    if let (Some(v), Value::Object(more)) = (v.as_object_mut(), c.details(&entry.id)) {
        v.extend(more);
    }
    v["vital"] = root::vital(package).into();
    // The same package may bring several programs: installing or removing one does it with all of them.
    let same = c.entries.iter().filter(|e| e.package == package && e.id != entry.id && !e.id.is_empty());
    v["with"] = same.map(|e| e.name.clone()).collect();
    print(&v)
}

fn installed(all: bool, lang: &str) -> Res<i32> {
    let c = Catalog::open(lang)?;
    let by = c.by_package();
    let mut items = vec![];
    for p in pacman::installed()? {
        let entry = by.get(p.name.as_str()).filter(|e| !e.id.is_empty());
        if entry.is_none() && !all {
            continue;
        }
        items.push(json!({
            "package": p.name, "id": entry.map_or("", |e| &e.id), "name": entry.map_or(&p.name, |e| &e.name),
            "summary": entry.map_or(&p.summary, |e| &e.summary), "icon": entry.map_or("", |e| &e.icon),
            "installed": p.version, "size": p.size, "explicit": p.explicit, "vital": root::vital(&p.name), "required": p.required.len(),
        }));
    }
    items.sort_by_cached_key(|i| catalog::plain(i["name"].as_str().unwrap_or_default()));
    print(&json!({ "items": items }))
}

fn updates(cached: bool, lang: &str) -> Res<i32> {
    let mut error = String::new();
    if !cached || pacman::age().is_none() {
        // Without connection, what was known is still shown.
        error = pacman::refresh().err().unwrap_or_default();
    }
    let db = pacman::database();
    let targets = if pacman::age().is_some() { pacman::targets(&db, "-Su", &[])? } else { vec![] };
    let c = Catalog::open(lang)?;
    let (by, versions) = (c.by_package(), pacman::versions());
    let old: HashMap<String, u64> =
        if targets.is_empty() { HashMap::new() } else { pacman::installed()?.into_iter().map(|p| (p.name, p.size)).collect() };
    let (mut download, mut change) = (0, 0i64);
    let mut items = vec![];
    for t in &targets {
        let e = by.get(t.name.as_str());
        let size = e.map_or(0, |e| e.size);
        download += t.download;
        change += size as i64 - old.get(&t.name).copied().unwrap_or(0) as i64;
        items.push(json!({
            "package": t.name, "name": e.map_or(&t.name, |e| &e.name), "summary": e.map_or("", |e| &e.summary),
            "icon": e.map_or("", |e| &e.icon), "id": e.map_or("", |e| &e.id), "old": versions.get(&t.name).cloned().unwrap_or_default(), "new": t.version,
            "download": t.download, "size": size, "repo": t.repo,
        }));
    }
    items.sort_by_cached_key(|i| (i["id"] == "", catalog::plain(i["name"].as_str().unwrap_or_default())));
    let names: Vec<String> = targets.into_iter().map(|t| t.name).collect();
    print(&json!({
        "items": items, "count": names.len(), "download": download, "change": change, "reboot": root::reboot(&names),
        "age": pacman::age(), "error": error, "ours": pacman::ours(),
    }))
}

fn plan(what: &str, packages: &[String]) -> Res<i32> {
    if let Some(bad) = packages.iter().find(|p| !pacman::valid(p)) {
        return Err(format!("nombre de paquete no válido: {bad:?}"));
    }
    let versions = pacman::versions();
    let system = Path::new(pacman::SYSTEM);
    if what == "remove" {
        let packages = &pacman::without_languages(packages);
        return print(&match root::removal(packages) {
            Ok(list) => {
                let sizes: u64 = pacman::installed()?.iter().filter(|p| list.contains(&p.name)).map(|p| p.size).sum();
                let vital = list.iter().find(|p| root::vital(p));
                json!({ "removed": list, "size": sizes, "vital": vital })
            }
            Err(e) => {
                // `:: removing gtk3 breaks dependency 'gtk3' required by firefox`
                let by: HashSet<&str> = e.lines().filter_map(|l| Some(l.split_once(" required by ")?.1.trim())).collect();
                json!({ "error": e, "required": by })
            }
        });
    }
    if what != "install" {
        return Err("solo se puede planear «install» o «remove»".into());
    }
    let packages = &pacman::with_languages(packages, &language());
    let own = pacman::own_database();
    let fresh = pacman::age().is_some();
    let now = pacman::targets(system, "-S", packages);
    let new = fresh.then(|| pacman::targets(&own, "-S", packages));
    // If the servers already have other versions, the ones that the system knows may no longer be there.
    let update = match (&now, &new) {
        (Ok(a), Some(Ok(b))) => a != b,
        // The new version may need others that are also new.
        (Err(_), _) | (_, Some(Err(_))) => true,
        _ => false,
    };
    let list = if update && fresh { pacman::targets(&own, "-Su", packages)? } else { now? };
    let sizes = pacman::repositories(if update { &own } else { system })?;
    let size = |n: &str| sizes.get(n).map_or(0, |e| e.size);
    let added: Vec<&str> = list.iter().map(|t| t.name.as_str()).filter(|n| !versions.contains_key(*n)).collect();
    print(&json!({
        "update": update, "download": list.iter().map(|t| t.download).sum::<u64>(), "size": added.iter().map(|n| size(n)).sum::<u64>(),
        "added": added, "updated": list.len() - added.len(),
    }))
}

fn status() -> Res<i32> {
    let place = copies::place();
    let known: Value =
        fs::read(Path::new(RUN).join("copies.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    let list = |v: &str| fs::read_to_string(Path::new(RUN).join(v)).unwrap_or_default();
    let busy = root::busy();
    // What pacman has left next to a file that someone had changed.
    let mut pacnew = vec![];
    leftovers(Path::new("/etc"), &mut pacnew);
    print(&json!({
        "supported": place.is_ok(), "filesystem": place.err().unwrap_or_else(|| "btrfs".into()),
        "copies": known["copies"].as_array().cloned().unwrap_or_default(), "session": super::install::outdated(), "limit": known["limit"].as_u64().unwrap_or(0),
        "elsewhere": copies::elsewhere().unwrap_or_default(), "running": copies::running().unwrap_or_default(),
        "busy": busy, "mine": fs::File::open(root::events_file()).is_ok(), "pending": if busy { None } else { root::pending().or_else(|| known.get("cut").filter(|c| c.is_object()).cloned()) },
        "reboot": list("reboot").split_whitespace().collect::<Vec<_>>(), "pacnew": pacnew,
        "firmware": super::system::firmware::known(),
    }))
}

fn leftovers(dir: &Path, to: &mut Vec<String>) {
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = f.file_type() else { continue };
        let path = f.path();
        if kind.is_dir() {
            leftovers(&path, to);
        } else if path.extension().is_some_and(|e| e == "pacnew") {
            to.push(path.display().to_string());
        }
    }
}

/// Whether programs are being installed or removed.
pub fn busy() -> bool {
    root::busy()
}

const ADMIN: &str = "/usr/lib/liminal/liminal-admin";
/// What it answers when there is already another operation.
const RUNNING: i32 = 3;

fn say_error(code: &str, text: &str) -> Res<i32> {
    println!("{}", json!({ "error": text, "code": code, "copy": "" }));
    Ok(1)
}

/// Asks for permission, starts the operation and tells how it goes until it ends.
fn change(command: &'static str, a: &crate::cli::Args) -> Res<i32> {
    // The same checks as with permissions, before asking for the password in vain.
    let bad = |p: &&String| !pacman::valid(p);
    if let Some(p) = a.rest.iter().find(bad) {
        return say_error("missing", &format!("nombre no válido: {p:?}"));
    }
    if root::busy() {
        return say_error("running", "ya hay otra operación en marcha");
    }
    if command == "install-packages" && a.rest.iter().any(|p| p == "steam") {
        super::system::steam_language();
    }
    let packages = match command {
        "install-packages" => pacman::with_languages(&a.rest, &language()),
        "remove-packages" => pacman::without_languages(&a.rest),
        _ => a.rest.clone(),
    };
    let mut c = process::Command::new("pkexec");
    c.args([ADMIN, command]);
    for o in ["--update", "--multilib", "--no-copy"] {
        if a.has(o) && (a.flag(o) || (o == "--update" && a.flag("--multilib"))) {
            c.arg(o);
        }
    }
    c.arg("--").args(&packages).stdin(process::Stdio::null()).stdout(process::Stdio::null()).stderr(process::Stdio::piped());
    // Without a limit: it waits for the password.
    let done = c.output().map_err(|e| format!("pkexec: {e}"))?;
    match done.status.code() {
        Some(0) => follow(),
        Some(RUNNING) => say_error("running", "ya hay otra operación en marcha"),
        Some(126) => say_error("dismissed", "no se ha dado permiso").map(|_| 126),
        Some(127) => say_error("denied", "no se ha podido pedir permiso").map(|_| 126),
        _ => say_error("other", String::from_utf8_lossy(&done.stderr).trim().trim_start_matches("liminal-admin: ")),
    }
}

/// Whether the kernel that is running is one that the user has added, such as the one with long support.
pub fn other_kernel() -> bool {
    kernel::running().is_some_and(|k| k != "linux")
}

/// Those that the user has added, with their version.
pub fn other_kernels() -> Vec<(String, String)> {
    kernel::extras(Path::new("/")).into_iter().map(|e| (e.package, e.version)).collect()
}

/// Repeats the events from the beginning, so a window that has just opened knows everything.
fn follow() -> Res<i32> {
    let path = root::events_file();
    let file = match fs::File::open(&path) {
        Ok(f) => f,
        // It belongs to another user.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return say_error("running", "la ha empezado otro usuario"),
        Err(_) => return Ok(0),
    };
    let mut from = BufReader::new(file);
    let mut line = String::new();
    let mut asked = Instant::now();
    let mut gone = false;
    loop {
        if from.read_line(&mut line).map_err(|e| fail(&path, e))? > 0 && line.ends_with('\n') {
            print!("{line}");
            std::io::stdout().flush().map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_str(&line).unwrap_or_default();
            if v["done"] == true {
                return Ok(0);
            }
            if v["error"].is_string() {
                return Ok(1);
            }
            line.clear();
            continue;
        }
        if gone {
            return say_error("interrupted", "la operación se ha cortado");
        }
        // It may write the last line and end between two readings, so there is one more after seeing it closed.
        if asked.elapsed() > Duration::from_secs(1) {
            gone = !root::busy();
            asked = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// Whether it is safe to turn off or suspend. If not, it says why: the system refuses by itself, but without saying
/// it anywhere that the user sees.
pub fn safe() -> bool {
    let firmware = super::system::firmware::writing();
    if !firmware && !root::delicate() {
        return true;
    }
    let (title, text) = if firmware {
        (
            &*tr("Firmware is being updated"),
            &*tr("Turning off or suspending now could leave a device useless. Try again when it ends."),
        )
    } else if spanish() {
        ("Se están instalando programas", "Apagar o suspender ahora podría dejar el sistema a medias. Inténtalo cuando termine.")
    } else {
        (
            "Programs are being installed",
            "Turning off or suspending now could leave the system half changed. Try again when it ends.",
        )
    };
    detach("notify-send", &["-u", "critical", "-i", "umbra", "-a", "Umbra", title, text]);
    false
}

fn spanish() -> bool {
    language().starts_with("es")
}

/// At the start of the session and after looking for updates. It waits for the answer to the notification.
fn notice() -> Res<i32> {
    const WEEK: Duration = Duration::from_secs(7 * 86400);
    let es = spanish();
    let say = |s: &str, e: &str| if es { s.to_owned() } else { e.to_owned() };
    let known: Value =
        fs::read(Path::new(RUN).join("copies.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    let cut = !root::busy() && (known["cut"].is_object() || root::pending().is_some());
    let copy = copies::elsewhere() == Some("copy");
    let stamp = cache().join("liminal/apps/noticed");
    let (page, urgency, title, text) = if copy && cut {
        let text = say(
            "El equipo se apagó mientras se cambiaban programas. Ha arrancado con la copia de justo antes, que está bien.",
            "The computer went off while programs were being changed. It has started from the copy made just before, which is fine.",
        );
        ("copies", "critical", say("El último cambio se cortó", "The last change was cut"), text)
    } else if cut {
        // Without Btrfs there are no copies, and nowhere to go back to.
        let before = root::pending().or_else(|| known.get("cut").cloned()).unwrap_or_default()["copy"].clone();
        let text = if known["copies"].as_array().is_some_and(|all| all.iter().any(|c| c["id"].is_string() && c["id"] == before)) {
            say("Termínalo o vuelve a como estaba antes.", "Finish it, or go back to how it was before.")
        } else {
            say("Ábrelo para terminarlo.", "Open it to finish it.")
        };
        (
            "copies",
            "critical",
            say("El último cambio de programas quedó a medias", "The last change of programs was cut halfway"),
            text,
        )
    } else if copy {
        let text = say(
            "Al reiniciar se usará el de siempre, salvo que te quedes con esta copia.",
            "The usual one comes back when you restart, unless you stay with this copy.",
        );
        (
            "copies",
            "normal",
            say("Estás usando una copia anterior del sistema", "You are using an earlier copy of the system"),
            text,
        )
    } else {
        let recent = fs::metadata(&stamp).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < WEEK));
        if recent || pacman::age().is_none() {
            return Ok(0);
        }
        let n = pacman::targets(&pacman::database(), "-Su", &[])?.len();
        if n == 0 {
            return Ok(0);
        }
        write(&stamp, "")?;
        let title = match n {
            1 => say("Hay 1 actualización", "There is 1 update"),
            _ => say(&format!("Hay {n} actualizaciones"), &format!("There are {n} updates")),
        };
        let text = match n {
            1 => say("Puedes instalarla cuando te venga bien.", "You can install it when it suits you."),
            _ => say("Puedes instalarlas cuando te venga bien.", "You can install them when it suits you."),
        };
        ("updates", "normal", title, text)
    };
    let mut c = process::Command::new("notify-send");
    let open = format!("--action=open={}", say("Abrir", "Open"));
    c.args(["-u", urgency, "-i", "liminal-programas", "-a", &say("Programas", "Programs"), &open]);
    if page == "copies" {
        // It speaks of this start: after another one it would be a lie.
        c.arg("--hint=boolean:x-liminal-now:true");
    }
    c.args([&title, &text]);
    let answer = run_for(Duration::from_secs(3600), c.stdout(process::Stdio::piped()).stdin(process::Stdio::null()))?;
    if String::from_utf8_lossy(&answer.stdout).trim() == "open" {
        return super::launch::window("programas.qml", "programs", "LIMINAL_APPS_PAGE", page);
    }
    Ok(0)
}

fn send(what: &str) -> Res<i32> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = root::control_file();
    // If nobody is reading, opening it fails instead of waiting.
    let f = fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&path);
    f.and_then(|mut f| f.write_all(format!("{what}\n").as_bytes())).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "la ha empezado otro usuario",
        _ => "no hay ninguna operación en marcha",
    })?;
    Ok(0)
}
