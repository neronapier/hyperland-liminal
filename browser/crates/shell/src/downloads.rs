//! Files that are saved to the disk.
use crate::store;
use lb_net::{Cancel, Head, fetch::Opened, url::percent_decode};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Running,
    Done,
    Stopped,
    Failed(String),
}

pub struct Download {
    pub id: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub got: u64,
    pub total: Option<u64>,
    pub status: Status,
    pub cancel: Cancel,
}

pub enum Progress {
    Started { path: PathBuf, total: Option<u64> },
    Got(u64),
    End(Status),
}

/// Whether an answer is for saving and not for seeing.
pub fn is_file(head: &Head, body_start: &str) -> bool {
    let attached = head.headers.get("content-disposition").is_some_and(|d| {
        d.trim_start()
            .to_ascii_lowercase()
            .starts_with("attachment")
    });
    let seen = body_start.is_empty()
        || body_start.starts_with("text/")
        || body_start.ends_with("+xml")
        || body_start.ends_with("+json")
        || matches!(
            body_start,
            "application/json"
                | "application/xml"
                | "application/javascript"
                | "application/x-javascript"
                | "image/png"
                | "image/jpeg"
                | "image/gif"
                | "image/webp"
                | "image/bmp"
                | "image/x-icon"
                | "image/vnd.microsoft.icon"
        );
    attached || !seen
}

/// The name that the server proposes, or the one in the address, without anything that could take it out of its folder.
pub fn file_name(head: &Head, wanted: &str) -> String {
    let given = head.headers.get("content-disposition").and_then(|d| {
        let part = |k: &str| {
            d.split(';').skip(1).find_map(|p| {
                let (n, v) = p.split_once('=')?;
                n.trim()
                    .eq_ignore_ascii_case(k)
                    .then(|| v.trim().trim_matches('"').to_string())
            })
        };
        let long = part("filename*").and_then(|v| {
            let text = v.splitn(3, '\'').nth(2)?.to_string();
            Some(String::from_utf8_lossy(&percent_decode(text.as_bytes())).into_owned())
        });
        long.or_else(|| part("filename"))
    });
    let path = head.url.path();
    let last = path.rsplit('/').next().unwrap_or_default();
    let from_url = String::from_utf8_lossy(&percent_decode(last.as_bytes())).into_owned();
    let name = given
        .or_else(|| (!wanted.is_empty()).then(|| wanted.to_string()))
        .unwrap_or(from_url);
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '/' | '\\' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Without a dot in front: it would be hidden.
    let clean = clean.trim().trim_start_matches('.');
    let mut end = clean.len().min(180);
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    if clean.is_empty() {
        "descarga".into()
    } else {
        clean[..end].into()
    }
}

/// Creates the file without touching any other: `foto (2).png`.
fn create(folder: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    store::make_folder(folder)?;
    let (stem, end) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    for n in 1..10_000 {
        let path = folder.join(if n == 1 {
            name.to_string()
        } else {
            format!("{stem} ({n}){end}")
        });
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            r => return Ok((r?, path)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub fn save(
    mut from: Opened,
    name: &str,
    folder: &Path,
    cancel: &Cancel,
    mut tell: impl FnMut(Progress),
) {
    let (mut file, path) = match create(folder, name) {
        Ok(f) => f,
        Err(e) => return tell(Progress::End(Status::Failed(e.to_string()))),
    };
    // With compression, the length is not that of the file.
    let plain = from.head.headers.get("content-encoding").is_none();
    let total = from
        .head
        .headers
        .get("content-length")
        .filter(|_| plain)
        .and_then(|l| l.parse().ok());
    tell(Progress::Started {
        path: path.clone(),
        total,
    });
    let mut piece = vec![0; 64 << 10];
    let (mut got, mut last) = (0, Instant::now());
    let end = loop {
        if cancel.is_cancelled() {
            break Status::Stopped;
        }
        match from.read(&mut piece) {
            Ok(0) => {
                break file
                    .sync_all()
                    .map_or_else(|e| Status::Failed(e.to_string()), |()| Status::Done);
            }
            Ok(n) => {
                if let Err(e) = file.write_all(&piece[..n]) {
                    break Status::Failed(e.to_string());
                }
                got += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) if cancel.is_cancelled() => break Status::Stopped,
            Err(e) => break Status::Failed(crate::texts::error(&Opened::error(&e)).0.into()),
        }
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            tell(Progress::Got(got));
        }
    };
    if end != Status::Done {
        // Half a file only confuses.
        let _ = std::fs::remove_file(path);
    }
    tell(Progress::Got(got));
    tell(Progress::End(end));
}

/// In the file manager of the system.
pub fn open_folder(folder: &Path) {
    let child = std::process::Command::new("xdg-open")
        .arg(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn();
    match child {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
        }
        Err(e) => eprintln!("liminal-browser: xdg-open: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let name = |url: &str, d: &str, wanted: &str| {
            let mut h = crate::service::own_page(url.parse().unwrap(), String::new()).head;
            h.headers = lb_net::Headers::default();
            if !d.is_empty() {
                h.headers.set("content-disposition", d);
            }
            file_name(&h, wanted)
        };
        let u = "https://example.com/a/inform%C3%A9.pdf?x";
        assert_eq!(name(u, "", ""), "informé.pdf");
        assert_eq!(name(u, "", "otro.pdf"), "otro.pdf");
        assert_eq!(
            name(u, "attachment; filename=\"../../.bashrc\"", ""),
            "_.._.bashrc"
        );
        assert_eq!(
            name(
                u,
                "attachment; filename=a.txt; filename*=UTF-8''a%C3%B1o.txt",
                ""
            ),
            "año.txt"
        );
        assert_eq!(name("https://example.com/", "", ""), "descarga");
        assert_eq!(
            name(u, "attachment; filename=\"foto\u{202e}gnp.exe\"", ""),
            "foto_gnp.exe"
        );
    }
}
