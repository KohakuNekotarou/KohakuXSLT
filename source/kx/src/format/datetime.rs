//! The date formatting functions (F&O 3.1 section 9.8.4): a picture is literal text and variable markers in square
//! brackets, each naming a component of the value, how to present it and how wide. The whole picture's syntax is
//! checked first (FOFD1340), then whether the value's type has each component it names (FOFD1350).

use super::calendar::{
    Calendar, Name, calendar_name, day_in_year, day_name, era_name, half_day_name, iso_week, iso_weekday, japanese_era, month_name, week_in_month, year_and_era,
};
use super::integer::{DigitPattern, Sign, Token, format_with_token, parse_token};
use super::numbering::{Case, apply_case};
use super::{Language, MAX_WIDTH, is_language_tag, language};
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;
use crate::xdm::datetime::DateTimeValue;

/// The type formatted: which components it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateKind {
    DateTime,
    Date,
    Time,
}

/// The calendar a call asks for, its name resolved by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarRequest<'a> {
    /// The default calendar (AD).
    Default,
    /// A name in no namespace: one of CALENDAR_DESIGNATORS, or FOFD1340.
    Designator(&'a str),
    /// A name in a namespace: none this processor knows.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateFormatError {
    /// FOFD1340, FOFD1350 or KXLM0006.
    pub code: &'static str,
    pub message: String,
}

/// The calendars F&O 3.1 section 9.8.4.8 names.
pub const CALENDAR_DESIGNATORS: &[&str] = &[
    "AD", "AH", "AME", "AM", "AP", "AS", "BE", "CB", "CE", "CL", "CS", "EE", "FE", "ISO", "JE", "KE", "KY", "ME", "MS", "NS", "OS", "RS", "SE", "SH", "SS", "TE",
    "VE", "VS",
];

/// Whether this processor formats in the calendar designator names (another is written in AD, said so). JE, the
/// Japanese calendar, from 1873-01-01 on.
pub fn supports_calendar(designator: &str) -> bool {
    matches!(designator, "AD" | "CE" | "ISO" | "JE")
}

fn syntax(message: impl Into<String>) -> DateFormatError {
    DateFormatError { code: "FOFD1340", message: message.into() }
}

/// A width modifier's least and most characters (None: no limit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Width {
    min: Option<u64>,
    max: Option<u64>,
}

/// How a marker presents its component.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Presentation {
    Name(Case),
    Token(Token),
    /// [ZZ]: military timezone letters.
    Military,
}

#[derive(Clone, Debug)]
struct Marker {
    component: char,
    /// None: the component's default.
    presentation: Option<Presentation>,
    /// a, t, c or o.
    second: Option<char>,
    width: Width,
}

enum Part {
    Literal(String),
    Marker(Marker),
}

const COMPONENTS: &str = "YMDdFWwHhPmsfZzCE";

/// picture read into literal text and markers ([[ and ]] are brackets in the text).
fn parse_picture(picture: &str) -> Result<Vec<Part>, DateFormatError> {
    let chars: Vec<char> = picture.chars().collect();
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '[' if chars.get(i + 1) == Some(&'[') => {
                literal.push('[');
                i += 2;
            }
            '[' => {
                let close = chars[i + 1..].iter().position(|&c| c == ']').ok_or_else(|| syntax("a variable marker is not closed"))? + i + 1;
                if !literal.is_empty() {
                    parts.push(Part::Literal(std::mem::take(&mut literal)));
                }
                parts.push(Part::Marker(parse_marker(&chars[i + 1..close])?));
                i = close + 1;
            }
            ']' if chars.get(i + 1) == Some(&']') => {
                literal.push(']');
                i += 2;
            }
            ']' => return Err(syntax("a ] in literal text is not doubled")),
            c => {
                literal.push(c);
                i += 1;
            }
        }
    }
    if !literal.is_empty() {
        parts.push(Part::Literal(literal));
    }
    Ok(parts)
}

/// A marker's text (between its brackets): white space ignored, the component, the presentation modifiers, and a
/// width modifier after the last comma.
fn parse_marker(text: &[char]) -> Result<Marker, DateFormatError> {
    let text: String = text.iter().filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')).collect();
    let mut chars = text.chars();
    let component = chars.next().ok_or_else(|| syntax("a variable marker is empty"))?;
    if !COMPONENTS.contains(component) {
        return Err(syntax(format!("{component} is not a component of a date or a time")));
    }
    let rest = chars.as_str();
    let (modifiers, width) = match rest.rfind(',') {
        Some(i) => (&rest[..i], parse_width(&rest[i + 1..])?),
        None => (rest, Width::default()),
    };
    let (first, second) = match modifiers.chars().next_back() {
        None => (None, None),
        Some(last) if modifiers.chars().nth(1).is_some() && matches!(last, 'a' | 't' | 'c' | 'o') => (Some(&modifiers[..modifiers.len() - 1]), Some(last)),
        Some(_) => (Some(modifiers), None),
    };
    let presentation = first.map(|first| presentation(component, first)).transpose()?;
    Ok(Marker { component, presentation, second, width })
}

