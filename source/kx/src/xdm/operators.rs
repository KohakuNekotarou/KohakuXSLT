//! XPath's operators on atomic values: arithmetic (XPath 3.1 section 3.5.1, F&O 3.1 section 4.2), value comparison
//! (section 3.7.1) and one pair of a general comparison (section 3.7.2). Dates and durations come later (M2).

use std::borrow::Cow;
use std::cmp::Ordering;

use super::cast::{PrefixResolver, cast};
use super::datetime::{DateTimeError, DateTimeValue};
use super::duration::DurationValue;
use super::item::{Atomic, AtomicValue};
use super::types::Type;
use crate::collation::Collation;
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::core::integer::Integer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    IntegerDivide,
    Mod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

fn fail(code: &str, message: impl Into<String>) -> XPathError {
    XPathError::new(code, message)
}

fn type_name(ty: Type) -> String {
    format!("xs:{}", ty.local_name())
}

/// The numeric types in the order of promotion (XPath 3.1 B.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Numeric {
    Integer,
    Decimal,
    Float,
    Double,
}

fn kind_of(a: &Atomic) -> Numeric {
    match a.value() {
        AtomicValue::Double(_) => Numeric::Double,
        AtomicValue::Float(_) => Numeric::Float,
        AtomicValue::Integer(_) => Numeric::Integer,
        _ => Numeric::Decimal,
    }
}

/// An arithmetic operand: xs:untypedAtomic as xs:double, anything else that is not a number refused.
fn operand(a: &Atomic) -> Result<Cow<'_, Atomic>, XPathError> {
    if a.ty() == Type::UntypedAtomic {
        return cast(a, Type::Double, None).map(Cow::Owned);
    }
    if !a.ty().is_numeric() {
        return Err(fail("XPTY0004", format!("an arithmetic operand must be a number, not an {}", type_name(a.ty()))));
    }
    Ok(Cow::Borrowed(a))
}

fn as_decimal_value(a: &Atomic) -> Decimal {
    match a.value() {
        AtomicValue::Integer(i) => Decimal::from(i.clone()),
        AtomicValue::Decimal(d) => d.clone(),
        _ => Decimal::default(),
    }
}

fn as_float_value(a: &Atomic) -> f32 {
    match a.value() {
        AtomicValue::Integer(i) => Decimal::from(i.clone()).to_f32(),
        AtomicValue::Decimal(d) => d.to_f32(),
        AtomicValue::Float(f) => *f,
        AtomicValue::Double(d) => *d as f32,
        _ => f32::NAN,
    }
}

fn as_double_value(a: &Atomic) -> f64 {
    match a.value() {
        AtomicValue::Integer(i) => i.to_f64(),
        AtomicValue::Decimal(d) => d.to_f64(),
        AtomicValue::Float(f) => f64::from(*f),
        AtomicValue::Double(d) => *d,
        _ => f64::NAN,
    }
}

fn division_by_zero() -> XPathError {
    fail("FOAR0001", "division by zero")
}

/// idiv on doubles (a float division is done in float before it gets here): F&O 3.1 section 4.2.5.
fn integer_divide_real(a: f64, b: f64, quotient: f64) -> Result<Atomic, XPathError> {
    if b == 0.0 {
        return Err(division_by_zero());
    }
    if a.is_nan() || b.is_nan() || a.is_infinite() {
        return Err(fail("FOAR0002", "idiv of NaN or of an infinity"));
    }
    if b.is_infinite() {
        return Ok(Atomic::integer(Integer::from(0)));
    }
    let q = quotient.trunc();
    if !q.is_finite() {
        return Err(fail("FOAR0002", "the result of idiv is too large"));
    }
    Ok(Atomic::integer(Integer::from_f64(q)))
}

// --- Durations, dates and times (F&O 3.1 sections 8.4 and 9.7; XPath 3.1 appendix B.2) ---

/// What an operand of the arithmetic on durations, dates and times is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Temporal {
    YearMonth,
    DayTime,
    /// An xs:duration that is neither subtype: it has no arithmetic.
    Duration,
    DateTime,
    Date,
    Time,
    Number,
    Other,
}

