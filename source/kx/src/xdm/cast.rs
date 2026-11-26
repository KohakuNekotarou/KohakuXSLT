//! Casting atomic values (F&O 3.1 section 19) among the types of xdm::Type. It goes in two steps, as F&O 3.1 section
//! 19 describes: to the target's primitive type (from a string: by the target's lexical rules after its white-space
//! normalization), then, for a derived target, a check of the derived type's facets (the integer ranges, the string
//! patterns).

use super::binary::{parse_base64_binary, parse_hex_binary};
use super::datetime::{DateTimeError, DateTimeValue, REFERENCE_YEAR, parse_date_time};
use super::duration::{DurationValue, parse_duration};
use super::item::{Atomic, AtomicValue, QNameValue};
use super::types::Type;
use crate::core::decimal::Decimal;
use crate::core::double::{parse_double, parse_float};
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::core::xmlchars;

/// The namespace URI bound to a prefix in the static context ("" asks for the default element namespace); None when
/// the prefix is not bound.
pub type PrefixResolver<'a> = &'a dyn Fn(&str) -> Option<String>;

fn fail(code: &str, message: impl Into<String>) -> XPathError {
    XPathError::new(code, message)
}

fn type_name(ty: Type) -> String {
    format!("xs:{}", ty.local_name())
}

/// A value quoted for a message, cut after 60 bytes (at a character's end).
fn shown(s: &str) -> String {
    const LIMIT: usize = 60;
    if s.len() > LIMIT {
        format!("\"{}...\"", &s[..s.floor_char_boundary(LIMIT)])
    } else {
        format!("\"{s}\"")
    }
}

fn invalid(text: &str, target: Type) -> XPathError {
    fail("FORG0001", format!("{} is not a valid {}", shown(text), type_name(target)))
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// XSD's whiteSpace="collapse": runs of white space become one space, none at either end.
fn collapse(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending = false;
    for c in s.chars() {
        if is_xml_space(c) {
            pending = !out.is_empty();
            continue;
        }
        if pending {
            out.push(' ');
            pending = false;
        }
        out.push(c);
    }
    out
}

/// XSD's whiteSpace="replace": each tab, line feed and carriage return becomes a space.
fn replace(s: &str) -> String {
    s.chars().map(|c| if is_xml_space(c) { ' ' } else { c }).collect()
}

/// xs:language: [a-zA-Z]{1,8}(-[a-zA-Z0-9]{1,8})*
pub(crate) fn is_language(s: &str) -> bool {
    let mut first = true;
    for part in s.split('-') {
        let ok = (1..=8).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_alphabetic() || (!first && c.is_ascii_digit()));
        if !ok {
            return false;
        }
        first = false;
    }
    true
}

/// xs:NMTOKEN: one or more name characters.
fn is_nmtoken(s: &str) -> bool {
    !s.is_empty() && s.chars().all(xmlchars::is_name_char)
}

/// The facets of the string types derived from xs:string.
fn is_valid_string(s: &str, target: Type) -> bool {
    match target {
        Type::Language => is_language(s),
        Type::NmToken => is_nmtoken(s),
        Type::Name => xmlchars::is_name(s),
        Type::NcName | Type::Id | Type::IdRef | Type::Entity => xmlchars::is_ncname(s),
        _ => true, // string, normalizedString, token: their white space is all
    }
}

/// The value space of the integer types derived from xs:integer.
fn in_range(v: &Integer, target: Type) -> bool {
    let between = |low: i64, high: i64| *v >= Integer::from(low) && *v <= Integer::from(high);
    match target {
        Type::NonPositiveInteger => v.sign() <= 0,
        Type::NegativeInteger => v.sign() < 0,
        Type::Long => v.fits_i64(),
        Type::Int => between(i64::from(i32::MIN), i64::from(i32::MAX)),
        Type::Short => between(i64::from(i16::MIN), i64::from(i16::MAX)),
        Type::Byte => between(i64::from(i8::MIN), i64::from(i8::MAX)),
        Type::NonNegativeInteger => v.sign() >= 0,
        Type::UnsignedLong => v.sign() >= 0 && *v <= Integer::parse("18446744073709551615").unwrap_or_default(),
        Type::UnsignedInt => between(0, i64::from(u32::MAX)),
        Type::UnsignedShort => between(0, i64::from(u16::MAX)),
        Type::UnsignedByte => between(0, i64::from(u8::MAX)),
        Type::PositiveInteger => v.sign() > 0,
        _ => true,
    }
}

fn integer_of(v: Integer, target: Type, shown_value: &str) -> Result<Atomic, XPathError> {
    if !in_range(&v, target) {
        return Err(fail("FORG0001", format!("{shown_value} is out of the range of {}", type_name(target))));
    }
    Ok(Atomic::from_integer(v, target))
}

