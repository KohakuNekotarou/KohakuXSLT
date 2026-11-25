//! The math functions (F&O 3.1 section 4.8). The expectations are the specification's examples and qt3tests'
//! (math/*.xml); an example the specification calls approximate is compared within 1e-15.

use super::fn_math::{exp10, pown};
use super::test_helpers::run;
use crate::core::integer::Integer;

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

fn near(cases: &[&str]) {
    for expression in cases {
        assert_eq!(run(expression), "boolean true", "{expression}");
    }
}

const NAN: &str = "double NaN";
const INF: &str = "double INF";
const NEG_INF: &str = "double -INF";

#[test]
fn math_pi_exp_log() {
    check(&[
        ("math:pi()", "double 3.141592653589793"),
        ("2*math:pi()", "double 6.283185307179586"),
        ("math:exp(())", "()"),
        ("math:exp(0)", "double 1"),
        ("math:exp(2)", "double 7.38905609893065"),
        ("math:exp(-1)", "double 0.36787944117144233"),
        ("math:exp(math:pi())", "double 23.140692632779267"),
        ("math:exp(xs:double('NaN'))", NAN),
        ("math:exp(xs:double('INF'))", INF),
        ("math:exp(xs:double('-INF'))", "double 0"),
        ("math:exp10(())", "()"),
        ("math:exp10(0)", "double 1"),
        ("math:exp10(1)", "double 10"),
        ("math:exp10(0.5)", "double 3.1622776601683795"),
        ("math:exp10(-1)", "double 0.1"),
        ("math:exp10(xs:double('NaN'))", NAN),
        ("math:exp10(xs:double('INF'))", INF),
        ("math:exp10(xs:double('-INF'))", "double 0"),
        ("math:log(())", "()"),
        ("math:log(0)", NEG_INF),
        ("math:log(1.0e-3)", "double -6.907755278982137"),
        ("math:log(2)", "double 0.6931471805599453"),
        ("math:log(-1)", NAN),
        ("math:log(xs:double('NaN'))", NAN),
        ("math:log(xs:double('INF'))", INF),
        ("math:log(xs:double('-INF'))", NAN),
        ("math:log10(())", "()"),
        ("math:log10(0)", NEG_INF),
        ("math:log10(1.0e3)", "double 3"),
        ("math:log10(1.0e-3)", "double -3"),
        ("math:log10(2)", "double 0.3010299956639812"),
        ("math:log10(-1)", NAN),
        ("math:log10(xs:double('INF'))", INF),
        ("math:log10(xs:double('-INF'))", NAN),
    ]);
    near(&["abs(math:exp(1) - 2.7182818284590456e0) lt 1e-15", "abs(math:log(math:exp(1)) - 1) lt 1e-15"]);
}

#[test]
fn math_pow() {
    check(&[
        ("math:pow((), 93.7)", "()"),
        ("math:pow(2, 3)", "double 8"),
        ("math:pow(-2, 3)", "double -8"),
        ("math:pow(2, -3)", "double 0.125"),
        ("math:pow(-2, -3)", "double -0.125"),
        ("math:pow(2, 0)", "double 1"),
        ("math:pow(0, 0)", "double 1"),
        ("math:pow(xs:double('INF'), 0)", "double 1"),
        ("math:pow(xs:double('NaN'), 0)", "double 1"),
        ("math:pow(-math:pi(), 0)", "double 1"),
        ("math:pow(0e0, 3)", "double 0"),
        ("math:pow(0e0, 4)", "double 0"),
        ("math:pow(-0e0, 3)", "double -0"),
        ("math:pow(0, 4)", "double 0"),
        ("math:pow(0e0, -3)", INF),
        ("math:pow(0e0, -4)", INF),
        ("math:pow(-0e0, -3)", NEG_INF),
        ("math:pow(0, -4)", INF),
        ("math:pow(16, 0.5e0)", "double 4"),
        ("math:pow(16, 0.25e0)", "double 2"),
        ("math:pow(0e0, -3.0e0)", INF),
        ("math:pow(-0e0, -3.0e0)", NEG_INF),
        ("math:pow(0e0, -3.1e0)", INF),
        ("math:pow(-0e0, -3.1e0)", INF),
        ("math:pow(0e0, 3.0e0)", "double 0"),
        ("math:pow(-0e0, 3.0e0)", "double -0"),
        ("math:pow(0e0, 3.1e0)", "double 0"),
        ("math:pow(-0e0, 3.1e0)", "double 0"),
        ("math:pow(-1, xs:double('INF'))", "double 1"),
        ("math:pow(-1, xs:double('-INF'))", "double 1"),
        ("math:pow(1, xs:double('INF'))", "double 1"),
        ("math:pow(1, xs:double('-INF'))", "double 1"),
        ("math:pow(1, xs:double('NaN'))", "double 1"),
        ("math:pow(-2.5e0, 2.0e0)", "double 6.25"),
        ("math:pow(-2.5e0, 2.00000001e0)", NAN),
    ]);
}

