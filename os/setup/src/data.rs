//! What the window offers.
use crate::{Res, boot, cards, disks, extras, signing, sys::ask, ui};
use serde_json::{Value, json};
use std::{collections::HashMap, fs, path::Path};

const KEYBOARDS: &str = "/usr/share/X11/xkb/rules/base.lst";
const LOCALES: &str = "/usr/share/i18n/SUPPORTED";
const LOCALE_FILES: &str = "/usr/share/i18n/locales";
const ZONES: &str = "/usr/share/zoneinfo/tzdata.zi";
const ZONE_TABLE: &str = "/usr/share/zoneinfo/zone.tab";

fn read(path: &str) -> Res<String> {
    fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

/// Keyboards of X, as `(key, name)`.
#[derive(Default)]
pub struct Keyboards {
    pub models: Vec<(String, String)>,
    pub layouts: Vec<(String, String)>,
    /// `(layout, key, name)`
    pub variants: Vec<(String, String, String)>,
}

impl Keyboards {
    pub fn read() -> Res<Self> {
        Ok(Self::parse(&read(KEYBOARDS)?))
    }

    fn parse(text: &str) -> Self {
        let (mut k, mut section) = (Keyboards::default(), "");
        for l in text.lines() {
            if let Some(s) = l.strip_prefix("! ") {
                section = s.trim();
                continue;
            }
            let Some((key, name)) = l.trim().split_once(char::is_whitespace) else { continue };
            let (key, name) = (key.to_owned(), name.trim());
            match section {
                "model" => k.models.push((key, name.into())),
                "layout" => k.layouts.push((key, name.into())),
                "variant" => {
                    if let Some((layout, name)) = name.split_once(": ") {
                        k.variants.push((layout.into(), key, name.into()));
                    }
                }
                _ => {}
            }
        }
        k
    }
}

/// The translations that the keyboard package brings, which are those that desktops show.
fn translations(domain: &str) -> HashMap<String, String> {
    let read = |lang: &str| parse_mo(&fs::read(format!("/usr/share/locale/{lang}/LC_MESSAGES/{domain}.mo")).ok()?);
    match ui::other() {
        Some("pt") => read("pt_BR"),
        Some("zh") => read("zh_CN"),
        Some(lang) => read(lang),
        None if ui::english() => None,
        None => read("es").map(mend),
    }
    .unwrap_or_default()
}

/// Misprints of the Spanish catalogue of keyboards, wherever they appear.
const MISPRINTS: [(&str, &str); 32] = [
    ("  ", " "),
    (" )", ")"),
    ("Arabe ", "árabe "),
    ("Azerbaijaní", "Azerbaiyano"),
    ("Azerbajaní", "Azerbaiyano"),
    ("Breton ", "Bretón "),
    ("Cuvash", "Chuvash"),
    ("EE. UU,", "EE. UU.,"),
    ("EEUU", "EE. UU."),
    ("Escosés", "escocés"),
    ("Faroés", "Feroés"),
    ("Gagaúzia", "Gagauzo"),
    ("Indonés ", "Indonesio "),
    ("Inálambrico", "inalámbrico"),
    ("KaPaGa", "KaGaPa"),
    ("Portatil", "Portátil"),
    ("Sirio", "Siríaco"),
    ("Tajico", "Tayiko"),
    ("Tamilnet ' 99", "TamilNet '99"),
    ("Turkmenistano", "Turcomano"),
    ("Uzbeco", "Uzbeko"),
    ("YAZERTY", "YAZHERTY"),
    ("ingeniaria", "ingeniería"),
    ("(Checo,", "(Chequia,"),
    ("(Iran)", "(Irán)"),
    ("(Irán latino", "(Irán, latino"),
    ("(Iraq)", "(Irak)"),
    ("(Mali", "(Malí"),
    ("(Noruego,", "(Noruega,"),
    ("(Suizo", "(Suiza"),
    (",alternativo", ", alternativo"),
    (",internacional", ", internacional"),
];

/// Names that the catalogue has wrong as a whole: another language, or the same as their neighbour.
const MISTAKES: [(&str, &str); 19] = [
    ("Abkhazian (Russia)", "Abjasio (Rusia)"),
    ("Arabic (Morocco)", "Árabe (Marruecos)"),
    ("Bangla", "Bengalí"),
    ("Berber (Algeria, Latin)", "Bereber (Argelia, latino)"),
    ("Berber (Algeria, Tifinagh)", "Bereber (Argelia, tifinagh)"),
    ("Bosnian (US, with Bosnian digraphs)", "Bosnio (EE. UU., con dígrafos bosnios)"),
    ("Croatian (US, with Croatian digraphs)", "Croata (EE. UU., con dígrafos croatas)"),
    ("English (UK, Colemak-DH)", "Inglés (RU, Colemak-DH)"),
    ("German (dead tilde)", "Alemán (tilde muerta)"),
    ("Indonesian (Latin)", "Indonesio (latino)"),
    ("Japanese", "Japonés"),
    ("Japanese 106-key", "Japonés 106 teclas"),
    ("Marathi (enhanced InScript)", "Maratí (Inscript mejorado)"),
    ("PinePhone Keyboard", "Teclado PinePhone"),
    ("Russian (Sweden, phonetic)", "Ruso (Suecia, fonético)"),
    ("SteelSeries Apex 300 (Apex RAW)", "SteelSeries Apex 300 (Apex RAW)"),
    ("Truly Ergonomic 227", "Truly Ergonomic 227"),
    ("Truly Ergonomic 229", "Truly Ergonomic 229"),
    ("Vietnamese (France)", "Vietnamita (Francia)"),
];

fn mend(mut words: HashMap<String, String>) -> HashMap<String, String> {
    for name in words.values_mut() {
        for (wrong, right) in MISPRINTS {
            if name.contains(wrong) {
                *name = name.replace(wrong, right);
            }
        }
    }
    words.extend(MISTAKES.map(|(key, name)| (key.to_owned(), name.to_owned())));
    words
}

/// GNU gettext: two tables of (length, position), of originals and translations.
fn parse_mo(b: &[u8]) -> Option<HashMap<String, String>> {
    let n = |at: usize| Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    let text = |at: usize| {
        let (len, from) = (n(at)?, n(at + 4)?);
        String::from_utf8(b.get(from..from.checked_add(len)?)?.to_vec()).ok()
    };
    if n(0)? != 0x9504_12de {
        return None;
    }
    let (count, from, to) = (n(8)?, n(12)?, n(16)?);
    (0..count.min(100_000)).map(|i| Some((text(from + i * 8)?, text(to + i * 8)?))).collect()
}

/// Names that a new user can't have: those of the users of the system, and those of its groups, as each user gets a group
/// with the same name. Those of the live session will not be in the installed one.
pub fn taken_names() -> Vec<String> {
    let files = ["/etc/passwd", "/etc/group"].map(|f| fs::read_to_string(f).unwrap_or_default());
    let mut names: Vec<String> =
        files.iter().flat_map(|f| f.lines()).filter_map(|l| l.split(':').next()).map(str::to_owned).collect();
    names.retain(|n| !n.is_empty() && n != "liminal");
    names.sort_unstable();
    names.dedup();
    names
}

pub fn locales() -> Res<Vec<String>> {
    Ok(read(LOCALES)?
        .lines()
        .filter_map(|l| l.strip_suffix(" UTF-8"))
        .filter(|l| l.ends_with(".UTF-8") && *l != "C.UTF-8")
        .map(str::to_owned)
        .collect())
}

/// The name of a language in that language: «Español (Perú)». Those that do not say it are not offered.
fn locale_name(key: &str, file: &impl Fn(&str) -> Option<String>) -> Option<String> {
    let base = key.split('.').next().unwrap_or(key);
    let value = |field: &str| locale_field(base, field, file, 0);
    let (lang, country) = (value("lang_name").or_else(|| value("language"))?, value("country_name"));
    let mut c = lang.chars();
    let lang = c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect());
    Some(match country.or_else(|| value("territory")) {
        Some(c) => format!("{lang} ({c})"),
        None => lang,
    })
}

