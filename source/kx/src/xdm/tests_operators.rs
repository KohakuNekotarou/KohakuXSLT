//! The operator tests (ported from the C++ test_operators, expectations unchanged).

use super::item::{Atomic, Item, QNameValue, string_value};
use super::operators::{ArithOp, CompareOp, arithmetic, general_compare_pair, negate, unary_plus, value_compare};
use super::types::Type;
use crate::collation::Collation;
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::core::integer::Integer;

fn show(a: Result<Atomic, XPathError>) -> String {
    match a {
        Ok(a) => format!("{} {}", a.ty().local_name(), string_value(&Item::Atomic(a)).unwrap_or_default()),
        Err(e) => e.code,
    }
}

/// "<type> <value>" of a op b, or the error's code.
fn a(op: ArithOp, x: &Atomic, y: &Atomic) -> String {
    show(arithmetic(op, x, y, 0))
}

/// "true", "false" or the error's code.
fn v(op: CompareOp, x: &Atomic, y: &Atomic) -> String {
    match value_compare(op, x, y, 0, &Collation::codepoint()) {
        Ok(r) => r.to_string(),
        Err(e) => e.code,
    }
}

fn g(op: CompareOp, x: &Atomic, y: &Atomic) -> String {
    match general_compare_pair(op, x, y, None, 0, &Collation::codepoint()) {
        Ok(r) => r.to_string(),
        Err(e) => e.code,
    }
}

fn i(lexical: &str) -> Atomic {
    Atomic::integer(Integer::parse(lexical).unwrap())
}

fn i_as(lexical: &str, ty: Type) -> Atomic {
    Atomic::from_integer(Integer::parse(lexical).unwrap(), ty)
}

fn dec(lexical: &str) -> Atomic {
    Atomic::decimal(Decimal::parse(lexical).unwrap())
}

fn d(v: f64) -> Atomic {
    Atomic::double(v)
}

fn f(v: f32) -> Atomic {
    Atomic::float(v)
}

fn s(v: &str) -> Atomic {
    Atomic::string(v)
}

fn s_as(v: &str, ty: Type) -> Atomic {
    Atomic::from_string(v, ty)
}

fn u(v: &str) -> Atomic {
    Atomic::from_string(v, Type::UntypedAtomic)
}

fn b(v: bool) -> Atomic {
    Atomic::boolean(v)
}

fn qname(prefix: &str, uri: &str, local: &str) -> Atomic {
    Atomic::qname(QNameValue { prefix: prefix.into(), uri: uri.into(), local: local.into() })
}

#[test]
fn arith_integer_and_promotion() {
    use ArithOp::*;
    assert_eq!(a(Add, &i("2"), &i("3")), "integer 5");
    assert_eq!(a(Divide, &i("7"), &i("2")), "decimal 3.5");
    assert_eq!(a(Divide, &i("10"), &i("4")), "decimal 2.5");
    assert_eq!(a(IntegerDivide, &i("7"), &i("2")), "integer 3");
    assert_eq!(a(IntegerDivide, &i("-7"), &i("2")), "integer -3");
    assert_eq!(a(Mod, &i("-7"), &i("2")), "integer -1");
    assert_eq!(a(Mod, &i("7"), &i("-2")), "integer 1");
    assert_eq!(a(Add, &i("9223372036854775807"), &i("1")), "integer 9223372036854775808");
    assert_eq!(a(Subtract, &i("0"), &i("-9223372036854775808")), "integer 9223372036854775808");
    assert_eq!(a(Multiply, &i("4294967296"), &i("4294967296")), "integer 18446744073709551616");
    assert_eq!(a(Add, &i("1"), &dec("0.5")), "decimal 1.5");
    assert_eq!(a(Add, &i("1"), &d(0.5)), "double 1.5");
    assert_eq!(a(Add, &f(1.5), &dec("0.25")), "float 1.75");
    assert_eq!(a(Add, &f(1.5), &d(0.25)), "double 1.75");
    assert_eq!(a(Add, &u("3"), &i("1")), "double 4");
    assert_eq!(a(Add, &i_as("1", Type::Byte), &i_as("1", Type::Byte)), "integer 2");
    assert_eq!(a(Multiply, &dec("0.1"), &i("3")), "decimal 0.3");
    assert_eq!(a(Multiply, &d(0.1), &i("3")), "double 0.30000000000000004");
    assert_eq!(a(Divide, &dec("1"), &dec("3")), format!("decimal 0.{}", "3".repeat(40)));
    assert_eq!(a(Mod, &d(7.5), &d(2.0)), "double 1.5");
    assert_eq!(a(Mod, &d(-7.5), &d(2.0)), "double -1.5");
    assert_eq!(a(IntegerDivide, &d(7.5), &d(2.0)), "integer 3");
    assert_eq!(a(IntegerDivide, &f(7.5), &f(2.0)), "integer 3");
    assert_eq!(a(IntegerDivide, &d(-7.5), &d(2.0)), "integer -3");
    assert_eq!(a(IntegerDivide, &d(1.0), &d(f64::INFINITY)), "integer 0");
    assert_eq!(a(IntegerDivide, &dec("10.5"), &i("3")), "integer 3");
    assert_eq!(a(Mod, &dec("10.5"), &i("3")), "decimal 1.5");
}