/// A lexical QName resolved through resolver: [prefix:]local, both NCNames.
fn qname_from_lexical(text: &str, resolver: Option<PrefixResolver<'_>>) -> Result<Atomic, XPathError> {
    let (prefix, local, colon) = match text.split_once(':') {
        Some((prefix, local)) => (prefix, local, true),
        None => ("", text, false),
    };
    if !xmlchars::is_ncname(local) || (colon && !xmlchars::is_ncname(prefix)) {
        return Err(invalid(text, Type::QName));
    }
    let uri = match resolver.and_then(|r| r(prefix)) {
        Some(uri) => uri,
        None if !prefix.is_empty() => return Err(fail("FONS0004", format!("the prefix {prefix} is not bound to a namespace"))),
        None => String::new(),
    };
    Ok(Atomic::qname(QNameValue { prefix: prefix.to_owned(), uri, local: local.to_owned() }))
}

/// text (the value of an xs:string or xs:untypedAtomic) cast as target.
fn from_lexical(text: &str, target: Type, resolver: Option<PrefixResolver<'_>>) -> Result<Atomic, XPathError> {
    if target == Type::String || target == Type::UntypedAtomic {
        return Ok(Atomic::from_string(text, target));
    }
    if target.is_subtype_of(Type::String) {
        let value = if target == Type::NormalizedString { replace(text) } else { collapse(text) };
        if !is_valid_string(&value, target) {
            return Err(invalid(&value, target));
        }
        return Ok(Atomic::from_string(value, target));
    }
    let value = collapse(text);
    match target.primitive() {
        Type::AnyUri => Ok(Atomic::from_string(value, Type::AnyUri)),
        Type::Boolean => match value.as_str() {
            "true" | "1" => Ok(Atomic::boolean(true)),
            "false" | "0" => Ok(Atomic::boolean(false)),
            _ => Err(invalid(&value, target)),
        },
        Type::Decimal if target.is_subtype_of(Type::Integer) => {
            let v = Integer::parse(&value).ok_or_else(|| invalid(&value, target))?;
            integer_of(v, target, &shown(&value))
        }
        Type::Decimal => Decimal::parse(&value).map(Atomic::decimal).ok_or_else(|| invalid(&value, target)),
        Type::Double => parse_double(&value).map(Atomic::double).ok_or_else(|| invalid(&value, target)),
        Type::Float => parse_float(&value).map(Atomic::float).ok_or_else(|| invalid(&value, target)),
        Type::QName => qname_from_lexical(&value, resolver),
        Type::Duration => match parse_duration(&value, target) {
            Ok(v) => Ok(Atomic::duration(v, target)),
            Err(DateTimeError::Invalid) => Err(invalid(&value, target)),
            Err(DateTimeError::Overflow) => Err(fail("FODT0002", format!("{} is longer than the durations this processor holds", shown(&value)))),
        },
        Type::HexBinary => parse_hex_binary(&value).map(|octets| Atomic::binary(octets, target)).ok_or_else(|| invalid(&value, target)),
        Type::Base64Binary => parse_base64_binary(&value).map(|octets| Atomic::binary(octets, target)).ok_or_else(|| invalid(&value, target)),
        _ if target.is_date_time() => match parse_date_time(&value, target) {
            Ok(v) => Ok(Atomic::date_time(v, target)),
            Err(DateTimeError::Invalid) => Err(invalid(&value, target)),
            Err(DateTimeError::Overflow) => Err(fail("FODT0001", format!("{} has a year past those this processor holds", shown(&value)))),
        },
        _ => Err(fail("XPTY0004", format!("an xs:string cannot be cast as {}", type_name(target)))),
    }
}

