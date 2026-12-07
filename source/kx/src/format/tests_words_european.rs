//! German, Italian and French: numbers in words (cardinals, and ordinals with the variation asked of them), the
//! marks of ordinals written in digits, and the names of months, days and eras. The expected text is written with
//! escapes: U+00E4 a, U+00F6 o and U+00FC u with diaeresis, U+00DF sharp s; U+00E9 e acute, U+00E8 e grave, U+00FB u
//! circumflex, U+00EC i grave; U+00BA and U+00AA the ordinal indicators.

use super::datetime::{CalendarRequest, DateKind, format_date_time};
use super::integer::{format_integer, parse_integer_picture};
use super::{Language, language};
use crate::core::integer::Integer;
use crate::xdm::datetime::parse_date_time;
use crate::xdm::types::Type;

fn integer(value: &str, picture: &str, language: Language) -> String {
    format_integer(&Integer::parse(value).expect("an integer"), &parse_integer_picture(picture).expect("a picture"), language)
}

fn words(language: Language, picture: &str, expected: &[(u64, &str)]) {
    for &(n, text) in expected {
        assert_eq!(integer(&n.to_string(), picture, language), text, "{n} as {picture}");
    }
}

fn date(lexical: &str, picture: &str, language: &str) -> String {
    let value = parse_date_time(lexical, Type::Date).unwrap_or_else(|e| panic!("{lexical}: {e:?}"));
    format_date_time(&value, DateKind::Date, picture, Some(language), CalendarRequest::Default, None).unwrap_or_else(|e| e.code.to_owned())
}

/// picture for the first of each month of 2024.
fn months(picture: &str, language: &str) -> String {
    (1..=12).map(|m| date(&format!("2024-{m:02}-01"), picture, language)).collect::<Vec<_>>().join(" ")
}

/// picture for Monday 2024-01-01 to the Sunday after it.
fn days(picture: &str, language: &str) -> String {
    (1..=7).map(|d| date(&format!("2024-01-{d:02}"), picture, language)).collect::<Vec<_>>().join(" ")
}

#[test]
fn the_languages_are_known_by_their_primary_subtag() {
    assert_eq!(language(Some("de")), Some(Language::De));
    assert_eq!(language(Some("de-AT")), Some(Language::De));
    assert_eq!(language(Some("IT")), Some(Language::It));
    assert_eq!(language(Some("fr-CA")), Some(Language::Fr));
    assert_eq!(language(Some("nl")), None);
}

#[test]
fn german_cardinals() {
    words(
        Language::De,
        "w",
        &[
            (0, "null"),
            (1, "eins"),
            (2, "zwei"),
            (3, "drei"),
            (6, "sechs"),
            (7, "sieben"),
            (10, "zehn"),
            (11, "elf"),
            (12, "zw\u{F6}lf"),
            (13, "dreizehn"),
            (16, "sechzehn"),
            (17, "siebzehn"),
            (19, "neunzehn"),
            (20, "zwanzig"),
            (21, "einundzwanzig"),
            (30, "drei\u{DF}ig"),
            (66, "sechsundsechzig"),
            (70, "siebzig"),
            (99, "neunundneunzig"),
            (100, "einhundert"),
            (101, "einhunderteins"),
            (115, "einhundertf\u{FC}nfzehn"),
            (134, "einhundertvierunddrei\u{DF}ig"),
            (200, "zweihundert"),
            (201, "zweihunderteins"),
            (210, "zweihundertzehn"),
            (1000, "eintausend"),
            (1001, "eintausendeins"),
            (1005, "eintausendf\u{FC}nf"),
            (21_000, "einundzwanzigtausend"),
            (999_999, "neunhundertneunundneunzigtausendneunhundertneunundneunzig"),
            (1_000_000, "eine million"),
            (2_134_816, "zwei millionen einhundertvierunddrei\u{DF}igtausendachthundertsechzehn"),
            (21_000_000, "einundzwanzig millionen"),
            (1_000_000_000, "eine milliarde"),
            (3_000_000_001, "drei milliarden eins"),
            (
                u64::MAX,
                "achtzehn trillionen vierhundertsechsundvierzig billiarden siebenhundertvierundvierzig billionen dreiundsiebzig milliarden siebenhundertneun millionen f\u{FC}nfhunderteinundf\u{FC}nfzigtausendsechshundertf\u{FC}nfzehn",
            ),
        ],
    );
    // Upper case writes the sharp s as two letters; title case gives each word its capital.
    assert_eq!(integer("134", "W", Language::De), "EINHUNDERTVIERUNDDREISSIG");
    assert_eq!(integer("2134816", "Ww", Language::De), "Zwei Millionen Einhundertvierunddrei\u{DF}igtausendachthundertsechzehn");
    assert_eq!(integer("-3", "w", Language::De), "-drei");
    // Past what the words reach, the digits.
    assert_eq!(integer("18446744073709551616", "w", Language::De), "18446744073709551616");
}

