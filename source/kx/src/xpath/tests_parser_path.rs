//! The parser's tests of paths, node tests and types (ported from the C++ test_xpath_parser_path, expectations
//! unchanged).

use super::tests_parser_expr::{dump, error};

#[test]
fn parse_steps_and_abbreviations() {
    assert_eq!(dump("a/b"), "(path (step child::a) (step child::b))");
    assert_eq!(dump("a//b"), "(path (step child::a) (step descendant-or-self::node()) (step child::b))");
    assert_eq!(dump("//c"), "(path (root) (step descendant-or-self::node()) (step child::c))");
    assert_eq!(dump("@x"), "(step attribute::x)");
    assert_eq!(dump("@*"), "(step attribute::*)");
    assert_eq!(dump("../y"), "(path (step parent::node()) (step child::y))");
    assert_eq!(dump("..[1]"), "(step parent::node() (predicate (integer 1)))");
    assert_eq!(dump(".//z"), "(path (context) (step descendant-or-self::node()) (step child::z))");
    assert_eq!(dump("$x//a"), "(path (var x) (step descendant-or-self::node()) (step child::a))");
    assert_eq!(dump("child::a/descendant-or-self::node()/b"), "(path (step child::a) (step descendant-or-self::node()) (step child::b))");
    assert_eq!(dump("ancestor-or-self::*[1]"), "(step ancestor-or-self::* (predicate (integer 1)))");
    assert_eq!(dump("following-sibling::p:*"), "(step following-sibling::p:*)");
    assert_eq!(dump("preceding::Q{u}*"), "(step preceding::Q{u}*)");
    assert_eq!(dump("self::*:l"), "(step self::*:l)");
    assert_eq!(dump("namespace::*"), "(step namespace::*)");
    assert_eq!(
        dump("descendant::a | ancestor::b | following::c | preceding-sibling::d | parent::e | attribute::f"),
        "(union (step descendant::a) (step ancestor::b) (step following::c) (step preceding-sibling::d) (step parent::e) (step attribute::f))"
    );
    assert_eq!(dump("a/(b|c)"), "(path (step child::a) (union (step child::b) (step child::c)))");
    assert_eq!(error("bogus::a"), "XPST0003 1:1");
    assert_eq!(error("a//"), "XPST0003 1:4");
}

#[test]
fn parse_node_tests() {
    assert_eq!(dump("node()"), "(step child::node())");
    assert_eq!(dump("text()"), "(step child::text())");
    assert_eq!(dump("comment()"), "(step child::comment())");
    assert_eq!(dump("processing-instruction()"), "(step child::processing-instruction())");
    assert_eq!(dump("processing-instruction(t)"), "(step child::processing-instruction(t))");
    assert_eq!(dump("processing-instruction('t')"), "(step child::processing-instruction(t))");
    assert_eq!(dump("element()"), "(step child::element())");
    assert_eq!(dump("element(*)"), "(step child::element(*))");
    assert_eq!(dump("element(a, xs:string)"), "(step child::element(a, xs:string))");
    assert_eq!(dump("element(*, xs:string?)"), "(step child::element(*, xs:string?))");
    assert_eq!(dump("schema-element(a)"), "(step child::schema-element(a))");
    assert_eq!(dump("document-node()"), "(step child::document-node())");
    assert_eq!(dump("document-node(element(r))"), "(step child::document-node(element(r)))");
    assert_eq!(dump("document-node(schema-element(r))"), "(step child::document-node(schema-element(r)))");
    // An attribute test means the attribute axis, a namespace-node test the namespace axis (XPath 3.1 section 3.3.5).
    assert_eq!(dump("attribute(*)"), "(step attribute::attribute(*))");
    assert_eq!(dump("attribute(a, xs:int)"), "(step attribute::attribute(a, xs:int))");
    assert_eq!(dump("schema-attribute(a)"), "(step attribute::schema-attribute(a))");
    assert_eq!(dump("namespace-node()"), "(step namespace::namespace-node())");
    assert_eq!(dump("child::attribute(a)"), "(step child::attribute(a))");
    assert_eq!(dump("p:*"), "(step child::p:*)");
    assert_eq!(dump("*:l"), "(step child::*:l)");
    assert_eq!(dump("*"), "(step child::*)");
    assert_eq!(dump("*/a"), "(path (step child::*) (step child::a))");
    assert_eq!(error("element(*:a)"), "XPST0003 1:9");
    assert_eq!(error("processing-instruction(p:t)"), "XPST0003 1:24");
    assert_eq!(error("document-node(text())"), "XPST0003 1:15");
}

