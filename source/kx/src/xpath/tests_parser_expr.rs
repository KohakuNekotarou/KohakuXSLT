//! The parser's tests of expressions (ported from the C++ test_xpath_parser_expr, expectations unchanged).

use super::ast::dump_ast;
use super::parser::{MAX_NESTING, parse_xpath};

/// Runs work on a thread whose stack is only stack_bytes: its result, or None when the thread could not start.
/// (Running out of that stack ends the whole test run, which is the failure such a test reports.)
pub(crate) fn on_small_stack<T: Send + 'static>(stack_bytes: usize, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::Builder::new().stack_size(stack_bytes).spawn(work).ok()?.join().ok()
}

pub(crate) fn dump(expression: &str) -> String {
    dump_ast(&parse_xpath(expression).unwrap_or_else(|e| panic!("{expression}: {}", e.describe())))
}

/// "<code> <line>:<column>" of the error, or "ok".
pub(crate) fn error(expression: &str) -> String {
    match parse_xpath(expression) {
        Ok(_) => "ok".into(),
        Err(e) => format!("{} {}:{}", e.code, e.line, e.column),
    }
}

#[test]
fn parse_literals_and_primaries() {
    assert_eq!(dump("1"), "(integer 1)");
    assert_eq!(dump("1.5"), "(decimal 1.5)");
    assert_eq!(dump("1e3"), "(double 1e3)");
    assert_eq!(dump("'a\"b'"), "(string \"a\\\"b\")");
    assert_eq!(dump("$x"), "(var x)");
    assert_eq!(dump("$ p:x"), "(var p:x)");
    assert_eq!(dump("."), "(context)");
    assert_eq!(dump("()"), "(empty)");
    assert_eq!(dump("(1)"), "(integer 1)");
}

#[test]
fn parse_precedence() {
    assert_eq!(dump("1+2*3"), "(additive (integer 1) + (multiplicative (integer 2) * (integer 3)))");
    assert_eq!(dump("1-2+3"), "(additive (integer 1) - (integer 2) + (integer 3))");
    assert_eq!(dump("1 - (2 + 3)"), "(additive (integer 1) - (additive (integer 2) + (integer 3)))");
    assert_eq!(dump("(1 - 2) + 3"), "(additive (additive (integer 1) - (integer 2)) + (integer 3))");
    assert_eq!(dump("(1 + 2) * 3"), "(multiplicative (additive (integer 1) + (integer 2)) * (integer 3))");
    assert_eq!(dump("2 * 3 div 4 idiv 5 mod 6"), "(multiplicative (integer 2) * (integer 3) div (integer 4) idiv (integer 5) mod (integer 6))");
    assert_eq!(dump("-1 to 3"), "(range (minus (integer 1)) (integer 3))");
    assert_eq!(dump("- - 1"), "(plus (integer 1))");
    assert_eq!(dump("- - -1"), "(minus (integer 1))");
    assert_eq!(dump("-$a!b"), "(minus (simple-map (var a) (step child::b)))");
    assert_eq!(dump("a or b and c"), "(or (step child::a) (and (step child::b) (step child::c)))");
    assert_eq!(dump("a or b or c"), "(or (step child::a) (step child::b) (step child::c))");
    assert_eq!(dump("1 || 2 || 3"), "(concat (integer 1) (integer 2) (integer 3))");
    assert_eq!(dump("1 = 2 and 3 eq 4"), "(and (= (integer 1) (integer 2)) (eq (integer 3) (integer 4)))");
    assert_eq!(dump("1 + 2 != 3"), "(!= (additive (integer 1) + (integer 2)) (integer 3))");
    assert_eq!(dump("$a is $b"), "(is (var a) (var b))");
    assert_eq!(dump("$a << $b"), "(<< (var a) (var b))");
    assert_eq!(dump("a | b union c"), "(union (step child::a) (step child::b) (step child::c))");
    assert_eq!(dump("a intersect b except c"), "(intersect-except (step child::a) intersect (step child::b) except (step child::c))");
    assert_eq!(dump("1, 2"), "(sequence (integer 1) (integer 2))");
    assert_eq!(dump("(1, 2), 3"), "(sequence (sequence (integer 1) (integer 2)) (integer 3))");
    assert_eq!(dump("$x instance of xs:integer"), "(instance-of (var x) xs:integer)");
    assert_eq!(dump("$x instance of xs:integer?"), "(instance-of (var x) xs:integer?)");
    assert_eq!(dump("$x treat as item()*"), "(treat-as (var x) item()*)");
    assert_eq!(dump("() instance of empty-sequence()"), "(instance-of (empty) empty-sequence())");
    assert_eq!(dump("$x cast as xs:int castable as xs:string"), "(castable-as (cast-as (var x) xs:int) xs:string)");
    assert_eq!(dump("$x cast as xs:int? + 1"), "(additive (cast-as (var x) xs:int?) + (integer 1))");
    assert_eq!(dump("1 + $x cast as xs:int"), "(additive (integer 1) + (cast-as (var x) xs:int))");
    // An occurrence indicator binds to the sequence type (XPath 3.1 A.1.2, occurrence-indicators).
    assert_eq!(dump("4 treat as item() + - 5"), "(additive (treat-as (integer 4) item()+) - (integer 5))");
}

