//! fn:format-number's decimal formats and pictures (F&O 3.1 sections 4.7.1-4.7.5), against the module itself: the
//! specification's examples with the decimal formats 'ch' and 'fortran', the checks a decimal format must pass, and
//! values at the ends of their ranges. The W3C tests' values are run from XPath (xpath/tests_fn_format.rs).

use std::time::{Duration, Instant};

use super::number::{DecimalFormat, Numeric, format_number, parse_number_picture};
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;

fn with(format: &DecimalFormat, value: Numeric<'_>, picture: &str) -> String {
    match parse_number_picture(picture, format) {
        Ok(p) => format_number(value, &p, format),
        Err(_) => "FODF1310".into(),
    }
}

fn decimal(text: &str) -> Decimal {
    Decimal::parse(text).expect("a decimal")
}

fn d(value: f64, picture: &str) -> String {
    with(&DecimalFormat::default(), Numeric::Double(value), picture)
}

fn x(text: &str, picture: &str) -> String {
    let value = decimal(text);
    with(&DecimalFormat::default(), Numeric::Decimal(&value), picture)
}

#[test]
fn number_formats_of_the_examples() {
    // F&O 3.1 section 4.7.2: 'ch' groups with U+02B9 and separates decimals with U+00B7; 'fortran' writes E.
    let ch = DecimalFormat { grouping_separator: '\u{2B9}', decimal_separator: '\u{B7}', ..DecimalFormat::default() };
    let value = decimal("1234.5678");
    assert_eq!(with(&ch, Numeric::Decimal(&value), "#\u{2B9}##0\u{B7}00"), "1\u{2B9}234\u{B7}57");
    let fortran = DecimalFormat { exponent_separator: 'E', ..DecimalFormat::default() };
    for (value, picture, expected) in [("1234.5678", "00.000E0", "12.346E2"), ("0.234", "0.0E0", "2.3E-1"), ("0.234", "#.00E0", "0.23E0"), ("0.234", ".00E0", ".23E0")] {
        let v = decimal(value);
        assert_eq!(with(&fortran, Numeric::Decimal(&v), picture), expected, "{value} {picture}");
    }
    // The default format's exponent separator is e: E is a passive character between active ones.
    assert_eq!(x("12345.678", "9.9999E999"), "FODF1310");
}

#[test]
fn decimal_format_check() {
    assert_eq!(DecimalFormat::default().check(), Ok(()));
    let same = DecimalFormat { grouping_separator: '.', ..DecimalFormat::default() };
    assert!(same.check().is_err());
    assert!(DecimalFormat { zero_digit: 'a', ..DecimalFormat::default() }.check().is_err());
    assert!(DecimalFormat { zero_digit: '\u{661}', ..DecimalFormat::default() }.check().is_err());
    assert_eq!(DecimalFormat { zero_digit: '\u{660}', ..DecimalFormat::default() }.check(), Ok(()));
    assert!(DecimalFormat { digit: '5', ..DecimalFormat::default() }.check().is_err());
    assert!(DecimalFormat { percent: ';', ..DecimalFormat::default() }.check().is_err());
}

#[test]
fn number_zero_digit_families() {
    // fn/format-number.xml numberformat34, 71 and 123 (their environments' decimal formats).
    let arabic = DecimalFormat { digit: '!', zero_digit: '\u{660}', ..DecimalFormat::default() };
    let value = decimal("4030201.0506");
    assert_eq!(
        with(&arabic, Numeric::Decimal(&value), "#!!!,!!!,\u{660}\u{660}\u{660}.\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}0"),
        "#\u{664},\u{660}\u{663}\u{660},\u{662}\u{660}\u{661}.\u{660}\u{665}\u{660}\u{666}\u{660}\u{660}0"
    );
    let osmanya = DecimalFormat { zero_digit: '\u{104A0}', ..DecimalFormat::default() };
    let value = decimal("1234567890.123456");
    assert_eq!(
        with(&osmanya, Numeric::Decimal(&value), "##########\u{104A0}.\u{104A0}#####"),
        "\u{104A1}\u{104A2}\u{104A3}\u{104A4}\u{104A5}\u{104A6}\u{104A7}\u{104A8}\u{104A9}\u{104A0}.\u{104A1}\u{104A2}\u{104A3}\u{104A4}\u{104A5}\u{104A6}"
    );
    let one = decimal("1.0");
    assert_eq!(with(&osmanya, Numeric::Decimal(&one), "\u{104A0}.\u{104A0}e\u{104A0}"), "\u{104A1}.\u{104A0}e\u{104A0}");
}

