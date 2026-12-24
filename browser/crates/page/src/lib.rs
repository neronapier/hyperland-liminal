//! A page: joins loading, script, style, layout and painting. See `browser/README.md`.
mod cssx;
pub mod draw;
pub mod events;
pub mod fonts;
pub mod forms;
pub mod images;
pub mod input;
mod load;
pub mod page;
mod popup;
pub mod protocol;
pub mod state;
pub mod web;
pub mod wire;
pub mod world;
