//! Comparing values for equality the way fn:deep-equal, fn:distinct-values and fn:index-of do (F&O 3.1 section
//! 14.2), with the Unicode codepoint collation.

use super::item::{Atomic, AtomicValue, Item};
use super::operators::{CompareOp, value_compare};
use crate::tree::{Document, NodeKind, NodeRef};

fn is_nan(a: &Atomic) -> bool {
    match a.value() {
        AtomicValue::Double(d) => d.is_nan(),
        AtomicValue::Float(f) => f.is_nan(),
        _ => false,
    }
}

/// The same name: namespace and local name (a namespace node's: its prefix, in no namespace).
fn same_name(a: &NodeRef, b: &NodeRef) -> bool {
    a.local_name() == b.local_name() && a.namespace_uri() == b.namespace_uri()
}

/// The same number of attributes, and each of a's with an attribute of b of the same name and value.
fn same_attributes(a: &NodeRef, b: &NodeRef) -> bool {
    let (da, db) = (&a.doc, &b.doc);
    let count = da.attribute_count_of(a.index);
    if count != db.attribute_count_of(b.index) {
        return false;
    }
    let (first_a, first_b) = (da.first_attribute_of(a.index), db.first_attribute_of(b.index));
    (first_a..first_a + count).all(|i| {
        let attribute = NodeRef::attribute(da, i);
        (first_b..first_b + count).any(|j| {
            let other = NodeRef::attribute(db, j);
            same_name(&attribute, &other) && da.attribute_value(i) == db.attribute_value(j)
        })
    })
}

/// The element and text children of a document or element node (what deep-equal compares of its content).
fn element_and_text_children(parent: &NodeRef) -> Vec<u32> {
    let doc = &parent.doc;
    let mut out = Vec::new();
    let mut child = doc.first_child_of(parent.index);
    while child != Document::NONE {
        if matches!(doc.kind_of(child), NodeKind::Element | NodeKind::Text) {
            out.push(child);
        }
        child = doc.next_sibling_of(child);
    }
    out
}

/// Never recursive: the pairs still to compare are a list of our own.
fn deep_equal_nodes(first: &NodeRef, second: &NodeRef) -> bool {
    let mut work = vec![(first.clone(), second.clone())];
    while let Some((a, b)) = work.pop() {
        let kind = a.kind();
        if kind != b.kind() {
            return false;
        }
        match kind {
            NodeKind::Element | NodeKind::Document => {
                if kind == NodeKind::Element && (!same_name(&a, &b) || !same_attributes(&a, &b)) {
                    return false;
                }
                // An untyped element has mixed content: its element and text children, in order.
                let (ca, cb) = (element_and_text_children(&a), element_and_text_children(&b));
                if ca.len() != cb.len() {
                    return false;
                }
                for (x, y) in ca.iter().zip(&cb).rev() {
                    work.push((NodeRef::node(&a.doc, *x), NodeRef::node(&b.doc, *y)));
                }
            }
            NodeKind::Attribute | NodeKind::ProcessingInstruction | NodeKind::Namespace => {
                if !same_name(&a, &b) || a.string_value() != b.string_value() {
                    return false;
                }
            }
            NodeKind::Text | NodeKind::Comment => {
                if a.doc.text_of(a.index) != b.doc.text_of(b.index) {
                    return false;
                }
            }
        }
    }
    true
}

fn deep_equal_items(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Atomic(x), Item::Atomic(y)) => atomic_equal(x, y, true),
        (Item::Node(m), Item::Node(n)) => deep_equal_nodes(m, n),
        _ => false,
    }
}

/// a eq b (untyped atomic values as strings); with nan_equal, NaN is equal to NaN. Values eq cannot compare are not
/// equal - false, never an error.
pub fn atomic_equal(a: &Atomic, b: &Atomic, nan_equal: bool) -> bool {
    if is_nan(a) || is_nan(b) {
        return nan_equal && is_nan(a) && is_nan(b);
    }
    value_compare(CompareOp::Eq, a, b).unwrap_or(false)
}

/// fn:deep-equal (F&O 3.1 section 14.2.3): the same length, and each pair of items deep-equal - atomic values by
/// atomic_equal with NaN equal to NaN, nodes by kind, name (namespace and local name), attributes (as a set), their
/// element and text children in order (comments and processing instructions do not count), and text.
pub fn deep_equal(a: &[Item], b: &[Item]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| deep_equal_items(x, y))
}
