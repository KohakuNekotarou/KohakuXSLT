//! fn:serialize (F&O 3.1 section 14.9.1): its parameters as a map and as an element, and sequence normalization
//! (Serialization 3.1 section 2) - M2h Task 1. The cases follow qt3tests' fn/serialize.xml.

use super::test_helpers::run_on;

const DOC: &str = "<doc><x>1</x><x>2</x></doc>";
const OUTPUT: &str = "http://www.w3.org/2010/xslt-xquery-serialization";

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run_on(DOC, expression), *expected, "{expression}");
    }
}

/// An output:serialization-parameters element holding inside, as an XPath expression.
fn element(inside: &str) -> String {
    format!("parse-xml('<output:serialization-parameters xmlns:output=\"{OUTPUT}\">{inside}</output:serialization-parameters>')/*")
}

const PLAIN: &str = r#"string "<doc><x>1</x><x>2</x></doc>""#;

#[test]
fn serialize_parameters_as_a_map() {
    check(&[
        ("serialize(.)", PLAIN),
        ("serialize(., ())", PLAIN),
        ("serialize(., map{})", PLAIN),
        ("starts-with(serialize(., map{'omit-xml-declaration': false()}), '<?xml version=\"1.0\" encoding=\"UTF-8\"?><doc>')", "boolean true"),
        ("contains(serialize(., map{'omit-xml-declaration': false(), 'standalone': true()}), 'standalone=\"yes\"')", "boolean true"),
        ("contains(serialize(., map{'omit-xml-declaration': false(), 'standalone': false()}), 'standalone=\"no\"')", "boolean true"),
        ("contains(serialize(., map{'omit-xml-declaration': false(), 'standalone': ()}), 'standalone')", "boolean false"),
        ("serialize(., map{'omit-xml-declaration': false(), 'standalone': ' omit '})", "XPTY0004"),
        ("serialize(., map{'method': 'xml', 'indent': 'yes'})", "XPTY0004"),
        ("serialize(., map{'indent': (true(), false())})", "XPTY0004"),
        ("serialize(., map{'indent': xs:untypedAtomic('false')})", PLAIN),
        ("serialize(., map{'xindent': true(), QName('http://vendor.example.com/', 'xindent'): true(), QName('', 'indent'): true()})", PLAIN),
        ("serialize(., map{'use-character-maps': true()})", "XPTY0004"),
        ("serialize(., map{'use-character-maps': map{'$$': 'x'}})", "SEPM0016"),
        ("serialize(., map{'use-character-maps': map{'x': xs:untypedAtomic('j')}})", "XPTY0004"),
        ("serialize(., map{'use-character-maps': map{QName('urn:x', 'x'): 'abc'}})", "XPTY0004"),
        ("serialize(., map{'method': QName('', 'xml')})", "XPTY0004"),
        ("serialize(., map{'method': 1})", "XPTY0004"),
        ("serialize(., map{'method': 'nonsense'})", "SEPM0016"),
        ("serialize(., map{'method': QName('urn:x', 'm')})", "SEPM0016"),
        ("serialize(., map{'html-version': 'five'})", "XPTY0004"),
        ("serialize(., map{'html-version': 5})", PLAIN),
        ("string-length(serialize(., map{'cdata-section-elements': [QName('', 'x')]})) gt 0", "boolean true"),
        ("serialize(., map{'omit-xml-declaration': true(), 'standalone': true()})", "SEPM0009"),
        ("serialize(., map{'encoding': 'klingon'})", "SESU0007"),
        ("serialize(., 1)", "XPTY0004"),
        ("serialize(., parse-xml('<wrong/>')/*)", "XPTY0004"),
    ]);
}

#[test]
fn serialize_parameters_as_an_element() {
    check(&[
        (&format!("serialize(., {})", element("")), PLAIN),
        (&format!("starts-with(serialize(., {}), '<?xml')", element("<output:omit-xml-declaration value=\"no\"/>")), "boolean true"),
        (&format!("serialize(., {})", element("<output:indent value=\"maybe\"/>")), "SEPM0017"),
        (&format!("serialize(., {})", element("<output:indent value=\"yes\"/><output:indent value=\"yes\"/>")), "SEPM0019"),
        (&format!("serialize(., parse-xml('<output:serialization-parameters xmlns:output=\"{OUTPUT}\"/>'))"), "XPTY0004"),
        (&format!("serialize(., parse-xml('<serialization-parameters xmlns=\"{OUTPUT}/wrong\"/>')/*)"), "XPTY0004"),
    ]);
}

#[test]
fn serialize_normalizes_the_sequence() {
    check(&[
        ("serialize(1 to 10, map{'item-separator': '|'})", r#"string "1|2|3|4|5|6|7|8|9|10""#),
        ("serialize((1, 2, 3))", r#"string "1 2 3""#),
        ("serialize(())", r#"string """#),
        ("serialize([1, [2, 3]])", r#"string "1 2 3""#),
        ("serialize(('a', parse-xml('<b/>'), 'c'))", r#"string "a<b/>c""#),
        ("serialize(//x/text(), map{'item-separator': '=='})", r#"string "1==2""#),
        ("serialize((//x/text(), 'z'))", r#"string "12z""#),
        ("serialize(('a', 'b'), map{'item-separator': ''})", r#"string "ab""#),
        ("serialize((//x, 'y'), map{'item-separator': ','})", r#"string "<x>1</x>,<x>2</x>,y""#),
        ("serialize(parse-xml('<a x=\"1\"/>')/a/@x)", "SENR0001"),
        ("serialize(name#1)", "SENR0001"),
        ("serialize(map{})", "SENR0001"),
        ("serialize([map{}])", "SENR0001"),
        ("serialize(parse-xml('<a/>')/a/namespace::xml)", "SENR0001"),
        ("serialize(xs:date('2011-04-06'))", r#"string "2011-04-06""#),
        ("serialize(//comment())", r#"string """#),
    ]);
}