fn temporal_kind(a: &Atomic) -> Temporal {
    let t = a.ty();
    if t.is_subtype_of(Type::YearMonthDuration) {
        Temporal::YearMonth
    } else if t.is_subtype_of(Type::DayTimeDuration) {
        Temporal::DayTime
    } else if t.is_duration() {
        Temporal::Duration
    } else if t.is_numeric() {
        Temporal::Number
    } else {
        match t.primitive() {
            Type::DateTime => Temporal::DateTime,
            Type::Date => Temporal::Date,
            Type::Time => Temporal::Time,
            _ => Temporal::Other,
        }
    }
}

/// What a duration is multiplied or divided by.
enum Factor {
    NaN,
    Infinite,
    Zero,
    Finite(Decimal),
}

/// A number as a factor: an integer or decimal as it is, a double or float as the shortest decimal that reads back
/// as it (2.1 is 2.1, not the binary value nearest it: F&O 3.1 section 8.4.8's example).
fn factor_of(a: &Atomic) -> Factor {
    let real = |v: f64, shortest: String| {
        if v.is_nan() {
            Factor::NaN
        } else if v.is_infinite() {
            Factor::Infinite
        } else if v == 0.0 {
            Factor::Zero
        } else {
            Decimal::parse(&shortest).map_or(Factor::NaN, Factor::Finite)
        }
    };
    let exact = |d: Decimal| if d.sign() == 0 { Factor::Zero } else { Factor::Finite(d) };
    match a.value() {
        AtomicValue::Double(d) => real(*d, format!("{d}")),
        AtomicValue::Float(f) => real(f64::from(*f), format!("{f}")),
        AtomicValue::Integer(i) => exact(Decimal::from(i.clone())),
        AtomicValue::Decimal(d) => exact(d.clone()),
        AtomicValue::String(_)
        | AtomicValue::Boolean(_)
        | AtomicValue::QName(_)
        | AtomicValue::DateTime(_)
        | AtomicValue::Duration(_)
        | AtomicValue::Binary(_) => Factor::NaN,
    }
}

fn duration_overflow() -> XPathError {
    fail("FODT0002", "the duration is longer than the durations this processor holds")
}

fn date_overflow() -> XPathError {
    fail("FODT0001", "the date is past the dates this processor holds")
}

fn date_result(r: Result<DateTimeValue, DateTimeError>, ty: Type) -> Result<Atomic, XPathError> {
    r.map(|v| Atomic::date_time(v, ty)).map_err(|_| date_overflow())
}

/// A yearMonthDuration of months (rounded by fn:round): FODT0002 past +-i64::MAX, the months a lexical form can give,
/// so that every value's canonical form reads back (i64::MIN has no positive twin).
fn months_value(months: Decimal) -> Result<Atomic, XPathError> {
    let months = months.round(0).to_integer().as_i64().filter(|m| *m != i64::MIN).ok_or_else(duration_overflow)?;
    Ok(Atomic::duration(DurationValue { months, seconds: Decimal::default() }, Type::YearMonthDuration))
}

fn seconds_value(seconds: Decimal) -> Atomic {
    Atomic::duration(DurationValue { months: 0, seconds }, Type::DayTimeDuration)
}

/// A yearMonthDuration (months) or a dayTimeDuration (seconds) times or divided by factor: rounded to whole months
/// (fn:round) for the first; NaN is FOCA0005, an infinity times or zero divided into overflow (FODT0002), an infinity
/// divided into zero.
fn scale(d: &DurationValue, year_month: bool, factor: Factor, divide: bool) -> Result<Atomic, XPathError> {
    let zero = || if year_month { months_value(Decimal::default()) } else { Ok(seconds_value(Decimal::default())) };
    let amount = if year_month { Decimal::from(d.months) } else { d.seconds.clone() };
    match factor {
        Factor::NaN => Err(fail("FOCA0005", "a duration is multiplied or divided by NaN")),
        Factor::Infinite if divide => zero(),
        Factor::Infinite => Err(duration_overflow()),
        Factor::Zero if divide => Err(duration_overflow()),
        Factor::Zero => zero(),
        Factor::Finite(f) => {
            let result = if divide { Decimal::divide(&amount, &f).ok_or_else(duration_overflow)? } else { &amount * &f };
            if year_month { months_value(result) } else { Ok(seconds_value(result)) }
        }
    }
}

