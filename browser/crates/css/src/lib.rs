//! CSS: text into sheets, and a document with its sheets into a `ComputedStyle` for each element.
//!
//! ```
//! use lb_css::{Engine, Environment, Origin, State, Stylesheet};
//! let document = lb_dom::Document::new();
//! let mut engine = Engine::new(Environment::default());
//! engine.set_sheets(vec![Stylesheet::parse("p { color: red }", Origin::Author).into()]);
//! engine.update(&document, &State::default());
//! for node in document.subtree(document.root()) {
//!     if let Some(style) = engine.styles().get(node) {
//!         println!("{:?}", style.layout.display);
//!     }
//! }
//! ```
mod calc;
mod color;
mod custom;
mod engine;
mod keywords;
mod sheet;
pub mod style;
mod values;

pub use color::{Color, Hue, Interpolation, Rgba, Space};
pub use custom::CustomProperties;
pub use engine::{
    Changes, Damage, Engine, Environment, FontMetrics, GuessedMetrics, Measures, Piece, Pseudo,
    State, Styles,
};
pub use sheet::{Origin, Stylesheet};
pub use style::ComputedStyle;
pub use values::{Length, Position2, Url};
