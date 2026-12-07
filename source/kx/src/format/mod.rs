//! Writing numbers, dates and times for people (F&O 3.1 sections 4.6, 4.7 and 9.8): fn:format-integer's pictures and
//! numbering sequences, fn:format-number's decimal formats and pictures, and the date formatting functions' pictures,
//! calendars and languages. Independent of XPath: XSLT's xsl:number and xsl:decimal-format use them too.
//!
//! Every picture is read once, left to right, and what is written is in proportion to the value's digits and the
//! picture's length - except what a width modifier asks for, which MAX_WIDTH bounds.

pub mod calendar;
pub mod datetime;
pub mod integer;
pub mod number;
pub mod numbering;
pub mod words;
pub mod words_european;
#[cfg(test)]
mod tests_datetime;
#[cfg(test)]
mod tests_integer;
#[cfg(test)]
mod tests_japanese;
#[cfg(test)]
mod tests_number;
#[cfg(test)]
mod tests_words_european;

/// Why a picture string is refused (the caller names the error: FODF1310 for numbers, FOFD1340 for dates).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureError(pub String);

/// The languages names and words are written in: English, Japanese, German, Italian and French.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    En,
    Ja,
    De,
    It,
    Fr,
}

/// The most characters a width modifier may ask one component to fill (KXLM0006 beyond it): a picture's few
/// characters must not make an unbounded string.
pub const MAX_WIDTH: u64 = 1_000;

/// Whether s is a valid xml:lang value: xs:language's lexical form, [a-zA-Z]{1,8}(-[a-zA-Z0-9]{1,8})*.
pub fn is_language_tag(s: &str) -> bool {
    let mut parts = s.split('-');
    let Some(primary) = parts.next() else {
        return false;
    };
    let fits = |part: &str, letters_only: bool| {
        (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphabetic() || (!letters_only && b.is_ascii_digit()))
    };
    fits(primary, true) && parts.all(|part| fits(part, false))
}

/// The language requested names when this processor writes it (by its primary subtag, in any case: "en-GB", "JA");
/// None for an absent, empty, invalid or unsupported one.
pub fn language(requested: Option<&str>) -> Option<Language> {
    let tag = requested?;
    if !is_language_tag(tag) {
        return None;
    }
    match tag.split('-').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "en" => Some(Language::En),
        "ja" => Some(Language::Ja),
        "de" => Some(Language::De),
        "it" => Some(Language::It),
        "fr" => Some(Language::Fr),
        _ => None,
    }
}
