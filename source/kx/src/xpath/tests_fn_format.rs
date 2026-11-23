//! The formatting functions called from XPath (M2c): their arguments' conversion, empty values, the default
//! language and the static context. What they write is tested in format/ against the module itself.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::context::DecimalFormats;
use super::test_helpers::{EvalSetup, run, run_with};
use crate::format::number::DecimalFormat;

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

/// Each expression's value is the string expected.
fn check_strings(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), format!("string \"{expected}\""), "{expression}");
    }
}

/// For each picture, format-number of each value (XPath literals) joined by '|'.
fn check_pictures(values: &[&str], cases: &[(&str, &str)]) {
    for (picture, expected) in cases {
        let calls: Vec<String> = values.iter().map(|v| format!("format-number({v}, '{picture}')")).collect();
        let expression = format!("string-join(({}), '|')", calls.join(", "));
        assert_eq!(run(&expression), format!("string \"{expected}\""), "{picture}");
    }
}

#[test]
fn format_integer_calls() {
    check(&[
        ("format-integer((), 'Ww')", "string \"\""),
        ("format-integer(a, 'w')", "XPDY0002"),
        ("format-integer(1, 'b;o') instance of xs:string", "boolean true"),
        ("format-integer(17, \"Ww\") eq format-integer(17, \"Ww\", default-language())", "boolean true"),
        ("exists(format-integer#2)", "boolean true"),
        ("format-integer(123, '0000')", "string \"0123\""),
        ("format-integer('1', '0')", "XPTY0004"),
        ("format-integer(1, '0,')", "FODF1310"),
        ("format-integer(11, 'Ww', '@*!+%')", "string \"Eleven\""),
        ("format-integer(21, '1;o', 'en')", "string \"21st\""),
    ]);
}

#[test]
fn format_number_spec_examples() {
    // F&O 3.1 section 4.7.2, with the default decimal format.
    check_strings(&[
        ("format-number(12345.6, '#,###.00')", "12,345.60"),
        ("format-number(12345678.9, '9,999.99')", "12,345,678.90"),
        ("format-number(123.9, '9999')", "0124"),
        ("format-number(0.14, '01%')", "14%"),
        ("format-number(-6, '000')", "-006"),
    ]);
}

