//! fn:format-integer's pictures and numberings (F&O 3.1 section 4.6.1): the examples are the specification's and
//! the W3C test suite's (fn/format-integer.xml), and the Unicode digit tables they rest on.

use std::time::{Duration, Instant};

use super::Language;
use super::integer::{format_integer, parse_integer_picture};
use super::numbering::supports_numbering;
use crate::core::integer::Integer;
use crate::regex::charset::{digit_zero, general_category};
use crate::regex::unicode_tables::{CATEGORIES, Gc};

/// value formatted with picture in language, or "FODF1310" when the picture is refused.
fn format_in(value: &Integer, picture: &str, language: Language) -> String {
    match parse_integer_picture(picture) {
        Ok(p) => format_integer(value, &p, language),
        Err(_) => "FODF1310".into(),
    }
}

fn f(value: i64, picture: &str) -> String {
    format_in(&Integer::from(value), picture, Language::En)
}

fn big(digits: &str) -> Integer {
    Integer::parse(digits).expect("an integer")
}

/// The values first to last formatted with picture, joined by '|'.
fn run(first: i64, last: i64, picture: &str) -> String {
    (first..=last).map(|v| f(v, picture)).collect::<Vec<_>>().join("|")
}

fn check(cases: &[(i64, &str, &str)]) {
    for (value, picture, expected) in cases {
        assert_eq!(f(*value, picture), *expected, "{value} with {picture:?}");
    }
}

/// Kanji numerals spelled with ASCII stand-ins: digits 0-9, T ten, H hundred, K thousand, M 10^4, O 10^8, C 10^12,
/// X 10^16.
fn kj(spelling: &str) -> String {
    spelling
        .chars()
        .map(|c| match c {
            '0' => '\u{3007}',
            '1' => '\u{4E00}',
            '2' => '\u{4E8C}',
            '3' => '\u{4E09}',
            '4' => '\u{56DB}',
            '5' => '\u{4E94}',
            '6' => '\u{516D}',
            '7' => '\u{4E03}',
            '8' => '\u{516B}',
            '9' => '\u{4E5D}',
            'T' => '\u{5341}',
            'H' => '\u{767E}',
            'K' => '\u{5343}',
            'M' => '\u{4E07}',
            'O' => '\u{5104}',
            'C' => '\u{5146}',
            'X' => '\u{4EAC}',
            other => other,
        })
        .collect()
}

#[test]
fn unicode_digit_families() {
    for &(first, last, gc) in CATEGORIES {
        if gc == Gc::Nd {
            assert_eq!((last - first + 1) % 10, 0, "the Nd run {first:X}..{last:X}");
        }
    }
    assert_eq!(digit_zero('\u{669}'), Some('\u{660}'));
    assert_eq!(digit_zero('\u{1D7D7}'), Some('\u{1D7CE}'));
    assert_eq!(digit_zero('7'), Some('0'));
    assert_eq!(digit_zero('a'), None);
    assert_eq!(general_category('a'), Some(Gc::Ll));
    assert_eq!(general_category('\u{378}'), None);
}

