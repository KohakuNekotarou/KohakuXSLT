//! The XQuery parser's tests: the prolog, the expressions XQuery adds, direct constructors read as characters, and
//! the XPath entry that reads none of it.

use super::{DeclKind, Module, parse_xquery};
use crate::xpath::ast::dump_ast;
use crate::xpath::parser::parse_xpath;

fn module(query: &str) -> Module {
    parse_xquery(query).unwrap_or_else(|e| panic!("{query}: {}", e.describe()))
}

fn body(query: &str) -> String {
    dump_ast(module(query).body.as_deref().expect("a main module has a body"))
}

/// "<code> <line>:<column>" of the error, or "ok".
fn error(query: &str) -> String {
    match parse_xquery(query) {
        Ok(_) => "ok".into(),
        Err(e) => format!("{} {}:{}", e.code, e.line, e.column),
    }
}

#[test]
fn xquery_reads_flwor_clauses() {
    assert_eq!(
        body("for $x at $i in (1, 2) let $y := $x where $x > 1 stable order by $y descending empty least return $y"),
        "(flwor (for x (sequence (integer 1) (integer 2)) (param i)) (let y (var x)) (where (> (var x) (integer 1))) (stable-order-by (key descending empty least (var y))) (var y))"
    );
    assert_eq!(body("for $x in 1 group by $k := $x count $c return $k"), "(flwor (for x (integer 1)) (group-by (group k (var x))) (count c) (var k))");
    assert_eq!(
        body("for tumbling window $w in (1, 2) start $s at $p when true() only end $e when false() return $w"),
        "(flwor (window tumbling w (sequence (integer 1) (integer 2)) (start (current s) (at p) (call true)) (only-end (current e) (call false))) (var w))"
    );
    // A sliding window needs its end condition.
    assert_eq!(error("for sliding window $w in 1 start when true() return $w"), "XPST0003 1:46");
    // "for" and "let" without '$' are still names.
    assert_eq!(body("for"), "(step child::for)");
    assert_eq!(error("for $x in 1"), "XPST0003 1:12");
}

#[test]
fn xquery_reads_switch_typeswitch_and_try() {
    assert_eq!(body("switch (1) case 1 case 2 return 'a' default return 'b'"), "(switch (integer 1) (case (integer 1) (integer 2) (string \"a\")) (string \"b\"))");
    assert_eq!(
        body("typeswitch (1) case $i as xs:integer | xs:string return $i default $d return 0"),
        "(typeswitch (integer 1) (case i (type xs:integer) (type xs:string) (var i)) (case d (integer 0)))"
    );
    assert_eq!(body("try { 1 } catch err:FOER0000 | * { 2 }"), "(try (integer 1) (catch (error err:FOER0000) (error *) (integer 2)))");
    assert_eq!(error("try { 1 } catch element() { 2 }"), "XPST0003 1:17");
}

#[test]
fn xquery_reads_direct_constructors_as_characters() {
    assert_eq!(
        body("<a x='1{2}' xmlns:p='u'> t {1} <b/><!--c--><?pi d?>&amp;</a>"),
        "(element <a> (attribute x (string \"1\") (enclosed (integer 2))) (xmlns p \"u\") (string \" t \") (enclosed (integer 1)) (element <b>) (comment \"c\") (pi pi \"d\") (string \"&\"))"
    );
    // A quote is written twice, braces too; written white space in a value is a space.
    assert_eq!(body("<a x='it''s {{}}&#x41;\t.'/>"), "(element <a> (attribute x (string \"it's {}A .\")))");
    // Expressions after a constructor are tokens again, with their places.
    assert_eq!(body("<a>{1}</a> < 2"), "(< (element <a> (enclosed (integer 1))) (integer 2))");
    assert_eq!(error("<a/>\n  + +"), "XPST0003 2:6");
    assert_eq!(body("1 < 2"), "(< (integer 1) (integer 2))");
    assert!(error("1 <a/>").starts_with("XPST0003"));
}

#[test]
fn xquery_drops_boundary_white_space_unless_declared() {
    assert_eq!(body("<a> {1} <b> </b>&#32;</a>"), "(element <a> (enclosed (integer 1)) (element <b>) (string \" \"))");
    assert_eq!(body("<a><![CDATA[ ]]></a>"), "(element <a> (string \" \"))");
    // White space next to "{{" or a reference is not boundary white space.
    assert_eq!(body("<a> {{ </a>"), "(element <a> (string \" { \"))");
    assert_eq!(body("<a> &lt;{1} </a>"), "(element <a> (string \" <\") (enclosed (integer 1)))");
    assert_eq!(body("declare boundary-space preserve; <a> {1} </a>"), "(element <a> (string \" \") (enclosed (integer 1)) (string \" \"))");
}