#[test]
fn format_number_qt3_values() {
    // fn/format-number.xml (the cases run in the default decimal format).
    check_strings(&[
        ("format-number(2392.14*36.58,'000,000.000000')", "087,504.481200"),
        ("format-number(12792.14*96.58,'##,###,000.000###')", "1,235,464.8812"),
        ("format-number(2792.14*(-36.58),'000,000.000###')", "-102,136.4812"),
        ("format-number(2392.14*(-36.58),'000,000.000###;###,###.000###')", "87,504.4812"),
        ("format-number(0.4857,'###.###%')", "48.57%"),
        ("format-number(0.4857,'###.###\u{2030}')", "485.7\u{2030}"),
        ("format-number(95.4857,'\u{A4}###.####')", "\u{A4}95.4857"),
        ("format-number(2.14*86.58,'PREFIX##00.000###SUFFIX')", "PREFIX185.2812SUFFIX"),
        ("format-number(2392.14*(-36.58),'000,000.000###;-###,###.000###')", "-87,504.4812"),
        ("format-number(987654321,'###,##0,00.00')", "9876,543,21.00"),
        ("format-number(239236.588,'00000.00')", "239236.59"),
        ("format-number(1 div 0e0,'###############################')", "Infinity"),
        ("format-number(-1 div 0e0,'###############################')", "-Infinity"),
        ("format-number(1E25,'#,######')", "10,000000,000000,000000,000000"),
        ("format-number((),'###.###')", "NaN"),
        (
            "format-number(000123456789012345678901234567890.123456789012345678900000, '##0.0####################################################')",
            "123456789012345678901234567890.1234567890123456789",
        ),
        ("format-number(1234567890.123456,'000.000')", "1234567890.123"),
        ("format-number(123456789.34, '#,###.##')", "123,456,789.34"),
        ("string-join((format-number(0, '#'), format-number(0.0, '#'), format-number(0.0e0, '#'), format-number(xs:float(0), '#')), '|')", "0|0|0|0"),
        ("format-number(12.34, '9,999.99')", "0,012.34"),
        ("format-number(12.34, '#,##9.99')", "12.34"),
        ("format-number(42, '001')", "042"),
        ("fn:format-number(12345.678, '9.')", "12346"),
        ("fn:format-number(12345.000, '99999.')", "12345"),
        ("fn:format-number(12345.678, '.9')", "12345.7"),
        ("fn:format-number(0.2, '.#')", ".2"),
        ("format-number(0 div xs:double('INF'), '#')", "0"),
        ("format-number(0 div xs:double('-INF'), '#')", "-0"),
        ("format-number(xs:double('0.9952832031249997'), '###,##0.00')", "1.00"),
        ("format-number(xs:decimal('123456789'), '#,#')", "1,2,3,4,5,6,7,8,9"),
        ("format-number(xs:double('123456789'), '#,#')", "1,2,3,4,5,6,7,8,9"),
        ("format-number(xs:decimal('123456789'), '#,##,00')", "1,23,45,67,89"),
        ("format-number(xs:decimal('123456789'), '##,##,00')", "1,23,45,67,89"),
        ("format-number(xs:double('123456789'), '#,##,##,00')", "1,23,45,67,89"),
        ("format-number(xs:decimal('123456789'), '###,##,00')", "12345,67,89"),
        ("format-number(xs:double('123456789'), '####,###,##,0')", "123,456,78,9"),
        ("format-number(xs:decimal('79228162514264337593543950335'), '0%')", "7922816251426433759354395033500%"),
        ("format-number(xs:decimal('1.10203040506070809'), '0.00000000000000000%')", "110.20304050607080900%"),
        ("format-number(xs:double('1e308'), '0%')", "Infinity%"),
        ("format-number(xs:double('-1e308'), '0%')", "-Infinity%"),
        ("format-number(xs:double('0.1'), '0.00')", "0.10"),
        ("format-number(xs:double('0'), '#.00')", ".00"),
        ("format-number(xs:double('0'), '#.##')", ".0"),
        ("format-number(xs:decimal('0'), '###,###.##')", ".0"),
        ("format-number(xs:decimal('0.1'), '###,###.##')", ".1"),
        ("format-number(number('abc'),'#############')", "NaN"),
        ("format-number(number('abc'),'PREFIX#SUFFIX')", "NaN"),
    ]);
    let (e25, e100) = (format!("1{}", "0".repeat(25)), format!("1{}", "0".repeat(100)));
    let third = format!("{}{}", "3".repeat(16), "0".repeat(84));
    check_strings(&[
        ("format-number(1E25,'#####################')", e25.as_str()),
        ("format-number(1E100,'#####################')", e100.as_str()),
        ("format-number(1E100 div 3,'#####################')", third.as_str()),
    ]);
    check(&[(
        "substring-after(format-number(xs:double('1.102030405060708090'), '0.00000000000000000\u{2030}'), \
          format-number(xs:double('1.102030405060708090') * 1000, '0.00000000000000000')) eq '\u{2030}'",
        "boolean true",
    )]);
}

#[test]
fn format_number_short_pictures() {
    // fn/format-number.xml numberformat201-230.
    check_pictures(
        &["0.2", "1.2"],
        &[
            ("#", "0|1"),
            ("0", "0|1"),
            (".#", ".2|1.2"),
            (".0", ".2|1.2"),
            ("#.#", ".2|1.2"),
            ("0.0", "0.2|1.2"),
            ("0.#", "0.2|1.2"),
            ("#.0", ".2|1.2"),
            ("#.", "0|1"),
            ("0.", "0|1"),
            ("this.#", "this.2|this1.2"),
            ("this.0", "this.2|this1.2"),
            ("#.suffix", "0suffix|1suffix"),
        ],
    );
    check_strings(&[
        ("fn:format-number(0.2, '000.0')", "000.2"),
        ("fn:format-number(0, '#.#')", ".0"),
        ("fn:format-number(0, '.#')", ".0"),
        ("fn:format-number(xs:integer(0), '###.###')", ".0"),
    ]);
}

