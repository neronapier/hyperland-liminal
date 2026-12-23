//! Copies of the personal folders on another disk, with restic: encrypted, only what has changed each time, and
//! readable from any other system. The password is kept in the keyring and reaches restic through its standard
//! input. Those of the system itself are another matter (`liminal apps`).
use crate::{
    cli::{Args, Command, flag, opt},
    commands::files,
    util::*,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system backup",
        about: "Copias de las carpetas personales: disco, qué se copia, cada cuánto y cómo va, en JSON",
        run: |_| answer(&state()),
        ..Command::BASE
    },
    Command {
        name: "system backup disks",
        about: "Discos donde se pueden guardar las copias y si ya tienen alguna, en JSON",
        needs: &["lsblk"],
        run: |_| answer(&json!(disks().iter().map(Disk::json).collect::<Vec<_>>())),
        ..Command::BASE
    },
    Command {
        name: "system backup setup",
        about: "Empieza a hacer copias: {disk, include, exclude, every, password} por la entrada estándar",
        needs: &["restic", "secret-tool"],
        run: |_| setup(),
        ..Command::BASE
    },
    Command {
        name: "system backup set",
        about: "Cambia {include, exclude, every} por la entrada estándar",
        run: |_| change(),
        ..Command::BASE
    },
    Command {
        name: "system backup start",
        about: "Hace una copia ahora, por su cuenta: sigue aunque se cierre la ventana",
        run: |_| control(&["start", "--no-block", SERVICE]),
        ..Command::BASE
    },
    Command {
        name: "system backup stop",
        about: "Detiene la copia o la restauración en marcha; lo ya copiado se aprovecha la próxima vez",
        run: |_| stop(),
        ..Command::BASE
    },
    Command {
        name: "system backup run",
        about: "Hace una copia y espera a que termine",
        options: &[flag(&["--scheduled"], "solo si toca y el disco está conectado")],
        needs: &["restic"],
        run: |a| run(a.flag("--scheduled")),
        ..Command::BASE
    },
    Command {
        name: "system backup list",
        about: "Copias que hay en el disco, la última primero, en JSON",
        needs: &["restic"],
        run: |_| list(),
        ..Command::BASE
    },
    Command {
        name: "system backup browse",
        args: "<copia> [carpeta]",
        about: "Lo que hay en una carpeta de una copia, en JSON",
        needs: &["restic"],
        run: |a| browse(&a.rest[0], a.arg(1).unwrap_or("/")),
        ..Command::BASE
    },
    Command {
        name: "system backup restore",
        args: "<copia> [ruta...]",
        about: "Restaura archivos o carpetas, o todo si no se dice cuáles. No borra lo que haya de más",
        options: &[
            opt(&["--to"], "<carpeta>", "en otra carpeta en vez de en su sitio"),
            flag(&["--background"], "por su cuenta: sigue aunque se cierre la ventana"),
        ],
        needs: &["restic"],
        run: restore,
        ..Command::BASE
    },
    Command {
        name: "system backup off",
        about: "Deja de hacer copias; las que hay se quedan en el disco",
        run: |_| off(),
        ..Command::BASE
    },
];

const SERVICE: &str = "liminal-backup.service";
const CHECK: &str = "liminal-backup-check.service";
const TIMER: &str = "liminal-backup.timer";
const RESTORE: &str = "liminal-backup-restore.service";
const EVERY: [(&str, i64); 4] = [("hour", 3600), ("day", 20 * 3600), ("week", 6 * 86_400 + 43_200), ("manual", 0)];

/// How often the copies are read again, and how much of them each time: a different part, that takes a minute or two.
const REVIEW: i64 = 30 * 86_400;
const SAMPLE: &str = "--read-data-subset=2G";

/// Room that is given back when the disk is full: deleting old copies also needs to write.
const RESERVE: usize = 48 << 20;

fn config_file() -> PathBuf {
    config().join("liminal/backup.json")
}

fn state_file() -> PathBuf {
    state_dir().join("backup.json")
}

fn state_dir() -> PathBuf {
    crate::util::state().join("liminal")
}

fn progress_file() -> PathBuf {
    runtime_file("backup.json")
}

fn control(args: &[&str]) -> Res<i32> {
    if quiet_for(Duration::from_secs(30), "systemctl", &[&["--user"], args].concat()) {
        return Ok(0);
    }
    Err("no se ha podido hablar con el servicio de las copias".into())
}

/// One by one: together, none stops if one of them has never been started.
fn stop() -> Res<i32> {
    let mut stopped = [SERVICE, CHECK, RESTORE].map(|unit| control(&["stop", unit])).into_iter();
    stopped.find(Res::is_ok).unwrap_or_else(|| control(&["stop", SERVICE]))
}

// ---------------------------------------------------------------- disks

struct Disk {
    uuid: String,
    name: String,
    device: String,
    at: Option<PathBuf>,
    total: u64,
    free: Option<u64>,
}

impl Disk {
    fn json(&self) -> Value {
        json!({
            "id": self.uuid, "name": self.name, "path": self.at, "total": self.total, "free": self.free,
            "existing": self.at.as_ref().is_some_and(|a| repository(a).join("config").is_file()),
        })
    }
}

