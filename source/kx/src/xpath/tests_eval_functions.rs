//! The evaluator's tests of function items: inline functions and their closures, named function references,
//! dynamic calls (maps and arrays among the functions), partial application, function types and function coercion,
//! and the limit on nested calls (XPath 3.1 sections 3.1.5-3.1.7, 3.2.2, 2.5.5.7; M1d Task 3).

use super::context::Limits;
use super::function_item::signature_of_def;
use super::functions::core_functions;
use super::sequence_types::describe_type;
use super::spec_signatures::SPEC_SIGNATURES;
use super::test_helpers::{EvalSetup, run, run_on, run_with};
use crate::host::run_with_stack;

#[test]
fn functions_inline_and_closures() {
    assert_eq!(run("let $incr := 1, $f := function ($i as xs:decimal) as xs:decimal { $i + $incr } return $f(5)"), "integer 6");
    assert_eq!(run("let $x := 1 return let $f := function() { $x } return let $x := 2 return $f()"), "integer 1");
    assert_eq!(run("(for $i in 1 to 3 return function() { $i }) ! .()"), "integer 1, integer 2, integer 3");
    assert_eq!(run("let $a := 1 return (function() { function() { $a } })()()"), "integer 1");
    assert_eq!(run("let $a := 1, $b := 2 return (function($x) { function() { $x + $a + $b } })(10)()"), "integer 13");
    assert_eq!(run("function($a, $a) { $a }"), "XQST0039");
    assert_eq!(run("(function() as xs:double { 1 })()"), "double 1");
    assert_eq!(run("(function() as xs:integer { 'a' })()"), "XPTY0004");
    assert_eq!(run("(function($x as xs:string) { $x })(1)"), "XPTY0004");
    assert_eq!(run("(function($x as xs:string) { $x })(xs:untypedAtomic('a'))"), "string \"a\"");
    assert_eq!(run("function($x) { $x }"), "function (anonymous)#1");
    assert_eq!(run("(function($x, $y) { $x, $y })(1, (2, 3))"), "integer 1, integer 2, integer 3");
    assert_eq!(run("(function() {})()"), "()");
    // A function made in one place is called in another, with its own values.
    assert_eq!(run("let $f := let $hidden := 42 return function() { $hidden } return $f()"), "integer 42");
}

#[test]
fn functions_focus_in_bodies() {
    let shop = "<shop><article vat=\"1\" price=\"2\"/></shop>";
    assert_eq!(run_on(shop, "let $vat := function() { @vat + @price } return shop/article/$vat()"), "XPDY0002");
    assert_eq!(run_on(shop, "let $vat := function($art) { $art/@vat + $art/@price } return shop/article/$vat(.)"), "double 3");
    assert_eq!(run_on(shop, "let $ctx := shop/article, $vat := function() { for $a in $ctx return $a/@vat + $a/@price } return $vat()"), "double 3");
    assert_eq!(run("(10, 20)[let $p := position#0 return $p() = 2]"), "integer 20");
    assert_eq!(run("let $p := position#0 return (10, 20)[$p() = 2]"), "XPDY0002");
    assert_eq!(run("(function() { . })()"), "XPDY0002");
}

#[test]
fn functions_named_references() {
    assert_eq!(run("fn:abs#1(-2)"), "integer 2");
    assert_eq!(run("fn:concat#3('a', 'b', 'c')"), "string \"abc\"");
    assert_eq!(run("xs:integer#1('5')"), "integer 5");
    assert_eq!(run("abs#1"), "function fn:abs#1");
    assert_eq!(run("Q{http://www.w3.org/2005/xpath-functions/math}pi#0 instance of function(*)"), "boolean true");
    assert_eq!(run("fn:nosuch#1"), "XPST0017");
    assert_eq!(run("fn:abs#2"), "XPST0017");
    assert_eq!(run("fn:transform#1 instance of function(map(*)) as map(*)"), "boolean true");
    assert_eq!(run("nosuch:f#1"), "XPST0081");
    assert_eq!(run("count#1((1, 2, 3))"), "integer 3");
    // A variadic function is named with any arity from its least up, and its signature does not grow with the
    // arity; one past what the processor can count is FOAR0002, raised when the reference is evaluated.
    assert_eq!(run("fn:concat#4294967296 instance of function(*)"), "boolean true");
    assert_eq!(run("fn:concat#4294967296"), "function fn:concat#4294967296");
    assert_eq!(run("fn:concat#4294967296('a')"), "XPTY0004");
    assert_eq!(run("fn:concat#340282366920938463463374607431768211456"), "FOAR0002");
    assert_eq!(run("if (false()) then fn:concat#340282366920938463463374607431768211456 else 1"), "integer 1");
    assert_eq!(run("fn:abs#340282366920938463463374607431768211456"), "XPST0017");
    assert_eq!(run("fn:concat#1"), "XPST0017");
}

