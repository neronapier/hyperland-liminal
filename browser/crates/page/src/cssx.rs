//! What the page needs of style sheets and `lb-css` does not offer yet. Each piece goes away when it does.
use lb_css::{Environment, Styles, Stylesheet, Url};

pub struct FontFace {
    pub family: String,
    pub weight: (f32, f32),
    pub italic: bool,
    pub stretch: (f32, f32),
    pub ranges: Vec<(u32, u32)>,
    pub sources: Vec<Source>,
}

pub enum Source {
    Local(String),
    Url { url: String, format: Option<String> },
}

pub fn imports(_: &Stylesheet, _: &Environment) -> Vec<String> {
    vec![]
}
pub fn font_faces(_: &Stylesheet, _: &Environment) -> Vec<FontFace> {
    vec![]
}
pub fn images(_: &Styles) -> Vec<Url> {
    vec![]
}
pub fn matches_media(list: &str, _: &Environment) -> bool {
    !list.contains("print")
}