#[test]
fn parse_leading_slash() {
    assert_eq!(dump("/"), "(root)");
    assert_eq!(dump("/a"), "(path (root) (step child::a))");
    assert_eq!(dump("/@a"), "(path (root) (step attribute::a))");
    assert_eq!(dump("/node()"), "(path (root) (step child::node()))");
    // What can start a relative path after '/' belongs to it (XPath 3.1 A.1.2, leading-lone-slash).
    assert_eq!(error("/ * 5"), "XPST0003 1:5");
    assert_eq!(dump("(/) * 5"), "(multiplicative (root) * (integer 5))");
    assert_eq!(dump("5 * /"), "(multiplicative (integer 5) * (root))");
    assert_eq!(dump("/ union /a"), "(path (root) (step child::union) (step child::a))");
    assert_eq!(dump("/ - 1"), "(additive (root) - (integer 1))");
    assert_eq!(dump("/ = 1"), "(= (root) (integer 1))");
    assert_eq!(dump("/ | /"), "(union (root) (root))");
    assert_eq!(error("//"), "XPST0003 1:3");
    assert_eq!(error("/ /"), "XPST0003 1:3");
}

#[test]
fn parse_sequence_types() {
    assert_eq!(dump("$x instance of element()*"), "(instance-of (var x) element()*)");
    assert_eq!(dump("$x instance of attribute()?"), "(instance-of (var x) attribute()?)");
    assert_eq!(dump("$x instance of document-node(element(a))"), "(instance-of (var x) document-node(element(a)))");
    assert_eq!(dump("$x treat as item()+"), "(treat-as (var x) item()+)");
    assert_eq!(dump("$x castable as xs:integer?"), "(castable-as (var x) xs:integer?)");
    assert_eq!(dump("$f instance of function(*)"), "(instance-of (var f) function(*))");
    assert_eq!(dump("$f instance of function(xs:string, item()) as item()*"), "(instance-of (var f) function(xs:string, item()) as item()*)");
    assert_eq!(dump("$f instance of function() as xs:string*"), "(instance-of (var f) function() as xs:string*)");
    // The occurrence indicator binds to the last item type: parentheses move it outside.
    assert_eq!(dump("$f instance of (function() as xs:int)?"), "(instance-of (var f) (function() as xs:int)?)");
    assert_eq!(dump("$m instance of map(*)+"), "(instance-of (var m) map(*)+)");
    assert_eq!(dump("$m instance of map(xs:string, item())"), "(instance-of (var m) map(xs:string, item()))");
    assert_eq!(dump("$a instance of array(*)"), "(instance-of (var a) array(*))");
    assert_eq!(dump("$a instance of array(xs:int+)"), "(instance-of (var a) array(xs:int+))");
    assert_eq!(dump("function($a as map(*)) as array(*) { $a }"), "(function (param a map(*)) (as array(*)) (var a))");
    // "+" right after the type is its occurrence indicator, so the 5 has no operator before it.
    assert_eq!(error("4 treat as item() + 5"), "XPST0003 1:21");
    assert_eq!(error("$f instance of function(xs:int)"), "XPST0003 1:32");
    assert_eq!(error("$m instance of map(xs:string)"), "XPST0003 1:29");
}

#[test]
fn parse_reserved_function_names() {
    assert_eq!(error("if(1)"), "XPST0003 1:6"); // an if expression without then
    assert_eq!(dump("fn:if(1)"), "(call fn:if (integer 1))");
    assert_eq!(dump("fn:map(1)"), "(call fn:map (integer 1))");
    assert_eq!(error("item()"), "XPST0003 1:1");
    assert_eq!(error("map(1)"), "XPST0003 1:1");
    assert_eq!(error("array(1)"), "XPST0003 1:1");
    assert_eq!(error("empty-sequence()"), "XPST0003 1:1");
    assert_eq!(error("switch(1)"), "XPST0003 1:1");
    assert_eq!(error("typeswitch(1)"), "XPST0003 1:1");
    assert_eq!(error("if#1"), "XPST0003 1:1");
    assert_eq!(error("text#0"), "XPST0003 1:1");
    assert_eq!(error("1 + if (1) then 2 else 3"), "XPST0003 1:5");
    assert_eq!(dump("fn:text#0"), "(ref fn:text 0)");
}

#[test]
fn parse_japanese_names() {
    assert_eq!(
        dump("/\u{65E5}\u{672C}/\u{672C} [@\u{5C5E}\u{6027} = '\u{5024}']"),
        "(path (root) (step child::\u{65E5}\u{672C}) (step child::\u{672C} (predicate (= (step attribute::\u{5C5E}\u{6027}) (string \"\u{5024}\")))))"
    );
    assert_eq!(error("/\u{65E5}\u{672C}/"), "XPST0003 1:5");
}

#[test]
fn parse_path_error_positions() {
    assert_eq!(error("a/"), "XPST0003 1:3");
    assert_eq!(error("[1, 2"), "XPST0003 1:6");
    assert_eq!(error("a/@"), "XPST0003 1:4");
    assert_eq!(error("child::"), "XPST0003 1:8");
    assert_eq!(error("a[1"), "XPST0003 1:4");
}
