//! Texts handed to `Translation.tr` that are not in the two languages that are kept complete.
use crate::*;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;

const LANGUAGES: [&str; 2] = ["es_MX", "en_US"];

/// What a string literal says once read, as QML does.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let code: String = chars.by_ref().take(4).collect();
                out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
            }
            Some('\n') | None => {}
            Some(other) => out.push(other),
        }
    }
    out
}

/// Each text with the line it is on. The ones made while running (`tr(name)`, `${…}`) cannot be known from here.
fn used(source: &str) -> Vec<(usize, String)> {
    let call =
        Regex::new(r#"(?s)\bTranslation\.tr\(\s*(?:"((?:[^"\\\n]|\\.)*)"|'((?:[^'\\\n]|\\.)*)'|`((?:[^`\\]|\\.)*)`)\s*[,)]"#);
    let Ok(call) = call else { return vec![] };
    let found = call.captures_iter(source).filter_map(|c| {
        let (whole, text) = (c.get(0)?, c.get(1).or(c.get(2)).or(c.get(3))?);
        let start = source[..whole.start()].rfind('\n').map_or(0, |n| n + 1);
        let comment = source[start..whole.start()].trim_start().starts_with("//");
        let made = whole.as_str().contains('`') && text.as_str().contains("${");
        (!comment && !made).then(|| (source[..whole.start()].matches('\n').count() + 1, unescape(text.as_str())))
    });
    found.collect()
}

pub fn check() -> Res<bool> {
    let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut tables = vec![];
    for l in LANGUAGES {
        let p = shell().join(format!("translations/{l}.json"));
        let table: Value = serde_json::from_str(&read(&p)?).map_err(|e| format!("{}: {e}", p.display()))?;
        tables.push((l, table));
    }
    let mut total = 0;
    for p in files(&shell(), ".qml").into_iter().chain(files(&shell(), ".js")) {
        let name = p.strip_prefix(shell()).unwrap_or(&p).display().to_string();
        for (line, text) in used(&read(&p)?) {
            total += 1;
            for (l, table) in &tables {
                // `tr` also looks for it without the spaces around it.
                let known = |k: &str| table[k].as_str().is_some_and(|v| !v.is_empty());
                if !text.trim().is_empty() && !known(&text) && !known(text.trim()) {
                    missing.entry(format!("{l}: {text:?}")).or_default().push(format!("{name}:{line}"));
                }
            }
        }
    }
    for (what, places) in &missing {
        println!("falta en {what}  ({})", places.join(", "));
    }
    println!("textos: {total} usos, {} sin traducir", missing.len());
    if total == 0 { Err("no se ha encontrado ningún texto: ¿ha cambiado la carpeta?".into()) } else { Ok(missing.is_empty()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_the_texts() {
        let code = "text: Translation.tr(\"Hi \\\"you\\\"\")\n// Translation.tr(\"no\")\nx: Translation.tr('a\\u00a0b').arg(1)\ny: Translation.tr(name)\nz: Translation.tr(`it ${n}`)\nw: Translation.tr(\n  `plain`)";
        let texts = [(1, "Hi \"you\""), (3, "a\u{a0}b"), (6, "plain")].map(|(n, t)| (n, t.to_owned()));
        assert_eq!(used(code), texts);
    }

    #[test]
    fn every_text_has_its_translation() {
        assert_eq!(check(), Ok(true));
    }
}
