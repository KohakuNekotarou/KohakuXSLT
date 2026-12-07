//! fn:format-integer (F&O 3.1 section 4.6.1): a picture is a primary format token and an optional format modifier
//! after its last semicolon. The token is a decimal digit pattern, a numbering sequence this processor has, or one
//! it does not - written then with the token 1. The date formatting functions use the same tokens.

use super::numbering::{Numbering, numbering, write as write_numbering};
use super::words::ordinal_mark;
use super::{Language, PictureError};
use crate::core::integer::Integer;
use crate::regex::charset::{digit_zero, general_category};
use crate::regex::unicode_tables::Gc;

/// A sign of a decimal digit pattern: an optional digit (#), a mandatory digit, or a grouping separator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Optional,
    Mandatory,
    Separator(char),
}

/// A decimal digit pattern: its signs left to right, and the zero of its mandatory digits' family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigitPattern {
    pub zero: char,
    pub signs: Vec<Sign>,
}

/// Where grouping separators go, by the count of digits to their right.
enum Grouping {
    None,
    /// Regular: every multiple of the size.
    Every(usize, char),
    /// At these positions, in increasing order.
    At(Vec<(usize, char)>),
}

impl Grouping {
    fn at(&self, position: usize) -> Option<char> {
        match self {
            Grouping::None => None,
            Grouping::Every(size, c) => position.is_multiple_of(*size).then_some(*c),
            Grouping::At(positions) => positions.binary_search_by_key(&position, |&(p, _)| p).ok().map(|i| positions[i].1),
        }
    }
}

/// Whether c is a letter or a number (\p{L} or \p{N}): what a grouping separator may not be.
fn is_alphanumeric(c: char) -> bool {
    use Gc::*;
    matches!(general_category(c), Some(Lu | Ll | Lt | Lm | Lo | Nd | Nl | No))
}

impl DigitPattern {
    /// The pattern of one mandatory ASCII digit: the token 1.
    pub fn one() -> Self {
        Self { zero: '0', signs: vec![Sign::Mandatory] }
    }

    /// token as a decimal digit pattern when it holds a decimal digit (None when it holds none): it must match
    /// ^((\p{Nd}|#|[^\p{N}\p{L}])+?)$, its digits be of one family, its optional digits come before its mandatory
    /// ones, and its grouping separators be neither at an end nor next to one another.
    pub fn parse(token: &str) -> Result<Option<DigitPattern>, PictureError> {
        if !token.chars().any(|c| digit_zero(c).is_some()) {
            return Ok(None);
        }
        let refuse = |why: &str| Err(PictureError(format!("the decimal digit pattern {token}: {why}")));
        let mut zero = None;
        let mut signs = Vec::new();
        for c in token.chars() {
            let sign = if let Some(family) = digit_zero(c) {
                if zero.is_some_and(|z| z != family) {
                    return refuse("its digits are not of one family");
                }
                zero = Some(family);
                Sign::Mandatory
            } else if c == '#' {
                if zero.is_some() {
                    return refuse("# follows a mandatory digit");
                }
                Sign::Optional
            } else if is_alphanumeric(c) {
                return refuse(&format!("{c} is neither a digit, # nor a grouping separator"));
            } else {
                if matches!(signs.last(), None | Some(Sign::Separator(_))) {
                    return refuse("a grouping separator starts it or follows another");
                }
                Sign::Separator(c)
            };
            signs.push(sign);
        }
        if matches!(signs.last(), Some(Sign::Separator(_))) {
            return refuse("a grouping separator ends it");
        }
        Ok(Some(DigitPattern { zero: zero.unwrap_or('0'), signs }))
    }

    pub fn mandatory(&self) -> usize {
        self.signs.iter().filter(|s| **s == Sign::Mandatory).count()
    }

    pub fn optional(&self) -> usize {
        self.signs.iter().filter(|s| **s == Sign::Optional).count()
    }

    pub fn has_separators(&self) -> bool {
        self.signs.iter().any(|s| matches!(s, Sign::Separator(_)))
    }

    /// The grouping separator template: each separator's position is the count of digit signs to its right; it is
    /// regular when all are one character at the multiples of the rightmost one's position, and every such multiple
    /// below the count of digit signs holds one - then it repeats leftwards without end.
    fn grouping(&self) -> Grouping {
        let mut positions: Vec<(usize, char)> = Vec::new();
        let mut digits_right = 0;
        for sign in self.signs.iter().rev() {
            match sign {
                Sign::Separator(c) => positions.push((digits_right, *c)),
                _ => digits_right += 1,
            }
        }
        let Some(&(size, c)) = positions.first() else {
            return Grouping::None;
        };
        let regular = size > 0
            && positions.iter().all(|&(p, ch)| ch == c && p.is_multiple_of(size))
            && (1..).map(|k| k * size).take_while(|&m| m < digits_right).all(|m| positions.binary_search_by_key(&m, |&(p, _)| p).is_ok());
        if regular { Grouping::Every(size, c) } else { Grouping::At(positions) }
    }

