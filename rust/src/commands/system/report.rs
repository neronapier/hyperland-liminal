//! What is needed to ask for help with a failure, in one text: the interface shows it before saving it, and nobody sends it.
//! It is for a public place, so whatever says who, where or which computer is taken out of it, also from the log.
use super::{encryption, health};
use crate::{
    cli::{Args, Command},
    util::*,
};
use regex::{Captures, Regex};
use serde_json::{Value, json};
use std::{collections::HashMap, fs, path::PathBuf};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system report",
        about: "Informe de errores: versiones, servicios fallidos, cierres y registro reciente, sin datos privados",
        run: |_| {
            print!("{}", clean(&gather(), &private()));
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system report save",
        about: "Guarda en Documentos el informe que llega por la entrada estándar, y dice dónde",
        run: save,
        ..Command::BASE
    },
    Command {
        name: "system report setup",
        args: "<memoria>",
        about: "Guarda en una memoria USB el informe con el registro del instalador; {words} por la entrada estándar: lo que también es privado",
        options: encryption::OTHER,
        run: save_setup,
        ..Command::BASE
    },
];

/// Where `liminal-setup` writes all that it does.
const SETUP: &str = "/var/log/liminal-setup.log";

fn say<'a>(es: &'a str, en: &'a str) -> &'a str {
    if language().starts_with("es") { es } else { en }
}

/// The last lines of a text, each one of a reasonable length.
fn tail(text: &str, most: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let cut = |l: &&str| if l.chars().count() > 400 { l.chars().take(400).collect::<String>() + "…" } else { (*l).to_owned() };
    lines[lines.len().saturating_sub(most)..].iter().map(cut).collect::<Vec<_>>().join("\n")
}

/// The same message many times is said once, with how many. `start`: how many words change each time.
fn together(text: &str, start: usize) -> String {
    let mut out: Vec<(String, usize)> = vec![];
    let numbers = Regex::new(r"\[\d+\]|\d+").expect("expresión fija");
    let mut seen: HashMap<String, usize> = HashMap::new();
    for l in text.lines() {
        let what = l.split_whitespace().skip(start).collect::<Vec<_>>().join(" ");
        let what = numbers.replace_all(&what, "#").into_owned();
        match seen.get(&what) {
            Some(i) => out[*i].1 += 1,
            None => {
                seen.insert(what, out.len());
                out.push((l.to_owned(), 1));
            }
        }
    }
    out.into_iter().map(|(l, n)| if n > 1 { format!("{l}  (×{n})") } else { l }).collect::<Vec<_>>().join("\n")
}

fn gather() -> String {
    let mut out = String::new();
    let mut part = |title: &str, text: String| {
        let text = text.trim_end();
        out += &format!("## {title}\n{}\n\n", if text.is_empty() { say("Nada", "None") } else { text });
    };
    part(say("Equipo", "Computer"), super::about::summary());
    let cards = output("lspci", &["-k"]).unwrap_or_default();
    part(say("Tarjetas y sus controladores", "Cards and their drivers"), drivers(&cards));
    let disks = health::disks(false).unwrap_or_default();
    let disk = |d: &Value| {
        let why = d["why"].as_str().filter(|w| !w.is_empty()).map(|w| format!(" ({w})")).unwrap_or_default();
        format!("{}: {}{why}", d["name"].as_str().unwrap_or_default(), d["state"].as_str().unwrap_or_default())
    };
    if !disks.is_empty() {
        part(say("Salud de los discos", "Disk health"), disks.iter().map(disk).collect::<Vec<_>>().join("\n"));
    }
    let failed = |user: &[&str]| {
        let units = output("systemctl", &[user, &["--failed", "--plain", "--no-legend", "--no-pager"]].concat());
        units.unwrap_or_default()
    };
    part(say("Servicios fallidos", "Failed services"), format!("{}\n{}", failed(&[]), failed(&["--user"])).trim().to_owned());
    let crashes = output("coredumpctl", &["list", "--json=short", "-n", "25"]).unwrap_or_default();
    part(say("Programas que se han cerrado solos", "Programs that crashed"), dumps(&crashes));
    let journal = |args: &[&str]| {
        output("journalctl", &[args, &["--no-hostname", "--no-pager", "-q", "-o", "short"]].concat()).unwrap_or_default()
    };
    part(
        say("Fin del arranque anterior", "End of the previous start"),
        tail(&together(&journal(&["-b", "-1", "-p", "err", "-n", "200"]), 3), 40),
    );
    part(
        say("Avisos del sistema desde que se encendió", "Warnings of the system since it started"),
        tail(&together(&journal(&["-b", "-p", "warning", "-n", "1000"]), 3), 200),
    );
    let umbra = output("qs", &["log", "-c", "ii", "--no-color", "-t", "1000"]).unwrap_or_default();
    let bad: Vec<&str> =
        umbra.lines().filter(|l| ["WARN", "ERROR", "FATAL"].iter().any(|k| l.trim_start().starts_with(k))).collect();
    part(say("Avisos de Umbra", "Warnings of Umbra"), tail(&together(&bad.join("\n"), 1), 60));
    let packages = fs::read_to_string("/var/log/pacman.log").unwrap_or_default();
    let done: Vec<&str> =
        packages.lines().filter(|l| l.contains("[ALPM] ") && !l.contains("transaction ") && !l.contains("running ")).collect();
    part(say("Últimos cambios de programas", "Last changes of programs"), tail(&done.join("\n"), 40));
    out.trim_end().to_owned() + "\n"
}

