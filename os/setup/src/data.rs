//! What the window offers.
use crate::{Res, disks};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub const LAYOUTS: &str = "/usr/share/X11/xkb/rules/base.lst";
const LOCALES: &str = "/usr/share/i18n/SUPPORTED";
const ZONES: &str = "/usr/share/zoneinfo/tzdata.zi";

fn read(path: &str) -> Res<String> {
    fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

/// Keyboards of X, `(key, name)`.
pub fn layouts() -> Res<Vec<(String, String)>> {
    let text = read(LAYOUTS)?;
    let section = text.lines().skip_while(|l| *l != "! layout").skip(1).take_while(|l| !l.starts_with('!'));
    Ok(section.filter_map(|l| l.trim().split_once(char::is_whitespace)).map(|(k, n)| (k.into(), n.trim().into())).collect())
}

pub fn locales() -> Res<Vec<String>> {
    Ok(read(LOCALES)?
        .lines()
        .filter_map(|l| l.strip_suffix(" UTF-8"))
        .filter(|l| l.ends_with(".UTF-8"))
        .map(str::to_owned)
        .collect())
}

/// Zones `Z name …` and links `L target name`.
pub fn zones() -> Res<Vec<String>> {
    let mut v: Vec<String> = read(ZONES)?
        .lines()
        .filter_map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
            ["Z", name, ..] | ["L", _, name] => Some(name.to_owned()),
            _ => None,
        })
        .filter(|z| (z.contains('/') && !z.starts_with("Etc/")) || z == "UTC")
        .collect();
    v.sort();
    Ok(v)
}

/// The keyboard of the text console that matches one of X, which is what the encrypted disk's password is typed with.
pub fn console(layout: &str) -> String {
    let map = fs::read_to_string("/usr/share/systemd/kbd-model-map").unwrap_or_default();
    console_in(&map, layout)
}

fn console_in(map: &str, layout: &str) -> String {
    let rows =
        || map.lines().filter(|l| !l.starts_with('#')).map(|l| l.split_whitespace().collect::<Vec<_>>()).filter(|r| r.len() > 3);
    let plain = rows().find(|r| r[1] == layout && r[3] == "-").or_else(|| rows().find(|r| r[1] == layout));
    // The console has no keyboard for some alphabets; with those, two together: `us,ru`.
    plain.or_else(|| rows().find(|r| r[1].split(',').next() == Some(layout))).map_or("us".into(), |r| r[0].to_owned())
}

pub fn uefi() -> bool {
    Path::new("/sys/firmware/efi/efivars").is_dir()
}

pub fn data() -> Res<Value> {
    Ok(json!({
        "uefi": uefi(),
        "min": disks::MIN,
        "disks": disks::list()?,
        "locales": locales()?,
        "layouts": layouts()?.into_iter().map(|(key, name)| json!({ "key": key, "name": name })).collect::<Vec<_>>(),
        "zones": zones()?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_keyboard() {
        let map = "# x\nes-dvorak es m dvorak -\nes es m - -\nla-latin1 latam m - -\nruwin us,ru m - -\nmk mk,us m - -\n";
        for (x, c) in [("es", "es"), ("latam", "la-latin1"), ("mk", "mk"), ("no-existe", "us")] {
            assert_eq!(console_in(map, x), c);
        }
    }
}
