//! Date/time values (XSD 1.1 Part 2 sections 3.3.7-3.3.14 and appendix D; F&O 3.1 section 9.2): the seven properties
//! of dateTime, dateTimeStamp, date, time and the five g types, which are year, month, day, hour, minute, second and
//! timezone. A type's absent properties hold the values of the templates F&O 3.1 section 9.4 compares with
//! (1972-12-31, 00:00:00, a month's first day), so every value has a starting instant; which properties a type writes
//! is the type's. The calendar is the proleptic Gregorian one with a year 0 (XSD 1.1: 0000 is 1 BCE).

use super::types::Type;
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateTimeValue {
    pub year: i64,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    /// 0 <= second < 60.
    pub second: Decimal,
    /// Minutes east of UTC, -840..=840; None when there is no timezone.
    pub timezone: Option<i16>,
}

/// Why a lexical form gives no value: it is not the type's form (FORG0001), or a number in it is past what this
/// processor holds (FODT0001 for a date/time, FODT0002 for a duration).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateTimeError {
    Invalid,
    Overflow,
}

/// The year of the templates (a leap year: --02-29 has a starting instant).
pub const REFERENCE_YEAR: i64 = 1972;

/// The largest timezone offset in minutes (14:00).
pub const MAX_TIMEZONE: i16 = 840;

