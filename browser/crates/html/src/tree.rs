//! Provisional: a single text.
use crate::Options;
use crate::tokenizer::Tokenizer;
use encoding_rs::Encoding;
use lb_dom::{Document, NodeData, NodeId};

pub(crate) struct Tree {
    into: Option<NodeId>,
}

pub(crate) struct Builder<'a> {
    pub doc: &'a mut Document,
    pub tree: &'a mut Tree,
}

impl Tree {
    pub(crate) fn new(_: &Options) -> Self {
        Self { into: None }
    }
    pub(crate) fn for_fragment(
        _: &Options,
        doc: &mut Document,
        _: NodeId,
        _: &mut Tokenizer,
    ) -> (Self, NodeId) {
        let into = doc.create(NodeData::Fragment);
        (Self { into: Some(into) }, into)
    }
    pub(crate) fn close_fragment(&mut self, _: &mut Document) {}
    pub(crate) fn held(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.into.into_iter()
    }
    pub(crate) fn take_script(&mut self) -> Option<NodeId> {
        None
    }
    pub(crate) fn take_encoding(&mut self) -> Option<&'static Encoding> {
        None
    }
}

impl Builder<'_> {
    pub(crate) fn text(&mut self, text: &str) {
        let into = *self.tree.into.get_or_insert_with(|| {
            let html = self.doc.create_element("html");
            let body = self.doc.create_element("body");
            self.doc.append(self.doc.root(), html);
            self.doc.append(html, body);
            body
        });
        self.doc.insert_text(into, None, text);
    }
}
