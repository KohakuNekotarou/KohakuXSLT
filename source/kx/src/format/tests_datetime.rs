//! The date formatting functions' pictures (F&O 3.1 section 9.8.4), against the module itself: the specification's
//! examples (sections 9.8.4.6 and 9.8.5) and the W3C tests' values (fn/format-date.xml, format-time.xml and
//! format-dateTime.xml) that need no XPath around them; the loops of those tests are run from XPath.

use std::time::{Duration, Instant};

use super::datetime::{CalendarRequest, DateKind, format_date_time};
use crate::xdm::datetime::{DateTimeValue, parse_date_time};
use crate::xdm::types::Type;

fn value(lexical: &str, ty: Type) -> DateTimeValue {
    parse_date_time(lexical, ty).unwrap_or_else(|e| panic!("{lexical}: {e:?}"))
}

/// The formatted value, or the error's code.
fn format(v: &DateTimeValue, kind: DateKind, picture: &str, language: Option<&str>, calendar: CalendarRequest<'_>) -> String {
    format_date_time(v, kind, picture, language, calendar, None).unwrap_or_else(|e| e.code.to_owned())
}

fn date(lexical: &str, picture: &str) -> String {
    format(&value(lexical, Type::Date), DateKind::Date, picture, None, CalendarRequest::Default)
}

fn time(lexical: &str, picture: &str) -> String {
    format(&value(lexical, Type::Time), DateKind::Time, picture, None, CalendarRequest::Default)
}

fn date_time(lexical: &str, picture: &str) -> String {
    format(&value(lexical, Type::DateTime), DateKind::DateTime, picture, None, CalendarRequest::Default)
}

fn date_in(lexical: &str, picture: &str, language: &str) -> String {
    format(&value(lexical, Type::Date), DateKind::Date, picture, Some(language), CalendarRequest::Default)
}

fn date_calendar(lexical: &str, picture: &str, calendar: CalendarRequest<'_>) -> String {
    format(&value(lexical, Type::Date), DateKind::Date, picture, None, calendar)
}

/// (lexical, picture, expected) of one kind.
fn check(f: fn(&str, &str) -> String, cases: &[(&str, &str, &str)]) {
    for (lexical, picture, expected) in cases {
        assert_eq!(f(lexical, picture), *expected, "{lexical} {picture:?}");
    }
}

#[test]
fn date_spec_examples() {
    // F&O 3.1 section 9.8.5.
    check(date, &[
        ("2002-12-31", "[Y0001]-[M01]-[D01]", "2002-12-31"),
        ("2002-12-31", "[M]-[D]-[Y]", "12-31-2002"),
        ("2002-12-31", "[D]-[M]-[Y]", "31-12-2002"),
        ("2002-12-31", "[D1] [MI] [Y]", "31 XII 2002"),
        ("2002-12-31", "[D01] [MN,*-3] [Y0001]", "31 DEC 2002"),
        ("2002-12-31", "[MNn] [D], [Y]", "December 31, 2002"),
        ("2002-12-31", "[[[Y0001]-[M01]-[D01]]]", "[2002-12-31]"),
        ("2003-01-01", "[YWw]", "Two Thousand and Three"),
    ]);
    assert_eq!(date_in("2002-12-31", "[D1o] [MNn], [Y]", "en"), "31st December, 2002");
    check(time, &[
        ("15:58:45.762+02:00", "[h]:[m01] [PN]", "3:58 PM"),
        ("15:58:45.762+02:00", "[h]:[m01]:[s01] [Pn]", "3:58:45 pm"),
        ("15:58:45.762+02:00", "[H01]:[m01]", "15:58"),
        ("15:58:45.762+02:00", "[H01]:[m01]:[s01].[f001]", "15:58:45.762"),
        ("15:58:45.762+02:00", "[H01]:[m01]:[s01] [z,6-6]", "15:58:45 GMT+02:00"),
    ]);
    check(date_time, &[
        ("2002-12-31T15:58:45.762+02:00", "[h].[m01][Pn] on [FNn], [D1o] [MNn]", "3.58pm on Tuesday, 31st December"),
        ("2002-12-31T15:58:45.762+02:00", "[M01]/[D01]/[Y0001] at [H01]:[m01]:[s01]", "12/31/2002 at 15:58:45"),
    ]);
}

