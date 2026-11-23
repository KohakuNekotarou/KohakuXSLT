//! Calendars and the names of date components (F&O 3.1 section 9.8.4.8): the Gregorian calendar (AD, or CE), ISO
//! 8601's, and the Japanese one (JE: its era names and the years counted in them). Weeks and days follow ISO 8601 in
//! each: Monday is day 1, week 1 of a year is the week that holds its first Thursday, and a week belongs to the
//! month its Thursday is in. Names are English or Japanese.

use super::Language;
use crate::xdm::datetime::{civil_from_days, days_from_civil};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calendar {
    Ad,
    Ce,
    Iso,
    Japanese,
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
    /// An index into JAPANESE_ERAS.
    Japanese(usize),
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

/// A Japanese era: the calendar year its count starts from (its year 1), the first day this processor names with
/// it, its names in English and Japanese, and its Japanese one-character form.
struct JapaneseEra {
    counted_from: i64,
    first_day: (i64, u8, u8),
    english: &'static str,
    japanese: &'static str,
    short: &'static str,
}

/// The eras from the day Japan took up the Gregorian calendar, 1873-01-01 (Meiji 6).
const JAPANESE_ERAS: [JapaneseEra; 5] = [
    JapaneseEra { counted_from: 1868, first_day: (1873, 1, 1), english: "meiji", japanese: "\u{660E}\u{6CBB}", short: "\u{660E}" },
    JapaneseEra { counted_from: 1912, first_day: (1912, 7, 30), english: "taisho", japanese: "\u{5927}\u{6B63}", short: "\u{5927}" },
    JapaneseEra { counted_from: 1926, first_day: (1926, 12, 25), english: "showa", japanese: "\u{662D}\u{548C}", short: "\u{662D}" },
    JapaneseEra { counted_from: 1989, first_day: (1989, 1, 8), english: "heisei", japanese: "\u{5E73}\u{6210}", short: "\u{5E73}" },
    JapaneseEra { counted_from: 2019, first_day: (2019, 5, 1), english: "reiwa", japanese: "\u{4EE4}\u{548C}", short: "\u{4EE4}" },
];

/// The Japanese era of the date and the year in it; None before 1873-01-01 (the lunisolar calendar's days do not
/// match the Gregorian ones).
pub fn japanese_era(year: i64, month: u8, day: u8) -> Option<(usize, i64)> {
    let index = JAPANESE_ERAS.iter().rposition(|era| era.first_day <= (year, month, day))?;
    Some((index, year - JAPANESE_ERAS[index].counted_from + 1))
}

/// The year the calendar counts the date in, without a sign (the Y component), and its era. The Gregorian
/// calendar has no year zero: the lexical year 0000 is 1 BC, -0001 is 2 BC; ISO 8601's years are the lexical ones.
/// A date before the Japanese calendar's first day is counted in AD.
pub fn year_and_era(calendar: Calendar, year: i64, month: u8, day: u8) -> (u64, Era) {
    match calendar {
        Calendar::Ad | Calendar::Ce => {
            let (after, before) = if calendar == Calendar::Ad { (Era::Ad, Era::Bc) } else { (Era::Ce, Era::Bce) };
            if year >= 1 { (year.unsigned_abs(), after) } else { ((1 - i128::from(year)) as u64, before) }
        }
        Calendar::Iso => (year.unsigned_abs(), if year < 0 { Era::IsoNegative } else { Era::IsoPositive }),
        Calendar::Japanese => match japanese_era(year, month, day) {
            Some((index, era_year)) => (era_year.unsigned_abs(), Era::Japanese(index)),
            None => year_and_era(Calendar::Ad, year, month, day),
        },
    }
}

/// A name of a component: in full, and the conventional short form when the language has one (None: shortened by
/// cutting it); English names take the case asked for, Japanese ones stay as they are.
pub struct Name {
    pub full: &'static str,
    pub short: Option<&'static str>,
    pub cased: bool,
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// 1 to 12 and U+6708 (month).
const MONTHS_JA: [&str; 12] = [
    "1\u{6708}",
    "2\u{6708}",
    "3\u{6708}",
    "4\u{6708}",
    "5\u{6708}",
    "6\u{6708}",
    "7\u{6708}",
    "8\u{6708}",
    "9\u{6708}",
    "10\u{6708}",
    "11\u{6708}",
    "12\u{6708}",
];

const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

/// Monday to Sunday, each its one character and U+66DC U+65E5 (weekday).
const DAYS_JA: [(&str, &str); 7] = [
    ("\u{6708}\u{66DC}\u{65E5}", "\u{6708}"),
    ("\u{706B}\u{66DC}\u{65E5}", "\u{706B}"),
    ("\u{6C34}\u{66DC}\u{65E5}", "\u{6C34}"),
    ("\u{6728}\u{66DC}\u{65E5}", "\u{6728}"),
    ("\u{91D1}\u{66DC}\u{65E5}", "\u{91D1}"),
    ("\u{571F}\u{66DC}\u{65E5}", "\u{571F}"),
    ("\u{65E5}\u{66DC}\u{65E5}", "\u{65E5}"),
];

const SEIREKI: &str = "\u{897F}\u{66A6}";
const KIGENZEN: &str = "\u{7D00}\u{5143}\u{524D}";

fn english(full: &'static str) -> Name {
    Name { full, short: None, cased: true }
}

fn japanese(full: &'static str, short: Option<&'static str>) -> Name {
    Name { full, short, cased: false }
}

/// The month's name (1 is January).
pub fn month_name(month: u8, language: Language) -> Name {
    let i = usize::from(month.clamp(1, 12)) - 1;
    match language {
        Language::En => english(MONTHS[i]),
        Language::Ja => japanese(MONTHS_JA[i], None),
    }
}

/// The weekday's name (1 is Monday).
pub fn day_name(weekday: u8, language: Language) -> Name {
    let i = usize::from(weekday.clamp(1, 7)) - 1;
    match language {
        Language::En => english(DAYS[i]),
        Language::Ja => japanese(DAYS_JA[i].0, Some(DAYS_JA[i].1)),
    }
}

/// Before noon or after.
pub fn half_day_name(afternoon: bool, language: Language) -> Name {
    match language {
        Language::En => english(if afternoon { "pm" } else { "am" }),
        Language::Ja => japanese(if afternoon { "\u{5348}\u{5F8C}" } else { "\u{5348}\u{524D}" }, None),
    }
}

pub fn era_name(era: Era, language: Language) -> Name {
    match (era, language) {
        (Era::Japanese(i), Language::En) => english(JAPANESE_ERAS[i].english),
        (Era::Japanese(i), Language::Ja) => japanese(JAPANESE_ERAS[i].japanese, Some(JAPANESE_ERAS[i].short)),
        (Era::Ad | Era::Ce, Language::Ja) => japanese(SEIREKI, None),
        (Era::Bc | Era::Bce, Language::Ja) => japanese(KIGENZEN, None),
        (Era::IsoPositive, _) => english(""),
        (Era::IsoNegative, _) => english("-"),
        (Era::Ad, Language::En) => english("ad"),
        (Era::Bc, Language::En) => english("bc"),
        (Era::Ce, Language::En) => english("ce"),
        (Era::Bce, Language::En) => english("bce"),
    }
}

pub fn calendar_name(calendar: Calendar, language: Language) -> Name {
    match (calendar, language) {
        (Calendar::Ad | Calendar::Ce, Language::En) => english("gregorian"),
        (Calendar::Iso, Language::En) => english("iso"),
        (Calendar::Japanese, Language::En) => english("japanese"),
        (Calendar::Ad | Calendar::Ce, Language::Ja) => japanese(SEIREKI, None),
        (Calendar::Iso, Language::Ja) => japanese("ISO", None),
        (Calendar::Japanese, Language::Ja) => japanese("\u{548C}\u{66A6}", None),
    }
}
