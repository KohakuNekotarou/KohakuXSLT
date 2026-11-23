//! Duration values (XSD 1.1 Part 2 sections 3.3.6, 3.4.26, 3.4.27; F&O 3.1 section 9.7.1): an integer number of
//! months and a decimal number of seconds, of the same sign. A yearMonthDuration's seconds and a dayTimeDuration's
//! months are zero.

use super::datetime::DateTimeError;
use super::types::Type;
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DurationValue {
    pub months: i64,
    pub seconds: Decimal,
}

impl DurationValue {
    pub fn is_negative(&self) -> bool {
        self.months < 0 || self.seconds.sign() < 0
    }
}

/// One numeral of a duration and its designator: the digits, and the fraction's digits (seconds only).
struct Field<'a> {
    digits: &'a str,
    fraction: &'a str,
    designator: u8,
}

/// The numerals of text after "P" (or "-P"), each followed by its designator, and where "T" was among them.
fn fields(text: &str) -> Option<(Vec<Field<'_>>, Option<usize>)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut time_at = None;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'T' {
            if time_at.is_some() {
                return None;
            }
            time_at = Some(out.len());
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let digits = &text[start..i];
        let mut fraction = "";
        if bytes.get(i) == Some(&b'.') {
            let fraction_start = i + 1;
            i = fraction_start;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            fraction = &text[fraction_start..i];
            if fraction.is_empty() {
                return None;
            }
        }
        let designator = *bytes.get(i)?;
        if digits.is_empty() {
            return None;
        }
        out.push(Field { digits, fraction, designator });
        i += 1;
    }
    Some((out, time_at))
}

/// The value of text (white space already collapsed) as a value of the duration type ty: FORG0001 for a form that is
/// not ty's (a yearMonthDuration has only years and months, a dayTimeDuration no years or months), FODT0002 for a
/// number of months past an i64.
pub fn parse_duration(text: &str, ty: Type) -> Result<DurationValue, DateTimeError> {
    let invalid = DateTimeError::Invalid;
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let body = rest.strip_prefix('P').ok_or(invalid)?;
    let (fields, time_at) = fields(body).ok_or(invalid)?;
    if fields.is_empty() || time_at == Some(fields.len()) {
        return Err(invalid); // "P", "PT", "P1YT": no field, or nothing after T
    }
    // The order of designators: Y M D before T, H M S after it, each at most once.
    const DATE_ORDER: [u8; 3] = *b"YMD";
    const TIME_ORDER: [u8; 3] = *b"HMS";
    let mut date_next = 0;
    let mut time_next = 0;
    let mut months: Option<i64> = Some(0);
    let mut seconds = Decimal::default();
    for (i, field) in fields.iter().enumerate() {
        let in_time = time_at.is_some_and(|t| i >= t);
        let order: &[u8] = if in_time { &TIME_ORDER } else { &DATE_ORDER };
        let next = if in_time { &mut time_next } else { &mut date_next };
        let position = order[*next..].iter().position(|&d| d == field.designator).ok_or(invalid)? + *next;
        *next = position + 1;
        if !field.fraction.is_empty() && !(in_time && field.designator == b'S') {
            return Err(invalid); // only the seconds may have a fraction
        }
        let year_month = !in_time && matches!(field.designator, b'Y' | b'M');
        match ty {
            Type::YearMonthDuration if !year_month => return Err(invalid),
            Type::DayTimeDuration if year_month => return Err(invalid),
            _ => {}
        }
        if year_month {
            let n: Option<i64> = field.digits.parse().ok();
            let add = if field.designator == b'Y' { n.and_then(|n| n.checked_mul(12)) } else { n };
            months = months.and_then(|m| add.and_then(|a| m.checked_add(a)));
            continue;
        }
        let unit: i64 = match (in_time, field.designator) {
            (false, _) => 86_400, // D
            (true, b'H') => 3600,
            (true, b'M') => 60,
            _ => 1,
        };
        let value = if field.fraction.is_empty() {
            Decimal::from(Integer::parse(field.digits).ok_or(invalid)?)
        } else {
            // Trailing zeros dropped here, once, rather than by the decimal one division at a time.
            let kept = field.fraction.trim_end_matches('0');
            let text = if kept.is_empty() { field.digits.to_owned() } else { format!("{}.{kept}", field.digits) };
            Decimal::parse(&text).ok_or(invalid)?
        };
        seconds = &seconds + &(&value * &Decimal::from(unit));
    }
    let months = months.ok_or(DateTimeError::Overflow)?;
    Ok(if negative { DurationValue { months: -months, seconds: -&seconds } } else { DurationValue { months, seconds } })
}

/// duYearMonthCanonicalFragmentMap: nYnM, nY, or nM (0M for none).
fn push_year_month(out: &mut String, months: u64) {
    let (years, rest) = (months / 12, months % 12);
    if years != 0 {
        out.push_str(&format!("{years}Y"));
    }
    if rest != 0 || years == 0 {
        out.push_str(&format!("{rest}M"));
    }
}

/// duDayTimeCanonicalFragmentMap: nD, then T and nH, nM, nS for those not zero (T0S for none).
fn push_day_time(out: &mut String, seconds: &Decimal) {
    if seconds.sign() == 0 {
        out.push_str("T0S");
        return;
    }
    let day = Decimal::from(86_400);
    let days = Decimal::integer_divide(seconds, &day).unwrap_or_default();
    let rest = Decimal::modulo(seconds, &day).unwrap_or_default();
    let hours = Decimal::integer_divide(&rest, &Decimal::from(3600)).unwrap_or_default();
    let rest = Decimal::modulo(&rest, &Decimal::from(3600)).unwrap_or_default();
    let minutes = Decimal::integer_divide(&rest, &Decimal::from(60)).unwrap_or_default();
    let rest = Decimal::modulo(&rest, &Decimal::from(60)).unwrap_or_default();
    if days.sign() != 0 {
        out.push_str(&format!("{days}D"));
    }
    if hours.sign() == 0 && minutes.sign() == 0 && rest.sign() == 0 {
        return;
    }
    out.push('T');
    if hours.sign() != 0 {
        out.push_str(&format!("{hours}H"));
    }
    if minutes.sign() != 0 {
        out.push_str(&format!("{minutes}M"));
    }
    if rest.sign() != 0 {
        out.push_str(&format!("{rest}S"));
    }
}

/// The canonical form of v as a value of the duration type ty (XSD 1.1 Part 2 appendix D.3.3: durationCanonicalMap,
/// yearMonthDurationCanonicalMap, dayTimeDurationCanonicalMap).
pub fn format_duration(v: &DurationValue, ty: Type) -> String {
    let mut out = String::new();
    if v.is_negative() {
        out.push('-');
    }
    out.push('P');
    let months = v.months.unsigned_abs();
    let seconds = if v.seconds.sign() < 0 { -&v.seconds } else { v.seconds.clone() };
    match ty {
        Type::YearMonthDuration => push_year_month(&mut out, months),
        Type::DayTimeDuration => push_day_time(&mut out, &seconds),
        _ => {
            if months != 0 {
                push_year_month(&mut out, months);
            }
            if months == 0 || seconds.sign() != 0 {
                push_day_time(&mut out, &seconds);
            }
        }
    }
    out
}
