//! Sets or removes `hl.config({...})` lines in the shell's Hyprland overrides.
use crate::{
    cli::{Args, Command, opt},
    util::*,
};
use regex::Regex;
use std::path::{Path, PathBuf};

pub const COMMANDS: &[Command] = &[Command {
    name: "hyprconfig",
    about: "Guarda ajustes de Hyprland como los cambia la interfaz; las claves van con dos puntos (general:gaps_in)",
    options: &[
        opt(&["--file"], "<archivo>", "archivo que se modifica, en lugar del de la interfaz"),
        opt(&["--set"], "<clave> <valor>", "pone un valor; se puede repetir"),
        opt(&["--reset"], "<clave>", "quita un valor; se puede repetir"),
    ],
    run: hyprconfig,
    ..Command::BASE
}];

/// The value the shell uses to say that an option goes back to its default.
const EMPTY: &str = "[[EMPTY]]";

fn hyprconfig(a: Args) -> Res<i32> {
    let file = a.value("--file").map_or_else(overrides, expand);
    let mut reset: Vec<String> = a.all("--reset").map(|v| v[0].clone()).collect();
    let mut set = Vec::<(String, String)>::new();
    for v in a.all("--set") {
        let (k, v) = (v[0].clone(), v[1].clone());
        if v == EMPTY {
            reset.push(k);
        } else if let Some(old) = set.iter_mut().find(|s| s.0 == k) {
            old.1 = v;
        } else {
            set.push((k, v));
        }
    }
    if set.is_empty() && reset.is_empty() {
        return Err("falta alguna clave: --set <clave> <valor> o --reset <clave>".into());
    }
    // A malformed key would leave a Lua file that Hyprland can't load.
    let valid = Regex::new(r"^[A-Za-z_]\w*(:\w+)*$").expect("expresión fija");
    if let Some(bad) = set.iter().map(|s| &s.0).chain(&reset).find(|k| !valid.is_match(k)) {
        return Err(format!("clave no válida: {bad} (ejemplo: general:gaps_in)"));
    }
    write_options(&file, &set, &reset)?;
    reset.sort();
    reset.dedup();
    for k in &reset {
        println!("Removed '{k}' from '{}'", file.display());
    }
    for (k, v) in &set {
        println!("Updated '{}' with {}", file.display(), line(k, v));
    }
    Ok(0)
}

/// The file of the options that the interface changes.
pub fn overrides() -> PathBuf {
    config().join("hypr/hyprland/shellOverrides/main.lua")
}

/// Hyprland reads the file again by itself.
pub fn write_options(file: &Path, set: &[(String, String)], reset: &[String]) -> Res {
    // The shell changes several options at once, each with its own process.
    let _turn = lock("hyprconfig");
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(fail(file, e)),
    };
    write(file, edit(&text, set, reset))
}

fn edit(text: &str, set: &[(String, String)], reset: &[String]) -> String {
    let reset: Vec<Regex> = reset.iter().map(|k| pattern(k)).collect();
    let set: Vec<_> = set.iter().map(|(k, v)| (pattern(k), line(k, v) + "\n")).collect();
    let mut found = vec![false; set.len()];
    let mut out = String::new();
    for l in text.split_inclusive('\n') {
        if reset.iter().any(|r| r.is_match(l)) {
            continue;
        }
        match set.iter().position(|s| s.0.is_match(l)) {
            Some(i) => {
                found[i] = true;
                out += &set[i].1;
            }
            None => out += l,
        }
    }
    for (s, _) in set.iter().zip(found).filter(|(_, f)| !f) {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out += &s.1;
    }
    out
}

fn pattern(key: &str) -> Regex {
    let parts: Vec<String> = key.split(':').map(|p| format!(r"\s*{}\s*=", regex::escape(p))).collect();
    Regex::new(&format!(r"^\s*hl\.config\(\{{{}", parts.join(r"\{"))).unwrap()
}

fn line(key: &str, value: &str) -> String {
    let inner = key.rsplit(':').fold(None, |acc: Option<String>, part| {
        Some(match acc {
            None => format!("{part}={}", lua(value)),
            Some(inner) => format!("{part}={{{inner}}}"),
        })
    });
    format!("hl.config({{{}}})", inner.unwrap_or_default())
}

/// Numbers and booleans as they are, anything else as a Lua string.
fn lua(v: &str) -> String {
    let number = v.parse::<f64>().is_ok()
        && v.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
        && !v.ends_with(char::is_alphabetic);
    if number || v == "true" || v == "false" {
        return v.to_owned();
    }
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        for v in ["1", "-0.5", "1e3", ".5", "true"] {
            assert_eq!(lua(v), v);
        }
        assert_eq!(lua("nan"), "\"nan\"");
        assert_eq!(lua("-inf"), "\"-inf\"");
        assert_eq!(lua(r#"a"b\"#), r#""a\"b\\""#);
    }

    #[test]
    fn replaces_appends_and_removes() {
        let set = |k: &str, v: &str| vec![(k.to_owned(), v.to_owned())];
        let t = "-- nota\nhl.config({decoration={blur={enabled=true}}})\nhl.config({ general = 1})";
        let r = edit(t, &set("decoration:blur:enabled", "false"), &["general".into()]);
        assert_eq!(r, "-- nota\nhl.config({decoration={blur={enabled=false}}})\n");
        assert_eq!(edit("x", &set("a:b", "c"), &[]), "x\nhl.config({a={b=\"c\"}})\n");
    }
}
