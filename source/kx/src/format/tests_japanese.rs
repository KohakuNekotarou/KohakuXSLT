//! Japanese: the Japanese calendar (JE: the era names and the years counted in them, from 1873-01-01 when Japan took
//! up the Gregorian calendar), names in Japanese, and kanji numerals in dates and words. The expected Japanese text
//! is written with escapes: U+5E74 year, U+6708 month, U+65E5 day, U+66DC (weekday).

use super::Language;
use super::datetime::{CalendarRequest, DateKind, format_date_time};
use super::integer::{format_integer, parse_integer_picture};
use crate::core::integer::Integer;
use crate::xdm::datetime::parse_date_time;
use crate::xdm::types::Type;

fn format(lexical: &str, ty: Type, kind: DateKind, picture: &str, language: &str, calendar: CalendarRequest<'_>) -> String {
    let value = parse_date_time(lexical, ty).unwrap_or_else(|e| panic!("{lexical}: {e:?}"));
    format_date_time(&value, kind, picture, Some(language), calendar, None).unwrap_or_else(|e| e.code.to_owned())
}

/// A date in Japanese, in the default calendar.
fn ja(lexical: &str, picture: &str) -> String {
    format(lexical, Type::Date, DateKind::Date, picture, "ja", CalendarRequest::Default)
}

/// A date in the Japanese calendar, in language.
fn je(lexical: &str, picture: &str, language: &str) -> String {
    format(lexical, Type::Date, DateKind::Date, picture, language, CalendarRequest::Designator("JE"))
}

fn integer(value: i64, picture: &str, language: Language) -> String {
    format_integer(&Integer::from(value), &parse_integer_picture(picture).expect("a picture"), language)
}

#[test]
fn japanese_names() {
    assert_eq!(
        ja("2025-11-23", "[Y0001]\u{5E74}[M01]\u{6708}[D01]\u{65E5}\u{FF08}[FNn]\u{FF09}"),
        "2025\u{5E74}11\u{6708}23\u{65E5}\u{FF08}\u{65E5}\u{66DC}\u{65E5}\u{FF09}"
    );
    assert_eq!(ja("2025-11-23", "[MNn]"), "11\u{6708}");
    assert_eq!(ja("2025-01-23", "[MN]"), "1\u{6708}");
    assert_eq!(ja("2025-11-23", "[FNn,*-1]"), "\u{65E5}");
    assert_eq!(ja("2025-11-23", "[FNn,1-2]"), "\u{65E5}");
    assert_eq!(ja("2026-11-23", "[FNn]"), "\u{6708}\u{66DC}\u{65E5}");
    assert_eq!(ja("2026-11-23", "[F]"), "\u{6708}\u{66DC}\u{65E5}");
    let time = |lexical: &str, picture: &str| format(lexical, Type::Time, DateKind::Time, picture, "ja", CalendarRequest::Default);
    assert_eq!(time("09:15:00", "[PNn]"), "\u{5348}\u{524D}");
    assert_eq!(time("15:15:00", "[PNn]"), "\u{5348}\u{5F8C}");
    assert_eq!(ja("2025-11-23", "[E]"), "\u{897F}\u{66A6}");
    assert_eq!(ja("-0043-03-13", "[E][Y]"), "\u{7D00}\u{5143}\u{524D}44");
    assert_eq!(ja("2025-11-23", "[C]"), "\u{897F}\u{66A6}");
    assert_eq!(je("2025-11-23", "[C]", "ja"), "\u{548C}\u{66A6}");
    assert_eq!(format("2025-11-23", Type::Date, DateKind::Date, "[C]", "ja", CalendarRequest::Designator("ISO")), "ISO");
    for language in ["ja-JP", "JA"] {
        assert_eq!(format("2025-11-23", Type::Date, DateKind::Date, "[MNn]", language, CalendarRequest::Default), "11\u{6708}", "{language}");
    }
}

