//! The higher-order functions (F&O 3.1 section 16) and fn:random-number-generator (M1d Task 4); the examples are
//! the specification's.

use super::context::Limits;
use super::test_helpers::{EvalSetup, run, run_with};
use crate::host::run_with_stack;

#[test]
fn hof_lookup_name_arity() {
    assert_eq!(run("function-lookup(xs:QName('fn:substring'), 2)('abcd', 2)"), "string \"bcd\"");
    assert_eq!(run("function-lookup(xs:QName('fn:nosuch'), 1)"), "()");
    assert_eq!(run("function-lookup(xs:QName('fn:substring'), 5)"), "()");
    assert_eq!(run("function-lookup(xs:QName('fn:substring'), -1)"), "()");
    assert_eq!(run("function-lookup(xs:QName('xs:integer'), 1)('12')"), "integer 12");
    assert_eq!(run("(10, 20)[function-lookup(xs:QName('fn:position'), 0)() = 2]"), "integer 20");
    assert_eq!(run("function-lookup(xs:QName('fn:concat'), 4294967296) instance of function(*)"), "boolean true");
    assert_eq!(run("function-lookup(xs:QName('fn:concat'), 340282366920938463463374607431768211456)"), "FOAR0002");
    assert_eq!(run("function-lookup(xs:QName('fn:abs'), 340282366920938463463374607431768211456)"), "()");
    // fn:transform is there though no host runs transformations here (calling it is FOXT0004).
    assert_eq!(run("exists(function-lookup(xs:QName('fn:transform'), 1))"), "boolean true");
    assert_eq!(run("function-name(fn:substring#2)"), "QName {http://www.w3.org/2005/xpath-functions}fn:substring");
    assert_eq!(run("function-name(function-lookup(xs:QName('fn:substring'), 2))"), "QName {http://www.w3.org/2005/xpath-functions}fn:substring");
    assert_eq!(run("function-name(function($node){count($node/*)})"), "()");
    assert_eq!(run("function-name(map {})"), "()");
    assert_eq!(run("function-name(substring(?, 1))"), "()");
    assert_eq!(run("function-arity(fn:substring#2)"), "integer 2");
    assert_eq!(run("function-arity(function($node){name($node)})"), "integer 1");
    assert_eq!(run("let $initial := fn:substring(?, 1, 1) return fn:function-arity($initial)"), "integer 1");
    assert_eq!(run("function-arity([1, 2])"), "integer 1");
    assert_eq!(run("function-arity(fn:concat#4294967296)"), "integer 4294967296");
}

#[test]
fn hof_for_each_filter() {
    assert_eq!(run("for-each(1 to 5, function($a) { $a * $a })"), "integer 1, integer 4, integer 9, integer 16, integer 25");
    assert_eq!(run("for-each((\"23\", \"29\"), xs:int#1)"), "int 23, int 29");
    assert_eq!(run("for-each((), function($a) { error() })"), "()");
    assert_eq!(run("filter(1 to 10, function($a) {$a mod 2 = 0})"), "integer 2, integer 4, integer 6, integer 8, integer 10");
    assert_eq!(run("filter(1 to 3, function($a) { $a })"), "XPTY0004");
    assert_eq!(run("filter((\"Monday\", \"Tuesday\"), map { \"Monday\": true(), \"Tuesday\": false() })"), "string \"Monday\"");
    assert_eq!(run("filter(1 to 3, function($a) { xs:untypedAtomic('true') })"), "integer 1, integer 2, integer 3");
    assert_eq!(run("for-each(1 to 3, function($a, $b) { $a })"), "XPTY0004");
}

