//! The functions on dates, times and durations (M2a Task 5): the components (F&O 3.1 sections 8.3 and 9.5),
//! fn:dateTime (9.3), the timezone adjustments (9.6), the current date and time and the implicit timezone (15.3-15.6)
//! and fn:parse-ietf-date (9.9.1). The examples are the specification's.

use super::test_helpers::{EvalSetup, run, run_with};

/// The value of expression with the implicit timezone -05:00, as the specifications' examples assume.
fn at_minus_five(expression: &str) -> String {
    run_with(expression, &EvalSetup { implicit_timezone: -300, ..EvalSetup::default() })
}

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(at_minus_five(expression), *expected, "{expression}");
    }
}

#[test]
fn datetime_duration_components() {
    check(&[
        ("years-from-duration(xs:yearMonthDuration('P20Y15M'))", "integer 21"),
        ("years-from-duration(xs:yearMonthDuration('-P15M'))", "integer -1"),
        ("years-from-duration(xs:dayTimeDuration('-P2DT15H'))", "integer 0"),
        ("months-from-duration(xs:yearMonthDuration('P20Y15M'))", "integer 3"),
        ("months-from-duration(xs:yearMonthDuration('-P20Y18M'))", "integer -6"),
        ("months-from-duration(xs:dayTimeDuration('-P2DT15H0M0S'))", "integer 0"),
        ("days-from-duration(xs:dayTimeDuration('P3DT10H'))", "integer 3"),
        ("days-from-duration(xs:dayTimeDuration('P3DT55H'))", "integer 5"),
        ("days-from-duration(xs:yearMonthDuration('P3Y5M'))", "integer 0"),
        ("hours-from-duration(xs:dayTimeDuration('P3DT10H'))", "integer 10"),
        ("hours-from-duration(xs:dayTimeDuration('P3DT12H32M12S'))", "integer 12"),
        ("hours-from-duration(xs:dayTimeDuration('PT123H'))", "integer 3"),
        ("hours-from-duration(xs:dayTimeDuration('-P3DT10H'))", "integer -10"),
        ("minutes-from-duration(xs:dayTimeDuration('P3DT10H'))", "integer 0"),
        ("minutes-from-duration(xs:dayTimeDuration('-P5DT12H30M'))", "integer -30"),
        ("seconds-from-duration(xs:dayTimeDuration('P3DT10H12.5S'))", "decimal 12.5"),
        ("seconds-from-duration(xs:dayTimeDuration('-PT256S'))", "decimal -16"),
        ("years-from-duration(xs:duration('P1Y13M3DT4H'))", "integer 2"),
        ("days-from-duration(xs:duration('P1Y13M3DT4H'))", "integer 3"),
        ("years-from-duration(())", "()"),
    ]);
}

#[test]
fn datetime_date_components() {
    check(&[
        ("year-from-dateTime(xs:dateTime('1999-05-31T13:20:00-05:00'))", "integer 1999"),
        ("year-from-dateTime(xs:dateTime('1999-05-31T21:30:00-05:00'))", "integer 1999"),
        ("year-from-dateTime(xs:dateTime('1999-12-31T19:20:00'))", "integer 1999"),
        ("year-from-dateTime(xs:dateTime('1999-12-31T24:00:00'))", "integer 2000"),
        ("year-from-dateTime(xs:dateTime('-0002-06-06T00:00:00'))", "integer -2"),
        ("month-from-dateTime(xs:dateTime('1999-05-31T13:20:00-05:00'))", "integer 5"),
        ("month-from-dateTime(xs:dateTime('1999-12-31T19:20:00-05:00'))", "integer 12"),
        ("day-from-dateTime(xs:dateTime('1999-05-31T13:20:00-05:00'))", "integer 31"),
        ("day-from-dateTime(xs:dateTime('1999-12-31T20:00:00-05:00'))", "integer 31"),
        ("hours-from-dateTime(xs:dateTime('1999-05-31T08:20:00-05:00'))", "integer 8"),
        ("hours-from-dateTime(xs:dateTime('1999-12-31T21:20:00-05:00'))", "integer 21"),
        ("hours-from-dateTime(xs:dateTime('1999-12-31T12:00:00'))", "integer 12"),
        ("hours-from-dateTime(xs:dateTime('1999-12-31T24:00:00'))", "integer 0"),
        ("minutes-from-dateTime(xs:dateTime('1999-05-31T13:20:00-05:00'))", "integer 20"),
        ("minutes-from-dateTime(xs:dateTime('1999-05-31T13:30:00+05:30'))", "integer 30"),
        ("seconds-from-dateTime(xs:dateTime('1999-05-31T13:20:00-05:00'))", "decimal 0"),
        ("seconds-from-dateTime(xs:dateTime('1999-05-31T13:20:05.25'))", "decimal 5.25"),
        ("timezone-from-dateTime(xs:dateTime('1999-05-31T13:20:00-05:00'))", "dayTimeDuration -PT5H"),
        ("timezone-from-dateTime(xs:dateTime('2000-06-12T13:20:00Z'))", "dayTimeDuration PT0S"),
        ("timezone-from-dateTime(xs:dateTime('2004-08-27T00:00:00'))", "()"),
        ("year-from-date(xs:date('1999-05-31'))", "integer 1999"),
        ("year-from-date(xs:date('2000-01-01+05:00'))", "integer 2000"),
        ("month-from-date(xs:date('2000-01-01+05:00'))", "integer 1"),
        ("day-from-date(xs:date('1999-05-31-05:00'))", "integer 31"),
        ("timezone-from-date(xs:date('1999-05-31-05:00'))", "dayTimeDuration -PT5H"),
        ("timezone-from-date(xs:date('2000-06-12Z'))", "dayTimeDuration PT0S"),
        ("hours-from-time(xs:time('11:23:00'))", "integer 11"),
        ("hours-from-time(xs:time('21:23:00'))", "integer 21"),
        ("hours-from-time(xs:time('01:23:00+05:00'))", "integer 1"),
        ("hours-from-time(xs:time('24:00:00'))", "integer 0"),
        ("minutes-from-time(xs:time('13:00:00Z'))", "integer 0"),
        ("seconds-from-time(xs:time('13:20:10.5'))", "decimal 10.5"),
        ("timezone-from-time(xs:time('13:20:00-05:00'))", "dayTimeDuration -PT5H"),
        ("timezone-from-time(xs:time('13:20:00'))", "()"),
        ("day-from-date(())", "()"),
    ]);
}

