//! XPath 1.0 compatibility mode (XPath 3.1 sections 3.1.5.2, 3.5, 3.7.2 and 3.8): the same expression with the mode
//! and without it.

use super::test_helpers::{EvalSetup, run_with};

const XML: &str = "<r><a>1</a><a>2</a><b>x</b><n>10</n><n>9</n><d>2001-01-01</d></r>";

/// The value of expression in XPath 1.0 compatibility mode, and its value without the mode.
fn both(expression: &str) -> (String, String) {
    let on = EvalSetup { xml: XML.to_owned(), compatibility: true, ..EvalSetup::default() };
    let off = EvalSetup { xml: XML.to_owned(), ..EvalSetup::default() };
    (run_with(expression, &on), run_with(expression, &off))
}

fn pair(with: &str, without: &str) -> (String, String) {
    (with.to_owned(), without.to_owned())
}

#[test]
fn arithmetic_operands() {
    // Section 3.5. An empty operand: NaN, not the empty sequence.
    assert_eq!(both("() + 1"), pair("double NaN", "()"));
    assert_eq!(both("1 - /r/none"), pair("double NaN", "()"));
    assert_eq!(both("() + 1 + 1"), pair("double NaN", "()"));
    // More than one item: the first.
    assert_eq!(both("/r/a + 1"), pair("double 2", "XPTY0004"));
    assert_eq!(both("(5, 6, 7) * 2"), pair("double 10", "XPTY0004"));
    // A boolean, a string, a decimal, a float or an untyped value: its number.
    assert_eq!(both("'3' * 2"), pair("double 6", "XPTY0004"));
    assert_eq!(both("true() + 1"), pair("double 2", "XPTY0004"));
    assert_eq!(both("'x' + 1"), pair("double NaN", "XPTY0004"));
    assert_eq!(both("/r/b + 1"), pair("double NaN", "FORG0001"));
    assert_eq!(both("1 + 2"), pair("double 3", "integer 3"));
    assert_eq!(both("7 div 2"), pair("double 3.5", "decimal 3.5"));
    assert_eq!(both("7 mod 2"), pair("double 1", "integer 1"));
    assert_eq!(both("xs:float(1) + 1"), pair("double 2", "float 2"));
    assert_eq!(both("7 idiv 2"), pair("integer 3", "integer 3"));
    assert_eq!(both("() idiv 2"), pair("FOAR0002", "()"));
    // The unary operators too.
    assert_eq!(both("-'3'"), pair("double -3", "XPTY0004"));
    assert_eq!(both("-()"), pair("double NaN", "()"));
    assert_eq!(both("+/r/a"), pair("double 1", "XPTY0004"));
    // Values of the other types are left as they are.
    let (with, without) = both("xs:date('2001-01-02') - xs:date('2001-01-01')");
    assert_eq!(with, without);
    assert!(with.contains("P1D"), "{with}");
    assert_eq!(both("xs:date('2001-01-02') + 1"), pair("XPTY0004", "XPTY0004"));
}

#[test]
fn general_comparisons() {
    // Section 3.7.2, rule 1: with a single boolean, the other operand's effective boolean value.
    assert_eq!(both("/r/b = true()"), pair("boolean true", "FORG0001"));
    assert_eq!(both("() = false()"), pair("boolean true", "boolean false"));
    assert_eq!(both("false() = ''"), pair("boolean true", "XPTY0004"));
    assert_eq!(both("true() != /r/none"), pair("boolean true", "boolean false"));
    assert_eq!(both("(1, 2) = true()"), pair("FORG0006", "XPTY0004"));
    // Rule 3: <, <=, > and >= compare numbers.
    assert_eq!(both("/r/n[1] < /r/n[2]"), pair("boolean false", "boolean true"));
    assert_eq!(both("'10' > '9'"), pair("boolean true", "boolean false"));
    assert_eq!(both("'abc' < 'abd'"), pair("boolean false", "boolean true"));
    assert_eq!(both("'abc' <= 'abc'"), pair("boolean false", "boolean true"));
    assert_eq!(both("/r/n >= 10"), pair("boolean true", "boolean true"));
    assert_eq!(both("() < 1"), pair("boolean false", "boolean false"));
    // Rule 4: with a number, both are numbers; with a string, both are strings.
    assert_eq!(both("1 = '1'"), pair("boolean true", "XPTY0004"));
    assert_eq!(both("'1.0' = 1"), pair("boolean true", "XPTY0004"));
    assert_eq!(both("'x' != 1"), pair("boolean true", "XPTY0004"));
    assert_eq!(both("(true(), false()) = 'false'"), pair("boolean true", "XPTY0004"));
    assert_eq!(both("/r/a = '2'"), pair("boolean true", "boolean true"));
    assert_eq!(both("/r/a = /r/n"), pair("boolean false", "boolean false"));
    // An untyped value beside a value that is no string or number: cast to that value's type.
    assert_eq!(both("/r/d = xs:date('2001-01-01')"), pair("boolean true", "boolean true"));
    assert_eq!(both("/r/b = xs:date('2001-01-01')"), pair("FORG0001", "FORG0001"));
    // Values that do not compare are a type error as without the mode.
    assert_eq!(both("xs:date('2001-01-01') = xs:time('00:00:00')"), pair("XPTY0004", "XPTY0004"));
}