#[test]
fn integer_digit_patterns() {
    check(&[
        (123, "1", "123"),
        (123, "001", "123"),
        (123, "00001", "00123"),
        (-123, "9", "-123"),
        (-123, "999", "-123"),
        (-123, "99999", "-00123"),
        (0, "0", "0"),
        (0, "000", "000"),
        (1500000, "0,000", "1,500,000"),
        (1500000, "#,###,000", "1,500,000"),
        (1500000, "###\u{10100}0,00", "1500\u{10100}0,00"),
        (602347826, "#(000)000-000", "602)347-826"),
        (1234, "#,\u{104A0}\u{104A0}\u{104A0}", "\u{104A1},\u{104A2}\u{104A3}\u{104A4}"),
        (12345678901, "# 000", "12 345 678 901"),
        (123, "#0", "123"),
        (1, "001;", "001"),
        (1234, "#;##1;", "1;234"),
        (123456789, "0,0,00,0", "12345,6,78,9"),
        (123456789, "00,00,00", "1,23,45,67,89"),
        (123456789, "000,00,00", "12345,67,89"),
        (150000, "##\u{58A}000", "150\u{58A}000"),
        (123, "0000", "0123"),
        (1234, "#;##0;", "1;234"),
        (123, "\u{FF10}", "\u{FF11}\u{FF12}\u{FF13}"),
    ]);
    let arabic = "\u{661}|\u{662}|\u{663}|\u{664}|\u{665}|\u{666}|\u{667}|\u{668}|\u{669}|\u{661}\u{660}|\u{661}\u{661}|\u{661}\u{662}|\u{661}\u{663}|\u{661}\u{664}|\u{661}\u{665}|\u{661}\u{666}|\u{661}\u{667}|\u{661}\u{668}|\u{661}\u{669}|\u{662}\u{660}";
    assert_eq!(run(1, 20, "\u{661}"), arabic);
    assert_eq!(run(1, 20, "\u{669}"), arabic);
}

#[test]
fn integer_fallbacks() {
    check(&[(1500000, "#", "1500000"), (1500000, "#a", "1500000"), (1234, " ", "1234"), (1234, "\u{FBF4}", "1234"), (1234, "()Ww;o", "1234th")]);
    for picture in ["b;o", "o;o", "bo;o", "bb", "A;o"] {
        assert_ne!(f(1, picture), "FODF1310", "{picture}");
    }
}

#[test]
fn integer_picture_errors() {
    for picture in [
        "",
        "0,000,",
        "11#0,000",
        ",123",
        "0,00,,000",
        "1;o(-er)z",
        "Ww;o()(",
        "Ww;o(",
        "123\u{661}",
        "0#",
        ";",
        "1o",
        ",0",
        "0,,0",
        "0o",
        "1;o(",
        "1;o()",
        "1;c(x)y",
    ] {
        assert_eq!(f(1, picture), "FODF1310", "{picture:?}");
    }
}

#[test]
fn integer_letters_and_roman() {
    assert_eq!(run(1, 4, "a"), "a|b|c|d");
    assert_eq!(run(1, 4, "A"), "A|B|C|D");
    check(&[
        (27, "a", "aa"),
        (52, "a", "az"),
        (53, "a", "ba"),
        (7, "a", "g"),
        (0, "a", "0"),
        (57, "I", "LVII"),
        (3999, "I", "MMMCMXCIX"),
        (4000, "I", "4000"),
        (0, "I", "0"),
        (-5, "i", "-v"),
        (24, "\u{3B1}", "\u{3C9}"),
        (25, "\u{3B1}", "\u{3B1}\u{3B1}"),
        (18, "\u{3B1}", "\u{3C3}"),
        (18, "\u{391}", "\u{3A3}"),
        (1, "\u{FF21}", "\u{FF21}"),
        (27, "\u{FF41}", "\u{FF41}\u{FF41}"),
    ]);
    assert_eq!(run(1, 20, "i"), "i|ii|iii|iv|v|vi|vii|viii|ix|x|xi|xii|xiii|xiv|xv|xvi|xvii|xviii|xix|xx");
    assert_eq!(run(1, 20, "I"), "I|II|III|IV|V|VI|VII|VIII|IX|X|XI|XII|XIII|XIV|XV|XVI|XVII|XVIII|XIX|XX");
    assert_eq!(run(1, 5, "\u{3B1}"), "\u{3B1}|\u{3B2}|\u{3B3}|\u{3B4}|\u{3B5}");
    assert_eq!(run(1, 5, "\u{391}"), "\u{391}|\u{392}|\u{393}|\u{394}|\u{395}");
}

