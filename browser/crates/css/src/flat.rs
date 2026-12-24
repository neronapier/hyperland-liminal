//! The tree that is shown: the one of the document with the shadow trees in their place.
use lb_dom::{Document, NodeId};

/// What hangs from `node` when showing it: the contents of its shadow tree if it has one, what has been put in it if
/// it is a `<slot>` of one, or its children.
pub fn flat_children(document: &Document, node: NodeId) -> Vec<NodeId> {
    if let Some(s) = document.shadow(node) {
        return document.children(s.root).collect();
    }
    let assigned = assigned_nodes(document, node);
    if assigned.is_empty() {
        document.children(node).collect()
    } else {
        assigned
    }
}

/// The children of the host that go in this `<slot>` (`slot.assignedNodes()`).
pub fn assigned_nodes(document: &Document, slot: NodeId) -> Vec<NodeId> {
    let Some(e) = document.element(slot).filter(|e| e.name == "slot") else {
        return vec![];
    };
    let root = document.tree_root(slot);
    let Some(host) = document.host(root) else {
        return vec![];
    };
    let Some(shadow) = document
        .shadow(host)
        .filter(|s| s.root == root && !s.manual_slots)
    else {
        return vec![];
    };
    let name = e.attribute("name").unwrap_or("");
    // Only the first one with each name gets something.
    let first = document.subtree(shadow.root).find(|n| {
        document
            .element(*n)
            .is_some_and(|e| e.name == "slot" && e.attribute("name").unwrap_or("") == name)
    });
    if first != Some(slot) {
        return vec![];
    }
    let wanted = |n: &NodeId| match document.element(*n) {
        Some(e) => e.attribute("slot").unwrap_or("") == name,
        None => name.is_empty() && matches!(document.node(*n).data, lb_dom::NodeData::Text(_)),
    };
    document.children(host).filter(wanted).collect()
}

/// The `<slot>` that shows `node`, a child of a host.
pub fn assigned_slot(document: &Document, node: NodeId) -> Option<NodeId> {
    let shadow = document.shadow(document.parent(node)?)?;
    let name = match document.element(node) {
        Some(e) => e.attribute("slot").unwrap_or(""),
        None => "",
    };
    let slot = document.subtree(shadow.root).find(|n| {
        document
            .element(*n)
            .is_some_and(|e| e.name == "slot" && e.attribute("name").unwrap_or("") == name)
    })?;
    assigned_nodes(document, slot)
        .contains(&node)
        .then_some(slot)
}
