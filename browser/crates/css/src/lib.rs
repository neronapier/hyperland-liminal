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
mod animate;
mod calc;
mod cascade;
mod color;
mod color_syntax;
mod computed;
mod context;
mod counters;
mod css;
mod custom;
mod declaration;
mod engine;
mod flat;
mod generate;
mod hints;
mod images;
mod keywords;
mod kinds;
mod matching;
mod media;
mod motion;
mod parser;
mod properties;
mod rules;
mod selectors;
mod sheet;
mod shorthands;
pub mod style;
mod table;
mod tokens;
mod update;
mod values;
mod variables;

pub use color::{Color, Hue, Interpolation, Rgba, Space};
pub use custom::CustomProperties;
pub use declaration::Declarations;
pub use engine::{
    Changes, Damage, Engine, Environment, FontMetrics, GuessedMetrics, Measures, Moving, Piece,
    Pseudo, State, Styles,
};
pub use flat::{assigned_nodes, assigned_slot, flat_children};
pub use media::{MediaList, picture_source, source_size, supports_condition, supports_property};
pub use motion::{Phase, Timing, Transition};
pub use selectors::Selector;
pub use sheet::{
    FontDisplay, FontFace, FontSource, Import, Keyframe, Keyframes, Origin, Stylesheet,
};
pub use style::ComputedStyle;
pub use values::{Length, Position2, Url};
