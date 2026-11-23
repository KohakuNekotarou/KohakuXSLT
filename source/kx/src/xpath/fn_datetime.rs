//! The functions on durations, dates and times (F&O 3.1): the components of durations (section 8.3) and of dates
//! and times (9.5), fn:dateTime (9.3), the timezone adjustments (9.6), fn:parse-ietf-date (9.9.1), and the current
//! date and time and the implicit timezone (15.3-15.6).

use super::context::FN_NAMESPACE;
use super::functions::{CallContext, FunctionLibrary, define, optional_atomic};
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::xdm::datetime::{DateTimeValue, MAX_TIMEZONE, REFERENCE_YEAR, parse_date_time, push_timezone};
use crate::xdm::duration::DurationValue;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

type Args = [Sequence];
type R = Result<Sequence, XPathError>;

fn integer(v: impl Into<i64>) -> Sequence {
    vec![Item::Atomic(Atomic::integer(Integer::from(v.into())))]
}

fn decimal(v: Decimal) -> Sequence {
    vec![Item::Atomic(Atomic::decimal(v))]
}

fn date_time_value(v: DateTimeValue, ty: Type) -> Sequence {
    vec![Item::Atomic(Atomic::date_time(v, ty))]
}

fn duration_of(arg: &[Item]) -> Option<&DurationValue> {
    optional_atomic(arg).and_then(Atomic::as_duration)
}

fn date_time_of(arg: &[Item]) -> Option<&DateTimeValue> {
    optional_atomic(arg).and_then(Atomic::as_date_time)
}

/// A timezone (minutes) as the xs:dayTimeDuration the timezone-from-* functions give; () for none.
fn timezone_value(timezone: Option<i16>) -> Sequence {
    timezone.map_or_else(Sequence::new, |tz| {
        vec![Item::Atomic(Atomic::duration(DurationValue { months: 0, seconds: Decimal::from(i64::from(tz) * 60) }, Type::DayTimeDuration))]
    })
}

// --- Components of durations (section 8.3): each of the sign of the duration ---

/// The seconds of a duration split as days, hours, minutes and seconds, each with the duration's sign (truncated).
fn split_seconds(seconds: &Decimal) -> (Integer, Integer, Integer, Decimal) {
    let part = |unit: i64| Decimal::from(unit);
    let days = Decimal::integer_divide(seconds, &part(86_400)).unwrap_or_default();
    let rest = Decimal::modulo(seconds, &part(86_400)).unwrap_or_default();
    let hours = Decimal::integer_divide(&rest, &part(3600)).unwrap_or_default();
    let rest = Decimal::modulo(&rest, &part(3600)).unwrap_or_default();
    let minutes = Decimal::integer_divide(&rest, &part(60)).unwrap_or_default();
    let rest = Decimal::modulo(&rest, &part(60)).unwrap_or_default();
    (days, hours, minutes, rest)
}

fn duration_component(args: &Args, pick: impl Fn(&DurationValue) -> Sequence) -> R {
    Ok(duration_of(&args[0]).map_or_else(Sequence::new, pick))
}

fn integer_of(v: Integer) -> Sequence {
    vec![Item::Atomic(Atomic::integer(v))]
}

// --- Components of dates and times (section 9.5) ---

fn date_time_component(args: &Args, pick: impl Fn(&DateTimeValue) -> Sequence) -> R {
    Ok(date_time_of(&args[0]).map_or_else(Sequence::new, pick))
}

// --- fn:dateTime (section 9.3) ---

/// fn:dateTime($arg1, $arg2): the date of $arg1 at the time of $arg2, the timezone either has (FORG0008 when both
/// have one and they differ).
fn date_time(_: &mut CallContext<'_>, args: &mut Args) -> R {
    let (Some(date), Some(time)) = (date_time_of(&args[0]), date_time_of(&args[1])) else {
        return Ok(Sequence::new());
    };
    let timezone = match (date.timezone, time.timezone) {
        (Some(a), Some(b)) if a != b => return Err(XPathError::new("FORG0008", "fn:dateTime was given a date and a time with different timezones")),
        (a, b) => a.or(b),
    };
    let v = DateTimeValue { hour: time.hour, minute: time.minute, second: time.second.clone(), timezone, ..date.clone() };
    Ok(date_time_value(v, Type::DateTime))
}

// --- Timezone adjustment (section 9.6) ---

