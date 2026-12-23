//! Questions to Hyprland, straight to its socket: the lock screen asks four times a second.
use super::*;
use serde_json::Value;
use std::{
    env,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

/// What `hyprctl -j` answers to `monitors`, `devices`… Null without Hyprland.
pub fn hyprland(what: &str) -> Value {
    let direct = socket(&format!("j/{what}")).and_then(|t| serde_json::from_str(&t).ok());
    direct.or_else(|| serde_json::from_str(&output("hyprctl", &[what, "-j"])?).ok()).unwrap_or_default()
}

fn socket(request: &str) -> Option<String> {
    let instance = env::var("HYPRLAND_INSTANCE_SIGNATURE").ok().filter(|i| !i.is_empty())?;
    let path = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join("hypr").join(instance).join(".socket.sock");
    let mut s = UnixStream::connect(path).ok()?;
    let limit = Some(Duration::from_secs(5));
    s.set_read_timeout(limit).and_then(|()| s.set_write_timeout(limit)).ok()?;
    s.write_all(request.as_bytes()).ok()?;
    let mut answer = String::new();
    s.read_to_string(&mut answer).ok()?;
    Some(answer)
}

/// Elements of a JSON array; none if it is something else.
pub fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

pub fn monitors() -> Vec<Value> {
    items(&hyprland("monitors")).cloned().collect()
}

/// Name of the monitor in use.
pub fn focused_monitor() -> Res<String> {
    let all = monitors();
    let name = all.iter().find(|m| m["focused"] == true).and_then(|m| m["name"].as_str());
    name.map(str::to_owned).ok_or_else(|| "no hay ningún monitor activo".into())
}

/// Asks something to the shell. False if it is not running, or if the panel that attends to it is not there.
pub fn shell_call(what: &[&str]) -> bool {
    let name = env::var("qsConfig").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "ii".into());
    attended(&["-c", &name], what)
}

/// The same, to one of its windows. A target alone only asks whether it is running.
pub fn attended(whom: &[&str], what: &[&str]) -> bool {
    let answer = output("qs", &[whom, &["ipc", "call"], what].concat());
    answer.is_some_and(|a| what.len() == 1 || !nobody(&a))
}

/// `qs` ends well even when nobody has attended.
fn nobody(answer: &str) -> bool {
    matches!(answer.trim(), "Target not found." | "Function not found.")
}

#[cfg(test)]
mod tests {
    #[test]
    fn nobody_attends() {
        for (answer, expected) in [("Target not found.\n", true), ("Function not found.", true), ("", false), ("true", false)] {
            assert_eq!(super::nobody(answer), expected, "{answer}");
        }
    }
}
