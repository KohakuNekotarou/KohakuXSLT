//! The serializer's tests (ported from the C++ test_serializer, expectations unchanged).

use super::*;
use crate::tree::{NodeRef, parse_document};
use crate::xml::ParseOptions;

fn serialized(xml: &str, omit_declaration: bool) -> String {
    let doc = parse_document(xml.as_bytes(), &ParseOptions::default()).unwrap();
    serialize_node(&NodeRef::root(&doc), &SerializeOptions { omit_xml_declaration: omit_declaration })
}

#[test]
fn serialize_escapes_text_and_attributes() {
    assert_eq!(
        serialized("<a x=\"&lt;&amp;&quot;&#x9;&#xA;&#xD;'>\">&lt;&amp;&gt;\"'</a>", true),
        "<a x=\"&lt;&amp;&quot;&#x9;&#xA;&#xD;'>\">&lt;&amp;&gt;\"'</a>"
    );
    assert_eq!(serialized("<a>x&#xD;y</a>", true), "<a>x&#xD;y</a>");
}

#[test]
fn serialize_roundtrip_sample() {
    assert_eq!(
        serialized("<?xml version=\"1.0\"?><!--c--><r xmlns=\"u\" xmlns:p=\"v\"><p:a k=\"1\">t</p:a><b/><?pi d?><?e?></r>", false),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!--c--><r xmlns=\"u\" xmlns:p=\"v\"><p:a k=\"1\">t</p:a><b/><?pi d?><?e?></r>"
    );
}

#[test]
fn serialize_adds_missing_namespace_declaration() {
    let doc = parse_document(b"<r xmlns:p=\"v\" xmlns=\"u\"><p:a q=\"1\" p:k=\"2\"><b/></p:a></r>", &ParseOptions::default()).unwrap();
    let a = NodeRef::node(&doc, doc.first_child_of(NodeRef::document_element(&doc).index));
    assert_eq!(serialize_node(&a, &SerializeOptions { omit_xml_declaration: true }), "<p:a xmlns=\"u\" xmlns:p=\"v\" q=\"1\" p:k=\"2\"><b/></p:a>");
}

#[test]
fn serialize_undeclares_default_namespace_when_needed() {
    assert_eq!(serialized("<a xmlns=\"u\"><b xmlns=\"\"/></a>", true), "<a xmlns=\"u\"><b xmlns=\"\"/></a>");
}

#[test]
fn serialize_100k_deep() {
    let depth = 100_000;
    let xml = "<a>".repeat(depth) + "x" + &"</a>".repeat(depth);
    assert!(serialized(&xml, true) == xml);
}

#[test]
fn encodings_give_their_bytes() {
    use super::encoding::encode;
    assert_eq!(encode("UTF-16LE", "a").unwrap(), [0x61, 0]);
    assert_eq!(encode("utf-16", "a").unwrap(), [0, 0x61]);
    assert_eq!(encode("UTF-16BE", "\u{1F600}").unwrap(), [0xD8, 0x3D, 0xDE, 0x00]);
    assert_eq!(encode("UTF-32LE", "a").unwrap(), [0x61, 0, 0, 0]);
    assert_eq!(encode("UTF-32", "a").unwrap(), [0, 0, 0, 0x61]);
    assert_eq!(encode("UTF-8", "\u{E9}").unwrap(), [0xC3, 0xA9]);
    assert_eq!(encode("ISO-8859-1", "\u{E9}").unwrap(), [0xE9]);
    assert_eq!(encode("US-ASCII", "a").unwrap(), [0x61]);
    assert_eq!(encode("US-ASCII", "\u{E9}").unwrap_err().code, "SERE0008");
    assert_eq!(encode("ISO-8859-1", "\u{100}").unwrap_err().code, "SERE0008");
    assert_eq!(encode("x-unknown", "a").unwrap_err().code, "SESU0007");
}
