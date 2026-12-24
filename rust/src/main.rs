#[allow(dead_code, reason = "part of it is only for liminal-admin")]
mod accounts;
#[allow(dead_code, reason = "installing is for liminal-admin")]
mod cards;
mod cli;
mod commands;
#[allow(dead_code, reason = "shared with the installer")]
mod country;
mod graphics;
#[allow(dead_code, reason = "part of it is only for liminal-admin")]
mod hibernation;
#[allow(dead_code, reason = "part of it is only for liminal-admin and the installer")]
mod luks;
mod util;

fn main() {
    // Die quietly when a reader closes the pipe, like any other command.
    // SAFETY: called before any thread exists.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let mut args = std::env::args_os().map(|a| a.to_string_lossy().into_owned());
    // Two programs call it by the name of a link, with arguments of their own.
    let name = args.next().unwrap_or_default();
    let args = if name.ends_with(commands::share::LINK) {
        vec!["share".into()]
    } else if name.ends_with(commands::apps::secure::LINK) {
        // The kernel, that can be missing, and the images that it has made.
        ["root-secure".into(), "seal".into()].into_iter().chain(args.filter(|a| a.starts_with('/'))).collect()
    } else {
        args.collect()
    };
    std::process::exit(cli::run(args));
}
