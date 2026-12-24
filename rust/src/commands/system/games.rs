//! Graphics cards and games: what there is, what is missing and installing it. The work is done by
//! `liminal-admin games`, which goes on alone and leaves how far it is in a file.
use super::admin_slow;
use crate::{
    cards::{self, Card},
    cli::Command,
    commands::apps::LENT,
    util::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::Path,
    thread::sleep,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system games",
        about: "Tarjetas gráficas, su controlador y lo que hay para jugar, en JSON",
        needs: &["lspci"],
        run: |_| answer(&status(&names())),
        ..Command::BASE
    },
    Command {
        name: "system games watch",
        about: "Lo mismo, una línea cada vez que cambia algo",
        run: |_| watch(),
        ..Command::BASE
    },
    Command {
        name: "system games install",
        args: "<nvidia|games>",
        about: "Instala el controlador de NVIDIA, o Steam y lo necesario para jugar",
        run: |a| work("install", &a.rest[0], &["nvidia", "games"]),
        ..Command::BASE
    },
    Command {
        name: "system games remove",
        args: "<nvidia>",
        about: "Quita el controlador de NVIDIA y vuelve al libre",
        run: |a| work("remove", &a.rest[0], &["nvidia"]),
        ..Command::BASE
    },
    Command {
        name: "system games fps",
        args: "<n>",
        about: "Limita los fotogramas por segundo de los juegos con MangoHud, también de los abiertos; 0 quita el límite",
        run: |a| {
            let limit: u32 = a.rest[0].parse().map_err(|_| format!("no es un número: {}", a.rest[0]))?;
            let file = config().join("MangoHud/MangoHud.conf");
            write(&file, limited(&fs::read_to_string(&file).unwrap_or_default(), limit))?;
            pids_of("mangohud").into_iter().for_each(|p| signal(p, libc::SIGUSR2));
            Ok(0)
        },
        ..Command::BASE
    },
];

/// The settings of MangoHud with another limit, and the rest as they were.
fn limited(settings: &str, fps: u32) -> String {
    let line = format!("fps_limit={fps}");
    let there = settings.lines().any(|l| l.starts_with("fps_limit="));
    let old = settings.lines().map(|l| if l.starts_with("fps_limit=") { line.as_str() } else { l });
    old.chain((!there).then_some(line.as_str())).map(|l| format!("{l}\n")).collect()
}

const STATE: &str = "/run/liminal/games.json";
const LOCK: &str = "/run/liminal/games.lock";
/// How long an installation that has ended is worth telling about.
const RECENT: u64 = 600;

fn work(order: &str, what: &str, known: &[&str]) -> Res<i32> {
    if !known.contains(&what) {
        return Err(format!("se esperaba {}, no «{what}»", known.join(" o ")));
    }
    if (order, what) == ("install", "games") {
        steam_language();
    }
    admin_slow(&["games", order, what]).map(|_| 0)
}

/// Steam does not look at the language of the system: its first window would be in English. It is told before it is
/// opened for the first time, and from then on it is its own business.
pub fn steam_language() {
    let folder = home().join(".steam");
    let Some(language) = steam_name(&crate::commands::apps::language()).filter(|_| fs::symlink_metadata(&folder).is_err()) else {
        return;
    };
    let keys = ["Registry", "HKCU", "Software", "Valve", "Steam"];
    let open: String = keys.iter().map(|k| format!("\"{k}\"\n{{\n")).collect();
    // Without it, Steam only comes out in English.
    let _ = write(&folder.join("registry.vdf"), format!("{open}\"language\"\t\t\"{language}\"\n{}", "}\n".repeat(keys.len())));
}