#[test]
fn parse_comparisons_do_not_chain() {
    assert_eq!(error("1 = 2 = 3"), "XPST0003 1:7");
    assert_eq!(error("1 eq 2 lt 3"), "XPST0003 1:8");
    assert_eq!(error("1 to 2 to 3"), "XPST0003 1:8");
    assert_eq!(error("$x cast as xs:int cast as xs:int"), "XPST0003 1:19");
    assert_eq!(error("$x instance of xs:int treat as xs:int"), "XPST0003 1:23");
    assert_eq!(error("1 + $x castable as xs:int cast as xs:string"), "XPST0003 1:27");
}

#[test]
fn parse_flwor_like() {
    assert_eq!(dump("for $a in 1 to 3, $b in 4 return $a+$b"), "(for a (range (integer 1) (integer 3)) (for b (integer 4) (additive (var a) + (var b))))");
    assert_eq!(dump("for $a in 1 return $a, 2"), "(sequence (for a (integer 1) (var a)) (integer 2))");
    assert_eq!(dump("let $x := 1 return $x"), "(let x (integer 1) (var x))");
    assert_eq!(dump("let $x := 1, $y := 2 return $x"), "(let x (integer 1) (let y (integer 2) (var x)))");
    assert_eq!(dump("some $x in (1,2) satisfies $x gt 1"), "(some x (sequence (integer 1) (integer 2)) (gt (var x) (integer 1)))");
    assert_eq!(dump("every $x in 1, $y in 2 satisfies $x"), "(every x (integer 1) (every y (integer 2) (var x)))");
    assert_eq!(dump("if (1) then 2 else 3"), "(if (integer 1) (integer 2) (integer 3))");
    assert_eq!(dump("if (1, 2) then 3 else if (4) then 5 else 6"), "(if (sequence (integer 1) (integer 2)) (integer 3) (if (integer 4) (integer 5) (integer 6)))");
    assert_eq!(error("if (1) then 2"), "XPST0003 1:14");
    assert_eq!(error("for $a in 1, 2 return 3"), "XPST0003 1:14");
    assert_eq!(error("let $x = 1 return $x"), "XPST0003 1:8");
}

#[test]
fn parse_names_as_names() {
    assert_eq!(dump("div div div"), "(multiplicative (step child::div) div (step child::div))");
    assert_eq!(dump("and and and"), "(and (step child::and) (step child::and))");
    assert_eq!(dump("to to to"), "(range (step child::to) (step child::to))");
    assert_eq!(dump("if/x"), "(path (step child::if) (step child::x))");
    assert_eq!(dump("for"), "(step child::for)");
    assert_eq!(dump("for[1]"), "(step child::for (predicate (integer 1)))");
    assert_eq!(dump("return"), "(step child::return)");
    assert_eq!(dump("map"), "(step child::map)");
    assert_eq!(dump("function"), "(step child::function)");
    assert_eq!(dump("a/b/c"), "(path (step child::a) (step child::b) (step child::c))");
    assert_eq!(dump("$x/a[1][2]"), "(path (var x) (step child::a (predicate (integer 1)) (predicate (integer 2))))");
    assert_eq!(dump("Q{urn:x}a"), "(step child::Q{urn:x}a)");
}