/// From `lspci -k`, only the cards in which a driver makes a difference.
fn drivers(text: &str) -> String {
    let kinds = [
        "VGA",
        "3D controller",
        "Display controller",
        "Network controller",
        "Ethernet controller",
        "Audio device",
        "Multimedia audio",
    ];
    let mut on = false;
    let mut out = vec![];
    for l in text.lines() {
        if !l.starts_with(char::is_whitespace) {
            on = kinds.iter().any(|k| l.contains(k));
            if on {
                out.push(l.split_once(' ').map_or(l, |x| x.1).to_owned());
            }
        } else if on
            && let Some(d) = l.trim().strip_prefix("Kernel driver in use: ")
            && let Some(last) = out.last_mut()
        {
            *last += &format!(" → {d}");
        }
    }
    if let Ok(v) = fs::read_to_string("/sys/module/nvidia/version") {
        out.push(format!("NVIDIA {}", v.trim()));
    }
    out.join("\n")
}

/// Of each program, how many times and the last one.
fn dumps(text: &str) -> String {
    let all: Value = serde_json::from_str(text).unwrap_or_default();
    let mut found: Vec<(String, u64, usize)> = vec![];
    for d in items(&all) {
        let signal = d["sig"].as_u64().unwrap_or(0);
        let what = format!("{} ({} {signal})", d["exe"].as_str().unwrap_or("?"), say("señal", "signal"));
        let time = d["time"].as_u64().unwrap_or(0);
        match found.iter_mut().find(|f| f.0 == what) {
            Some(f) => (f.1, f.2) = (f.1.max(time), f.2 + 1),
            None => found.push((what, time, 1)),
        }
    }
    let line = |(what, time, n): &(String, u64, usize)| format!("{} {what} ×{n}", date((time / 1_000_000) as i64));
    found.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn date(seconds: i64) -> String {
    let mut buf = [0u8; 32];
    // SAFETY: `t` and `buf` outlive the calls, and strftime is told the size of `buf`.
    let n = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut t);
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), c"%Y-%m-%d %H:%M".as_ptr(), &t)
    };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

