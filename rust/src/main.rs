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
    let args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    std::process::exit(cli::run(args));
}