#[test]
fn parse_functions() {
    assert_eq!(dump("f()"), "(call f)");
    assert_eq!(dump("f(1, ?)"), "(call f (integer 1) (placeholder))");
    assert_eq!(dump("f(?a)"), "(call f (unary-lookup a))");
    assert_eq!(dump("fn:concat#3"), "(ref fn:concat 3)");
    assert_eq!(
        dump("Q{http://www.w3.org/2005/xpath-functions}concat('a')"),
        "(call Q{http://www.w3.org/2005/xpath-functions}concat (string \"a\"))"
    );
    assert_eq!(dump("function($a as xs:integer) as xs:integer { $a + 1 }"), "(function (param a xs:integer) (as xs:integer) (additive (var a) + (integer 1)))");
    assert_eq!(dump("function() {}"), "(function (empty))");
    assert_eq!(dump("function($a, $b) { $a }"), "(function (param a) (param b) (var a))");
    assert_eq!(dump("$f(2)"), "(postfix (var f) (arguments (integer 2)))");
    assert_eq!(dump("$f(2)(3)[1]"), "(postfix (var f) (arguments (integer 2)) (arguments (integer 3)) (predicate (integer 1)))");
    assert_eq!(dump("1 => f(2)"), "(arrow (integer 1) (call f (integer 2)))");
    assert_eq!(dump("1 => f() => $g() => (h#1)()"), "(arrow (integer 1) (call f) (dynamic-call (var g)) (dynamic-call (ref h 1)))");
    assert_eq!(dump("-1 => abs()"), "(arrow (minus (integer 1)) (call abs))");
    assert_eq!(error("f(1,"), "XPST0003 1:5");
    assert_eq!(error("f#x"), "XPST0003 1:3");
}

#[test]
fn parse_maps_arrays_lookup() {
    assert_eq!(dump("map { 'a': 1, 'b': (2, 3) }"), "(map (entry (string \"a\") (integer 1)) (entry (string \"b\") (sequence (integer 2) (integer 3))))");
    assert_eq!(dump("map {}"), "(map)");
    assert_eq!(dump("[1, (2, 3)]"), "(square-array (integer 1) (sequence (integer 2) (integer 3)))");
    assert_eq!(dump("[]"), "(square-array)");
    assert_eq!(dump("array { 1 to 3 }"), "(curly-array (range (integer 1) (integer 3)))");
    assert_eq!(dump("array {}"), "(curly-array)");
    assert_eq!(dump("$m?a"), "(postfix (var m) (lookup a))");
    assert_eq!(dump("$a?2"), "(postfix (var a) (lookup 2))");
    assert_eq!(dump("$a?*"), "(postfix (var a) (lookup *))");
    assert_eq!(dump("$a?(1+1)"), "(postfix (var a) (lookup (additive (integer 1) + (integer 1))))");
    assert_eq!(dump("x[?name = 1]"), "(step child::x (predicate (= (unary-lookup name) (integer 1))))");
    assert_eq!(dump("map{1:2}?1"), "(postfix (map (entry (integer 1) (integer 2))) (lookup 1))");
    // The longest match makes a:b one name, so the key has no ':' after it (XPath 3.1 section 3.11.1.1).
    assert_eq!(error("map{a:b}"), "XPST0003 1:8");
    assert_eq!(dump("map{a :b}"), "(map (entry (step child::a) (step child::b)))");
}

#[test]
fn parse_errors_with_positions() {
    assert_eq!(error("1 +"), "XPST0003 1:4");
    assert_eq!(error("(1"), "XPST0003 1:3");
    assert_eq!(error("1 2"), "XPST0003 1:3");
    assert_eq!(error("1 +\n  )"), "XPST0003 2:3");
    assert_eq!(error(""), "XPST0003 1:1");
}

#[test]
fn parse_deep_nesting_is_refused_not_crashed() {
    assert_eq!(&error(&("(".repeat(5000) + "1" + &")".repeat(5000)))[..8], "XPST0003");
    assert_eq!(&error(&("f(".repeat(5000) + "1" + &")".repeat(5000)))[..8], "XPST0003");
    assert_eq!(&error(&("[".repeat(5000) + "1" + &"]".repeat(5000)))[..8], "XPST0003");
    assert_eq!(&error(&("if (1) then 1 else ".repeat(5000) + "1"))[..8], "XPST0003");
    assert_eq!(&error(&("for $a in 1 return ".repeat(5000) + "1"))[..8], "XPST0003");
    assert_eq!(&error(&("(".repeat(MAX_NESTING) + "1" + &")".repeat(MAX_NESTING)))[..8], "XPST0003");
}

