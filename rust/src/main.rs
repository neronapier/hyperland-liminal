#[allow(dead_code, reason = "part of it is only for liminal-admin")]
mod accounts;
#[allow(dead_code, reason = "installing is for liminal-admin")]
mod cards;
mod cli;
mod commands;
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
    let share = args.next().is_some_and(|name| name.ends_with(commands::share::LINK));
    let args = if share { vec!["share".into()] } else { args.collect() };
    std::process::exit(cli::run(args));
}
