//! The Decimal tests (ported from the C++ test_decimal, expectations unchanged).

use super::decimal::Decimal;

fn p(lexical: &str) -> Decimal {
    Decimal::parse(lexical).unwrap_or_else(|| panic!("{lexical} does not parse"))
}

fn s(v: &Decimal) -> String {
    v.to_string()
}

fn parses(lexical: &str) -> bool {
    Decimal::parse(lexical).is_some()
}

fn div(a: &str, b: &str) -> String {
    Decimal::divide(&p(a), &p(b)).map_or_else(|| "zero".to_owned(), |q| q.to_string())
}

#[test]
fn decimal_parse_and_format() {
    assert_eq!(s(&p("1.")), "1");
    assert_eq!(s(&p(".5")), "0.5");
    assert_eq!(s(&p("+1.50")), "1.5");
    assert_eq!(s(&p("-0.0")), "0");
    assert_eq!(s(&p("00.100")), "0.1");
    assert_eq!(s(&p("-12.340")), "-12.34");
    assert_eq!(s(&p("-.001")), "-0.001");
    assert_eq!(s(&p("12345678901234567890.123")), "12345678901234567890.123");
    let fifty = "0.12345678901234567890123456789012345678901234567891";
    assert_eq!(s(&p(fifty)), fifty);
    assert_eq!(s(&p(&format!("{fifty}000"))), fifty); // trailing zeros are not part of the canonical form
    assert_eq!(p("1.50").scale(), 1);
    assert_eq!(p("1.50").mantissa().to_string(), "15");
    assert_eq!(p("100").scale(), 0);
    assert!(p("2.000").is_integer());
    assert!(!p("2.001").is_integer());
    assert!(!parses(""));
    assert!(!parses("."));
    assert!(!parses("+"));
    assert!(!parses("-."));
    assert!(!parses("1e3"));
    assert!(!parses("1.2.3"));
    assert!(!parses("INF"));
    assert!(!parses(" 1"));
    assert!(!parses("1,5"));
    assert!(!parses("\u{FF11}")); // full-width 1
}

#[test]
fn decimal_exact_arithmetic() {
    assert_eq!(s(&(&p("0.1") + &p("0.2"))), "0.3");
    assert_eq!(s(&(&p("1.1") * &p("1.1"))), "1.21");
    assert_eq!(s(&(&p("0.000000000000000000000000000001") + &p("1"))), "1.000000000000000000000000000001");
    assert_eq!(s(&(&p("1.50") - &p("0.5"))), "1");
    assert_eq!((&p("1.50") - &p("0.5")).scale(), 0);
    assert_eq!(s(&(&p("-0.1") - &p("0.2"))), "-0.3");
    assert_eq!(s(&-&p("2.5")), "-2.5");
    assert_eq!(s(&(&p("123456789012345678901234567890.5") * &p("2"))), "246913578024691357802469135781");
    assert!(p("0.10") == p("0.1"));
    assert!(p("-1.5") < p("-1.4"));
    assert!(p("0.0000000000000000000000000000000001") > p("0"));
    assert!(p("10") > p("9.99999999999999999999999"));
}

#[test]
fn decimal_division() {
    assert_eq!(div("1", "3"), format!("0.{}", "3".repeat(40)));
    assert_eq!(div("-2", "3"), format!("-0.{}", "6".repeat(40))); // truncated, not rounded
    assert_eq!(div("1", "8"), "0.125");
    assert_eq!(div("10", "4"), "2.5");
    assert_eq!(div("0", "7"), "0");
    assert_eq!(div("1", "0"), "zero");
    assert_eq!(div("1", "0.000"), "zero");
    assert_eq!(div("1", "7").len(), 42); // "0." and 40 significant digits
    assert_eq!(div("1.5", "0.03"), "50");
    // The two QT3 cases that need more than 18 digits (op-numeric-divideintg2args-2 and -4).
    let q = Decimal::divide(&p("830993497117024304"), &p("-999999999999999999")).unwrap();
    assert_eq!(s(&q.round_half_even(18)), "-0.830993497117024305");
    let q = Decimal::divide(&p("-999999999999999999"), &p("830993497117024304")).unwrap();
    assert_eq!(s(&q.round_half_even(18)), "-1.203378851301859738");
}