/// Where the copies of this user go inside a disk.
fn repository(disk: &Path) -> PathBuf {
    let name = std::env::var("USER").ok().filter(|u| !u.is_empty() && !u.contains('/')).unwrap_or_else(|| "usuario".into());
    disk.join("Umbra-backup").join(name)
}

/// Any disk other than the one with the system: if that one breaks, a copy in it breaks too.
fn disks() -> Vec<Disk> {
    let columns = "PATH,UUID,LABEL,FSTYPE,SIZE,FSAVAIL,MOUNTPOINTS,RO,MODEL,TYPE";
    let all = output("lsblk", &["-J", "-b", "-o", columns]).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    all.map(|v| read_disks(&v)).unwrap_or_default()
}

fn read_disks(all: &Value) -> Vec<Disk> {
    fn places(d: &Value) -> Vec<&str> {
        let own = items(&d["mountpoints"]).filter_map(Value::as_str);
        own.chain(items(&d["children"]).flat_map(places)).collect()
    }
    fn walk(d: &Value, model: &str, out: &mut Vec<Disk>) {
        items(&d["children"]).for_each(|c| walk(c, model, out));
        let get = |k: &str| d[k].as_str().unwrap_or_default();
        let kinds = ["ext4", "ext3", "btrfs", "xfs", "f2fs", "exfat", "ntfs", "vfat"];
        let total = d["size"].as_u64().unwrap_or(0);
        if get("uuid").is_empty() || !kinds.contains(&get("fstype")) || d["ro"] == true || total < 200_000_000 {
            return;
        }
        let name = [get("label"), model].into_iter().find(|n| !n.is_empty()).unwrap_or("USB").replace('_', " ");
        out.push(Disk {
            uuid: get("uuid").into(),
            name,
            device: get("path").into(),
            at: items(&d["mountpoints"]).filter_map(Value::as_str).map(PathBuf::from).next(),
            total,
            free: d["fsavail"].as_u64().or_else(|| get("fsavail").parse().ok()),
        });
    }
    let mut out = vec![];
    for d in items(&all["blockdevices"]) {
        let kind = d["type"].as_str().unwrap_or_default();
        let ours = places(d).iter().any(|p| ["/", "/home", "/boot", "/usr", "/run/archiso/bootmnt", "[SWAP]"].contains(p));
        if !ours && !["loop", "rom"].contains(&kind) {
            walk(d, d["model"].as_str().unwrap_or_default().trim(), &mut out);
        }
    }
    out
}

/// It is copying because it is time, without anybody having asked for it.
static ALONE: AtomicBool = AtomicBool::new(false);

/// The disk of the copies, mounted.
fn ready(uuid: &str) -> Res<(Disk, PathBuf)> {
    let find = || disks().into_iter().find(|d| d.uuid == uuid);
    let mut disk = find().ok_or(AWAY)?;
    if disk.at.is_none() {
        // An external one opens without a password. An internal one asks for it, and then somebody has to be there.
        let alone = ALONE.load(Relaxed);
        let mut args = vec!["mount", "-b", &disk.device];
        args.extend(alone.then_some("--no-user-interaction"));
        quiet_for(Duration::from_secs(if alone { 40 } else { 300 }), "udisksctl", &args);
        disk = find().ok_or(AWAY)?;
    }
    let at = disk.at.clone().ok_or("no se ha podido abrir el disco de las copias")?;
    Ok((disk, at))
}

const AWAY: &str = "el disco de las copias no está conectado";

// ---------------------------------------------------------------- password

fn secret(args: &[&str], input: &str) -> Res<Option<String>> {
    let (reader, mut writer) = std::io::pipe().map_err(|e| e.to_string())?;
    writer.write_all(input.as_bytes()).map_err(|e| e.to_string())?;
    drop(writer);
    let mut c = std::process::Command::new("secret-tool");
    c.args(args).stdin(reader).stdout(Stdio::piped()).stderr(Stdio::null());
    let done = run_for(Duration::from_secs(120), &mut c)?;
    Ok(done.status.success().then(|| String::from_utf8_lossy(&done.stdout).trim_end_matches('\n').to_owned()))
}

fn open_keyring() -> bool {
    let place = ["org.freedesktop.secrets", "/org/freedesktop/secrets/aliases/default", "org.freedesktop.Secret.Collection"];
    let args = [&["--user", "get-property"], &place[..], &["Locked"]].concat();
    output("busctl", &args).as_deref() == Some("b false")
}

fn remember(uuid: &str, password: &str) -> Res {
    let label = format!("--label={}", tr("Backup password"));
    let saved = secret(&["store", &label, "application", "liminal-backup", "disk", uuid], password)?;
    saved.map(drop).ok_or_else(|| "no se ha podido guardar la contraseña en el llavero".into())
}

fn password(uuid: &str) -> Res<String> {
    secret(&["lookup", "application", "liminal-backup", "disk", uuid], "")?
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "falta la contraseña de las copias en el llavero: vuelve a elegir el disco".into())
}

// ---------------------------------------------------------------- restic

/// What restic says when it does not finish well.
struct Failure {
    code: i32,
    text: String,
}

impl Failure {
    fn full(&self) -> bool {
        let t = self.text.to_lowercase();
        t.contains("no space left") || t.contains("disk quota")
    }