/// "min(-max)?": each an unsigned integer or *; at least 1, the max not below the min. A min past MAX_WIDTH is
/// KXLM0006 (a few characters of picture must not make an unbounded string); a max is only compared.
fn parse_width(text: &str) -> Result<Width, DateFormatError> {
    let refuse = || syntax(format!("the width modifier {text} is not of the form min-max"));
    let number = |part: &str| -> Result<Option<u64>, DateFormatError> {
        if part == "*" {
            return Ok(None);
        }
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(refuse());
        }
        Ok(Some(part.bytes().fold(0u64, |v, b| v.saturating_mul(10).saturating_add(u64::from(b - b'0')))))
    };
    let (min, max) = match text.split_once('-') {
        Some((min, max)) => (number(min)?, number(max)?),
        None => (number(text)?, None),
    };
    if min.is_some_and(|m| m < 1) || max.is_some_and(|m| m < 1 || min.is_some_and(|n| m < n)) {
        return Err(refuse());
    }
    if let Some(m) = min.filter(|&m| m > MAX_WIDTH) {
        return Err(DateFormatError { code: "KXLM0006", message: format!("a width of {m} characters is past the limit of {MAX_WIDTH}") });
    }
    Ok(Width { min, max })
}

/// The first presentation modifier: N, n or Nn for a name, Z for the military timezone letters, or a format token
/// of fn:format-integer (FOFD1340 for a decimal digit pattern that breaks its rules - for fractional seconds the
/// rules of the pattern read backwards).
fn presentation(component: char, first: &str) -> Result<Presentation, DateFormatError> {
    match first {
        "N" => return Ok(Presentation::Name(Case::Upper)),
        "n" => return Ok(Presentation::Name(Case::Lower)),
        "Nn" => return Ok(Presentation::Name(Case::Title)),
        "Z" if matches!(component, 'Z' | 'z') => return Ok(Presentation::Military),
        _ => {}
    }
    if component == 'f' {
        let reversed: String = first.chars().rev().collect();
        return Ok(Presentation::Token(match parse_token(&reversed).map_err(|e| syntax(e.0))? {
            Token::Digits(mut pattern) => {
                pattern.signs.reverse();
                Token::Digits(pattern)
            }
            other => other,
        }));
    }
    parse_token(first).map(Presentation::Token).map_err(|e| syntax(e.0))
}

fn digits_of(count: usize) -> Presentation {
    Presentation::Token(Token::Digits(DigitPattern { zero: '0', signs: vec![Sign::Mandatory; count] }))
}

/// 01:01, the timezone's default.
fn offset_pattern() -> DigitPattern {
    DigitPattern { zero: '0', signs: vec![Sign::Mandatory, Sign::Mandatory, Sign::Separator(':'), Sign::Mandatory, Sign::Mandatory] }
}

/// A component's default presentation (F&O 3.1 section 9.8.4.1's table).
fn default_presentation(component: char) -> Presentation {
    match component {
        'F' | 'P' | 'C' | 'E' => Presentation::Name(Case::Lower),
        'm' | 's' => digits_of(2),
        'Z' | 'z' => Presentation::Token(Token::Digits(offset_pattern())),
        _ => digits_of(1),
    }
}

/// Whether a value of kind has component.
fn available(kind: DateKind, component: char) -> bool {
    match kind {
        DateKind::DateTime => true,
        DateKind::Date => !matches!(component, 'H' | 'h' | 'P' | 'm' | 's' | 'f'),
        DateKind::Time => !matches!(component, 'Y' | 'M' | 'D' | 'd' | 'F' | 'W' | 'w' | 'E'),
    }
}

