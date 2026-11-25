//! fn:parse-json, fn:json-to-xml and fn:xml-to-json (F&O 3.1 sections 17.5.1, 17.5.3, 17.5.4) - M2e. The
//! expectations are the specification's examples and qt3tests' (fn/parse-json.xml, json-to-xml.xml, xml-to-json.xml).
//! JSON's backslash-u escapes are written "%u" here; j() turns them into the escape in every expression and
//! expectation.

use std::time::{Duration, Instant};

use super::compiler::{compile_xpath, evaluate};
use super::context::{DynamicContext, Limits, StaticContext};
use super::test_helpers::{EvalSetup, run, run_with};
use crate::xdm::item::Item;

/// s with each "%u" made a JSON backslash-u escape.
fn j(s: &str) -> String {
    s.replace("%u", "\\u")
}

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(&j(expression)), j(expected), "{expression}");
    }
}

fn holds(cases: &[&str]) {
    for expression in cases {
        assert_eq!(run(&j(expression)), "boolean true", "{expression}");
    }
}

fn within_ten_seconds(started: Instant) {
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

/// '[' repeated n times, then ']' n times.
fn nested_arrays(n: usize) -> String {
    format!("{}{}", "[".repeat(n), "]".repeat(n))
}

#[test]
fn parse_json_values() {
    holds(&[
        r#"deep-equal(parse-json('{"x":1, "y":[3,4,5]}'), map{"x":1e0,"y":[3e0,4e0,5e0]})"#,
        r#"deep-equal(parse-json('{"x":"\\", "y":"%u0025"}'), map{"x":"\","y":"%"})"#,
        r#"deep-equal(parse-json('{"x":"\\", "y":"%u0025"}', map{'escape':true()}), map{"x":"\\","y":"%"})"#,
        r#"string-to-codepoints(parse-json('{"x":"\\", "y":"%u0000"}')?y) = 65533"#,
        r#"parse-json('{"x":"\\", "y":"%u0000"}', map{'escape':true()})?y = '%u0000'"#,
        r#"parse-json('{"x":"\\", "y":"%u0000"}', map{'fallback':function($s){'['||$s||']'}})?y = '[%u0000]'"#,
        "parse-json('[]') instance of array(*)",
        "parse-json('{}') instance of map(*)",
        r#"parse-json('["\r"]')?1 = codepoints-to-string(13)"#,
        r#"parse-json('"%uFFFF"') = codepoints-to-string(65533)"#,
        r#"parse-json('"\b"') = codepoints-to-string(65533)"#,
        r#"parse-json('["%uD834%udD1E"]')?1 = codepoints-to-string(119070)"#,
        r#"parse-json('["aa%u0030aa"]')?1 = 'aa0aa'"#,
        r#"parse-json('["\/"]')?1 = '/'"#,
    ]);
    check(&[
        (r#"parse-json('"abcd"')"#, r#"string "abcd""#),
        ("parse-json('null')", "()"),
        ("parse-json(())", "()"),
        ("parse-json('-0')", "double -0"),
        ("parse-json('1e400')", "double INF"),
        ("parse-json('true')", "boolean true"),
        ("parse-json('12')", "double 12"),
        (r#"parse-json('"%uFFFF"', map{'fallback':lower-case#1})"#, r#"string "%uffff""#),
        (r#"parse-json('"%uDEAD"', map{'fallback':lower-case#1})"#, r#"string "%udead""#),
        (r#"parse-json('{"%uDEAD":""}', map{'fallback':lower-case#1}) => map:keys()"#, r#"string "%udead""#),
        ("parse-json('[1,2,3,]', map{'liberal':true()})", "FOJS0001"),
        ("parse-json('')", "FOJS0001"),
        ("parse-json('[1]x')", "FOJS0001"),
    ]);
}

#[test]
fn parse_json_options() {
    holds(&[
        r#"deep-equal(parse-json('{"a":1, "b":2, "a":3}', map{'duplicates':'use-first'}), map{"a":1, "b":2})"#,
        r#"deep-equal(parse-json('{"a":1, "b":2, "a":3}', map{'duplicates':'use-last'}), map{"a":3, "b":2})"#,
        r#"deep-equal(parse-json('{"a":1, "b":2, "a":3}', map{}), map{"a":1, "b":2})"#,
        r#"deep-equal(parse-json('{"%%u0010%":"x", "%\n%":"y"}', map{'escape':true(), 'duplicates':'reject'}), map{"%%u0010%":"x", "%\n%":"y"})"#,
        r#"deep-equal(parse-json('{"a":1}', map{'escape':false(), 'fallback':function($s){''}}), map{"a":1})"#,
        r#"deep-equal(parse-json('{"a":1, "b":2}', map{'validate':true()}), map{"a":1, "b":2})"#,
        r#"deep-equal(parse-json('{"a":1, "a":2}', map{xs:untypedAtomic('duplicates'):'use-last'}), map{"a":2})"#,
    ]);
    check(&[
        (r#"parse-json('{"a":1, "b":2, "a":3}', map{'duplicates':'reject'})"#, "FOJS0003"),
        (r#"parse-json('{"a":1}', map{'duplicates':'retain'})"#, "FOJS0005"),
        (r#"parse-json('{"%":"x", "%u0025":"y"}', map{'escape':true(), 'duplicates':'reject'})"#, "FOJS0003"),
        (r#"parse-json('{"/":"x", "\/":"y"}', map{'escape':true(), 'duplicates':'reject'})"#, "FOJS0003"),
        (r#"parse-json('{"%u000a%u0025":"x", "\n%":"y"}', map{'escape':true(), 'duplicates':'reject'})"#, "FOJS0003"),
        (r#"parse-json('{"a":1}', map{'liberal':'liberal'})"#, "XPTY0004"),
        (r#"parse-json('{"a":1}', map{'escape':true(), 'fallback':function($s){''}})"#, "FOJS0005"),
        ("parse-json('{}', 1)", "XPTY0004"),
    ]);
}

#[test]
fn parse_json_fallbacks() {
    check(&[
        (r#"parse-json('"%uDEAD"', map{'fallback':function($s){1}})"#, "XPTY0004"),
        (r#"parse-json('"%uDEAD"', map{'fallback':function($s){error(QName('urn:x', 'E'))}})"#, "E"),
        (r#"parse-json('"%uDEAD"', map{'fallback':function($a, $b){''}})"#, "XPTY0004"),
        (r#"parse-json('"%uD834%uD834"', map{'fallback':function($s){'#'}})"#, "string \"##\""),
        (r#"parse-json('"ok"', map{'fallback':function($s){1}})"#, r#"string "ok""#),
    ]);
}

#[test]
fn parse_json_review_focus() {
    let started = Instant::now();
    let deep = nested_arrays(100_000);
    assert_eq!(run(&format!("array:size(parse-json('{deep}'))")), "integer 1");
    let deep_maps = format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000));
    assert_eq!(run(&format!("map:size(parse-json('{deep_maps}'))")), "integer 1");
    check(&[
        ("string-length(parse-json('\"' || string-join((1 to 1000000) ! 'a') || '\"'))", "integer 1000000"),
        ("array:size(parse-json('[' || string-join((1 to 200000) ! '1', ',') || ']'))", "integer 200000"),
    ]);
    let duplicates = format!("{{{}}}", (1..=100_000).map(|n| format!("\"k\":{n}")).collect::<Vec<_>>().join(","));
    for (policy, expected) in [("use-first", "double 1"), ("use-last", "double 100000"), ("reject", "FOJS0003")] {
        assert_eq!(run(&format!("parse-json('{duplicates}', map{{'duplicates':'{policy}'}})?k")), expected, "{policy}");
    }
    within_ten_seconds(started);
    let short = EvalSetup { limits: Limits { max_sequence_length: 10, ..Limits::default() }, ..EvalSetup::default() };
    let eleven = ["1"; 11].join(",");
    assert_eq!(run_with(&format!("array:size(parse-json('[{eleven}]'))"), &short), "KXLM0001");
    let keys = (1..=11).map(|n| format!("\"k{n}\":1")).collect::<Vec<_>>().join(",");
    assert_eq!(run_with(&format!("map:size(parse-json('{{{keys}}}'))"), &short), "KXLM0001");
    let ten = ["1"; 10].join(",");
    assert_eq!(run_with(&format!("array:size(parse-json('[{ten}]'))"), &short), "integer 10");
}

const FN: &str = "http://www.w3.org/2005/xpath-functions";

#[test]
fn json_to_xml_values() {
    holds(&[
        "json-to-xml('[\"a\"]')//*:string = 'a'",
        "json-to-xml('[true]')//*:boolean = 'true'",
        "count(json-to-xml('[null]')//*:null) = 1 and empty(json-to-xml('[null]')//*:null/node())",
        "json-to-xml('[1]') instance of document-node()",
        "json-to-xml('[1]')/*/namespace::*[name()=''] = 'http://www.w3.org/2005/xpath-functions'",
        r#"json-to-xml('{"cities":{"Brussels":[{"to":"London","distance":322}]}}')//*:number[@key='distance'][1] = 322"#,
        r#"json-to-xml('{"cities":{"Brussels":[{"to":"London","distance":322}]}}')/*:map/*:map[@key='cities']/*:array[@key='Brussels']/*:map/*:string[@key='to'] = 'London'"#,
    ]);
    check(&[
        ("json-to-xml('{}')/*", "element map"),
        ("string(namespace-uri(json-to-xml('[]')/*))", &format!("string \"{FN}\"")),
        ("json-to-xml('[1]')/*/*", "element number"),
        ("string(json-to-xml('[1]')/*/*)", "string \"1\""),
        ("string(json-to-xml('23E0')/*)", "string \"23E0\""),
        ("string(json-to-xml('0.23e+02')/*)", "string \"0.23e+02\""),
        ("string(json-to-xml('-0')/*)", "string \"-0\""),
        (r#"json-to-xml('{"":"", "0":"0"}')/*/*/@key ! string()"#, r#"string "", string "0""#),
        ("json-to-xml(())", "()"),
        ("json-to-xml(codepoints-to-string(65279)||'[1]')/*/*", "element number"),
        (r#"json-to-xml('{"a":3, "b":4, "a":5}')/*/* ! string(@key)"#, r#"string "a", string "b", string "a""#),
        (r#"json-to-xml('{"a":3, "b":4, "a":5}', map{"duplicates":"use-first"})/*/* ! string(@key)"#, r#"string "a", string "b""#),
        (r#"json-to-xml('{"a":3, "b":4, "a":[5, {"x":6}], "c":5}', map{'duplicates':'use-first'})/*/* ! string(@key)"#, r#"string "a", string "b", string "c""#),
        (r#"json-to-xml('{"a":3, "b":4, "a":5}', map{'duplicates':'reject'})"#, "FOJS0003"),
        (r#"json-to-xml('{"a":3}', map{'duplicates':'use-last'})"#, "FOJS0005"),
        ("json-to-xml('[1]', map{'validate':true()})", "FOJS0004"),
        ("json-to-xml('[1]', map{'validate':false()})/*/*", "element number"),
        ("count(json-to-xml('[1, 2]')//text())", "integer 2"),
        ("json-to-xml('[1, }')", "FOJS0001"),
        ("json-to-xml('[\"String\",]', map{'liberal':()})", "XPTY0004"),
        ("json-to-xml('[\"String\"]', map{'liberal':'something'})", "XPTY0004"),
    ]);
    // The document's base URI is the static base URI (fn:base-uri comes in M2f: read it from the tree).
    let sc = StaticContext { base_uri: "http://example.com/base/q.xq".into(), ..StaticContext::default() };
    let compiled = compile_xpath("json-to-xml('true')", &sc).unwrap();
    let value = evaluate(&compiled, &mut DynamicContext::default()).unwrap();
    let Some(Item::Node(document)) = value.first() else { panic!("not a node: {value:?}") };
    assert_eq!(document.doc.base_uri(), "http://example.com/base/q.xq");
}

#[test]
fn json_to_xml_escapes() {
    check(&[
        (r#"json-to-xml('{"a\\":3, "b\\":4}', map{'escape':true()})/*/* ! (string(@key) || '|' || string(@escaped-key))"#, r#"string "a\\|true", string "b\\|true""#),
        (r#"json-to-xml('{"a\\":3, "b\\":4}', map{'escape':false()})/*/* ! (string(@key) || '|' || exists(@escaped-key))"#, r#"string "a\|false", string "b\|false""#),
        (r#"json-to-xml('{"a":"%u000C", "%u0007":"bell"}', map{'escape':true()})/*/*[1] ! (string(.) || '|' || string(@escaped))"#, r#"string "\f|true""#),
        (r#"json-to-xml('{"a":"%u000C", "%u0007":"bell"}', map{'escape':true()})/*/*[2] ! (string(@key) || '|' || string(@escaped-key))"#, r#"string "%u0007|true""#),
        (r#"json-to-xml('{"a":"%u000C", "%u0007":"bell"}', map{'escape':false()})/*/* ! (string-to-codepoints(string(.))[1], string-to-codepoints(@key))"#, "integer 65533, integer 97, integer 98, integer 65533"),
        (r#"json-to-xml('{"a":"%uDA00", "%uDD00":"bell"}', map{'escape':false()})/*/*[1] ! string-to-codepoints(string(.))"#, "integer 65533"),
        (r#"json-to-xml('{"a":"%uDA00", "%uDD00":"bell"}', map{'escape':true()})/*/* ! (string(.) || '|' || string(@key))"#, r#"string "%uDA00|a", string "bell|%uDD00""#),
        (
            r#"json-to-xml('{"a":"%uDA00", "%uDD00":"bell"}', map{'escape':false(), 'fallback':function($s){'??' || translate($s, 'abcdef', 'ABCDEF') || '??'}})/*/* ! (string(.) || '|' || string(@key))"#,
            r#"string "??%uDA00??|a", string "bell|??%uDD00??""#,
        ),
        (r#"json-to-xml('{"a":"%uDA00"}', map{'escape':true(), 'fallback':function($s){'??'}})"#, "FOJS0005"),
        (r#"json-to-xml('"%u005c"')/* ! (string(.) || '|' || exists(@escaped))"#, r#"string "\|false""#),
        (r#"string-to-codepoints(string(json-to-xml('"\\\/\"\r\t%u0020"')/*))"#, "integer 92, integer 47, integer 34, integer 13, integer 9, integer 32"),
        (r#"json-to-xml('"\\\/\"\r\t%u0020"', map{'escape':true()})/* ! (string(.) || '|' || string(@escaped))"#, r#"string "\\/"\r\t |true""#),
        (r#"json-to-xml('{"\n":1, "%u000A":2}', map{'escape':true(), 'duplicates':'reject'})"#, "FOJS0003"),
        (r#"string(json-to-xml('"oh dear %uDEAD"', map{'fallback':function($s){upper-case($s) => substring(3)}})/*)"#, r#"string "oh dear DEAD""#),
        (r#"string(json-to-xml('["Data with \" within it"]')//*:string)"#, r#"string "Data with " within it""#),
    ]);
}

#[test]
fn json_to_xml_review_focus() {
    let started = Instant::now();
    assert_eq!(run(&format!("count(json-to-xml('{}')//*:array)", nested_arrays(100_000))), "integer 100000");
    check(&[("count(json-to-xml('[' || string-join((1 to 200000) ! '1', ',') || ']')/*/*)", "integer 200000")]);
    let duplicates = format!("{{{}}}", (1..=100_000).map(|n| format!("\"k\":[{n}]")).collect::<Vec<_>>().join(","));
    assert_eq!(run(&format!("count(json-to-xml('{duplicates}', map{{'duplicates':'use-first'}})/*/*)")), "integer 1");
    assert_eq!(run(&format!("count(json-to-xml('{duplicates}')/*/*)")), "integer 100000");
    within_ten_seconds(started);
}
