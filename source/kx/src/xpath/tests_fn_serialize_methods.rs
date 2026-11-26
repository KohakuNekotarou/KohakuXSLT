//! The text, JSON and adaptive output methods (Serialization 3.1 sections 8-10) through fn:serialize - M2h Task 4.
//! The cases follow the specification and qt3tests' fn/serialize.xml (serialize-json-*, serialize-adaptive-*).
//! JSON's backslash-u escapes are written "%u" here; j() turns them into the escape.

use std::time::{Duration, Instant};

use super::test_helpers::run;

fn j(s: &str) -> String {
    s.replace("%u", "\\u")
}

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(&j(expression)), j(expected), "{expression}");
    }
}

fn string(text: &str) -> String {
    format!("string \"{text}\"")
}

#[test]
fn text_method() {
    check(&[
        ("serialize(parse-xml('<a>x &lt; <b>y</b></a>'), map{'method': 'text'})", &string("x < y")),
        ("serialize((1, 2), map{'method': 'text'})", &string("1 2")),
        ("serialize(parse-xml('<a>x<!--c--><?p d?>y</a>'), map{'method': 'text'})", &string("xy")),
        ("serialize('a$b', map{'method': 'text', 'use-character-maps': map{'$': '#'}})", &string("a#b")),
        ("serialize(parse-xml('<a>&#xE9;</a>'), map{'method': 'text', 'encoding': 'US-ASCII'})", "SERE0008"),
        ("serialize((), map{'method': 'text'})", &string("")),
    ]);
}

#[test]
fn text_and_json_normalization_form() {
    // Serialization 3.1 sections 8.1.9 and 9.1.9 (qt3 method-json's "suc&#807;on") - M2g Task 2.
    check(&[
        ("serialize(parse-xml('<a>e&#x301;</a>'), map{'method': 'text', 'normalization-form': 'NFC'})", &string("\u{E9}")),
        ("serialize('e\u{301}', map{'method': 'text', 'normalization-form': 'none'})", &string("e\u{301}")),
        ("serialize('suc\u{327}on', map{'method': 'json', 'normalization-form': 'NFC'})", &string("\"su\u{E7}on\"")),
        ("serialize(map{'e\u{301}': 'A\u{30A}'}, map{'method': 'json', 'normalization-form': 'NFC'})", &string("{\"\u{E9}\":\"\u{C5}\"}")),
        ("serialize('suc\u{327}on', map{'method': 'json', 'normalization-form': 'NFQ'})", "SESU0011"),
    ]);
}

#[test]
fn json_method() {
    let json = "map{'method': 'json'}";
    let on = |value: &str| format!("serialize({value}, {json})");
    check(&[
        (&on("[]"), &string("[]")),
        (&on("array{1, 2, (3, 4, 5), 6}"), &string("[1,2,3,4,5,6]")),
        (&on("[1, 2, [3, 4, 5], 6]"), &string("[1,2,[3,4,5],6]")),
        (&on("()"), &string("null")),
        (&on("map{}"), &string("{}")),
        (&on("12.5"), &string("12.5")),
        (&on("true()"), &string("true")),
        (&on("false()"), &string("false")),
        (&on("map{'abc': 23}"), &string("{\"abc\":23}")),
        (&on("parse-json('[1, 2, 3, \"four\", true, false, null]')"), &string("[1,2,3,\"four\",true,false,null]")),
        (&on("'abc\"def'"), &string("\"abc\\\"def\"")),
        (&on("'abc\\def'"), &string("\"abc\\\\def\"")),
        (&on("map{'uri': xs:anyURI('http://www.w3.org/')}"), &string("{\"uri\":\"http:\\/\\/www.w3.org\\/\"}")),
        (&on("codepoints-to-string((10, 9, 13, 127, 133))"), &string("\"\\n\\t\\r%u007F%u0085\"")),
        ("serialize(codepoints-to-string(119070), map{'method': 'json', 'encoding': 'ISO-8859-1'})", &string("\"%uD834%uDD1E\"")),
        (&on("[number('NaN')]"), "SERE0020"),
        (&on("xs:double('INF')"), "SERE0020"),
        (&on("(1, 2)"), "SERE0023"),
        (&on("map{'a': (1, 2)}"), "SERE0023"),
        (&on("map{xs:QName('foo'): 1, 'foo': 2}"), "SERE0022"),
        ("serialize(map{xs:QName('foo'): 1, 'foo': 2}, map{'method': 'json', 'allow-duplicate-names': true()})", &string("{\"foo\":1,\"foo\":2}")),
        (&on("map{1: 'a', 10: 'j'}"), &string("{\"1\":\"a\",\"10\":\"j\"}")),
        (&on("xs:date('2011-04-06')"), &string("\"2011-04-06\"")),
        (&on("[0, 0, xs:untypedAtomic('abcd')]"), &string("[0,0,\"abcd\"]")),
        (&on("parse-xml('<a><!-- hello world --></a>')//comment()"), &string("\"<!-- hello world -->\"")),
        (&on("parse-xml('<a>text</a>')"), &string("\"<a>text<\\/a>\"")),
        ("serialize(parse-xml('<a>x<b>y</b></a>'), map{'method': 'json', 'json-node-output-method': 'text'})", &string("\"xy\"")),
        (&on("name#1"), "SERE0021"),
        ("serialize(map{'a': [1, 2]}, map{'method': 'json', 'indent': true()})", &string("{\n  \"a\": [\n    1,\n    2\n  ]\n}")),
        ("serialize([1, 2, 3], map{'method': 'json', 'indent': 23})", "XPTY0004"),
        ("serialize('$', map{'method': 'json', 'use-character-maps': map{'$': '\"'}})", &string("\"\"\"")),
    ]);
}

