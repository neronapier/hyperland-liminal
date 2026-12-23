//! Files in the clipboard, in the formats that KDE, GNOME and Firefox understand.
use super::uri;
use crate::util::*;
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use wl_clipboard_rs::{
    copy::{self, MimeSource, MimeType as Offer, Source},
    paste::{self, ClipboardType, MimeType, Seat},
};

const LIST: &str = "text/uri-list";
const GNOME: &str = "x-special/gnome-copied-files";
const KDE: &str = "application/x-kde-cutselection";

pub struct Files {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

/// Keeps the files in the clipboard until something else is copied. Runs in a process of its own, so
/// that they are still there when the window is closed.
pub fn hold(uris: &str, cut: bool) -> Res {
    let uris: Vec<&str> = uris.lines().filter(|l| !l.is_empty()).collect();
    if uris.is_empty() {
        return Err("no hay nada que copiar".into());
    }
    let paths: Vec<String> = uris.iter().filter_map(|u| uri::path(u)).map(|p| p.to_string_lossy().into_owned()).collect();
    let offer = |t: &str, data: String| MimeSource {
        source: Source::Bytes(data.into_bytes().into()),
        mime_type: Offer::Specific(t.into()),
    };
    let verb = if cut { "cut" } else { "copy" };
    let offers = vec![
        offer(LIST, uris.iter().map(|u| format!("{u}\r\n")).collect()),
        offer(GNOME, format!("{verb}\n{}", uris.join("\n"))),
        offer(KDE, u8::from(cut).to_string()),
        offer("text/plain;charset=utf-8", paths.join("\n")),
        offer("text/plain", paths.join("\n")),
    ];
    let mut o = copy::Options::new();
    o.foreground(true).omit_additional_text_mime_types(true);
    o.copy_multi(offers).map_err(|e| format!("no se pudo copiar al portapapeles: {e}"))
}

pub fn set(uris: &[String], cut: bool) -> Res {
    use std::os::unix::process::CommandExt;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(me);
    c.args(["files", "clipboard"]).args(cut.then_some("--cut")).process_group(0);
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    if let Some(mut i) = child.stdin.take() {
        i.write_all(uris.join("\n").as_bytes()).map_err(|e| e.to_string())?;
    }
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Reads one format. A program that doesn't answer is not waited for.
fn get(t: &'static str) -> Option<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let r = paste::get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Specific(t));
        let mut data = vec![];
        if let Ok((pipe, _)) = r {
            let _ = pipe.take(64 << 20).read_to_end(&mut data);
        }
        let _ = tx.send(data);
    });
    rx.recv_timeout(Duration::from_secs(5)).ok().filter(|d| !d.is_empty())
}

pub fn files() -> Option<Files> {
    let types = paste::get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?;
    let text = |t| Some(String::from_utf8_lossy(&get(t)?).into_owned());
    let (list, cut) = if types.contains(GNOME) {
        let all = text(GNOME)?;
        let (verb, rest) = all.split_once('\n')?;
        (rest.to_owned(), verb.trim() == "cut")
    } else if types.contains(LIST) {
        (text(LIST)?, types.contains(KDE) && text(KDE).is_some_and(|c| c.starts_with('1')))
    } else {
        return None;
    };
    let paths: Vec<PathBuf> = list.lines().filter(|l| !l.starts_with('#')).filter_map(uri::path).collect();
    (!paths.is_empty()).then_some(Files { paths, cut })
}

/// A copied picture, such as a screenshot.
pub fn picture() -> Option<Vec<u8>> {
    let types = paste::get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?;
    if types.contains("image/png") { get("image/png") } else { None }
}

/// Empties it once the files that were cut are in their place.
pub fn clear_if(paths: &[PathBuf]) {
    if files().is_some_and(|f| f.cut && f.paths == paths) {
        let _ = copy::clear(copy::ClipboardType::Regular, copy::Seat::All);
    }
}