/// A numeric or boolean value as the numeric target type (primitive decimal, double or float, or an integer type).
fn to_numeric(value: &Atomic, target: Type) -> Result<Atomic, XPathError> {
    if target == Type::Double {
        return Ok(Atomic::double(match value.value() {
            AtomicValue::Boolean(b) => f64::from(u8::from(*b)),
            AtomicValue::Double(d) => *d,
            AtomicValue::Float(f) => f64::from(*f),
            AtomicValue::Integer(i) => i.to_f64(),
            AtomicValue::Decimal(d) => d.to_f64(),
            _ => return Err(not_castable(value, target)),
        }));
    }
    if target == Type::Float {
        return Ok(Atomic::float(match value.value() {
            AtomicValue::Boolean(b) => f32::from(u8::from(*b)),
            // Rounds to the nearest float, an infinity at and beyond the midpoint above f32::MAX.
            AtomicValue::Double(d) => *d as f32,
            AtomicValue::Float(f) => *f,
            AtomicValue::Integer(i) => Decimal::from(i.clone()).to_f32(),
            AtomicValue::Decimal(d) => d.to_f32(),
            _ => return Err(not_castable(value, target)),
        }));
    }
    // xs:decimal or an integer type: from a double or float exactly, NaN and the infinities refused.
    let shown_value = shown(&value.canonical());
    let d = match value.value() {
        AtomicValue::Boolean(b) => Decimal::from(i64::from(*b)),
        AtomicValue::Double(v) => Decimal::from_f64(*v).ok_or_else(|| fail("FOCA0002", format!("{shown_value} cannot be cast as {}", type_name(target))))?,
        AtomicValue::Float(v) => Decimal::from_f64(f64::from(*v)).ok_or_else(|| fail("FOCA0002", format!("{shown_value} cannot be cast as {}", type_name(target))))?,
        AtomicValue::Integer(i) => Decimal::from(i.clone()),
        AtomicValue::Decimal(d) => d.clone(),
        _ => return Err(not_castable(value, target)),
    };
    if target == Type::Decimal {
        return Ok(Atomic::decimal(d));
    }
    integer_of(d.to_integer(), target, &shown_value)
}

fn is_numeric_or_boolean(ty: Type) -> bool {
    ty.is_numeric() || ty == Type::Boolean
}

/// Whether a value of the date/time primitive type from casts to the date/time primitive type to (F&O 3.1 section
/// 19.1.4): to itself; a dateTime to all the others; a date to dateTime and the g types.
fn date_time_cast_allowed(from: Type, to: Type) -> bool {
    from == to
        || match to {
            Type::DateTime => from == Type::Date,
            Type::Time | Type::Date => from == Type::DateTime,
            Type::GYearMonth | Type::GYear | Type::GMonthDay | Type::GDay | Type::GMonth => matches!(from, Type::DateTime | Type::Date),
            _ => false,
        }
}

/// A date/time value as the date/time type target (F&O 3.1 sections 19.1.4 and 19.3): the properties target has,
/// taken from v (a date's time is 00:00:00), the others at the templates' values, the timezone kept. XPTY0004 between
/// two types the casting table does not join; FORG0001 for a dateTimeStamp without a timezone.
fn date_time_to(value: &Atomic, v: &DateTimeValue, target: Type) -> Result<Atomic, XPathError> {
    let (from, to) = (value.ty().primitive(), target.primitive());
    if !date_time_cast_allowed(from, to) {
        return Err(not_castable(value, target));
    }
    let mut out = v.clone();
    if to != Type::DateTime && to != Type::Time {
        (out.hour, out.minute, out.second) = (0, 0, Decimal::default());
    }
    match to {
        Type::Time => (out.year, out.month, out.day) = (REFERENCE_YEAR, 12, 31),
        Type::GYearMonth => out.day = 1,
        Type::GYear => (out.month, out.day) = (1, 1),
        Type::GMonthDay => out.year = REFERENCE_YEAR,
        Type::GDay => (out.year, out.month) = (REFERENCE_YEAR, 12),
        Type::GMonth => (out.year, out.day) = (REFERENCE_YEAR, 1),
        _ => {}
    }
    if target == Type::DateTimeStamp && out.timezone.is_none() {
        return Err(fail("FORG0001", format!("{} has no timezone, which an xs:dateTimeStamp must have", shown(&value.canonical()))));
    }
    Ok(Atomic::date_time(out, target))
}

/// A duration as one of the three duration types (F&O 3.1 section 19.1.3): a yearMonthDuration keeps the months, a
/// dayTimeDuration the seconds.
fn duration_to(v: &DurationValue, target: Type) -> Atomic {
    let out = match target {
        Type::YearMonthDuration => DurationValue { months: v.months, seconds: Decimal::default() },
        Type::DayTimeDuration => DurationValue { months: 0, seconds: v.seconds.clone() },
        _ => v.clone(),
    };
    Atomic::duration(out, target)
}

fn not_castable(value: &Atomic, target: Type) -> XPathError {
    fail("XPTY0004", format!("an {} cannot be cast as {}", type_name(value.ty()), type_name(target)))
}