fn locale_field(name: &str, field: &str, file: &impl Fn(&str) -> Option<String>, depth: u8) -> Option<String> {
    let text = file(name)?;
    let quoted = |l: &str| l.split('"').nth(1).map(unescape).filter(|v| !v.is_empty());
    if let Some(l) = text.lines().find(|l| l.strip_prefix(field).is_some_and(|r| r.starts_with(char::is_whitespace))) {
        return quoted(l);
    }
    // The section can be that of another file.
    let section = if field == "language" || field == "territory" { "LC_IDENTIFICATION" } else { "LC_ADDRESS" };
    let copy = text.lines().skip_while(|l| l.trim() != section).skip(1).find(|l| !l.trim().is_empty())?;
    let other = copy.trim().strip_prefix("copy").and_then(quoted)?;
    if depth < 4 { locale_field(&other, field, file, depth + 1) } else { None }
}

/// `<U00F1>` is ñ.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((before, after)) = rest.split_once("<U") {
        out += before;
        let c = after.split_once('>').and_then(|(n, r)| Some((char::from_u32(u32::from_str_radix(n, 16).ok()?)?, r)));
        let Some((c, r)) = c else {
            out += "<U";
            rest = after;
            continue;
        };
        out.push(c);
        rest = r;
    }
    out + rest
}

