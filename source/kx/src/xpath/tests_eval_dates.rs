//! The date, time and duration types (M2a): their lexical forms and canonical forms (XSD 1.1 Part 2 sections
//! 3.3.6-3.3.14, 3.4.26-3.4.28; F&O 3.1 section 9.2), casts among them, comparison, arithmetic and functions. The
//! examples are the specifications'.

use super::test_helpers::{EvalSetup, run, run_with};

/// The value of expression with the implicit timezone -05:00, as the specifications' examples assume.
fn at_minus_five(expression: &str) -> String {
    run_with(expression, &EvalSetup { implicit_timezone: -300, ..EvalSetup::default() })
}

#[test]
fn datetime_comparisons() {
    // F&O 3.1 sections 8.2 and 9.4, implicit timezone -05:00.
    for (expression, expected) in [
        ("xs:dateTime('2002-04-02T12:00:00-01:00') eq xs:dateTime('2002-04-02T17:00:00+04:00')", true),
        ("xs:dateTime('2002-04-02T12:00:00') eq xs:dateTime('2002-04-02T23:00:00+06:00')", true),
        ("xs:dateTime('2002-04-02T12:00:00') eq xs:dateTime('2002-04-02T17:00:00')", false),
        ("xs:dateTime('2002-04-02T12:00:00') eq xs:dateTime('2002-04-02T12:00:00')", true),
        ("xs:dateTime('2002-04-02T23:00:00-04:00') eq xs:dateTime('2002-04-03T02:00:00-01:00')", true),
        ("xs:dateTime('1999-12-31T24:00:00') eq xs:dateTime('2000-01-01T00:00:00')", true),
        ("xs:dateTime('2005-04-04T24:00:00') eq xs:dateTime('2005-04-04T00:00:00')", false),
        ("xs:dateTime('2004-12-25T12:00:00') lt xs:dateTime('2004-12-25T12:00:01Z')", false),
        ("xs:dateTimeStamp('2001-01-01T00:00:00Z') eq xs:dateTime('2000-12-31T19:00:00')", true),
        ("xs:date('2004-12-25Z') eq xs:date('2004-12-25+07:00')", false),
        ("xs:date('2004-12-25-12:00') eq xs:date('2004-12-26+12:00')", true),
        ("xs:date('2004-12-25Z') lt xs:date('2004-12-25-05:00')", true),
        ("xs:time('08:00:00+09:00') eq xs:time('17:00:00-06:00')", false),
        ("xs:time('21:30:00+10:30') eq xs:time('06:00:00-05:00')", true),
        ("xs:time('24:00:00+01:00') eq xs:time('00:00:00+01:00')", true),
        ("xs:time('12:00:00') lt xs:time('23:00:00+06:00')", false),
        ("xs:gYearMonth('1986-02') eq xs:gYearMonth('1986-03')", false),
        ("xs:gYearMonth('1978-03') eq xs:gYearMonth('1986-03Z')", false),
        ("xs:gYear('2005-12:00') eq xs:gYear('2005+12:00')", false),
        ("xs:gYear('1976-05:00') eq xs:gYear('1976')", true),
        ("xs:gMonthDay('--12-25-14:00') eq xs:gMonthDay('--12-26+10:00')", true),
        ("xs:gDay('---12-05:00') ne xs:gDay('---12')", false),
        ("xs:gMonth('--12-14:00') eq xs:gMonth('--12+10:00')", false),
        ("xs:yearMonthDuration('P1Y') eq xs:yearMonthDuration('P12M')", true),
        ("xs:dayTimeDuration('PT24H') eq xs:dayTimeDuration('P1D')", true),
        ("xs:duration('P1Y') eq xs:duration('P365D')", false),
        ("xs:yearMonthDuration('P0Y') eq xs:dayTimeDuration('PT0S')", true),
        ("xs:duration('P1Y') eq xs:yearMonthDuration('P12M')", true),
        ("xs:yearMonthDuration('P1Y') lt xs:yearMonthDuration('P13M')", true),
        ("xs:dayTimeDuration('PT1S') gt xs:dayTimeDuration('PT0.999S')", true),
        ("xs:untypedAtomic('2001-01-01') = xs:date('2001-01-01')", true),
        ("deep-equal(xs:date('2001-01-01'), xs:date('2001-01-01Z'))", false),
        ("deep-equal(xs:date('2001-01-01'), xs:date('2001-01-01-05:00'))", true),
    ] {
        assert_eq!(at_minus_five(expression), format!("boolean {expected}"), "{expression}");
    }
    for expression in [
        "xs:duration('P1Y') lt xs:duration('P2Y')",
        "xs:yearMonthDuration('P1Y') lt xs:dayTimeDuration('P1D')",
        "xs:gDay('---01') lt xs:gDay('---02')",
        "xs:gYear('2001') gt xs:gYear('2000')",
        "xs:date('2001-01-01') eq xs:dateTime('2001-01-01T00:00:00')",
        "xs:date('2001-01-01') = '2001-01-01'",
        "xs:dayTimeDuration('PT1H') eq 3600",
    ] {
        assert_eq!(at_minus_five(expression), "XPTY0004", "{expression}");
    }
    assert_eq!(at_minus_five("count(distinct-values((xs:time('12:00:00Z'), xs:time('13:00:00+01:00'))))"), "integer 1");
    assert_eq!(at_minus_five("count(distinct-values((xs:time('07:00:00'), xs:time('12:00:00Z'))))"), "integer 1");
    assert_eq!(at_minus_five("count(distinct-values((xs:yearMonthDuration('P0Y'), xs:dayTimeDuration('P0D'))))"), "integer 1");
    assert_eq!(at_minus_five("index-of((xs:date('2001-01-01Z'), xs:date('2001-01-02')), xs:date('2001-01-01-00:00'))"), "integer 1");
    assert_eq!(at_minus_five("sort((xs:time('12:00:00Z'), xs:time('06:00:00')))"), "time 06:00:00, time 12:00:00Z");
}

