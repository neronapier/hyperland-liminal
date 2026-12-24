//! Bytes per node of the tree: `cargo run --release -p lb-dom --example memoria`.
use lb_dom::*;

fn main() {
    println!("NodeId {} B", size_of::<NodeId>());
    println!("Option<NodeId> {} B", size_of::<Option<NodeId>>());
    println!("Attribute {} B", size_of::<Attribute>());
    println!("Element {} B", size_of::<Element>());
    println!("NodeData {} B", size_of::<NodeData>());
    println!("Node {} B", size_of::<Node>());
}