#[test]
fn arith_errors() {
    use ArithOp::*;
    assert_eq!(a(Divide, &i("1"), &i("0")), "FOAR0001");
    assert_eq!(a(IntegerDivide, &i("1"), &i("0")), "FOAR0001");
    assert_eq!(a(Mod, &i("1"), &i("0")), "FOAR0001");
    assert_eq!(a(Divide, &dec("1.5"), &dec("0.0")), "FOAR0001");
    assert_eq!(a(Divide, &d(1.0), &i("0")), "double INF");
    assert_eq!(a(Divide, &d(-1.0), &i("0")), "double -INF");
    assert_eq!(a(Divide, &d(0.0), &i("0")), "double NaN");
    assert_eq!(a(Mod, &d(1.0), &d(0.0)), "double NaN");
    assert_eq!(a(IntegerDivide, &d(1.0), &i("0")), "FOAR0001");
    assert_eq!(a(IntegerDivide, &d(f64::INFINITY), &i("1")), "FOAR0002");
    assert_eq!(a(IntegerDivide, &d(f64::NAN), &i("1")), "FOAR0002");
    assert_eq!(a(IntegerDivide, &d(1.0), &d(f64::NAN)), "FOAR0002");
    assert_eq!(a(IntegerDivide, &d(1e308), &d(1e-308)), "FOAR0002");
    assert_eq!(a(Add, &s("a"), &i("1")), "XPTY0004");
    assert_eq!(a(Add, &b(true), &i("1")), "XPTY0004");
    assert_eq!(a(Add, &u("a"), &i("1")), "FORG0001");
}

#[test]
fn arith_unary() {
    assert_eq!(show(negate(&i("0"))), "integer 0");
    assert_eq!(show(negate(&d(0.0))), "double -0");
    assert_eq!(show(negate(&i("-9223372036854775808"))), "integer 9223372036854775808");
    assert_eq!(show(negate(&i_as("5", Type::Byte))), "integer -5");
    assert_eq!(show(negate(&u("1"))), "double -1");
    assert_eq!(show(negate(&dec("2.5"))), "decimal -2.5");
    assert_eq!(show(negate(&f(1.5))), "float -1.5");
    assert_eq!(show(negate(&s("1"))), "XPTY0004");
    assert_eq!(show(unary_plus(&u("2"))), "double 2");
    assert_eq!(show(unary_plus(&i_as("5", Type::Byte))), "byte 5");
    assert_eq!(show(unary_plus(&b(true))), "XPTY0004");
}

#[test]
fn value_compare_rules() {
    use CompareOp::*;
    assert_eq!(v(Eq, &i("1"), &dec("1.0")), "true");
    assert_eq!(v(Eq, &i("1"), &d(1.0)), "true");
    assert_eq!(v(Eq, &dec("0.1"), &d(0.1)), "true"); // the decimal is promoted to double
    assert_eq!(v(Eq, &f(0.1), &d(0.1)), "false");
    assert_eq!(v(Eq, &dec("0.1"), &f(0.1)), "true");
    assert_eq!(v(Eq, &d(f64::NAN), &d(f64::NAN)), "false");
    assert_eq!(v(Ne, &d(f64::NAN), &d(f64::NAN)), "true");
    assert_eq!(v(Lt, &d(f64::NAN), &i("1")), "false");
    assert_eq!(v(Ge, &d(f64::NAN), &i("1")), "false");
    assert_eq!(v(Eq, &d(-0.0), &i("0")), "true");
    assert_eq!(v(Eq, &i("9007199254740993"), &d(9_007_199_254_740_992.0)), "true"); // integer -> double
    assert_eq!(v(Lt, &i(&format!("-1{}", "0".repeat(30))), &i("1")), "true");
    assert_eq!(v(Eq, &i_as("5", Type::Byte), &i("5")), "true");
    assert_eq!(v(Lt, &s("a"), &s("b")), "true");
    assert_eq!(v(Lt, &s("Z"), &s("a")), "true");
    assert_eq!(v(Lt, &s("\u{3042}"), &s("\u{3044}")), "true");
    assert_eq!(v(Lt, &s("z"), &s("\u{3042}")), "true");
    assert_eq!(v(Le, &s("abc"), &s("abc")), "true");
    assert_eq!(v(Ne, &s("abc"), &s("abc")), "false");
    assert_eq!(v(Eq, &s_as("a", Type::AnyUri), &s("a")), "true");
    assert_eq!(v(Eq, &u("a"), &s("a")), "true");
    assert_eq!(v(Eq, &u("10"), &i("10")), "XPTY0004"); // untypedAtomic is a string here
    assert_eq!(v(Lt, &b(false), &b(true)), "true");
    assert_eq!(v(Eq, &qname("p", "u", "l"), &qname("q", "u", "l")), "true");
    assert_eq!(v(Eq, &qname("p", "u", "l"), &qname("p", "v", "l")), "false");
    assert_eq!(v(Lt, &qname("", "", "a"), &qname("", "", "b")), "XPTY0004");
    assert_eq!(v(Eq, &i("1"), &s("1")), "XPTY0004");
    assert_eq!(v(Eq, &b(true), &i("1")), "XPTY0004");
}

#[test]
fn general_compare_pairs() {
    use CompareOp::*;
    assert_eq!(g(Eq, &u("1"), &i("1")), "true"); // as double
    assert_eq!(g(Eq, &u(" 1 "), &i("1")), "true");
    assert_eq!(g(Eq, &u("1.0"), &u("1")), "false"); // both untyped: as strings
    assert_eq!(g(Eq, &u("true"), &b(true)), "true"); // cast to the other's type
    assert_eq!(g(Eq, &u("x"), &i("1")), "FORG0001");
    assert_eq!(g(Lt, &u("2"), &d(10.0)), "true");
    assert_eq!(g(Lt, &s("2"), &u("10")), "false"); // as strings
    assert_eq!(g(Eq, &u("a"), &s_as("a", Type::Token)), "true"); // the primitive type: string
    assert_eq!(g(Eq, &i("2"), &dec("2.0")), "true");
}