/// left op right for durations, dates and times (XPath 3.1 appendix B.2); XPTY0004 for any other pair.
fn temporal_arithmetic(op: ArithOp, left: &Atomic, right: &Atomic, implicit_timezone: i16) -> Result<Atomic, XPathError> {
    use Temporal as T;
    let (a, b) = (operand_or_temporal(left)?, operand_or_temporal(right)?);
    let (ka, kb) = (temporal_kind(&a), temporal_kind(&b));
    let duration = |x: &Atomic| x.as_duration().cloned().unwrap_or_default();
    let date_time = |x: &Atomic| x.as_date_time().cloned();
    let result_type = |k: T| match k {
        T::Date => Type::Date,
        T::Time => Type::Time,
        _ => Type::DateTime,
    };
    match (ka, op, kb) {
        (T::YearMonth, ArithOp::Add | ArithOp::Subtract, T::YearMonth) => {
            let (x, y) = (duration(&a).months, duration(&b).months);
            let months = if op == ArithOp::Add { x.checked_add(y) } else { x.checked_sub(y) };
            months_value(Decimal::from(months.ok_or_else(duration_overflow)?))
        }
        (T::DayTime, ArithOp::Add | ArithOp::Subtract, T::DayTime) => {
            let (x, y) = (duration(&a).seconds, duration(&b).seconds);
            Ok(seconds_value(if op == ArithOp::Add { &x + &y } else { &x - &y }))
        }
        (T::YearMonth | T::DayTime, ArithOp::Multiply | ArithOp::Divide, T::Number) => scale(&duration(&a), ka == T::YearMonth, factor_of(&b), op == ArithOp::Divide),
        (T::Number, ArithOp::Multiply, T::YearMonth | T::DayTime) => scale(&duration(&b), kb == T::YearMonth, factor_of(&a), false),
        (T::YearMonth, ArithOp::Divide, T::YearMonth) => {
            let quotient = Decimal::divide(&Decimal::from(duration(&a).months), &Decimal::from(duration(&b).months));
            Ok(Atomic::decimal(quotient.ok_or_else(|| fail("FOAR0001", "a duration is divided by a zero duration"))?))
        }
        (T::DayTime, ArithOp::Divide, T::DayTime) => {
            let quotient = Decimal::divide(&duration(&a).seconds, &duration(&b).seconds);
            Ok(Atomic::decimal(quotient.ok_or_else(|| fail("FOAR0001", "a duration is divided by a zero duration"))?))
        }
        (T::DateTime | T::Date, ArithOp::Add | ArithOp::Subtract, T::YearMonth) | (T::YearMonth, ArithOp::Add, T::DateTime | T::Date) => {
            let (point, k, months) = if ka == T::YearMonth { (&b, kb, duration(&a).months) } else { (&a, ka, duration(&b).months) };
            let months = if op == ArithOp::Subtract { months.checked_neg().ok_or_else(date_overflow)? } else { months };
            date_result(date_time(point).ok_or_else(date_overflow)?.plus_months(months), result_type(k))
        }
        (T::DateTime | T::Date | T::Time, ArithOp::Add | ArithOp::Subtract, T::DayTime) | (T::DayTime, ArithOp::Add, T::DateTime | T::Date | T::Time) => {
            let (point, k, seconds) = if ka == T::DayTime { (&b, kb, duration(&a).seconds) } else { (&a, ka, duration(&b).seconds) };
            let seconds = if op == ArithOp::Subtract { -&seconds } else { seconds };
            let v = date_time(point).ok_or_else(date_overflow)?;
            match k {
                T::Time => Ok(Atomic::date_time(v.time_plus_seconds(&seconds), Type::Time)),
                // A date is its starting instant moved, its time dropped (F&O 3.1 section 9.7.10).
                T::Date => date_result(v.plus_seconds(&seconds).map(|moved| DateTimeValue { hour: 0, minute: 0, second: Decimal::default(), ..moved }), Type::Date),
                _ => date_result(v.plus_seconds(&seconds), Type::DateTime),
            }
        }
        (T::DateTime, ArithOp::Subtract, T::DateTime) | (T::Date, ArithOp::Subtract, T::Date) | (T::Time, ArithOp::Subtract, T::Time) => {
            let (x, y) = (date_time(&a).ok_or_else(date_overflow)?, date_time(&b).ok_or_else(date_overflow)?);
            Ok(seconds_value(x.seconds_since(&y, implicit_timezone)))
        }
        _ => Err(fail("XPTY0004", format!("there is no {op:?} of an {} and an {}", type_name(a.ty()), type_name(b.ty())))),
    }
}