#[test]
fn date_timezones() {
    // F&O 3.1 section 9.8.4.6's table, at 12:00:00.
    let zones = ["-10:00", "-05:00", "Z", "+05:30", "+13:00"];
    for (picture, expected) in [
        ("[Z]", "-10:00|-05:00|+00:00|+05:30|+13:00"),
        ("[Z0]", "-10|-5|+0|+5:30|+13"),
        ("[Z0:00]", "-10:00|-5:00|+0:00|+5:30|+13:00"),
        ("[Z00:00]", "-10:00|-05:00|+00:00|+05:30|+13:00"),
        ("[Z0000]", "-1000|-0500|+0000|+0530|+1300"),
        ("[Z00:00t]", "-10:00|-05:00|Z|+05:30|+13:00"),
        ("[z]", "GMT-10:00|GMT-05:00|GMT+00:00|GMT+05:30|GMT+13:00"),
        ("[ZZ]", "W|R|Z|+05:30|+13:00"),
        ("[ZN]", "-10:00|-05:00|+00:00|+05:30|+13:00"),
    ] {
        let got: Vec<String> = zones.iter().map(|z| time(&format!("12:00:00{z}"), picture)).collect();
        assert_eq!(got.join("|"), expected, "{picture}");
    }
    check(time, &[("12:00:00", "[ZZ]", "J"), ("12:00:00", "[Z]", ""), ("12:00:00", "[z]", ""), ("12:00:00", "<[Z,6]>", "<>")]);
    check(date, &[
        ("1985-03-01-09:30", "[z0]", "GMT-9:30"),
        ("1985-03-01Z", "[z0]", "GMT+0"),
        ("1985-03-01-09:30", "[z00~00]", "GMT-09~30"),
        ("2012-05-18+05:30", "[Z\u{660}\u{660}:\u{660}\u{660}]", "+\u{660}\u{665}:\u{663}\u{660}"),
        ("1985-03-01-09:30", "[Z0:01]", "-9:30"),
        ("1985-03-01Z", "[Z0:01]", "+0:00"),
        ("1985-03-01-09:30", "[Z999]", "-930"),
        ("1985-03-01-00:30", "[Z999]", "-030"),
        ("1985-03-01Z", "[Z999]", "+000"),
        ("1985-03-01+14:00", "[Z999]", "+1400"),
        ("1985-03-01-09:30", "[Z99]", "-09:30"),
        ("1985-03-01Z", "[Z99]", "+00"),
        ("1985-03-01Z", "[Z0t]", "Z"),
        ("1985-03-01+00:30", "[Z0t]", "+0:30"),
        ("2012-05-18+05:30", "[Z\u{104A1}:\u{104A0}\u{104A1}]", "+\u{104A5}:\u{104A3}\u{104A0}"),
        ("1987-12-13+05:30", "[ZZ]", "+05:30"),
        ("1987-12-13+13:00", "[ZZ]", "+13:00"),
        ("1987-12-13", "[ZZ]", "J"),
        ("1985-03-01-14:00", "[z,12]", "GMT-14:00   "),
    ]);
    let military: Vec<String> = (-12..=12).map(|h: i32| date(&format!("1985-03-01{}{:02}:00", if h < 0 { '-' } else { '+' }, h.abs()), "[ZZ]")).collect();
    assert_eq!(military.join(" "), "Y X W V U T S R Q P O N Z A B C D E F G H I K L M");
}