#[test]
fn xquery_reads_string_constructors_pragmas_and_computed_constructors() {
    assert_eq!(body("``[a`{1}`b]``"), "(string-constructor (string \"a\") (enclosed (integer 1)) (string \"b\"))");
    assert_eq!(body("``[]``"), "(string-constructor)");
    assert_eq!(body("(# p:q x #) (#r#) { 1 }"), "(extension (pragma p:q \"x \") (pragma r \"\") (integer 1))");
    assert_eq!(
        body("element {'a'} {1}, element a {}, attribute b {2}, text {3}, document {4}, comment {5}, processing-instruction p {6}, namespace q {'u'}"),
        "(sequence (computed-element (string \"a\") (integer 1)) (computed-element a) (computed-attribute b (integer 2)) (computed-text (integer 3)) (document (integer 4)) (computed-comment (integer 5)) (computed-processing-instruction p (integer 6)) (computed-namespace q (string \"u\")))"
    );
    assert_eq!(body("%a:b function($x) { $x }"), "(function (%a:b) (param x) (var x))");
    assert_eq!(body("validate lax { 1 }"), "(validate lax (integer 1))");
    assert_eq!(body("ordered { 1 }"), "(ordered (integer 1))");
    assert_eq!(body("() instance of %a:b function(*)"), "(instance-of (empty) function(*))");
}

#[test]
fn xquery_reads_the_prolog() {
    let m = module(
        "xquery version '3.1' encoding 'UTF-8';
         declare namespace p = 'urn:p';
         declare default function namespace 'urn:f';
         declare boundary-space strip;
         declare decimal-format p:d grouping-separator = ',';
         import module namespace m = 'urn:m' at 'm.xq', 'n.xq';
         declare %private variable $v as xs:integer := 1;
         declare variable $e external := 2;
         declare context item as node() external;
         declare function p:f($a) as item()* { $a };
         declare function p:g() external;
         declare option p:o 'x';
         $v",
    );
    assert_eq!((m.version.as_str(), m.encoding.as_str()), ("3.1", "UTF-8"));
    let kinds: Vec<String> = m
        .prolog
        .iter()
        .map(|d| match &d.kind {
            DeclKind::Namespace { prefix, uri } => format!("namespace {prefix}={uri}"),
            DeclKind::DefaultNamespace { function, uri } => format!("default {function} {uri}"),
            DeclKind::BoundarySpace { preserve } => format!("boundary {preserve}"),
            DeclKind::DecimalFormat { name, properties } => format!("format {} {properties:?}", name.as_ref().map_or("-".into(), ToString::to_string)),
            DeclKind::ImportModule { prefix, uri, locations } => format!("module {prefix:?} {uri} {locations:?}"),
            DeclKind::Variable { annotations, name, seq_type, value, external } => {
                format!("variable {} {name} {} {} {external}", annotations.len(), seq_type.is_some(), value.as_deref().map_or("-".into(), dump_ast))
            }
            DeclKind::ContextItem { item_type, value, external } => format!("context {} {} {external}", item_type.is_some(), value.is_some()),
            DeclKind::Function { name, function, external, .. } => format!("function {name} {} {external}", dump_ast(function)),
            DeclKind::DeclareOption { name, value } => format!("option {name} {value}"),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "namespace p=urn:p",
            "default true urn:f",
            "boundary false",
            "format p:d [(\"grouping-separator\", \",\")]",
            "module Some(\"m\") urn:m [\"m.xq\", \"n.xq\"]",
            "variable 1 v true (integer 1) false",
            "variable 0 e false (integer 2) true",
            "context true false true",
            "function p:f (function (param a) (as item()*) (var a)) false",
            "function p:g (function) true",
            "option p:o x",
        ]
    );
    assert_eq!((m.prolog[1].line, m.prolog[1].column), (3, 10));
    // A library module has no body.
    let library = module("module namespace m = 'urn:m'; declare function m:f() { 1 };");
    assert_eq!(library.library, Some(("m".into(), "urn:m".into())));
    assert!(library.body.is_none());
    assert_eq!(error("module namespace m = 'urn:m'; 1"), "XPST0003 1:31");
}

#[test]
fn xquery_reports_its_static_syntax_errors() {
    assert_eq!(error("xquery version '2.0'; 1"), "XQST0031 1:16");
    assert_eq!(error("xquery version '3.1' encoding '8bit'; 1"), "XQST0087 1:31");
    assert_eq!(error("<a></b>"), "XQST0118 1:6");
    assert_eq!(error("<a xmlns:p='{1}'/>"), "XQST0022 1:4");
    assert_eq!(error("'&#0;'"), "XQST0090 1:2");
    assert_eq!(error("'&nbsp;'"), "XPST0003 1:2");
    assert_eq!(error("<a>}</a>"), "XPST0003 1:4");
    assert_eq!(error("<a x='<'/>"), "XPST0003 1:7");
    assert_eq!(error("<!-- a -- b -->"), "XPST0003 1:10");
    assert_eq!(error("<?xml x?>"), "XPST0003 1:6");
    assert_eq!(error("<a>"), "XPST0003 1:4");
    // Declarations of the first group may not follow those of the second.
    assert_eq!(error("declare variable $x := 1; declare namespace p = 'u'; 1"), "XPST0003 1:27");
    assert_eq!(error("declare decimal-format d colour = 'red'; 1"), "XPST0003 1:26");
    assert_eq!(error("declare function node() { 1 }; 1"), "XPST0003 1:18");
    assert_eq!(error("declare function switch() { 1 }; 1"), "XPST0003 1:18");
    // XQuery has no namespace axis, and a lone slash cannot be followed by '<'.
    assert_eq!(error("namespace::*"), "XPST0003 1:1");
    assert_eq!(error("count(.[/ < 5])"), "XPST0003 1:11");
    assert_eq!(error("1;"), "XPST0003 1:2");
}

