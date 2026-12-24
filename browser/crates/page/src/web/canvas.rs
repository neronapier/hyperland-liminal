//! `<canvas>`.
use super::core::{Table, class, members};

pub fn classes(t: &mut Table) {
    class!(t, "HTMLCanvasElement", "HTMLElement", |c| {
        int "width" = "width" or 300, "height" = "height" or 150;
        fun "getContext" 1 { None::<bool> }
        fun "toDataURL" 0 { "data:," }
    });
}
