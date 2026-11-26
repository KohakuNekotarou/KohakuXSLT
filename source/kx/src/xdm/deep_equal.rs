//! Comparing values for equality the way fn:deep-equal, fn:distinct-values and fn:index-of do (F&O 3.1 section
//! 14.2), strings under a collation.

use super::item::{Atomic, AtomicValue, Item};
use super::operators::{CompareOp, value_compare};
use crate::collation::Collation;
use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind, NodeRef};

/// Whether a is an xs:double or xs:float NaN.
pub(crate) fn is_nan(a: &Atomic) -> bool {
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

/// The same number of attributes, and each of a's with an attribute of b of the same name and a value equal under
/// the collation (an untyped attribute's typed value is xs:untypedAtomic: eq compares it as a string).
fn same_attributes(a: &NodeRef, b: &NodeRef, collation: &Collation) -> bool {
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
            same_name(&attribute, &other) && collation.equal(da.attribute_value(i), db.attribute_value(j))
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

/// Never recursive: the pairs still to compare are a list of our own. Text, comments, processing instructions and
/// attribute values compare under the collation; names and namespace nodes by code point.
fn deep_equal_nodes(first: &NodeRef, second: &NodeRef, collation: &Collation) -> bool {
    let mut work = vec![(first.clone(), second.clone())];
    while let Some((a, b)) = work.pop() {
        let kind = a.kind();
        if kind != b.kind() {
            return false;
        }
        match kind {
            NodeKind::Element | NodeKind::Document => {
                if kind == NodeKind::Element && (!same_name(&a, &b) || !same_attributes(&a, &b, collation)) {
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
            NodeKind::Attribute | NodeKind::ProcessingInstruction => {
                if !same_name(&a, &b) || !collation.equal(&a.string_value(), &b.string_value()) {
                    return false;
                }
            }
            NodeKind::Namespace => {
                if !same_name(&a, &b) || a.string_value() != b.string_value() {
                    return false;
                }
            }
            NodeKind::Text | NodeKind::Comment => {
                if !collation.equal(a.doc.text_of(a.index), b.doc.text_of(b.index)) {
                    return false;
                }
            }
        }
    }
    true
}

/// FOTY0015 when a sequence deep-equal is to compare holds a function that is not a map or an array.
fn check_no_function(sequence: &[Item]) -> Result<(), XPathError> {
    if sequence.iter().any(|item| matches!(item, Item::Function(_))) {
        return Err(XPathError::new("FOTY0015", "fn:deep-equal cannot compare a function that is not a map or an array"));
    }
    Ok(())
}

/// a eq b (untyped atomic values as strings, strings under collation, a date/time value without a timezone in
/// implicit_timezone); with nan_equal, NaN is equal to NaN. Values eq cannot compare are not equal - false, never
/// an error.
pub fn atomic_equal(a: &Atomic, b: &Atomic, nan_equal: bool, implicit_timezone: i16, collation: &Collation) -> bool {
    if is_nan(a) || is_nan(b) {
        return nan_equal && is_nan(a) && is_nan(b);
    }
    value_compare(CompareOp::Eq, a, b, implicit_timezone, collation).unwrap_or(false)
}

/// fn:deep-equal (F&O 3.1 section 14.2.1): the same length, and each pair of items deep-equal - atomic values by
/// atomic_equal with NaN equal to NaN; nodes by kind, name (namespace and local name), attributes (as a set), their
/// element and text children in order (comments and processing instructions do not count), and text; maps by size
/// and, for each entry, an entry of the other with the same key and a deep-equal value; arrays by size and their
/// members in order. FOTY0015 for a function that is not a map or an array. The pairs of sequences still to compare
/// are a list of our own, so values nested any number of levels deep are compared without recursion. A date/time
/// value without a timezone compares in implicit_timezone; strings compare under collation at every level (map keys
/// by op:same-key, never collated).
pub fn deep_equal(a: &[Item], b: &[Item], implicit_timezone: i16, collation: &Collation) -> Result<bool, XPathError> {
    let mut work: Vec<(&[Item], &[Item])> = vec![(a, b)];
    while let Some((x, y)) = work.pop() {
        check_no_function(x)?;
        check_no_function(y)?;
        if x.len() != y.len() {
            return Ok(false);
        }
        for (i, j) in x.iter().zip(y) {
            let equal = match (i, j) {
                (Item::Atomic(p), Item::Atomic(q)) => atomic_equal(p, q, true, implicit_timezone, collation),
                (Item::Node(m), Item::Node(n)) => deep_equal_nodes(m, n, collation),
                (Item::Map(m), Item::Map(n)) => {
                    if m.size() != n.size() {
                        return Ok(false);
                    }
                    for (key, value) in m.entries() {
                        let Some(other) = n.get(key) else {
                            return Ok(false);
                        };
                        work.push((value, other));
                    }
                    true
                }
                (Item::Array(p), Item::Array(q)) => {
                    if p.size() != q.size() {
                        return Ok(false);
                    }
                    work.extend(p.members().iter().zip(q.members()).map(|(v, w)| (v.as_slice(), w.as_slice())));
                    true
                }
                _ => false,
            };
            if !equal {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