/// An arithmetic operand where durations, dates and times may be: xs:untypedAtomic as xs:double, any other value as
/// it is.
fn operand_or_temporal(a: &Atomic) -> Result<Cow<'_, Atomic>, XPathError> {
    if a.ty() == Type::UntypedAtomic {
        return cast(a, Type::Double, None).map(Cow::Owned);
    }
    Ok(Cow::Borrowed(a))
}

/// Whether a is a duration, a date or a time: an operand of the arithmetic of F&O 3.1 sections 8.4 and 9.7.
fn is_temporal(a: &Atomic) -> bool {
    a.ty().is_duration() || a.ty().is_date_time()
}

/// a op b. An xs:untypedAtomic operand is cast to xs:double; the operands are promoted to a common type (integer,
/// decimal, float, double). Durations, dates and times as F&O 3.1 sections 8.4 and 9.7 add, subtract, multiply and
/// divide them, a date/time value without a timezone in implicit_timezone (minutes). XPTY0004 (not numbers),
/// FOAR0001 (an integer or decimal division by zero, idiv by zero), FOAR0002 (idiv of NaN, of an infinity, or past
/// the integers), FORG0001, FODT0001 / FODT0002 (a date or duration past what this processor holds), FOCA0005.
pub fn arithmetic(op: ArithOp, left: &Atomic, right: &Atomic, implicit_timezone: i16) -> Result<Atomic, XPathError> {
    if is_temporal(left) || is_temporal(right) {
        return temporal_arithmetic(op, left, right, implicit_timezone);
    }
    let a = operand(left)?;
    let b = operand(right)?;
    match kind_of(&a).max(kind_of(&b)) {
        Numeric::Integer => {
            let (Some(x), Some(y)) = (a.as_integer(), b.as_integer()) else {
                return Err(fail("XPTY0004", "an arithmetic operation that is not known"));
            };
            Ok(match op {
                ArithOp::Add => Atomic::integer(x + y),
                ArithOp::Subtract => Atomic::integer(x - y),
                ArithOp::Multiply => Atomic::integer(x * y),
                ArithOp::Divide => Atomic::decimal(Decimal::divide(&Decimal::from(x.clone()), &Decimal::from(y.clone())).ok_or_else(division_by_zero)?),
                ArithOp::IntegerDivide | ArithOp::Mod => {
                    let (q, r) = Integer::div_mod(x, y).ok_or_else(division_by_zero)?;
                    Atomic::integer(if op == ArithOp::Mod { r } else { q })
                }
            })
        }
        Numeric::Decimal => {
            let (x, y) = (as_decimal_value(&a), as_decimal_value(&b));
            Ok(match op {
                ArithOp::Add => Atomic::decimal(&x + &y),
                ArithOp::Subtract => Atomic::decimal(&x - &y),
                ArithOp::Multiply => Atomic::decimal(&x * &y),
                ArithOp::Divide => Atomic::decimal(Decimal::divide(&x, &y).ok_or_else(division_by_zero)?),
                ArithOp::IntegerDivide => Atomic::integer(Decimal::integer_divide(&x, &y).ok_or_else(division_by_zero)?),
                ArithOp::Mod => Atomic::decimal(Decimal::modulo(&x, &y).ok_or_else(division_by_zero)?),
            })
        }
        Numeric::Float => {
            let (x, y) = (as_float_value(&a), as_float_value(&b));
            match op {
                ArithOp::Add => Ok(Atomic::float(x + y)),
                ArithOp::Subtract => Ok(Atomic::float(x - y)),
                ArithOp::Multiply => Ok(Atomic::float(x * y)),
                ArithOp::Divide => Ok(Atomic::float(x / y)),
                ArithOp::IntegerDivide => integer_divide_real(f64::from(x), f64::from(y), if y == 0.0 { 0.0 } else { f64::from(x / y) }),
                ArithOp::Mod => Ok(Atomic::float(x % y)),
            }
        }
        Numeric::Double => {
            let (x, y) = (as_double_value(&a), as_double_value(&b));
            match op {
                ArithOp::Add => Ok(Atomic::double(x + y)),
                ArithOp::Subtract => Ok(Atomic::double(x - y)),
                ArithOp::Multiply => Ok(Atomic::double(x * y)),
                ArithOp::Divide => Ok(Atomic::double(x / y)),
                ArithOp::IntegerDivide => integer_divide_real(x, y, if y == 0.0 { 0.0 } else { x / y }),
                ArithOp::Mod => Ok(Atomic::double(x % y)),
            }
        }
    }
}