/// The timezone to adjust to: the implicit one without the argument, none for (), else the duration's (FODT0003
/// unless it is a whole number of minutes from -PT14H to PT14H).
fn target_timezone(call: &CallContext<'_>, args: &Args) -> Result<Option<i16>, XPathError> {
    let Some(arg) = args.get(1) else {
        return Ok(Some(call.dynamic.implicit_timezone));
    };
    let Some(d) = duration_of(arg) else {
        return Ok(None);
    };
    let minutes = Decimal::divide(&d.seconds, &Decimal::from(60)).filter(Decimal::is_integer).and_then(|m| m.to_integer().as_i64());
    match minutes.and_then(|m| i16::try_from(m).ok()).filter(|m| m.abs() <= MAX_TIMEZONE) {
        Some(m) => Ok(Some(m)),
        None => Err(XPathError::new("FODT0003", "a timezone is a whole number of minutes from -PT14H to PT14H")),
    }
}

/// v adjusted to timezone: given it when it has none, its local value without one for none, else the same instant
/// in the new timezone.
fn adjust(v: &DateTimeValue, timezone: Option<i16>) -> Result<DateTimeValue, XPathError> {
    match (v.timezone, timezone) {
        (None, tz) => Ok(DateTimeValue { timezone: tz, ..v.clone() }),
        (Some(_), None) => Ok(DateTimeValue { timezone: None, ..v.clone() }),
        (Some(from), Some(to)) => {
            let moved = v.plus_seconds(&Decimal::from((i64::from(to) - i64::from(from)) * 60)).map_err(|_| XPathError::new("FODT0001", "the date is past the dates this processor holds"))?;
            Ok(DateTimeValue { timezone: Some(to), ..moved })
        }
    }
}

/// fn:adjust-dateTime-to-timezone, fn:adjust-date-to-timezone (a date: its starting instant adjusted, the time
/// dropped) and fn:adjust-time-to-timezone (a time on the template's day, the day dropped).
fn adjust_to_timezone(call: &mut CallContext<'_>, args: &mut Args, ty: Type) -> R {
    let timezone = target_timezone(call, args)?;
    let Some(v) = date_time_of(&args[0]) else {
        return Ok(Sequence::new());
    };
    let mut out = adjust(v, timezone)?;
    match ty {
        Type::Date => (out.hour, out.minute, out.second) = (0, 0, Decimal::default()),
        Type::Time => (out.year, out.month, out.day) = (REFERENCE_YEAR, 12, 31),
        _ => {}
    }
    Ok(date_time_value(out, ty))
}

// --- fn:parse-ietf-date (section 9.9.1) ---

/// A cursor over the input of fn:parse-ietf-date (case-insensitive ASCII).
struct Ietf<'a> {
    bytes: &'a [u8],
    at: usize,
}

const DAY_NAMES: [&str; 14] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const MONTH_NAMES: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
/// tzname and its offset in minutes; UTC before UT, so the longer is tried first.
const ZONE_NAMES: [(&str, i16); 11] =
    [("utc", 0), ("ut", 0), ("gmt", 0), ("est", -300), ("edt", -240), ("cst", -360), ("cdt", -300), ("mst", -420), ("mdt", -360), ("pst", -480), ("pdt", -420)];