pub fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i64, month: u8) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to year-month-day (a valid date).
pub fn days_from_civil(year: i64, month: u8, day: u8) -> i128 {
    // The year from March (the leap day last), in 400-year eras.
    let y = i128::from(year) - i128::from(month <= 2);
    let era_start = if y >= 0 { y } else { y - 399 };
    let era = era_start / 400;
    let year_of_era = y - era * 400;
    let m = i128::from(month);
    let month_from_march = if m > 2 { m - 3 } else { m + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + i128::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// days_from_civil(0, 1, 1): 0000-01-01 is this many days before 1970-01-01.
const YEAR_ZERO_DAYS: i128 = 719_528;

/// The dates this processor holds (an implementation-defined limit, F&O 3.1 section 9.1.1): those at most i64::MAX
/// days from 0000-01-01 either way, -25252734927766555-06-07 to 25252734927766554-07-27 (the W3C tests' limit).
pub fn date_in_range(year: i64, month: u8, day: u8) -> bool {
    (days_from_civil(year, month, day) + YEAR_ZERO_DAYS).abs() <= i128::from(i64::MAX)
}

/// The date days after 1970-01-01: year (it may be past what an i64 holds), month, day.
pub fn civil_from_days(days: i128) -> (i128, u8, u8) {
    let z = days + 719_468;
    let era_start = if z >= 0 { z } else { z - 146_096 };
    let era = era_start / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u8;
    let month_number = if mp < 10 { mp + 3 } else { mp - 9 };
    let month = month_number as u8;
    (year_of_era + era * 400 + i128::from(month <= 2), month, day)
}

/// A point on the timeline: whole seconds from 1970-01-01T00:00:00Z, and the fraction of a second (0 <= fraction <
/// 1). Instants order as the times they stand for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Instant {
    pub seconds: i128,
    pub fraction: Decimal,
}

impl DateTimeValue {
    /// The value's starting instant, its timezone - or implicit_timezone when it has none - taken off (what F&O 3.1
    /// section 9.4 compares and section 9.7 subtracts).
    pub fn instant(&self, implicit_timezone: i16) -> Instant {
        let whole = self.second.to_integer().as_i64().unwrap_or(0);
        let offset = i128::from(self.timezone.unwrap_or(implicit_timezone));
        let seconds = days_from_civil(self.year, self.month, self.day) * 86_400
            + i128::from(self.hour) * 3600
            + i128::from(self.minute) * 60
            + i128::from(whole)
            - offset * 60;
        Instant { seconds, fraction: &self.second - &Decimal::from(whole) }
    }

    /// The value months later (XSD 1.1 Part 2 appendix E.3.3, dateTimePlusDuration with months only): the month
    /// moved, the day pinned to the new month's last when it has fewer, the time and timezone kept. Overflow past the
    /// dates held.
    pub fn plus_months(&self, months: i64) -> Result<DateTimeValue, DateTimeError> {
        let total = i128::from(self.year) * 12 + i128::from(self.month) - 1 + i128::from(months);
        let year = i64::try_from(total.div_euclid(12)).map_err(|_| DateTimeError::Overflow)?;
        let month = (total.rem_euclid(12) + 1) as u8;
        let day = self.day.min(days_in_month(year, month));
        if !date_in_range(year, month, day) {
            return Err(DateTimeError::Overflow);
        }
        Ok(DateTimeValue { year, month, day, ..self.clone() })
    }

    /// The value seconds later (dateTimePlusDuration with seconds only): the local time moved, seconds carried into
    /// minutes, hours and days, the timezone kept. Overflow past the dates held.
    pub fn plus_seconds(&self, seconds: &Decimal) -> Result<DateTimeValue, DateTimeError> {
        let day_start = (days_from_civil(self.year, self.month, self.day) + YEAR_ZERO_DAYS) * 86_400;
        let local = day_start + i128::from(self.hour) * 3600 + i128::from(self.minute) * 60;
        let total = &(&Decimal::from(Integer::from_i128(local)) + &self.second) + seconds;
        let whole = total.floor();
        let fraction = &total - &whole;
        let whole = whole.to_integer().to_i128().ok_or(DateTimeError::Overflow)?;
        let (days, second_of_day) = (whole.div_euclid(86_400) - YEAR_ZERO_DAYS, whole.rem_euclid(86_400));
        let (year, month, day) = civil_from_days(days);
        let year = i64::try_from(year).map_err(|_| DateTimeError::Overflow)?;
        if !date_in_range(year, month, day) {
            return Err(DateTimeError::Overflow);
        }
        let (hour, minute) = ((second_of_day / 3600) as u8, (second_of_day % 3600 / 60) as u8);
        let second = &Decimal::from((second_of_day % 60) as i64) + &fraction;
        Ok(DateTimeValue { year, month, day, hour, minute, second, timezone: self.timezone })
    }

    /// The time of day seconds later, wrapping round midnight (F&O 3.1 section 9.7.13): the day the template's.
    pub fn time_plus_seconds(&self, seconds: &Decimal) -> DateTimeValue {
        // Whole days do not move a time of day: only what is left of one is added.
        let within_day = Decimal::modulo(seconds, &Decimal::from(86_400)).unwrap_or_default();
        let moved = self.plus_seconds(&within_day).unwrap_or_else(|_| self.clone());
        DateTimeValue { year: REFERENCE_YEAR, month: 12, day: 31, ..moved }
    }

    /// The seconds from other's starting instant to this one's, both in implicit_timezone when they have none (F&O 3.1
    /// sections 9.7.2-9.7.4).
    pub fn seconds_since(&self, other: &DateTimeValue, implicit_timezone: i16) -> Decimal {
        let (a, b) = (self.instant(implicit_timezone), other.instant(implicit_timezone));
        &Decimal::from(Integer::from_i128(a.seconds - b.seconds)) + &(&a.fraction - &b.fraction)
    }
}

// --- Lexical forms ---

/// A cursor over a lexical form (ASCII; anything else is not a date/time form).
struct Lexer<'a> {
    bytes: &'a [u8],
    at: usize,
    /// A number was past what the processor holds.
    overflow: bool,
}

