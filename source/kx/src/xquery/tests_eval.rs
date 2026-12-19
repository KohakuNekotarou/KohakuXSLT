//! Evaluating XQuery's expressions: the FLWOR clauses, switch, typeswitch, try/catch, the string constructor, and
//! the parts of the prolog compiled so far.

use crate::xpath::test_helpers::{EvalSetup, run_with};

/// The value of query (a main module), or the code of the error it raised.
fn q(query: &str) -> String {
    run_with(query, &EvalSetup { xquery: true, ..EvalSetup::default() })
}

/// The value's items joined by spaces, as one string's text.
fn joined(query: &str) -> String {
    let value = q(&format!("string-join(({query}) ! string(), ' ')"));
    value.strip_prefix("string \"").and_then(|v| v.strip_suffix('"')).map_or(value.clone(), str::to_owned)
}

#[test]
fn flwor_for_let_where_count() {
    assert_eq!(joined("for $x at $i in (5, 6, 7) let $y := $x * 2 where $i ne 2 count $c return $c || ':' || $y"), "1:10 2:14");
    assert_eq!(joined("for $x allowing empty at $i in () return $i"), "0");
    assert_eq!(joined("for $x in (1, 2), $y in (3, 4) return $x * $y"), "3 4 6 8");
    assert_eq!(q("for $x as xs:string in (1, 2) return $x"), "XPTY0004");
    assert_eq!(q("let $x as xs:integer := 1.0 return $x"), "XPTY0004");
    assert_eq!(q("for $x at $x in 1 return $x"), "XQST0089");
}

#[test]
fn flwor_order_by() {
    assert_eq!(joined("for $x in (3, 1, 2) order by $x descending return $x"), "3 2 1");
    assert_eq!(joined("for $x in (1, 2, 1.3, 3e3, xs:double('NaN'), xs:double('-INF')) order by $x empty least return $x"), "NaN -INF 1 1.3 2 3000");
    assert_eq!(joined("for $x in (1, 2, xs:double('NaN')) order by $x empty greatest return $x"), "1 2 NaN");
    assert_eq!(joined("for $x in 1 to 3 let $k := if ($x eq 2) then () else $x order by $k empty greatest return $x"), "1 3 2");
    assert_eq!(q("declare default order empty greatest; for $x in (1, 2) let $k := if ($x eq 1) then () else $x order by $k return $x"), "integer 2, integer 1");
    assert_eq!(joined("for $x in (2, 1) order by $x return $x, 'stable sort keeps order:', for $p in (('b', 1), ('a', 2)) order by 1 return $p"), "1 2 stable sort keeps order: b 1 a 2");
    assert_eq!(q("for $x in (1, 'a') order by $x return $x"), "XPTY0004");
    assert_eq!(q("for $x in (1, 2) order by ($x, $x) return $x"), "XPTY0004");
    // Untyped values are ordered as strings, after the tuples' later clauses run in the new order.
    assert_eq!(joined("for $x in (xs:untypedAtomic('10'), xs:untypedAtomic('9')) order by $x count $c return $c || $x"), "110 29");
}

#[test]
fn flwor_group_by() {
    assert_eq!(joined("for $x in 1 to 6 group by $k := $x mod 3 return $k || ':' || string-join($x ! string(), ',')"), "1:1,4 2:2,5 0:3,6");
    assert_eq!(joined("for $x in ('a', 'b', 'a') let $k := $x group by $k return $k || count($x)"), "a2 b1");
    assert_eq!(q("count(for $y in 1 to 10 group by $y := $y, $y := $y mod 2 return $y)"), "integer 2");
    assert_eq!(joined("for $x in (1, 2) group by $k := () return count($k) || count($x)"), "02");
    assert_eq!(q("for $x in 1 group by $nope return $x"), "XQST0094");
    assert_eq!(q("for $x in 1 group by $k := (1, 2) return $k"), "XPTY0004");
}

