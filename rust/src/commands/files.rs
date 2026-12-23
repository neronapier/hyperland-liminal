//! `files`: the engine of Archivos, the file manager. The window (`archivos.qml`) keeps `files serve`
//! running and both exchange one JSON object per line. The parts, from the bottom up:
//!
//! - [`uri`], [`disk`], [`trash`], [`mime`]: names, system calls and standards.
//! - [`ops`]: copying, moving and deleting without losing anything. [`archive`]: compressing.
//! - [`list`], [`views`]: contents of folders, kept up to date. [`info`]: details of a file.
//! - [`apps`], [`clip`], [`drives`], [`service`], [`window`]: the rest of the desktop.
//! - [`engine`]: attends to the window.
use crate::{
    cli::{Args, Command, flag},
    util::*,
};
use serde_json::Value;
use std::io::{Read, Write};

mod apps;
mod archive;
mod clip;
mod disk;
mod drives;
mod engine;
mod info;
mod list;
mod mime;
mod ops;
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
        ],
        needs: &["qs"],
        notify: true,
        run: open,
    },
    Command {
        name: "files serve",
        about: "Motor de Archivos: lee peticiones en JSON por la entrada estándar",
        needs: &[archive::TOOL, "ffprobe"],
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

fn open(a: Args) -> Res<i32> {
    let how = match () {
        () if a.flag("--properties") => window::Place::Properties,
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