impl Lexer<'_> {
    fn eat(&mut self, c: u8) -> bool {
        if self.bytes.get(self.at) == Some(&c) {
            self.at += 1;
            return true;
        }
        false
    }

    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }

    /// Exactly two digits.
    fn two_digits(&mut self) -> Option<u8> {
        let (a, b) = (*self.bytes.get(self.at)?, *self.bytes.get(self.at + 1)?);
        if !a.is_ascii_digit() || !b.is_ascii_digit() {
            return None;
        }
        self.at += 2;
        Some((a - b'0') * 10 + (b - b'0'))
    }

    /// yearFrag: '-'? four or more digits, no leading zero past four.
    fn year(&mut self) -> Option<i64> {
        let negative = self.eat(b'-');
        let start = self.at;
        let mut value: Option<i64> = Some(0);
        while let Some(&c) = self.bytes.get(self.at).filter(|c| c.is_ascii_digit()) {
            value = value.and_then(|v| v.checked_mul(10)).and_then(|v| v.checked_add(i64::from(c - b'0')));
            self.at += 1;
        }
        let digits = self.at - start;
        if digits < 4 || (digits > 4 && self.bytes[start] == b'0') {
            return None;
        }
        match value {
            Some(v) => Some(if negative { -v } else { v }),
            None => {
                self.overflow = true;
                Some(0)
            }
        }
    }

    /// monthFrag: 01-12.
    fn month(&mut self) -> Option<u8> {
        self.two_digits().filter(|m| (1..=12).contains(m))
    }

    /// dayFrag: 01-31 (whether the month has it is checked once the year and month are known).
    fn day(&mut self) -> Option<u8> {
        self.two_digits().filter(|d| (1..=31).contains(d))
    }

    /// hh:mm:ss(.s+)? or 24:00:00(.0+)?: hour, minute, second, and whether it was the end of the day.
    fn time(&mut self) -> Option<(u8, u8, Decimal, bool)> {
        let hour = self.two_digits()?;
        if !self.eat(b':') {
            return None;
        }
        let minute = self.two_digits().filter(|m| *m < 60)?;
        if !self.eat(b':') {
            return None;
        }
        let whole = self.two_digits().filter(|s| *s < 60)?;
        let mut second = Decimal::from(i64::from(whole));
        let mut fraction_zero = true;
        if self.eat(b'.') {
            let start = self.at;
            while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
                self.at += 1;
            }
            if self.at == start {
                return None;
            }
            // Trailing zeros dropped here, once, rather than by the decimal one division at a time.
            let fraction = &self.bytes[start..self.at];
            let kept = fraction.iter().rposition(|&c| c != b'0').map_or(0, |i| i + 1);
            if kept > 0 {
                fraction_zero = false;
                let text = format!("{whole}.{}", std::str::from_utf8(&fraction[..kept]).ok()?);
                second = Decimal::parse(&text)?;
            }
        }
        if hour == 24 {
            return (minute == 0 && whole == 0 && fraction_zero).then(|| (0, 0, Decimal::default(), true));
        }
        (hour < 24).then_some((hour, minute, second, false))
    }

    /// timezoneFrag?: Z, or +hh:mm / -hh:mm up to 14:00. Some(None) when there is none.
    fn timezone(&mut self) -> Option<Option<i16>> {
        if self.done() {
            return Some(None);
        }
        if self.eat(b'Z') {
            return Some(Some(0));
        }
        let sign = if self.eat(b'+') {
            1
        } else if self.eat(b'-') {
            -1
        } else {
            return None;
        };
        let hours = self.two_digits()?;
        if !self.eat(b':') {
            return None;
        }
        let minutes = self.two_digits().filter(|m| *m < 60)?;
        let total = i16::from(hours) * 60 + i16::from(minutes);
        if total > MAX_TIMEZONE {
            return None;
        }
        Some(Some(sign * total))
    }
}

