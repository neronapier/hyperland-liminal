//! Liminal Browser: the window, and the main process that serves the pages.
use lb_net::{Config, Url};
use lb_text::Fonts;
use std::{path::PathBuf, process::ExitCode};

pub mod address;
pub mod app;
pub mod bases;
pub mod capture;
pub mod child;
pub mod downloads;
mod guests;
pub mod icons;
pub mod inherited;
pub mod keyboard;
pub mod line;
pub mod link;
pub mod pages;
pub mod picker;
pub mod player;
pub mod process;
pub mod profile;
pub mod sandbox;
pub mod service;
pub mod session;
pub mod store;
pub mod texts;
pub mod theme;
pub mod trim;
pub mod ui;
pub mod unpack;
pub mod wayland;
pub mod windows;

use texts::{T, t};

/// An address or a file. What cannot be either is `None`.
pub fn address(text: &str) -> Option<Url> {
    let path = PathBuf::from(text);
    if path.exists() {
        return Url::from_file_path(&std::fs::canonicalize(path).ok()?);
    }
    text.parse::<Url>()
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https" | "file" | "data" | "about"))
}

pub fn run(args: Vec<String>) -> ExitCode {
    let first = args.first().map(String::as_str);
    let closed = matches!(first, Some(child::OPTION | child::CHECK | unpack::OPTION));
    // Before anything else: afterwards there are files of its own.
    let alone = if closed {
        inherited::close()
    } else {
        inherited::keep()
    };
    if let Err(e) = alone {
        eprintln!("liminal-browser: no se pudieron soltar los archivos heredados: {e}");
        return ExitCode::FAILURE;
    }
    trim::large_apart();
    match first {
        Some(child::OPTION) => return child::run(false),
        Some(child::CHECK) => return child::run(true),
        Some(unpack::OPTION) => return unpack::run(),
        _ => {}
    }
    let mut o = capture::Options::default();
    let (mut target, mut out, mut tells, mut apart) = (None, None, false, true);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut number = || {
            args.next()
                .and_then(|n| n.parse::<f32>().ok())
                .filter(|n| *n >= 1.0 && *n <= 20_000.0)
        };
        let ok = match a.as_str() {
            "--captura" => {
                out = args.next().map(PathBuf::from);
                out.is_some()
            }
            "--ancho" => number().map(|n| o.width = n as u32).is_some(),
            "--alto" => number()
                .map(|n| (o.height, o.whole) = (n as u32, false))
                .is_some(),
            "--escala" => number().map(|n| o.scale = n.min(4.0)).is_some(),
            "--oscuro" => {
                o.dark = true;
                true
            }
            "--consola" => {
                tells = true;
                true
            }
            // To compare, and to know whose a fault is.
            "--marcos-juntos" => {
                apart = false;
                true
            }
            "--help" | "--ayuda" | "-h" => {
                println!("{}", t(T::Usage));
                return ExitCode::SUCCESS;
            }
            "--version" => {
                println!("Liminal Browser {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            f if f.starts_with("--") => false,
            _ => {
                target = Some(a.clone());
                true
            }
        };
        if !ok {
            eprintln!("{}: {a}\n\n{}", t(T::BadOption), t(T::Usage));
            return ExitCode::from(2);
        }
    }
    let config = Config {
        language: texts::language().into(),
        data: Some("/usr/share/liminal-browser".into()),
        unpack: Some(unpack::Unpackers::new(process::program())),
        ..Config::default()
    };
    let Some(out) = out else {
        return window(config, target, tells, apart);
    };
    let Some(url) = target.as_deref().and_then(address) else {
        eprintln!("{}: {}", t(T::BadAddress), target.unwrap_or_default());
        return ExitCode::from(2);
    };
    let done = service::Service::new(config)
        .and_then(|s| capture::capture(s, Fonts::system(), url, &o))
        .map_err(|e| texts::error(&e).0.to_string())
        .and_then(|(s, done)| {
            for m in s.told() {
                if let lb_page::protocol::ToShell::Console { text, .. } = m {
                    eprintln!("{text}");
                }
            }
            let saved = s.page.with_pixels(|p| capture::save(p, &out));
            match saved {
                Some(Ok(())) => Ok(done),
                Some(Err(e)) => Err(format!("{}: {e}", out.display())),
                None => Err(t(T::Blank).into()),
            }
        });
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("{}", t(T::Slow));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn window(mut config: Config, target: Option<String>, tells: bool, apart: bool) -> ExitCode {
    config.profile = store::profile();
    let done = service::Service::new(config)
        .map_err(|e| texts::error(&e).0.into())
        .and_then(|s| wayland::run(s, target, tells, apart));
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("liminal-browser: {e}");
            ExitCode::FAILURE
        }
    }
}