#[test]
fn hof_folds() {
    assert_eq!(run("fold-left(1 to 5, 0, function($a, $b) { $a + $b })"), "integer 15");
    assert_eq!(run("fold-left((2,3,5,7), 1, function($a, $b) { $a * $b })"), "integer 210");
    assert_eq!(run("fold-left((true(), false(), false()), false(), function($a, $b) { $a or $b })"), "boolean true");
    assert_eq!(run("fold-left(1 to 5, (), function($a, $b) {($b, $a)})"), "integer 5, integer 4, integer 3, integer 2, integer 1");
    assert_eq!(run("fold-left(1 to 5, \"\", fn:concat(?, \".\", ?))"), "string \".1.2.3.4.5\"");
    assert_eq!(run("fold-left(1 to 5, \"$zero\", fn:concat(\"$f(\", ?, \", \", ?, \")\"))"), "string \"$f($f($f($f($f($zero, 1), 2), 3), 4), 5)\"");
    assert_eq!(run("fold-right(1 to 5, 0, function($a, $b) { $a + $b })"), "integer 15");
    assert_eq!(run("fold-right(1 to 5, \"\", fn:concat(?, \".\", ?))"), "string \"1.2.3.4.5.\"");
    assert_eq!(run("fold-right(1 to 5, \"$zero\", concat(\"$f(\", ?, \", \", ?, \")\"))"), "string \"$f(1, $f(2, $f(3, $f(4, $f(5, $zero)))))\"");
    assert_eq!(
        run("let $f := function ($seq, $delim) { fn:fold-left($seq, \"\", fn:concat(?, $delim, ?)) }, $paf := $f(?, \".\") return $paf(1 to 5)"),
        "string \".1.2.3.4.5\""
    );
    assert_eq!(run("fn:fold-right(?, 0, function($a, $b) { $a*$a + $b })(1 to 3)"), "integer 14");
    assert_eq!(run("fold-left((), 'zero', function($a, $b) { error() })"), "string \"zero\"");
}

#[test]
fn hof_pairs_sort_apply() {
    assert_eq!(run("for-each-pair((\"a\", \"b\", \"c\"), (\"x\", \"y\", \"z\"), concat#2)"), "string \"ax\", string \"by\", string \"cz\"");
    assert_eq!(
        run("for-each-pair(1 to 5, 1 to 5, function($a, $b){10*$a + $b})"),
        "integer 11, integer 22, integer 33, integer 44, integer 55"
    );
    assert_eq!(
        run("let $s := 1 to 8 return for-each-pair($s, tail($s), function($a, $b){$a*$b})"),
        "integer 2, integer 6, integer 12, integer 20, integer 30, integer 42, integer 56"
    );
    assert_eq!(run("sort((1, 4, 6, 5, 3))"), "integer 1, integer 3, integer 4, integer 5, integer 6");
    assert_eq!(
        run("sort((1, -2, 5, 10, -10, 10, 8), (), fn:abs#1)"),
        "integer 1, integer -2, integer 5, integer 8, integer 10, integer -10, integer 10"
    );
    assert_eq!(run("sort((3, xs:double('NaN'), 1))"), "double NaN, integer 1, integer 3");
    assert_eq!(run("sort((1, 'a'))"), "XPTY0004");
    assert_eq!(run("sort(('a', xs:double('NaN')))"), "XPTY0004");
    assert_eq!(run("sort((xs:double('NaN'), 'a'))"), "XPTY0004");
    assert_eq!(run("sort(('b', 'a'), 'http://example.com/c')"), "FOCH0002");
    assert_eq!(run("sort(('b', xs:untypedAtomic('a'), xs:anyURI('c')))"), "untypedAtomic \"a\", string \"b\", anyURI \"c\"");
    // Stable; a key of several values orders lexicographically, the empty key first.
    assert_eq!(
        run("sort(1 to 6, (), function($i) { $i mod 2 })"),
        "integer 2, integer 4, integer 6, integer 1, integer 3, integer 5"
    );
    assert_eq!(run("sort((3, 1, 2), (), function($i) { if ($i = 2) then () else ($i, $i) })"), "integer 2, integer 1, integer 3");
    assert_eq!(run("sort((2, 1), (), function($i) { (1, $i) })"), "integer 1, integer 2");
    assert_eq!(run("sort([1])"), "[integer 1]");
    assert_eq!(run("sort((map {}, 1))"), "FOTY0013");
    assert_eq!(run("apply(fn:concat#3, [\"a\", \"b\", \"c\"])"), "string \"abc\"");
    assert_eq!(run("apply(abs#1, [1, 2])"), "FOAP0001");
    assert_eq!(run("apply(map { 'a': 1 }, ['a'])"), "integer 1");
    assert_eq!(run("apply(function($x as xs:string) { $x }, [1])"), "XPTY0004");
}

