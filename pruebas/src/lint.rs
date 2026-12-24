//! `qmllint` over the whole interface. What there already was is in a baseline, so only what is new fails.
use crate::*;
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    os::unix::fs::symlink,
    process::Command,
};

/// Matters of style, or of how fast the code could be.
const OFF: &[&str] = &["import", "unused-imports", "compiler", "comma", "id-shadows-member"];

type Faults = BTreeMap<String, (usize, Vec<String>)>;

/// Quickshell gives each folder a module name while it runs; `qmllint` needs the same thing written in files.
fn mirror(to: &Path) -> Res<Vec<PathBuf>> {
    let mut dirs: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut sources = vec![];
    let fail = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    for p in files(&shell(), ".qml").into_iter().chain(files(&shell(), ".js")) {
        let inside = p.strip_prefix(shell()).map_err(|e| e.to_string())?;
        let copy = to.join("qs").join(inside);
        let dir = copy.parent().unwrap_or(to).to_owned();
        fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;
        symlink(&p, &copy).map_err(|e| fail(&copy, e))?;
        let module = dir.strip_prefix(to).map_err(|e| e.to_string())?.to_string_lossy().replace('/', ".");
        let text = dirs.entry(dir).or_insert_with(|| format!("module {module}\n"));
        let (name, file) =
            (p.file_stem().unwrap_or_default().to_string_lossy(), p.file_name().unwrap_or_default().to_string_lossy());
        if file.ends_with(".qml") {
            if name.starts_with(char::is_uppercase) {
                let single = if read(&p)?.lines().any(|l| l.trim() == "pragma Singleton") { "singleton " } else { "" };
                text.push_str(&format!("{single}{name} 1.0 {file}\n"));
            }
            sources.push(copy);
        }
    }
    for (dir, text) in dirs {
        write(&dir.join("qmldir"), text)?;
    }
    Ok(sources)
}

/// Every name that some file of the interface declares.
fn declared() -> Res<HashSet<String>> {
    let one = Regex::new(
        r"\b(?:property\s+[\w<>.]+|function|signal|id:|component|enum|let|const|var|case|import\s.*\bas)\s+(\w+)|(\w+)\s*(?:=>|:|,|\)\s*(?:=>|\{|:))|\bfor\s*\((?:\w+\s+)?(\w+)",
    )
    .map_err(|e| e.to_string())?;
    let mut all = HashSet::new();
    for p in files(&shell(), ".qml").into_iter().chain(files(&shell(), ".js")) {
        let text = read(&p)?;
        all.extend(one.captures_iter(&text).filter_map(|c| Some(c.get(1).or(c.get(2)).or(c.get(3))?.as_str().to_owned())));
    }
    Ok(all)
}

/// `qmllint` does not know what is behind a `QtObject`, a `JsonObject` or the scope a file is used in, and complains about thousands
/// of names that do exist. A name that nobody declares anywhere is what is looked for: a misspelled one.
fn misspelled(kind: &str, message: &str, source: &str, w: &Value, names: &HashSet<String>) -> Option<Option<String>> {
    let name = match kind {
        "unqualified" => {
            let line = source.lines().nth(w["line"].as_u64()?.checked_sub(1)? as usize)?;
            line.chars()
                .skip(w["column"].as_u64()?.checked_sub(1)? as usize)
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect()
        }
        "missing-property" => message.split('"').nth(1)?.to_owned(),
        _ => return None,
    };
    // The one of Quickshell, which its description does not mention.
    Some((name != "Hyprland" && !names.contains(&name)).then_some(name))
}

fn tool() -> &'static str {
    ["/usr/lib/qt6/bin/qmllint", "/usr/bin/qmllint6"].into_iter().find(|p| Path::new(p).exists()).unwrap_or("qmllint")
}

