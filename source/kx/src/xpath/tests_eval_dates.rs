//! The date, time and duration types (M2a): their lexical forms and canonical forms (XSD 1.1 Part 2 sections
//! 3.3.6-3.3.14, 3.4.26-3.4.28; F&O 3.1 section 9.2), casts among them, comparison, arithmetic and functions. The
//! examples are the specifications'.

use super::test_helpers::run;

#[test]
fn datetime_lexical_round_trips() {
    assert_eq!(run("xs:dateTime('1999-05-31T13:20:00-05:00')"), "dateTime 1999-05-31T13:20:00-05:00");
    assert_eq!(run("xs:dateTime('1999-05-31T05:00:00')"), "dateTime 1999-05-31T05:00:00");
    assert_eq!(run("xs:dateTime('1999-12-31T24:00:00')"), "dateTime 2000-01-01T00:00:00");
    assert_eq!(run("xs:dateTime('2000-02-28T24:00:00Z')"), "dateTime 2000-02-29T00:00:00Z");
    assert_eq!(run("xs:time('24:00:00')"), "time 00:00:00");
    assert_eq!(run("xs:time('24:00:00.000')"), "time 00:00:00");
    assert_eq!(run("xs:dateTime('2001-01-01T00:00:00.50+00:00')"), "dateTime 2001-01-01T00:00:00.5Z");
    assert_eq!(run("xs:time('12:00:00.000')"), "time 12:00:00");
    assert_eq!(run("xs:time('13:20:05.0001-14:00')"), "time 13:20:05.0001-14:00");
    assert_eq!(run("xs:date('2005-02-28+08:00')"), "date 2005-02-28+08:00");
    assert_eq!(run("xs:date('2000-02-29')"), "date 2000-02-29");
    assert_eq!(run("xs:date('0000-01-01')"), "date 0000-01-01");
    assert_eq!(run("xs:date('-0001-12-31')"), "date -0001-12-31");
    assert_eq!(run("xs:date(' 2001-01-01 ')"), "date 2001-01-01");
    assert_eq!(run("xs:gYear('12345')"), "gYear 12345");
    assert_eq!(run("xs:gYear('-0045Z')"), "gYear -0045Z");
    assert_eq!(run("xs:gYearMonth('1999-05Z')"), "gYearMonth 1999-05Z");
    assert_eq!(run("xs:gMonthDay('--02-29')"), "gMonthDay --02-29");
    assert_eq!(run("xs:gDay('---31')"), "gDay ---31");
    assert_eq!(run("xs:gMonth('--12-14:00')"), "gMonth --12-14:00");
    assert_eq!(run("xs:dateTimeStamp('2001-01-01T00:00:00+01:00')"), "dateTimeStamp 2001-01-01T00:00:00+01:00");
    assert_eq!(run("string(xs:dateTime('2001-01-01T00:00:00-00:00'))"), "string \"2001-01-01T00:00:00Z\"");
}

#[test]
fn datetime_lexical_refused() {
    for text in [
        "xs:date('2001-02-29')",
        "xs:date('1900-02-29')",
        "xs:date('2001-04-31')",
        "xs:time('24:00:01')",
        "xs:time('24:00:00.1')",
        "xs:time('12:60:00')",
        "xs:dateTime('2001-01-01T00:00:00+14:01')",
        "xs:dateTime('2001-01-01T00:00:00+1:00')",
        "xs:dateTime('2001-01-01 00:00:00')",
        "xs:gMonthDay('--02-30')",
        "xs:gYear('01234')",
        "xs:gYear('123')",
        "xs:date('2001-1-01')",
        "xs:date('2001-01-01T00:00:00')",
        "xs:dateTimeStamp('2001-01-01T00:00:00')",
        "xs:gDay('--31')",
        "xs:gMonth('--13')",
        "xs:time('1:00:00')",
    ] {
        assert_eq!(run(text), "FORG0001", "{text}");
    }
}