#[test]
fn german_ordinals_take_the_ending_asked_for() {
    words(
        Language::De,
        "w;o",
        &[
            (0, "nullte"),
            (1, "erste"),
            (2, "zweite"),
            (3, "dritte"),
            (4, "vierte"),
            (7, "siebte"),
            (8, "achte"),
            (9, "neunte"),
            (10, "zehnte"),
            (11, "elfte"),
            (12, "zw\u{F6}lfte"),
            (16, "sechzehnte"),
            (19, "neunzehnte"),
            (20, "zwanzigste"),
            (21, "einundzwanzigste"),
            (100, "einhundertste"),
            (101, "einhunderterste"),
            (103, "einhundertdritte"),
            (230, "zweihundertdrei\u{DF}igste"),
            (1000, "eintausendste"),
            (1005, "eintausendf\u{FC}nfte"),
            (21_000, "einundzwanzigtausendste"),
            (1_000_000, "einmillionste"),
            (2_000_000, "zweimillionste"),
            (2_134_816, "zwei millionen einhundertvierunddrei\u{DF}igtausendachthundertsechzehnte"),
            (5_002_000_000, "f\u{FC}nf milliarden zweimillionste"),
        ],
    );
    assert_eq!(integer("10", "w;o(-er)", Language::De), "zehnter");
    assert_eq!(integer("13", "w;o(-es)", Language::De), "dreizehntes");
    assert_eq!(integer("20", "w;o(-en)", Language::De), "zwanzigsten");
    assert_eq!(integer("1", "w;o(-em)", Language::De), "erstem");
    assert_eq!(integer("3", "w;o(-e)", Language::De), "dritte");
    assert_eq!(integer("1", "Ww;o(-er)", Language::De), "Erster");
    assert_eq!(integer("134", "W;o(-es)", Language::De), "EINHUNDERTVIERUNDDREISSIGSTES");
    // CLDR's names of the rule sets, and a variation that is not known: the ending -e.
    assert_eq!(integer("20", "Ww;o(%spellout-ordinal)", Language::De), "Zwanzigste");
    assert_eq!(integer("20", "w;o(%spellout-ordinal-r)", Language::De), "zwanzigster");
    assert_eq!(integer("20", "w;o(-x)", Language::De), "zwanzigste");
    // In digits: a full stop.
    assert_eq!(integer("3", "1;o", Language::De), "3.");
    assert_eq!(integer("3", "1;c", Language::De), "3");
}

#[test]
fn italian_cardinals() {
    words(
        Language::It,
        "w",
        &[
            (0, "zero"),
            (1, "uno"),
            (3, "tre"),
            (8, "otto"),
            (16, "sedici"),
            (17, "diciassette"),
            (20, "venti"),
            (21, "ventuno"),
            (23, "ventitr\u{E9}"),
            (28, "ventotto"),
            (33, "trentatr\u{E9}"),
            (38, "trentotto"),
            (99, "novantanove"),
            (100, "cento"),
            (101, "centouno"),
            (103, "centotr\u{E9}"),
            (108, "centotto"),
            (113, "centotredici"),
            (180, "centottanta"),
            (188, "centottantotto"),
            (200, "duecento"),
            (1000, "mille"),
            (1001, "milleuno"),
            (1003, "milletr\u{E9}"),
            (2000, "duemila"),
            (21_000, "ventunomila"),
            (23_000, "ventitremila"),
            (1_000_000, "un milione"),
            (2_000_003, "due milioni tre"),
            (23_000_000, "ventitr\u{E9} milioni"),
            (1_000_000_000, "un miliardo"),
            (2_000_000_000, "due miliardi"),
        ],
    );
    assert_eq!(integer("23", "W", Language::It), "VENTITR\u{C9}");
    assert_eq!(integer("-8", "Ww", Language::It), "-Otto");
}

