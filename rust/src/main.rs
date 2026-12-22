mod ai;
mod colors;
mod desktop;
mod gcloud;
mod gpu;
mod hyprconfig;
mod i18n;
mod image_cmd;
mod image_ops;
mod install;
mod kde;
mod keyring;
mod m3;
mod quantize;
mod regions;
mod thumbnails;
mod util;
mod wallpaper;

const HELP: &str = "\
liminal: herramientas de hyperland-liminal

  install | uninstall | update | doctor
  wallpaper | colors | kde | image | thumbnails | hyprconfig
  ai | gcloud | keyring | music | record | gpu
  emoji | launch | snip-search | geoclue-agent | lock | i18n
";

fn main() {
    // Die quietly when a reader closes the pipe, like any other command.
    // SAFETY: called before any thread exists.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = if args.is_empty() { "help".to_owned() } else { args.remove(0) };
    // Modules with several commands get the command name back as first argument.
    let with = |mut a: Vec<String>| {
        a.insert(0, cmd.clone());
        a
    };
    let result = match cmd.as_str() {
        "wallpaper" | "colors" => wallpaper::run(with(args)),
        "kde" => kde::run(args),
        "image" => image_cmd::run(args),
        "thumbnails" => thumbnails::run(args),
        "hyprconfig" => hyprconfig::run(args),
        "ai" => ai::run(args),
        "gcloud" => gcloud::run(args),
        "keyring" => keyring::run(args),
        "gpu" => gpu::run(args),
        "i18n" => i18n::run(args),
        "music" | "record" | "emoji" | "launch" | "snip-search" | "geoclue-agent" | "lock" => desktop::run(with(args)),
        "install" | "uninstall" | "update" | "doctor" => install::run(with(args)),
        "version" | "--version" | "-V" => {
            println!("liminal {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(0)
        }
        _ => Err(format!("orden desconocida: {cmd}\n\n{HELP}")),
    };
    std::process::exit(result.unwrap_or_else(|e| {
        eprintln!("liminal: {e}");
        1
    }));
}
