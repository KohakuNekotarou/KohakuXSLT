//! Calendars and the names of date components (F&O 3.1 section 9.8.4.8): the Gregorian calendar (AD, or CE) and
//! ISO 8601's. Weeks and days follow ISO 8601 in each: Monday is day 1, week 1 of a year is the week that holds its
//! first Thursday, and a week belongs to the month its Thursday is in.

use super::Language;
use crate::xdm::datetime::{civil_from_days, days_from_civil};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calendar {
    Ad,
    Ce,
    Iso,
}

/// The era a calendar counts a year in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    Ad,
    Bc,
    Ce,
    Bce,
    /// ISO 8601: no sign.
    IsoPositive,
    /// ISO 8601: a minus sign.
    IsoNegative,
}

/// The day of the week: 1 is Monday, 7 Sunday.
pub fn iso_weekday(year: i64, month: u8, day: u8) -> u8 {
    // 1970-01-01, day 0, was a Thursday.
    ((days_from_civil(year, month, day) + 3).rem_euclid(7) + 1) as u8
}

/// The day of the year, from 1.
pub fn day_in_year(year: i64, month: u8, day: u8) -> u32 {
    (days_from_civil(year, month, day) - days_from_civil(year, 1, 1) + 1) as u32
}

/// The Thursday of the Monday-to-Sunday week the date is in.
fn thursday_of(year: i64, month: u8, day: u8) -> (i64, u8, u8) {
    let thursday = days_from_civil(year, month, day) - i128::from(iso_weekday(year, month, day)) + 4;
    let (y, m, d) = civil_from_days(thursday);
    (i64::try_from(y).unwrap_or(year), m, d)
}

/// The week of the year (ISO 8601): the week of the year's first Thursday is 1.
pub fn iso_week(year: i64, month: u8, day: u8) -> u32 {
    let (y, m, d) = thursday_of(year, month, day);
    (day_in_year(y, m, d) - 1) / 7 + 1
}

/// The week of the month: weeks belong to the month of their Thursday, and are counted from 1 within it.
pub fn week_in_month(year: i64, month: u8, day: u8) -> u32 {
    let (_, _, d) = thursday_of(year, month, day);
    u32::from(d - 1) / 7 + 1
}

/// The year the calendar counts the date in, without a sign (the Y component), and its era. The Gregorian
/// calendar has no year zero: the lexical year 0000 is 1 BC, -0001 is 2 BC; ISO 8601's years are the lexical ones.
pub fn year_and_era(calendar: Calendar, year: i64) -> (u64, Era) {
    match calendar {
        Calendar::Ad | Calendar::Ce => {
            let (after, before) = if calendar == Calendar::Ad { (Era::Ad, Era::Bc) } else { (Era::Ce, Era::Bce) };
            if year >= 1 { (year.unsigned_abs(), after) } else { ((1 - i128::from(year)) as u64, before) }
        }
        Calendar::Iso => (year.unsigned_abs(), if year < 0 { Era::IsoNegative } else { Era::IsoPositive }),
    }
}

/// A name of a component: in full, and the conventional short form when the language has one (None: shortened by
/// cutting it).
pub struct Name {
    pub full: &'static str,
    pub short: Option<&'static str>,
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

fn english(full: &'static str) -> Name {
    Name { full, short: None }
}

/// The month's name (1 is January).
pub fn month_name(month: u8, language: Language) -> Name {
    match language {
        Language::En | Language::Ja => english(MONTHS[usize::from(month.clamp(1, 12)) - 1]),
    }
}

/// The weekday's name (1 is Monday).
pub fn day_name(weekday: u8, language: Language) -> Name {
    match language {
        Language::En | Language::Ja => english(DAYS[usize::from(weekday.clamp(1, 7)) - 1]),
    }
}

/// Before noon or after.
pub fn half_day_name(afternoon: bool, language: Language) -> Name {
    match language {
        Language::En | Language::Ja => english(if afternoon { "pm" } else { "am" }),
    }
}

pub fn era_name(era: Era, language: Language) -> Name {
    match language {
        Language::En | Language::Ja => english(match era {
            Era::Ad => "ad",
            Era::Bc => "bc",
            Era::Ce => "ce",
            Era::Bce => "bce",
            Era::IsoPositive => "",
            Era::IsoNegative => "-",
        }),
    }
}

pub fn calendar_name(calendar: Calendar, language: Language) -> Name {
    match language {
        Language::En | Language::Ja => english(match calendar {
            Calendar::Ad | Calendar::Ce => "gregorian",
            Calendar::Iso => "iso",
        }),
    }
}