#[test]
fn format_number_exponents() {
    // fn/format-number.xml numberformat101-146, 231-263, 301-304 and 321-327.
    check_pictures(
        &["0.2", "1.2"],
        &[
            ("#e0", "0.2e0|0.1e1"),
            ("0e0", "2e-1|1e0"),
            (".#e0", ".2e0|.1e1"),
            (".0e0", ".2e0|.1e1"),
            ("#.#e0", "0.2e0|0.1e1"),
            ("0.0e0", "2.0e-1|1.2e0"),
            ("0.#e0", "2e-1|1.2e0"),
            ("#.0e0", "0.2e0|0.1e1"),
            ("#.e0", "0.2e0|0.1e1"),
            ("0.e0", "2e-1|1e0"),
            ("this.#e0", "this.2e0|this.1e1"),
            ("this.0e0", "this.2e0|this.1e1"),
        ],
    );
    check_strings(&[
        ("format-number(12345.678, '9.9999e999')", "1.2346e004"),
        ("format-number(12345.678, '9.9999eDog')", "12345.6780eDog"),
        ("format-number(12345, '9.9999e99')", "1.2345e04"),
        ("format-number(5, '9.9999e99')", "5.0000e00"),
        ("format-number(.05, '9.9999e99')", "5.0000e-02"),
        ("format-number(123.45E7, '9.9999e99')", "1.2345e09"),
        ("fn:format-number(0.900001000020000345, '9.99999999999999999e99')", "9.00001000020000345e-01"),
        ("fn:format-number(123456789012345678, '9.99999999999999999e99')", "1.23456789012345678e17"),
        ("fn:format-number(12345.678, '999.99e99')", "123.46e02"),
        ("fn:format-number(12345.678, '#99.99e99')", "12.35e03"),
        ("fn:format-number(12345.678, '#.99e99')", "0.12e05"),
        ("fn:format-number(0045.234, '#.#e99')", "0.5e02"),
        ("fn:format-number(0.2, '.#e9')", ".2e0"),
        ("fn:format-number(0.2, '.999e9')", ".200e0"),
        ("fn:format-number(0.2, '#.e9')", "0.2e0"),
        ("fn:format-number(0.2, '9e9')", "2e-1"),
        ("fn:format-number(12345.678, '999.e99')", "123e02"),
        ("fn:format-number(12345.678, '999e9')", "123e2"),
        ("fn:format-number(-12345.678, '999.99e99')", "-123.46e02"),
        ("fn:format-number(0.00012345678, '9.99e99')", "1.23e-04"),
        ("fn:format-number(-0.00012345678, '9.99e99')", "-1.23e-04"),
        ("fn:format-number(12345.678, '9.9999e99end')", "1.2346e04end"),
        ("fn:format-number(12345.678, '9.9999e99e')", "1.2346e04e"),
        ("fn:format-number(12345.678, '9.9999e99dog')", "1.2346e04dog"),
        ("fn:format-number(12345.678, 'end9.9999e99end')", "end1.2346e04end"),
        ("fn:format-number(0.2, '000.0e0')", "200.0e-3"),
        ("fn:format-number(0.002, '.0e0')", ".2e-2"),
        ("fn:format-number(0.002, '.000e0')", ".200e-2"),
        ("fn:format-number(0.002, '#.###e0')", "0.2e-2"),
        ("fn:format-number(0.99999999, '.#e0')", "1.0e0"),
        ("fn:format-number(0.99999999, '.0e0')", "1.0e0"),
        ("fn:format-number(0.99999999, '#.#e0')", "1e0"),
        ("fn:format-number(0.99999999, '0.0e0')", "10.0e-1"),
        ("format-number(0.0e0, '0.0e0')", "0.0e0"),
        ("format-number(-0.0e0, '0.0e0')", "-0.0e0"),
        ("format-number(0.0e0, '0.0e01')", "0.0e00"),
        ("format-number(0, '0.0e01')", "0.0e00"),
        ("format-number(0, '0e01')", "0e00"),
        ("format-number(0, '#.#e9')", "0e0"),
        ("format-number(0.00000000, '#.0e9')", "0.0e0"),
    ]);
}

#[test]
fn format_number_grouping() {
    // fn/format-number.xml numberformat157, 158 and 310-320.
    check_pictures(
        &["642120"],
        &[
            ("####,##", "6421,20"),
            ("###,##", "6421,20"),
            ("##,##", "64,21,20"),
            ("#,##", "64,21,20"),
            ("0000,00", "6421,20"),
            ("000,00", "6421,20"),
            ("00,00", "64,21,20"),
            ("0,00", "64,21,20"),
            ("#,#,#", "6,4,2,1,2,0"),
            ("##,#,#", "6421,2,0"),
        ],
    );
    check_strings(&[
        ("format-number(2001, ',##0') || ' ~ ' || format-number(897,',##0') || ' ~ ' || format-number(3000000,',##0')", "2,001 ~ 897 ~ 3,000,000"),
        ("fn:format-number(12345.6789012345, '#.#,##,#')", "12345.6,78,9"),
        ("fn:format-number(12345.6789012345, '#.##,##,##')", "12345.67,89,01"),
    ]);
}