    /// restic has got to look at the copies, and they are not well.
    fn damage(&self) -> bool {
        let t = self.text.to_lowercase();
        let signs = ["contains errors", "damaged", "ciphertext verification", "hash mismatch", "returned errors"];
        self.code == 1 && !self.full() && signs.iter().any(|w| t.contains(w))
    }

    fn message(&self, repo: &Path) -> String {
        let t = self.text.to_lowercase();
        match self.code {
            // Pulled out: its folder is no longer there, or it is there and answers with errors.
            _ if !repo.join("config").exists() && self.code != 10 => "el disco se ha desconectado antes de terminar".into(),
            _ if self.full() => "el disco de las copias está lleno".into(),
            10 => "en ese disco ya no están las copias".into(),
            11 => "otro equipo está usando estas copias: inténtalo más tarde".into(),
            12 => "la contraseña no es la de esas copias".into(),
            _ if t.contains("input/output error") || t.contains("no such device") => {
                "el disco falla o se ha desconectado antes de terminar".into()
            }
            _ if t.contains("read-only file system") => "el disco de las copias es de solo lectura".into(),
            _ if t.contains("permission denied") || t.contains("operation not permitted") => {
                "no hay permiso para escribir en el disco de las copias".into()
            }
            _ => {
                let last = self.text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("restic ha fallado");
                last.trim().trim_start_matches("Fatal: ").to_owned()
            }
        }
    }
}

/// Runs restic and gives each line of what it answers to `each`.
fn restic(repo: &Path, password: &str, args: &[String], mut each: impl FnMut(&Value)) -> Result<(), Failure> {
    let broken = |e: String| Failure { code: 1, text: e };
    let (reader, mut writer) = std::io::pipe().map_err(|e| broken(e.to_string()))?;
    writeln!(writer, "{password}").map_err(|e| broken(e.to_string()))?;
    drop(writer);
    let mut c = std::process::Command::new("restic");
    c.args(["--json", "--password-file", "/dev/stdin", "--retry-lock", "20s", "-r"]).arg(repo).args(args);
    c.env("LC_ALL", "C.UTF-8").env("RESTIC_PROGRESS_FPS", "3").env_remove("RESTIC_PASSWORD").env_remove("RESTIC_REPOSITORY");
    c.stdin(reader).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| broken(format!("restic: {e}")))?;
    let errors = child.stderr.take().map(|mut e| {
        std::thread::spawn(move || {
            let mut text = vec![];
            let _ = e.by_ref().take(256 << 10).read_to_end(&mut text);
            // So that it does not get stuck if it has much more to say.
            let _ = std::io::copy(&mut e, &mut std::io::sink());
            String::from_utf8_lossy(&text).into_owned()
        })
    });
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                each(&v);
            }
        }
    }
    let text = errors.and_then(|e| e.join().ok()).unwrap_or_default();
    let status = child.wait().map_err(|e| broken(format!("restic: {e}")))?;
    if status.success() {
        return Ok(());
    }
    // Its errors also come as JSON.
    let said = |l: &str| {
        let v: Value = serde_json::from_str(l).ok()?;
        let text = v["message"].as_str().or_else(|| v["error"]["message"].as_str())?;
        // The last one brings where in its code it was.
        Some(if v["message_type"] == "exit_error" { text.lines().next()? } else { text }.to_owned())
    };
    let text = text.lines().map(|l| said(l).unwrap_or_else(|| l.to_owned())).collect::<Vec<_>>().join("\n");
    Err(Failure { code: status.code().unwrap_or(1), text })
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

struct Copies {
    settings: Value,
    repo: PathBuf,
    password: String,
}

impl Copies {
    fn open() -> Res<Self> {
        let settings = read_json(&config_file()).ok_or("todavía no se ha elegido un disco para las copias")?;
        let uuid = settings["disk"].as_str().unwrap_or_default().to_owned();
        let (_, at) = ready(&uuid)?;
        let repo = repository(&at);
        if !repo.join("config").is_file() {
            return Err("en ese disco ya no están las copias".into());
        }
        Ok(Self { settings, repo, password: password(&uuid)? })
    }

    fn ask(&self, args: &[String], each: impl FnMut(&Value)) -> Result<(), Failure> {
        restic(&self.repo, &self.password, args, each)
    }

    fn all(&self, args: &[&str]) -> Res<Vec<Value>> {
        let mut out = vec![];
        self.ask(&words(args), |v| out.push(v.clone())).map_err(|f| f.message(&self.repo))?;
        Ok(out)
    }
}

// ---------------------------------------------------------------- setup

fn paths(v: &Value) -> Vec<PathBuf> {
    items(v).filter_map(Value::as_str).map(expand).filter(|p| p.is_absolute()).collect()
}

fn every(v: &Value) -> Res<&'static str> {
    let wanted = v.as_str().unwrap_or("day");
    EVERY.iter().find(|e| e.0 == wanted).map(|e| e.0).ok_or_else(|| "esa frecuencia no existe".into())
}