#[test]
fn datetime_arithmetic() {
    // F&O 3.1 sections 8.4 and 9.7, implicit timezone -05:00.
    for (expression, expected) in [
        ("xs:yearMonthDuration('P2Y11M') * 2.3", "yearMonthDuration P6Y9M"),
        ("2.3 * xs:yearMonthDuration('P2Y11M')", "yearMonthDuration P6Y9M"),
        ("xs:yearMonthDuration('P2Y11M') div 1.5", "yearMonthDuration P1Y11M"),
        ("xs:yearMonthDuration('P3Y4M') div xs:yearMonthDuration('-P1Y4M')", "decimal -2.5"),
        ("xs:yearMonthDuration('P2Y11M') + xs:yearMonthDuration('P3Y3M')", "yearMonthDuration P6Y2M"),
        ("xs:yearMonthDuration('P2Y11M') - xs:yearMonthDuration('P3Y3M')", "yearMonthDuration -P4M"),
        ("xs:dayTimeDuration('PT2H10M') * 2.1", "dayTimeDuration PT4H33M"),
        ("xs:dayTimeDuration('PT2H10M') * xs:double('2.1')", "dayTimeDuration PT4H33M"),
        ("xs:dayTimeDuration('P1DT2H30M10.5S') div 1.5", "dayTimeDuration PT17H40M7S"),
        ("round-half-to-even(xs:dayTimeDuration('P2DT53M11S') div xs:dayTimeDuration('P1DT10H'), 4)", "decimal 1.4378"),
        ("xs:dayTimeDuration('P2DT53M11S') div xs:dayTimeDuration('PT1S')", "decimal 175991"),
        ("xs:dayTimeDuration('P2DT12H5M') + xs:dayTimeDuration('P5DT12H')", "dayTimeDuration P8DT5M"),
        ("xs:dayTimeDuration('P2DT12H') - xs:dayTimeDuration('P1DT10H30M')", "dayTimeDuration P1DT1H30M"),
        ("xs:yearMonthDuration('P1Y') * 0", "yearMonthDuration P0M"),
        ("xs:dayTimeDuration('P1D') div xs:double('INF')", "dayTimeDuration PT0S"),
        ("xs:dateTime('2000-10-30T06:12:00') - xs:dateTime('1999-11-28T09:00:00Z')", "dayTimeDuration P337DT2H12M"),
        ("xs:date('2000-10-30') - xs:date('1999-11-28')", "dayTimeDuration P337D"),
        ("xs:time('11:12:00Z') - xs:time('04:00:00')", "dayTimeDuration PT2H12M"),
        ("xs:time('11:00:00-05:00') - xs:time('21:30:00+05:30')", "dayTimeDuration PT0S"),
        ("xs:time('17:00:00-06:00') - xs:time('08:00:00+09:00')", "dayTimeDuration P1D"),
        ("xs:time('24:00:00') - xs:time('23:59:59')", "dayTimeDuration -PT23H59M59S"),
        ("xs:dateTime('2000-10-30T11:12:00') + xs:yearMonthDuration('P1Y2M')", "dateTime 2001-12-30T11:12:00"),
        ("xs:dateTime('2000-10-30T11:12:00') + xs:dayTimeDuration('P3DT1H15M')", "dateTime 2000-11-02T12:27:00"),
        ("xs:dateTime('2000-10-30T11:12:00') - xs:yearMonthDuration('P1Y2M')", "dateTime 1999-08-30T11:12:00"),
        ("xs:dateTime('2000-10-30T11:12:00') - xs:dayTimeDuration('P3DT1H15M')", "dateTime 2000-10-27T09:57:00"),
        ("xs:yearMonthDuration('P1Y2M') + xs:dateTime('2000-10-30T11:12:00')", "dateTime 2001-12-30T11:12:00"),
        ("xs:dateTime('2000-01-12T12:13:14Z') + xs:dayTimeDuration('P5DT7H10M3.3S') + xs:yearMonthDuration('P1Y3M')", "dateTime 2001-04-17T19:23:17.3Z"),
        ("xs:date('2000-10-30') + xs:yearMonthDuration('P1Y2M')", "date 2001-12-30"),
        ("xs:date('2004-10-30Z') + xs:dayTimeDuration('P2DT2H30M0S')", "date 2004-11-01Z"),
        ("xs:date('2000-10-30') - xs:yearMonthDuration('P1Y2M')", "date 1999-08-30"),
        ("xs:date('2000-02-29Z') - xs:yearMonthDuration('P1Y')", "date 1999-02-28Z"),
        ("xs:date('2000-10-31-05:00') - xs:yearMonthDuration('P1Y1M')", "date 1999-09-30-05:00"),
        ("xs:date('2000-10-30') - xs:dayTimeDuration('P3DT1H15M')", "date 2000-10-26"),
        ("xs:date('2000-01-12') + xs:dayTimeDuration('PT33H')", "date 2000-01-13"),
        ("xs:date('2000-01-31') + xs:yearMonthDuration('P1M')", "date 2000-02-29"),
        ("xs:date('2000-02-29') + xs:yearMonthDuration('P1Y')", "date 2001-02-28"),
        ("xs:date('1999-12-31') + xs:yearMonthDuration('P1M')", "date 2000-01-31"),
        ("xs:time('11:12:00') + xs:dayTimeDuration('P3DT1H15M')", "time 12:27:00"),
        ("xs:time('23:12:00+03:00') + xs:dayTimeDuration('P1DT3H15M')", "time 02:27:00+03:00"),
        ("xs:time('11:12:00') - xs:dayTimeDuration('P3DT1H15M')", "time 09:57:00"),
        ("xs:time('08:20:00-05:00') - xs:dayTimeDuration('P23DT10H10M')", "time 22:10:00-05:00"),
        ("sum((xs:yearMonthDuration('P1Y'), xs:yearMonthDuration('P2M')))", "yearMonthDuration P1Y2M"),
        ("sum((xs:dayTimeDuration('P1D'), xs:dayTimeDuration('PT1H')))", "dayTimeDuration P1DT1H"),
        ("avg((xs:dayTimeDuration('PT1H'), xs:dayTimeDuration('PT2H')))", "dayTimeDuration PT1H30M"),
        ("avg((xs:yearMonthDuration('P20Y'), xs:yearMonthDuration('P10M')))", "yearMonthDuration P10Y5M"),
        ("avg((xs:dayTimeDuration('P1DT2H'), xs:dayTimeDuration('PT22H'), xs:dayTimeDuration('P1D')))", "dayTimeDuration P1D"),
        ("max((xs:date('2001-01-01'), xs:date('2002-01-01')))", "date 2002-01-01"),
        ("min((xs:time('12:00:00Z'), xs:time('06:00:00')))", "time 06:00:00"),
        ("max((xs:yearMonthDuration('P1Y'), xs:yearMonthDuration('P13M')))", "yearMonthDuration P1Y1M"),
    ] {
        assert_eq!(at_minus_five(expression), expected, "{expression}");
    }
    for (expression, code) in [
        ("xs:dayTimeDuration('PT1S') * xs:double('INF')", "FODT0002"),
        ("xs:yearMonthDuration('P1Y') * xs:double('-INF')", "FODT0002"),
        ("xs:yearMonthDuration('P1Y') * xs:double('NaN')", "FOCA0005"),
        ("xs:dayTimeDuration('P1D') div xs:double('NaN')", "FOCA0005"),
        ("xs:yearMonthDuration('P3Y36M') div 0", "FODT0002"),
        ("xs:dayTimeDuration('P3D') div xs:double('-0')", "FODT0002"),
        ("xs:dayTimeDuration('PT1S') div xs:dayTimeDuration('PT0S')", "FOAR0001"),
        ("xs:yearMonthDuration('P2Y') div xs:yearMonthDuration('P0Y')", "FOAR0001"),
        ("xs:duration('P1Y') + xs:duration('P1Y')", "XPTY0004"),
        ("xs:duration('P1Y') * 2", "XPTY0004"),
        ("xs:yearMonthDuration('P1Y') + xs:dayTimeDuration('PT1H')", "XPTY0004"),
        ("xs:yearMonthDuration('P1Y') div xs:dayTimeDuration('PT1H')", "XPTY0004"),
        ("xs:date('2001-01-01') + xs:date('2001-01-01')", "XPTY0004"),
        ("xs:date('2001-01-01') - xs:dateTime('2001-01-01T00:00:00')", "XPTY0004"),
        ("xs:time('12:00:00') + xs:yearMonthDuration('P1Y')", "XPTY0004"),
        ("xs:dayTimeDuration('PT1H') - xs:time('12:00:00')", "XPTY0004"),
        ("xs:gYear('2001') + xs:yearMonthDuration('P1Y')", "XPTY0004"),
        ("sum((xs:yearMonthDuration('P1Y'), xs:dayTimeDuration('PT1H')))", "FORG0006"),
        ("sum((1, xs:dayTimeDuration('PT1H')))", "FORG0006"),
        ("max(xs:duration('P1Y1M1D'))", "FORG0006"),
        ("max((xs:yearMonthDuration('P1Y'), xs:dayTimeDuration('PT1H')))", "FORG0006"),
        ("min(xs:gYear('2001'))", "FORG0006"),
        ("max((xs:date('2001-01-01'), xs:dateTime('2001-01-01T00:00:00')))", "FORG0006"),
        // Overflow (Review Focus 4).
        ("xs:yearMonthDuration('P768614336404564650Y') * 2", "FODT0002"),
        ("avg((xs:yearMonthDuration('P768614336404564650Y'), xs:yearMonthDuration('P1Y')))", "FODT0002"),
        ("xs:date('25252734927766554-07-27') + xs:dayTimeDuration('P1D')", "FODT0001"),
        ("xs:dateTime('25252734927766554-07-27T00:00:00') + xs:yearMonthDuration('P1M')", "FODT0001"),
    ] {
        assert_eq!(at_minus_five(expression), code, "{expression}");
    }
    // The specification's example with the implicit timezone +05:00.
    let plus_five = EvalSetup { implicit_timezone: 300, ..EvalSetup::default() };
    assert_eq!(run_with("xs:date('2000-10-30') - xs:date('1999-11-28Z')", &plus_five), "dayTimeDuration P336DT19H");
}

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
fn datetime_casts() {
    // F&O 3.1 sections 19.1.3 and 19.1.4.
    assert_eq!(run("xs:date(xs:dateTime('2002-01-03T14:04:00-05:00'))"), "date 2002-01-03-05:00");
    assert_eq!(run("xs:time(xs:dateTime('2002-01-03T14:04:00-05:00'))"), "time 14:04:00-05:00");
    assert_eq!(run("xs:time(xs:dateTime('2002-01-03T14:04:05.25'))"), "time 14:04:05.25");
    assert_eq!(run("xs:gYear(xs:date('2002-01-03'))"), "gYear 2002");
    assert_eq!(run("xs:gYearMonth(xs:dateTime('-0045-07-31T23:59:59+14:00'))"), "gYearMonth -0045-07+14:00");
    assert_eq!(run("xs:gDay(xs:date('2001-01-07'))"), "gDay ---07");
    assert_eq!(run("xs:gMonth(xs:date('2001-02-28Z'))"), "gMonth --02Z");
    assert_eq!(run("xs:gMonthDay(xs:dateTime('2001-03-07T00:00:00Z'))"), "gMonthDay --03-07Z");
    assert_eq!(run("xs:gMonthDay(xs:date('2000-02-29'))"), "gMonthDay --02-29");
    assert_eq!(run("xs:dateTime(xs:date('2002-01-03Z'))"), "dateTime 2002-01-03T00:00:00Z");
    assert_eq!(run("xs:date(xs:date('2002-01-03'))"), "date 2002-01-03");
    assert_eq!(run("xs:time(xs:date('2002-01-03'))"), "XPTY0004");
    assert_eq!(run("xs:date(xs:time('12:00:00'))"), "XPTY0004");
    assert_eq!(run("xs:date(xs:gYear('2002'))"), "XPTY0004");
    assert_eq!(run("xs:gYear(xs:gYearMonth('2002-01'))"), "XPTY0004");
    assert_eq!(run("xs:yearMonthDuration(xs:duration('P1Y2M3DT4H'))"), "yearMonthDuration P1Y2M");
    assert_eq!(run("xs:dayTimeDuration(xs:duration('P1Y2M3DT4H'))"), "dayTimeDuration P3DT4H");
    assert_eq!(run("xs:dayTimeDuration(xs:yearMonthDuration('P1Y'))"), "dayTimeDuration PT0S");
    assert_eq!(run("xs:yearMonthDuration(xs:dayTimeDuration('P1D'))"), "yearMonthDuration P0M");
    assert_eq!(run("xs:duration(xs:dayTimeDuration('PT1H'))"), "duration PT1H");
    assert_eq!(run("xs:duration(xs:yearMonthDuration('-P13M'))"), "duration -P1Y1M");
    assert_eq!(run("xs:dateTimeStamp(xs:dateTime('2001-01-01T00:00:00'))"), "FORG0001");
    assert_eq!(run("xs:dateTimeStamp(xs:dateTime('2001-01-01T00:00:00Z'))"), "dateTimeStamp 2001-01-01T00:00:00Z");
    assert_eq!(run("xs:dateTimeStamp(xs:date('2001-01-01+05:00'))"), "dateTimeStamp 2001-01-01T00:00:00+05:00");
    assert_eq!(run("xs:dateTime(xs:dateTimeStamp('2001-01-01T00:00:00Z')) instance of xs:dateTimeStamp"), "boolean false");
    assert_eq!(run("xs:double(xs:date('2001-01-01'))"), "XPTY0004");
    assert_eq!(run("xs:boolean(xs:dayTimeDuration('PT1H'))"), "XPTY0004");
    assert_eq!(run("xs:date(1)"), "XPTY0004");
    assert_eq!(run("xs:dayTimeDuration(xs:date('2001-01-01'))"), "XPTY0004");
    assert_eq!(run("xs:untypedAtomic(xs:gDay('---05Z'))"), "untypedAtomic \"---05Z\"");
    assert_eq!(run("xs:date('2001-01-01') castable as xs:gDay"), "boolean true");
    assert_eq!(run("xs:gDay('---01') castable as xs:date"), "boolean false");
    assert_eq!(run("xs:duration('PT10H') castable as xs:yearMonthDuration"), "boolean true");
    assert_eq!(run("xs:dateTime('1999-05-31T13:20:00') castable as xs:dateTimeStamp"), "boolean false");
}