impl Ietf<'_> {
    /// S: one or more of x09 x0A x0D x20; whether there was one.
    fn space(&mut self) -> bool {
        let start = self.at;
        while self.bytes.get(self.at).is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
        self.at > start
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.bytes.get(self.at) == Some(&c) {
            self.at += 1;
            return true;
        }
        false
    }

    /// The index of the first of words found here (case-insensitive), consumed.
    fn word(&mut self, words: &[&str]) -> Option<usize> {
        let rest = &self.bytes[self.at..];
        let i = words.iter().position(|w| rest.len() >= w.len() && rest[..w.len()].eq_ignore_ascii_case(w.as_bytes()))?;
        self.at += words[i].len();
        Some(i)
    }

    /// S where the grammar requires one.
    fn required_space(&mut self) -> Option<()> {
        self.space().then_some(())
    }

    /// From min to max digits: their value (saturated: a fraction of any length only has to be read past) and how
    /// many there were; fewer than min are not consumed.
    fn digits(&mut self, min: usize, max: usize) -> Option<(u32, usize)> {
        let start = self.at;
        let mut value = 0u32;
        while self.at - start < max && self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            value = value.saturating_mul(10).saturating_add(u32::from(self.bytes[self.at] - b'0'));
            self.at += 1;
        }
        let n = self.at - start;
        if n < min {
            self.at = start;
            return None;
        }
        Some((value, n))
    }

    /// dsep: S, or S? "-" S?.
    fn date_separator(&mut self) -> Option<()> {
        let spaced = self.space();
        if self.eat(b'-') {
            self.space();
            return Some(());
        }
        spaced.then_some(())
    }

    /// year: two digits (1900 added) or four.
    fn year(&mut self) -> Option<u32> {
        match self.digits(2, 4)? {
            (y, 2) => Some(1900 + y),
            (y, 4) => Some(y),
            _ => None,
        }
    }

    /// tzoffset: ("+" | "-") hours ":"? minutes?, the digits without a colon read as H, HH, HMM or HHMM.
    fn offset(&mut self) -> Option<i16> {
        let sign: i16 = if self.eat(b'+') {
            1
        } else if self.eat(b'-') {
            -1
        } else {
            return None;
        };
        let (first, n) = self.digits(1, 4)?;
        let (hours, minutes) = if n <= 2 && self.eat(b':') {
            (first, self.digits(2, 2).map_or(0, |(m, _)| m))
        } else {
            match n {
                1 | 2 => (first, 0),
                _ => (first / 100, first % 100),
            }
        };
        if minutes > 59 {
            return None;
        }
        Some(sign * (i16::try_from(hours * 60 + minutes).ok()?))
    }

    /// timezone: tzname | tzoffset (S? "(" S? tzname S? ")")? - an offset's name is ignored.
    fn timezone(&mut self) -> Option<i16> {
        if let Some(i) = self.word(&ZONE_NAMES.map(|z| z.0)) {
            return Some(ZONE_NAMES[i].1);
        }
        let offset = self.offset()?;
        let before = self.at;
        self.space();
        if self.eat(b'(') {
            self.space();
            self.word(&ZONE_NAMES.map(|z| z.0))?;
            self.space();
            if !self.eat(b')') {
                return None;
            }
        } else {
            self.at = before;
        }
        Some(offset)
    }

    /// time: hours ":" minutes (":" seconds)? (S? timezone)? - the seconds as their text, the timezone in minutes.
    fn time(&mut self) -> Option<(u32, u32, String, Option<i16>)> {
        let (hours, _) = self.digits(1, 2)?;
        if !self.eat(b':') {
            return None;
        }
        let (minutes, _) = self.digits(2, 2)?;
        let mut seconds = "00".to_owned();
        if self.eat(b':') {
            let start = self.at;
            self.digits(2, 2)?;
            if self.eat(b'.') {
                self.digits(1, usize::MAX)?;
            }
            seconds = String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned();
        }
        let before = self.at;
        self.space();
        let timezone = self.timezone();
        if timezone.is_none() {
            self.at = before;
        }
        Some((hours, minutes, seconds, timezone))
    }
}

/// What fn:parse-ietf-date reads: the fields of a dateTime, the seconds as their text, the timezone in minutes
/// (00:00 when the input names none).
struct IetfDate {
    year: u32,
    month: usize,
    day: u32,
    hours: u32,
    minutes: u32,
    seconds: String,
    timezone: i16,
}

/// The fields of an IETF date (RFC 822, 850 and 1123, asctime): None when text does not match the grammar.
fn parse_ietf(text: &str) -> Option<IetfDate> {
    let mut p = Ietf { bytes: text.as_bytes(), at: 0 };
    p.space();
    let start = p.at;
    if p.word(&DAY_NAMES).is_some() {
        p.eat(b',');
        p.required_space()?;
    } else {
        p.at = start;
    }
    let date = if p.bytes.get(p.at).is_some_and(u8::is_ascii_digit) {
        // datespec S time
        let day = p.digits(1, 2)?.0;
        p.date_separator()?;
        let month = p.word(&MONTH_NAMES)? + 1;
        p.date_separator()?;
        let year = p.year()?;
        p.required_space()?;
        let (hours, minutes, seconds, timezone) = p.time()?;
        IetfDate { year, month, day, hours, minutes, seconds, timezone: timezone.unwrap_or(0) }
    } else {
        // asctime: monthname dsep daynum S time S year
        let month = p.word(&MONTH_NAMES)? + 1;
        p.date_separator()?;
        let day = p.digits(1, 2)?.0;
        p.required_space()?;
        let (hours, minutes, seconds, timezone) = p.time()?;
        p.required_space()?;
        let year = p.year()?;
        IetfDate { year, month, day, hours, minutes, seconds, timezone: timezone.unwrap_or(0) }
    };
    p.space();
    (p.at == p.bytes.len()).then_some(date)
}