#[test]
fn datetime_construct_and_adjust() {
    check(&[
        ("fn:dateTime(xs:date('1999-12-31'), xs:time('12:00:00'))", "dateTime 1999-12-31T12:00:00"),
        ("fn:dateTime(xs:date('1999-12-31'), xs:time('24:00:00'))", "dateTime 1999-12-31T00:00:00"),
        ("fn:dateTime(xs:date('1999-12-31Z'), xs:time('12:00:00'))", "dateTime 1999-12-31T12:00:00Z"),
        ("fn:dateTime(xs:date('1999-12-31+01:00'), xs:time('12:00:00+01:00'))", "dateTime 1999-12-31T12:00:00+01:00"),
        ("fn:dateTime(xs:date('1999-12-31Z'), xs:time('12:00:00+01:00'))", "FORG0008"),
        ("fn:dateTime((), xs:time('12:00:00'))", "()"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00'))", "dateTime 2002-03-07T10:00:00-05:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00-07:00'))", "dateTime 2002-03-07T12:00:00-05:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00'), xs:dayTimeDuration('-PT10H'))", "dateTime 2002-03-07T10:00:00-10:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00-07:00'), xs:dayTimeDuration('-PT10H'))", "dateTime 2002-03-07T07:00:00-10:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00-07:00'), xs:dayTimeDuration('PT10H'))", "dateTime 2002-03-08T03:00:00+10:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T00:00:00+01:00'), xs:dayTimeDuration('-PT8H'))", "dateTime 2002-03-06T15:00:00-08:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00'), ())", "dateTime 2002-03-07T10:00:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00-07:00'), ())", "dateTime 2002-03-07T10:00:00"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00'), xs:dayTimeDuration('PT15H'))", "FODT0003"),
        ("adjust-dateTime-to-timezone(xs:dateTime('2002-03-07T10:00:00'), xs:dayTimeDuration('PT0.5S'))", "FODT0003"),
        ("adjust-dateTime-to-timezone((), xs:dayTimeDuration('PT1H'))", "()"),
        ("adjust-date-to-timezone(xs:date('2002-03-07'))", "date 2002-03-07-05:00"),
        ("adjust-date-to-timezone(xs:date('2002-03-07-07:00'))", "date 2002-03-07-05:00"),
        ("adjust-date-to-timezone(xs:date('2002-03-07'), xs:dayTimeDuration('-PT10H'))", "date 2002-03-07-10:00"),
        ("adjust-date-to-timezone(xs:date('2002-03-07-07:00'), xs:dayTimeDuration('-PT10H'))", "date 2002-03-06-10:00"),
        ("adjust-date-to-timezone(xs:date('2002-03-07'), ())", "date 2002-03-07"),
        ("adjust-date-to-timezone(xs:date('2002-03-07-07:00'), ())", "date 2002-03-07"),
        ("adjust-time-to-timezone(xs:time('10:00:00'))", "time 10:00:00-05:00"),
        ("adjust-time-to-timezone(xs:time('10:00:00-07:00'))", "time 12:00:00-05:00"),
        ("adjust-time-to-timezone(xs:time('10:00:00'), xs:dayTimeDuration('-PT10H'))", "time 10:00:00-10:00"),
        ("adjust-time-to-timezone(xs:time('10:00:00-07:00'), xs:dayTimeDuration('-PT10H'))", "time 07:00:00-10:00"),
        ("adjust-time-to-timezone(xs:time('10:00:00'), ())", "time 10:00:00"),
        ("adjust-time-to-timezone(xs:time('10:00:00-07:00'), ())", "time 10:00:00"),
        ("adjust-time-to-timezone(xs:time('10:00:00-07:00'), xs:dayTimeDuration('PT10H'))", "time 03:00:00+10:00"),
        ("adjust-time-to-timezone(xs:time('10:00:00'), xs:dayTimeDuration('PT15H'))", "FODT0003"),
    ]);
}

