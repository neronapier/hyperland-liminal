//! `disk-…`: the password and the recovery key of the encrypted disk. The rules that protect them are in `luks`.
use super::luks::{self, Header, Recovery};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Read, Write},
};

const LOCK: &str = "/run/liminal/disk-keys.lock";

type Res<T = ()> = Result<T, String>;

fn turn() -> Res<fs::File> {
    fs::create_dir_all("/run/liminal").map_err(|e| format!("/run/liminal: {e}"))?;
    let lock = super::private_lock(LOCK).map_err(|e| format!("{LOCK}: {e}"))?;
    lock.try_lock().map_err(|_| "busy")?;
    Ok(lock)
}

/// If the window has gone, there is nobody to tell and it is not a failure.
fn say(v: &Value) -> bool {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{v}").and_then(|()| out.flush()).is_ok()
}

fn volumes() -> Res<Vec<String>> {
    let all = luks::volumes();
    if all.is_empty() { Err("el disco del sistema no está cifrado".into()) } else { Ok(all) }
}

pub fn status() -> Res {
    let Some(system) = luks::system() else {
        say(&json!({ "encrypted": false }));
        return Ok(());
    };
    let header = Header::read(&system)?;
    let since = header.recovery();
    let others = header.password_count().saturating_sub(1);
    say(&json!({ "encrypted": true, "recovery": since.is_some(), "since": since.unwrap_or(0), "others": others }));
    Ok(())
}

/// `{"current": …, "new": …}`.
pub fn password() -> Res {
    let mut text = String::new();
    std::io::stdin().take(1 << 16).read_to_string(&mut text).map_err(|e| format!("entrada: {e}"))?;
    // The message of the parser could quote a password.
    let v: Value = serde_json::from_str(&text).map_err(|_| "entrada no válida")?;
    let (Some(current), Some(new)) = (v["current"].as_str(), v["new"].as_str()) else {
        return Err("entrada no válida".into());
    };
    let _turn = turn()?;
    let others = luks::change_password(&volumes()?, current, new)?;
    say(&json!({ "others": others }));
    Ok(())
}

/// A conversation: it reads the password, says the new key and waits for `keep`. If anything else arrives, or the window is
/// closed, the new key is removed and the previous one goes on being valid.
pub fn recovery() -> Res {
    let mut lines = std::io::stdin().lock().take(1 << 16).lines();
    let mut line = || lines.next().and_then(Result::ok);
    let current = line().and_then(|l| serde_json::from_str::<Value>(&l).ok());
    let current = current.as_ref().and_then(|v| v["current"].as_str()).ok_or("entrada no válida")?;
    let _turn = turn()?;
    let new = Recovery::begin(&volumes()?, current)?;
    if say(&json!({ "key": new.key })) && line().as_deref() == Some("keep") {
        new.keep()?;
        say(&json!({ "done": true }));
        return Ok(());
    }
    new.forget()
}