/// fn:parse-ietf-date($value): FORG0010 for an input the grammar does not take, or a date or time that is not one.
fn parse_ietf_date(_: &mut CallContext<'_>, args: &mut Args) -> R {
    let Some(text) = optional_atomic(&args[0]).and_then(Atomic::as_str) else {
        return Ok(Sequence::new());
    };
    let refused = || XPathError::new("FORG0010", format!("{text:?} is not a date in an IETF format"));
    let d = parse_ietf(text).ok_or_else(refused)?;
    if d.timezone.abs() > MAX_TIMEZONE {
        return Err(refused());
    }
    let mut lexical = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{}", d.year, d.month, d.day, d.hours, d.minutes, d.seconds);
    push_timezone(&mut lexical, Some(d.timezone));
    let v = parse_date_time(&lexical, Type::DateTime).map_err(|_| refused())?;
    Ok(date_time_value(v, Type::DateTime))
}

pub fn register_datetime_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    // Durations.
    define(lib, fn_, "years-from-duration", &["xs:duration?"], |_, a| duration_component(a, |d| integer(d.months / 12)));
    define(lib, fn_, "months-from-duration", &["xs:duration?"], |_, a| duration_component(a, |d| integer(d.months % 12)));
    define(lib, fn_, "days-from-duration", &["xs:duration?"], |_, a| duration_component(a, |d| integer_of(split_seconds(&d.seconds).0)));
    define(lib, fn_, "hours-from-duration", &["xs:duration?"], |_, a| duration_component(a, |d| integer_of(split_seconds(&d.seconds).1)));
    define(lib, fn_, "minutes-from-duration", &["xs:duration?"], |_, a| duration_component(a, |d| integer_of(split_seconds(&d.seconds).2)));
    define(lib, fn_, "seconds-from-duration", &["xs:duration?"], |_, a| duration_component(a, |d| decimal(split_seconds(&d.seconds).3)));
    // Dates and times.
    for (name, param) in [("dateTime", "xs:dateTime?"), ("date", "xs:date?")] {
        define(lib, fn_, &format!("year-from-{name}"), &[param], |_, a| date_time_component(a, |v| integer(v.year)));
        define(lib, fn_, &format!("month-from-{name}"), &[param], |_, a| date_time_component(a, |v| integer(v.month)));
        define(lib, fn_, &format!("day-from-{name}"), &[param], |_, a| date_time_component(a, |v| integer(v.day)));
        define(lib, fn_, &format!("timezone-from-{name}"), &[param], |_, a| date_time_component(a, |v| timezone_value(v.timezone)));
    }
    for (name, param) in [("dateTime", "xs:dateTime?"), ("time", "xs:time?")] {
        define(lib, fn_, &format!("hours-from-{name}"), &[param], |_, a| date_time_component(a, |v| integer(v.hour)));
        define(lib, fn_, &format!("minutes-from-{name}"), &[param], |_, a| date_time_component(a, |v| integer(v.minute)));
        define(lib, fn_, &format!("seconds-from-{name}"), &[param], |_, a| date_time_component(a, |v| decimal(v.second.clone())));
    }
    define(lib, fn_, "timezone-from-time", &["xs:time?"], |_, a| date_time_component(a, |v| timezone_value(v.timezone)));
    define(lib, fn_, "dateTime", &["xs:date?", "xs:time?"], date_time);
    // Timezone adjustment.
    for (name, param, ty) in [("dateTime", "xs:dateTime?", Type::DateTime), ("date", "xs:date?", Type::Date), ("time", "xs:time?", Type::Time)] {
        let local = format!("adjust-{name}-to-timezone");
        define(lib, fn_, &local, &[param], move |call, a| adjust_to_timezone(call, a, ty));
        define(lib, fn_, &local, &[param, "xs:dayTimeDuration?"], move |call, a| adjust_to_timezone(call, a, ty));
    }
    define(lib, fn_, "parse-ietf-date", &["xs:string?"], parse_ietf_date);
    // The dynamic context.
    define(lib, fn_, "current-dateTime", &[], |call, _| Ok(date_time_value(call.dynamic.current_date_time(), Type::DateTimeStamp)));
    define(lib, fn_, "current-date", &[], |call, _| {
        let now = call.dynamic.current_date_time();
        Ok(date_time_value(DateTimeValue { hour: 0, minute: 0, second: Decimal::default(), ..now }, Type::Date))
    });
    define(lib, fn_, "current-time", &[], |call, _| {
        let now = call.dynamic.current_date_time();
        Ok(date_time_value(DateTimeValue { year: REFERENCE_YEAR, month: 12, day: 31, ..now }, Type::Time))
    });
    define(lib, fn_, "implicit-timezone", &[], |call, _| Ok(timezone_value(Some(call.dynamic.implicit_timezone))));
}
