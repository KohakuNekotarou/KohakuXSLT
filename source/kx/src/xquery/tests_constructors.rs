//! XQuery's node constructors: direct and computed, their content, names and namespaces, and their errors.

use crate::xpath::test_helpers::{EvalSetup, run_with};

/// The value of query (a main module), or the code of the error it raised.
fn q(query: &str) -> String {
    run_with(query, &EvalSetup { xquery: true, ..EvalSetup::default() })
}

/// The value serialized (without the XML declaration).
fn ser(query: &str) -> String {
    let value = q(&format!("serialize(({query}), map {{ 'omit-xml-declaration': true() }})"));
    value.strip_prefix("string \"").and_then(|v| v.strip_suffix('"')).map_or(value.clone(), str::to_owned)
}

#[test]
fn direct_elements() {
    assert_eq!(ser("<a x='1' y='{1 + 1}'>text {1, 2}{3}<b/><!--c--><?p d?></a>"), r#"<a x="1" y="2">text 1 23<b/><!--c--><?p d?></a>"#);
    assert_eq!(ser("<a>{attribute b {'c'}, <d/>}</a>"), r#"<a b="c"><d/></a>"#);
    assert_eq!(ser("<a xmlns:p='u' p:x='1'><p:b/>{<c/>}</a>"), r#"<a xmlns:p="u" p:x="1"><p:b/><c/></a>"#);
    assert_eq!(ser("<a xmlns='u'><b/></a>/*/namespace-uri()"), "u");
    assert_eq!(ser("let $d := <a><b>1</b></a> return <c>{$d/b, $d/b/text()}</c>"), "<c><b>1</b>1</c>");
    assert_eq!(q("<a x='1' x='2'/>"), "XQST0040");
    assert_eq!(q("<a xmlns:p='u' xmlns:p='v'/>"), "XQST0071");
    assert_eq!(q("<a xmlns:xml='u'/>"), "XQST0070");
    assert_eq!(q("<a>{<b/>, attribute c {1}}</a>"), "XQTY0024");
    assert_eq!(q("<a>{attribute c {1}, attribute c {2}}</a>"), "XQDY0025");
    assert_eq!(q("<a>{map {}}</a>"), "XQTY0105");
    // Each evaluation builds new nodes.
    assert_eq!(q("let $f := function() { <a/> } return $f() is $f()"), "boolean false");
}

#[test]
fn computed_constructors() {
    assert_eq!(ser("element {'a'} {attribute b {1, 2}, text {'t'}, comment {'c'}, processing-instruction p {' d'}}"), r#"<a b="1 2">t<!--c--><?p d?></a>"#);
    assert_eq!(ser("element {QName('u', 'p:a')} {namespace q {'v'}}"), r#"<p:a xmlns:p="u" xmlns:q="v"/>"#);
    assert_eq!(ser("document {<a/>, 'x'}"), "<a/>x");
    assert_eq!(q("text {()}"), "()");
    assert_eq!(q("count(text {''})"), "integer 1");
    assert_eq!(q("element {'1a'} {}"), "XQDY0074");
    assert_eq!(q("element {1} {}"), "XPTY0004");
    assert_eq!(q("element {QName('http://www.w3.org/2000/xmlns/', 'a')} {}"), "XQDY0096");
    assert_eq!(q("attribute xmlns {}"), "XQDY0044");
    assert_eq!(q("comment {'a--b'}"), "XQDY0072");
    assert_eq!(q("processing-instruction {'XML'} {}"), "XQDY0064");
    assert_eq!(q("processing-instruction p {'?>'}"), "XQDY0026");
    assert_eq!(q("namespace xmlns {'u'}"), "XQDY0101");
    assert_eq!(q("document {attribute a {1}}"), "XPTY0004");
    assert_eq!(q("element a {namespace {''} {'u'}}"), "XQDY0102");
}

#[test]
fn copy_namespaces_modes() {
    let copy = "let $s := <s xmlns:p='u'><t/></s>/t return serialize(<a>{$s}</a>)";
    assert_eq!(q(&format!("declare copy-namespaces no-preserve, inherit; {copy}")), r#"string "<a><t/></a>""#);
    assert_eq!(q(copy), r#"string "<a><t xmlns:p="u"/></a>""#);
}

#[test]
fn nested_direct_constructors_take_declared_namespaces_only() {
    // Section 3.9.4: the prefixes fixup bound for the parent's names are not the nested element's.
    let prefixes = |e: &str| q(&format!("declare namespace a = 'u1'; declare namespace b = 'u2'; string-join(sort(in-scope-prefixes({e})), ' ')"));
    assert_eq!(prefixes("<e a:n1='1' b:n1='2'><a:n1/></e>/a:n1"), r#"string "a xml""#);
    assert_eq!(prefixes("<e a:n1='1' b:n1='2'><a:n1/></e>"), r#"string "a b xml""#);
    // Declared on the parent: inherited.
    assert_eq!(prefixes("<e xmlns:b='u2' b:x='1'><c/></e>/c"), r#"string "b xml""#);
    // A copy of an enclosed expression's node inherits them (section 3.9.1.3).
    assert_eq!(prefixes("<e b:x='1'>{<c/>}</e>/c"), r#"string "b xml""#);
    assert_eq!(ser("<e xmlns:b='u2' b:x='1'><c/></e>"), r#"<e xmlns:b="u2" b:x="1"><c/></e>"#);
}