#[test]
fn duration_lexical() {
    assert_eq!(run("xs:duration('-P1Y2M3DT4H5M6.70S')"), "duration -P1Y2M3DT4H5M6.7S");
    assert_eq!(run("xs:duration('P0Y')"), "duration PT0S");
    assert_eq!(run("xs:duration('P1Y')"), "duration P1Y");
    assert_eq!(run("xs:duration('PT1.5S')"), "duration PT1.5S");
    assert_eq!(run("xs:duration('P1DT0S')"), "duration P1D");
    assert_eq!(run("xs:yearMonthDuration('P0Y')"), "yearMonthDuration P0M");
    assert_eq!(run("xs:yearMonthDuration('P14M')"), "yearMonthDuration P1Y2M");
    assert_eq!(run("xs:yearMonthDuration('-P12M')"), "yearMonthDuration -P1Y");
    assert_eq!(run("xs:dayTimeDuration('-PT0S')"), "dayTimeDuration PT0S");
    assert_eq!(run("xs:dayTimeDuration('PT36H')"), "dayTimeDuration P1DT12H");
    assert_eq!(run("xs:dayTimeDuration('PT90M')"), "dayTimeDuration PT1H30M");
    assert_eq!(run("xs:dayTimeDuration('PT0.010S')"), "dayTimeDuration PT0.01S");
    for text in [
        "xs:duration('P')",
        "xs:duration('PT')",
        "xs:duration('P1Y2M3DT')",
        "xs:duration('P-1Y')",
        "xs:duration('P1.5Y')",
        "xs:duration('PT1.S')",
        "xs:duration('P1M2Y')",
        "xs:duration('1Y')",
        "xs:duration('P1YT')",
        "xs:yearMonthDuration('P1D')",
        "xs:yearMonthDuration('PT1H')",
        "xs:dayTimeDuration('P1Y')",
        "xs:dayTimeDuration('P1M')",
    ] {
        assert_eq!(run(text), "FORG0001", "{text}");
    }
}

#[test]
fn datetime_values_and_keys() {
    assert_eq!(run("boolean(xs:date('2001-01-01'))"), "FORG0006");
    assert_eq!(run("boolean(xs:dayTimeDuration('PT1H'))"), "FORG0006");
    assert_eq!(run("string(xs:dayTimeDuration('P1D'))"), "string \"P1D\"");
    assert_eq!(run("xs:dayTimeDuration('PT1H') instance of xs:duration"), "boolean true");
    assert_eq!(run("xs:yearMonthDuration('P1Y') instance of xs:dayTimeDuration"), "boolean false");
    assert_eq!(run("xs:date('2001-01-01') instance of xs:dateTime"), "boolean false");
    assert_eq!(run("xs:dateTime('2001-01-01T00:00:00Z') instance of xs:dateTimeStamp"), "boolean false");
    assert_eq!(run("xs:dateTimeStamp('2001-01-01T00:00:00Z') instance of xs:dateTime"), "boolean true");
    assert_eq!(run("map:size(map{xs:date('2001-01-01'): 1, xs:date('2001-01-01Z'): 2})"), "integer 2");
    assert_eq!(run("map{xs:dateTime('2001-01-01T00:00:00Z'): 1, xs:dateTime('2001-01-01T01:00:00+01:00'): 2}"), "XQDY0137");
    assert_eq!(run("map{xs:dateTime('2001-01-01T00:00:00'): 1, xs:dateTimeStamp('2001-01-01T00:00:00Z'): 2}?(xs:dateTime('2001-01-01T00:00:00'))"), "integer 1");
    assert_eq!(run("map{xs:dayTimeDuration('PT1H'): 1, xs:dayTimeDuration('PT60M'): 2}"), "XQDY0137");
    assert_eq!(run("map{xs:yearMonthDuration('P0M'): 1, xs:dayTimeDuration('PT0S'): 2}"), "XQDY0137");
    assert_eq!(run("map:size(map{xs:date('2001-01-01'): 1, xs:gYear('2001'): 2})"), "integer 2");
    assert_eq!(run("map:size(map{xs:time('12:00:00'): 1, xs:time('13:00:00+01:00'): 2})"), "integer 2");
}

#[test]
fn datetime_limits() {
    // A year past what the processor holds is an overflow; a year or a fraction as long as the input still costs no
    // more than its length.
    assert_eq!(run("xs:gYear('99999999999999999999')"), "FODT0001");
    assert_eq!(run(&format!("xs:gYear('1{}')", "0".repeat(100_000))), "FODT0001");
    assert_eq!(run(&format!("xs:date('1{}-01-01')", "0".repeat(100_000))), "FODT0001");
    assert_eq!(run(&format!("string-length(string(xs:dayTimeDuration('PT0.{}1S')))", "0".repeat(100_000))), "integer 100006");
    assert_eq!(run(&format!("string-length(string(xs:time('12:00:00.{}1')))", "0".repeat(100_000))), "integer 100010");
    assert_eq!(run("xs:yearMonthDuration('P99999999999999999999Y')"), "FODT0002");
    assert_eq!(run("xs:dayTimeDuration('P99999999999999999999D')"), "dayTimeDuration P99999999999999999999D");
}