#[test]
fn date_components_and_widths() {
    check(date, &[
        ("2003-09-07", "[Y]-[M01]-[D]", "2003-09-7"),
        ("2003-09-07", "([Y01]-[M01]-[D01])", "(03-09-07)"),
        ("2003-09-07", "[D1] [MI] [Y]", "7 IX 2003"),
        ("2003-09-07", "[Y\u{E50}\u{E50}\u{E50}\u{E51}]-[M\u{E50}\u{E51}]-[D\u{E51}]", "\u{E52}\u{E50}\u{E50}\u{E53}-\u{E50}\u{E59}-\u{E57}"),
        ("2003-09-07", "[Y\u{104A0}\u{104A0}\u{104A0}\u{104A1}]-[M\u{104A0}\u{104A1}]-[D\u{104A1}]", "\u{104A2}\u{104A0}\u{104A0}\u{104A3}-\u{104A0}\u{104A9}-\u{104A7}"),
        ("0985-03-01", "[Y,4-4]", "0985"),
        ("0985-03-01", "[Y,3-4]", "985"),
        ("0985-03-01", "[Y,2-5]", "985"),
        ("0985-03-01", "[Y,2-2]", "85"),
        ("0985-03-01", "[Y,2-*]", "985"),
        ("0985-03-01", "[Y,*-4]", "985"),
        ("0985-03-01", "[Y,3]", "985"),
        ("0985-03-01", "[M,4-4]", "0003"),
        ("0985-03-01", "[M,1-4]", "3"),
        ("0985-03-01", "[M,2-5]", "03"),
        ("0985-03-01", "[M,2-2]", "03"),
        ("0985-03-01", "[M,1-*]", "3"),
        ("0985-03-01", "[M,*-2]", "3"),
        ("0985-03-01", "[M,3]", "003"),
        ("2012-05-18", "[ D 01 ] [M 0 1] [ Y 0 0 0 1 ]", "18 05 2012"),
        ("2012-05-18", "[Y9;999]", "2;012"),
        ("2012-05-18", "[Y9,999,*]", "2,012"),
        ("2012-05-18", "[Y9,99-9,*]", "2,01-2"),
        ("1200-01-01", "[Y###9]", "1200"),
        ("0900-01-01", "[Y###9]", "900"),
        ("2016-02-01", "[d]", "32"),
        ("654321-01-01", "[Y#0 \n00 0]", "54321"),
        ("654321-01-01", "[Y#0,2-5]", "54321"),
        ("2016-01-01", "[Y#.0]", "1.6"),
        ("0817-01-01", "[Yi,4-4]", "dcccxvii"),
        ("1004-01-01", "[Yi,4-4]", "miv "),
        ("2500-01-01", "[Yi,4-4]", "mmd "),
        ("1004-01-01", "[Yi,3-3]", "iv "),
        ("1500-01-01", "[Yi,3-3]", "d  "),
        // A number past its sequence's range (the parenthesized ideographs stop at ten) is written with the token 1.
        ("2012-05-18", "[M\u{2460}] [D\u{3220}] [M\u{3220}]", "\u{2464} 18 \u{3224}"),
    ]);
    assert_eq!(date("2012-05-18", "[Y9999,25]"), format!("{}2012", "0".repeat(21)));
    assert_eq!(date("2012-05-18", "[Y\u{E50}\u{E50}\u{E50}\u{E51},10]"), format!("{}\u{E52}\u{E50}\u{E51}\u{E52}", "\u{E50}".repeat(6)));
    for picture in ["[Y# $ 0,3-3]", "[Y#!0!0,5-5]", "[Y#.0,2-4]", "[Y#.0,2-*]", "[Y#.0,2]", "[Y#.0,1-4]", "[Y#.0,3-4]", "[Y#.0,3-3]", "[Y,*-*]"] {
        assert!(!date("2016-01-01", picture).starts_with("FOFD"), "{picture}");
    }
    assert!(!date_time("2016-01-01T00:00:00.5", "[f#]").starts_with("FOFD"));
}

