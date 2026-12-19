//! fn:parse-json, fn:json-to-xml and fn:xml-to-json (F&O 3.1 sections 17.5.1, 17.5.3, 17.5.4) - M2e. The
//! expectations are the specification's examples and qt3tests' (fn/parse-json.xml, json-to-xml.xml, xml-to-json.xml).
//! JSON's backslash-u escapes are written "%u" here; j() turns them into the escape in every expression and
//! expectation.

use std::time::{Duration, Instant};

use super::compiler::{compile_xpath, evaluate};
use super::context::{DynamicContext, Limits, StaticContext};
use super::test_helpers::{EvalSetup, run, run_on, run_with};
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

/// xml (with "%u" and "FN" filled in: the backslash-u escape and the xpath-functions namespace) as the context
/// document; each expression's value (its "%u" filled in) against the expectation (likewise).
fn on(xml: &str, cases: &[(&str, &str)]) {
    let xml = j(xml).replace("FN", FN);
    for (expression, expected) in cases {
        assert_eq!(run_on(&xml, &j(expression)), j(expected), "{expression} on {xml}");
    }
}

#[test]
fn xml_to_json_values() {
    on(r#"<array xmlns="FN"><number>1</number><string>is</string><boolean>1</boolean></array>"#, &[
        ("xml-to-json(/*)", r#"string "[1,"is",true]""#),
        ("xml-to-json(/)", r#"string "[1,"is",true]""#),
        ("xml-to-json(/*, map{'indent':true()})", "string \"[\n  1,\n  \"is\",\n  true\n]\""),
        ("xml-to-json(/*, map{'indent':false()})", r#"string "[1,"is",true]""#),
        ("xml-to-json(/*, map{'indent':'yes'})", "XPTY0004"),
    ]);
    on(r#"<map xmlns="FN"><number key="Sunday">1</number><number key="Monday">2</number></map>"#, &[("xml-to-json(/*)", r#"string "{"Sunday":1,"Monday":2}""#)]);
    check(&[
        ("xml-to-json(json-to-xml('null'))", r#"string "null""#),
        ("xml-to-json(json-to-xml('true'))", r#"string "true""#),
        ("xml-to-json(json-to-xml('false'))", r#"string "false""#),
        ("xml-to-json(json-to-xml('93.7'))", r#"string "93.7""#),
        (r#"xml-to-json(json-to-xml('"London"'))"#, r#"string ""London"""#),
        (r#"xml-to-json(json-to-xml('""'))"#, r#"string """""#),
        ("xml-to-json(json-to-xml('[]'))", r#"string "[]""#),
        ("xml-to-json(json-to-xml('[34]'))", r#"string "[34]""#),
        ("xml-to-json(json-to-xml('[true, false]'))", r#"string "[true,false]""#),
        (r#"xml-to-json(json-to-xml('["A", "B", "C", "D", "E"]'))"#, r#"string "["A","B","C","D","E"]""#),
        ("xml-to-json(json-to-xml('{}'))", r#"string "{}""#),
        (r#"xml-to-json(json-to-xml('{"A":true}'))"#, r#"string "{"A":true}""#),
        (r#"xml-to-json(json-to-xml('{"a":[1,{"b":null}],"c":"%u0041"}'))"#, r#"string "{"a":[1,{"b":null}],"c":"A"}""#),
        ("xml-to-json(())", "()"),
        (r#"xml-to-json(json-to-xml('{"a":[1,{}],"b":{}}'), map{'indent':true()})"#, "string \"{\n  \"a\": [\n    1,\n    {}\n  ],\n  \"b\": {}\n}\""),
    ]);
    on(r#"<number xmlns="FN"> 1e10 </number>"#, &[("xml-to-json(/*)", r#"string "1.0E10""#)]);
    on(r#"<number xmlns="FN">-0</number>"#, &[("xml-to-json(/*)", r#"string "-0""#)]);
    on(r#"<boolean xmlns="FN"> 0 </boolean>"#, &[("xml-to-json(/*)", r#"string "false""#)]);
    on("<map xmlns=\"FN\">\n  <!-- c -->\n  <null key=\"a\"/>\n  <?pi x?>\n</map>", &[("xml-to-json(/*)", r#"string "{"a":null}""#)]);
    on(r#"<array xmlns="FN" xmlns:x="urn:x" x:type="t"><null x:a="1"/></array>"#, &[("xml-to-json(/*)", r#"string "[null]""#)]);
    on(r#"<r><map xmlns="FN"><string key="a">b</string></map></r>"#, &[("xml-to-json(//*:map)", r#"string "{"a":"b"}""#)]);
    on(r#"<string xmlns="FN" key="k" escaped-key="true">v</string>"#, &[("xml-to-json(/*)", r#"string ""v"""#)]);
    on(r#"<!--before--><array xmlns="FN"/><!--after-->"#, &[("xml-to-json(/)", r#"string "[]""#)]);
    // White space between the children of a map or array (qt3 xml-to-json-D-405, 406, 508): only the text directly
    // in the map or array is looked at, not the strings' text.
    on(r#"<array xmlns="FN" xml:space="preserve">  <string>(</string>  <null/><null/>  <string>)</string>  </array>"#, &[("xml-to-json(/*)", r#"string "["(",null,null,")"]""#)]);
    on(r#"<map xmlns="FN"><string key="A">1</string>  <string key="B" xml:space="preserve">  </string></map>"#, &[("xml-to-json(/*)", r#"string "{"A":"1","B":"  "}""#)]);
}

#[test]
fn xml_to_json_escapes() {
    on(r#"<string xmlns="FN">a"b\c/d</string>"#, &[("xml-to-json(/*)", r#"string ""a\"b\\c/d"""#)]);
    on(r#"<string xmlns="FN">x&#10;y&#13;z&#9;w</string>"#, &[("xml-to-json(/*)", r#"string ""x\ny\rz\tw"""#)]);
    on(r#"<string xmlns="FN">&#127;&#133;&#x1F600;</string>"#, &[("xml-to-json(/*)", "string \"\"%u007F%u0085\u{1F600}\"\"")]);
    on(r#"<string xmlns="FN">%uD834%uDD1E</string>"#, &[("xml-to-json(/*)", r#"string ""\\uD834\\uDD1E"""#)]);
    on(r#"<string xmlns="FN" escaped="true">%uD834%uDD1E</string>"#, &[("xml-to-json(/*)", r#"string ""%uD834%uDD1E"""#)]);
    on(r#"<string xmlns="FN" escaped="true">-"-\n\\</string>"#, &[("xml-to-json(/*)", r#"string ""-\"-\n\\"""#)]);
    on(r#"<string xmlns="FN" escaped="1">a/b&#10;</string>"#, &[("xml-to-json(/*)", r#"string ""a\/b\n"""#)]);
    on(r#"<string xmlns="FN" escaped="false">\n</string>"#, &[("xml-to-json(/*)", r#"string ""\\n"""#)]);
    on(r#"<map xmlns="FN"><null key='a"b\'/></map>"#, &[("xml-to-json(/*)", r#"string "{"a\"b\\":null}""#)]);
    on(r#"<map xmlns="FN"><null key='a\tb' escaped-key="true"/></map>"#, &[("xml-to-json(/*)", r#"string "{"a\tb":null}""#)]);
    for bad in [r"\x22", r"\(\)", r"\'", "%uABC", r"%u\n", "abc\\"] {
        on(&format!(r#"<string xmlns="FN" escaped="true">{bad}</string>"#), &[("xml-to-json(/*)", "FOJS0007")]);
        on(&format!(r#"<map xmlns="FN"><null key="{bad}" escaped-key="true"/></map>"#), &[("xml-to-json(/*)", "FOJS0007")]);
    }
}

#[test]
fn xml_to_json_errors() {
    let fojs0006 = |xml: &str, expression: &str| on(xml, &[(expression, "FOJS0006")]);
    on(r#"<r xmlns:j="FN"><j:string>a</j:string><j:string>b</j:string></r>"#, &[("xml-to-json(//*:string)", "XPTY0004")]);
    fojs0006(r#"<map xmlns="FN" key="x"/>"#, "xml-to-json(/*/@key)");
    fojs0006(r#"<string xmlns="FN">x</string>"#, "xml-to-json(/*/text())");
    fojs0006(r#"<r><!--c--></r>"#, "xml-to-json(//comment())");
    fojs0006("<r/>", "xml-to-json(/)");
    fojs0006(r#"<array xmlns="http://www.w3.org/2005/xpath-functions/not-json"><null/></array>"#, "xml-to-json(/*)");
    fojs0006(r#"<array xmlns="FN"><x:null xmlns:x="urn:x"/></array>"#, "xml-to-json(/*)");
    for xml in [
        r#"<date xmlns="FN">2016-04-23</date>"#,
        r#"<number xmlns="FN">NaN</number>"#,
        r#"<number xmlns="FN">INF</number>"#,
        r#"<number xmlns="FN">-INF</number>"#,
        r#"<number xmlns="FN">1e400</number>"#,
        r#"<number xmlns="FN">one</number>"#,
        r#"<boolean xmlns="FN">yes</boolean>"#,
        r#"<number xmlns="FN" zero="yes">0</number>"#,
        r#"<number xmlns="FN" escaped="true">1</number>"#,
        r#"<string xmlns="FN">H<sub>2</sub>O</string>"#,
        r#"<map xmlns="FN"><string key="k">a</string><string key="k">b</string></map>"#,
        r#"<array xmlns="FN"><null/><null/>abcd</array>"#,
        r#"<map xmlns="FN"><null key="a"/>abcd</map>"#,
        r#"<string xmlns="FN" escaped="no">xx</string>"#,
        r#"<map xmlns="FN"><string>x</string></map>"#,
        r#"<array xmlns="FN"><string key="a">x</string></array>"#,
        r#"<null xmlns="FN">nothing</null>"#,
        r#"<null xmlns="FN"><null/></null>"#,
        r#"<null xmlns="FN"> </null>"#,
        r#"<j:map xmlns:j="FN" j:base="x"><j:string key="t">tab</j:string></j:map>"#,
        r#"<map xmlns="FN"><null key="\n" escaped-key="true"/><null key="%u000A" escaped-key="true"/></map>"#,
        r#"<map xmlns="FN"><null key="%uD834%uDD1E" escaped-key="true"/><null key="&#x1D11E;"/></map>"#,
        r#"<map xmlns="FN"><string escaped-key="bonkers" key="\t">tab</string></map>"#,
        r#"<string xmlns="FN" escaped="potty">x</string>"#,
        r#"<map xmlns="FN"><string key="v"><array><string>42</string></array></string></map>"#,
        r#"<map xmlns="FN"><null key="a" yek="z"/></map>"#,
        r#"<array xmlns="FN"><array><map><number key="n">1</number><number key="n">2</number></map></array></array>"#,
    ] {
        fojs0006(xml, "xml-to-json(/*)");
    }
}

#[test]
fn xml_to_json_review_focus() {
    let started = Instant::now();
    assert_eq!(run(&format!("string-length(xml-to-json(json-to-xml('{}')))", nested_arrays(100_000))), "integer 200000");
    check(&[("string-length(xml-to-json(json-to-xml('[' || string-join((1 to 200000) ! '1', ',') || ']')))", "integer 400001")]);
    within_ten_seconds(started);
}