/// Zones `Z name …` and links `L target name`: all the valid names.
pub fn zone_names() -> Res<Vec<String>> {
    Ok(read(ZONES)?
        .lines()
        .filter_map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
            ["Z", name, ..] | ["L", _, name] => Some(name.to_owned()),
            _ => None,
        })
        .filter(|z| (z.contains('/') && !z.starts_with("Etc/")) || z == "UTC")
        .collect())
}

/// The zones of the map: country, coordinates and name.
fn zones(table: &str) -> Vec<Value> {
    let one = |l: &str| {
        let mut f = l.split('\t');
        let (country, place, name) = (f.next()?, f.next()?, f.next()?);
        let cut = place.get(1..)?.find(['+', '-'])? + 1;
        Some(json!({ "key": name, "lat": degrees(&place[..cut], 2)?, "lon": degrees(&place[cut..], 3)?, "country": country }))
    };
    let mut v: Vec<Value> = table.lines().filter(|l| !l.starts_with('#')).filter_map(one).collect();
    v.sort_by(|a, b| a["key"].as_str().cmp(&b["key"].as_str()));
    v.push(json!({ "key": "UTC", "lat": 0, "lon": 0, "country": "" }));
    v
}

/// `-1203` or `-0770300`: sign, degrees with `digits` digits, minutes and maybe seconds.
fn degrees(s: &str, digits: usize) -> Option<f64> {
    let (sign, n) = (if s.starts_with('-') { -1.0 } else { 1.0 }, s.get(1..)?);
    let part = |from: usize, to: usize| n.get(from..to).map_or(Some(0.0), |p| p.parse::<f64>().ok());
    let v = n.get(..digits)?.parse::<f64>().ok()? + part(digits, digits + 2)? / 60.0 + part(digits + 2, digits + 4)? / 3600.0;
    Some((sign * v * 10_000.0).round() / 10_000.0)
}

const CONSOLE: &str = "/usr/share/systemd/kbd-model-map";

/// The keyboard of the text console that matches one of X, which is what the encrypted disk's password is typed with.
pub fn console(layout: &str, variant: &str) -> String {
    console_in(&fs::read_to_string(CONSOLE).unwrap_or_default(), layout, variant)
}

