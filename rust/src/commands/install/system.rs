//! Changes in the system: groups, services and settings, and how to revert them.
use super::tree::{Tree, ask, state_dir};
use crate::util::*;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub(super) struct Step {
    cmd: Vec<String>,
    stdin: Option<&'static str>,
    /// Identifies the change, and the command that reverts it.
    undo: Vec<(String, Vec<String>)>,
}

pub(super) fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| s.to_string()).collect()
}

/// For showing, not for running.
pub(super) fn shown(cmd: &[String]) -> String {
    let plain = |w: &String| !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || "-_./,=@:".contains(c));
    cmd.iter().map(|w| if plain(w) { w.clone() } else { format!("'{}'", w.replace('\'', "'\\''")) }).collect::<Vec<_>>().join(" ")
}

pub(super) fn execute(cmd: &[String], stdin: Option<&str>) -> bool {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]);
    if stdin.is_some() {
        c.stdin(Stdio::piped()).stdout(Stdio::null());
    }
    let Ok(mut child) = c.spawn() else { return false };
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let _ = pipe.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

pub(super) fn ini_value(text: &str, group: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            inside = l == format!("[{group}]");
        } else if let (true, Some((k, v))) = (inside, l.split_once('='))
            && k.trim() == key
        {
            return Some(v.trim().to_owned());
        }
    }
    None
}

/// `input` reads everything that is typed. It is only for `ydotool` to write, and the package gives that permission
/// on its own to whoever is in front of the computer.
pub(super) fn groups() -> &'static [&'static str] {
    let rule = Path::new("/usr/lib/udev/rules.d/71-liminal-uinput.rules").exists();
    if rule { &["video", "i2c"] } else { &["video", "i2c", "input"] }
}

fn belongs(mine: &str, group: &str) -> bool {
    mine.split_whitespace().any(|m| m == group)
}

/// Only what is not already done.
pub(super) fn pending(misc_copied: bool) -> Res<Vec<Step>> {
    let mut v = vec![];
    let user = output("id", &["-un"]).ok_or("no se pudo averiguar el usuario con «id»")?;
    if output("getent", &["group", "i2c"]).is_none() {
        v.push(Step { cmd: words(&["sudo", "groupadd", "i2c"]), stdin: None, undo: vec![] });
    }
    let mine = output("id", &["-nG", &user]).unwrap_or_default();
    let missing: Vec<&str> = groups().iter().copied().filter(|g| !belongs(&mine, g)).collect();
    if !missing.is_empty() {
        v.push(Step {
            cmd: words(&["sudo", "usermod", "-aG", &missing.join(","), &user]),
            stdin: None,
            undo: missing.iter().map(|g| (format!("group-{g}"), words(&["sudo", "gpasswd", "-d", &user, g]))).collect(),
        });
    }

    // An earlier version put the user there. Whoever joined on their own stays.
    if !groups().contains(&"input") && belongs(&mine, "input") && read_undo().iter().any(|u| u[0] == "group-input") {
        v.push(Step { cmd: words(&["sudo", "gpasswd", "-d", &user, "input"]), stdin: None, undo: vec![] });
    }

    if Path::new("/run/systemd/system").is_dir() {
        let conf = "/etc/modules-load.d/i2c-dev.conf";
        let old = fs::read_to_string(conf);
        if !old.as_ref().is_ok_and(|t| t.lines().any(|l| l.trim() == "i2c-dev")) {
            let line = if old.as_ref().is_ok_and(|t| !t.is_empty() && !t.ends_with('\n')) { "\ni2c-dev\n" } else { "i2c-dev\n" };
            let undo = if old.is_err() { vec![("i2c-dev".into(), words(&["sudo", "rm", conf]))] } else { vec![] };
            v.push(Step { cmd: words(&["sudo", "tee", "-a", conf]), stdin: Some(line), undo });
        }
        // Without a session bus (ssh, su) `systemctl --user` does not work.
        let machine = format!("--machine={user}@.host");
        let user_ctl: Vec<&str> = if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty()) {
            vec!["systemctl", "--user"]
        } else {
            vec!["sudo", "systemctl", &machine, "--user"]
        };
        for (ctl, unit) in [(user_ctl, "ydotool"), (vec!["sudo", "systemctl"], "bluetooth")] {
            // Asking needs no privileges.
            let query = |what: &str| {
                let mut q: Vec<&str> = ctl.iter().copied().filter(|w| !["sudo", "systemctl"].contains(w)).collect();
                q.extend([what, "--quiet", unit]);
                quiet("systemctl", &q)
            };
            let enabled = query("is-enabled");
            if enabled && query("is-active") {
                continue;
            }
            let full = |rest: &[&str]| words(&[&ctl[..], rest].concat());
            let undo = if enabled { vec![] } else { vec![(unit.to_owned(), full(&["disable", "--now", unit]))] };
            v.push(Step { cmd: full(&["enable", "--now", unit]), stdin: None, undo });
        }
    } else {
        println!("Aviso: systemd no está en marcha; no se activan ydotool, bluetooth ni i2c-dev.");
    }

    let schema = "org.gnome.desktop.interface";
    for (key, value) in [("font-name", "Google Sans Flex Medium 11 @opsz=11,wght=500"), ("color-scheme", "prefer-dark")] {
        let old = output("gsettings", &["get", schema, key]);
        if old.as_deref().map(|o| o.trim_matches('\'')) != Some(value) {
            let undo = old.map(|o| (key.to_owned(), words(&["gsettings", "set", schema, key, &o]))).into_iter().collect();
            v.push(Step { cmd: words(&["gsettings", "set", schema, key, value]), stdin: None, undo });
        }
    }
    let kde = ["kwriteconfig6", "--file", "kdeglobals", "--group", "KDE", "--key", "widgetStyle"];
    let old = fs::read_to_string(config().join("kdeglobals")).ok().and_then(|t| ini_value(&t, "KDE", "widgetStyle"));
    if !misc_copied && old.as_deref() != Some("Darkly") {
        let back = old.unwrap_or("--delete".into());
        let undo = vec![("widgetStyle".into(), words(&[&kde[..], &[back.as_str()]].concat()))];
        v.push(Step { cmd: words(&[&kde[..], &["Darkly"]].concat()), stdin: None, undo });
    }
    Ok(v)
}