#[test]
fn decimal_mod_and_idiv() {
    assert_eq!(s(&Decimal::modulo(&p("10.5"), &p("3")).unwrap()), "1.5");
    assert_eq!(s(&Decimal::modulo(&p("-10.5"), &p("3")).unwrap()), "-1.5");
    assert_eq!(s(&Decimal::modulo(&p("10.5"), &p("-3")).unwrap()), "1.5");
    assert!(Decimal::modulo(&p("1"), &p("0")).is_none());
    assert_eq!(Decimal::integer_divide(&p("-10.5"), &p("3")).unwrap().to_string(), "-3");
    assert_eq!(Decimal::integer_divide(&p("10.5"), &p("0.5")).unwrap().to_string(), "21");
    assert!(Decimal::integer_divide(&p("1"), &p("0.0")).is_none());
}

#[test]
fn decimal_rounding() {
    assert_eq!(s(&p("2.5").round(0)), "3");
    assert_eq!(s(&p("-2.5").round(0)), "-2"); // a tie goes toward positive infinity
    assert_eq!(s(&p("-2.51").round(0)), "-3");
    assert_eq!(s(&p("2.4999").round(0)), "2");
    assert_eq!(s(&p("2.5").round_half_even(0)), "2");
    assert_eq!(s(&p("3.5").round_half_even(0)), "4");
    assert_eq!(s(&p("-2.5").round_half_even(0)), "-2");
    assert_eq!(s(&p("-3.5").round_half_even(0)), "-4");
    assert_eq!(s(&p("1234.5").round(-2)), "1200");
    assert_eq!(s(&p("1250").round(-2)), "1300");
    assert_eq!(s(&p("1250").round_half_even(-2)), "1200");
    assert_eq!(s(&p("600").round(-3)), "1000");
    assert_eq!(s(&p("600").round(-4)), "0");
    assert_eq!(s(&p("123.456").round(-1_000_000)), "0");
    assert_eq!(s(&p("123.456").round(i64::MIN)), "0");
    assert_eq!(s(&p("-123.456").round_half_even(i64::MIN)), "0");
    assert_eq!(s(&p("123.456").round(i64::MAX)), "123.456");
    assert_eq!(s(&p("0.004").round(-1)), "0");
    assert_eq!(s(&p("0.125").round_half_even(2)), "0.12");
    assert_eq!(s(&p("0.135").round_half_even(2)), "0.14");
    assert_eq!(s(&p("1.23").round(5)), "1.23");
    assert_eq!(s(&p("1.23").round(1_000_000)), "1.23");
    assert_eq!(s(&p("-1.5").floor()), "-2");
    assert_eq!(s(&p("-1.5").ceiling()), "-1");
    assert_eq!(s(&p("1.5").floor()), "1");
    assert_eq!(s(&p("1.5").ceiling()), "2");
    assert_eq!(s(&p("-2").floor()), "-2");
    assert_eq!(s(&p("-0.5").ceiling()), "0");
    assert_eq!(p("-7.9").to_integer().to_string(), "-7");
}

#[test]
fn decimal_double_conversions() {
    assert_eq!(s(&Decimal::from_f64(0.1).unwrap()), "0.1000000000000000055511151231257827021181583404541015625");
    assert!(Decimal::from_f64(f64::NAN).is_none());
    assert!(Decimal::from_f64(f64::INFINITY).is_none());
    assert_eq!(s(&Decimal::from_f64(-0.0).unwrap()), "0");
    assert_eq!(s(&Decimal::from_f64(1e20).unwrap()), "100000000000000000000");
    assert_eq!(s(&Decimal::from_f64(-2.5).unwrap()), "-2.5");
    let d = Decimal::from_f64(5e-324).unwrap();
    // The smallest subnormal is 2^-1074 = 5^1074 / 10^1074: "0." and exactly 1074 fractional digits.
    assert_eq!(s(&d).len(), 2 + 1074);
    assert_eq!(&s(&d)[..2 + 323 + 10], format!("0.{}4940656458", "0".repeat(323)));
    assert!(d.to_f64() == 5e-324);
    assert!(p("0.1").to_f64() == 0.1);
    assert!(p("123.456").to_f64() == 123.456);
    assert!(p(&format!("0.{}1", "0".repeat(399))).to_f64() == 0.0);
    assert!(p(&format!("-0.{}1", "0".repeat(399))).to_f64() == 0.0);
    assert!(p(&format!("-0.{}1", "0".repeat(399))).to_f64().is_sign_negative());
    assert!(p(&format!("1{}", "0".repeat(400))).to_f64() == f64::INFINITY);
    assert!(p("0.1").to_f32() == 0.1f32);
    assert!(p(&format!("1{}", "0".repeat(50))).to_f32() == f32::INFINITY);
}