#[test]
fn japanese_era_boundaries() {
    // Review Focus 4: the first day of each era and the day before it.
    let picture = "[E][Y]\u{5E74}[M]\u{6708}[D]\u{65E5}";
    let ymd = |y: &str, m: &str, d: &str| format!("{y}\u{5E74}{m}\u{6708}{d}\u{65E5}");
    let (meiji, taisho, showa, heisei, reiwa) =
        ("\u{660E}\u{6CBB}", "\u{5927}\u{6B63}", "\u{662D}\u{548C}", "\u{5E73}\u{6210}", "\u{4EE4}\u{548C}");
    for (date, expected) in [
        ("2019-05-01", format!("{reiwa}{}", ymd("1", "5", "1"))),
        ("2019-04-30", format!("{heisei}{}", ymd("31", "4", "30"))),
        ("1989-01-08", format!("{heisei}{}", ymd("1", "1", "8"))),
        ("1989-01-07", format!("{showa}{}", ymd("64", "1", "7"))),
        ("1926-12-25", format!("{showa}{}", ymd("1", "12", "25"))),
        ("1926-12-24", format!("{taisho}{}", ymd("15", "12", "24"))),
        ("1912-07-30", format!("{taisho}{}", ymd("1", "7", "30"))),
        ("1912-07-29", format!("{meiji}{}", ymd("45", "7", "29"))),
        ("1873-01-01", format!("{meiji}{}", ymd("6", "1", "1"))),
        ("2025-11-23", format!("{reiwa}{}", ymd("7", "11", "23"))),
        ("1872-12-31", format!("[Calendar: AD]\u{897F}\u{66A6}{}", ymd("1872", "12", "31"))),
    ] {
        assert_eq!(je(date, picture, "ja"), expected, "{date}");
    }
    assert_eq!(je("2025-11-23", "[ENn] [Y]", "en"), "Reiwa 7");
    assert_eq!(je("2025-11-23", "[EN]", "en"), "REIWA");
    assert_eq!(je("2025-11-23", "[ENn,*-1]", "en"), "R");
    assert_eq!(je("1989-01-07", "[ENn,*-3]", "en"), "Sho");
    assert_eq!(je("2025-11-23", "[E,*-1]", "ja"), "\u{4EE4}");
    assert_eq!(je("2025-11-23", "[C]", "en"), "japanese");
    assert_eq!(je("2025-11-23", "[Y0001]-[M01]-[D01]", "en"), "0007-11-23");
    // A time has no date to convert: the calendar is not said to be another.
    assert_eq!(format("09:15:00", Type::Time, DateKind::Time, "[H01]:[m01]", "ja", CalendarRequest::Designator("JE")), "09:15");
}

#[test]
fn japanese_numerals_in_dates_and_words() {
    let none = |lexical: &str, picture: &str| format(lexical, Type::Date, DateKind::Date, picture, "en", CalendarRequest::Default);
    assert_eq!(
        none("2025-11-23", "[Y\u{4E00}]\u{5E74}[M\u{4E00}]\u{6708}[D\u{4E00}]\u{65E5}"),
        "\u{4E8C}\u{5343}\u{4E8C}\u{5341}\u{4E94}\u{5E74}\u{5341}\u{4E00}\u{6708}\u{4E8C}\u{5341}\u{4E09}\u{65E5}"
    );
    assert_eq!(none("2025-11-23", "[D\u{2460}]"), "\u{3253}");
    assert_eq!(ja("2025-11-23", "[Dw]"), "\u{4E8C}\u{5341}\u{4E09}");
    assert_eq!(je("2019-05-01", "[E][Y\u{4E00}]\u{5E74}", "ja"), "\u{4EE4}\u{548C}\u{4E00}\u{5E74}");
    assert_eq!(integer(123, "w", Language::Ja), "\u{767E}\u{4E8C}\u{5341}\u{4E09}");
    assert_eq!(integer(10000, "Ww", Language::Ja), "\u{4E00}\u{4E07}");
    assert_eq!(integer(3, "1;o", Language::Ja), "3");
    assert_eq!(integer(3, "w;o", Language::Ja), "\u{4E09}");
}