#[test]
fn integer_words_english() {
    assert_eq!(run(1, 10, "Ww"), "One|Two|Three|Four|Five|Six|Seven|Eight|Nine|Ten");
    assert_eq!(run(1, 10, "W"), "ONE|TWO|THREE|FOUR|FIVE|SIX|SEVEN|EIGHT|NINE|TEN");
    assert_eq!(run(1, 10, "w"), "one|two|three|four|five|six|seven|eight|nine|ten");
    check(&[
        (2, "W;o", "SECOND"),
        (1, "1;o(-en)", "1st"),
        (1, "Ww;t", "One"),
        (-85, "1;o", "-85th"),
        (-5, "Ww;o", "-Fifth"),
        (0, "Ww", "Zero"),
        (0, "w;o", "zeroth"),
        (100, "w;o", "one hundredth"),
        (-8500, "#,##1;o", "-8,500th"),
        (21, "1;o", "21st"),
        (123, "w", "one hundred and twenty-three"),
        (2003, "Ww", "Two Thousand and Three"),
        (1990, "w;o", "one thousand nine hundred and ninetieth"),
        (2001, "w;o", "two thousand and first"),
        (21, "Ww;o", "Twenty-First"),
        (1000001, "w", "one million and one"),
        (1001000, "w", "one million one thousand"),
        (111, "1;o", "111th"),
        (112, "1;o", "112th"),
        (13, "1;o", "13th"),
        (22, "1;o", "22nd"),
    ]);
    assert_eq!(run(1, 4, "1;o"), "1st|2nd|3rd|4th");
    let in_language = |value: i64, picture: &str, language: &str| {
        format_in(&Integer::from(value), picture, super::language(Some(language)).unwrap_or(Language::En))
    };
    assert_eq!(in_language(11, "Ww", "en"), "Eleven");
    assert_eq!(in_language(11, "Ww", "@*!+%"), "Eleven");
    assert_eq!(in_language(21, "1;o", "en"), "21st");
}

#[test]
fn integer_kanji_and_tables() {
    // fn/format-integer.xml, format-integer-052.
    let got: Vec<String> = (1..=23).chain([151, 302, 469, 2025]).map(|v| format!("{v}={}", f(v, "\u{4E00}"))).collect();
    let expected = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "T", "T1", "T2", "T3", "T4", "T5", "T6", "T7", "T8", "T9", "2T", "2T1", "2T2", "2T3",
        "H5T1", "3H2", "4H6T9", "2K2T5",
    ];
    let values = (1..=23).chain([151, 302, 469, 2025]);
    let expected: Vec<String> = values.zip(expected).map(|(v, s)| format!("{v}={}", kj(s))).collect();
    assert_eq!(got, expected);
    for (value, spelling) in
        [(0, "0"), (1000, "K"), (10000, "1M"), (11000, "1MK"), (12345, "1M2K3H4T5"), (100_000_000, "1O"), (10_000_000_000_000_000, "1X"), (-12, "-T2")]
    {
        assert_eq!(f(value, "\u{4E00}"), kj(spelling), "{value}");
    }
    assert_eq!(format_in(&big("99999999999999999999"), "\u{4E00}", Language::En), kj("9K9H9T9X9K9H9T9C9K9H9T9O9K9H9T9M9K9H9T9"));
    assert_eq!(format_in(&big("100000000000000000000"), "\u{4E00}", Language::En), "100000000000000000000");
    assert_eq!(run(1, 5, "\u{2460}"), "\u{2460}|\u{2461}|\u{2462}|\u{2463}|\u{2464}");
    check(&[
        (0, "\u{2460}", "\u{24EA}"),
        (21, "\u{2460}", "\u{3251}"),
        (35, "\u{2460}", "\u{325F}"),
        (36, "\u{2460}", "\u{32B1}"),
        (50, "\u{2460}", "\u{32BF}"),
        (51, "\u{2460}", "51"),
        (20, "\u{2474}", "\u{2487}"),
        (21, "\u{2474}", "21"),
        (1, "\u{2776}", "\u{2776}"),
        (10, "\u{2776}", "\u{277F}"),
        (11, "\u{2776}", "\u{24EB}"),
        (20, "\u{2776}", "\u{24F4}"),
        (0, "\u{2776}", "\u{24FF}"),
        (21, "\u{2776}", "21"),
        (10, "\u{2780}", "\u{2789}"),
        (11, "\u{2780}", "11"),
        (1, "\u{278A}", "\u{278A}"),
        (1, "\u{24F5}", "\u{24F5}"),
        (26, "\u{24B6}", "\u{24CF}"),
        (27, "\u{24B6}", "27"),
        (1, "\u{24D0}", "\u{24D0}"),
        (1, "\u{249C}", "\u{249C}"),
    ]);
    assert_eq!(run(1, 5, "\u{2474}"), "\u{2474}|\u{2475}|\u{2476}|\u{2477}|\u{2478}");
    assert_eq!(run(1, 5, "\u{2488}"), "\u{2488}|\u{2489}|\u{248A}|\u{248B}|\u{248C}");
    assert_eq!(run(1, 3, "\u{3220}"), "\u{3220}|\u{3221}|\u{3222}");
    assert_eq!(run(1, 3, "\u{3280}"), "\u{3280}|\u{3281}|\u{3282}");
    for token in ["\u{661}", "\u{4E00}", "\u{2488}", "\u{2474}", "\u{2460}", "\u{3B1}", "\u{391}"] {
        assert!(supports_numbering(token), "{token}");
    }
    assert!(!supports_numbering("\u{FBF4}"));
}