/// One line per kind of fault in each file, without the line number: moving code is not a new fault.
fn faults(json: &str, root: &Path, names: &HashSet<String>) -> Res<Faults> {
    let all: Value = serde_json::from_str(json).map_err(|e| format!("qmllint: {e}"))?;
    let mut found = Faults::new();
    for f in all["files"].as_array().ok_or("qmllint ha contestado otra cosa")? {
        let name = f["filename"].as_str().unwrap_or_default();
        let source = fs::read_to_string(name).unwrap_or_default();
        let name = name.strip_prefix(&*root.to_string_lossy()).unwrap_or(name).trim_start_matches('/');
        for w in f["warnings"].as_array().into_iter().flatten() {
            // It can: Quickshell chooses the class of its panels while it runs.
            if w["type"] == "info" || w["message"] == "Type PanelWindow is not creatable." {
                continue;
            }
            let text = w["message"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            let text = text.replace(&*root.to_string_lossy(), "");
            let kind = w["id"].as_str().filter(|i| !i.is_empty()).unwrap_or("syntax");
            let text = match misspelled(kind, &text, &source, w, names) {
                Some(None) => continue,
                Some(Some(name)) if kind == "unqualified" => format!("nobody declares {name}"),
                _ => text,
            };
            let one = found.entry(format!("{name}\t{kind}\t{text}")).or_default();
            one.0 += 1;
            one.1.push(w["line"].to_string());
        }
    }
    Ok(found)
}

fn baseline(text: &str) -> BTreeMap<&str, usize> {
    let lines = text.lines().filter(|l| !l.starts_with('#'));
    lines.filter_map(|l| l.split_once('\t').and_then(|(n, what)| Some((what, n.parse().ok()?)))).collect()
}

/// What there is now and there was not, with the lines to look at.
fn fresh(now: &Faults, before: &BTreeMap<&str, usize>) -> Vec<String> {
    let new = now.iter().filter_map(|(what, (n, lines))| {
        let old = before.get(what.as_str()).copied().unwrap_or(0);
        let mut part = what.splitn(3, '\t');
        let (file, kind, text) = (part.next()?, part.next()?, part.next()?);
        (*n > old).then(|| {
            format!(
                "{file}:{}: {text} [{kind}]{}",
                lines.join(","),
                if old > 0 { format!(" (antes {old}, ahora {n})") } else { String::new() }
            )
        })
    });
    new.collect()
}

pub fn check(accept: bool) -> Res<bool> {
    let root = env::temp_dir().join(format!("umbra-analisis-{}", std::process::id()));
    let sources = mirror(&root)?;
    let mut c = Command::new(tool());
    c.arg("--ignore-settings").args(["--json", "-"]).arg("-I").arg(&root);
    for w in OFF {
        c.args([&format!("--{w}"), "disable"]);
    }
    let out = c.args(&sources).current_dir(&root).output().map_err(|e| format!("qmllint: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    if text.trim().is_empty() {
        return Err(format!("qmllint: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let now = faults(&text, &root.join("qs"), &declared()?)?;
    let _ = fs::remove_dir_all(&root);
    let place = own("base/qmllint.txt");
    if accept {
        let lines: String = now.iter().map(|(what, (n, _))| format!("{n}\t{what}\n")).collect();
        write(
            &place,
            format!(
                "# Avisos de qmllint que ya había: veces, archivo, clase y texto. Se rehace con «pruebas analisis --aceptar».\n{lines}"
            ),
        )?;
        println!("análisis: {} avisos aceptados en {} archivos", now.values().map(|f| f.0).sum::<usize>(), sources.len());
        return Ok(true);
    }
    let known = read(&place)?;
    let before = baseline(&known);
    let new = fresh(&now, &before);
    new.iter().for_each(|l| println!("{l}"));
    let gone = before.iter().filter(|(what, n)| now.get(**what).map_or(0, |f| f.0) < **n).count();
    println!("análisis: {} archivos, {} avisos nuevos, {gone} de la lista ya no están", sources.len(), new.len());
    Ok(new.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_new_fails() {
        let one = |line| {
            format!(
                r#"{{"filename":"/t/a.qml","warnings":[{{"id":"x","type":"warning","message":"Bad  \"y\"","line":{line}}}]}}"#
            )
        };
        let now = |all: &[String]| {
            faults(&format!(r#"{{"files":[{}]}}"#, all.join(",")), Path::new("/t"), &HashSet::new()).unwrap_or_default()
        };
        let before = baseline("# nota\n1\ta.qml\tx\tBad \"y\"\n");
        assert!(fresh(&now(&[one(3)]), &before).is_empty());
        assert!(fresh(&now(&[one(90)]), &before).is_empty(), "moving it is not new");
        assert_eq!(fresh(&now(&[one(3), one(8)]), &before), ["a.qml:3,8: Bad \"y\" [x] (antes 1, ahora 2)"]);
    }
}