#[test]
fn adaptive_method() {
    let on = |value: &str| format!("serialize({value}, map{{'method': 'adaptive', 'item-separator': ';'}})");
    check(&[
        (&on("(1, 2, 3)"), &string("1;2;3")),
        ("serialize((parse-xml('<a/>'), parse-xml('<b/>')), map{'method': 'adaptive', 'item-separator': ';', 'indent': false(), 'omit-xml-declaration': true()})", &string("<a/>;<b/>")),
        (&on("(parse-xml('<a x=\"1\"/>')/a/@x, parse-xml('<b y=\"2\"/>')/b/@y)"), &string("x=\"1\";y=\"2\"")),
        (&on("(map{1: true(), 2: false()}, map{8: 80, 9: 90})"), &string("map{1:true(),2:false()};map{8:80,9:90}")),
        (&on("'a\"b'"), &string("\"a\"\"b\"")),
        (&on("(1.5e0, 1e10, -0.5e0, xs:double('INF'))"), &string("1.5e0;1.0e10;-5.0e-1;INF")),
        (&on("(xs:QName('x'), QName('urn:p', 'p:a'))"), &string("Q{}x;Q{urn:p}a")),
        (&on("(xs:date('2015-07-17'), xs:float(1.5), xs:int(3), 2.5)"), &string("xs:date(\"2015-07-17\");xs:float(\"1.5\");3;2.5")),
        (&on("(xs:untypedAtomic('u'), xs:anyURI('http://x'))"), &string("\"u\";\"http://x\"")),
        (&on("[1, (2, 3), ()]"), &string("[1,(2,3),()]")),
        (&on("[map{'a': 1}]"), &string("[map{\"a\":1}]")),
        (&on("(fn:exists#1, math:pi#0, function($a) { $a }, true())"), &string("fn:exists#1;math:pi#0;(anonymous-function)#1;true()")),
        (&on("parse-xml('<a xmlns:p=\"u\"/>')/a/namespace::p"), &string("xmlns:p=\"u\"")),
        ("serialize((1, 2), map{'method': 'adaptive'})", &string("1\n2")),
    ]);
}

#[test]
fn methods_review_focus() {
    // Deep arrays: no recursion, linear output.
    let started = Instant::now();
    check(&[
        ("string-length(serialize(fold-left(1 to 100000, [], function($a, $i) { [$a] }), map{'method': 'json'}))", "integer 200002"),
        ("string-length(serialize(fold-left(1 to 100000, [], function($a, $i) { [$a] }), map{'method': 'adaptive'}))", "integer 200002"),
        ("string-length(serialize(fold-left(1 to 100000, map{}, function($m, $i) { map{'a': $m} }), map{'method': 'json'}))", "integer 600002"),
    ]);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