#[test]
fn date_names_english() {
    let months: Vec<String> = (1..=12).map(|m| date(&format!("2003-{m:02}-07"), "[MN,3-3]")).collect();
    assert_eq!(months.join(" "), "JAN FEB MAR APR MAY JUN JUL AUG SEP OCT NOV DEC");
    check(date, &[
        ("2003-01-07", "[MN]", "JANUARY"),
        ("2003-01-07", "[Mn]", "january"),
        ("2003-09-07", "[MNn]", "September"),
        ("2003-01-07", "[Mn,3-3]", "jan"),
        ("2003-01-07", "[MNn,3-3]", "Jan"),
        ("2003-05-07", "[MNn,10-10]", "May       "),
        ("2003-12-08", "[FNn,*-2]", "Mo"),
        ("2003-12-08", "[F]", "monday"),
        ("2003-12-08", "[F1]", "1"),
        ("2003-12-14", "[F1]", "7"),
        ("2003-12-21", "[DW]", "TWENTY-ONE"),
        ("2003-12-21", "[Dw]", "twenty-one"),
        ("2003-12-21", "[DWw]", "Twenty-One"),
        ("2003-12-21", "[Dwo]", "twenty-first"),
        ("1990-12-01", "[YW]", "ONE THOUSAND NINE HUNDRED AND NINETY"),
        ("2000-12-01", "[YWo]", "TWO THOUSANDTH"),
        ("2001-12-01", "[YWo]", "TWO THOUSAND AND FIRST"),
        ("2006-03-01", "[E]", "ad"),
        ("2006-03-01", "[EN]", "AD"),
        ("2006-03-01", "[C]", "gregorian"),
    ]);
    for (picture, expected) in [
        ("[FN]", "MONDAY TUESDAY WEDNESDAY THURSDAY FRIDAY SATURDAY SUNDAY"),
        ("[Fn]", "monday tuesday wednesday thursday friday saturday sunday"),
        ("[FNn]", "Monday Tuesday Wednesday Thursday Friday Saturday Sunday"),
        ("[FN,3-3]", "MON TUE WED THU FRI SAT SUN"),
        ("[FNn,3-4]", "Mon Tue Wed Thu Fri Sat Sun"),
        ("[FNn,3-5]", "Mon Tue Wed Thu Fri Sat Sun"),
    ] {
        let days: Vec<String> = (8..=14).map(|d| date(&format!("2003-12-{d:02}"), picture)).collect();
        assert_eq!(days.join(" "), expected, "{picture}");
    }
    let ordinals: Vec<String> = (1..=31).map(|d| date(&format!("2003-12-{d:02}"), "[D1o]")).collect();
    assert_eq!(
        ordinals.join(" "),
        "1st 2nd 3rd 4th 5th 6th 7th 8th 9th 10th 11th 12th 13th 14th 15th 16th 17th 18th 19th 20th 21st 22nd 23rd 24th 25th 26th 27th 28th 29th 30th 31st"
    );
    let years: Vec<String> = (1990..=1994).map(|y| date(&format!("{y}-12-01"), "[Y0001o]")).collect();
    assert_eq!(years.join(" "), "1990th 1991st 1992nd 1993rd 1994th");
    check(time, &[("09:15:06.456", "[Pn]/[PNn]/[PN]", "am/Am/AM"), ("15:15:06.456", "[Pn]/[PNn]/[PN]", "pm/Pm/PM"), ("00:10:00", "[h]~[m][P]", "12~10am"), ("12:00:00", "[h]~[m][P]", "12~00pm")]);
}

#[test]
fn date_iso_weeks() {
    let iso = |lexical: &str, picture: &str| date_calendar(lexical, picture, CalendarRequest::Designator("ISO"));
    check(iso, &[
        ("2004-05-01", "[W]", "18"),
        ("2005-01-01", "[W]", "53"),
        ("2006-01-01", "[W]", "52"),
        ("2007-01-01", "[W]", "1"),
        ("2008-04-01", "[W]", "14"),
        ("2004-01-01", "[F01]", "04"),
        ("2004-02-01", "[F01]", "07"),
        ("2005-12-04", "[w]", "1"),
        ("2006-01-01", "[w]", "5"),
        ("2006-01-03", "[w]", "1"),
        ("2006-10-01", "[w]", "4"),
        ("2013-02-01", "[w]", "5"),
        ("2005-12-31", "[w]", "5"),
    ]);
}