fn setup() -> Res<i32> {
    let asked = stdin_json()?;
    let (uuid, password) = (asked["disk"].as_str().unwrap_or_default(), asked["password"].as_str().unwrap_or_default());
    // restic does it when it reads it from a file, but not when it is typed on another system.
    let password = password.trim();
    let include = paths(&asked["include"]);
    let every = every(&asked["every"])?;
    if include.is_empty() {
        return Err("elige al menos una carpeta".into());
    }
    if password.is_empty() || password.contains(['\n', '\r']) {
        return Err("escribe una contraseña".into());
    }
    let _turn = running_lock().ok_or("espera a que termine la copia en marcha")?;
    let (disk, at) = ready(uuid)?;
    let repo = repository(&at);
    if repo.join("config").is_file() {
        // Copies from before, perhaps of a system that is no longer there: they go on with their password.
        restic(&repo, password, &words(&["cat", "config"]), |_| {}).map_err(|f| match f.code {
            // Nobody can open them without it, but the disk is still good.
            12 => format!(
                "{}. Si la has olvidado, no se pueden abrir: para empezar de nuevo, elige otro disco o borra de este la carpeta «{}»",
                f.message(&repo),
                repo.strip_prefix(&at).unwrap_or(&repo).display()
            ),
            _ => f.message(&repo),
        })?;
    } else {
        fs::create_dir_all(&repo).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => {
                format!("«{}» no te deja escribir: cambia sus permisos o elige otro disco", disk.name)
            }
            _ => fail(&repo, e),
        })?;
        restic(&repo, password, &words(&["init"]), |_| {}).map_err(|f| match f.full() {
            true => "el disco está lleno".to_owned(),
            false => f.text.lines().last().unwrap_or("no se ha podido preparar el disco").to_owned(),
        })?;
        let note = repo.with_file_name(tr("READ ME") + ".txt");
        let text = tr(
            "These are the backups made by Umbra, encrypted with restic (restic.net). Do not change anything here. To recover them: Settings > Backups, or on any system: restic -r FOLDER restore latest --target DESTINATION",
        );
        let _ = fs::write(note, text + "\n");
    }
    reserve(&repo);
    remember(uuid, password)?;
    let settings =
        json!({"disk": uuid, "name": disk.name, "include": include, "exclude": paths(&asked["exclude"]), "every": every});
    write_json(&config_file(), &settings)?;
    // What was known of another disk does not hold for this one.
    let _ = fs::remove_file(state_file());
    schedule(every)?;
    Ok(0)
}

fn reserve(repo: &Path) {
    let file = repo.with_file_name(".reserve");
    if !file.exists() {
        let _ = fs::write(&file, vec![0; RESERVE]).inspect_err(|_| drop(fs::remove_file(&file)));
    }
}

fn schedule(every: &str) -> Res {
    control(&[if every == "manual" { "disable" } else { "enable" }, "--now", TIMER]).map(drop)
}

fn change() -> Res<i32> {
    let asked = stdin_json()?;
    let mut settings = read_json(&config_file()).ok_or("todavía no se ha elegido un disco para las copias")?;
    if asked["include"].is_array() {
        let include = paths(&asked["include"]);
        if include.is_empty() {
            return Err("elige al menos una carpeta".into());
        }
        settings["include"] = json!(include);
    }
    if asked["exclude"].is_array() {
        settings["exclude"] = json!(paths(&asked["exclude"]));
    }
    if !asked["every"].is_null() {
        settings["every"] = every(&asked["every"])?.into();
        schedule(settings["every"].as_str().unwrap_or("day"))?;
    }
    write_json(&config_file(), &settings).map(|()| 0)
}