fn steam_name(locale: &str) -> Option<&'static str> {
    let locale = locale.split(['.', '@']).next()?.replace('-', "_").to_lowercase();
    let (lang, country) = locale.split_once('_').unwrap_or((&locale, ""));
    Some(match (lang, country) {
        ("es", "es") => "spanish",
        ("es", _) => "latam",
        ("pt", "br") => "brazilian",
        ("pt", _) => "portuguese",
        ("zh", "tw" | "hk") => "tchinese",
        ("zh", _) => "schinese",
        ("fr", _) => "french",
        ("de", _) => "german",
        ("it", _) => "italian",
        ("ja", _) => "japanese",
        ("ko", _) => "koreana",
        ("ru", _) => "russian",
        ("uk", _) => "ukrainian",
        ("pl", _) => "polish",
        ("tr", _) => "turkish",
        ("nl", _) => "dutch",
        _ => return None,
    })
}

/// Asked only once: they don't change while the computer is on.
fn names() -> String {
    output("lspci", &["-Dmm"]).unwrap_or_default()
}

fn watch() -> Res<i32> {
    let names = names();
    let mut last = Value::Null;
    loop {
        let now = status(&names);
        if now != last {
            println!("{now}");
            last = now;
        }
        // Nobody is reading any more.
        let mut out = libc::pollfd { fd: std::io::stdout().as_raw_fd(), events: 0, revents: 0 };
        // SAFETY: a single valid entry.
        if unsafe { libc::poll(&mut out, 1, 500) } > 0 && out.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
            return Ok(0);
        }
        if out.revents != 0 {
            sleep(Duration::from_millis(500));
        }
    }
}

/// The graphics cards with the state of their driver, in the order of [`cards::read`].
pub(super) fn cards() -> Vec<Value> {
    items(&status(&names())["cards"]).cloned().collect()
}

fn status(names: &str) -> Value {
    let root = Path::new("/");
    let cards = cards::read(Path::new(cards::DEVICES));
    let installed = cards::installed(root);
    let has = |p: &str| installed.iter().any(|i| i == p);
    let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
    let boot = stat.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse::<i64>().ok()).unwrap_or(0);
    let there = cards::driver(&installed);
    let driver = Driver {
        kind: there.map_or("", |d| d.0),
        installed: there.and_then(|d| version(d.1)),
        fresh: there.and_then(|d| made(d.1)).is_some_and(|t| t >= boot),
        wanted: cards::wanted(&cards).unwrap_or_default(),
        published: cards::own_repository(root),
        loaded: fs::read_to_string("/sys/module/nvidia/version").ok().map(|v| v.trim().to_owned()),
    };
    let list: Vec<Value> = cards
        .iter()
        .map(|c| {
            json!({
                "name": cards::name(names, &c.slot), "kind": c.kind(), "id": format!("{:04x}:{:04x}", c.vendor, c.device),
                "main": c.main, "module": c.module, "state": driver.state(c),
            })
        })
        .collect();
    let missing: Vec<String> = cards::game_packages(&cards, driver.kind == "nvidia").into_iter().filter(|p| !has(p)).collect();
    // The modules of the kernel in use go away when it is updated. If they are there, they are only lent until the restart.
    let updated = uname().map(|r| Path::new("/usr/lib/modules").join(r)).is_some_and(|d| !d.is_dir() || d.join(LENT).exists());
    let restart = updated || list.iter().any(|c| c["state"] == "restart");
    let parts = ["gamescope", "gamemode", "mangohud"].map(|p| json!({ "name": p, "installed": has(p) }));
    let extra = driver.installed.is_some() && driver.wanted.is_empty() && !cards.iter().any(|c| c.module == "nvidia");
    json!({
        "cards": list,
        "hybrid": cards::hybrid(&cards),
        "driver": { "version": driver.installed, "loaded": driver.loaded, "extra": extra },
        "steam": has("steam"),
        "missing": missing,
        "parts": parts,
        "maps": fs::read_to_string("/proc/sys/vm/max_map_count").ok().and_then(|t| t.trim().parse::<u64>().ok()),
        "ntsync": Path::new("/dev/ntsync").exists(),
        "gamemode": !has("gamemode") || in_group("gamemode"),
        "controllers": controllers(&fs::read_to_string("/proc/bus/input/devices").unwrap_or_default()),
        "restart": restart,
        "job": job(),
    })
}

