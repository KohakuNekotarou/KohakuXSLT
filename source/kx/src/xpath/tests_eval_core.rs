//! The evaluator's tests of the core expressions (ported from the C++ test_eval_core, expectations unchanged).

use super::parser::MAX_NESTING;
use super::test_helpers::{EvalSetup, error_at, run, run_on, run_with};
use super::context::Limits;
use crate::host::run_with_stack;

#[test]
fn eval_literals() {
    assert_eq!(run("42"), "integer 42");
    assert_eq!(run("4.20"), "decimal 4.2");
    assert_eq!(run("1e3"), "double 1000");
    assert_eq!(run("'it''s'"), "string \"it's\"");
    assert_eq!(run("\"a\"\"b\""), "string \"a\"b\"");
    assert_eq!(run("()"), "()");
    assert_eq!(run("(1, (), (2, 3))"), "integer 1, integer 2, integer 3");
}

#[test]
fn eval_arithmetic() {
    assert_eq!(run("1 + 2 * 3"), "integer 7");
    assert_eq!(run("7 div 2"), "decimal 3.5");
    assert_eq!(run("-(3)"), "integer -3");
    assert_eq!(run("1 - - 1"), "integer 2");
    assert_eq!(run("() + 1"), "()");
    assert_eq!(run("1 * ()"), "()");
    assert_eq!(run("-()"), "()");
    assert_eq!(run("(1, 2) + 1"), "XPTY0004");
    assert_eq!(run("'a' + 1"), "XPTY0004");
    assert_eq!(run("1 div 0"), "FOAR0001");
    assert_eq!(run("10 idiv 3 mod 2"), "integer 1");
    assert_eq!(run("1.5 + 1e0"), "double 2.5");
}

#[test]
fn eval_comparisons() {
    assert_eq!(run("1 = (2, 1)"), "boolean true");
    assert_eq!(run("(1, 2) != (1, 2)"), "boolean true");
    assert_eq!(run("() = ()"), "boolean false");
    assert_eq!(run("1 eq 1.0"), "boolean true");
    assert_eq!(run("() eq 1"), "()");
    assert_eq!(run("(1, 2) eq 1"), "XPTY0004");
    assert_eq!(run("'a' < 'b'"), "boolean true");
    assert_eq!(run("1 = 'a'"), "XPTY0004");
    assert_eq!(run("2 >= 1 and 1 le 1"), "boolean true");
}

#[test]
fn eval_logic_and_conditionals() {
    assert_eq!(run("1 and 0"), "boolean false");
    assert_eq!(run("() or 'x'"), "boolean true");
    assert_eq!(run("if (()) then 1 else 2"), "integer 2");
    assert_eq!(run("if ('a') then 1 else 2"), "integer 1");
    assert_eq!(run("(1, 2) or 1"), "FORG0006");
    // Left to right, and no further than the answer needs.
    assert_eq!(run("1 = 1 or 1 div 0"), "boolean true");
    assert_eq!(run("1 = 2 and 1 div 0"), "boolean false");
}

#[test]
fn eval_bindings() {
    assert_eq!(run("for $x in (1, 2, 3) return $x * $x"), "integer 1, integer 4, integer 9");
    assert_eq!(run("for $x in (1, 2), $y in (10, 20) return $x + $y"), "integer 11, integer 21, integer 12, integer 22");
    assert_eq!(run("let $a := 2, $b := $a + 1 return $b"), "integer 3");
    assert_eq!(run("let $x := 1 return let $x := $x + 1 return $x"), "integer 2");
    assert_eq!(run("some $x in (1, 2) satisfies $x = 2"), "boolean true");
    assert_eq!(run("every $x in (1, 2) satisfies $x = 2"), "boolean false");
    assert_eq!(run("every $x in () satisfies $x = 1"), "boolean true");
    assert_eq!(run("some $x in (1, 2), $y in (2, 3) satisfies $x = $y"), "boolean true");
    assert_eq!(run("for $x in () return $x"), "()");
}

#[test]
fn eval_range_concat_map_filter() {
    assert_eq!(run("1 to 3"), "integer 1, integer 2, integer 3");
    assert_eq!(run("3 to 1"), "()");
    assert_eq!(run("() to 3"), "()");
    assert_eq!(run("2 to 2"), "integer 2");
    assert_eq!(run("1.5 to 3"), "XPTY0004");
    assert_eq!(run("'a' || 1 || ()"), "string \"a1\"");
    assert_eq!(run("(1, 2) || 'a'"), "XPTY0004");
    assert_eq!(run("(1, 2, 3) ! (. * 2)"), "integer 2, integer 4, integer 6");
    assert_eq!(run("(5, 6, 7)[2]"), "integer 6");
    assert_eq!(run("(5, 6, 7)[. > 5]"), "integer 6, integer 7");
    assert_eq!(run("(1 to 10)[. mod 2 = 0][2]"), "integer 4");
    assert_eq!(run("(1, 2)[1.5]"), "()");
    assert_eq!(run("(1, 2)[2.0]"), "integer 2");
    assert_eq!(run("(1, 2, 3)[(1, 2)]"), "FORG0006");
}