    /// digits (ASCII decimal digits, no sign) padded with zeros to the pattern's mandatory digits, written in its
    /// family, with its grouping separators (F&O 3.1 section 4.6.1, S2 to S4).
    pub fn apply(&self, digits: &str) -> String {
        let padding = self.mandatory().saturating_sub(digits.len());
        let count = padding + digits.len();
        let grouping = self.grouping();
        let mut out = String::with_capacity(count * 2);
        for (i, d) in std::iter::repeat_n(b'0', padding).chain(digits.bytes()).enumerate() {
            if i > 0
                && let Some(c) = grouping.at(count - i)
            {
                out.push(c);
            }
            out.push(char::from_u32(self.zero as u32 + u32::from(d.wrapping_sub(b'0'))).unwrap_or(self.zero));
        }
        out
    }
}

/// A primary format token, classified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Digits(DigitPattern),
    Numbering(Numbering),
    /// A token this processor has no sequence for: written as the token 1.
    Other,
}

/// What a format modifier asks for: ordinal numbering - with the variation its parentheses give, "" without them -
/// or not (a cardinal's variation, and alphabetic or traditional, are read but have no effect here).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modifier {
    pub ordinal: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegerPicture {
    pub token: Token,
    pub modifier: Modifier,
}

/// token classified; an empty token, or a decimal digit pattern that breaks the rules, is refused.
pub fn parse_token(token: &str) -> Result<Token, PictureError> {
    if token.is_empty() {
        return Err(PictureError("the primary format token is empty".into()));
    }
    if let Some(pattern) = DigitPattern::parse(token)? {
        return Ok(Token::Digits(pattern));
    }
    Ok(numbering(token).map_or(Token::Other, Token::Numbering))
}

/// A format modifier: ^([co](\(.+\))?)?[at]?$ (in the parentheses, any character but a newline).
fn parse_modifier(modifier: &str) -> Result<Modifier, PictureError> {
    let refused = || PictureError(format!("the format modifier {modifier} is not of the form ([co](\\(.+\\))?)?[at]?"));
    let mut rest = modifier;
    let mut ordinal = None;
    if let Some(after) = rest.strip_prefix(['c', 'o']) {
        let asked = rest.starts_with('o');
        ordinal = asked.then(String::new);
        rest = after;
        if rest.starts_with('(') {
            let end = if rest.ends_with(')') {
                rest.len()
            } else if rest.ends_with(['a', 't']) && rest[..rest.len() - 1].ends_with(')') {
                rest.len() - 1
            } else {
                return Err(refused());
            };
            let inside = &rest[1..end - 1];
            if inside.is_empty() || inside.contains(['\n', '\r']) {
                return Err(refused());
            }
            ordinal = asked.then(|| inside.to_owned());
            rest = &rest[end..];
        }
    }
    if let Some(after) = rest.strip_prefix(['a', 't']) {
        rest = after;
    }
    if rest.is_empty() { Ok(Modifier { ordinal }) } else { Err(refused()) }
}

/// picture split at its last semicolon into the primary format token and the format modifier (FODF1310's rules).
pub fn parse_integer_picture(picture: &str) -> Result<IntegerPicture, PictureError> {
    let (token, modifier) = match picture.rfind(';') {
        Some(i) => (&picture[..i], &picture[i + 1..]),
        None => (picture, ""),
    };
    let modifier = parse_modifier(modifier)?;
    Ok(IntegerPicture { token: parse_token(token)?, modifier })
}

/// magnitude's digits through pattern, with the language's mark of an ordinal when one is asked for (S1 to S5).
fn with_digits(pattern: &DigitPattern, magnitude: &Integer, ordinal: Option<&str>, language: Language) -> String {
    let digits = magnitude.to_string();
    let mut out = pattern.apply(&digits);
    if let Some(variation) = ordinal {
        out.push_str(ordinal_mark(&digits, language, variation));
    }
    out
}

/// value written with token - as an ordinal with the variation ordinal gives ("" for none), as a cardinal for None:
/// a negative value as its magnitude's form after a minus sign.
pub fn format_with_token(value: &Integer, token: &Token, ordinal: Option<&str>, language: Language) -> String {
    let negative = value.sign() < 0;
    let magnitude = if negative { -value } else { value.clone() };
    let body = match token {
        Token::Digits(pattern) => with_digits(pattern, &magnitude, ordinal, language),
        Token::Numbering(n) => write_numbering(&magnitude, *n, ordinal, language).unwrap_or_else(|| with_digits(&DigitPattern::one(), &magnitude, ordinal, language)),
        Token::Other => with_digits(&DigitPattern::one(), &magnitude, ordinal, language),
    };
    if negative { format!("-{body}") } else { body }
}

/// fn:format-integer's result for value under picture in language.
pub fn format_integer(value: &Integer, picture: &IntegerPicture, language: Language) -> String {
    format_with_token(value, &picture.token, picture.modifier.ordinal.as_deref(), language)
}