#[test]
fn date_fractional_seconds() {
    check(time, &[
        ("09:15:06.456", "[f001]", "456"),
        ("09:15:06.456", "[f,1-1]", "4"),
        ("09:15:06.456", "[f1,1-1]", "4"),
        ("09:15:06.456", "[f01]", "45"),
        ("09:15:06.456", "[f,4-4]", "4560"),
        ("09:15:06.456", "[f,1-4]", "456"),
        ("09:15:06.456", "[f,2-5]", "456"),
        ("09:15:06.456", "[f,1-*]", "456"),
        ("09:15:06.456", "[f,3]", "456"),
        ("09:15:06.456", "[f,2-2]", "45"),
        ("09:15:06.456", "[f,*-2]", "45"),
        ("09:15:06.006", "[f,4-4]", "0060"),
        ("09:15:06.006", "[f,1-4]", "006"),
        ("09:15:06.006", "[f,2-5]", "006"),
        ("09:15:06.006", "[f,1-*]", "006"),
        ("09:15:06.006", "[f,3]", "006"),
        ("09:15:06.006", "[f,2-2]", "00"),
        ("09:15:06.006", "[f,*-2]", "0"),
        ("09:15:06.100", "[f,4-4]", "1000"),
        ("09:15:06.100", "[f,1-4]", "1"),
        ("09:15:06.100", "[f,1-*]", "1"),
        ("09:15:06.100", "[f,*-2]", "1"),
        ("09:15:06.100", "[f,2-5]", "10"),
        ("09:15:06.100", "[f,2-2]", "10"),
        ("09:15:06.100", "[f,3]", "100"),
        ("12:01:01.123", "[f]", "123"),
        ("12:01:01.123", "[f1]", "123"),
        ("12:01:01.123", "[f001]", "123"),
        ("12:01:01.123", "[ f 0 0 0 ]", "123"),
        ("12:01:01.123", "[f99]", "12"),
        ("12:01:01.123", "[f99#]", "123"),
        ("12:01:01.12", "[f99#]", "12"),
        ("12:01:01.12", "[f777]", "120"),
        ("12:01:01.127", "[f01]", "12"),
        ("12:01:01.125", "[f01]", "12"),
        ("12:01:01.135", "[f01]", "13"),
        ("12:01:01.135", "[f0'0'0]", "1'3'5"),
        ("12:01:01.135", "[f00'0]", "13'5"),
        ("12:01:01.135", "[f,6-*]", "135000"),
        ("12:01:01.133", "[f,*-2]", "13"),
        ("12:01:01.133", "[f,2-4]", "133"),
        ("12:01:01", "[f,2-4]", "00"),
        ("12:01:01", "[f]", "0"),
        ("12:01:01.123", "[f111,2-2]", "123"),
        ("12:01:01.123", "[f\u{660}\u{660}\u{660}]", "\u{661}\u{662}\u{663}"),
        ("12:01:01.123", "[f\u{660}~\u{660}~\u{660}]", "\u{661}~\u{662}~\u{663}"),
        ("12:01:01.999", "[f99]", "99"),
        ("12:01:01.189", "[f\u{660}#,3-3]", "\u{661}\u{668}\u{669}"),
        ("12:01:01.1", "[f1###,3-3]", "100"),
        ("12:01:01.5", "[f1###,2-3]", "50"),
        ("09:15:06.456", "[H\u{660}]:[m\u{660}]:[s\u{660}\u{660}]:[f\u{660}\u{660}\u{660}]", "\u{669}:\u{661}\u{665}:\u{660}\u{666}:\u{664}\u{665}\u{666}"),
        ("09:15:06.456", "[H]:[m]:[s1]", "9:15:6"),
    ]);
    assert!(!time("12:01:01.123", "[fi]").starts_with("FOFD"));
}

#[test]
fn date_errors() {
    for picture in [
        "[bla]",
        "[yY]",
        "[y]",
        "[Y999#]",
        "[Y##9#]",
        "[Y#.0,4-3]",
        "[",
        "]",
        "[]",
        "[,]",
        "[Y,]",
        "[Y,-]",
        "[Y,1-]",
        "[Y,0]",
        "[Y,1-0]",
        "[Y,a]",
        "a]b",
        "[Y#,#]",
        "[Y,1-2-3]",
        "[D1,5-x]",
    ] {
        assert_eq!(date("2012-05-18", picture), "FOFD1340", "{picture:?}");
    }
    for picture in ["[H9#]", "[f#99]", "[f1,0-3]", "[f1,*-0]", "[f1,3-2]", "[f#9\u{660}]", "[y]"] {
        assert_eq!(time("12:01:01.123", picture), "FOFD1340", "{picture:?}");
    }
    for picture in ["[H]", "[h]", "[P]", "[m]", "[s]", "[f]"] {
        assert_eq!(date("2012-05-18", picture), "FOFD1350", "{picture}");
    }
    for picture in ["[Y]", "[M]", "[d]", "[F]", "[W]", "[w]", "[E]", "[D]"] {
        assert_eq!(time("12:01:01", picture), "FOFD1350", "{picture}");
    }
    // The picture's syntax is looked at as a whole before the components.
    assert_eq!(date("2012-05-18", "[H][bla]"), "FOFD1340");
    assert_eq!(date_calendar("2006-03-01", "[M01]", CalendarRequest::Designator("ZODIAC")), "FOFD1340");
}

