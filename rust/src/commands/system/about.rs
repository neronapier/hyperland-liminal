//! What this computer is. The report is for asking for help in public, so it leaves out whatever
//! says who or where: names, serial numbers, addresses of the network…
use crate::{
    cli::{Args, Command},
    util::*,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub const COMMANDS: &[Command] = &[
    Command { name: "system about", about: "Equipo y versiones, en JSON", run: |_| answer(&info()), ..Command::BASE },
    Command {
        name: "system about report",
        about: "Informe para pedir ayuda, sin datos privados",
        run: |_| {
            print!("{}", summary());
            Ok(0)
        },
        ..Command::BASE
    },
    Command { name: "system about rename", args: "<nombre>", about: "Cambia el nombre del equipo", run: rename, ..Command::BASE },
];

fn read(p: &str) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().to_owned()
}

fn release(key: &str) -> String {
    let text = read("/etc/os-release");
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).unwrap_or_default().trim_matches('"').to_owned()
}

/// Many plates of computers put together by hand say this.
fn real(t: String) -> Option<String> {
    let fake = ["to be filled", "system product", "system manufacturer", "default string", "not specified", "o.e.m"];
    Some(t).filter(|t| !t.is_empty() && !fake.iter().any(|f| t.to_lowercase().contains(f)))
}

fn model() -> Option<String> {
    let dmi = |f: &str| real(read(&format!("/sys/class/dmi/id/{f}")));
    let pair = |maker: &str, name: &str| {
        let (m, n) = (dmi(maker), dmi(name)?);
        Some(m.filter(|m| !n.starts_with(m.as_str())).map_or(n.clone(), |m| format!("{m} {n}")))
    };
    pair("sys_vendor", "product_name").or_else(|| pair("board_vendor", "board_name"))
}

fn processor() -> String {
    let text = read("/proc/cpuinfo");
    let name = text.lines().find_map(|l| l.strip_prefix("model name")?.split_once(": ").map(|x| x.1.to_owned()));
    // SAFETY: sysconf only returns a number.
    let threads = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    let name = name.unwrap_or_default().replace("(R)", "").replace("(TM)", "").replace(" CPU", "");
    format!("{} × {threads}", name.split(" @ ").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The names in brackets of lspci are the commercial ones.
fn graphics() -> Vec<String> {
    let text = output("lspci", &["-mm", "-d", "::03xx"]).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('"').skip(1).step_by(2).collect();
            let (maker, name) = (*f.get(1)?, *f.get(2)?);
            let maker = match maker {
                m if m.contains("AMD") => "AMD",
                m if m.starts_with("NVIDIA") => "NVIDIA",
                m if m.starts_with("Intel") => "Intel",
                m => m,
            };
            let name = name.rsplit_once('[').and_then(|n| n.1.split(']').next()).unwrap_or(name);
            Some(format!("{maker} {name}"))
        })
        .collect()
}

fn version(program: &str, args: &[&str]) -> String {
    let text = output(program, args).unwrap_or_default();
    let number = regex::Regex::new(r"\d+\.\d+(\.\d+)*").expect("expresión fija");
    number.find(&text).map(|m| m.as_str().to_owned()).unwrap_or_default()
}

fn info() -> Value {
    let memory = read("/proc/meminfo");
    let kb = memory.lines().next().and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0);
    let screens: Vec<String> = monitors()
        .iter()
        .map(|m| format!("{}×{} a {:.0} Hz", m["width"], m["height"], m["refreshRate"].as_f64().unwrap_or(0.0)))
        .collect();
    json!({
        "system": release("PRETTY_NAME"),
        "logo": release("LOGO"),
        "name": Some(pretty_name()).filter(|n| !n.is_empty()).unwrap_or_else(|| read("/etc/hostname")),
        "model": model(),
        "processor": processor(),
        "memory": kb * 1024,
        "graphics": graphics(),
        "screens": screens,
        "kernel": read("/proc/sys/kernel/osrelease"),
        "firmware": if Path::new("/sys/firmware/efi").exists() { "UEFI" } else { "BIOS" },
        "liminal": env!("CARGO_PKG_VERSION"),
        "hyprland": version("hyprctl", &["version"]),
        "quickshell": version("qs", &["--version"]),
    })
}

/// The name as the user wrote it; without it, the one of the network is enough.
pub fn pretty_name() -> String {
    let name = |bus: Bus| {
        bus.object("org.freedesktop.hostname1", "/org/freedesktop/hostname1").get("org.freedesktop.hostname1", "PrettyHostname")
    };
    Bus::system().ok().and_then(name).unwrap_or_default()
}

/// The same, for the report of errors.
pub fn summary() -> String {
    report(&info(), language().starts_with("es"))
}

fn report(i: &Value, es: bool) -> String {
    let list = |k: &str| items(&i[k]).filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
    let text = |k: &str| i[k].as_str().unwrap_or_default().to_owned();
    let lines = [
        ("Sistema", "System", text("system")),
        ("Liminal", "Liminal", text("liminal")),
        ("Hyprland", "Hyprland", text("hyprland")),
        ("Quickshell", "Quickshell", text("quickshell")),
        ("Kernel", "Kernel", text("kernel")),
        ("Arranque", "Startup", text("firmware")),
        ("Equipo", "Computer", text("model")),
        ("Procesador", "Processor", text("processor")),
        ("Memoria", "Memory", format!("{:.1} GB", i["memory"].as_f64().unwrap_or(0.0) / f64::from(1 << 30))),
        ("Gráficos", "Graphics", list("graphics")),
        ("Pantallas", "Screens", list("screens")),
        ("Idioma", "Language", std::env::var("LANG").unwrap_or_default()),
    ];
    lines.iter().filter(|l| !l.2.is_empty()).map(|(k, en, v)| format!("{}: {v}\n", if es { k } else { en })).collect()
}

/// Letters, numbers and hyphens: what the network admits.
fn host(name: &str) -> Option<String> {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        out.push(match c {
            'a'..='z' | '0'..='9' => c,
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            _ => '-',
        });
    }
    let parts: Vec<&str> = out.split('-').filter(|p| !p.is_empty()).collect();
    let out: String = parts.join("-").chars().take(63).collect();
    Some(out.trim_end_matches('-').to_owned()).filter(|o| !o.is_empty())
}

fn rename(a: Args) -> Res<i32> {
    let name = a.rest[0].trim();
    let host = host(name).ok_or("el nombre necesita alguna letra o número")?;
    let bus = Bus::system()?;
    let service = bus.object("org.freedesktop.hostname1", "/org/freedesktop/hostname1");
    service.call::<_, ()>("org.freedesktop.hostname1", "SetStaticHostname", (host.as_str(), true))?;
    // The one that people read, only if it says something else. Permission has just been given.
    let pretty = if name == host { "" } else { name };
    let _ = service.call::<_, ()>("org.freedesktop.hostname1", "SetPrettyHostname", (pretty, true));
    answer(&json!({"name": host}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_the_network() {
        assert_eq!(host("  Portátil de Peña! ").as_deref(), Some("portatil-de-pena"));
        assert_eq!((host("¿?"), host("a--b-")), (None, Some("a-b".into())));
    }

    #[test]
    fn the_report_says_nothing_private() {
        let i = json!({"system": "Liminal OS", "name": "equipo-de-gonzales", "graphics": ["AMD X"], "memory": 8u64 << 30});
        let r = report(&i, true);
        assert!(r.contains("Memoria: 8.0 GB") && r.contains("AMD X") && !r.contains("gonzales"));
        assert!(report(&i, false).contains("Memory: 8.0 GB"));
    }
}
