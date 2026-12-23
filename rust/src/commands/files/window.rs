//! Opens the window, or asks the one that is already open for another.
use super::uri;
use crate::util::*;
use serde_json::{Value, json};
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// Enters folders and selects files.
    Open,
    Folder,
    Select,
    Properties,
    /// Asks which program opens them.
    Choose,
}

/// What each window has to show: a folder and what to select in it.
fn plan(uris: &[String], how: Place) -> Vec<Value> {
    let mut out: Vec<(PathBuf, Vec<String>)> = vec![];
    for u in uris {
        let path = uri::path(u).unwrap_or_else(|| uri::clean(&std::path::absolute(expand(u)).unwrap_or_default()));
        let enter = how == Place::Folder || how == Place::Open && path.is_dir();
        let (dir, item) =
            if enter { (path, None) } else { (path.parent().unwrap_or(Path::new("/")).into(), Some(uri::of(&path))) };
        match out.iter_mut().find(|o| o.0 == dir && item.is_some()) {
            Some(o) => o.1.extend(item),
            None => out.push((dir, item.into_iter().collect())),
        }
    }
    out.into_iter()
        .map(|(d, s)| {
            json!({ "uri": uri::of(&d), "select": s, "properties": how == Place::Properties, "choose": how == Place::Choose })
        })
        .collect()
}

pub fn open(uris: &[String], how: Place) -> Res {
    let virtual_place = |u: &String| u.starts_with("trash:") || u.starts_with("recent:");
    let mut what: Vec<Value> = uris.iter().filter(|u| virtual_place(u)).map(|u| json!({ "uri": u, "select": [] })).collect();
    let real: Vec<String> = uris.iter().filter(|u| !virtual_place(u)).cloned().collect();
    what.extend(plan(&real, how));
    start("archivos.qml", "archivos", "Archivos", &json!({ "places": what }))
}

/// Shows a window of Umbra: in the program that already has it open, or in a new one. `what` is an object and
/// not a bare list: `qs ipc` takes the brackets as its own syntax.
pub fn start(qml: &str, target: &str, title: &str, what: &Value) -> Res {
    let what = what.to_string();
    let file = shell_dir().join(qml);
    if !file.is_file() {
        return Err(format!("no existe {}", file.display()));
    }
    let _turn = lock(target);
    let path = file.to_string_lossy();
    // `qs ipc` ends well even if the call was wrong, so what counts is the answer.
    let ask =
        |call: &[&str]| output("qs", &[&["-p", &path, "ipc", "call", target], call].concat()).is_some_and(|o| o.trim() == "true");
    if ask(&["open", &what]) {
        return Ok(());
    }
    let mut c = Command::new("qs");
    c.args(["-n", "-p", &path]).env("LIMINAL_OPEN", &what).process_group(0);
    // Qt refuses images of more than 256 MiB once open, which are 64 megapixels: today's phones make bigger ones.
    c.env("QT_IMAGEIO_MAXALLOC", "1536");
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("qs: {e}"))?;
    // Until it answers, another call would open a second program; and if it can't start, someone has to know.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Ok(Some(s)) = child.try_wait() {
            return if s.success() { Ok(()) } else { Err(format!("no se pudo abrir la ventana de {title}")) };
        }
        if ask(&["ready"]) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_window_for_each_folder() {
        let uris = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let v = plan(&uris(&["file:///usr/a%20b", "/usr/c", "/etc/x"]), Place::Select);
        assert_eq!(v.len(), 2);
        assert_eq!(
            v[0],
            json!({ "uri": "file:///usr", "select": ["file:///usr/a%20b", "file:///usr/c"], "properties": false, "choose": false })
        );
        let v = plan(&uris(&["/usr/../etc/"]), Place::Open);
        assert_eq!(v[0], json!({ "uri": "file:///etc", "select": [], "properties": false, "choose": false }));
        let v = plan(&uris(&["/usr/a.docx"]), Place::Choose);
        assert_eq!(v[0], json!({ "uri": "file:///usr", "select": ["file:///usr/a.docx"], "properties": false, "choose": true }));
    }
}