/// The value of text (white space already collapsed) as a value of the date/time type ty: FORG0001 for a form that
/// is not ty's (or a day its month does not have, or no timezone for dateTimeStamp), FODT0001 for a year past an i64.
pub fn parse_date_time(text: &str, ty: Type) -> Result<DateTimeValue, DateTimeError> {
    let mut lx = Lexer { bytes: text.as_bytes(), at: 0, overflow: false };
    let invalid = DateTimeError::Invalid;
    let mut v = DateTimeValue { year: REFERENCE_YEAR, month: 12, day: 31, hour: 0, minute: 0, second: Decimal::default(), timezone: None };
    let mut end_of_day = false;
    let primitive = ty.primitive();
    match primitive {
        Type::DateTime | Type::Date | Type::GYearMonth | Type::GYear => {
            v.year = lx.year().ok_or(invalid)?;
            (v.month, v.day) = (1, 1);
            if primitive != Type::GYear {
                if !lx.eat(b'-') {
                    return Err(invalid);
                }
                v.month = lx.month().ok_or(invalid)?;
            }
            if matches!(primitive, Type::DateTime | Type::Date) {
                if !lx.eat(b'-') {
                    return Err(invalid);
                }
                v.day = lx.day().ok_or(invalid)?;
            }
            if primitive == Type::DateTime {
                if !lx.eat(b'T') {
                    return Err(invalid);
                }
                let (h, m, s, end) = lx.time().ok_or(invalid)?;
                (v.hour, v.minute, v.second, end_of_day) = (h, m, s, end);
            }
        }
        Type::Time => {
            let (h, m, s, _) = lx.time().ok_or(invalid)?;
            (v.hour, v.minute, v.second) = (h, m, s);
        }
        Type::GMonthDay | Type::GMonth => {
            if !(lx.eat(b'-') && lx.eat(b'-')) {
                return Err(invalid);
            }
            v.month = lx.month().ok_or(invalid)?;
            v.day = 1;
            if primitive == Type::GMonthDay {
                if !lx.eat(b'-') {
                    return Err(invalid);
                }
                v.day = lx.day().ok_or(invalid)?;
            }
        }
        Type::GDay => {
            if !(lx.eat(b'-') && lx.eat(b'-') && lx.eat(b'-')) {
                return Err(invalid);
            }
            v.day = lx.day().ok_or(invalid)?;
        }
        _ => return Err(invalid),
    }
    v.timezone = lx.timezone().ok_or(invalid)?;
    if !lx.done() {
        return Err(invalid);
    }
    if v.day > days_in_month(v.year, v.month) && !lx.overflow {
        return Err(invalid);
    }
    if ty == Type::DateTimeStamp && v.timezone.is_none() {
        return Err(invalid);
    }
    if lx.overflow {
        return Err(DateTimeError::Overflow);
    }
    if end_of_day {
        // 24:00:00 is the first moment of the next day.
        let (year, month, day) = civil_from_days(days_from_civil(v.year, v.month, v.day) + 1);
        v.year = i64::try_from(year).map_err(|_| DateTimeError::Overflow)?;
        (v.month, v.day) = (month, day);
    }
    if !date_in_range(v.year, v.month, v.day) {
        return Err(DateTimeError::Overflow);
    }
    Ok(v)
}

fn push_two(out: &mut String, n: u8) {
    out.push(char::from(b'0' + n / 10));
    out.push(char::from(b'0' + n % 10));
}

/// yearCanonicalFragmentMap: four or more digits, a minus sign before a negative year.
fn push_year(out: &mut String, year: i64) {
    if year < 0 {
        out.push('-');
    }
    out.push_str(&format!("{:04}", year.unsigned_abs()));
}

/// secondCanonicalFragmentMap: two digits, and a fraction without trailing zeros.
fn push_second(out: &mut String, second: &Decimal) {
    let text = second.to_string();
    if text.find('.').unwrap_or(text.len()) < 2 {
        out.push('0');
    }
    out.push_str(&text);
}

/// timezoneCanonicalFragmentMap: Z for 0, else +hh:mm / -hh:mm.
pub fn push_timezone(out: &mut String, timezone: Option<i16>) {
    match timezone {
        None => {}
        Some(0) => out.push('Z'),
        Some(tz) => {
            out.push(if tz < 0 { '-' } else { '+' });
            let minutes = tz.unsigned_abs();
            push_two(out, (minutes / 60) as u8);
            out.push(':');
            push_two(out, (minutes % 60) as u8);
        }
    }
}

/// The canonical form of v as a value of the date/time type ty (XSD 1.1 Part 2 appendix D.3: the canonical mappings).
pub fn format_date_time(v: &DateTimeValue, ty: Type) -> String {
    let mut out = String::with_capacity(32);
    let primitive = ty.primitive();
    match primitive {
        Type::DateTime | Type::Date | Type::GYearMonth | Type::GYear => {
            push_year(&mut out, v.year);
            if primitive != Type::GYear {
                out.push('-');
                push_two(&mut out, v.month);
            }
            if matches!(primitive, Type::DateTime | Type::Date) {
                out.push('-');
                push_two(&mut out, v.day);
            }
            if primitive == Type::DateTime {
                out.push('T');
            }
        }
        Type::GMonthDay | Type::GMonth => {
            out.push_str("--");
            push_two(&mut out, v.month);
            if primitive == Type::GMonthDay {
                out.push('-');
                push_two(&mut out, v.day);
            }
        }
        Type::GDay => {
            out.push_str("---");
            push_two(&mut out, v.day);
        }
        _ => {}
    }
    if matches!(primitive, Type::DateTime | Type::Time) {
        push_two(&mut out, v.hour);
        out.push(':');
        push_two(&mut out, v.minute);
        out.push(':');
        push_second(&mut out, &v.second);
    }
    push_timezone(&mut out, v.timezone);
    out
}
