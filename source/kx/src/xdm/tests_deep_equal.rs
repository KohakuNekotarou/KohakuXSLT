//! The deep-equal tests (ported from the C++ test_deep_equal, expectations unchanged).

use super::item::{Atomic, Item};
use super::types::Type;
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;
use crate::tree::{NodeRef, parse_document};
use crate::xml::ParseOptions;

/// fn:deep-equal of sequences without function items (which never raise an error), the implicit timezone UTC.
fn deep_equal(a: &[Item], b: &[Item]) -> bool {
    super::deep_equal::deep_equal(a, b, 0, &crate::collation::Collation::codepoint()).unwrap()
}

/// atomic_equal, the implicit timezone UTC.
fn atomic_equal(a: &Atomic, b: &Atomic, nan_equal: bool) -> bool {
    super::deep_equal::atomic_equal(a, b, nan_equal, 0, &crate::collation::Collation::codepoint())
}

fn int(v: i64) -> Item {
    Item::Atomic(Atomic::integer(Integer::from(v)))
}

fn atom(a: Atomic) -> Item {
    Item::Atomic(a)
}

/// Whether the documents a and b, each read with its own name table, are deep-equal.
fn documents_equal(a: &str, b: &str) -> bool {
    let da = parse_document(a.as_bytes(), &ParseOptions::default()).unwrap();
    let db = parse_document(b.as_bytes(), &ParseOptions::default()).unwrap();
    deep_equal(&[Item::Node(NodeRef::root(&da))], &[Item::Node(NodeRef::root(&db))])
}

#[test]
fn deep_equal_atomic() {
    assert!(deep_equal(&[int(1), int(2)], &[atom(Atomic::decimal(Decimal::from(1))), atom(Atomic::double(2.0))]));
    assert!(deep_equal(&[atom(Atomic::string("a"))], &[atom(Atomic::from_string("a", Type::UntypedAtomic))]));
    assert!(deep_equal(&[atom(Atomic::double(f64::NAN))], &[atom(Atomic::double(f64::NAN))]));
    assert!(deep_equal(&[atom(Atomic::float(f32::NAN))], &[atom(Atomic::double(f64::NAN))]));
    assert!(!deep_equal(&[int(1)], &[atom(Atomic::string("1"))])); // not comparable: false, not an error
    assert!(!deep_equal(&[int(1), int(2)], &[int(1)]));
    assert!(deep_equal(&[], &[]));
    assert!(!deep_equal(&[atom(Atomic::boolean(true))], &[int(1)]));
    assert!(deep_equal(&[atom(Atomic::from_string("u", Type::AnyUri))], &[atom(Atomic::string("u"))]));
    assert!(!atomic_equal(&Atomic::double(f64::NAN), &Atomic::double(f64::NAN), false));
    assert!(atomic_equal(&Atomic::double(f64::NAN), &Atomic::double(f64::NAN), true));
    assert!(!atomic_equal(&Atomic::integer(Integer::from(1)), &Atomic::string("1"), true));
    assert!(atomic_equal(&Atomic::integer(Integer::from(1)), &Atomic::double(1.0), false));
}

#[test]
fn deep_equal_nodes() {
    // Attributes in any order; comments and processing instructions among the children do not count.
    assert!(documents_equal("<a x=\"1\" y=\"2\"><b>t</b><!--c--></a>", "<a y=\"2\" x=\"1\"><b>t</b></a>"));
    assert!(!documents_equal("<a><b/></a>", "<a><c/></a>"));
    assert!(!documents_equal("<a>t</a>", "<a>u</a>"));
    assert!(!documents_equal("<a x=\"1\"/>", "<a x=\"2\"/>"));
    assert!(!documents_equal("<a x=\"1\"/>", "<a x=\"1\" y=\"1\"/>"));
    // Names compare by namespace and local name, not by prefix.
    assert!(documents_equal("<p:a xmlns:p=\"u\"/>", "<q:a xmlns:q=\"u\"/>"));
    assert!(!documents_equal("<p:a xmlns:p=\"u\"/>", "<p:a xmlns:p=\"v\"/>"));
    assert!(documents_equal("<a><?p x?>t</a>", "<a>t</a>"));
    // An untyped element has mixed content: its element and text children are compared as sequences, so two text
    // nodes are not one (F&O 3.1 section 14.2.3).
    assert!(!documents_equal("<a>t<!--c-->u</a>", "<a>tu</a>"));
    assert!(documents_equal("<!--x--><a/>", "<a/><?p?>"));
    let doc = parse_document(b"<a x=\"1\"><b/>7</a>", &ParseOptions::default()).unwrap();
    let a = NodeRef::document_element(&doc);
    let x = NodeRef::attribute(&doc, doc.first_attribute_of(a.index));
    assert!(!deep_equal(&[Item::Node(a.clone())], &[atom(Atomic::string("7"))]));
    assert!(!deep_equal(&[Item::Node(a.clone())], &[Item::Node(NodeRef::root(&doc))]));
    assert!(deep_equal(&[Item::Node(a.clone())], &[Item::Node(a)]));
    assert!(deep_equal(&[Item::Node(x.clone())], &[Item::Node(x)]));
    // A deep tree is compared without recursion.
    let deep = "<e>".repeat(100_000) + &"</e>".repeat(100_000);
    assert!(documents_equal(&deep, &deep));
}