/// value formatted with picture (F&O 3.1 section 9.8.4): in language when this processor writes it (another valid
/// language is written in English, said so in front), in calendar when it has it (another is written in AD, said
/// so). The place is not used.
pub fn format_date_time(
    value: &DateTimeValue,
    kind: DateKind,
    picture: &str,
    language_requested: Option<&str>,
    calendar: CalendarRequest<'_>,
    _place: Option<&str>,
) -> Result<String, DateFormatError> {
    let parts = parse_picture(picture)?;
    for part in &parts {
        if let Part::Marker(m) = part
            && !available(kind, m.component)
        {
            return Err(DateFormatError { code: "FOFD1350", message: format!("the value formatted has no component {}", m.component) });
        }
    }
    let mut out = String::new();
    let language = match language_requested.filter(|l| is_language_tag(l)) {
        None => Language::En,
        Some(requested) => language(Some(requested)).unwrap_or_else(|| {
            out.push_str("[Language: en]");
            Language::En
        }),
    };
    let calendar = match calendar {
        CalendarRequest::Default => Calendar::Ad,
        CalendarRequest::Designator(name) if !CALENDAR_DESIGNATORS.contains(&name) => return Err(syntax(format!("{name} is not a calendar"))),
        CalendarRequest::Designator("AD") => Calendar::Ad,
        CalendarRequest::Designator("CE") => Calendar::Ce,
        CalendarRequest::Designator("ISO") => Calendar::Iso,
        CalendarRequest::Designator("JE") if japanese_era(value.year, value.month, value.day).is_some() => Calendar::Japanese,
        CalendarRequest::Designator(_) | CalendarRequest::Other => {
            out.push_str("[Calendar: AD]");
            Calendar::Ad
        }
    };
    for part in &parts {
        match part {
            Part::Literal(text) => out.push_str(text),
            Part::Marker(m) => out.push_str(&component(m, value, language, calendar)),
        }
    }
    Ok(out)
}

/// The marker's presentation, the default for none and for a token this processor has no sequence for.
fn effective(m: &Marker) -> Presentation {
    match &m.presentation {
        None | Some(Presentation::Token(Token::Other)) => default_presentation(m.component),
        Some(p) => p.clone(),
    }
}

/// One component written.
fn component(m: &Marker, v: &DateTimeValue, language: Language, calendar: Calendar) -> String {
    let presentation = effective(m);
    let (year, era) = year_and_era(calendar, v.year, v.month, v.day);
    let hour = u64::from(v.hour);
    let number = |value: u64| self::number(m, value, &presentation, language);
    match m.component {
        'Y' => year_component(m, year, &presentation, language),
        'M' => match &presentation {
            Presentation::Name(case) => name(&month_name(v.month, language), *case, m.width),
            _ => number(u64::from(v.month)),
        },
        'D' => number(u64::from(v.day)),
        'd' => number(u64::from(day_in_year(v.year, v.month, v.day))),
        'F' => {
            let weekday = iso_weekday(v.year, v.month, v.day);
            match &presentation {
                Presentation::Name(case) => name(&day_name(weekday, language), *case, m.width),
                _ => number(u64::from(weekday)),
            }
        }
        'W' => number(u64::from(iso_week(v.year, v.month, v.day))),
        'w' => number(u64::from(week_in_month(v.year, v.month, v.day))),
        'H' => number(hour),
        'h' => number(if hour % 12 == 0 { 12 } else { hour % 12 }),
        'P' => name(&half_day_name(hour >= 12, language), name_case(&presentation), m.width),
        'm' => number(u64::from(v.minute)),
        's' => number(v.second.to_integer().to_i128().and_then(|s| u64::try_from(s).ok()).unwrap_or(0)),
        'f' => fraction(m, &presentation, &v.second),
        'Z' | 'z' => timezone(m, &presentation, v.timezone),
        'C' => name(&calendar_name(calendar, language), name_case(&presentation), m.width),
        _ => name(&era_name(era, language), name_case(&presentation), m.width),
    }
}

/// P, C and E are always names: in the case asked for, lower-case for any other presentation.
fn name_case(presentation: &Presentation) -> Case {
    match presentation {
        Presentation::Name(case) => *case,
        _ => Case::Lower,
    }
}

/// text padded with spaces at the end to min characters.
fn pad(mut text: String, min: Option<u64>) -> String {
    let length = text.chars().count() as u64;
    if let Some(min) = min.filter(|&m| m > length) {
        text.extend(std::iter::repeat_n(' ', (min - length) as usize));
    }
    text
}

/// A name in case (an English one), shortened to the width's most characters when it is longer - to the language's
/// short form, or to three letters when three fit, or cut - and padded to its least.
fn name(n: &Name, case: Case, width: Width) -> String {
    let text = if n.cased { apply_case(n.full, case) } else { n.full.to_owned() };
    let fitted = match width.max {
        Some(max) if text.chars().count() as u64 > max => match n.short {
            Some(short) if short.chars().count() as u64 <= max => short.to_owned(),
            _ => text.chars().take(if max >= 3 { 3 } else { max as usize }).collect(),
        },
        _ => text,
    };
    pad(fitted, width.min)
}

