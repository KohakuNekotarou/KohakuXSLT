//! The numbering sequences a format token may name (F&O 3.1 section 4.6.1): letters, roman numerals, words, kanji
//! numerals, and the symbols Unicode has for small numbers (circled, parenthesized ...). Which sequences there are
//! is implementation-defined; a number outside a sequence's range is written with the token 1 instead.

use super::Language;
use super::integer::DigitPattern;
use super::words::{english_cardinal, english_ordinal, kanji};
use super::words_european::{french_cardinal, french_ordinal, german_cardinal, german_ordinal, italian_cardinal, italian_ordinal};
use crate::core::integer::Integer;

/// How words and names are capitalized: w or n, W or N, Ww or Nn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Lower,
    Upper,
    Title,
}

/// An alphabet to number with: its letters in order, as runs of code points (first, last).
#[derive(Debug, PartialEq, Eq)]
pub struct Alphabet {
    runs: &'static [(u32, u32)],
}

/// Numbers written with one symbol each: the symbol for zero, if any, and runs of (first number, its code point,
/// how many).
#[derive(Debug, PartialEq, Eq)]
pub struct SymbolTable {
    zero: Option<char>,
    runs: &'static [(u64, u32, u64)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbering {
    /// a, b ... z, aa, ab ...: bijective, from 1.
    Letters(&'static Alphabet),
    /// i, ii, iii, iv ... (upper: I, II ...), from 1 to 3999.
    Roman { upper: bool },
    /// one, two, three ... in the language (kanji numerals in Japanese), while the number fits a u64.
    Words(Case),
    /// Kanji numerals, from 0 to 10^20 - 1.
    Kanji,
    Symbols(&'static SymbolTable),
}

static LATIN_SMALL: Alphabet = Alphabet { runs: &[(0x61, 0x7A)] };
static LATIN_CAPITAL: Alphabet = Alphabet { runs: &[(0x41, 0x5A)] };
/// Without final sigma (U+03C2).
static GREEK_SMALL: Alphabet = Alphabet { runs: &[(0x3B1, 0x3C1), (0x3C3, 0x3C9)] };
/// U+03A2 is unassigned.
static GREEK_CAPITAL: Alphabet = Alphabet { runs: &[(0x391, 0x3A1), (0x3A3, 0x3A9)] };
static FULLWIDTH_SMALL: Alphabet = Alphabet { runs: &[(0xFF41, 0xFF5A)] };
static FULLWIDTH_CAPITAL: Alphabet = Alphabet { runs: &[(0xFF21, 0xFF3A)] };

static CIRCLED: SymbolTable = SymbolTable { zero: Some('\u{24EA}'), runs: &[(1, 0x2460, 20), (21, 0x3251, 15), (36, 0x32B1, 15)] };
static PARENTHESIZED: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x2474, 20)] };
static FULL_STOP: SymbolTable = SymbolTable { zero: Some('\u{1F100}'), runs: &[(1, 0x2488, 20)] };
static NEGATIVE_CIRCLED: SymbolTable = SymbolTable { zero: Some('\u{24FF}'), runs: &[(1, 0x2776, 10), (11, 0x24EB, 10)] };
static SANS_SERIF_CIRCLED: SymbolTable = SymbolTable { zero: Some('\u{1F10B}'), runs: &[(1, 0x2780, 10)] };
static SANS_SERIF_NEGATIVE_CIRCLED: SymbolTable = SymbolTable { zero: Some('\u{1F10C}'), runs: &[(1, 0x278A, 10)] };
static DOUBLE_CIRCLED: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x24F5, 10)] };
static PARENTHESIZED_IDEOGRAPH: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x3220, 10)] };
static CIRCLED_IDEOGRAPH: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x3280, 10)] };
static CIRCLED_LATIN_CAPITAL: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x24B6, 26)] };
static CIRCLED_LATIN_SMALL: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x24D0, 26)] };
static PARENTHESIZED_LATIN_SMALL: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x249C, 26)] };
// The numbers of scripts whose signs for one to nine - and ten, where the next code point is its sign - stand in a
// row. Their numbers are additive: past the row the number is written with the token 1.
static AEGEAN: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x10107, 10)] };
static COPTIC_EPACT: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x102E1, 10)] };
static RUMI: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x10E60, 10)] };
static BRAHMI: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x11052, 10)] };
static SINHALA_ARCHAIC: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x111E1, 10)] };
static COUNTING_ROD_UNIT: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x1D360, 9)] };
static MENDE_KIKAKUI: SymbolTable = SymbolTable { zero: None, runs: &[(1, 0x1E8C7, 9)] };
static DIGIT_COMMA: SymbolTable = SymbolTable { zero: Some('\u{1F101}'), runs: &[(1, 0x1F102, 9)] };