pub(super) fn read_undo() -> Vec<Vec<String>> {
    let text = fs::read_to_string(state_dir().join("undo")).unwrap_or_default();
    text.lines().map(|l| l.split('\t').map(str::to_owned).collect::<Vec<_>>()).filter(|w| w.len() > 1).collect()
}

pub(super) fn write_undo(v: &[Vec<String>]) -> Res {
    write(&state_dir().join("undo"), v.iter().map(|w| w.join("\t") + "\n").collect::<String>())
}

/// Returns false if something was left undone.
pub(super) fn setups(t: &Tree, misc_copied: bool) -> Res<bool> {
    let steps = pending(misc_copied)?;
    if steps.is_empty() {
        println!("Sistema: todo estaba ya configurado.");
        return Ok(true);
    }
    println!("\nCambios en el sistema:");
    for s in &steps {
        println!("  {}", shown(&s.cmd));
    }
    if t.dry {
        return Ok(true);
    }
    if !t.force && !ask("¿Hacerlos?") {
        println!("Omitidos. Se pueden hacer después con «liminal install --skip-allfiles».");
        return Ok(true);
    }
    let mut undo = read_undo();
    let mut failed = vec![];
    for s in &steps {
        // Before running it, so that an interruption does not lose it. The oldest value is the user's.
        for (key, cmd) in &s.undo {
            if !undo.iter().any(|u| u[0] == *key) {
                undo.push([std::slice::from_ref(key), cmd].concat());
            }
        }
        write_undo(&undo)?;
        if !execute(&s.cmd, s.stdin) {
            failed.push(shown(&s.cmd));
        } else if s.cmd[1] == "gpasswd" {
            // There is nothing left to revert.
            undo.retain(|u| u[0] != "group-input");
            write_undo(&undo)?;
        }
    }
    if !failed.is_empty() {
        println!("Han fallado estas órdenes; repite con «liminal install --skip-allfiles»:");
        failed.iter().for_each(|f| println!("  {f}"));
    }
    Ok(failed.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_only_looks_in_its_group() {
        let t = "[A]\nwidgetStyle=x\n[KDE]\nother=1\nwidgetStyle = Darkly\n";
        assert_eq!(ini_value(t, "KDE", "widgetStyle").as_deref(), Some("Darkly"));
        assert_eq!(ini_value(t, "B", "widgetStyle"), None);
    }

    #[test]
    fn shown_commands_are_quoted() {
        assert_eq!(shown(&words(&["a", "b c", "d'e", ""])), r"a 'b c' 'd'\''e' ''");
    }
}
