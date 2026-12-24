//! One module per topic. To add a command, add it to the `COMMANDS` of its module; to add a module,
//! add it to the two lists below. `system` has its own list, one table for each page of the settings.
use crate::cli::Command;

pub mod ai;
pub mod apps;
pub mod clipboard;
pub mod colors;
pub mod emoji;
pub mod fetch;
pub mod files;
pub mod gcloud;
pub mod gpu;
pub mod hyprconfig;
pub mod i18n;
pub mod image;
pub mod install;
pub mod kde;
pub mod key;
pub mod keyring;
pub mod launch;
pub mod music;
pub mod privacy;
pub mod record;
pub mod session;
pub mod share;
mod shell;
pub mod shot;
pub mod system;
pub mod thumbnails;
pub mod tools;
pub mod wallpaper;

/// In the order `liminal --help` shows them.
const TABLES: &[&[Command]] = &[
    install::COMMANDS,
    apps::COMMANDS,
    wallpaper::COMMANDS,
    colors::COMMANDS,
    kde::COMMANDS,
    thumbnails::COMMANDS,
    image::COMMANDS,
    hyprconfig::COMMANDS,
    launch::COMMANDS,
    files::COMMANDS,
    tools::COMMANDS,
    record::COMMANDS,
    privacy::COMMANDS,
    share::COMMANDS,
    music::COMMANDS,
    emoji::COMMANDS,
    shot::COMMANDS,
    clipboard::COMMANDS,
    fetch::COMMANDS,
    key::COMMANDS,
    session::COMMANDS,
    shell::COMMANDS,
    keyring::COMMANDS,
    gpu::COMMANDS,
    ai::COMMANDS,
    gcloud::COMMANDS,
    i18n::COMMANDS,
];

pub fn all() -> impl Iterator<Item = &'static Command> {
    TABLES.iter().chain(system::TABLES).copied().flatten()
}