/// The numbering token names, when this processor has it (each token stands for the number 1 of its sequence).
pub fn numbering(token: &str) -> Option<Numbering> {
    use Numbering::*;
    Some(match token {
        "a" => Letters(&LATIN_SMALL),
        "A" => Letters(&LATIN_CAPITAL),
        "i" => Roman { upper: false },
        "I" => Roman { upper: true },
        "w" => Words(Case::Lower),
        "W" => Words(Case::Upper),
        "Ww" => Words(Case::Title),
        "\u{3B1}" => Letters(&GREEK_SMALL),
        "\u{391}" => Letters(&GREEK_CAPITAL),
        "\u{FF41}" => Letters(&FULLWIDTH_SMALL),
        "\u{FF21}" => Letters(&FULLWIDTH_CAPITAL),
        "\u{4E00}" => Kanji,
        "\u{2460}" => Symbols(&CIRCLED),
        "\u{2474}" => Symbols(&PARENTHESIZED),
        "\u{2488}" => Symbols(&FULL_STOP),
        "\u{2776}" => Symbols(&NEGATIVE_CIRCLED),
        "\u{2780}" => Symbols(&SANS_SERIF_CIRCLED),
        "\u{278A}" => Symbols(&SANS_SERIF_NEGATIVE_CIRCLED),
        "\u{24F5}" => Symbols(&DOUBLE_CIRCLED),
        "\u{3220}" => Symbols(&PARENTHESIZED_IDEOGRAPH),
        "\u{3280}" => Symbols(&CIRCLED_IDEOGRAPH),
        "\u{24B6}" => Symbols(&CIRCLED_LATIN_CAPITAL),
        "\u{24D0}" => Symbols(&CIRCLED_LATIN_SMALL),
        "\u{249C}" => Symbols(&PARENTHESIZED_LATIN_SMALL),
        "\u{10107}" => Symbols(&AEGEAN),
        "\u{102E1}" => Symbols(&COPTIC_EPACT),
        "\u{10E60}" => Symbols(&RUMI),
        "\u{11052}" => Symbols(&BRAHMI),
        "\u{111E1}" => Symbols(&SINHALA_ARCHAIC),
        "\u{1D360}" => Symbols(&COUNTING_ROD_UNIT),
        "\u{1E8C7}" => Symbols(&MENDE_KIKAKUI),
        "\u{1F102}" => Symbols(&DIGIT_COMMA),
        _ => return None,
    })
}

/// Whether this processor writes the numbering sequence token names (a decimal digit pattern included): the W3C
/// tests' format-integer-sequence dependency.
pub fn supports_numbering(token: &str) -> bool {
    numbering(token).is_some() || matches!(DigitPattern::parse(token), Ok(Some(_)))
}