#[test]
fn italian_ordinals_agree_in_gender() {
    words(
        Language::It,
        "w;o",
        &[
            (0, "zeresimo"),
            (1, "primo"),
            (2, "secondo"),
            (3, "terzo"),
            (4, "quarto"),
            (5, "quinto"),
            (6, "sesto"),
            (7, "settimo"),
            (8, "ottavo"),
            (9, "nono"),
            (10, "decimo"),
            (11, "undicesimo"),
            (12, "dodicesimo"),
            (17, "diciassettesimo"),
            (20, "ventesimo"),
            (21, "ventunesimo"),
            (23, "ventitreesimo"),
            (26, "ventiseiesimo"),
            (100, "centesimo"),
            (1000, "millesimo"),
            (2000, "duemillesimo"),
            (1_000_000, "milionesimo"),
            (2_000_000, "duemilionesimo"),
            (2_000_011, "due milioni undicesimo"),
        ],
    );
    assert_eq!(integer("5", "Ww;o(-o)", Language::It), "Quinto");
    assert_eq!(integer("5", "Ww;o(-a)", Language::It), "Quinta");
    assert_eq!(integer("5", "w;o(%spellout-ordinal-masculine)", Language::It), "quinto");
    assert_eq!(integer("21", "w;o(%spellout-ordinal-feminine)", Language::It), "ventunesima");
    assert_eq!(integer("2", "w;o(-i)", Language::It), "secondi");
    assert_eq!(integer("2", "w;o(-e)", Language::It), "seconde");
    // In digits: the ordinal indicator (XSLT 3.0 section 12.4's example).
    assert_eq!(integer("1", "1;o(-\u{BA})", Language::It), "1\u{BA}");
    assert_eq!(integer("2", "1;o", Language::It), "2\u{BA}");
    assert_eq!(integer("2", "1;o(-\u{AA})", Language::It), "2\u{AA}");
    assert_eq!(integer("2", "1;o(-a)", Language::It), "2\u{AA}");
}

#[test]
fn french_cardinals() {
    words(
        Language::Fr,
        "w",
        &[
            (0, "z\u{E9}ro"),
            (1, "un"),
            (16, "seize"),
            (17, "dix-sept"),
            (20, "vingt"),
            (21, "vingt-et-un"),
            (22, "vingt-deux"),
            (30, "trente"),
            (61, "soixante-et-un"),
            (70, "soixante-dix"),
            (71, "soixante-et-onze"),
            (72, "soixante-douze"),
            (77, "soixante-dix-sept"),
            (80, "quatre-vingts"),
            (81, "quatre-vingt-un"),
            (90, "quatre-vingt-dix"),
            (91, "quatre-vingt-onze"),
            (99, "quatre-vingt-dix-neuf"),
            (100, "cent"),
            (101, "cent un"),
            (200, "deux cents"),
            (201, "deux cent un"),
            (280, "deux cent quatre-vingts"),
            (1000, "mille"),
            (1001, "mille un"),
            (2000, "deux mille"),
            (80_000, "quatre-vingt mille"),
            (200_000, "deux cent mille"),
            (1_000_000, "un million"),
            (2_000_000, "deux millions"),
            (80_000_000, "quatre-vingts millions"),
            (200_000_300, "deux cents millions trois cents"),
            (1_000_000_000, "un milliard"),
        ],
    );
    assert_eq!(integer("4", "Ww", Language::Fr), "Quatre");
    assert_eq!(integer("21", "Ww", Language::Fr), "Vingt-et-Un");
    assert_eq!(integer("0", "W", Language::Fr), "Z\u{C9}RO");
}