#[test]
fn number_specials() {
    assert_eq!(d(f64::NAN, "PREFIX#SUFFIX"), "NaN");
    assert_eq!(d(f64::INFINITY, "PREFIX#SUFFIX"), "PREFIXInfinitySUFFIX");
    assert_eq!(d(f64::NEG_INFINITY, "PREFIX#SUFFIX"), "-PREFIXInfinitySUFFIX");
    assert_eq!(d(f64::NEG_INFINITY, "PREFIX#SUFFIX;prefix#suffix"), "prefixInfinitysuffix");
    assert_eq!(d(-0.0, "#"), "-0");
    assert_eq!(d(0.0, "#"), "0");
    let zero = Integer::from(0);
    assert_eq!(with(&DecimalFormat::default(), Numeric::Integer(&zero), "0;-0"), "0");
    let infinity = DecimalFormat { infinity: "off-the-scale".into(), nan: "non-numeric".into(), ..DecimalFormat::default() };
    assert_eq!(with(&infinity, Numeric::Double(f64::INFINITY), "#"), "off-the-scale");
    assert_eq!(with(&infinity, Numeric::Double(f64::NAN), "#"), "non-numeric");
    let minus = DecimalFormat { minus_sign: '_', ..DecimalFormat::default() };
    let value = decimal("-26931.4");
    assert_eq!(with(&minus, Numeric::Decimal(&value), "###,###.###"), "_26,931.4");
    assert_eq!(with(&minus, Numeric::Decimal(&value), "-###,###.###"), "_-26,931.4");
    assert_eq!(with(&minus, Numeric::Decimal(&value), "+###,###.###;-###,###.###"), "-26,931.4");
    assert_eq!(with(&minus, Numeric::Decimal(&value), "###,###.###;###,###.###"), "26,931.4");
    let float = Numeric::Float(0.1);
    assert_eq!(with(&DecimalFormat::default(), float, "0.000000000"), "0.100000000");
}

#[test]
fn number_review_focus() {
    assert_eq!(d(4.9e-324, "#.#####"), ".0");
    assert_eq!(d(4.9e-324, "0.0e0"), "5.0e-324");
    assert_eq!(d(-0.0, "0.0e0"), "-0.0e0");
    assert_eq!(d(1e308, "0%"), "Infinity%");
    assert_eq!(with(&DecimalFormat::default(), Numeric::Float(1e38), "0%"), "Infinity%");
    let start = Instant::now();
    let huge = decimal(&format!("1{}", "0".repeat(99_999)));
    assert_eq!(with(&DecimalFormat::default(), Numeric::Decimal(&huge), "0.0e0"), "1.0e99999");
    let seven = Integer::from(7);
    let padded = with(&DecimalFormat::default(), Numeric::Integer(&seven), &"0".repeat(100_000));
    assert_eq!((padded.len(), padded.ends_with("07")), (100_000, true));
    let long_fraction = decimal(&format!("0.{}1", "0".repeat(99_998)));
    assert_eq!(with(&DecimalFormat::default(), Numeric::Decimal(&long_fraction), "0.0e0"), "1.0e-99999");
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn number_picture_errors() {
    for picture in [
        "9.99e99e99",
        "9.9999e999%",
        "9.9999e,",
        ".e99",
        "#,.##",
        "#.,##",
        "#,",
        "#,,###",
        "#.#,,#",
        "000.##0",
        ";",
        ";;",
        "%%",
        "%\u{2030}",
        "e",
        "0e0e0",
        ".",
        ",",
        "0,",
        "0.0.0",
        "#;#;#",
        "0x0",
        "fred.ginger",
        "#;",
    ] {
        assert_eq!(x("12345.678", picture), "FODF1310", "{picture:?}");
    }
    // An exponent separator with no active character after it is passive: here a suffix.
    assert_eq!(x("12345.678", "0e"), "12346e");
}