#[test]
fn functions_variadic_signature_is_one_repeated_type() {
    let def = core_functions().find("http://www.w3.org/2005/xpath-functions", "concat", usize::MAX).expect("fn:concat");
    let signature = signature_of_def(def, usize::MAX);
    assert_eq!(signature.arity(), usize::MAX);
    assert_eq!(signature.param(0).map(describe_type).as_deref(), Some("xs:anyAtomicType?"));
    assert_eq!(signature.param(usize::MAX - 1).map(describe_type).as_deref(), Some("xs:anyAtomicType?"));
    assert!(signature.param(usize::MAX).is_none());
    let substring = core_functions().find("http://www.w3.org/2005/xpath-functions", "substring", 2).expect("fn:substring#2");
    let signature = signature_of_def(substring, 2);
    assert_eq!((signature.arity(), signature.param(1).map(describe_type).as_deref()), (2, Some("xs:double")));
    assert!(signature.param(2).is_none());
}

#[test]
fn functions_dynamic_calls() {
    assert_eq!(run("abs#1(1, 2)"), "XPTY0004");
    assert_eq!(run("(1)(2)"), "XPTY0004");
    assert_eq!(run("(abs#1, abs#1)(1)"), "XPTY0004");
    assert_eq!(run("()(1)"), "XPTY0004");
    assert_eq!(run("[ 1, 2, 5, 7 ](4)"), "integer 7");
    assert_eq!(run("[ [1, 2, 3], [4, 5, 6]](2)(2)"), "integer 5");
    assert_eq!(run("array { (), (27, 17, 0) }(1)"), "integer 27");
    assert_eq!(run("array { \"licorice\", \"ginger\" }(20)"), "FOAY0001");
    assert_eq!(run("[1, 2]('1')"), "XPTY0004");
    assert_eq!(run("map { 'a': 1 }('a')"), "integer 1");
    assert_eq!(run("map { 'a': 1 }('b')"), "()");
    assert_eq!(run("map { 'a': 1 }('a', 'b')"), "XPTY0004");
    assert_eq!(run("let $f := function($x) { $x * 2 } return 3 => $f()"), "integer 6");
    assert_eq!(run("3 => (function($x, $y) { $x - $y })(1)"), "integer 2");
    assert_eq!(run("'abc' => substring(2) => (function($s) { $s || '!' })()"), "string \"bc!\"");
    assert_eq!(run("(abs#1)[1](-3)"), "integer 3");
}

#[test]
fn functions_partial_application() {
    assert_eq!(run("substring(?, 2)('abc')"), "string \"bc\"");
    assert_eq!(run("concat('a', ?, 'c')('b')"), "string \"abc\"");
    assert_eq!(run("substring(?, 2)('a', 'b')"), "XPTY0004");
    assert_eq!(run("let $a := map {\"A\": 1, \"B\": 2}(?) return $a(\"A\")"), "integer 1");
    assert_eq!(run("map {\"A\": 1}(?) instance of map(*)"), "boolean false");
    assert_eq!(run("[1, 2](?) instance of array(*)"), "boolean false");
    assert_eq!(run("(function($a, $b) { $a - $b })(?, 1)(5)"), "integer 4");
    assert_eq!(run("substring(?, 'x')"), "XPTY0004");
    assert_eq!(run("substring(?, ?)"), "function (anonymous)#2");
    assert_eq!(run("substring(?, ?)('abc', 2)"), "string \"bc\"");
    assert_eq!(run("'x' => concat(?, 'y')"), "function (anonymous)#1");
    assert_eq!(run("('x' => concat(?, 'z'))('y')"), "string \"xyz\"");
}

#[test]
fn functions_types() {
    assert_eq!(run("abs#1 instance of function(xs:numeric?) as xs:numeric?"), "boolean true");
    assert_eq!(run("abs#1 instance of function(xs:integer) as xs:numeric?"), "boolean true");
    assert_eq!(run("abs#1 instance of function(item()) as item()*"), "boolean false");
    assert_eq!(run("function($a as xs:decimal) as xs:integer { 1 } instance of function(xs:integer) as xs:decimal"), "boolean true");
    assert_eq!(run("function($a as xs:decimal) as xs:integer { 1 } instance of function(xs:double) as xs:integer"), "boolean false");
    assert_eq!(run("abs#1 instance of function(*)"), "boolean true");
    assert_eq!(run("abs#1 instance of map(*)"), "boolean false");
    assert_eq!(run("abs#1 instance of function(xs:numeric?, xs:numeric?) as xs:numeric?"), "boolean false");
    assert_eq!(run("function() { 1 } instance of function() as item()*"), "boolean true");
    let m = "map{0:\"no\", 1:\"yes\"}";
    for (ty, expected) in [
        ("function(xs:anyAtomicType) as item()*", true),
        ("function(xs:integer) as item()*", true),
        ("function(xs:int) as item()*", true),
        ("function(xs:string) as item()*", true),
        ("function(xs:integer) as xs:string", false),
        ("function(xs:integer) as xs:string?", true),
        ("function(item()) as item()*", false),
    ] {
        assert_eq!(run(&format!("{m} instance of {ty}")), format!("boolean {expected}"), "{m} instance of {ty}");
    }
    assert_eq!(run("[1] instance of function(xs:integer) as item()*"), "boolean true");
    assert_eq!(run("[[\"A\"], [\"B\"]] instance of function(xs:integer) as item()*"), "boolean true");
    assert_eq!(run("[1] instance of function(xs:string) as item()*"), "boolean false");
    assert_eq!(run("map {} instance of function(xs:integer) as empty-sequence()"), "boolean true");
    assert_eq!(run("map {12: ()} instance of function(xs:decimal) as xs:string*"), "boolean true");
}

