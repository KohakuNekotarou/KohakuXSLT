//! Numbers in words: English cardinals and ordinals in British usage ("one hundred and twenty-three", as F&O 3.1
//! section 4.6.1's example writes), what marks digits as an ordinal in each language, and kanji numerals. German,
//! Italian and French words are in words_european.

use super::Language;
use super::words_european::{french_feminine, italian_feminine};

const UNITS: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

/// The scales a u64 reaches, largest first.
const SCALES: [(u64, &str); 6] = [
    (1_000_000_000_000_000_000, "quintillion"),
    (1_000_000_000_000_000, "quadrillion"),
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

/// 1 to 99.
fn push_below_hundred(n: u64, out: &mut String) {
    if n < 20 {
        out.push_str(UNITS[n as usize]);
    } else {
        out.push_str(TENS[(n / 10) as usize]);
        if !n.is_multiple_of(10) {
            out.push('-');
            out.push_str(UNITS[(n % 10) as usize]);
        }
    }
}

/// 1 to 999.
fn push_below_thousand(n: u64, out: &mut String) {
    if n >= 100 {
        out.push_str(UNITS[(n / 100) as usize]);
        out.push_str(" hundred");
        if !n.is_multiple_of(100) {
            out.push_str(" and ");
            push_below_hundred(n % 100, out);
        }
    } else {
        push_below_hundred(n, out);
    }
}

/// n in English words: "zero", "twenty-one", "one hundred and one", "two thousand and three", "one million one
/// thousand".
pub fn english_cardinal(n: u64) -> String {
    if n == 0 {
        return UNITS[0].to_owned();
    }
    let mut out = String::new();
    let mut rest = n;
    for (scale, name) in SCALES {
        if rest >= scale {
            if !out.is_empty() {
                out.push(' ');
            }
            push_below_thousand(rest / scale, &mut out);
            out.push(' ');
            out.push_str(name);
            rest %= scale;
        }
    }
    if rest > 0 {
        if !out.is_empty() {
            out.push_str(if rest < 100 { " and " } else { " " });
        }
        push_below_thousand(rest, &mut out);
    }
    out
}

/// n as an English ordinal in words: the cardinal with its last word made ordinal ("twenty-first", "one
/// hundredth", "zeroth").
pub fn english_ordinal(n: u64) -> String {
    let cardinal = english_cardinal(n);
    let start = cardinal.rfind([' ', '-']).map_or(0, |i| i + 1);
    let (head, last) = cardinal.split_at(start);
    let ordinal = match last {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        "twelve" => "twelfth".to_owned(),
        word if word.ends_with('y') => format!("{}ieth", &word[..word.len() - 1]),
        word => format!("{word}th"),
    };
    format!("{head}{ordinal}")
}

/// The English ordinal suffix of a number written with the ASCII digits digits: "st", "nd", "rd" or "th" (11 to 13
/// in the last two digits take "th").
pub fn ordinal_suffix(digits: &str) -> &'static str {
    let bytes = digits.as_bytes();
    let digit = |back: usize| bytes.len().checked_sub(back).map_or(0, |i| bytes[i].wrapping_sub(b'0'));
    if digit(2) == 1 {
        return "th";
    }
    match digit(1) {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    }
}

/// What marks a number written with the ASCII digits digits as an ordinal in language, variation being what was
/// asked of the ordinal ("" for nothing): the English suffix; a full stop in German; the ordinal indicator in
/// Italian, U+00BA or the feminine U+00AA; "er" ("re" in the feminine) for the French first and "e" for the others;
/// nothing in Japanese.
pub fn ordinal_mark(digits: &str, language: Language, variation: &str) -> &'static str {
    match language {
        Language::En => ordinal_suffix(digits),
        Language::Ja => "",
        Language::De => ".",
        Language::It if italian_feminine(variation) => "\u{AA}",
        Language::It => "\u{BA}",
        Language::Fr if digits != "1" => "e",
        Language::Fr if french_feminine(variation) => "re",
        Language::Fr => "er",
    }
}

/// The kanji digits zero (U+3007) to nine.
const KANJI_DIGITS: [char; 10] = ['\u{3007}', '\u{4E00}', '\u{4E8C}', '\u{4E09}', '\u{56DB}', '\u{4E94}', '\u{516D}', '\u{4E03}', '\u{516B}', '\u{4E5D}'];

/// Thousand, hundred and ten, within a group of four digits.
const KANJI_PLACES: [(u32, char); 3] = [(1000, '\u{5343}'), (100, '\u{767E}'), (10, '\u{5341}')];

/// The units of the groups of four digits: 10^4, 10^8, 10^12 and 10^16.
const KANJI_MYRIADS: [char; 4] = ['\u{4E07}', '\u{5104}', '\u{5146}', '\u{4EAC}'];

/// 10^20: the first number kanji numerals here do not write.
const KANJI_LIMIT: u128 = 100_000_000_000_000_000_000;

/// n in kanji numerals, in groups of four digits: one is not written before ten, a hundred or a thousand but is
/// before the myriad units (1000 is a thousand alone, 10000 one myriad); zero is U+3007. None from 10^20 on.
pub fn kanji(n: u128) -> Option<String> {
    if n >= KANJI_LIMIT {
        return None;
    }
    if n == 0 {
        return Some(KANJI_DIGITS[0].to_string());
    }
    let mut groups = [0u32; 5];
    let mut rest = n;
    for group in &mut groups {
        *group = (rest % 10_000) as u32;
        rest /= 10_000;
    }
    let mut out = String::new();
    for k in (0..groups.len()).rev() {
        let group = groups[k];
        if group == 0 {
            continue;
        }
        for (place, sign) in KANJI_PLACES {
            let digit = group / place % 10;
            if digit > 1 {
                out.push(KANJI_DIGITS[digit as usize]);
            }
            if digit > 0 {
                out.push(sign);
            }
        }
        if group % 10 > 0 {
            out.push(KANJI_DIGITS[(group % 10) as usize]);
        }
        if k > 0 {
            out.push(KANJI_MYRIADS[k - 1]);
        }
    }
    Some(out)
}