#[test]
fn eval_static_errors() {
    assert_eq!(run("$undeclared"), "XPST0008");
    assert_eq!(run("for $x in 1 return $y"), "XPST0008");
    assert_eq!(run("$p:v"), "XPST0081");
    assert_eq!(run("$Q{http://www.w3.org/2000/xmlns/}a"), "XQST0070");
    // Maps, arrays and function items came in M1d (tests_eval_maps, tests_eval_functions); fn:transform, the last
    // function of the specifications to be built, is disabled where no host runs transformations.
    assert_eq!(run("fn:transform(map{})"), "FOXT0004");
    // An operator's error is placed at the operator.
    assert_eq!(error_at("1 +\n (2 div 0)"), "FOAR0001 at 2:5");
    assert_eq!(error_at("1 + $nope"), "XPST0008 at 1:5");
}

#[test]
fn eval_no_focus() {
    assert_eq!(run("."), "XPDY0002");
    assert_eq!(run_on("<r/>", "."), "document");
    assert_eq!(run("(1, 2) ! ."), "integer 1, integer 2");
}

#[test]
fn eval_limits() {
    let length = EvalSetup { limits: Limits { max_sequence_length: 1000, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("1 to 2000", &length), "KXLM0001");
    assert_eq!(run_with("for $i in 1 to 100 return 1 to 100", &length), "KXLM0001");
    let time = EvalSetup { limits: Limits { time_limit_ms: 50, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("for $a in 1 to 3000, $b in 1 to 3000 return ()", &time), "KXLM0002");
    let cancelled = EvalSetup { cancelled: true, ..EvalSetup::default() };
    assert_eq!(run_with("1 to 10", &cancelled), "KXLM0002");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn eval_deep_nesting() {
    // At the parser's nesting limit, evaluated on half of the usual 1MB stack.
    let n = MAX_NESTING - 1;
    let forms = [
        ("if (0) then 0 else ".repeat(n - 1) + "1", "integer 1".to_owned()),
        ("let $a := 1 return ".repeat(n - 1) + "$a", "integer 1".to_owned()),
        ("1 + (".repeat(n - 1) + "1" + &")".repeat(n - 1), format!("integer {n}")),
        ("(1, ".repeat(n - 1) + "1" + &")".repeat(n - 1) + "[1]", "integer 1".to_owned()),
    ];
    for (form, expected) in forms {
        let result = run_with_stack(512 * 1024, || run(&form));
        assert_eq!(result.as_deref(), Ok(expected.as_str()));
    }
}

/// XPath 3.1 section 3.7.2: "=" with a range for an operand is the general comparison's own answer, and the range is
/// not made for an integer (the idiom $c = (32 to 55295), which a made range turns into the length of the range).
#[test]
fn a_general_comparison_with_a_range() {
    for (expression, expected) in [
        ("5 = (1 to 10)", "boolean true"),
        ("0 = (1 to 10)", "boolean false"),
        ("11 = 1 to 10", "boolean false"),
        ("(0, 11, 7) = (1 to 10)", "boolean true"),
        ("(1 to 10) = 7", "boolean true"),
        ("(1 to 10) = (11, 12)", "boolean false"),
        ("7.0 = (1 to 10)", "boolean true"),
        ("7.5 = (1 to 10)", "boolean false"),
        ("7e0 = (1 to 10)", "boolean true"),
        ("xs:untypedAtomic('7') = (1 to 10)", "boolean true"),
        ("xs:untypedAtomic('x') = (1 to 10)", "FORG0001"),
        ("'a' = (1 to 10)", "XPTY0004"),
        ("() = (1 to 10)", "boolean false"),
        ("5 = (10 to 1)", "boolean false"),
        ("'a' = (10 to 1)", "boolean false"),
        ("5 = (1 to ())", "boolean false"),
        ("5 = (1 to 'x')", "XPTY0004"),
        ("5 != (1 to 10)", "boolean true"),
        ("xs:byte(5) = (1 to 10)", "boolean true"),
        // A range that is too long to make is not made.
        ("4000000000 = (1 to 5000000000)", "boolean true"),
        ("(1 to 5000000000) = -1", "boolean false"),
        ("count((1 to 3000)[. = (65536 to 1114111) or . = (1 to 55295)])", "integer 3000"),
    ] {
        assert_eq!(run(expression), expected, "{expression}");
    }
}