/// -a (an xs:untypedAtomic operand as xs:double); XPTY0004 for anything not numeric.
pub fn negate(value: &Atomic) -> Result<Atomic, XPathError> {
    let a = operand(value)?;
    Ok(match a.value() {
        AtomicValue::Integer(i) => Atomic::integer(-i),
        AtomicValue::Decimal(d) => Atomic::decimal(-d),
        AtomicValue::Float(f) => Atomic::float(-f),
        AtomicValue::Double(d) => Atomic::double(-d),
        _ => return Err(fail("XPTY0004", format!("an arithmetic operand must be a number, not an {}", type_name(a.ty())))),
    })
}

/// +a (an xs:untypedAtomic operand as xs:double); XPTY0004 for anything not numeric.
pub fn unary_plus(value: &Atomic) -> Result<Atomic, XPathError> {
    operand(value).map(Cow::into_owned)
}

fn holds(op: CompareOp, c: Ordering) -> bool {
    match op {
        CompareOp::Eq => c == Ordering::Equal,
        CompareOp::Ne => c != Ordering::Equal,
        CompareOp::Lt => c == Ordering::Less,
        CompareOp::Le => c != Ordering::Greater,
        CompareOp::Gt => c == Ordering::Greater,
        CompareOp::Ge => c != Ordering::Less,
    }
}

/// The order of two floating-point values, and whether they have none (a NaN).
fn compare_real<T: PartialOrd>(x: T, y: T) -> (Ordering, bool) {
    match x.partial_cmp(&y) {
        Some(c) => (c, false),
        None => (Ordering::Equal, true),
    }
}

fn is_string_like(primitive: Type) -> bool {
    primitive == Type::String || primitive == Type::AnyUri
}

/// An xs:untypedAtomic value as the xs:string a value comparison takes it for.
fn untyped_as_string(a: &Atomic) -> Cow<'_, Atomic> {
    match (a.ty(), a.as_str()) {
        (Type::UntypedAtomic, Some(s)) => Cow::Owned(Atomic::string(s)),
        _ => Cow::Borrowed(a),
    }
}

/// The two durations compared (F&O 3.1 sections 8.2.1-8.2.5): equal when their months and their seconds are; an
/// order only between two yearMonthDurations or two dayTimeDurations.
fn compare_durations(op: CompareOp, a: &Atomic, x: &DurationValue, b: &Atomic, y: &DurationValue) -> Result<bool, XPathError> {
    if op == CompareOp::Eq || op == CompareOp::Ne {
        return Ok((x == y) == (op == CompareOp::Eq));
    }
    let both = |t: Type| a.ty().is_subtype_of(t) && b.ty().is_subtype_of(t);
    let c = if both(Type::YearMonthDuration) {
        x.months.cmp(&y.months)
    } else if both(Type::DayTimeDuration) {
        x.seconds.cmp(&y.seconds)
    } else {
        return Err(fail("XPTY0004", format!("an {} and an {} have no order", type_name(a.ty()), type_name(b.ty()))));
    };
    Ok(holds(op, c))
}

/// The two date/time values of one primitive type compared (F&O 3.1 section 9.4): by their starting instants, a
/// value without a timezone taken in implicit_timezone; the g types eq and ne only.
fn compare_date_times(op: CompareOp, a: &Atomic, x: &DateTimeValue, y: &DateTimeValue, implicit_timezone: i16) -> Result<bool, XPathError> {
    let ordered = matches!(a.ty().primitive(), Type::DateTime | Type::Date | Type::Time);
    if !ordered && op != CompareOp::Eq && op != CompareOp::Ne {
        return Err(fail("XPTY0004", format!("{} values have no order", type_name(a.ty().primitive()))));
    }
    Ok(holds(op, x.instant(implicit_timezone).cmp(&y.instant(implicit_timezone))))
}

/// Whether a and b compare as strings (xs:string, xs:anyURI or xs:untypedAtomic each): what needs a collation.
pub fn compare_as_strings(a: &Atomic, b: &Atomic) -> bool {
    let stringy = |x: &Atomic| matches!(x.ty().primitive(), Type::String | Type::AnyUri | Type::UntypedAtomic);
    stringy(a) && stringy(b)
}