/// pattern with at least min mandatory digits: optional digits made mandatory from the right, then mandatory digits
/// of its family put in front (F&O 3.1 section 9.8.4.3).
fn widened(pattern: &DigitPattern, min: usize) -> DigitPattern {
    let mut p = pattern.clone();
    let mut mandatory = p.mandatory();
    for sign in p.signs.iter_mut().rev() {
        if mandatory >= min {
            break;
        }
        if *sign == Sign::Optional {
            *sign = Sign::Mandatory;
            mandatory += 1;
        }
    }
    if mandatory < min {
        let mut signs = vec![Sign::Mandatory; min - mandatory];
        signs.append(&mut p.signs);
        p.signs = signs;
    }
    p
}

/// An integer-valued component: a decimal digit pattern takes the least width as its mandatory digits (a pattern
/// with grouping separators ignores the width); another sequence is padded with spaces to it, never cut.
fn number(m: &Marker, value: u64, presentation: &Presentation, language: Language) -> String {
    let ordinal = (m.second == Some('o')).then_some("");
    let integer = Integer::from(i64::try_from(value).unwrap_or(i64::MAX));
    match presentation {
        Presentation::Token(Token::Digits(pattern)) => {
            let pattern = match m.width.min {
                Some(min) if !pattern.has_separators() => widened(pattern, min as usize),
                _ => pattern.clone(),
            };
            format_with_token(&integer, &Token::Digits(pattern), ordinal, language)
        }
        Presentation::Token(token) => pad(format_with_token(&integer, token, ordinal, language), m.width.min),
        // A component without names, asked for one: its default presentation.
        Presentation::Name(_) | Presentation::Military => match default_presentation(m.component) {
            fallback @ Presentation::Token(_) => number(m, value, &fallback, language),
            _ => integer.to_string(),
        },
    }
}

/// The year, modulo 10^N: N is the width's most characters when it gives some, else the decimal digit pattern's
/// digits when they are two or more (F&O 3.1 section 9.8.4.4). Taken from the digits, not computed.
fn year_component(m: &Marker, year: u64, presentation: &Presentation, language: Language) -> String {
    let n = match (m.width.max, presentation) {
        (Some(max), _) => Some(max),
        (None, Presentation::Token(Token::Digits(p))) if p.mandatory() + p.optional() >= 2 => Some((p.mandatory() + p.optional()) as u64),
        _ => None,
    };
    let digits = year.to_string();
    let value = match n {
        Some(n) if digits.len() as u64 > n => digits[digits.len() - n as usize..].parse().unwrap_or(0),
        _ => year,
    };
    number(m, value, presentation, language)
}

/// The fraction's digits of a seconds value ("456" of 6.456; "" when it is whole).
fn fraction_digits(second: &Decimal) -> String {
    let text = second.to_string();
    text.split_once('.').map(|(_, f)| f.to_owned()).unwrap_or_default()
}

/// Fractional seconds (F&O 3.1 section 9.8.4.5): the pattern's mandatory digits, widened to the least width from
/// the left; as many digits as its digits allow, widened to the most width - all of the value's when the pattern is
/// one digit and no finite most is given. Excess digits are cut (not rounded), then zeros past the mandatory ones.
fn fraction(m: &Marker, presentation: &Presentation, second: &Decimal) -> String {
    let pattern = match presentation {
        Presentation::Token(Token::Digits(p)) => p.clone(),
        _ => DigitPattern::one(),
    };
    let mut mandatory = pattern.mandatory() as u64;
    let mut optional = pattern.optional() as u64;
    let single = pattern.signs.len() == 1;
    if let Some(min) = m.width.min.filter(|&min| min > mandatory) {
        let converted = optional.min(min - mandatory);
        optional -= converted;
        mandatory = min;
    }
    if let Some(max) = m.width.max.filter(|&max| max > mandatory + optional) {
        optional = max - mandatory;
    }
    let limit = if single && m.width.max.is_none() { u64::MAX } else { mandatory + optional };
    let mut digits: Vec<u8> = fraction_digits(second).bytes().map(|b| b.wrapping_sub(b'0')).collect();
    if digits.len() as u64 > limit {
        digits.truncate(limit as usize);
    }
    while digits.len() as u64 > mandatory && digits.last() == Some(&0) {
        digits.pop();
    }
    while (digits.len() as u64) < mandatory {
        digits.push(0);
    }
    // The grouping separators, by the digit signs before them (increasing: two are never next to each other):
    // regular ones repeat to the right.
    let mut positions: Vec<(usize, char)> = Vec::new();
    let mut before = 0;
    for sign in &pattern.signs {
        match sign {
            Sign::Separator(c) => positions.push((before, *c)),
            _ => before += 1,
        }
    }
    let at = |position: usize| positions.binary_search_by_key(&position, |&(p, _)| p).ok().map(|k| positions[k].1);
    let regular = match positions.first() {
        Some(&(size, c)) if size > 0 => {
            positions.iter().all(|&(p, ch)| ch == c && p.is_multiple_of(size)) && (1..).map(|k| k * size).take_while(|&p| p < before).all(|p| at(p).is_some())
        }
        _ => false,
    };
    let mut out = String::with_capacity(digits.len() * 2);
    for (i, &d) in digits.iter().enumerate() {
        if i > 0 {
            let separator = if regular { positions.first().filter(|&&(size, _)| i.is_multiple_of(size)).map(|&(_, c)| c) } else { at(i) };
            if let Some(c) = separator {
                out.push(c);
            }
        }
        out.push(char::from_u32(pattern.zero as u32 + u32::from(d)).unwrap_or(pattern.zero));
    }
    out
}