#[test]
fn date_language_and_calendar_fallbacks() {
    assert_eq!(date_in("2006-03-01", "[MNn]", "xib"), "[Language: en]March");
    assert_eq!(date_in("2006-03-01", "[MNn]", "en-GB"), "March");
    assert_eq!(date_in("2006-03-01", "[MNn]", "@"), "March");
    assert_eq!(date_in("2006-03-01", "[MNn]", ""), "March");
    assert_eq!(date_calendar("2006-03-01", "[M01]", CalendarRequest::Designator("CB")), "[Calendar: AD]03");
    assert_eq!(date_calendar("2006-03-01", "[M01]", CalendarRequest::Designator("OS")), "[Calendar: AD]03");
    assert_eq!(date_calendar("2006-03-01", "[M01]", CalendarRequest::Other), "[Calendar: AD]03");
    assert_eq!(date_calendar("2006-03-01", "[Y][EN]", CalendarRequest::Designator("CE")), "2006CE");
    assert_eq!(date_calendar("2006-03-01", "[Y][EN]", CalendarRequest::Designator("AD")), "2006AD");
    let both = format(&value("2006-03-01", Type::Date), DateKind::Date, "[MNn]", Some("nl"), CalendarRequest::Designator("OS"));
    assert_eq!(both, "[Language: en][Calendar: AD]March");
    // F&O 3.1 section 9.8.4.8: no year zero in the Gregorian calendar; ISO 8601's years are the lexical form's.
    check(date, &[("-0043-03-13", "[D] [MNn] [Y] [EN]", "13 March 44 BC"), ("0000-06-01", "[Y][EN]", "1BC"), ("0001-06-01", "[Y][EN]", "1AD")]);
    assert_eq!(date_calendar("-0043-03-13", "[E][Y]", CalendarRequest::Designator("ISO")), "-43");
    assert_eq!(date_calendar("0000-06-01", "[E][Y]", CalendarRequest::Designator("ISO")), "0");
    assert_eq!(date_calendar("-0043-03-13", "[Y][EN]", CalendarRequest::Designator("CE")), "44BCE");
}

#[test]
fn date_review_focus() {
    for picture in ["[Y,999999999]", "[MNn,5000]", "[Yi,1001]", "[Y,1001-*]"] {
        assert_eq!(date("2002-12-31", picture), "KXLM0006", "{picture}");
    }
    assert_eq!(time("12:00:00.5", "[f,99999999999-*]"), "KXLM0006");
    assert_eq!(date("2002-12-31-05:00", "[Z,1001]"), "KXLM0006");
    let wide = date("2002-12-31", "[Y,1000]");
    assert_eq!((wide.len(), wide.ends_with("2002")), (1000, true));
    assert_eq!(date("2002-12-31", "[Y,1-99999999999999999999]"), "2002");
    assert_eq!(date("2002-12-31", "[Y0,1-99999999999999999999]"), "2002");
    assert_eq!(time("12:00:00.456", "[f,1-99999999999999999999]"), "456");
    let start = Instant::now();
    let long = date("2002-12-31", &"[Y]".repeat(100_000));
    assert_eq!(long.len(), 400_000);
    // Fractional seconds with a hundred thousand grouping separators, regular and not: in time proportional to them.
    let regular = time("12:00:00.5", &format!("[f{}0]", "0'".repeat(100_000)));
    assert_eq!(regular.len(), 200_001);
    let irregular = time("12:00:00.5", &format!("[f{}0]", "0'0~".repeat(50_000)));
    assert_eq!((irregular.len(), irregular.matches('~').count()), (200_001, 50_000));
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}