fn console_in(map: &str, layout: &str, variant: &str) -> String {
    let rows =
        || map.lines().filter(|l| !l.starts_with('#')).map(|l| l.split_whitespace().collect::<Vec<_>>()).filter(|r| r.len() > 3);
    let wanted = if variant.is_empty() { "-" } else { variant };
    let same = rows().find(|r| r[1] == layout && r[3] == wanted);
    let plain = same.or_else(|| rows().find(|r| r[1] == layout && r[3] == "-")).or_else(|| rows().find(|r| r[1] == layout));
    // The console has no keyboard for some alphabets; with those, two together: `us,ru`.
    plain.or_else(|| rows().find(|r| r[1].split(',').any(|l| l == layout))).map_or("us".into(), |r| r[0].to_owned())
}

/// Keyboards without Latin letters: a user name or a password could not be typed with them alone.
pub fn needs_latin(layout: &str) -> bool {
    let map = fs::read_to_string(CONSOLE).unwrap_or_default();
    let both =
        map.lines().filter_map(|l| l.split_whitespace().nth(1)).any(|x| x.contains(',') && x.split(',').any(|l| l == layout));
    let others = [
        "af", "am", "ara", "bd", "bg", "bt", "by", "dz", "et", "ge", "gr", "il", "in", "ir", "iq", "kg", "kh", "kz", "la", "lk",
        "ma", "mk", "mm", "mn", "mv", "np", "pk", "rs", "ru", "sy", "th", "tj", "ua",
    ];
    layout != "us" && (both || others.contains(&layout))
}

pub fn uefi() -> bool {
    Path::new("/sys/firmware/efi/efivars").is_dir()
}

/// How the firmware is with signatures.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Firmware {
    /// It does not know what Secure Boot is.
    None,
    Off,
    /// Off, and waiting for new keys.
    Setup,
    /// It only starts signed systems.
    On,
}

pub fn firmware() -> Firmware {
    // Four bytes of attributes and the value.
    let flag = |name: &str| {
        let file = format!("/sys/firmware/efi/efivars/{name}-8be4df61-93ca-11d2-aa0d-00e098032b8c");
        fs::read(file).ok().and_then(|b| b.get(4).map(|v| *v == 1))
    };
    firmware_of(flag("SecureBoot"), flag("SetupMode"))
}

fn firmware_of(on: Option<bool>, setup: Option<bool>) -> Firmware {
    match (on, setup) {
        (None, _) => Firmware::None,
        (Some(true), _) => Firmware::On,
        (_, Some(true)) => Firmware::Setup,
        _ => Firmware::Off,
    }
}

pub fn on_battery() -> bool {
    let supplies = || fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten().map(|d| d.path());
    let is = |p: &std::path::Path, file: &str, value: &str| fs::read_to_string(p.join(file)).is_ok_and(|t| t.trim() == value);
    supplies().any(|p| is(&p, "type", "Battery") && is(&p, "status", "Discharging"))
        && !supplies().any(|p| is(&p, "type", "Mains") && is(&p, "online", "1"))
}

/// What the disk says of itself; None if it says nothing, as many USB ones.
pub fn disk_healthy(disk: &str) -> Option<bool> {
    // It ends with an error for anything it finds, and what matters is what it writes.
    let out = ask("sh", &["-c", "smartctl --json --health \"$1\" || true", "sh", disk]).ok()?;
    healthy(&out)
}

fn healthy(json: &str) -> Option<bool> {
    serde_json::from_str::<Value>(json).ok()?["smart_status"]["passed"].as_bool()
}

pub fn online() -> bool {
    std::process::Command::new("nmcli")
        .args(["--wait", "6", "-t", "networking", "connectivity", "check"])
        .output()
        .is_ok_and(|o| o.stdout.starts_with(b"full"))
}

