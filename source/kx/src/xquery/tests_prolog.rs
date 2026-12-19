//! A main module's prolog: functions that call one another, global variables computed once and in any order, the
//! declared context item, decimal formats, annotations, and the errors of declarations.

use crate::xpath::test_helpers::{EvalSetup, run_with};

fn q(query: &str) -> String {
    run_with(query, &EvalSetup { xquery: true, ..EvalSetup::default() })
}

#[test]
fn functions() {
    assert_eq!(q("declare function local:f($n as xs:integer) as xs:integer { if ($n le 1) then 1 else $n * local:f($n - 1) }; local:f(10)"), "integer 3628800");
    // Mutual recursion, a function declared after its caller, and a named reference.
    assert_eq!(q("declare function local:even($n) { $n eq 0 or local:odd($n - 1) }; declare function local:odd($n) { $n ne 0 and local:even($n - 1) }; local:even(10), local:odd#1(7)"), "boolean true, boolean true");
    assert_eq!(q("declare function local:f() as xs:integer { 'a' }; local:f()"), "XPTY0004");
    assert_eq!(q("declare function local:f() { . }; <a/>/local:f()"), "XPDY0002");
    assert_eq!(q("declare function local:f() { 1 }; declare function local:f() { 2 }; 1"), "XQST0034");
    assert_eq!(q("declare function local:f($a, $a) { 1 }; 1"), "XQST0039");
    assert_eq!(q("declare function f() { 1 }; 1"), "XQST0045");
    assert_eq!(q("declare default function namespace ''; declare function f() { 1 }; 1"), "XQST0060");
    assert_eq!(q("declare %private %public function local:f() { 1 }; 1"), "XQST0106");
    assert_eq!(q("declare %fn:x function local:f() { 1 }; 1"), "XQST0045");
    assert_eq!(q("declare %Q{urn:x}y('a', 1) function local:f() { 1 }; local:f()"), "integer 1");
}

#[test]
fn global_variables() {
    // A function uses a variable declared after it; a variable's value is computed once.
    assert_eq!(q("declare variable $a := local:f(); declare function local:f() { $b + 1 }; declare variable $b := 1; $a"), "integer 2");
    assert_eq!(q("declare variable $e := <e/>; $e is $e"), "boolean true");
    assert_eq!(q("declare variable $a := $b; declare variable $b := 1; $a"), "integer 1");
    assert_eq!(q("declare variable $a := $a; 1"), "XPST0008");
    assert_eq!(q("declare variable $a := $b; declare variable $b := $a; $a"), "XQDY0054");
    assert_eq!(q("declare variable $a := local:f(); declare function local:f() { $a }; $a"), "XQDY0054");
    assert_eq!(q("declare variable $a := 1; declare variable $a := 2; $a"), "XQST0049");
    assert_eq!(q("declare variable $a as xs:string := 1; $a"), "XPTY0004");
    assert_eq!(q("declare %private %private variable $a := 1; $a"), "XQST0116");
    assert_eq!(q("declare variable $a := 1; declare function local:f($a) { $a }; local:f(2)"), "integer 2");
}

#[test]
fn context_item_and_formats() {
    assert_eq!(q("declare context item := <a>x</a>; string(.)"), "string \"x\"");
    assert_eq!(q("declare context item as xs:integer := 'a'; ."), "XPTY0004");
    assert_eq!(q("declare context item := 1; declare context item := 2; ."), "XQST0099");
    assert_eq!(q("declare variable $v := . + 1; declare context item := 1; $v"), "integer 2");
    assert_eq!(q("declare decimal-format local:d decimal-separator=',' grouping-separator='.'; format-number(1234.5, '#.##0,0', 'local:d')"), "string \"1.234,5\"");
    assert_eq!(q("declare default decimal-format zero-digit='a'; 1"), "XQST0097");
    assert_eq!(q("declare default decimal-format digit='.'; 1"), "XQST0098");
    assert_eq!(q("declare default decimal-format digit='x' digit='y'; 1"), "XQST0114");
    assert_eq!(q("declare default decimal-format digit='x'; declare default decimal-format digit='y'; 1"), "XQST0111");
}

#[test]
fn global_errors_and_types() {
    // A global variable's type is matched, not converted to; its error escapes a try/catch around a reference.
    assert_eq!(q("declare variable $i as xs:double := 1; $i"), "XPTY0004");
    assert_eq!(q("declare variable $d := error(xs:QName('err:FOER0000')); try { $d } catch * { 'caught' }"), "FOER0000");
    assert_eq!(q("declare function local:f() { error() }; try { local:f() } catch * { 'caught' }"), "string \"caught\"");
}

#[test]
fn inline_and_test_annotations() {
    assert_eq!(q("%Q{urn:x}fast('a', 1) function ($x) { $x + 1 } (1)"), "integer 2");
    assert_eq!(q("%private function () { 1 } ()"), "XQST0125");
    assert_eq!(q("%fn:x function () { 1 } ()"), "XQST0045");
    assert_eq!(q("() instance of %xs:x function(*)"), "XQST0045");
    assert_eq!(q("count#1 instance of %Q{urn:x}y function(*)"), "boolean true");
}

#[test]
fn options_and_uri_literals() {
    assert_eq!(q("declare namespace output = 'http://www.w3.org/2010/xslt-xquery-serialization'; declare option output:indent 'yes'; declare option output:indent 'no'; 1"), "XQST0110");
    assert_eq!(q("declare namespace output = 'http://www.w3.org/2010/xslt-xquery-serialization'; declare option output:use-character-maps 'x'; 1"), "XQST0109");
    assert_eq!(q("declare option Q{urn:x}y 'whatever'; 1"), "integer 1");
    assert_eq!(q("declare base-uri ' http://example.org/a '; static-base-uri()"), "anyURI \"http://example.org/a\"");
}

#[test]
fn xquery_error_codes() {
    // A default collation this processor does not know; an order by on the default collation keeps its error.
    assert_eq!(q("declare default collation 'http://www.example.org/'; 1"), "XQST0038");
    assert_eq!(q("declare default collation 'http://www.w3.org/2005/xpath-functions/collation/html-ascii-case-insensitive'; 'a' eq 'A'"), "boolean true");
    // A cast to a type that is not there; namespace-node() as a step; schema imports wrong as written.
    assert_eq!(q("3 cast as xs:doesNotExist"), "XQST0052");
    assert_eq!(q("3 castable as xs:doesNotExist"), "XQST0052");
    assert_eq!(q("<a/>/namespace-node()"), "XQST0134");
    assert_eq!(q("import schema namespace foo = '' at 'http://www.w3.org/'; 1"), "XQST0057");
    assert_eq!(q("import schema namespace xml = 'http://www.example.org/'; 1"), "XQST0070");
    assert_eq!(q("import schema 'http://www.example.org/'; 1"), "XQST0009");
    // err:code keeps the prefix fn:error was given.
    assert_eq!(q("try { error(QName('urn:x', 'p:E')) } catch Q{urn:x}E { prefix-from-QName($err:code) }"), "NCName \"p\"");
    // An attribute that carries no type annotation is an xs:anyType.
    assert_eq!(q("count(<b foo='1'/>/attribute(foo, xs:anyType))"), "integer 1");
}