#[test]
fn arguments_of_static_function_calls() {
    // Section 3.1.5.2. One item expected: the first.
    assert_eq!(both("string-length(/r/a)"), pair("integer 1", "XPTY0004"));
    assert_eq!(both("name(/r/a)"), pair("string \"a\"", "XPTY0004"));
    assert_eq!(both("concat(/r/a, 'x')"), pair("string \"1x\"", "XPTY0004"));
    // xs:string expected: fn:string of it.
    assert_eq!(both("string-length(12)"), pair("integer 2", "XPTY0004"));
    assert_eq!(both("contains(123, 2)"), pair("boolean true", "XPTY0004"));
    assert_eq!(both("starts-with(true(), 't')"), pair("boolean true", "XPTY0004"));
    assert_eq!(both("string-length(())"), pair("integer 0", "integer 0"));
    // xs:double expected: fn:number of it.
    assert_eq!(both("substring('abcde', '2')"), pair("string \"bcde\"", "XPTY0004"));
    assert_eq!(both("substring('abcde', /r/a)"), pair("string \"abcde\"", "XPTY0004"));
    assert_eq!(both("substring('abcde', true())"), pair("string \"abcde\"", "XPTY0004"));
    assert_eq!(both("substring('abcde', 'x')"), pair("string \"\"", "XPTY0004"));
    // A number expected (xs:numeric): fn:number of it too, as the functions of XPath 1.0 had it.
    assert_eq!(both("round('3.7')"), pair("double 4", "XPTY0004"));
    assert_eq!(both("floor(/r/n)"), pair("double 10", "XPTY0004"));
    // No number at all is NaN, as a node-set that selects nothing was.
    assert_eq!(both("floor(/r/none)"), pair("double NaN", "()"));
    assert_eq!(both("round(())"), pair("double NaN", "()"));
    assert_eq!(both("string(abs(/r/none))"), pair("string \"NaN\"", "string \"\""));
    // An argument of the expected type is left as it is.
    assert_eq!(both("string-length('ab')"), pair("integer 2", "integer 2"));
    assert_eq!(both("round(2.5)"), pair("decimal 3", "decimal 3"));
    assert_eq!(both("count(/r/a)"), pair("integer 2", "integer 2"));
    // The arrow operator is a static function call.
    assert_eq!(both("12 => string-length()"), pair("integer 2", "XPTY0004"));
    // Not a dynamic function call, nor a partial application.
    assert_eq!(both("string-length#1(12)"), pair("XPTY0004", "XPTY0004"));
    assert_eq!(both("let $f := string-length#1 return $f(/r/a)"), pair("XPTY0004", "XPTY0004"));
    assert_eq!(both("string-length(?)(12)"), pair("XPTY0004", "XPTY0004"));
    assert_eq!(both("for-each(12, string-length#1)"), pair("XPTY0004", "XPTY0004"));
    // The body of an inline function is in the mode of the expression it is written in.
    assert_eq!(both("(function($x) { $x + '1' })(1)"), pair("double 2", "XPTY0004"));
}

#[test]
fn range_operands() {
    // Section 3.4.1: each operand is converted as an argument where xs:integer? is expected - the first item.
    assert_eq!(both("count((1 to 5) to (3, 4))"), pair("integer 3", "XPTY0004"));
    assert_eq!(both("count(1 to ())"), pair("integer 0", "integer 0"));
    assert_eq!(both("count(/r/a to 3)"), pair("integer 3", "XPTY0004"));
    // No more than that: a string is no integer in either mode.
    assert_eq!(both("1 to '3'"), pair("XPTY0004", "XPTY0004"));
}

#[test]
fn logical_operands_in_order() {
    // Section 3.8: the second operand raises no error when the first decides.
    assert_eq!(both("true() or error()"), pair("boolean true", "boolean true"));
    assert_eq!(both("false() and error()"), pair("boolean false", "boolean false"));
    assert_eq!(both("false() or error()"), pair("FOER0000", "FOER0000"));
}

#[test]
fn a_long_arrow_chain_is_not_deep() {
    // As without the mode: evaluated call after call.
    let chain = format!("1{}", " => abs()".repeat(20_000));
    assert_eq!(both(&chain), pair("integer 1", "integer 1"));
}