#[test]
fn format_number_errors() {
    check(&[
        ("format-number(12345.678, '9.9999E999')", "FODF1310"),
        ("format-number(931.4857,'000.##0')", "FODF1310"),
        ("format-number(12345.678, '#,.##')", "FODF1310"),
        ("format-number('abc','000.##0')", "XPTY0004"),
        ("format-number(931.45, 931.45)", "XPTY0004"),
        ("format-number(931.45, '000.##0', 'foo:bar')", "FODF1280"),
        ("format-number(12345.678, '9.9999E999', 'BadFormat')", "FODF1280"),
        ("format-number(0.4857,'###.###%', ())", "string \"48.57%\""),
        ("exists(format-number#3)", "boolean true"),
    ]);
}

#[test]
fn format_number_decimal_format_names() {
    // fn/format-number.xml numberformat19, 81-83 and 87-88: names resolved when the function is called.
    let comma = DecimalFormat { decimal_separator: ',', grouping_separator: '.', ..DecimalFormat::default() };
    let mut named = BTreeMap::new();
    named.insert(("http://a.ns/".to_owned(), "test".to_owned()), comma.clone());
    named.insert((String::new(), "two".to_owned()), comma);
    named.insert((String::new(), "one".to_owned()), DecimalFormat::default());
    let formats = DecimalFormats { unnamed: DecimalFormat { minus_sign: '_', ..DecimalFormat::default() }, named };
    let setup = EvalSetup {
        decimal_formats: Some(Arc::new(formats)),
        namespaces: vec![("b".to_owned(), "http://a.ns/".to_owned())],
        default_element_namespace: "http://a.ns/".to_owned(),
        ..EvalSetup::default()
    };
    for (expression, expected) in [
        ("format-number(12.34, '0.000,00', ' b:test ')", "string \"0.012,34\""),
        ("format-number(12.34, '0.000,00', 'Q{http://a.ns/}test ')", "string \"0.012,34\""),
        ("format-number(12.34, '0.000,00', if (current-date() gt xs:date('1900-01-01')) then 'two' else 'one')", "string \"0.012,34\""),
        ("format-number(12.34, '0.000,00', 'test')", "FODF1280"),
        ("format-number(12.34, '0.000,00', 'foo:bar')", "FODF1280"),
        ("format-number(12.34, '0.000,00', 'Q{http://a.ns/}')", "FODF1280"),
        ("format-number(12.34, '0.000,00', 'b:')", "FODF1280"),
        ("format-number(-26931.4, '###,###.###')", "string \"_26,931.4\""),
        ("format-number(-26931.4, '###,###.###', 'one')", "string \"-26,931.4\""),
        ("format-number(-1, '0', '')", "string \"_1\""),
        // "one" names a format, but ":one" is no lexical QName.
        ("format-number(12.34, '0.000,00', ':one')", "FODF1280"),
    ] {
        assert_eq!(run_with(expression, &setup), expected, "{expression}");
    }
}