fn ram() -> u64 {
    let info = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kib = info.lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    kib.unwrap_or(0) * 1024
}

/// The kinds are the ones that the window knows: `nvidia`, `nvidia-580`, `nvidia-legacy`, `amd`, `intel` and `other`. `offer`: this
/// image can install the driver of NVIDIA that it needs.
fn gpus() -> Vec<Value> {
    let names = ask("lspci", &["-Dmm"]).unwrap_or_default();
    let all = cards();
    let one = |c: &cards::Card| {
        // The 580 series is only in our repository, and an image without its key and its server cannot reach it.
        let offer = cards::wanted(&all) == Some(c.kind()) && (c.kind() == "nvidia" || Path::new(OWN_SERVERS).is_file());
        json!({ "name": cards::name(&names, &c.slot), "driver": c.kind(), "offer": offer })
    };
    all.iter().map(one).collect()
}

/// It comes with `liminal-keyring`.
pub const OWN_SERVERS: &str = "/etc/pacman.d/liminal-mirrorlist";

pub fn cards() -> Vec<cards::Card> {
    cards::read(Path::new(cards::DEVICES))
}

pub fn data() -> Res<Value> {
    let keyboards = Keyboards::read()?;
    let words = translations("xkeyboard-config");
    let say = |s: &str| words.get(s).filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| s.to_owned());
    let mut variants: HashMap<&str, Vec<Value>> = HashMap::new();
    for (layout, key, name) in &keyboards.variants {
        variants.entry(layout).or_default().push(json!({ "key": key, "name": say(name) }));
    }
    let layouts: Vec<Value> = keyboards
        .layouts
        .iter()
        .filter(|(k, _)| k != "custom") // A file that the user writes
        .map(|(k, n)| json!({ "key": k, "name": say(n), "variants": variants.remove(k.as_str()).unwrap_or_default() }))
        .collect();
    let models: Vec<Value> = keyboards.models.iter().map(|(k, n)| json!({ "key": k, "name": say(n) })).collect();
    let file = |name: &str| fs::read_to_string(Path::new(LOCALE_FILES).join(name)).ok();
    let locales: Vec<Value> =
        locales()?.iter().filter_map(|k| Some(json!({ "key": k, "name": locale_name(k, &file)? }))).collect();
    let (disks, online) = std::thread::scope(|s| {
        let online = s.spawn(online);
        (disks::list(), online.join().unwrap_or(false))
    });
    Ok(json!({
        "uefi": uefi(),
        "secureBoot": match firmware() {
            Firmware::None => "none",
            Firmware::Off => "off",
            Firmware::Setup => "setup",
            Firmware::On => "on",
        },
        "canSign": signing::possible(),
        "online": online,
        "ram": ram(),
        "min": disks::MIN,
        "disks": disks?,
        "locales": locales,
        "models": models,
        "layouts": layouts,
        "zones": zones(&read(ZONE_TABLE)?),
        "bootloaders": boot::available(),
        "filesystems": disks::ROOTS.iter().filter(|f| disks::can_format(f)).collect::<Vec<_>>(),
        "gpus": gpus(),
        "taken": taken_names(),
        "packages": extras::GROUPS.iter().map(extras::Group::json).collect::<Vec<_>>(),
        "sizes": extras::sizes(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_keyboard() {
        let map = "# x\nes-dvorak es m dvorak -\nes es m - -\nla-latin1 latam m - -\nruwin us,ru m - -\nmk mk,us m - -\n";
        for (x, v, c) in [
            ("es", "", "es"),
            ("es", "dvorak", "es-dvorak"),
            ("es", "cat", "es"),
            ("latam", "", "la-latin1"),
            ("mk", "", "mk"),
            ("ru", "", "ruwin"),
            ("no-existe", "", "us"),
        ] {
            assert_eq!(console_in(map, x, v), c);
        }
    }

    #[test]
    fn signatures() {
        assert_eq!(firmware_of(None, None), Firmware::None);
        assert_eq!(firmware_of(Some(false), Some(true)), Firmware::Setup);
        assert_eq!(firmware_of(Some(false), None), Firmware::Off);
        assert_eq!(firmware_of(Some(true), Some(true)), Firmware::On);
    }

    #[test]
    fn keyboards() {
        let k = Keyboards::parse(
            "! model\n  pc105  Generic 105-key PC\n\n! layout\n  es   Spanish\n! variant\n  cat  es: Catalan (Spain, with x)\n! option\n  a b\n",
        );
        assert_eq!(k.models, [("pc105".into(), "Generic 105-key PC".into())]);
        assert_eq!((k.layouts.len(), k.variants[0].2.as_str()), (1, "Catalan (Spain, with x)"));
    }

    #[test]
    fn names() {
        let file = |n: &str| {
            Some(match n {
                "es_PE" => "LC_ADDRESS\ncountry_name \"Per<U00FA>\"\nlang_name     \"español\"\nEND LC_ADDRESS\n".to_owned(),
                "quz_PE" => "LC_IDENTIFICATION\nlanguage \"Quechua\"\nLC_ADDRESS\n\ncopy \"es_PE\"\n".to_owned(),
                "loop" => "LC_ADDRESS\ncopy \"loop\"\n".to_owned(),
                _ => return None,
            })
        };
        assert_eq!(locale_name("es_PE.UTF-8", &file).as_deref(), Some("Español (Perú)"));
        assert_eq!(locale_name("quz_PE.UTF-8", &file).as_deref(), Some("Español (Perú)"));
        assert_eq!(locale_name("loop.UTF-8", &file), None);
        assert_eq!(locale_name("xx.UTF-8", &file), None);
    }

    #[test]
    fn map() {
        let v = zones("# x\nPE\t-1203-07703\tAmerica/Lima\nAQ\t-690022+0393524\tAntarctica/Syowa\tSyowa\nrota\n");
        assert_eq!(v.len(), 3);
        assert_eq!(
            (v[0]["lat"].as_f64(), v[0]["lon"].as_f64(), v[0]["country"].as_str()),
            (Some(-12.05), Some(-77.05), Some("PE"))
        );
        assert_eq!((v[1]["lat"].as_f64(), v[1]["lon"].as_f64()), (Some(-69.0061), Some(39.59)));
    }

    #[test]
    fn gettext() {
        let mut b = vec![];
        for n in [0x9504_12deu32, 0, 1, 28, 36, 0, 0, 2, 44, 3, 46] {
            b.extend(n.to_le_bytes());
        }
        b.extend(b"hihey");
        assert_eq!(parse_mo(&b).unwrap()["hi"], "hey");
        assert!(parse_mo(&b[..40]).is_none() && parse_mo(b"").is_none());
    }

    #[test]
    fn misprints() {
        let words = [
            ("Arabic (Morocco)", "Árabbe (Marruecos)"),
            ("German (Switzerland)", "Alemán (Suizo)"),
            ("Dutch (US)", "Holandés (EEUU)"),
        ];
        let words = mend(words.map(|(k, n)| (k.to_owned(), n.to_owned())).into());
        assert_eq!(words["Arabic (Morocco)"], "Árabe (Marruecos)");
        assert_eq!(words["German (Switzerland)"], "Alemán (Suiza)");
        assert_eq!(words["Dutch (US)"], "Holandés (EE. UU.)");
        assert_eq!(words["Japanese"], "Japonés");
    }

    #[test]
    fn health() {
        assert_eq!(healthy(r#"{"smart_status":{"passed":false}}"#), Some(false));
        assert_eq!(healthy(r#"{"smart_status":{"passed":true}}"#), Some(true));
        assert_eq!((healthy(r#"{"smartctl":{"exit_status":2}}"#), healthy("")), (None, None));
    }
}
