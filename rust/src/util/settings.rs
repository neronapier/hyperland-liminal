//! JSON files and the settings of the shell.
use super::*;
use serde_json::Value;
use std::{fs, path::Path};

pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

pub fn write_json(path: &Path, v: &Value) -> Res {
    write(path, serde_json::to_string_pretty(v).map_err(|e| e.to_string())? + "\n")
}

/// Shell setting by dotted path, e.g. `background.wallpaperPath`.
pub fn setting(path: &str) -> Option<Value> {
    let v = read_json(&shell_config())?;
    path.split('.').try_fold(&v, |v, k| v.get(k)).filter(|v| !v.is_null()).cloned()
}

pub fn setting_str(path: &str) -> String {
    setting(path).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

pub fn set_setting(path: &str, value: Value) -> Res {
    let file = shell_config();
    if !file.is_file() {
        return Ok(());
    }
    let _turn = lock("config");
    let mut root = read_json(&file).ok_or_else(|| format!("{} no es JSON válido; no se modifica", file.display()))?;
    let mut at = &mut root;
    for k in path.split('.') {
        if !at.is_object() {
            *at = Value::Object(Default::default());
        }
        at = at.as_object_mut().unwrap().entry(k).or_insert(Value::Null);
    }
    *at = value;
    write_json(&file, &root)
}

/// Text of the interface in its language, with the same files and rules as `Translation.qml`.
/// For what is shown without going through the interface, such as notifications.
pub fn tr(text: &str) -> String {
    static WORDS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let words = WORDS.get_or_init(|| {
        let dir = shell_dir().join("translations");
        let code = language();
        let exact = read_json(&dir.join(format!("{code}.json")));
        exact
            .or_else(|| {
                // Another variant of the same language: es_PE uses es_MX.
                let start = format!("{}_", code.split('_').next()?);
                let mut names: Vec<_> = fs::read_dir(&dir).ok()?.flatten().map(|e| e.file_name()).collect();
                names.sort();
                let name = names.iter().find(|n| n.to_string_lossy().starts_with(&start))?;
                read_json(&dir.join(name))
            })
            .unwrap_or_default()
    });
    let found = words[text].as_str().filter(|t| !t.is_empty()).unwrap_or(text);
    found.trim_end_matches("/*keep*/").trim_end().to_owned()
}

/// The one of the interface: the chosen one, or the one of the session.
pub fn language() -> String {
    let set = setting_str("language.ui");
    if set.is_empty() || set == "auto" { session_language() } else { set }
}

/// `es_PE`, from the environment.
fn session_language() -> String {
    let set = |v: &str| std::env::var(v).ok().filter(|v| !v.is_empty());
    let all = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG")).unwrap_or_default();
    all.split(['.', '@']).next().unwrap_or_default().to_owned()
}
