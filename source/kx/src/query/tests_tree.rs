//! The tree a host builds: its nodes numbered by the host, the numbers found again from the nodes.

use super::{HostTree, HostTreeBuilder};
use crate::serialize::{SerializeOptions, serialize_node};
use crate::tree::{Document, NodeRef, parse_document};
use crate::xml::ParseOptions;

/// doc(7) > p(1, @style="Body" 2) > "ab"(3) + em(4) > "c"(5)
fn paragraph() -> HostTree {
    let mut b = HostTreeBuilder::new(7);
    b.start_element("p", 1).unwrap();
    b.attribute("style", "Body", 2).unwrap();
    b.text("ab", 3).unwrap();
    b.start_element("em", 4).unwrap();
    b.text("c", 5).unwrap();
    b.end_element().unwrap();
    b.end_element().unwrap();
    b.finish().unwrap()
}

/// The ids of the tree's nodes, in document order.
fn ids(tree: &HostTree) -> Vec<Option<u64>> {
    (0..tree.document().node_count() as u32).map(|i| tree.id_of(&NodeRef::node(tree.document(), i))).collect()
}

#[test]
fn elements_attributes_and_texts_keep_their_ids() {
    let tree = paragraph();
    assert_eq!(serialize_node(&tree.root(), &SerializeOptions { omit_xml_declaration: true }), "<p style=\"Body\">ab<em>c</em></p>");
    assert_eq!(ids(&tree), [Some(7), Some(1), Some(3), Some(4), Some(5)]);
    assert_eq!(tree.id_of(&NodeRef::attribute(tree.document(), 0)), Some(2));
}

#[test]
fn adjacent_texts_are_one_node_with_the_first_id() {
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    b.text("a", 3).unwrap();
    b.text("", 9).unwrap();
    b.text("b", 4).unwrap();
    b.end_element().unwrap();
    let tree = b.finish().unwrap();
    assert_eq!(ids(&tree), [Some(0), Some(1), Some(3)]);
    assert_eq!(NodeRef::node(tree.document(), 2).string_value(), "ab");
}

#[test]
fn empty_text_makes_no_node() {
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    b.text("", 3).unwrap();
    b.end_element().unwrap();
    let tree = b.finish().unwrap();
    assert_eq!(tree.document().node_count(), 2);
    assert_eq!(tree.document().first_child_of(1), Document::NONE);
}

#[test]
fn any_characters_are_kept() {
    let text = "\u{0}\u{3}\u{18}\u{feff}x";
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    b.text(text, 3).unwrap();
    b.end_element().unwrap();
    let tree = b.finish().unwrap();
    assert_eq!(NodeRef::node(tree.document(), 1).string_value(), text);
    assert_eq!(text.chars().count(), 5);
}

#[test]
fn nodes_of_other_trees_have_no_id() {
    let tree = paragraph();
    let other = parse_document(b"<p style='Body'>ab<em>c</em></p>", &ParseOptions::default()).unwrap();
    assert_eq!(tree.id_of(&NodeRef::root(&other)), None);
    assert_eq!(tree.id_of(&NodeRef::node(&other, 1)), None);
}

#[test]
fn mistakes_are_errors() {
    for name in ["1x", "a:b", ""] {
        assert!(HostTreeBuilder::new(0).start_element(name, 1).is_err(), "{name}");
        let mut b = HostTreeBuilder::new(0);
        b.start_element("p", 1).unwrap();
        assert!(b.attribute(name, "v", 2).is_err(), "{name}");
    }
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    b.text("t", 2).unwrap();
    assert!(b.attribute("a", "v", 3).is_err(), "an attribute after a text");
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    b.attribute("a", "v", 2).unwrap();
    assert!(b.attribute("a", "w", 3).is_err(), "one attribute twice");
    assert!(HostTreeBuilder::new(0).attribute("a", "v", 1).is_err(), "an attribute with no element");
    assert!(HostTreeBuilder::new(0).end_element().is_err(), "end_element with nothing open");
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    assert!(b.finish().is_err(), "finish with p open");
}

#[test]
fn deep_and_wide_trees_build() {
    let mut b = HostTreeBuilder::new(0);
    for i in 0..100_000 {
        b.start_element("e", i + 1).unwrap();
    }
    for _ in 0..100_000 {
        b.end_element().unwrap();
    }
    let tree = b.finish().unwrap();
    assert_eq!(tree.document().node_count(), 100_001);
    assert_eq!(tree.id_of(&NodeRef::node(tree.document(), 100_000)), Some(100_000));
    drop(tree);
    let wide: u64 = if cfg!(debug_assertions) { 100_000 } else { 1_000_000 };
    let mut b = HostTreeBuilder::new(0);
    for i in 0..wide {
        b.start_element("p", i + 1).unwrap();
        b.end_element().unwrap();
    }
    let tree = b.finish().unwrap();
    assert_eq!(tree.document().node_count() as u64, wide + 1);
    assert_eq!(tree.id_of(&NodeRef::node(tree.document(), wide as u32)), Some(wide));
}

#[test]
fn a_host_tree_goes_to_other_threads() {
    fn send_and_sync<T: Send + Sync>(_: &T) {}
    let tree = paragraph();
    send_and_sync(&tree);
    let clone = tree.clone();
    let id = std::thread::spawn(move || clone.id_of(&clone.root())).join().unwrap();
    assert_eq!(id, Some(7));
}