#[test]
fn integer_review_focus() {
    let huge = big("1000000000000000000000000000000");
    for picture in ["w", "W", "i", "a", "\u{4E00}", "\u{2460}"] {
        assert_eq!(format_in(&huge, picture, Language::En), "1000000000000000000000000000000", "{picture}");
    }
    assert_eq!(f(i64::MIN, "1"), "-9223372036854775808");
    assert_eq!(
        f(i64::MIN, "w"),
        "-nine quintillion two hundred and twenty-three quadrillion three hundred and seventy-two trillion thirty-six billion \
         eight hundred and fifty-four million seven hundred and seventy-five thousand eight hundred and eight"
    );
    let start = Instant::now();
    assert_eq!(f(5, &format!("{}0", "#".repeat(99_999))), "5");
    let zeros = f(5, &"0".repeat(100_000));
    assert_eq!((zeros.len(), zeros.ends_with("05")), (100_000, true));
    assert_eq!(f(123, &format!("{}0", "#,".repeat(50_000))), "1,2,3");
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

/// The numbers and digits of other scripts that stand one code point after another: each from 1 to its last (ten
/// where the script has a sign for it), zero where there is one, and the digits past the last.
#[test]
fn the_number_signs_of_other_scripts() {
    let sequences = [
        ("\u{10107}", "0", "\u{10110}", 10), // AEGEAN
        ("\u{102E1}", "0", "\u{102EA}", 10), // COPTIC EPACT
        ("\u{10E60}", "0", "\u{10E69}", 10), // RUMI
        ("\u{11052}", "0", "\u{1105B}", 10), // BRAHMI
        ("\u{111E1}", "0", "\u{111EA}", 10), // SINHALA ARCHAIC
        ("\u{1D360}", "0", "\u{1D368}", 9), // COUNTING ROD UNIT
        ("\u{1E8C7}", "0", "\u{1E8CF}", 9), // MENDE KIKAKUI
        ("\u{1F102}", "\u{1F101}", "\u{1F10A}", 9), // DIGIT COMMA
    ];
    for (one, zero, last, count) in sequences {
        assert!(supports_numbering(one), "{one}");
        assert_eq!(f(1, one), one);
        assert_eq!(f(0, one), zero, "0 as {one}");
        assert_eq!(f(count, one), last, "{count} as {one}");
        assert_eq!(f(count + 1, one), (count + 1).to_string(), "{} as {one}", count + 1);
        assert_eq!(f(-2, one).chars().count(), 2, "-2 as {one}");
    }
}