/// The driver of NVIDIA in this computer.
struct Driver {
    /// As in [`cards::kind`].
    kind: &'static str,
    /// The one that is for these cards.
    wanted: &'static str,
    /// The repository of Liminal OS, where the 580 series is, can be asked.
    published: bool,
    installed: Option<String>,
    /// Installed or updated since the computer was turned on.
    fresh: bool,
    loaded: Option<String>,
}

impl Driver {
    /// What the interface has to say about a card: `ready`; `missing`, there is a driver to install; `restart`;
    /// `failed`, it is installed but does not work; `legacy`, only the free one; `unpublished`, there is another one, but it cannot be
    /// asked for yet; `blocked`, the installed one is not for this card and does not let the free one in.
    fn state(&self, c: &Card) -> &'static str {
        let same = self.installed.is_none() || self.loaded.is_none() || self.installed == self.loaded;
        match c.kind() {
            k if k.starts_with("nvidia") && c.module == "nvidia" => {
                if same {
                    "ready"
                } else {
                    "restart"
                }
            }
            k if !k.starts_with("nvidia") => "ready",
            k if k == self.kind => {
                if self.fresh {
                    "restart"
                } else {
                    "failed"
                }
            }
            k if k == self.wanted && (k == "nvidia" || self.published) => "missing",
            _ if self.installed.is_some() && c.module.is_empty() => "blocked",
            "nvidia-580" if self.wanted == "nvidia-580" => "unpublished",
            _ => "legacy",
        }
    }
}

fn package(name: &str) -> Option<fs::DirEntry> {
    let mut all = fs::read_dir("/var/lib/pacman/local").ok()?.flatten();
    all.find(|d| d.file_name().to_string_lossy().rsplitn(3, '-').nth(2) == Some(name))
}

/// `620.85.02`, without the release of the package.
fn version(name: &str) -> Option<String> {
    let dir = package(name)?.file_name();
    let dir = dir.to_string_lossy();
    let version = dir.rsplit('-').nth(1)?;
    Some(version.rsplit(':').next().unwrap_or(version).to_owned())
}

fn made(name: &str) -> Option<i64> {
    package(name)?.path().join("desc").metadata().ok().map(|m| m.mtime())
}

fn uname() -> Option<String> {
    fs::read_to_string("/proc/sys/kernel/osrelease").ok().map(|r| r.trim().to_owned())
}

/// Whether this session has the group: one added later only counts from the next session on.
fn in_group(name: &str) -> bool {
    let groups = fs::read_to_string("/etc/group").unwrap_or_default();
    let id = groups.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':')?.split(':').nth(1)?.parse::<u32>().ok());
    let mine = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mine = mine.lines().find_map(|l| l.strip_prefix("Groups:")).unwrap_or_default();
    id.is_some_and(|id| mine.split_whitespace().any(|g| g.parse() == Ok(id)))
}

/// Game controllers connected: those that the kernel gives a `js` device. Their touchpads and motion sensors
/// come apart, with the same name first.
fn controllers(devices: &str) -> Vec<String> {
    let one = |d: &str| {
        let line = |k: &str| d.lines().find_map(|l| l.strip_prefix(k));
        let is = line("H: Handlers=")?.split_whitespace().any(|h| h.strip_prefix("js").is_some_and(|n| n.parse::<u32>().is_ok()));
        let name = line("N: Name=")?.trim().trim_matches('"').trim();
        let part = ["Motion Sensors", "Touchpad", "IMU"].iter().any(|p| name.ends_with(p));
        (is && !part && !name.is_empty()).then(|| name.to_owned())
    };
    devices.split("\n\n").filter_map(one).collect()
}

/// The installation in progress, or how the last one ended.
fn job() -> Value {
    let Some(mut job) = fs::read_to_string(STATE).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return Value::Null;
    };
    if job["state"] == "running" {
        if !busy() {
            // It was killed, or the computer ran out of memory.
            job["state"] = json!("failed");
            job["error"] = json!("install");
        }
        return job;
    }
    let ended = job["ended"].as_u64().unwrap_or(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if now.saturating_sub(ended) < RECENT { job } else { Value::Null }
}

