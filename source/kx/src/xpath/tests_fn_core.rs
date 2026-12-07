//! The core functions' tests (ported from the C++ test_fn_core, expectations unchanged).

use std::sync::{Arc, Mutex};

use super::test_helpers::{EvalSetup, error_at, run, run_on, run_with};
use crate::host::run_with_stack;

#[test]
fn fn_boolean_family() {
    assert_eq!(run("true()"), "boolean true");
    assert_eq!(run("false()"), "boolean false");
    assert_eq!(run("fn:true()"), "boolean true");
    assert_eq!(run("not(())"), "boolean true");
    assert_eq!(run("not(1)"), "boolean false");
    assert_eq!(run("boolean('0')"), "boolean true");
    assert_eq!(run("boolean('')"), "boolean false");
    assert_eq!(run("boolean((1, 2))"), "FORG0006");
    assert_eq!(run("true() => not()"), "boolean false");
    assert_eq!(run("(1, 2) => count()"), "integer 2");
}

#[test]
fn fn_static_errors() {
    assert_eq!(run("not('a', 'b')"), "XPST0017");
    assert_eq!(run("fn:nosuch()"), "XPST0017");
    assert_eq!(run("nosuch:f()"), "XPST0081");
    assert_eq!(run("Q{urn:x}f()"), "XPST0017");
    assert_eq!(run("fn:transform(map{})"), "FOXT0004"); // no host runs transformations here
    assert_eq!(run("fn:matches('a')"), "XPST0017"); // not an arity the specification has
    assert_eq!(run("math:pi()"), "double 3.141592653589793");
    assert_eq!(run("xs:date('2000-01-01')"), "date 2000-01-01");
    assert_eq!(run("xs:hexBinary('00')"), "hexBinary 00");
    assert_eq!(run("xs:NOTATION('a')"), "XPST0017");
    assert_eq!(run("xs:integer(1, 2)"), "XPST0017");
    assert_eq!(error_at("1 +\n  fn:nosuch()"), "XPST0017 at 2:3");
    assert_eq!(run("count((1, 1 div 0))"), "FOAR0001");
}

#[test]
fn fn_sequences() {
    assert_eq!(run("empty(())"), "boolean true");
    assert_eq!(run("exists((1, 2))"), "boolean true");
    assert_eq!(run("insert-before(('a', 'b', 'c'), 0, 'z')"), "string \"z\", string \"a\", string \"b\", string \"c\"");
    assert_eq!(run("insert-before(('a', 'b', 'c'), 2, 'z')"), "string \"a\", string \"z\", string \"b\", string \"c\"");
    assert_eq!(run("insert-before(('a', 'b', 'c'), 4, 'z')"), "string \"a\", string \"b\", string \"c\", string \"z\"");
    assert_eq!(run("remove(('a', 'b', 'c'), 2)"), "string \"a\", string \"c\"");
    assert_eq!(run("remove(('a', 'b', 'c'), 0)"), "string \"a\", string \"b\", string \"c\"");
    assert_eq!(run("remove((), 3)"), "()");
    // F&O 3.1 section 14.1.10 (fn:subsequence), the examples.
    assert_eq!(run("subsequence(('item1', 'item2', 'item3', 'item4', 'item5'), 4)"), "string \"item4\", string \"item5\"");
    assert_eq!(run("subsequence(('item1', 'item2', 'item3', 'item4', 'item5'), 3, 2)"), "string \"item3\", string \"item4\"");
    assert_eq!(run("subsequence((1 to 5), 1.5, 2)"), "integer 2, integer 3");
    assert_eq!(run("subsequence((1 to 5), 0, 3)"), "integer 1, integer 2");
    assert_eq!(run("subsequence((1 to 5), -3, 5)"), "integer 1");
    assert_eq!(run("subsequence((1 to 5), 0 div 0E0, 3)"), "()");
    assert_eq!(run("subsequence((1 to 5), 2, 1 div 0E0)"), "integer 2, integer 3, integer 4, integer 5");
    assert_eq!(run("subsequence((1 to 5), -1 div 0E0, 1 div 0E0)"), "()");
    assert_eq!(run("reverse((1, 2, 3))"), "integer 3, integer 2, integer 1");
    assert_eq!(run("head(())"), "()");
    assert_eq!(run("head((1, 2))"), "integer 1");
    assert_eq!(run("tail((1, 2, 3))"), "integer 2, integer 3");
    assert_eq!(run("unordered((1, 2))"), "integer 1, integer 2");
    assert_eq!(run("distinct-values((1, 2.0, 3, 2))"), "integer 1, decimal 2, integer 3");
    assert_eq!(run("distinct-values((xs:double('NaN'), xs:float('NaN')))"), "double NaN");
    assert_eq!(run("distinct-values(('a', xs:untypedAtomic('a'), 1))"), "string \"a\", integer 1");
    // A decimal and a float are compared as floats (qt3 fn-distinct-values-mixed-args-012).
    assert_eq!(run("distinct-values((xs:decimal('1.2'), xs:float('1.2')))"), "decimal 1.2");
    assert_eq!(run("distinct-values((xs:decimal('1.2'), xs:double('1.2')))"), "decimal 1.2");
    assert_eq!(run("index-of((10, 20, 30, 20), 20)"), "integer 2, integer 4");
    assert_eq!(run("index-of(('a', 'sport', 'and', 'a', 'pastime'), 'a')"), "integer 1, integer 4");
    assert_eq!(run("index-of((xs:double('NaN')), xs:double('NaN'))"), "()");
    assert_eq!(run("index-of((1, 'a'), 'a')"), "integer 2");
    assert_eq!(run("zero-or-one((1, 2))"), "FORG0003");
    assert_eq!(run("zero-or-one(())"), "()");
    assert_eq!(run("one-or-more(())"), "FORG0004");
    assert_eq!(run("exactly-one(())"), "FORG0005");
    assert_eq!(run("exactly-one(5)"), "integer 5");
    assert_eq!(run("count((1, (), 2))"), "integer 2");
    assert_eq!(run("deep-equal((1, 2), (1.0, 2e0))"), "boolean true");
    assert_eq!(run("deep-equal(1, 1, 'http://www.w3.org/2005/xpath-functions/collation/codepoint')"), "boolean true");
    assert_eq!(run("deep-equal(1, 1, 'http://example.com/c')"), "FOCH0002");
}

