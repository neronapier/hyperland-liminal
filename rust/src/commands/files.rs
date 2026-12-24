//! `files`: the engine of Archivos, the file manager. The window (`archivos.qml`) keeps `files serve`
//! running and both exchange one JSON object per line. The parts, from the bottom up:
//!
//! - [`uri`], [`disk`], [`trash`], [`mime`]: names, system calls and standards.
//! - [`ops`]: copying, moving and deleting without losing anything. [`archive`]: compressing.
//! - [`list`], [`views`]: contents of folders, kept up to date. [`info`]: details of a file.
//! - [`remote`]: what is not in this computer and may stop answering. [`gvfs`], [`network`], [`phone`]: servers and phones.
//! - [`apps`], [`clip`], [`drives`], [`service`], [`window`]: the rest of the desktop.
//! - [`engine`]: attends to the window.
use crate::{
    cli::{Args, Command, flag, opt},
    util::*,
};
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

mod apps;
mod archive;
mod clip;
mod disk;
pub mod drives;
mod engine;
mod gvfs;
mod info;
mod list;
mod mime;
mod network;
mod ops;
mod phone;
mod remote;
mod service;
mod trash;
pub mod uri;
mod views;
mod window;

pub const COMMANDS: &[Command] = &[
    Command {
        name: "files open",
        args: "[ruta...]",
        about: "Abre Archivos, el administrador de archivos; sin ruta, en la carpeta personal",
        options: &[
            flag(&["-s", "--select"], "muestra los archivos seleccionados en su carpeta, sin entrar en ninguna"),
            flag(&["-p", "--properties"], "muestra sus propiedades"),
            flag(&["-w", "--with"], "pregunta con qué programa se abren"),
        ],
        needs: &["qs"],
        notify: true,
        run: open,
    },
    Command {
        name: "files find",
        args: "<palabras...>",
        about: "Archivos de la carpeta personal con esas palabras en el nombre, los más cercanos primero, en JSON",
        options: &[opt(&["--max"], "<n>", "cuántos como mucho; 5 si falta")],
        run: |a| {
            let (max, end) = (a.number("--max", 5)?, Instant::now() + Duration::from_secs(2));
            let mut found = vec![];
            let words = list::words(&a.rest.join(" "));
            if !words.is_empty() && max > 0 {
                let each = |e: list::Entry| {
                    found.push(e);
                    found.len() < max
                };
                list::search(&home(), &words, false, each, || Instant::now() < end);
            }
            found.sort_by(|a, b| a.path.parent().cmp(&b.path.parent()).then_with(|| a.key.cmp(&b.key)));
            println!("{}", Value::from(found.iter().map(list::Entry::json).collect::<Vec<_>>()));
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "files serve",
        about: "Motor de Archivos: lee peticiones en JSON por la entrada estándar",
        needs: &[archive::TOOL, "ffprobe", "gio", "smbclient", "ssh-keyscan", "secret-tool"],
        run: |_| engine::run(),
        ..Command::BASE
    },
    Command {
        name: "files clipboard",
        about: "Mantiene en el portapapeles los archivos que lee por la entrada estándar",
        options: &[flag(&["--cut"], "para moverlos al pegarlos")],
        run: clipboard,
        ..Command::BASE
    },
    Command {
        name: "files service",
        about: "Atiende a los programas que piden «Mostrar en la carpeta»; lo inicia D-Bus",
        run: |_| service::run(),
        ..Command::BASE
    },
];

/// For the other small programs of Umbra, which are not a file manager but handle files with the same care.
pub fn open_window(qml: &str, target: &str, title: &str, what: &Value) -> Res<i32> {
    window::start(qml, target, title, what).map(|()| 0)
}

/// `image/png`.
pub fn type_of(p: &Path) -> String {
    info::type_of(p)
}

pub fn kind_of(p: &Path) -> &'static str {
    mime::kind(&info::type_of(p))
}

/// The files of its folder that are of the same group, in the order of Archivos.
pub fn same_kind(p: &Path, kind: &str) -> Vec<PathBuf> {
    let mut all = vec![];
    let hidden = uri::name(p).starts_with('.');
    let _ = list::read(p.parent().unwrap_or(Path::new("/")), |e| {
        // By name: opening each one would take long in a big folder.
        if !e.dir && (hidden || !e.hidden) && mime::database().by_name(&e.name).is_some_and(|t| mime::kind(t) == kind) {
            all.push(e);
        }
        true
    });
    all.sort_by(|a, b| a.key.cmp(&b.key).then_with(|| a.name.cmp(&b.name)));
    let mut all: Vec<PathBuf> = all.into_iter().map(|e| e.path).collect();
    if !all.iter().any(|f| f == p) {
        all.insert(0, p.into());
    }
    all
}

pub fn trash_one(p: &Path) -> Res {
    trash::put(p).map(drop).map_err(|e| disk::about(p, &e))
}

pub fn copy_one(p: &Path) -> Res {
    clip::set(&[uri::of(p)], false)
}

pub fn free_name(p: &Path) -> PathBuf {
    disk::free_name(p, false, "")
}

pub fn check_name(name: &str) -> Res {
    disk::check_name(name).map(drop)
}

pub fn rename_new(from: &Path, to: &Path) -> Res {
    disk::rename_new(from, to).map_err(|e| disk::about(to, &e))
}

/// Name for what is not finished yet.
pub fn temporary(dir: &Path) -> PathBuf {
    disk::temporary(dir)
}

pub fn user_dirs() -> Vec<(&'static str, PathBuf)> {
    info::user_dirs()
}

pub fn user_dir(key: &str) -> Option<PathBuf> {
    info::user_dirs().into_iter().find(|d| d.0 == key).map(|d| d.1)
}

fn open(a: Args) -> Res<i32> {
    let how = match () {
        () if a.flag("--properties") => window::Place::Properties,
        () if a.flag("--with") => window::Place::Choose,
        () if a.flag("--select") => window::Place::Select,
        () => window::Place::Open,
    };
    window::open(&a.rest, how).map(|()| 0)
}

fn clipboard(a: Args) -> Res<i32> {
    let mut uris = String::new();
    std::io::stdin().read_to_string(&mut uris).map_err(|e| e.to_string())?;
    clip::hold(&uris, a.flag("--cut")).map(|()| 0)
}

/// Where the window reads.
pub struct Out;

impl Out {
    fn send(&self, v: Value) {
        let mut line = v.to_string();
        line.push('\n');
        // If the window is gone, there is nobody to tell.
        let _ = std::io::stdout().lock().write_all(line.as_bytes());
        let _ = std::io::stdout().flush();
    }
}

#[cfg(test)]
mod tests;