#[test]
fn functions_coercion() {
    assert_eq!(run("let $f := function($x as item()) as xs:boolean { true() } return $f instance of function(item()) as xs:boolean"), "boolean true");
    assert_eq!(run("(function($p as function(xs:integer) as xs:integer) { $p(2) })(abs#1)"), "integer 2");
    assert_eq!(run("(function($p as function(xs:integer) as xs:integer) { $p(2) })(substring#2)"), "XPTY0004");
    assert_eq!(run("(function($p as function(xs:integer) as xs:integer) { $p(2) })(function($x) { 'a' })"), "XPTY0004");
    assert_eq!(run("(function($p as function(xs:anyAtomicType) as xs:boolean) { $p('b') })(map { 'a': true() })"), "XPTY0004");
    assert_eq!(run("(function($p as function(xs:anyAtomicType) as xs:boolean) { $p('a') })(map { 'a': true() })"), "boolean true");
    assert_eq!(run("(function($p as function(*)) { $p })(1)"), "XPTY0004");
    // The coerced function keeps its name and arity.
    assert_eq!(run("(function($p as function(xs:integer) as xs:integer) { $p })(abs#1)"), "function fn:abs#1");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn functions_call_depth_limit() {
    let recursion = |n: u32| format!("let $f := function($f, $n) {{ if ($n = 0) then 0 else 1 + $f($f, $n - 1) }} return $f($f, {n})");
    // The default limit, 1,000 nested calls, on 8MB of stack.
    let deep = run_with_stack(8 * 1024 * 1024, || (run(&recursion(999)), run(&recursion(1000)), run(&recursion(100_000))));
    assert_eq!(deep, Ok(("integer 999".to_owned(), "KXLM0004".to_owned(), "KXLM0004".to_owned())));
    // A lower limit stops sooner, so a smaller stack does.
    let low = EvalSetup { limits: Limits { max_call_depth: 100, ..Limits::default() }, ..EvalSetup::default() };
    let shallow = run_with_stack(512 * 1024, || (run_with(&recursion(99), &low), run_with(&recursion(100_000), &low)));
    assert_eq!(shallow, Ok(("integer 99".to_owned(), "KXLM0004".to_owned())));
}

#[test]
fn functions_match_the_specification_signatures() {
    // Building the library checks each definition's parameter types against the generated table, and takes the
    // result type from it (a constructor function's is xs:T?).
    let fn_ = "http://www.w3.org/2005/xpath-functions";
    let result_of = |uri: &str, local: &str, arity| core_functions().find(uri, local, arity).map(|d| describe_type(&d.result));
    assert_eq!(result_of(fn_, "substring", 2).as_deref(), Some("xs:string"));
    assert_eq!(result_of(fn_, "abs", 1).as_deref(), Some("xs:numeric?"));
    assert_eq!(result_of(fn_, "error", 0).as_deref(), Some("xs:error")); // "none" in the specification
    assert_eq!(result_of("http://www.w3.org/2001/XMLSchema", "integer", 1).as_deref(), Some("xs:integer?"));
    let find = |prefix: &str, local: &str, arity: usize| SPEC_SIGNATURES.iter().find(|s| s.prefix == prefix && s.local == local && s.params.len() == arity);
    let substring = find("fn", "substring", 2).expect("fn:substring#2");
    assert_eq!((substring.params, substring.result), (&["xs:string?", "xs:double"][..], "xs:string"));
    let concat = find("fn", "concat", 2).expect("fn:concat");
    assert!(concat.variadic);
    let merge = find("map", "merge", 2).expect("map:merge#2");
    assert_eq!((merge.params, merge.result), (&["map(*)*", "map(*)"][..], "map(*)"));
    let sort = find("fn", "sort", 3).expect("fn:sort#3");
    assert_eq!(sort.params[2], "function(item()) as xs:anyAtomicType*");
    assert_eq!(find("fn", "random-number-generator", 0).map(|s| s.result), Some("map(xs:string, item())"));
    assert!(find("math", "pi", 0).is_some());
    assert!(find("array", "flatten", 1).is_some());
    // Every function F&O 3.1 defines in these four namespaces, with each of its arities.
    assert!(SPEC_SIGNATURES.len() > 230, "{} signatures", SPEC_SIGNATURES.len());
}