#[test]
fn fn_aggregates() {
    assert_eq!(run("sum((1, 2, 3))"), "integer 6");
    assert_eq!(run("sum(())"), "integer 0");
    assert_eq!(run("sum((), ())"), "()");
    assert_eq!(run("sum((1, 2.5))"), "decimal 3.5");
    assert_eq!(run("sum((1, 1e0))"), "double 2");
    assert_eq!(run("sum(xs:untypedAtomic('2'))"), "double 2");
    assert_eq!(run("sum('a')"), "FORG0006");
    assert_eq!(run("avg((1, 2, 3, 4))"), "decimal 2.5");
    assert_eq!(run("avg((3, 4, 5))"), "decimal 4");
    assert_eq!(run("avg(())"), "()");
    assert_eq!(run("avg((1, xs:double('INF'), xs:double('-INF')))"), "double NaN");
    assert_eq!(run("avg(('a', 'b'))"), "FORG0006");
    assert_eq!(run("max((1, 2, 3))"), "integer 3");
    assert_eq!(run("max((3, 4.0, 5e0))"), "double 5");
    assert_eq!(run("max((5, 5.0e0))"), "double 5");
    // The item of the converted sequence: integer and decimal share a primitive type, so nothing is cast.
    assert_eq!(run("min((3, 4.0))"), "integer 3");
    assert_eq!(run("max((3, 4.0))"), "decimal 4");
    assert_eq!(run("min(('b', 'a'))"), "string \"a\"");
    assert_eq!(run("max(())"), "()");
    assert_eq!(run("max((1, 'a'))"), "FORG0006");
    assert_eq!(run("max((1, xs:double('NaN')))"), "double NaN");
    assert_eq!(run("min((xs:float('NaN'), 1))"), "float NaN");
    assert_eq!(run("max((true(), false()))"), "boolean true");
    assert_eq!(run("max(xs:untypedAtomic('7'))"), "double 7");
    // Mixed string and URI values: only the URIs are converted (qt3 fn-max-18, fn-min-18).
    assert_eq!(run("max((xs:token('zither'), xs:anyURI('http://b.com')))"), "token \"zither\"");
    assert_eq!(run("min((xs:token('http'), xs:anyURI('http://b.com')))"), "token \"http\"");
    assert_eq!(run("max((xs:anyURI('http://b.com'), 'a'))"), "string \"http://b.com\"");
    assert_eq!(run("max((xs:float(1), 2.5))"), "float 2.5");
}

#[test]
fn fn_numeric() {
    assert_eq!(run("abs(-1.5)"), "decimal 1.5");
    assert_eq!(run("abs(xs:byte(-3))"), "integer 3");
    assert_eq!(run("ceiling(10.5)"), "decimal 11");
    assert_eq!(run("ceiling(-10.5)"), "decimal -10");
    assert_eq!(run("floor(-10.5)"), "decimal -11");
    assert_eq!(run("floor(-0.5e0)"), "double -1");
    assert_eq!(run("ceiling(-0.5e0)"), "double -0");
    assert_eq!(run("round(2.5)"), "decimal 3");
    assert_eq!(run("round(2.4999)"), "decimal 2");
    assert_eq!(run("round(-2.5)"), "decimal -2");
    assert_eq!(run("round(1.125, 2)"), "decimal 1.13");
    assert_eq!(run("round(8452, -2)"), "integer 8500");
    assert_eq!(run("round(3.1415e0, 2)"), "double 3.14");
    assert_eq!(run("round(35.425e0, 2)"), "double 35.42");
    assert_eq!(run("round(-0.4e0)"), "double -0");
    assert_eq!(run("round-half-to-even(0.5)"), "decimal 0");
    assert_eq!(run("round-half-to-even(1.5)"), "decimal 2");
    assert_eq!(run("round-half-to-even(2.5)"), "decimal 2");
    assert_eq!(run("round-half-to-even(3.567812e+3, 2)"), "double 3567.81");
    assert_eq!(run("round-half-to-even(4.7564e-3, 2)"), "double 0");
    assert_eq!(run("round-half-to-even(35612.25, -2)"), "decimal 35600");
    assert_eq!(run("number('12')"), "double 12");
    assert_eq!(run("number('x')"), "double NaN");
    assert_eq!(run("number(())"), "double NaN");
    assert_eq!(run("number(true())"), "double 1");
    assert_eq!(run("abs(xs:untypedAtomic('-2'))"), "double 2");
    assert_eq!(run("abs('-2')"), "XPTY0004");
    assert_eq!(run("abs(())"), "()");
    assert_eq!(run_on("<a>4</a>", "number()"), "double 4");
}

