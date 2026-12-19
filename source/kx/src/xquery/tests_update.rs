//! The XQuery Update Facility 3.0's static rules: where an updating expression may stand (XUST0001), updating and
//! simple functions, and the dynamic call of an updating function (XUDY0038).

use crate::xpath::test_helpers::{EvalSetup, run_with};

fn q(query: &str) -> String {
    run_with(query, &EvalSetup { xquery: true, ..EvalSetup::default() })
}

/// The update an expression makes is not made yet: a query that gets as far as making one is right as far as the
/// static rules go.
const MADE: &str = "KXNI0001";

#[test]
fn updating_expressions_stand_where_the_table_lets_them() {
    for query in [
        "delete node <a/>",
        "(delete node <a/>, 1)",
        "for $x in (1, 2) return delete node <a/>",
        "if (true()) then delete node <a/> else ()",
        "switch (1) case 1 return delete node <a/> default return ()",
        "typeswitch (1) case xs:integer return delete node <a/> default return ()",
        "try { delete node <a/> } catch * { () }",
        "<a>{ delete node <b/> }</a>",
        "element a { delete node <b/> }",
        "count(delete node <a/>)",
        "insert node <b/> into <a/>",
        "replace value of node <a/> with 'x'",
        "rename node <a/> as 'b'",
        "copy $c := <a/> modify delete node $c return $c",
        "<a/> transform with { delete node b }",
    ] {
        assert_eq!(q(query), MADE, "{query}");
    }
}

#[test]
fn updating_expressions_stand_nowhere_else() {
    for query in [
        "for $x in delete node <a/> return 1",
        "let $x := delete node <a/> return 1",
        "for $x in (1, 2) where delete node <a/> return 1",
        "if (delete node <a/>) then 1 else 2",
        "switch (delete node <a/>) case 1 return 1 default return 2",
        "switch (1) case delete node <a/> return 1 default return 2",
        "typeswitch (delete node <a/>) case xs:integer return 1 default return 2",
        "(delete node <a/>) + 1",
        "(delete node <a/>) instance of empty-sequence()",
        "<a/>/(delete node .)",
        "<a/> ! (delete node .)",
        "some $x in (1, 2) satisfies delete node <a/>",
        "(delete node <a/>) => count()",
        "declare variable $v := delete node <a/>; 1",
        "declare context item := delete node <a/>; 1",
        "declare function local:f() { delete node <a/> }; 1",
        "function () { delete node <a/> }",
    ] {
        assert_eq!(q(query), "XUST0001", "{query}");
    }
}

#[test]
fn modify_keeps_its_updates() {
    // copy ... modify and transform with are simple: they may stand where an updating expression may not.
    assert_eq!(q("let $x := copy $c := <a/> modify delete node $c return $c return 1"), MADE);
    assert_eq!(q("let $x := <a/> transform with { delete node b } return 1"), MADE);
    // The copies are bound in modify and return only.
    assert_eq!(q("copy $c := <a/> modify () return $c, $c"), "XPST0008");
}

#[test]
fn updating_and_simple_functions() {
    assert_eq!(q("declare %updating function local:f() { delete node <a/> }; local:f()"), MADE);
    assert_eq!(q("declare updating function local:f() { delete node <a/> }; local:f()"), MADE);
    assert_eq!(q("declare %updating function local:f() { 1 }; local:f()"), "integer 1");
    assert_eq!(q("declare %simple function local:f() { 1 }; local:f()"), "integer 1");
    assert_eq!(q("declare %updating %simple function local:f() { 1 }; 1"), "XUST0033");
    assert_eq!(q("declare %updating %updating function local:f() { 1 }; 1"), "XUST0033");
    assert_eq!(q("declare %updating variable $v := 1; 1"), "XUST0032");
    assert_eq!(q("declare %simple variable $v := 1; 1"), "XUST0032");
    // A call of an updating function is an updating expression.
    assert_eq!(q("declare %updating function local:f() { () }; let $x := local:f() return 1"), "XUST0001");
    assert_eq!(q("declare %updating function local:f($x) { () }; 1 => local:f()"), "()");
    assert_eq!(q("declare %updating function local:f($x) { () }; (1 => local:f()) + 1"), "XUST0001");
    // An inline function says which it is.
    assert_eq!(q("%updating function () { delete node <a/> } ! 1"), "integer 1");
    assert_eq!(q("%updating %simple function () { 1 }"), "XUST0033");
    assert_eq!(q("() instance of %updating function(*)"), "boolean false");
    assert_eq!(q("() instance of %updating %simple function(*)"), "XUST0034");
}

#[test]
fn only_invoke_updating_calls_an_updating_function_item() {
    let f = "declare %updating function local:f($x) { $x }; ";
    assert_eq!(q(&format!("{f}local:f#1(1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}let $g := local:f#1 return $g(1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}for-each(1, local:f#1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}local:f(?)(1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}invoke updating local:f#1(1)")), "integer 1");
    assert_eq!(q(&format!("{f}invoke updating local:f(?)(1)")), "integer 1");
    assert_eq!(q("invoke updating %updating function ($x) { $x } (2)"), "integer 2");
    assert_eq!(q("let $g := %updating function ($x) { $x } return $g(2)"), "XUDY0038");
    // invoke updating calls a simple function too, and is an updating expression.
    assert_eq!(q("invoke updating abs#1(-3)"), "integer 3");
    assert_eq!(q("let $x := invoke updating abs#1(-3) return $x"), "XUST0001");
}