/// What this computer calls its things: (what, what is written instead).
pub(super) type Private = Vec<(String, &'static str)>;

const USER: &str = "[usuario]";
const HOST: &str = "[equipo]";
const WIFI: &str = "[wifi]";
const SERIAL: &str = "[serie]";
const DEVICE: &str = "[aparato]";

/// Names of computers and disks that say nothing of anybody. The first is also that of the program.
const USUAL: [&str; 15] = [
    "liminal",
    "liminal os",
    "liminal-os",
    "archlinux",
    "arch",
    "localhost",
    "linux",
    "windows",
    "system",
    "root",
    "boot",
    "home",
    "data",
    "efi",
    "esp",
];

pub(super) fn private() -> Private {
    let mut out: Private = vec![];
    let accounts = fs::read_to_string("/etc/passwd").unwrap_or_default();
    for l in accounts.lines() {
        let f: Vec<&str> = l.split(':').collect();
        let [account, _, uid, _, name, ..] = f[..] else { continue };
        if !uid.parse::<u32>().is_ok_and(|u| (1000..60_000).contains(&u)) {
            continue;
        }
        // That of the USB stick has the name of the system, and it is nobody.
        if account == "liminal" {
            continue;
        }
        out.push((account.to_owned(), USER));
        let name = name.split(',').next().unwrap_or_default();
        out.push((name.to_owned(), USER));
        out.extend(name.split_whitespace().filter(|w| w.chars().count() > 2).map(|w| (w.to_owned(), USER)));
    }
    let file = |p: &str| fs::read_to_string(p).unwrap_or_default().trim().to_owned();
    let hosts = [file("/etc/hostname"), file("/proc/sys/kernel/hostname"), super::about::pretty_name()];
    out.extend(hosts.into_iter().map(|h| (h, HOST)));
    out.extend(networks().into_iter().map(|n| (n, WIFI)));
    if let Ok(bus) = Bus::system() {
        for faces in health::objects(&bus).unwrap_or_default().values() {
            for k in ["Serial", "WWN"] {
                out.push((faces["org.freedesktop.UDisks2.Drive"][k].as_str().unwrap_or_default().to_owned(), SERIAL));
            }
            let block = &faces["org.freedesktop.UDisks2.Block"];
            out.push((block["IdUUID"].as_str().unwrap_or_default().to_owned(), SERIAL));
            out.push((block["IdLabel"].as_str().unwrap_or_default().to_owned(), DEVICE));
        }
        // «Auriculares de Alberto». Not started just for this.
        if bus.owner("org.bluez").is_some() {
            out.extend(bluetooth(&bus).into_iter().map(|n| (n, DEVICE)));
        }
    }
    for (dir, name) in [("/sys/bus/usb/devices", "serial"), ("/sys/class/power_supply", "serial_number")] {
        for d in fs::read_dir(dir).into_iter().flatten().flatten() {
            out.push((file(&d.path().join(name).to_string_lossy()), SERIAL));
        }
    }
    out.extend(monitors().iter().filter_map(|m| Some((m["serial"].as_str()?.to_owned(), SERIAL))));
    let kernel = file("/proc/sys/kernel/osrelease");
    out.retain(|(word, what)| *what == USER || !USUAL.contains(&word.trim().to_lowercase().as_str()));
    out.retain(|(word, what)| *what != SERIAL || is_serial(word.trim(), &kernel));
    out
}

/// The kernel gives its version, or the place where the card is, as the serial number of what it makes up itself, such as the
/// USB controllers. Both are needed to understand a failure.
fn is_serial(word: &str, kernel: &str) -> bool {
    let place = Regex::new(r"^[0-9a-f]{4,}:[0-9a-f]{2}:[0-9a-f]{2}\.[0-7]$").expect("expresión fija");
    word != kernel && !place.is_match(word)
}

fn bluetooth(bus: &Bus) -> Vec<String> {
    type All = HashMap<dbus::Path<'static>, HashMap<String, dbus::arg::PropMap>>;
    let root = bus.object("org.bluez", "/");
    let all =
        root.call::<_, (All,)>("org.freedesktop.DBus.ObjectManager", "GetManagedObjects", ()).map(|a| a.0).unwrap_or_default();
    let faces = all.values().flat_map(HashMap::values);
    faces.flat_map(|p| ["Alias", "Name"].map(|k| prop_str(p, k))).filter(|n| !n.is_empty()).collect()
}

/// The names of the Wi-Fi networks and VPN that are saved, and of the networks around.
fn networks() -> Vec<String> {
    let mut out = vec![];
    let saved = output("nmcli", &["-t", "-e", "no", "-f", "TYPE,NAME", "connection", "show"]).unwrap_or_default();
    for l in saved.lines() {
        if let Some((kind, name)) = l.split_once(':')
            && ["wireless", "vpn", "wireguard"].iter().any(|k| kind.contains(k))
        {
            out.push(name.to_owned());
        }
    }
    let seen = output("nmcli", &["-t", "-e", "no", "-f", "SSID", "device", "wifi", "list", "--rescan", "no"]).unwrap_or_default();
    out.extend(seen.lines().map(str::to_owned));
    out
}

/// Takes out of the text what is known to be private, and what looks like it.
pub(super) fn clean(text: &str, private: &Private) -> String {
    let mut text = shapes(text);
    let mut words: Vec<&(String, &str)> =
        private.iter().filter(|(w, _)| w.trim().chars().count() > 1 && !w.starts_with('[')).collect();
    // The longest first: a name can have another one inside.
    words.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    words.dedup_by(|a, b| a.0 == b.0);
    for (word, instead) in words {
        text = without(&text, word.trim(), instead);
    }
    text
}

/// Whole words only, without looking at capitals: «ana» is not in «analizar».
fn without(text: &str, word: &str, instead: &str) -> String {
    // The programs write spaces in several ways.
    let shape = regex::escape(word).replace(' ', r"(?:[ _+-]|\\x20|\\040|%20)");
    let Ok(find) = Regex::new(&format!("(?i){shape}")) else { return text.to_owned() };
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in find.find_iter(text) {
        let joined = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        if joined(text[..m.start()].chars().next_back()) || joined(text[m.end()..].chars().next()) {
            continue;
        }
        // Inside what has already been replaced.
        if text[..m.start()].ends_with('[') && text[m.end()..].starts_with(']') {
            continue;
        }
        out += &text[last..m.start()];
        out += instead;
        last = m.end();
    }
    out + &text[last..]
}

fn shapes(text: &str) -> String {
    let re = |s: &str| Regex::new(s).expect("expresión fija");
    // What follows a word that announces a secret, in the shapes of a setting, of JSON and of an argument.
    let secret = r#"(?i)((?:password|passwd|passphrase|psk|wep-key\d?|contraseña|token|secret|api[_-]?key|authorization|cookie|private[_-]?key)["']?\s*[=:]\s*(?:bearer\s+|basic\s+)?)("[^"\n]*"|'[^'\n]*'|[^\s,;}]+)"#;
    let mut text = re(secret).replace_all(text, "$1[contraseña]").into_owned();
    text = re(r"(?i)(--(?:password|token|secret|key)[ =])\S+").replace_all(&text, "$1[contraseña]").into_owned();
    text = re(r"(?i)\b(bearer|basic)\s+[\w+/=.-]{8,}").replace_all(&text, "$1 [contraseña]").into_owned();
    text = re(r"(\w+://)[^/\s@]+@").replace_all(&text, "$1[usuario]@").into_owned();
    // What an address asks for.
    text = re(r"(https?://[^\s?#'\x22]+)[?#][^\s'\x22]+").replace_all(&text, "$1?[…]").into_owned();
    text = re(r"[\w.+-]+@[\w-]+(\.[\w-]+)*\.[a-zA-Z]{2,}\b").replace_all(&text, mail).into_owned();
    // Networks that are neither saved nor around any more.
    text =
        re(r#"(?i)((?:\bssid|\bnetwork|\baccess point|\bconnection)\b\s*[=:]?\s*)(?:"[^"\n]*"|'[^'\n]*'|“[^”\n]*”|«[^»\n]*»)"#)
            .replace_all(&text, "$1'[wifi]'")
            .into_owned();
    text = re(r"(?i)\b(serial(?:\s?number|\s?no\.?)?|s/n)(\s*[=:]\s*)[^\s,;]+").replace_all(&text, "$1$2[serie]").into_owned();
    // The names that disks give themselves carry their serial number inside.
    text = re(r"(?i)\bnqn\.\S+").replace_all(&text, "nqn.[serie]").into_owned();
    text = re(r"(?i)\b(wwn-0x|wwn-|eui\.|naa\.)[0-9a-f]{8,}").replace_all(&text, "$1[serie]").into_owned();
    text = re(r"(/dev/disk/by-(?:id|label|partlabel)/)[^\s'\x22»),]+").replace_all(&text, "$1[serie]").into_owned();
    text = re(r"(?i)\b(imei|imsi|iccid|meid)(\s*[:=]?\s*)\d[\d -]{8,}").replace_all(&text, "$1$2[serie]").into_owned();
    // Those that people give to their disks, and to their telephones and headphones: «iPhone de Rosa», «Rosa's iPhone».
    text = re(r#"(?i)\b((?:part)?label(?:=|:\s*|\s+))("[^"\n]*"|'[^'\n]*'|\S+)( devid)"#)
        .replace_all(&text, "$1[aparato]$3")
        .into_owned();
    text = re(r#"(?i)\b((?:part)?label=)("[^"\n]*"|'[^'\n]*'|[^\s,;]+)"#).replace_all(&text, "$1[aparato]").into_owned();
    text = re(r"((?:\bProduct|\binput|\bManufacturer): [^\n]*?\b(?:de|of|von|di) )\p{Lu}[\p{L}’'-]+")
        .replace_all(&text, "$1[usuario]")
        .into_owned();
    text = re(r"((?:\bProduct|\binput|\bManufacturer): )\p{Lu}\p{L}+(['’]s )").replace_all(&text, "$1[usuario]$2").into_owned();
    // The folders again, as systemd writes them in the names of its units.
    text = re(r"\b(home|run-media|media|mnt)-[^\s/'\x22»]+\.(mount|automount|swap|device)\b")
        .replace_all(&text, "$1-[…].$2")
        .into_owned();
    text = re(r"\b(dev-disk-by)[^\s/'\x22»]+\.(device|swap)\b").replace_all(&text, "$1-[…].$2").into_owned();
    text = re(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b").replace_all(&text, "[id]").into_owned();
    text = re(r"(?i)\b(?:[0-9a-f]{2}[:_-]){5,19}[0-9a-f]{2}\b").replace_all(&text, "[mac]").into_owned();
    // Older ways of writing it: bluetooth «dev_AA_…» and the names of some network cards.
    text = re(r"(?i)(dev_)(?:[0-9a-f]{2}_){5}[0-9a-f]{2}").replace_all(&text, "$1[mac]").into_owned();
    text = re(r"\b(en|wl|ww)x[0-9a-f]{12}\b").replace_all(&text, "$1x[mac]").into_owned();
    text = re(r"(?i)\b((?:mac|addr|address)\b\s*[:=]?\s*)[0-9a-f]{12}\b").replace_all(&text, "$1[mac]").into_owned();
    text = re(r"\b\d{1,3}(?:\.\d{1,3}){3}\b").replace_all(&text, ip4).into_owned();
    text = re(r"(?i)(^|[^\w:])([0-9a-f]*:[0-9a-f:]*:[0-9a-f:.]*)(\w?)").replace_all(&text, ip6).into_owned();
    text = re(r"(?i)\b[\w-]+\.(local|lan|home|internal)\b").replace_all(&text, "[equipo].$1").into_owned();
    // Identifiers and keys: long, and with letters and numbers mixed.
    text = re(r"[A-Za-z0-9_+-]{24,}={0,2}").replace_all(&text, long).into_owned();
    // The names of the folders and files of each one say a lot. Those of settings are needed, and are always the same.
    text =
        re(r"(/home/|/run/media/|/media/|/mnt/)([^/\s:'\x22»)]+)((?:/[^\s:'\x22»),]*)?)").replace_all(&text, folder).into_owned();
    text
}

fn mail(c: &Captures) -> String {
    // `user@1000.service` and the like are not addresses.
    let units = ["service", "socket", "target", "timer", "mount", "slice", "scope", "device", "path", "swap"];
    if units.iter().any(|u| c[0].ends_with(&format!(".{u}"))) { c[0].to_owned() } else { "[correo]".into() }
}

fn ip4(c: &Captures) -> String {
    let own = |a: &std::net::Ipv4Addr| a.is_loopback() || a.is_unspecified() || a.is_broadcast();
    match c[0].parse::<std::net::Ipv4Addr>() {
        Ok(a) if !own(&a) => "[ip]".into(),
        _ => c[0].to_owned(),
    }
}

/// Between what comes before and the letter that says that it was not an address.
fn ip6(c: &Captures) -> String {
    let bare = c[2].trim_end_matches(['.', ':']);
    // One that ends in «::» has lost it.
    let valid = |t: &String| c[2].starts_with(t.as_str()) && t.parse::<std::net::Ipv6Addr>().is_ok();
    match [bare.to_owned(), format!("{bare}::")].into_iter().find(valid) {
        Some(t) if c[3].is_empty() && t != "::" && t != "::1" => format!("{}[ip]{}", &c[1], &c[2][t.len()..]),
        _ => c[0].to_owned(),
    }
}

fn long(c: &Captures) -> String {
    let t = &c[0];
    let has = |f: fn(&char) -> bool| t.chars().filter(f).count();
    let digits = has(char::is_ascii_digit);
    let hex = t.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    let mixed = has(char::is_ascii_uppercase) > 1 && has(char::is_ascii_lowercase) > 1 && !t.contains('_');
    let known = ["sk-", "ghp_", "gho_", "github_pat_", "hf_", "xox"].iter().any(|p| t.starts_with(p));
    if known || (digits > 2 && (hex || mixed)) { "[id]".into() } else { t.to_owned() }
}

fn folder(c: &Captures) -> String {
    let who = if &c[1] == "/home/" { USER } else { "[…]" };
    let rest = &c[3];
    let kept =
        &c[1] == "/home/" && (rest.starts_with("/.config/") || rest.starts_with("/.local/") || rest.starts_with("/.cache/"));
    format!("{}{who}{}", &c[1], if rest.len() < 2 || kept { rest } else { "/[…]" })
}

fn save(_: Args) -> Res<i32> {
    store(say("Informe de errores", "Error report"))
}

/// What arrives through the standard input, in a file of its own in Documents.
pub(super) fn store(title: &str) -> Res<i32> {
    let text = stdin_text()?;
    if text.trim().is_empty() {
        return Err("el informe está vacío".into());
    }
    let folder = output("xdg-user-dir", &["DOCUMENTS"]).map(PathBuf::from).filter(|d| d.is_absolute()).unwrap_or_else(home);
    let name = format!("{title} {}", now("%Y-%m-%d %H.%M"));
    let free = |n: u32| folder.join(if n == 1 { format!("{name}.txt") } else { format!("{name} ({n}).txt") });
    let file = (1..1000).map(free).find(|f| !f.exists()).ok_or("ya hay demasiados informes en esa carpeta")?;
    write(&file, text)?;
    answer(&json!({"path": file}))
}

/// When an installation or a repair fails, the log only exists until the computer is turned off.
fn save_setup(a: Args) -> Res<i32> {
    let asked = stdin_json().map_err(|_| "entrada no válida")?;
    let log = fs::read(SETUP).map_err(|e| format!("{SETUP}: {e}"))?;
    let log = tail(&String::from_utf8_lossy(&log), 6000);
    let text = format!("{}\n## {}\n{log}\n", gather(), say("Registro del instalador", "Log of the installer"));
    // What was typed in the installer is not of this session, which is that of the USB drive.
    let words: Vec<&str> = items(&asked["words"]).filter_map(Value::as_str).collect();
    let text = clean(&text, &typed(&words, private())).replace('\n', "\r\n");
    let base = format!("{} {}", say("Informe de Liminal OS", "Liminal OS report"), now("%Y-%m-%d %H.%M"));
    let bad = say("La memoria USB no ha guardado bien el informe", "The USB drive did not keep the report properly");
    encryption::in_drive(&a, |at| {
        encryption::write_new(at, &base, &text, bad)?.ok_or_else(|| "ya hay demasiados informes en esa memoria".to_owned())
    })
}

fn typed(words: &[&str], mut all: Private) -> Private {
    for w in words {
        all.push(((*w).to_owned(), USER));
        all.extend(w.split_whitespace().filter(|w| w.chars().count() > 2).map(|w| (w.to_owned(), USER)));
    }
    all.retain(|(w, _)| !USUAL.contains(&w.trim().to_lowercase().as_str()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Private {
        let all = [
            ("gonzales", USER),
            ("Alberto Gonzales Ñuñez", USER),
            ("Alberto", USER),
            ("Ñuñez", USER),
            ("portatil-de-casa", HOST),
            ("Casa Gonzales 5G", WIFI),
            ("FICT0002", SERIAL),
            ("a", WIFI),
            ("", WIFI),
        ];
        all.iter().map(|(w, i)| ((*w).to_owned(), *i)).collect()
    }

    #[test]
    fn nothing_private_is_left() {
        let log = r#"
dic 23 21:28:32 portatil-de-casa sddm[416]: session for ALBERTO (gonzales) opened, user-gonzales.slice
NetworkManager[1]: <info> device (wlan0): Activation: (wifi) connection 'Casa Gonzales 5G' has security, ssid="Bar Pepe"
wpa_supplicant: wlan0: Trying to associate with 3c:84:6a:11:22:33 (SSID='Cafetería «El Sol»' freq=2412 MHz)
dhcp4 (enp1s0): address=192.168.18.37 gateway 10.0.0.1, dns fe80::1c2d:3eff:fe4f:5a6b, 2001:db8::7%2 lo 127.0.0.1 ::1
usb 1-2: SerialNumber: AB12CD34EF  udisks drives/Disco_de_prueba_FICT0002 Casa_Gonzales_5G Casa\x20Gonzales\x205G
psk=clave-ficticia password: "otra clave ficticia" {"api_key":"zzz-yyy"} Authorization: Bearer abcdef123456 --token qwerty
failed to open /home/gonzales/Documentos/divorcio.odt: no, /home/gonzales/.config/hypr/hyprland.lua:3, /run/media/gonzales/FOTOS
https://gonzales:clave-ficticia@servidor.lan/x y https://a.example/b?correo=x&t=1 gonzales.alberto2026@gmail.com
root=UUID=57d7aaaa-0001-4000-8000-0123456789ab machine 0123456789abcdef0123456789abcdef dev_AA_BB_CC_DD_EE_FF enx001122334455
nvme nvme0: qid 0, subnqn nqn.2014.08.org.nvmexpress:144d144dS6FICT0W999 /dev/disk/by-id/ata-Prueba_S7FICT111-part1 wwn-0x5002538fa1b2c3d4 eui.0025388b01b2c3d4
BTRFS: device label VACACIONES devid 1 LABEL="Boda 2026" PARTLABEL=Nominas x home-rosa-Nominas.mount: Failed run-media-rosa-BODA.mount dev-disk-by\x2dlabel-BODA.device /mnt/nominas/a.ods
usb 1-3: Product: iPhone de Rosa input: Rosa's Buds as /devices/virtual IMEI: 356938035643809 addr 3c846a112233
ghp_abcdefghijklmnopqrstuvwxyz eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9 Ñuñez
"#;
        let r = clean(log, &known());
        let bad = [
            "gonzales",
            "alberto",
            "ñuñez",
            "portatil",
            "casa",
            "pepe",
            "cafeter",
            "3c:84",
            "192.168",
            "10.0.0",
            "fe80",
            "2001:db8",
            "ab12cd",
            "fict0002",
            "ficticia",
            "zzz",
            "abcdef1",
            "qwerty",
            "divorcio",
            "fotos",
            "servidor",
            "correo=",
            "57d7",
            "0123456789",
            "aa_bb",
            "001122",
            "ghp_",
            "eyj",
            "s6fict",
            "s7fict",
            "5002538",
            "0025388",
            "vacaciones",
            "boda",
            "nominas",
            "rosa",
            "3569380",
            "3c846a",
        ];
        for b in bad {
            assert!(!r.to_lowercase().contains(b), "{b}\n{r}");
        }
        // What is needed to understand it stays.
        for good in [
            "21:28:32",
            "sddm[416]",
            "wlan0",
            "enp1s0",
            "127.0.0.1",
            "::1",
            "freq=2412",
            ".config/hypr/hyprland.lua:3",
            "https://a.example/b",
            "nvme0: qid 0",
            "Product: iPhone de",
            "mount: Failed",
        ] {
            assert!(r.contains(good), "{good}\n{r}");
        }
    }

    #[test]
    fn what_was_typed_in_the_installer() {
        let log = "$ chroot useradd -c Pérez Juan -m juanp\n$ mount UUID=57D7-AAAA\nequipo-de-juanp linux /home/juanp\n";
        let r = clean(log, &typed(&["Pérez Juan", "juanp", "equipo-de-juanp", "linux", ""], vec![]));
        assert!(!r.contains("Juan") && !r.contains("Pérez") && !r.contains("juanp"), "{r}");
        assert!(r.contains("useradd") && r.contains(" linux "), "{r}");
    }

    #[test]
    fn the_rest_is_left_alone() {
        for t in [
            "kernel: pci 0000:01:00.0: [8086:1237] type 00 class 0x060000",
            "systemd[1]: user@1000.service: Failed with result 'exit-code'.",
            "Linux 7.3.9-arch1-1 nvidia 580.95.05 liminal 0.3.0-1",
            "WARN scene: @modules/common/widgets/StyledText.qml[12:5]: TypeError: Cannot read property 'x' of null",
            "[ALPM] upgraded xdg-desktop-portal-hyprland (1.3.11-1 -> 1.3.12-1)",
            "org.freedesktop.portal.Error.Failed::x std::string foo::bar",
            "libQt6WaylandEglClientHwIntegration.so.6",
            "analizar canal",
            "usb 1-2: Product: USB Receiver",
            "input: Logitech G Pro as /devices/pci0000:00/0000:00:14.0/usb1",
            "home.mount: Failed with result 'exit-code'. boot.mount",
            "error label not found; set label to x",
        ] {
            assert_eq!(clean(t, &vec![("ana".into(), USER), ("[x".into(), USER)]), t);
        }
    }

    #[test]
    fn what_the_kernel_makes_up_is_no_serial() {
        let kernel = "7.3.9-arch1-1";
        assert!(!is_serial(kernel, kernel) && !is_serial("0000:71:00.0", kernel));
        assert!(is_serial("S6Z1NF0W123456", kernel) && is_serial("0123456789ab", kernel));
    }

    #[test]
    fn repeated_lines_are_said_once() {
        let t = "dic 23 21:28:32 a[1]: x 5\ndic 23 21:28:33 a[2]: x 7\ndic 23 21:28:34 b: y";
        assert_eq!(together(t, 3), "dic 23 21:28:32 a[1]: x 5  (×2)\ndic 23 21:28:34 b: y");
        assert_eq!(tail("a\n\nb\nc", 2), "b\nc");
        assert_eq!(tail(&"x".repeat(500), 2).chars().count(), 401);
    }

    #[test]
    fn cards_with_their_driver() {
        let t = "00:02.0 VGA compatible controller: Intel X\n\tSubsystem: Y\n\tKernel driver in use: i915\n\tKernel modules: i915\n00:1f.0 ISA bridge: Z\n\tKernel driver in use: lpc\n";
        assert!(drivers(t).starts_with("VGA compatible controller: Intel X → i915"));
        assert!(!drivers(t).contains("lpc"));
        let d = dumps(
            r#"[{"time":1766000000000000,"sig":11,"exe":"/usr/bin/x"},{"time":1766000009000000,"sig":11,"exe":"/usr/bin/x"}]"#,
        );
        assert!(d.contains("/usr/bin/x") && d.ends_with("×2"), "{d}");
        assert_eq!(dumps(""), "");
    }
}
