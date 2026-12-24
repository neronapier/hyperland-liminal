//! A page: joins loading, script, style, layout and painting. See `browser/README.md`.
mod bars;
pub mod draw;
pub mod events;
pub mod files;
pub mod fonts;
pub mod forms;
pub mod frames;
pub mod images;
pub mod input;
mod load;
pub mod motion;
pub mod page;
mod popup;
pub mod protocol;
pub mod state;
pub mod web;
pub mod wire;
pub mod world;