#[test]
fn fn_focus_errors_trace() {
    assert_eq!(run("(5, 6, 7)[last()]"), "integer 7");
    assert_eq!(run("(5, 6, 7)[position() = 2]"), "integer 6");
    assert_eq!(run("(5, 6, 7)[position() > 1][1]"), "integer 6");
    assert_eq!(run("position()"), "XPDY0002");
    assert_eq!(run("last()"), "XPDY0002");
    assert_eq!(run("error()"), "FOER0000");
    assert_eq!(run("error((), 'm')"), "FOER0000");
    assert_eq!(run("error(xs:QName('err:XPTY0004'))"), "XPTY0004");
    assert_eq!(run("error(xs:QName('xs:oops'), 'm', 1)"), "oops");
    let traced = Arc::new(Mutex::new(Vec::new()));
    let setup = EvalSetup { trace: Some(traced.clone()), ..EvalSetup::default() };
    assert_eq!(run_with("trace(1, 'x')", &setup), "integer 1");
    assert_eq!(traced.lock().map(|t| t.len()).unwrap_or(0), 1);
    assert_eq!(run("trace((1, 2))"), "integer 1, integer 2");
    assert_eq!(run("string(12)"), "string \"12\"");
    assert_eq!(run("string(())"), "string \"\"");
    assert_eq!(run("string()"), "XPDY0002");
    assert_eq!(run("(1, 2) ! string()"), "string \"1\", string \"2\"");
    assert_eq!(run("data((1, 'a'))"), "integer 1, string \"a\"");
    assert_eq!(run_on("<a>7</a>", "data(.)"), "untypedAtomic \"7\"");
    assert_eq!(run_on("<a>7</a>", "string()"), "string \"7\"");
    assert_eq!(run("default-collation()"), "string \"http://www.w3.org/2005/xpath-functions/collation/codepoint\"");
    assert_eq!(run("default-language()"), "language \"en\"");
    assert_eq!(run("static-base-uri()"), "()");
}

#[test]
fn fn_constructors() {
    assert_eq!(run("xs:integer('12')"), "integer 12");
    assert_eq!(run("xs:integer(' 12 ')"), "integer 12");
    assert_eq!(run("xs:untypedAtomic(1)"), "untypedAtomic \"1\"");
    assert_eq!(run("xs:byte(300)"), "FORG0001");
    assert_eq!(run("xs:string(())"), "()");
    assert_eq!(run("xs:double('INF')"), "double INF");
    assert_eq!(run("xs:boolean('1')"), "boolean true");
    assert_eq!(run("xs:anyAtomicType(1)"), "XPST0017");
    assert_eq!(run("xs:QName('xs:a')"), "QName {http://www.w3.org/2001/XMLSchema}xs:a");
    assert_eq!(run("xs:numeric('1')"), "double 1");
    assert_eq!(run("xs:numeric(1)"), "integer 1");
    assert_eq!(run("xs:error('x')"), "FORG0001");
    assert_eq!(run("xs:error(())"), "()");
    assert_eq!(run_on("<a>5</a>", "xs:integer(.) + 1"), "integer 6");
}

#[test]
fn fn_long_arrow_chains_iterate() {
    // "E => f() => g()" stands for g(f(E)), but the chain is one node evaluated call after call, as every other chain
    // is: the tree stays no deeper than the expression's nesting, so a long chain costs no stack.
    let chain = "1".to_owned() + &" => string()".repeat(100_000);
    let result = run_with_stack(512 * 1024, move || run(&chain));
    assert_eq!(result.as_deref(), Ok("string \"1\""));
    // The value so far is each call's first argument and the call's own arguments follow it; an error a call raises
    // has that call's place; the operand counts in the arity a name is looked up with.
    assert_eq!(run("(1, 2, 3) => remove(1) => subsequence(2)"), "integer 3");
    assert_eq!(error_at("'a' => string()\n => abs()"), "XPTY0004 at 2:5");
    assert_eq!(error_at("(1, 2) => nosuch()"), "XPST0017 at 1:11");
}