#[test]
fn datetime_limits() {
    // A year past what the processor holds is an overflow; a year or a fraction as long as the input still costs no
    // more than its length (the 20-digit year is past an i64 too).
    assert_eq!(run("xs:gYear('99999999999999999999')"), "FODT0001");
    assert_eq!(run(&format!("xs:gYear('1{}')", "0".repeat(100_000))), "FODT0001");
    assert_eq!(run(&format!("xs:date('1{}-01-01')", "0".repeat(100_000))), "FODT0001");
    assert_eq!(run(&format!("string-length(string(xs:dayTimeDuration('PT0.{}1S')))", "0".repeat(100_000))), "integer 100006");
    assert_eq!(run(&format!("string-length(string(xs:time('12:00:00.{}1')))", "0".repeat(100_000))), "integer 100010");
    assert_eq!(run("xs:yearMonthDuration('P99999999999999999999Y')"), "FODT0002");
    assert_eq!(run("xs:dayTimeDuration('P99999999999999999999D')"), "dayTimeDuration P99999999999999999999D");
    // The dates held are those at most i64::MAX days from 0000-01-01 either way.
    assert_eq!(run("xs:date('-25252734927766555-06-07')"), "date -25252734927766555-06-07");
    assert_eq!(run("xs:date('-25252734927766555-06-06')"), "FODT0001");
    assert_eq!(run("xs:date('25252734927766554-07-27')"), "date 25252734927766554-07-27");
    assert_eq!(run("xs:date('25252734927766554-07-28')"), "FODT0001");
    assert_eq!(run("'25252734927766555-07-29' castable as xs:date"), "boolean false");
    assert_eq!(run("'-25252734927766555-06-06T00:00:00Z' castable as xs:dateTime"), "boolean false");
    assert_eq!(run("xs:gYear('25252734927766553')"), "gYear 25252734927766553");
    // The months held are those an i64 holds either way (+-9223372036854775807): what arithmetic makes past them is
    // FODT0002 as reading their lexical form is, so every value's canonical form reads back.
    let most = "xs:yearMonthDuration('-P768614336404564650Y7M')";
    assert_eq!(run(most), "yearMonthDuration -P768614336404564650Y7M");
    assert_eq!(run("xs:yearMonthDuration('-P768614336404564650Y8M')"), "FODT0002");
    assert_eq!(run(&format!("{most} - xs:yearMonthDuration('P1M')")), "FODT0002");
    assert_eq!(run(&format!("sum(({most}, xs:yearMonthDuration('-P1M')))")), "FODT0002");
    assert_eq!(run(&format!("{most} * 1.0000000000000000001")), "FODT0002");
}