fn off() -> Res<i32> {
    let _ = stop();
    let _ = control(&["disable", "--now", TIMER]);
    if let Some(uuid) = read_json(&config_file()).and_then(|s| s["disk"].as_str().map(str::to_owned)) {
        let _ = secret(&["clear", "application", "liminal-backup", "disk", &uuid], "");
    }
    for f in [config_file(), state_file()] {
        match fs::remove_file(&f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(fail(&f, e)),
            _ => {}
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------- state

/// Whoever holds it is copying or restoring. It is free again by itself if that process dies.
fn running_lock() -> Option<fs::File> {
    // Whoever asks for the state also takes it, for an instant.
    (0..10).find_map(|n| {
        std::thread::sleep(Duration::from_millis(if n == 0 { 0 } else { 30 }));
        try_running_lock()
    })
}

fn try_running_lock() -> Option<fs::File> {
    let f = fs::File::create(runtime_file("backup.lock")).ok()?;
    f.try_lock().is_ok().then_some(f)
}

fn state() -> Value {
    let installed = which("restic").is_some();
    let settings = read_json(&config_file());
    // Before looking whether there is one in progress: one that starts in between has already written down that it stopped.
    let last = read_json(&state_file());
    let running = try_running_lock().is_none().then(|| read_json(&progress_file()).unwrap_or(json!({"phase": "starting"})));
    let folders: BTreeMap<&str, PathBuf> = files::user_dirs().into_iter().filter(|d| d.0 != "templates").collect();
    let settings_folders = [config(), data()];
    let Some(s) = settings else {
        return json!({"installed": installed, "set": false, "running": running, "folders": folders, "settings": settings_folders});
    };
    let disk = disks().into_iter().find(|d| s["disk"] == d.uuid.as_str());
    json!({
        "installed": installed,
        "set": true,
        "disk": s["disk"],
        "name": s["name"],
        "connected": disk.is_some(),
        "free": disk.as_ref().and_then(|d| d.free),
        "total": disk.as_ref().map(|d| d.total),
        "include": s["include"],
        "exclude": s["exclude"],
        "every": s["every"],
        "last": last,
        "running": running,
        "folders": folders,
        "settings": settings_folders,
    })
}

struct Progress(i32);

impl Progress {
    fn new(phase: &str) -> Self {
        let _ = write_json(&progress_file(), &json!({"phase": phase}));
        Self(-1)
    }

    fn show(&mut self, phase: &str, v: &Value) {
        if v["message_type"] != "status" {
            return;
        }
        let done = (v["percent_done"].as_f64().unwrap_or(0.0) * 100.0) as i32;
        if done != self.0 {
            self.0 = done;
            let _ = write_json(
                &progress_file(),
                &json!({"phase": phase, "percent": done, "left": v["seconds_remaining"], "bytes": v["bytes_done"].as_u64().or(v["bytes_restored"].as_u64()), "total": v["total_bytes"]}),
            );
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        let _ = fs::remove_file(progress_file());
    }
}

// ---------------------------------------------------------------- copying

/// What programs create again by themselves, or is already deleted.
fn left_out(settings: &Value) -> Vec<String> {
    let own =
        ["Trash", "containers", "flatpak/repo", "baloo", "gvfs-metadata", "Steam", "lutris/runners"].map(|d| data().join(d));
    let mut all: Vec<String> = paths(&settings["exclude"]).iter().chain(&own).map(|p| literal(&p.to_string_lossy())).collect();
    // Only where programs keep them: a folder of the user can have the same name.
    for place in [config(), data()].map(|p| literal(&p.to_string_lossy())) {
        all.extend(["Cache", "CacheStorage", "Code Cache", "GPUCache"].map(|d| format!("{place}/**/{d}")));
    }
    all.extend([".Trash-*", "node_modules", "__pycache__"].map(str::to_owned));
    all
}

/// restic takes these as patterns.
fn literal(path: &str) -> String {
    path.chars().flat_map(|c| if "*?[\\".contains(c) { vec!['\\', c] } else { vec![c] }).collect()
}

/// Seconds since then. If it is in the future, the clock was wrong: what was due would wait for that day.
fn since(when: &Value) -> i64 {
    let ago = epoch() - when.as_i64().unwrap_or(0);
    if ago < 0 { i64::MAX } else { ago }
}

fn run(scheduled: bool) -> Res<i32> {
    let old = read_json(&state_file()).unwrap_or_default();
    ALONE.store(scheduled, Relaxed);
    if scheduled {
        let Some(s) = read_json(&config_file()) else { return Ok(0) };
        let wait = EVERY.iter().find(|e| s["every"] == e.0).map_or(86_400, |e| e.1);
        let ago = |k: &str| since(&old[k]);
        if wait == 0 || ago("when") < wait {
            return Ok(0);
        }
        if !disks().iter().any(|d| s["disk"] == d.uuid.as_str()) {
            // One reminder a week, only when it has been a long time.
            if old["when"].is_i64() && ago("when") > wait.max(7 * 86_400) && ago("reminded") > 7 * 86_400 {
                tell(&tr("Connect the backup disk"), &tr("Your files have not been copied for more than a week"));
                save_state(&old, json!({"reminded": epoch()}))?;
            }
            return Ok(0);
        }
        // Not the same failure every quarter of an hour.
        if old["error"].is_string() && ago("tried") < 3600 {
            return Ok(0);
        }
        // Whoever logs in without a password has the keyring closed, and nobody wants to be asked out of the blue.
        let why = if !open_keyring() {
            tr("The keyring with its password is locked. Open Settings, Backups, and choose “Back up now”.")
        } else if ready(s["disk"].as_str().unwrap_or_default()).is_err() {
            tr("Opening its disk needs your password. Open Settings, Backups, and choose “Back up now”.")
        } else {
            String::new()
        };
        if !why.is_empty() {
            if ago("reminded") > 86_400 {
                tell(&tr("It is time to back up"), &why);
                save_state(&old, json!({"reminded": epoch()}))?;
            }
            return Ok(0);
        }
    }
    let Some(_turn) = running_lock() else {
        return if scheduled { Ok(0) } else { Err("ya hay una copia en marcha".into()) };
    };
    // If it is stopped halfway, this is what is left written.
    save_state(&old, json!({"tried": epoch(), "error": "la copia se detuvo antes de terminar"}))?;
    match copy(&old) {
        Ok(v) => {
            save_state(&old, v)?;
            tidied(&old)?;
            // Already written down: stopping this does not spoil the copy.
            review().map(|()| 0)
        }
        Err(e) => {
            save_state(&old, json!({"tried": epoch(), "error": e}))?;
            if scheduled {
                tell(&tr("The backup could not be made"), &format!("{}.", capital(&e)));
            }
            Err(e)
        }
    }
}

/// One failure can be because of another computer that is using the disk. If it is repeated, it will end up full.
fn tidied(old: &Value) -> Res {
    let now = read_json(&state_file()).unwrap_or_default();
    if now["untidy"].is_null() || old["untidy"].is_null() || since(&now["warned"]) < 7 * 86_400 {
        return Ok(());
    }
    let body = tr("Your files are copied, but the disk will fill up. Open Settings, Backups, to see why.");
    tell(&tr("The old backups cannot be deleted"), &body);
    save_state(&now, json!({"warned": epoch()}))
}

/// When it is time, whether what was copied can still be read: disks fail without saying it.
fn due(state: &Value) -> bool {
    since(&state["checked"]) > if state["damaged"] == true { 86_400 } else { REVIEW }
}

fn review() -> Res {
    let state = read_json(&state_file()).unwrap_or_default();
    if !due(&state) {
        return Ok(());
    }
    let _progress = Progress::new("checking");
    let copies = Copies::open()?;
    let damaged = match copies.ask(&words(&["check", SAMPLE]), |_| {}) {
        Ok(()) => false,
        // Pulled out, stopped or in use by another computer: it says nothing about the copies. Another day.
        Err(f) if !f.damage() || !copies.repo.join("config").exists() => return Ok(()),
        Err(_) => true,
    };
    if damaged && state["damaged"] != true {
        let body = tr("The disk may be failing. Open Settings, Backups, and start again on another disk.");
        tell(&tr("Some backups are damaged"), &body);
    }
    save_state(&state, json!({"checked": epoch(), "damaged": damaged}))
}

/// Waits for it to arrive: systemd ends everything that a finished service leaves behind.
fn tell(title: &str, body: &str) {
    quiet_for(Duration::from_secs(10), "notify-send", &["-a", &tr("Backups"), "--", title, body]);
}

fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn save_state(old: &Value, new: Value) -> Res {
    let mut all = old.as_object().cloned().unwrap_or_default();
    all.remove("error");
    all.extend(new.as_object().cloned().unwrap_or_default());
    write_json(&state_file(), &Value::Object(all))
}

fn copy(old: &Value) -> Res<Value> {
    let mut progress = Progress::new("starting");
    let copies = Copies::open()?;
    let (include, gone): (Vec<PathBuf>, Vec<PathBuf>) = paths(&copies.settings["include"]).into_iter().partition(|p| p.exists());
    if include.is_empty() {
        return Err("las carpetas elegidas ya no existen".into());
    }
    let mut args = words(&["backup", "--exclude-caches"]);
    for e in left_out(&copies.settings) {
        args.extend(["--exclude".into(), e]);
    }
    args.push("--".into());
    args.extend(include.iter().map(|p| p.to_string_lossy().into_owned()));
    // Left by a copy that was cut off; those in use by another computer stay.
    let _ = copies.ask(&words(&["unlock"]), |_| {});
    let mut summary = Value::Null;
    let mut once = |progress: &mut Progress| {
        copies.ask(&args, |v| {
            progress.show("copying", v);
            if v["message_type"] == "summary" {
                summary = v.clone();
            }
        })
    };
    let mut done = once(&mut progress);
    if done.as_ref().is_err_and(Failure::full) {
        let _ = write_json(&progress_file(), &json!({"phase": "making-room"}));
        let _ = fs::remove_file(copies.repo.with_file_name(".reserve"));
        let _ = copies.ask(&words(&["unlock"]), |_| {});
        // Deleting old copies is what they are for, but the last ones are never touched.
        let _ = copies.ask(&words(&["forget", "--group-by", "host", "--keep-last", "2"]), |_| {});
        // Apart: together with the other one, it does nothing if there was no copy to delete.
        let room = || copies.ask(&words(&["prune", "--max-repack-size", "0"]), |_| {});
        if room().is_ok() {
            done = once(&mut progress);
        }
        if done.is_err() {
            // What was left halfway is useless and takes up the room of the next try.
            let _ = copies.ask(&words(&["unlock"]), |_| {});
            let _ = room();
        }
    }
    // 3: some file could not be read, and the rest was copied.
    let missed = match done {
        Err(f) if f.code == 3 && !summary.is_null() => f.text.lines().filter(|l| l.contains("error")).count().max(1),
        Err(f) => return Err(f.message(&copies.repo)),
        Ok(()) => 0,
    } + gone.len();
    let _ = write_json(&progress_file(), &json!({"phase": "finishing"}));
    // Each computer keeps its own: with the same user and disk, one would delete those of the other.
    let mut keep = words(&["forget", "--group-by", "host"]);
    keep.extend(words(&[
        "--keep-last",
        "1",
        "--keep-hourly",
        "24",
        "--keep-daily",
        "7",
        "--keep-weekly",
        "4",
        "--keep-monthly",
        "12",
    ]));
    // Giving back the room takes longer: once a week is enough.
    let pruned = old["pruned"].as_i64().unwrap_or(0);
    let prune = since(&old["pruned"]) > 7 * 86_400;
    let mut kept = copies.ask(&keep, |_| {});
    if prune && kept.is_ok() {
        kept = copies.ask(&words(&["prune"]), |_| {});
    }
    let untidy = kept.err().map(|f| f.message(&copies.repo));
    reserve(&copies.repo);
    Ok(json!({
        "when": epoch(),
        "tried": epoch(),
        "files": summary["total_files_processed"],
        "size": summary["total_bytes_processed"],
        "added": summary["data_added_packed"].as_u64().or(summary["data_added"].as_u64()),
        "missed": missed,
        "pruned": if prune && untidy.is_none() { epoch() } else { pruned },
        "untidy": untidy,
        // There is no need to read again what has just been written for the first time.
        "checked": if old["when"].is_i64() { old["checked"].clone() } else { epoch().into() },
    }))
}

// ---------------------------------------------------------------- restoring

fn list() -> Res<i32> {
    let copies = Copies::open()?;
    let all = copies.all(&["snapshots", "--no-lock"])?;
    let mut all: Vec<Value> = all
        .iter()
        .flat_map(items)
        .map(|s| {
            let sum = &s["summary"];
            json!({
                "id": s["short_id"], "when": s["time"], "paths": s["paths"], "computer": s["hostname"],
                "files": sum["total_files_processed"], "size": sum["total_bytes_processed"],
            })
        })
        .collect();
    // restic gives them by their time; as text, two time zones would mix.
    all.reverse();
    answer(&json!(all))
}

fn snapshot(id: &str) -> Res<&str> {
    let fine = id == "latest" || (id.len() >= 8 && id.chars().all(|c| c.is_ascii_hexdigit()));
    fine.then_some(id).ok_or_else(|| "esa copia no existe".into())
}

fn browse(id: &str, folder: &str) -> Res<i32> {
    let copies = Copies::open()?;
    let folder = files::uri::clean(Path::new(folder));
    if !folder.is_absolute() {
        return Err("esa carpeta no existe".into());
    }
    let mut out = vec![];
    let args = words(&["ls", "--no-lock", snapshot(id)?, &folder.to_string_lossy()]);
    copies
        .ask(&args, |v| {
            let path = Path::new(v["path"].as_str().unwrap_or_default());
            if v["name"].is_string() && path.parent() == Some(&folder) {
                out.push(json!({"name": v["name"], "path": v["path"], "dir": v["type"] == "dir", "size": v["size"], "when": v["mtime"]}));
            }
        })
        .map_err(|f| f.message(&copies.repo))?;
    // As in the window of the files: folders first, and the hidden ones at the end.
    out.sort_by_key(|e| {
        let name = e["name"].as_str().unwrap_or_default().to_lowercase();
        (name.starts_with('.'), e["dir"] != true, name)
    });
    answer(&json!(out))
}

fn restore(a: Args) -> Res<i32> {
    let id = snapshot(&a.rest[0])?;
    let to = a.value("--to").map(expand);
    if a.flag("--background") {
        let mut args = vec!["--user", "--quiet", "--collect", "--unit", RESTORE, "--", "liminal", "system", "backup", "restore"];
        let place = to.as_ref().map(|t| t.to_string_lossy().into_owned());
        if let Some(t) = &place {
            args.extend(["--to", t]);
        }
        args.push("--");
        args.extend(a.rest.iter().map(String::as_str));
        if !quiet_for(Duration::from_secs(20), "systemd-run", &args) {
            return Err("no se ha podido empezar: puede que ya haya una restauración en marcha".into());
        }
        return Ok(0);
    }
    let _turn = running_lock().ok_or("espera a que termine la copia en marcha")?;
    let old = read_json(&state_file()).unwrap_or_default();
    let note = |v: Value| save_state(&old, json!({"restored": v}));
    note(json!({"when": epoch(), "error": "la restauración se detuvo antes de terminar"}))?;
    match bring_back(id, &a.rest[1..], to.as_deref()) {
        Ok((n, missed)) => note(json!({"when": epoch(), "files": n, "missed": missed, "to": to})).map(|()| 0),
        Err(e) => {
            note(json!({"when": epoch(), "error": e}))?;
            Err(e)
        }
    }
}

/// How many files were written and how many could not be.
fn bring_back(id: &str, wanted: &[String], to: Option<&Path>) -> Res<(u64, usize)> {
    let mut progress = Progress::new("starting");
    let copies = Copies::open()?;
    let wanted: Vec<PathBuf> = if wanted.is_empty() {
        let all = copies.all(&["snapshots", "--no-lock", id])?;
        let one = all.iter().flat_map(items).last().ok_or("esa copia no existe")?;
        paths(&one["paths"])
    } else {
        wanted.iter().map(|p| files::uri::clean(Path::new(p))).collect()
    };
    // Together those of one folder: each group is a call to restic.
    let mut groups: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for p in &wanted {
        let (Some(parent), Some(name)) = (p.parent().filter(|_| p.is_absolute()), p.file_name()) else {
            return Err("esa ruta no se puede restaurar".into());
        };
        groups.entry(parent.into()).or_default().push(name.to_string_lossy().into_owned());
    }
    let (mut files, mut missed) = (0, 0);
    for (parent, names) in &groups {
        let target = match to {
            // What is there is not of the copy, or is another file with the same name.
            Some(t) if names.iter().any(|n| fs::symlink_metadata(t.join(n)).is_ok()) => files::free_name(&t.join(tr("Restored"))),
            Some(t) => t.to_owned(),
            None => parent.clone(),
        };
        fs::create_dir_all(&target).map_err(|e| fail(&target, e))?;
        let mut args = words(&["restore", "--no-lock", "--overwrite", "if-changed", "--target", &target.to_string_lossy()]);
        for n in names {
            args.extend(["--include".into(), format!("/{}", literal(n))]);
        }
        args.push(format!("{id}:{}", parent.to_string_lossy()));
        let done = copies.ask(&args, |v| {
            progress.show("restoring", v);
            if v["message_type"] == "summary" {
                files += v["files_restored"].as_u64().unwrap_or(0) + v["files_skipped"].as_u64().unwrap_or(0);
            }
        });
        if let Err(f) = done {
            if f.text.to_lowercase().contains("no space left") {
                return Err("no queda espacio en este equipo para restaurarlo todo".into());
            }
            let errors = f.text.lines().filter(|l| l.contains("errors") || l.contains("error")).count();
            if files == 0 || !copies.repo.join("config").exists() {
                return Err(f.message(&copies.repo));
            }
            missed += errors.max(1);
        }
        // restic says nothing about what it was asked for and is not in the copy.
        missed += names.iter().filter(|n| fs::symlink_metadata(target.join(n)).is_err()).count();
    }
    Ok((files, missed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_the_copies_are_read_again() {
        let now = epoch();
        assert!(!due(&json!({"checked": now - 86_400})) && due(&json!({"checked": now - 31 * 86_400})) && due(&json!({})));
        // A damaged one, every day; and a clock that was ahead does not put it off.
        assert!(due(&json!({"checked": now - 90_000, "damaged": true})) && due(&json!({"checked": now + 999_999})));
        let f = |code, text: &str| Failure { code, text: text.into() }.damage();
        assert!(f(1, "Fatal: repository contains errors"));
        assert!(!f(11, "unable to create lock") && !f(1, "Fatal: unable to open repository: no such device"));
    }

    #[test]
    fn the_disk_of_the_system_is_not_offered() {
        let all = json!({"blockdevices": [
            {"path": "/dev/sda", "type": "disk", "model": "Interno", "children": [
                {"path": "/dev/sda1", "uuid": "A", "fstype": "ext4", "size": 9_000_000_000u64, "mountpoints": ["/"]},
                {"path": "/dev/sda2", "uuid": "B", "fstype": "ntfs", "size": 9_000_000_000u64, "mountpoints": [null]}]},
            {"path": "/dev/sdb", "type": "disk", "model": "Disco_USB ", "children": [
                {"path": "/dev/sdb1", "uuid": "C", "fstype": "exfat", "size": 9_000_000_000u64, "fsavail": "5000", "mountpoints": ["/run/media/a/b c"]}]},
            {"path": "/dev/sdc", "type": "disk", "uuid": "D", "label": "Copias", "fstype": "ext4", "size": 9_000_000_000u64, "mountpoints": [null]},
            {"path": "/dev/loop0", "type": "loop", "uuid": "E", "fstype": "ext4", "size": 9_000_000_000u64, "mountpoints": []}
        ]});
        let found = read_disks(&all);
        assert_eq!(
            found.iter().map(|d| (d.uuid.as_str(), d.name.as_str())).collect::<Vec<_>>(),
            [("C", "Disco USB"), ("D", "Copias")]
        );
        assert_eq!((found[0].at.as_deref(), found[0].free), (Some(Path::new("/run/media/a/b c")), Some(5000)));
        assert!(found[1].at.is_none());
    }

    #[test]
    fn names_are_not_patterns() {
        assert_eq!(literal("/a/[1] que?*"), "/a/\\[1] que\\?\\*");
        assert!(snapshot("latest").is_ok() && snapshot("0123abcd").is_ok());
        assert!(snapshot("--help").is_err() && snapshot("a:/b").is_err());
    }

    #[test]
    fn a_wrong_clock_does_not_stop_the_copies() {
        assert_eq!((since(&json!(epoch() + 900)), since(&json!(epoch() - 50)) / 60), (i64::MAX, 0));
        assert!(since(&Value::Null) > 86_400);
    }

    #[test]
    fn folders_of_the_user_are_not_caches() {
        let all = left_out(&json!({"exclude": ["/a/b*"]}));
        assert!(all.contains(&"/a/b\\*".to_owned()) && !all.contains(&"Cache".to_owned()));
        assert!(all.iter().any(|p| p.ends_with("/.config/**/Cache") || p.ends_with("/**/Cache")));
    }

    #[test]
    fn failures_are_explained() {
        let f = |code, text: &str| Failure { code, text: text.into() }.message(Path::new("/"));
        assert_eq!(f(1, "x"), "el disco se ha desconectado antes de terminar");
        let dir = std::env::temp_dir().join(format!("liminal-backup-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config"), "").unwrap();
        let f = |code, text: &str| Failure { code, text: text.into() }.message(&dir);
        assert_eq!(f(12, "Fatal: wrong password"), "la contraseña no es la de esas copias");
        assert_eq!(f(1, "write /x: no space left on device"), "el disco de las copias está lleno");
        assert_eq!(f(1, "Fatal: algo raro\n"), "algo raro");
        fs::remove_dir_all(&dir).unwrap();
    }
}