#[test]
fn format_number_review_focus() {
    // Review Focus 2 and 3: a hundred thousand digits, in time proportional to them.
    let start = std::time::Instant::now();
    check_strings(&[
        ("format-number(xs:decimal(string-join((1, (1 to 99999)!'0'))), '0.0e0')", "1.0e99999"),
        ("format-number(xs:double('4.9e-324'), '0.0e0')", "5.0e-324"),
    ]);
    // A long string is described cut short: measure it in XPath.
    check(&[(
        "let $r := format-number(7, string-join((1 to 100000)!'0')) return (string-length($r), ends-with($r, '07'))",
        "integer 100000, boolean true",
    )]);
    assert!(start.elapsed() < std::time::Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn format_number_names_need_a_prefix_before_the_colon() {
    // ":foo" is not a lexical QName (no prefix is written without its colon).
    check(&[("format-number(1, '0', ':foo')", "FODF1280"), ("format-number(1, '0', 'foo:')", "FODF1280"), ("format-number(1, '0', 'a:b:c')", "FODF1280")]);
}

#[test]
fn format_date_calls() {
    check(&[
        ("empty(format-date((), '[Y]'))", "boolean true"),
        ("empty(format-time((), '[bla]'))", "boolean true"),
        ("format-date('abc', '[bla]', 'en', (), ())", "XPTY0004"),
        ("format-date(current-date(), '[bla]', 'en', (), 5)", "XPTY0004"),
        ("format-date(current-date(), '[bla]', 'en', (), ())", "FOFD1340"),
        ("format-date(current-date(), '[H]', 'en', (), ())", "FOFD1350"),
        ("format-time(current-time(), '[Y]', 'en', (), ())", "FOFD1350"),
        ("exists(format-dateTime#5)", "boolean true"),
        ("exists(format-time#2)", "boolean true"),
        ("matches(format-time(current-time(), \"[H01]:[m01]\"), \"[0-2][0-9]:[0-5][0-9]\")", "boolean true"),
        (
            "format-date(current-date(), \"[FNn] [D] [MNn] [Y]\") eq format-date(current-date(), \"[FNn] [D] [MNn] [Y]\", default-language(), (), ())",
            "boolean true",
        ),
        ("format-dateTime(xs:dateTime('2012-01-01T00:00:00Z'), '[Y]')", "string \"2012\""),
        ("format-time(xs:time('00:00:00Z'), '[H01]', 'en', (), ())", "string \"00\""),
        ("format-date(xs:date('2006-03-01'), '[M01]', 'en', 'Q{}ZODIAC', ())", "FOFD1340"),
        ("format-date(xs:date('2006-03-01'), '[M01]', 'en', 'ZODIAC', ())", "FOFD1340"),
        ("format-date(xs:date('2006-03-01'), '[M01]', 'en', ':w', ())", "FOFD1340"),
        ("format-date(xs:date('2006-03-01'), '[M01]', 'en', 'Q{}1', ())", "FOFD1340"),
        ("format-date(xs:date('2006-03-01'), '[M01]', 'en', 'nope:CB', ())", "FOFD1340"),
        ("format-date(xs:date('2006-03-01'), '[M01]', 'en', 'Q{http://calendar.example.com/non-existent-calendar}CB', ())", "string \"[Calendar: AD]03\""),
        ("format-date(xs:date('2006-03-01'), '[M01]', 'en', 'CB', ())", "string \"[Calendar: AD]03\""),
        ("format-date(xs:date('2004-01-01'), '[F01]', (), 'Q{}ISO', ())", "string \"04\""),
        ("format-date(xs:date('2004-01-01'), '[F01]', (), ' ISO ', ())", "string \"04\""),
        ("format-date(xs:date('2006-03-01'), '[MNn]', 'xib', (), ())", "string \"[Language: en]March\""),
    ]);
}

#[test]
fn format_date_loops() {
    // fn/format-date.xml format-date-005, -014 and -017; format-time.xml format-time-004; format-dateTime.xml
    // format-dateTime-012.
    // A long string is described cut short: look at its ends in XPath.
    check(&[
        (
            "let $r := string-join(for $i in 1 to 100 return format-date(xs:date('1950-01-01') + xs:yearMonthDuration('P1Y')*$i, '[YI]'), ' ') \
             return (starts-with($r, 'MCMLI MCMLII MCMLIII MCMLIV '), ends-with($r, ' MMXLVIII MMXLIX MML'))",
            "boolean true, boolean true",
        ),
        (
            "let $r := string-join(for $i in 1 to 60 return format-dateTime(xs:dateTime('2011-07-01T09:15:06.456') + xs:dayTimeDuration('PT61S')*$i, '[mA].[sa]'), ' ') \
             return (starts-with($r, 'P.g Q.h R.i '), contains($r, ' BG.ax 0.ay A.az '), contains($r, ' H.bg J.0 K.a '), ends-with($r, ' O.e P.f'))",
            "boolean true, boolean true, boolean true, boolean true",
        ),
    ]);
    check_strings(&[
        (
            "string-join(for $z in -4 to 4 return format-date(adjust-date-to-timezone(xs:date('1985-03-01Z'), $z*xs:dayTimeDuration('PT30M')), '[Z]'), ' ')",
            "-02:00 -01:30 -01:00 -00:30 +00:00 +00:30 +01:00 +01:30 +02:00",
        ),
        (
            "string-join(for $z in -12 to +12 return format-date(adjust-date-to-timezone(xs:date('1985-03-01Z'), $z*xs:dayTimeDuration('PT1H')), '[ZZ]'), ' ')",
            "Y X W V U T S R Q P O N Z A B C D E F G H I K L M",
        ),
        (
            "string-join(for $i in 1 to 24 return format-time(xs:time('09:15:06.456') + xs:dayTimeDuration('PT1H')*$i, '[h].[m]'), ' ')",
            "10.15 11.15 12.15 1.15 2.15 3.15 4.15 5.15 6.15 7.15 8.15 9.15 10.15 11.15 12.15 1.15 2.15 3.15 4.15 5.15 6.15 7.15 8.15 9.15",
        ),
    ]);
}