#[test]
fn french_ordinals() {
    words(
        Language::Fr,
        "w;o",
        &[
            (0, "z\u{E9}roi\u{E8}me"),
            (1, "premier"),
            (2, "deuxi\u{E8}me"),
            (3, "troisi\u{E8}me"),
            (4, "quatri\u{E8}me"),
            (5, "cinqui\u{E8}me"),
            (9, "neuvi\u{E8}me"),
            (11, "onzi\u{E8}me"),
            (21, "vingt-et-uni\u{E8}me"),
            (80, "quatre-vingti\u{E8}me"),
            (100, "centi\u{E8}me"),
            (101, "cent uni\u{E8}me"),
            (200, "deux centi\u{E8}me"),
            (1000, "milli\u{E8}me"),
            (2000, "deux milli\u{E8}me"),
            (1_000_000, "millioni\u{E8}me"),
            (2_000_000, "deux-millioni\u{E8}me"),
        ],
    );
    assert_eq!(integer("2", "Ww;o", Language::Fr), "Deuxi\u{E8}me");
    assert_eq!(integer("1", "w;o(-e)", Language::Fr), "premi\u{E8}re");
    assert_eq!(integer("1", "w;o(%spellout-ordinal-feminine)", Language::Fr), "premi\u{E8}re");
    assert_eq!(integer("2", "w;o(-e)", Language::Fr), "deuxi\u{E8}me");
    // In digits.
    assert_eq!(integer("1", "1;o", Language::Fr), "1er");
    assert_eq!(integer("1", "1;o(-e)", Language::Fr), "1re");
    assert_eq!(integer("2", "1;o", Language::Fr), "2e");
    assert_eq!(integer("21", "1;o", Language::Fr), "21e");
}

#[test]
fn the_other_languages_keep_their_ordinals() {
    assert_eq!(integer("21", "w;o", Language::En), "twenty-first");
    assert_eq!(integer("21", "w;o(-e)", Language::En), "twenty-first");
    assert_eq!(integer("21", "1;o", Language::En), "21st");
    assert_eq!(integer("21", "1;o", Language::Ja), "21");
}

#[test]
fn months_and_days_have_their_names() {
    assert_eq!(months("[MNn]", "de"), "Januar Februar M\u{E4}rz April Mai Juni Juli August September Oktober November Dezember");
    assert_eq!(months("[MN,3-3]", "de"), "JAN FEB M\u{C4}R APR MAI JUN JUL AUG SEP OKT NOV DEZ");
    assert_eq!(days("[Fn]", "de"), "montag dienstag mittwoch donnerstag freitag samstag sonntag");
    assert_eq!(days("[FNn,2-2]", "de"), "Mo Di Mi Do Fr Sa So");
    assert_eq!(months("[Mn]", "it"), "gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre");
    assert_eq!(days("[Fn]", "it"), "luned\u{EC} marted\u{EC} mercoled\u{EC} gioved\u{EC} venerd\u{EC} sabato domenica");
    assert_eq!(months("[Mn]", "fr"), "janvier f\u{E9}vrier mars avril mai juin juillet ao\u{FB}t septembre octobre novembre d\u{E9}cembre");
    assert_eq!(days("[FNn]", "fr-CA"), "Lundi Mardi Mercredi Jeudi Vendredi Samedi Dimanche");
    // The day of the month as an ordinal, in digits and in words.
    assert_eq!(date("2024-03-01", "[D1o] [MNn] [Y]", "de"), "1. M\u{E4}rz 2024");
    assert_eq!(date("2024-03-01", "[Dwo] [Mn] [Y]", "fr"), "premier mars 2024");
    assert_eq!(date("2024-03-02", "[Dw] [Mn]", "it"), "due marzo");
}

#[test]
fn eras_have_their_abbreviations() {
    assert_eq!(date("2024-03-01", "[Y] [E]", "de"), "2024 n. Chr.");
    assert_eq!(date("-0043-03-15", "[Y] [E]", "de"), "44 v. Chr.");
    assert_eq!(date("2024-03-01", "[Y] [E]", "it"), "2024 d.C.");
    assert_eq!(date("-0043-03-15", "[Y] [E]", "it"), "44 a.C.");
    assert_eq!(date("2024-03-01", "[Y] [E]", "fr"), "2024 ap. J.-C.");
    assert_eq!(date("-0043-03-15", "[Y] [E]", "fr"), "44 av. J.-C.");
}
