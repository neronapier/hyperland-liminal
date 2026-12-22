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
