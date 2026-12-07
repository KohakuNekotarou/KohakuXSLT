//! The version of XML whose characters a string may hold (XSLT 3.0 section 4.1: XML 1.0's, or XML 1.1's in the mode a
//! host asks for), and what serializing as XML 1.0 or 1.1 makes of the characters only XML 1.1 has (Serialization 3.1
//! section 5.1.1) - M3f Task 5.2.

use super::test_helpers::{EvalSetup, run, run_with};
use crate::core::xmlchars::XmlVersion;

fn v11(expression: &str) -> String {
    run_with(expression, &EvalSetup { xml_version: XmlVersion::V1_1, ..EvalSetup::default() })
}

#[test]
fn codepoints_to_string_follows_the_version() {
    // XML 1.0 (the default): the control characters it has not are no characters.
    for c in [1, 7, 8, 11, 12, 14, 31] {
        assert_eq!(run(&format!("codepoints-to-string({c})")), "FOCH0001", "{c}");
    }
    assert_eq!(run("string-to-codepoints(codepoints-to-string((9, 10, 13, 127, 133)))"), "integer 9, integer 10, integer 13, integer 127, integer 133");
    // XML 1.1: #x1 to #x1F are characters.
    assert_eq!(v11("string-to-codepoints(codepoints-to-string((1, 7, 8, 11, 12, 14, 31, 127)))"), "integer 1, integer 7, integer 8, integer 11, integer 12, integer 14, integer 31, integer 127");
    for bad in ["0", "65534", "65535", "55296", "1114112", "-1"] {
        assert_eq!(run(&format!("codepoints-to-string({bad})")), "FOCH0001", "{bad}");
        assert_eq!(v11(&format!("codepoints-to-string({bad})")), "FOCH0001", "{bad}");
    }
}

#[test]
fn the_functions_take_the_control_characters() {
    let bell = "codepoints-to-string(7)";
    assert_eq!(v11(&format!("matches({bell}, '^\\p{{Cc}}$')")), "boolean true");
    assert_eq!(v11(&format!("string-length(normalize-space(concat(' ', {bell}, ' ')))")), "integer 1");
    assert_eq!(v11(&format!("upper-case({bell}) = {bell}, translate({bell}, {bell}, 'x'), encode-for-uri({bell})")), "boolean true, string \"x\", string \"%07\"");
    assert_eq!(v11(&format!("tokenize(concat('a', {bell}, 'b'), {bell})")), "string \"a\", string \"b\"");
    // A form feed is no white space: it separates no tokens.
    assert_eq!(v11("contains-token(codepoints-to-string((97, 12, 98)), 'a')"), "boolean false");
    assert_eq!(v11(&format!("compare({bell}, 'a'), deep-equal({bell}, {bell})")), "integer -1, boolean true");
}

#[test]
fn json_keeps_what_the_version_has() {
    // XML 1.0: the character is what the fallback gives (U+FFFD without one); XML 1.1: it is kept.
    assert_eq!(run(r#"string-to-codepoints(parse-json('"\u0007"'))"#), "integer 65533");
    assert_eq!(v11(r#"string-to-codepoints(parse-json('"\u0007\b\f"'))"#), "integer 7, integer 8, integer 12");
    assert_eq!(v11(r#"string-to-codepoints(parse-json('"\u0000\uFFFF"'))"#), "integer 65533, integer 65533");
    assert_eq!(v11(r#"parse-json('"\u0007"', map{'escape': true()})"#), "string \"\\u0007\"");
    assert_eq!(v11(r#"string-to-codepoints(json-to-xml('"\u0007"')/*)"#), "integer 7");
    assert_eq!(v11(r#"xml-to-json(json-to-xml('"\u0007\b"'))"#), "string \"\"\\u0007\\b\"\"");
    assert_eq!(v11("serialize(codepoints-to-string((7, 8)), map{'method': 'json'})"), "string \"\"\\u0007\\b\"\"");
}

#[test]
fn serializing_as_xml_1_0_refuses_what_xml_1_0_has_not() {
    let doc = r#"parse-xml('<?xml version="1.1"?><a b="&#1;">&#7;</a>')"#;
    // Serialization 3.1 section 5.1.1: SERE0006 for a character the version of XML does not permit.
    assert_eq!(run(&format!("serialize({doc})")), "SERE0006");
    assert_eq!(run(&format!("serialize({doc}//text(), map{{'method': 'xml'}})")), "SERE0006");
    assert_eq!(run(&format!("serialize({doc}, map{{'method': 'xhtml'}})")), "SERE0006");
    assert_eq!(run(&format!("serialize({doc}, map{{'cdata-section-elements': QName('', 'a')}})")), "SERE0006");
    // As XML 1.1 they are written as character references.
    assert_eq!(run(&format!("serialize({doc}, map{{'version': '1.1', 'omit-xml-declaration': true()}})")), "string \"<a b=\"&#x1;\">&#x7;</a>\"");
    assert_eq!(run(&format!("serialize({doc}, map{{'version': '1.1', 'omit-xml-declaration': true(), 'cdata-section-elements': QName('', 'a')}})")), "string \"<a b=\"&#x1;\">&#x7;</a>\"");
    // The other methods have no such rule.
    assert_eq!(run(&format!("string-to-codepoints(serialize({doc}, map{{'method': 'text'}}))")), "integer 7");
    // What XML 1.0 has is written as it was: #x7F to #x9F as character references.
    assert_eq!(run("serialize(parse-xml('<a>&#127;&#133;</a>'), map{'omit-xml-declaration': true()})"), "string \"<a>&#x7F;&#x85;</a>\"");
}