#[test]
fn datetime_now_and_implicit_timezone() {
    check(&[
        ("current-dateTime() eq current-dateTime()", "boolean true"),
        ("current-dateTime() instance of xs:dateTimeStamp", "boolean true"),
        ("current-date() instance of xs:date", "boolean true"),
        ("current-time() instance of xs:time", "boolean true"),
        ("timezone-from-dateTime(current-dateTime()) eq implicit-timezone()", "boolean true"),
        ("current-time() eq xs:time(current-dateTime())", "boolean true"),
        ("current-date() eq xs:date(current-dateTime())", "boolean true"),
        ("year-from-date(current-date()) ge 2026", "boolean true"),
        ("implicit-timezone()", "dayTimeDuration -PT5H"),
    ]);
    assert_eq!(run("implicit-timezone()"), "dayTimeDuration PT0S");
}

#[test]
fn datetime_parse_ietf_date() {
    check(&[
        ("parse-ietf-date('Wed, 06 Jun 1994 07:29:35 GMT')", "dateTime 1994-06-06T07:29:35Z"),
        ("parse-ietf-date('Wed, 6 Jun 94 07:29:35 GMT')", "dateTime 1994-06-06T07:29:35Z"),
        ("parse-ietf-date('Wed Jun 06 11:54:45 EST 2013')", "dateTime 2013-06-06T11:54:45-05:00"),
        ("parse-ietf-date('Sunday, 06-Nov-94 08:49:37 GMT')", "dateTime 1994-11-06T08:49:37Z"),
        ("parse-ietf-date('Wed, 6 Jun 94 07:29:35 +0500')", "dateTime 1994-06-06T07:29:35+05:00"),
        ("parse-ietf-date('wed, 06 jun 1994 07:29:35 gmt')", "dateTime 1994-06-06T07:29:35Z"),
        ("parse-ietf-date('  Wed, 06 Jun 1994 07:29:35 GMT  ')", "dateTime 1994-06-06T07:29:35Z"),
        ("parse-ietf-date('6 Jun 1994 07:29:35')", "dateTime 1994-06-06T07:29:35Z"),
        ("parse-ietf-date('Wed, 06 Jun 1994 07:29 +05:30')", "dateTime 1994-06-06T07:29:00+05:30"),
        ("parse-ietf-date('06 Jun 1994 07:29:35.25 EST')", "dateTime 1994-06-06T07:29:35.25-05:00"),
        ("parse-ietf-date('Wed, 06 Jun 1994 07:29:35 +0500 (EST)')", "dateTime 1994-06-06T07:29:35+05:00"),
        ("parse-ietf-date('Wed, 06 Jun 1994 07:29:35 -5')", "dateTime 1994-06-06T07:29:35-05:00"),
        ("parse-ietf-date('06-Jun-0070 07:29:35')", "dateTime 0070-06-06T07:29:35Z"),
        ("parse-ietf-date(())", "()"),
    ]);
    // A fraction of any length is read past and kept, not folded into a fixed-width number.
    let sevens = "7".repeat(40);
    assert_eq!(at_minus_five(&format!("parse-ietf-date('06 Jun 1994 07:29:35.{sevens} GMT')")), format!("dateTime 1994-06-06T07:29:35.{sevens}Z"));
    for text in [
        "Wed, 06 Jun 1994 07:29:35 +0599",
        "Wed, 06 Jun 1994 07:29:35 +05:99",
        // One digit of minutes is not minutes: what is left of the input must still match the grammar.
        "Aug 20 19:36:01 -05:0 2014",
        "not a date",
        "Wed, 31 Feb 1994 07:29:35 GMT",
        "Wed, 06 Jun 1994 25:00:00",
        "Wed, 06 Jun 1994 07:29:35 +1500",
        "Wed, 06 Jun 1994",
        "Wed, 06 Jun 1994 07:29:35 XYZ",
        "06 Jun 199 07:29:35",
    ] {
        assert_eq!(at_minus_five(&format!("parse-ietf-date('{text}')")), "FORG0010", "{text}");
    }
}