/// a op b as eq, ne, lt, le, gt, ge do: xs:untypedAtomic as xs:string; numbers promoted to a common type (NaN is
/// unequal to everything, itself included); strings and anyURIs by collation (fn:compare's semantics); booleans
/// false < true; QNames eq and ne only; durations and date/time values as F&O 3.1 sections 8.2 and 9.4 compare
/// them, a date/time value without a timezone in implicit_timezone (minutes). XPTY0004 for operands that do not
/// compare.
pub fn value_compare(op: CompareOp, left: &Atomic, right: &Atomic, implicit_timezone: i16, collation: &Collation) -> Result<bool, XPathError> {
    let a = untyped_as_string(left);
    let b = untyped_as_string(right);
    let (pa, pb) = (a.ty().primitive(), b.ty().primitive());
    let (c, unordered) = if a.ty().is_numeric() && b.ty().is_numeric() {
        match kind_of(&a).max(kind_of(&b)) {
            Numeric::Integer => match (a.as_integer(), b.as_integer()) {
                (Some(x), Some(y)) => (x.cmp(y), false),
                _ => (Ordering::Equal, true),
            },
            Numeric::Decimal => (as_decimal_value(&a).cmp(&as_decimal_value(&b)), false),
            Numeric::Float => compare_real(as_float_value(&a), as_float_value(&b)),
            Numeric::Double => compare_real(as_double_value(&a), as_double_value(&b)),
        }
    } else if is_string_like(pa) && is_string_like(pb) {
        (collation.compare(a.as_str().unwrap_or_default(), b.as_str().unwrap_or_default()), false)
    } else if pa == Type::Boolean && pb == Type::Boolean {
        (a.as_bool().cmp(&b.as_bool()), false)
    } else if let (Some(x), Some(y)) = (a.as_binary(), b.as_binary())
        && pa == pb
    {
        // F&O 3.1 section 11.1: octet by octet, unsigned; a value that runs out first is the smaller.
        (x.cmp(y), false)
    } else if matches!(pa, Type::QName | Type::Notation) && pa == pb {
        if op != CompareOp::Eq && op != CompareOp::Ne {
            return Err(fail("XPTY0004", format!("{} values have no order", type_name(a.ty()))));
        }
        let (Some(x), Some(y)) = (a.as_qname(), b.as_qname()) else {
            return Err(fail("XPTY0004", format!("{} values have no order", type_name(a.ty()))));
        };
        let equal = x.uri == y.uri && x.local == y.local;
        return Ok(if op == CompareOp::Eq { equal } else { !equal });
    } else if let (Some(x), Some(y)) = (a.as_duration(), b.as_duration()) {
        return compare_durations(op, &a, x, &b, y);
    } else if let (Some(x), Some(y)) = (a.as_date_time(), b.as_date_time())
        && pa == pb
    {
        return compare_date_times(op, &a, x, y, implicit_timezone);
    } else {
        return Err(fail("XPTY0004", format!("an {} and an {} cannot be compared", type_name(a.ty()), type_name(b.ty()))));
    };
    if unordered {
        return Ok(op == CompareOp::Ne);
    }
    Ok(holds(op, c))
}

/// One pair of a general comparison (=, !=, <, <=, >, >=): both xs:untypedAtomic as strings; one of them cast to
/// xs:double when the other is numeric, else to the other's primitive type; then value_compare. resolver resolves the
/// prefix of an untyped value compared with a QName; strings compare by collation.
pub fn general_compare_pair(op: CompareOp, a: &Atomic, b: &Atomic, resolver: Option<PrefixResolver<'_>>, implicit_timezone: i16, collation: &Collation) -> Result<bool, XPathError> {
    let untyped_a = a.ty() == Type::UntypedAtomic;
    let untyped_b = b.ty() == Type::UntypedAtomic;
    if untyped_a == untyped_b {
        return value_compare(op, a, b, implicit_timezone, collation); // both untyped compare as strings there
    }
    let (untyped, other) = if untyped_a { (a, b) } else { (b, a) };
    let target = if other.ty().is_numeric() { Type::Double } else { other.ty().primitive() };
    let cast_value = cast(untyped, target, resolver)?;
    if untyped_a { value_compare(op, &cast_value, b, implicit_timezone, collation) } else { value_compare(op, a, &cast_value, implicit_timezone, collation) }
}