#[test]
fn xquery_keeps_deep_constructors_within_the_nesting_limit() {
    let deep = "<a>".repeat(10_000);
    assert!(error(&deep).starts_with("XPST0003"));
}

/// The anti-goal: the XPath entry reads none of XQuery's syntax, and reads its own as before.
#[test]
fn xpath_reads_no_xquery_syntax() {
    for query in [
        "for $x in 1 let $y := 2 return $y",
        "let $x := 1 where $x return $x",
        "<a/>",
        "``[a]``",
        "switch (1) case 1 return 2 default return 3",
        "typeswitch (1) case xs:integer return 1 default return 2",
        "try { 1 } catch * { 2 }",
        "declare variable $x := 1; $x",
        "xquery version '3.1'; 1",
        "1;",
        "%a function() { 1 }",
        "(# p #) { 1 }",
        "element a { 1 }",
        "ordered { 1 }",
        "validate { 1 }",
    ] {
        assert!(parse_xpath(query).is_err(), "XPath read {query}");
    }
    // XPath has the namespace axis, a lone slash before '<', and no references in string literals.
    assert!(parse_xpath("namespace::*").is_ok());
    assert!(parse_xpath("count(.[/ < 5])").is_ok());
    assert_eq!(dump_ast(&parse_xpath("'&amp;'").unwrap()), "(string \"&amp;\")");
    assert_eq!(body("'&amp;'"), "(string \"&\")");
}

#[test]
fn xquery_reads_the_update_facility_expressions() {
    assert_eq!(body("insert node <a/> into /r"), "(insert into (element <a>) (path (root) (step child::r)))");
    assert_eq!(body("insert nodes (1, 2) as first into $r"), "(insert first (sequence (integer 1) (integer 2)) (var r))");
    assert_eq!(body("insert node 1 as last into $r"), "(insert last (integer 1) (var r))");
    assert_eq!(body("insert node 1 before $r, insert node 2 after $r"), "(sequence (insert before (integer 1) (var r)) (insert after (integer 2) (var r)))");
    assert_eq!(body("delete nodes $r/a"), "(delete (path (var r) (step child::a)))");
    assert_eq!(body("replace node $r with 1"), "(replace (var r) (integer 1))");
    assert_eq!(body("replace value of node $r with 1"), "(replace-value (var r) (integer 1))");
    assert_eq!(body("rename node $r as 'b'"), "(rename (var r) (string \"b\"))");
    assert_eq!(
        body("copy $c := $r, $d := 1 modify delete node $c/a return ($c, $d)"),
        "(copy-modify (let c (var r)) (let d (integer 1)) (delete (path (var c) (step child::a))) (sequence (var c) (var d)))"
    );
    assert_eq!(body("invoke updating $f(1, 2)"), "(invoke-updating (var f) (integer 1) (integer 2))");
    // transform with: between cast and the arrow (the 3.1 grammar source).
    assert_eq!(body("$r transform with { delete node a }"), "(transform-with (var r) (delete (step child::a)))");
    assert_eq!(body("$r transform with { }"), "(transform-with (var r))");
    assert_eq!(body("$r => f() transform with { } cast as xs:string"), "(cast-as (transform-with (arrow (var r) (call f))) xs:string)");
    assert_eq!(body("-$r transform with { }"), "(transform-with (minus (var r)))");
    // The words are names where no update expression starts.
    assert_eq!(body("insert/node"), "(path (step child::insert) (step child::node))");
    assert_eq!(body("delete, copy, rename, replace, invoke, transform"), "(sequence (step child::delete) (step child::copy) (step child::rename) (step child::replace) (step child::invoke) (step child::transform))");
    assert_eq!(error("insert node 1 in $r"), "XPST0003 1:15");
    assert_eq!(error("replace value of $r with 1"), "XPST0003 1:18");
}

#[test]
fn xquery_reads_updating_declarations() {
    let m = module("declare revalidation skip; declare updating function local:f() { () }; declare %updating function local:g() { () }; 1");
    assert!(matches!(&m.prolog[0].kind, DeclKind::Revalidation(mode) if mode == "skip"));
    for decl in &m.prolog[1..] {
        let DeclKind::Function { annotations, .. } = &decl.kind else { panic!("a function") };
        assert_eq!(annotations.iter().map(|a| dump_ast(a)).collect::<Vec<_>>(), ["(%updating)"]);
    }
    // XPath reads none of it.
    assert!(parse_xpath("insert node 1 into 2").is_err());
    assert!(parse_xpath("$r transform with { }").is_err());
}
