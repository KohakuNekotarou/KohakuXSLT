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
        "<a x=\"&lt;&amp;&#34;&#x9;&#xA;&#xD;'&gt;\">&lt;&amp;&gt;\"'</a>"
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

/// The code of the error serializing items as params ask gives under a limit of max_bytes, or the length written.
fn metered(items: &[Item], params: &SerializationParams, max_bytes: u64) -> Result<usize, String> {
    let mut dc = crate::xpath::DynamicContext::default();
    dc.limits.max_bytes = max_bytes;
    let written = serialize_metered(items, params, &mut || Ok(()), &dc.meter()).map(|s| s.len()).map_err(|e| e.code);
    assert!(dc.bytes_made() <= max_bytes);
    written
}

fn methods() -> [SerializationParams; 4] {
    [Method::Xml, Method::Text, Method::Json, Method::Adaptive].map(|method| SerializationParams { method, ..SerializationParams::default() })
}

#[test]
fn serialized_output_is_counted() {
    let doc = parse_document(format!("<r>{}</r>", "<e>text</e>".repeat(10_000)).as_bytes(), &ParseOptions::default()).expect("it parses");
    let tree = [Item::Node(NodeRef::root(&doc))];
    let xml = SerializationParams::default();
    assert_eq!(metered(&tree, &xml, 50 << 10), Err("KXLM0003".to_owned()));
    assert!(metered(&tree, &xml, 1 << 20).is_ok_and(|n| n > 100_000));
    assert!(metered(&tree, &xml, 0).is_ok_and(|n| n > 100_000));
    // Each method, a string of 200,000 characters.
    let string = [Item::Atomic(crate::xdm::item::Atomic::string("text ".repeat(40_000)))];
    for params in methods() {
        assert_eq!(metered(&string, &params, 50 << 10), Err("KXLM0003".to_owned()), "{:?}", params.method);
        assert!(metered(&string, &params, 1 << 20).is_ok_and(|n| n >= 200_000), "{:?}", params.method);
    }
    // A separator between many items.
    let many: Vec<Item> = (0..10_000).map(|_| Item::Atomic(crate::xdm::item::Atomic::string("a"))).collect();
    for mut params in methods().into_iter().filter(|p| p.method != Method::Json) {
        params.item_separator = Some("-".repeat(100));
        assert_eq!(metered(&many, &params, 50 << 10), Err("KXLM0003".to_owned()), "{:?}", params.method);
    }
}

#[test]
fn a_character_map_cannot_outgrow_the_limit() {
    // A million characters, each written as a million: written first and counted after, it would end the process.
    let string = [Item::Atomic(crate::xdm::item::Atomic::string("a".repeat(1_000_000)))];
    for mut params in methods() {
        params.use_character_maps = vec![('a', "x".repeat(1_000_000))];
        assert_eq!(metered(&string, &params, 16 << 20), Err("KXLM0003".to_owned()), "{:?}", params.method);
    }
    let mut params = SerializationParams { method: Method::Text, ..SerializationParams::default() };
    params.use_character_maps = vec![('a', "xyz".to_owned())];
    assert_eq!(metered(&[Item::Atomic(crate::xdm::item::Atomic::string("banana"))], &params, 1 << 10), Ok(12));
}