/// text in case: Title capitalizes each word and each part of a hyphenated word, but not "and" nor the French
/// "et" between hyphens.
pub fn apply_case(text: &str, case: Case) -> String {
    match case {
        Case::Lower => text.to_lowercase(),
        Case::Upper => text.to_uppercase(),
        Case::Title => {
            let mut out = String::with_capacity(text.len());
            for (i, word) in text.split(' ').enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                if word == "and" {
                    out.push_str(word);
                    continue;
                }
                for (j, part) in word.split('-').enumerate() {
                    if j > 0 {
                        out.push('-');
                    }
                    if part == "et" {
                        out.push_str(part);
                        continue;
                    }
                    let mut chars = part.chars();
                    if let Some(first) = chars.next() {
                        out.extend(first.to_uppercase());
                        out.push_str(&chars.as_str().to_lowercase());
                    }
                }
            }
            out
        }
    }
}

impl Alphabet {
    fn len(&self) -> u64 {
        self.runs.iter().map(|&(first, last)| u64::from(last - first + 1)).sum()
    }

    /// The letter at index (from 0).
    fn letter(&self, mut index: u64) -> Option<char> {
        for &(first, last) in self.runs {
            let size = u64::from(last - first + 1);
            if index < size {
                return char::from_u32(first + index as u32);
            }
            index -= size;
        }
        None
    }

    /// n (at least 1) in letters, bijectively: 1 a, 26 z, 27 aa.
    fn write(&self, mut n: u64) -> Option<String> {
        if n == 0 {
            return None;
        }
        let base = self.len();
        let mut letters = Vec::new();
        while n > 0 {
            n -= 1;
            letters.push(self.letter(n % base)?);
            n /= base;
        }
        Some(letters.iter().rev().collect())
    }
}

impl SymbolTable {
    fn write(&self, n: u64) -> Option<char> {
        if n == 0 {
            return self.zero;
        }
        let &(first, code_point, _) = self.runs.iter().find(|&&(first, _, count)| (first..first + count).contains(&n))?;
        char::from_u32(code_point + u32::try_from(n - first).ok()?)
    }
}

const ROMAN: [(u64, &str); 13] =
    [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];

/// n (1 to 3999) in roman numerals.
fn roman(mut n: u64, upper: bool) -> Option<String> {
    if !(1..=3999).contains(&n) {
        return None;
    }
    let mut out = String::new();
    for (value, numeral) in ROMAN {
        while n >= value {
            out.push_str(numeral);
            n -= value;
        }
    }
    Some(if upper { out } else { out.to_ascii_lowercase() })
}

fn as_u64(n: &Integer) -> Option<u64> {
    n.to_i128().and_then(|v| u64::try_from(v).ok())
}

/// n (not negative) in the numbering; None when n is outside its range. ordinal is the variation asked of an
/// ordinal ("" for none), None for a cardinal: only words have ordinals here, the words of the languages that have
/// them - for the others an ordinal is written as the cardinal (F&O 3.1 section 4.6.1 allows it).
pub fn write(n: &Integer, numbering: Numbering, ordinal: Option<&str>, language: Language) -> Option<String> {
    match numbering {
        Numbering::Letters(alphabet) => alphabet.write(as_u64(n)?),
        Numbering::Roman { upper } => roman(as_u64(n)?, upper),
        Numbering::Words(case) => {
            let n = as_u64(n)?;
            let words = match (language, ordinal) {
                (Language::Ja, _) => return kanji(u128::from(n)),
                (Language::En, None) => english_cardinal(n),
                (Language::En, Some(_)) => english_ordinal(n),
                (Language::De, None) => german_cardinal(n),
                (Language::De, Some(variation)) => german_ordinal(n, variation),
                (Language::It, None) => italian_cardinal(n),
                (Language::It, Some(variation)) => italian_ordinal(n, variation),
                (Language::Fr, None) => french_cardinal(n),
                (Language::Fr, Some(variation)) => french_ordinal(n, variation),
            };
            Some(apply_case(&words, case))
        }
        Numbering::Kanji => kanji(n.to_i128().and_then(|v| u128::try_from(v).ok())?),
        Numbering::Symbols(table) => table.write(as_u64(n)?).map(String::from),
    }
}