#[test]
fn hof_random_number_generator() {
    assert_eq!(run("random-number-generator(42)?number = random-number-generator(42)?number"), "boolean true");
    assert_eq!(run("random-number-generator(42)?next()?number ne random-number-generator(42)?number"), "boolean true");
    assert_eq!(run("let $r := random-number-generator(1)?number return $r ge 0 and $r lt 1"), "boolean true");
    assert_eq!(
        run("sort(random-number-generator(7)?permute(1 to 10))"),
        "integer 1, integer 2, integer 3, integer 4, integer 5, integer 6, integer 7, integer 8, integer 9, integer 10"
    );
    assert_eq!(run("random-number-generator() instance of map(xs:string, item())"), "boolean true");
    assert_eq!(run("random-number-generator()?next instance of function() as map(xs:string, item())"), "boolean true");
    assert_eq!(run("random-number-generator()?permute instance of function(item()*) as item()*"), "boolean true");
    // One execution scope: the same arguments, the same generator - the absent seed included.
    assert_eq!(run("random-number-generator()?number eq random-number-generator(())?number"), "boolean true");
    assert_eq!(run("deep-equal(random-number-generator()?permute(1 to 100), random-number-generator()?permute(1 to 100))"), "boolean true");
    assert_eq!(run("deep-equal(random-number-generator(0)?permute(1 to 100), random-number-generator(1)?permute(1 to 100))"), "boolean false");
    assert_eq!(run("random-number-generator(xs:double('NaN'))?permute(1)"), "integer 1");
    assert_eq!(run("random-number-generator('a')?permute(())"), "()");
    assert_eq!(run("random-number-generator('a')?next => fn:apply([]) => fn:apply(['number']) instance of xs:double"), "boolean true");
}

#[test]
fn hof_deep_structures_on_half_a_megabyte() {
    let nested_arrays = "fold-left(1 to 100000, [], function($a, $i) { [$a] })";
    let forms = [
        (format!("count({nested_arrays})"), "integer 1"),
        (format!("data({nested_arrays})"), "()"),
        (format!("deep-equal({nested_arrays}, {nested_arrays})"), "boolean true"),
        ("count(fold-left(1 to 100000, map {}, function($m, $i) { map { 'm': $m } }))".to_owned(), "integer 1"),
        ("count(fold-left(1 to 100000, function() { 0 }, function($f, $i) { function() { $f() + 1 } }))".to_owned(), "integer 1"),
    ];
    for (form, expected) in forms {
        let result = run_with_stack(512 * 1024, || run(&form));
        assert_eq!(result.as_deref(), Ok(expected), "{form}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn hof_closure_chain_call_stops_at_the_limit() {
    // Calling a chain of 100,000 closures nests that deep: the call limit stops it (100 calls on half a megabyte).
    let low = EvalSetup { limits: Limits { max_call_depth: 100, ..Limits::default() }, ..EvalSetup::default() };
    let chain = "fold-left(1 to 100000, function() { 0 }, function($f, $i) { function() { $f() + 1 } })()";
    assert_eq!(run_with_stack(512 * 1024, || run_with(chain, &low)).as_deref(), Ok("KXLM0004"));
}

#[test]
fn hof_limits() {
    let time = EvalSetup { limits: Limits { time_limit_ms: 50, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("fold-left(1 to 1000000, 0, function($a, $b) { $a + $b })", &time), "KXLM0002");
    assert_eq!(run_with("sort(1 to 1000000, (), function($i) { -$i })", &time), "KXLM0002");
    let length = EvalSetup { limits: Limits { max_sequence_length: 1000, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("for-each(1 to 10, function($i) { 1 to 200 })", &length), "KXLM0001");
    assert_eq!(run_with("for-each-pair(1 to 10, 1 to 10, function($i, $j) { 1 to 200 })", &length), "KXLM0001");
}

#[test]
fn calls_of_function_items_are_steps_of_work() {
    // Two million calls with no loop among them: the time limit ends them all the same.
    let setup = super::test_helpers::EvalSetup { limits: super::context::Limits { time_limit_ms: 50, ..super::context::Limits::default() }, ..super::test_helpers::EvalSetup::default() };
    let doubling = "let $g := function($g, $d) { if ($d eq 0) then 1 else $g($g, $d - 1) + $g($g, $d - 1) } return $g($g, 20)";
    assert_eq!(super::test_helpers::run_with(doubling, &setup), "KXLM0002");
}