/// value cast as target. FORG0001 (not a value of the target type), FOCA0002 (NaN or an infinity to xs:decimal or
/// xs:integer), XPTY0004 (no cast between the two types), FONS0004 (a QName's prefix is not bound), XPST0080 (the
/// target is xs:anyAtomicType or xs:NOTATION).
pub fn cast(value: &Atomic, target: Type, resolver: Option<PrefixResolver<'_>>) -> Result<Atomic, XPathError> {
    if target == Type::AnyAtomic || target == Type::Notation {
        return Err(fail("XPST0080", format!("nothing can be cast as {}", type_name(target))));
    }
    let source_primitive = value.ty().primitive();
    if target == Type::String || target == Type::UntypedAtomic {
        return Ok(Atomic::from_string(value.canonical(), target));
    }
    if let (Type::String | Type::UntypedAtomic, Some(text)) = (source_primitive, value.as_str()) {
        return from_lexical(text, target, resolver);
    }
    if target.is_subtype_of(Type::String) {
        return from_lexical(&value.canonical(), target, resolver); // through xs:string
    }
    if let Some(v) = value.as_date_time()
        && target.is_date_time()
    {
        return date_time_to(value, v, target);
    }
    if let Some(v) = value.as_duration()
        && target.is_duration()
    {
        return Ok(duration_to(v, target));
    }
    // hexBinary and base64Binary share their value space (F&O 3.1 section 19.1.6).
    if let AtomicValue::Binary(octets) = value.value()
        && target.is_binary()
    {
        return Ok(Atomic::binary(octets.clone(), target));
    }
    let target_primitive = target.primitive();
    if target_primitive == Type::Boolean && is_numeric_or_boolean(source_primitive) {
        return Ok(Atomic::boolean(match value.value() {
            AtomicValue::Boolean(b) => *b,
            AtomicValue::Double(d) => *d != 0.0 && !d.is_nan(),
            AtomicValue::Float(f) => *f != 0.0 && !f.is_nan(),
            AtomicValue::Integer(i) => i.sign() != 0,
            AtomicValue::Decimal(d) => d.sign() != 0,
            _ => return Err(not_castable(value, target)),
        }));
    }
    if target.is_numeric() && is_numeric_or_boolean(source_primitive) {
        return to_numeric(value, target);
    }
    if target_primitive == Type::AnyUri && source_primitive == Type::AnyUri {
        return Ok(Atomic::from_string(value.canonical(), Type::AnyUri));
    }
    if target_primitive == Type::QName
        && matches!(source_primitive, Type::QName | Type::Notation)
        && let Some(q) = value.as_qname()
    {
        return Ok(Atomic::qname(q.clone()));
    }
    Err(not_castable(value, target))
}

/// value cast to the built-in list type whose item type is item (xs:NMTOKEN, xs:IDREF or xs:ENTITY; F&O 3.1 section
/// 19.3.6): its white space collapsed, each space-separated token a value of item. XPTY0004 unless value is an
/// xs:string (or of a type derived from it) or an xs:untypedAtomic; FORG0001 for a token that is not a value of item,
/// and for no token at all (the three types' minLength is 1).
pub fn cast_to_list(value: &Atomic, item: Type) -> Result<Vec<Atomic>, XPathError> {
    let (Type::String | Type::UntypedAtomic, Some(text)) = (value.ty().primitive(), value.as_str()) else {
        return Err(fail("XPTY0004", format!("only a string can be cast to a list of {}, not an {}", type_name(item), type_name(value.ty()))));
    };
    let collapsed = collapse(text);
    if collapsed.is_empty() {
        return Err(fail("FORG0001", format!("a list of {} needs at least one item", type_name(item))));
    }
    collapsed.split(' ').map(|token| from_lexical(token, item, None)).collect()
}

/// Whether cast would succeed; still XPST0080 for a target nothing can be cast to.
pub fn castable(value: &Atomic, target: Type, resolver: Option<PrefixResolver<'_>>) -> Result<bool, XPathError> {
    if target == Type::AnyAtomic || target == Type::Notation {
        return Err(fail("XPST0080", format!("nothing can be cast as {}", type_name(target))));
    }
    Ok(cast(value, target, resolver).is_ok())
}

/// Whether some value of type from can be cast to type to (F&O 3.1 section 19.1's table).
pub fn is_cast_allowed(from: Type, to: Type) -> bool {
    if to == Type::AnyAtomic || to == Type::Notation {
        return false;
    }
    let (fp, tp) = (from.primitive(), to.primitive());
    if matches!(tp, Type::String | Type::UntypedAtomic) || matches!(fp, Type::String | Type::UntypedAtomic) {
        return true;
    }
    if is_numeric_or_boolean(fp) && is_numeric_or_boolean(tp) {
        return true;
    }
    if from.is_date_time() && to.is_date_time() {
        return date_time_cast_allowed(fp, tp);
    }
    if from.is_binary() && to.is_binary() {
        return true;
    }
    fp == tp || (fp == Type::Notation && tp == Type::QName)
}
