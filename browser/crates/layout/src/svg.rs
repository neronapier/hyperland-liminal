use crate::{Content, Picture, Size};
use lb_dom::Document;
use lb_gfx::DisplayList;
use lb_text::Fonts;
use std::sync::Arc;

/// An SVG file as an image: for `<img>`, backgrounds and the like. It does not run scripts nor ask for anything
/// outside of it. `None` if its root is not `<svg>`.
pub fn svg_picture(document: &Document, fonts: &Fonts) -> Option<Picture> {
    let _ = fonts;
    let root = document
        .children(document.root())
        .find(|n| document.element(*n).is_some())?;
    (document.element(root)?.name == "svg").then(|| Picture {
        content: Content::Drawing(Arc::new(DisplayList::default()), Size::default()),
        width: None,
        height: None,
        ratio: None,
    })
}