/// n's digits in the family of zero, padded with zeros to width.
fn family_digits(n: u64, zero: char, width: usize) -> String {
    let digits = n.to_string();
    let mut out: String = std::iter::repeat_n(zero, width.saturating_sub(digits.len())).collect();
    out.extend(digits.bytes().map(|b| char::from_u32(zero as u32 + u32::from(b - b'0')).unwrap_or(zero)));
    out
}

/// A timezone offset (F&O 3.1 section 9.8.4.6) as a decimal digit pattern asks: one or two digits for the hours,
/// with :mm when the minutes are not zero; hours and minutes around the one grouping separator; three or four
/// digits for hhmm. Other patterns take 01:01.
fn offset(tz: i16, pattern: &DigitPattern) -> String {
    let sign = if tz < 0 { '-' } else { '+' };
    let (hours, minutes) = (u64::from(tz.unsigned_abs() / 60), u64::from(tz.unsigned_abs() % 60));
    let separators: Vec<(usize, char)> = pattern.signs.iter().enumerate().filter_map(|(i, s)| if let Sign::Separator(c) = s { Some((i, *c)) } else { None }).collect();
    let mandatory = |signs: &[Sign]| signs.iter().filter(|s| **s == Sign::Mandatory).count();
    let digit_signs = pattern.mandatory() + pattern.optional();
    match separators.as_slice() {
        [(at, c)] => {
            let (before, after) = pattern.signs.split_at(*at);
            format!("{sign}{}{c}{}", family_digits(hours, pattern.zero, mandatory(before)), family_digits(minutes, pattern.zero, mandatory(after).max(2)))
        }
        [] if digit_signs <= 2 => {
            let mut out = format!("{sign}{}", family_digits(hours, pattern.zero, pattern.mandatory()));
            if minutes != 0 {
                out.push(':');
                out.push_str(&family_digits(minutes, pattern.zero, 2));
            }
            out
        }
        [] if digit_signs <= 4 => format!("{sign}{}", family_digits(hours * 100 + minutes, pattern.zero, pattern.mandatory())),
        _ => offset(tz, &offset_pattern()),
    }
}

/// The military timezone letter of a whole-hour offset from -12 to 12: Z, A to M without J east, N to Y west.
fn military(tz: i16) -> Option<char> {
    if tz % 60 != 0 {
        return None;
    }
    let letter = |base: char, k: i16| char::from_u32(base as u32 + k as u32);
    match tz / 60 {
        0 => Some('Z'),
        h @ 1..=9 => letter('A', h - 1),
        h @ 10..=12 => letter('K', h - 10),
        h @ -12..=-1 => letter('N', -h - 1),
        _ => None,
    }
}

/// Z and z: nothing for a value without a timezone (but J for military letters); z puts GMT in front. Padded to the
/// least width, never shortened.
fn timezone(m: &Marker, presentation: &Presentation, tz: Option<i16>) -> String {
    let Some(tz) = tz else {
        return if *presentation == Presentation::Military { "J".into() } else { String::new() };
    };
    let body = match presentation {
        Presentation::Military => military(tz).map_or_else(|| offset(tz, &offset_pattern()), String::from),
        Presentation::Token(Token::Digits(_)) if m.second == Some('t') && tz == 0 => "Z".into(),
        Presentation::Token(Token::Digits(p)) => offset(tz, p),
        _ => offset(tz, &offset_pattern()),
    };
    pad(if m.component == 'z' { format!("GMT{body}") } else { body }, m.width.min)
}
