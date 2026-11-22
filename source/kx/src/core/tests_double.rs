//! The double and float tests (ported from the C++ test_double, expectations unchanged).

use super::double::{format_double, format_float, parse_double, parse_float};

/// "ok <value>" or "no".
fn d(lexical: &str) -> String {
    parse_double(lexical).map_or_else(|| "no".to_owned(), |v| format!("ok {}", format_double(v)))
}

fn f(lexical: &str) -> String {
    parse_float(lexical).map_or_else(|| "no".to_owned(), |v| format!("ok {}", format_float(v)))
}

#[test]
fn double_canonical_form() {
    assert_eq!(format_double(1e6), "1.0E6");
    assert_eq!(format_double(-1e6), "-1.0E6");
    assert_eq!(format_double(999_999.0), "999999");
    assert_eq!(format_double(123_456.7), "123456.7");
    assert_eq!(format_double(1_234_567.0), "1.234567E6");
    assert_eq!(format_double(0.000001), "0.000001"); // the shortest digits decide (qt3 OrderByClause)
    assert_eq!(format_double(-0.000001), "-0.000001");
    assert_eq!(format_double(1e-7), "1.0E-7");
    assert_eq!(format_double(0.000_000_999_9), "9.999E-7");
    assert_eq!(format_double(0.1), "0.1");
    assert_eq!(format_double(1.0 / 3.0), "0.3333333333333333");
    assert_eq!(format_double(100.0), "100");
    assert_eq!(format_double(-1.5), "-1.5");
    assert_eq!(format_double(-0.0), "-0");
    assert_eq!(format_double(0.0), "0");
    assert_eq!(format_double(f64::INFINITY), "INF");
    assert_eq!(format_double(f64::NEG_INFINITY), "-INF");
    assert_eq!(format_double(f64::NAN), "NaN");
    assert_eq!(format_double(1.5e300), "1.5E300");
    assert_eq!(format_double(12_345_678_901.0), "1.2345678901E10");
    assert_eq!(format_double(2e-6), "0.000002");
    assert_eq!(format_double(5e-324), "5.0E-324");
    assert_eq!(format_double(999_999.999_999_999_9), "999999.9999999999");
    assert_eq!(format_double(0.00012345), "0.00012345");
}

#[test]
fn float_canonical_form() {
    assert_eq!(format_float(0.1), "0.1");
    assert_eq!(format_float(1e6), "1.0E6");
    assert_eq!(format_float(16_777_216.0), "1.6777216E7");
    assert_eq!(format_float(3.402_823_5e38), "3.4028235E38");
    assert_eq!(format_float(1.0 / 3.0), "0.33333334");
    assert_eq!(format_float(0.000001), "0.000001");
    assert_eq!(format_float(-0.0), "-0");
    assert_eq!(format_float(f32::INFINITY), "INF");
}

#[test]
fn double_parse() {
    assert_eq!(d("INF"), "ok INF");
    assert_eq!(d("+INF"), "ok INF"); // XSD 1.1
    assert_eq!(d("-INF"), "ok -INF");
    assert_eq!(d("NaN"), "ok NaN");
    assert_eq!(d("1e3"), "ok 1000");
    assert_eq!(d("1E+3"), "ok 1000");
    assert_eq!(d("1."), "ok 1");
    assert_eq!(d(".5"), "ok 0.5");
    assert_eq!(d("+1.5"), "ok 1.5");
    assert_eq!(d("0001.5e-0001"), "ok 0.15");
    assert_eq!(d("-0"), "ok -0");
    assert_eq!(d("1e400"), "ok INF");
    assert_eq!(d("-1e400"), "ok -INF");
    assert_eq!(d("1e-400"), "ok 0");
    assert_eq!(d("-1e-400"), "ok -0");
    for bad in [
        "inf", "Infinity", "+NaN", "-NaN", "nan", "1e", "1e+", "e3", "", "+", "-", ".", "1.2.3", "0x10", " 1", "1 ", "\u{FF11}", "--1", "1d", "NaN1", "INF0", "1,5",
    ] {
        assert_eq!(d(bad), "no", "{bad}");
    }
}

#[test]
fn float_parse() {
    assert_eq!(f("3.4028235E38"), "ok 3.4028235E38");
    assert_eq!(f("1e39"), "ok INF");
    assert_eq!(f("-1e39"), "ok -INF");
    assert_eq!(f("1e-50"), "ok 0");
    assert_eq!(f("0.1"), "ok 0.1");
    assert_eq!(f("+INF"), "ok INF");
    assert_eq!(f("1e"), "no");
}