#[test]
fn math_pow_large_integers() {
    check(&[
        ("math:pow(-1, 9007199254740993)", "double -1"),
        ("math:pow(-1, 9007199254740992)", "double 1"),
        ("math:pow(2, 100000000000000000000)", INF),
        ("math:pow(-2, 100000000000000000001)", NEG_INF),
        ("math:pow(0.5, 100000000000000000000)", "double 0"),
        ("math:pow(-0.5, 100000000000000000001)", "double -0"),
        ("math:pow(-0e0, -100000000000000000001)", NEG_INF),
        ("math:pow(-0e0, -100000000000000000000)", INF),
        ("math:pow(xs:double('NaN'), 100000000000000000000)", NAN),
        ("math:pow(2, xs:untypedAtomic('3'))", "double 8"),
        ("math:pow(2, '3')", "XPTY0004"),
    ]);
    let big = Integer::parse("100000000000000000001").unwrap();
    assert_eq!(pown(-1.0, &big), -1.0);
    assert_eq!(pown(2.0, &Integer::from(10)), 1024.0);
    assert!(pown(f64::NAN, &Integer::from(0)) == 1.0);
}

#[test]
fn math_exp10_exact() {
    check(&[
        ("math:exp10(308)", "double 1.0E308"),
        ("math:exp10(308) eq xs:double('1e308')", "boolean true"),
        ("math:exp10(-307) eq xs:double('1e-307')", "boolean true"),
        ("math:exp10(22) eq 1e22", "boolean true"),
        ("math:exp10(400)", INF),
        ("math:exp10(-400)", "double 0"),
    ]);
    assert_eq!(exp10(23.0), 1e23);
    assert_eq!(exp10(-5.0), 1e-5);
}

#[test]
fn math_roots_and_trigonometry() {
    check(&[
        ("math:sqrt(())", "()"),
        ("math:sqrt(0.0e0)", "double 0"),
        ("math:sqrt(-0.0e0)", "double -0"),
        ("math:sqrt(1.0e6)", "double 1000"),
        ("math:sqrt(2.0e0)", "double 1.4142135623730951"),
        ("math:sqrt(-2.0e0)", NAN),
        ("math:sqrt(xs:double('NaN'))", NAN),
        ("math:sqrt(xs:double('INF'))", INF),
        ("math:sqrt(xs:double('-INF'))", NAN),
        ("math:sin(())", "()"),
        ("math:sin(0)", "double 0"),
        ("math:sin(-0.0e0)", "double -0"),
        ("math:sin(xs:double('NaN'))", NAN),
        ("math:sin(xs:double('INF'))", NAN),
        ("math:sin(xs:double('-INF'))", NAN),
        ("math:cos(())", "()"),
        ("math:cos(0)", "double 1"),
        ("math:cos(-0.0e0)", "double 1"),
        ("math:cos(xs:double('NaN'))", NAN),
        ("math:cos(xs:double('INF'))", NAN),
        ("math:tan(())", "()"),
        ("math:tan(0)", "double 0"),
        ("math:tan(-0.0e0)", "double -0"),
        ("math:tan(xs:double('INF'))", NAN),
        ("math:asin(())", "()"),
        ("math:asin(0)", "double 0"),
        ("math:asin(-0.0e0)", "double -0"),
        ("math:asin(2.0e0)", NAN),
        ("math:asin(xs:double('INF'))", NAN),
        ("math:acos(())", "()"),
        ("math:acos(1.0e0)", "double 0"),
        ("math:acos(2.0e0)", NAN),
        ("math:acos(xs:double('NaN'))", NAN),
        ("math:atan(())", "()"),
        ("math:atan(0)", "double 0"),
        ("math:atan(-0.0e0)", "double -0"),
        ("math:atan(xs:double('NaN'))", NAN),
        ("math:atan2(+0.0e0, 0.0e0)", "double 0"),
        ("math:atan2(-0.0e0, 0.0e0)", "double -0"),
        ("math:atan2(+0.0e0, -0.0e0)", "double 3.141592653589793"),
        ("math:atan2(-0.0e0, -0.0e0)", "double -3.141592653589793"),
        ("math:atan2(-1, 0.0e0)", "double -1.5707963267948966"),
        ("math:atan2(+1, 0.0e0)", "double 1.5707963267948966"),
        ("math:atan2(-0.0e0, -1)", "double -3.141592653589793"),
        ("math:atan2(+0.0e0, -1)", "double 3.141592653589793"),
        ("math:atan2(-0.0e0, +1)", "double -0"),
        ("math:atan2(+0.0e0, +1)", "double 0"),
        ("math:atan2(xs:double('NaN'), 1)", NAN),
        ("math:atan2((), 1)", "XPTY0004"),
        ("exists(math:sin#1)", "boolean true"),
    ]);
    near(&[
        "abs(math:sin(math:pi() div 2) - 1) lt 1e-15",
        "abs(math:sin(-math:pi() div 2) + 1) lt 1e-15",
        "abs(math:sin(math:pi())) lt 1e-15",
        "abs(math:cos(math:pi() div 2)) lt 1e-15",
        "abs(math:cos(math:pi()) + 1) lt 1e-15",
        "abs(math:tan(math:pi() div 4) - 1) lt 1e-15",
        "abs(1 div math:tan(math:pi() div 2)) lt 1e-15",
        "abs(math:asin(1.0e0) - 1.5707963267948966e0) lt 1e-15",
        "abs(math:acos(0) - 1.5707963267948966e0) lt 1e-15",
        "abs(math:acos(-1.0e0) - 3.141592653589793e0) lt 1e-15",
        "abs(math:atan(1.0e0) - 0.7853981633974483e0) lt 1e-15",
        "abs(math:atan(xs:double('INF')) - 1.5707963267948966e0) lt 1e-15",
    ]);
}