/// Every form of nesting, n levels deep.
pub(crate) fn nested_forms(n: usize) -> Vec<String> {
    vec![
        "(".repeat(n) + "1" + &")".repeat(n),
        "f(".repeat(n) + "1" + &")".repeat(n),
        "[".repeat(n) + "1" + &"]".repeat(n),
        "a".to_owned() + &"[a".repeat(n - 1) + &"]".repeat(n - 1),
        "map{1:".repeat(n) + "1" + &"}".repeat(n),
        "$f(".repeat(n) + "1" + &")".repeat(n),
        "function(){".repeat(n) + "1" + &"}".repeat(n),
        "if (1) then 1 else ".repeat(n - 1) + "1",
        "let $a := 1 return ".repeat(n - 1) + "1",
    ]
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn parse_nesting_at_the_limit_fits_in_half_a_megabyte() {
    // Up to the limit it is read, in every form, on a thread with half of the usual 1MB stack.
    for form in nested_forms(MAX_NESTING - 1) {
        let result = on_small_stack(512 * 1024, move || error(&form));
        assert_eq!(result.as_deref(), Some("ok"));
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn parse_operator_ladders_at_the_limit_fit_in_half_a_megabyte() {
    // A ladder of operators of rising precedence at every level of nesting: the operator climb keeps its own stack,
    // so it costs no more of the thread's stack than plain nesting does.
    let n = MAX_NESTING - 1;
    let ladder = "1 or 1 and 1 = 1 || 1 to 1 + 1 * 1 | 1 intersect (".repeat(n) + "1" + &")".repeat(n);
    let result = on_small_stack(512 * 1024, move || error(&ladder));
    assert_eq!(result.as_deref(), Some("ok"));
}

#[test]
fn parse_bindings_count_as_the_nesting_they_stand_for() {
    // "for $a in A, $b in B return R" is "for $a in A return for $b in B return R": each binding after the first is
    // one more level of nesting, so the tree its bindings make stays within the limit too.
    let clause = |keyword: &str, binding: &str, k: usize, body: &str| format!("{keyword} {}{binding} {body}", format!("{binding}, ").repeat(k - 1));
    assert_eq!(error(&clause("for", "$a in 1", MAX_NESTING - 1, "return 1")), "ok");
    assert_eq!(error(&clause("let", "$a := 1", MAX_NESTING - 1, "return $a")), "ok");
    assert_eq!(error(&clause("some", "$a in 1", MAX_NESTING - 1, "satisfies $a")), "ok");
    for refused in [clause("for", "$a in 1", MAX_NESTING, "return 1"), clause("every", "$a in 1", 100_000, "satisfies 1")] {
        let e = error(&refused);
        assert!(e.starts_with("XPST0003"), "{e}");
    }
    // At the limit, the tree a clause makes is as deep as its bindings: it frees and dumps without recursion.
    let tree = parse_xpath(&clause("for", "$a in 1", MAX_NESTING - 1, "return 1")).unwrap();
    assert!(dump_ast(&tree).starts_with("(for a (integer 1) (for a (integer 1) "));
}

#[test]
fn parse_long_chains_iterate() {
    let n = 100_000;
    let sum = parse_xpath(&("1".to_owned() + &"+1".repeat(n - 1))).unwrap();
    assert_eq!(sum.children.len(), n);
    let mixed = parse_xpath(&("1".to_owned() + &"+1-1".repeat(n / 2))).unwrap();
    assert_eq!(mixed.children.len(), n + 1);
    let union = parse_xpath(&("a".to_owned() + &"|a".repeat(n - 1))).unwrap();
    assert_eq!(union.children.len(), n);
    let sequence = parse_xpath(&("1".to_owned() + &",1".repeat(n - 1))).unwrap();
    assert_eq!(sequence.children.len(), n);
    let path = parse_xpath(&("a".to_owned() + &"/a".repeat(n - 1))).unwrap();
    assert_eq!(path.children.len(), n);
    let signs = parse_xpath(&("-".repeat(n) + "1")).unwrap();
    assert_eq!(dump_ast(&signs), "(plus (integer 1))");
    // "(additive (integer 1)" then " + (integer 1)" for each further term, then ")".
    assert_eq!(dump_ast(&sum).len(), 14 * n + 8);
}
