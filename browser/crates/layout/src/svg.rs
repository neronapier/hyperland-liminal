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

pub(crate) fn inline_picture(
    document: &Document,
    styles: &lb_css::Styles,
    fonts: &Fonts,
    node: lb_dom::NodeId,
) -> Option<Picture> {
    let _ = (document, styles, fonts, node);
    None
}

pub(crate) fn natural_size(
    document: &Document,
    node: lb_dom::NodeId,
) -> Option<(Option<f32>, Option<f32>, Option<f32>)> {
    let _ = (document, node);
    None
}

/// As in the `d` of a `<path>`.
pub(crate) fn path_data(d: &str) -> lb_gfx::Path {
    let _ = d;
    lb_gfx::Path::default()
}