#[test]
fn flwor_windows() {
    let tumbling = "for tumbling window $w in (2, 4, 6, 8, 10, 12, 14) start at $s when true()";
    assert_eq!(joined(&format!("{tumbling} only end at $e when $e - $s eq 2 return sum($w)")), "12 30");
    assert_eq!(joined(&format!("{tumbling} end at $e when $e - $s eq 2 return sum($w)")), "12 30 14");
    assert_eq!(joined("for tumbling window $w in (2, 4, 6, 8, 10, 12, 14) start $f when $f mod 3 = 0 return sum($w)"), "24 26");
    let sliding = "for sliding window $w in (2, 4, 6, 8, 10) start at $s when true()";
    assert_eq!(joined(&format!("{sliding} only end at $e when $e - $s eq 2 return avg($w)")), "4 6 8");
    assert_eq!(joined(&format!("{sliding} end at $e when $e - $s eq 2 return count($w)")), "3 3 3 2 1");
    assert_eq!(
        joined("for tumbling window $w in (1, 2, 3) start $s previous $p next $n when true() end $e when true() return count($p) || $s || count($n) || $e"),
        "0111 1212 1303"
    );
    assert_eq!(q("for tumbling window $w in 1 start $w when true() return 1"), "XQST0103");
}

#[test]
fn switch_and_typeswitch() {
    assert_eq!(q("switch (2) case 1 return 'a' case 2 case 3 return 'b' default return 'c'"), "string \"b\"");
    assert_eq!(q("switch (()) case 1 return 'a' case () return 'empty' default return 'c'"), "string \"empty\"");
    assert_eq!(q("switch (xs:untypedAtomic('x')) case 'x' return 'x' default return 'no'"), "string \"x\"");
    assert_eq!(q("switch ((1, 2)) case 1 return 'a' default return 'c'"), "XPTY0004");
    assert_eq!(q("typeswitch (1) case $s as xs:string return $s case $n as xs:integer | xs:decimal return $n + 1 default return 0"), "integer 2");
    assert_eq!(q("typeswitch ((1, 2)) case xs:integer return 'one' default $d return count($d)"), "integer 2");
}

#[test]
fn try_catch() {
    assert_eq!(q("try { 1 div 0 } catch err:FOAR0001 { 'caught' }"), "string \"caught\"");
    assert_eq!(q("try { 1 div 0 } catch err:XPTY0004 { 'no' } catch * { $err:code }"), "QName {http://www.w3.org/2005/xqt-errors}err:FOAR0001");
    assert_eq!(q("try { error(QName('http://e', 'e:x'), 'boom', 42) } catch Q{http://e}x { $err:description || $err:value }"), "string \"boom42\"");
    assert_eq!(q("try { error(QName('http://e', 'e:x')) } catch *:x { count($err:description) }"), "integer 0");
    assert_eq!(q("try { 1 div 0 } catch err:XPTY0004 { 'no' }"), "FOAR0001");
    assert_eq!(q("try { 2 } catch * { 3 }"), "integer 2");
}

#[test]
fn string_constructor_and_more() {
    assert_eq!(q("``[a `{1 to 3}` b `{}` c]``"), "string \"a 1 2 3 b  c\"");
    assert_eq!(q("ordered { 1 }, unordered { }"), "integer 1");
    assert_eq!(q("declare namespace e = 'http://e'; (# e:p stuff #) { 3 }"), "integer 3");
    assert_eq!(q("(# e:p #) { 3 }"), "XPST0081");
    assert_eq!(q("declare namespace e = 'http://e'; (# e:p #) { }"), "XQST0079");
    assert_eq!(q("validate { 1 }"), "XQST0075");
    assert_eq!(q("some $x as xs:integer in (1, 2) satisfies $x eq 2"), "boolean true");
    assert_eq!(q("every $x as xs:string in (1, 2) satisfies true()"), "XPTY0004");
}

#[test]
fn prolog_settings_and_variables() {
    assert_eq!(q("declare namespace p = 'http://p'; declare variable $p:v as xs:integer := 2; declare variable $w := $p:v * 3; $w"), "integer 6");
    assert_eq!(q("declare variable $v as xs:string := 1; $v"), "XPTY0004");
    assert_eq!(q("declare default function namespace 'http://www.w3.org/2005/xpath-functions/math'; pi() > 3"), "boolean true");
    assert_eq!(q("declare base-uri 'http://example.com/a/'; static-base-uri()"), "anyURI \"http://example.com/a/\"");
    assert_eq!(q("local:f#0 instance of function(*)"), "XPST0017");
    assert_eq!(q("module namespace m = 'http://m';"), "XPST0003");
    assert_eq!(q("import schema 'http://s'; 1"), "XQST0009");
    // XPath does not read XQuery.
    assert_eq!(run_with("for $x in 1 count $c return $c", &EvalSetup::default()), "XPST0003");
}