fn busy() -> bool {
    let Ok(f) = fs::File::open(LOCK) else { return false };
    // SAFETY: flock(2) on an open descriptor. If it is taken, it is released when closing the file.
    unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_of_steam() {
        let all = ["es_PE.UTF-8", "es_ES", "es-MX", "pt_BR.UTF-8", "en_US.UTF-8", "C", ""].map(steam_name);
        assert_eq!(all, [Some("latam"), Some("spanish"), Some("latam"), Some("brazilian"), None, None, None]);
    }

    #[test]
    fn what_each_card_needs() {
        let of = |device: u32, module: &str, installed: Option<&str>, fresh: bool, loaded: Option<&str>| {
            let c = Card { vendor: 0x10de, device, module: module.into(), ..Card::default() };
            let kind = installed.map_or("", |v| if v < "600" { "nvidia-580" } else { "nvidia" });
            let wanted = cards::wanted(std::slice::from_ref(&c)).unwrap_or_default();
            Driver { kind, wanted, published: true, installed: installed.map(Into::into), fresh, loaded: loaded.map(Into::into) }
                .state(&c)
        };
        let (new, old, pascal) = (0x2684, 0x0fc6, 0x1b80);
        assert_eq!(of(new, "nouveau", None, false, None), "missing");
        assert_eq!(of(new, "nouveau", Some("620"), true, None), "restart");
        assert_eq!(of(new, "nouveau", Some("620"), false, None), "failed");
        assert_eq!(of(new, "", Some("620"), false, None), "failed");
        assert_eq!(of(new, "nvidia", Some("620"), false, Some("620")), "ready");
        assert_eq!(of(new, "nvidia", Some("625"), true, Some("620")), "restart");
        assert_eq!(of(old, "nouveau", None, false, None), "legacy");
        assert_eq!(of(old, "", Some("620"), false, None), "blocked");
        assert_eq!(of(pascal, "nouveau", None, false, None), "missing");
        assert_eq!(of(pascal, "", Some("620"), false, None), "missing");
        assert_eq!(of(pascal, "nouveau", Some("580"), true, None), "restart");
        // Its module could not be built for this kernel, and nouveau has taken its place.
        assert_eq!(of(pascal, "nouveau", Some("580"), false, None), "failed");
        assert_eq!(of(pascal, "nvidia", Some("580"), false, Some("580")), "ready");
        let card = |vendor, device, module: &str| Card { vendor, device, module: module.into(), ..Card::default() };
        let none = |wanted, published| Driver { kind: "", wanted, published, installed: None, fresh: false, loaded: None };
        assert_eq!(none("nvidia-580", false).state(&card(0x10de, pascal, "nouveau")), "unpublished");
        // With a newer one in the same computer, the driver is the one of that.
        assert_eq!(none("nvidia", true).state(&card(0x10de, pascal, "nouveau")), "legacy");
        assert_eq!(none("", true).state(&card(0x1002, 1, "amdgpu")), "ready");
    }

    #[test]
    fn the_limit_keeps_the_other_settings() {
        assert_eq!(limited("", 60), "fps_limit=60\n");
        assert_eq!(limited("a=1\nfps_limit=30\n#x", 0), "a=1\nfps_limit=0\n#x\n");
        assert_eq!(limited("a=1", 60), "a=1\nfps_limit=60\n");
    }

    #[test]
    fn connected_controllers() {
        let d = "I: Bus=0003\nN: Name=\"Sony Interactive Entertainment DualSense Wireless Controller\"\nH: Handlers=event20 js0 \n\nN: Name=\"Sony Interactive Entertainment DualSense Wireless Controller Motion Sensors\"\nH: Handlers=event21 js1 \n\nN: Name=\"AT keyboard\"\nH: Handlers=sysrq kbd event3 \n\nN: Name=\"\"\nH: Handlers=js2\n";
        assert_eq!(controllers(d), ["Sony Interactive Entertainment DualSense Wireless Controller"]);
        assert!(controllers("").is_empty());
    }
}
