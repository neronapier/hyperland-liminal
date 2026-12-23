//! Language and formats of the system, through systemd-localed, which also prepares the language.
use crate::{
    cli::{Command, opt},
    util::*,
};
use serde_json::{Value, json};
use std::{collections::HashSet, fs};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system locale",
        about: "Idioma y formatos del sistema, y los que se pueden elegir, en JSON",
        run: |_| status(),
        ..Command::BASE
    },
    Command {
        name: "system locale set",
        args: "<idioma>",
        about: "Cambia el idioma del sistema (es_PE.UTF-8); vale desde el siguiente inicio de sesión",
        options: &[opt(&["--formats"], "<idioma>", "región de las fechas, los números y las monedas")],
        run: |a| {
            let language = a.rest[0].as_str();
            let formats = a.value("--formats").unwrap_or(language);
            let all = available();
            if let Some(bad) = [language, formats].iter().find(|l| !all.iter().any(|x| x == *l)) {
                return Err(format!("no existe el idioma {bad}"));
            }
            let mut new = vec![format!("LANG={language}")];
            if formats != language {
                new.extend(FORMATS.iter().map(|f| format!("{f}={formats}")));
            }
            let bus = Bus::system()?;
            bus.object(SERVICE, PATH).call::<_, ()>(SERVICE, "SetLocale", (new, true))?;
            Ok(0)
        },
        ..Command::BASE
    },
];

const SERVICE: &str = "org.freedesktop.locale1";
const PATH: &str = "/org/freedesktop/locale1";
const FORMATS: &[&str] =
    &["LC_TIME", "LC_NUMERIC", "LC_MONETARY", "LC_MEASUREMENT", "LC_PAPER", "LC_ADDRESS", "LC_TELEPHONE", "LC_NAME"];

/// The languages of the C library in UTF-8, and C.UTF-8.
fn available() -> Vec<String> {
    let text = fs::read_to_string("/usr/share/i18n/SUPPORTED").unwrap_or_default();
    let mut all: Vec<String> =
        text.lines().filter_map(|l| l.split_once(' ')).filter(|l| l.1.trim() == "UTF-8").map(|l| l.0.to_owned()).collect();
    all.sort();
    all.dedup();
    all
}

fn status() -> Res<i32> {
    let bus = Bus::system()?;
    let now: Vec<String> = bus.object(SERVICE, PATH).get(SERVICE, "Locale").unwrap_or_default();
    let get = |k: &str| now.iter().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or_default().to_owned();
    let language = Some(get("LANG")).filter(|l| !l.is_empty()).unwrap_or_else(|| "C.UTF-8".into());
    let formats = Some(get("LC_TIME")).filter(|l| !l.is_empty()).unwrap_or_else(|| language.clone());
    // `locale -a` writes es_PE.utf8.
    let same = |l: &str| l.to_lowercase().replace("utf-8", "utf8");
    let ready: HashSet<String> = output("locale", &["-a"]).unwrap_or_default().lines().map(same).collect();
    let all: Vec<Value> = available().into_iter().map(|l| json!({"ready": ready.contains(&same(&l)), "id": l})).collect();
    // What this session uses: it differs after a change, until the next login.
    let session = std::env::var("LANG").unwrap_or_default();
    answer(&json!({"language": language, "formats": formats, "session": session, "available": all}))
}
