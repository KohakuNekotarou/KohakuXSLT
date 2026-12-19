//! The core functions of F&O 3.1: booleans (sections 7.1-7.3), sequences (14.1), comparing sequences (14.2),
//! cardinality (14.3), aggregates (14.4), numbers (4.4, 4.5), the focus (16.1), errors and tracing (3), the
//! accessors fn:string and fn:data (2), and the static context's defaults (16.4).

use std::collections::{BTreeSet, HashMap};

use super::context::{ERR_NAMESPACE, FN_NAMESPACE};
use super::describe::describe_sequence;
use super::expr::atomize_into;
use super::functions::{CallContext, FunctionLibrary, atomic_of, boolean_value, define, integer_value, optional_atomic, string_of};
use super::sequence_types::{SeqTypeC, coerce_argument};
use crate::collation::Collation;
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::xdm::cast::cast;
use crate::xdm::deep_equal::{atomic_equal, deep_equal};
use crate::xdm::item::{Atomic, AtomicValue, Item, Sequence, effective_boolean_value, string_value};
use crate::xdm::operators::{ArithOp, CompareOp, arithmetic, value_compare};
use crate::xdm::types::Type;

type Args = [Sequence];
type R = Result<Sequence, XPathError>;

/// An xs:integer argument as an i64, clamped (positions and precisions far past any sequence or number).
fn clamped_integer(arg: &[Item]) -> Result<i64, XPathError> {
    let v = atomic_of(arg)?.as_integer().cloned().unwrap_or_default();
    Ok(v.as_i64().unwrap_or(if v.sign() < 0 { i64::MIN / 2 } else { i64::MAX / 2 }))
}

/// An xs:double argument's value.
fn double_of(arg: &[Item]) -> Result<f64, XPathError> {
    Ok(atomic_of(arg)?.as_double().unwrap_or(f64::NAN))
}

fn atom(a: Atomic) -> Sequence {
    vec![Item::Atomic(a)]
}

// --- Sequences ---

fn insert_before(a: &mut Args) -> R {
    let mut target = std::mem::take(&mut a[0]);
    let p = clamped_integer(&a[1])?.max(1);
    let at = usize::try_from(p - 1).unwrap_or(usize::MAX).min(target.len());
    let tail = target.split_off(at);
    target.append(&mut a[2]);
    target.extend(tail);
    Ok(target)
}

fn remove(a: &mut Args) -> R {
    let mut out = std::mem::take(&mut a[0]);
    let p = clamped_integer(&a[1])?;
    if p >= 1 && p <= out.len() as i64 {
        out.remove((p - 1) as usize);
    }
    Ok(out)
}

/// fn:round on an xs:double: the nearest integer, a tie toward positive infinity.
pub(crate) fn round_half_up(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// $sourceSeq[fn:round($startingLoc) le position() and position() lt fn:round($startingLoc) + fn:round($length)]
fn subsequence(a: &mut Args) -> R {
    let start = round_half_up(double_of(&a[1])?);
    let end = if a.len() > 2 { start + round_half_up(double_of(&a[2])?) } else { f64::INFINITY };
    let mut out = Sequence::new();
    if start.is_nan() || end.is_nan() {
        return Ok(out);
    }
    let seq = &a[0];
    let mut p = start.max(1.0);
    while p < end && p <= seq.len() as f64 {
        out.push(seq[p as usize - 1].clone());
        p += 1.0;
    }
    Ok(out)
}

/// The bucket of distinct-values: values equal under eq (NaN equal to NaN) always share one - numbers by their
/// value as an xs:float (eq compares numbers exactly, as floats or as doubles, and both kinds of equality survive
/// rounding to a float), strings, URIs and untyped values by their text, date/time values by their primitive type and
/// their instant in the implicit timezone, durations by their months and seconds whatever their type.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) enum DistinctKey {
    Text(String),
    Boolean(bool),
    NaN,
    /// A float's bits (+0 for -0, as -0 eq 0).
    Number(u32),
    /// QName (true) or NOTATION, by namespace and local name.
    QName(bool, String, String),
    DateTime(Type, i128, String),
    Duration(i64, String),
    Other(Type, String),
    /// A string, URI or untyped value under a collation other than the codepoint collation: its collation key.
    Collated(Vec<u8>),
}

pub(crate) fn distinct_key(a: &Atomic, implicit_timezone: i16, collation: &Collation) -> Result<DistinctKey, XPathError> {
    if let Some(v) = a.as_date_time() {
        let instant = v.instant(implicit_timezone);
        return Ok(DistinctKey::DateTime(a.ty().primitive(), instant.seconds, instant.fraction.to_string()));
    }
    if let Some(v) = a.as_duration() {
        return Ok(DistinctKey::Duration(v.months, v.seconds.to_string()));
    }
    let t = a.ty();
    let p = t.primitive();
    if matches!(p, Type::String | Type::UntypedAtomic | Type::AnyUri) {
        let text = a.as_str().unwrap_or_default();
        return Ok(if collation.is_codepoint() { DistinctKey::Text(text.to_owned()) } else { DistinctKey::Collated(collation.key(text)) });
    }
    if p == Type::Boolean {
        return Ok(DistinctKey::Boolean(a.as_bool() == Some(true)));
    }
    if t.is_numeric() {
        let f = cast(a, Type::Float, None)?.as_float().unwrap_or(f32::NAN);
        if f.is_nan() {
            return Ok(DistinctKey::NaN);
        }
        return Ok(DistinctKey::Number(if f == 0.0 { 0.0f32 } else { f }.to_bits()));
    }
    if let (Type::QName | Type::Notation, Some(q)) = (p, a.as_qname()) {
        return Ok(DistinctKey::QName(p == Type::QName, q.uri.clone(), q.local.clone()));
    }
    Ok(DistinctKey::Other(t, a.canonical()))
}

fn distinct_values(call: &mut CallContext<'_>, a: &mut Args) -> R {
    let collation = call.collation(a.get(1).map(Vec::as_slice))?;
    let tz = call.dynamic.implicit_timezone;
    let mut out = Sequence::new();
    let mut buckets: HashMap<DistinctKey, Vec<usize>> = HashMap::new();
    for item in std::mem::take(&mut a[0]) {
        let Item::Atomic(v) = &item else {
            continue;
        };
        let bucket = buckets.entry(distinct_key(v, tz, &collation)?).or_default();
        let seen = bucket.iter().any(|&i| matches!(&out[i], Item::Atomic(o) if atomic_equal(o, v, true, tz, &collation)));
        if !seen {
            bucket.push(out.len());
            out.push(item);
        }
    }
    Ok(out)
}

fn index_of(call: &mut CallContext<'_>, a: &mut Args) -> R {
    let collation = call.collation(a.get(2).map(Vec::as_slice))?;
    let search = atomic_of(&a[1])?;
    let tz = call.dynamic.implicit_timezone;
    Ok(a[0]
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, Item::Atomic(x) if atomic_equal(x, search, false, tz, &collation)))
        .map(|(i, _)| Item::Atomic(Atomic::integer(Integer::from(i as i64 + 1))))
        .collect())
}

// --- Aggregates ---

fn incompatible(function: &str, a: &Atomic) -> XPathError {
    XPathError::new("FORG0006", format!("{function} cannot take a value of type xs:{} here", a.ty().local_name()))
}

fn first_atomic(c: &[Item]) -> Option<&Atomic> {
    optional_atomic(c)
}

/// The converted sequence of the aggregate functions: untyped values cast to xs:double.
fn converted(arg: &[Item]) -> R {
    arg.iter()
        .map(|item| match item {
            Item::Atomic(a) if a.ty() == Type::UntypedAtomic => cast(a, Type::Double, None).map(Item::Atomic),
            _ => Ok(item.clone()),
        })
        .collect()
}

fn is_nan(a: &Atomic) -> bool {
    match a.value() {
        AtomicValue::Double(d) => d.is_nan(),
        AtomicValue::Float(f) => f.is_nan(),
        _ => false,
    }
}

/// Values of several primitive types made one (F&O 3.1 section 14.4.3): string and anyURI as string; decimal and
/// float as float; decimal, float and double as double. FORG0006 for any other mixture, and for types without an
/// order.
fn unify(c: &mut Sequence, function: &str) -> Result<(), XPathError> {
    let primitives: BTreeSet<Type> = c.iter().filter_map(|item| optional_atomic(std::slice::from_ref(item))).map(|a| a.ty().primitive()).collect();
    let only = |allowed: &[Type]| primitives.iter().all(|p| allowed.contains(p));
    if primitives.len() > 1 {
        let target = if only(&[Type::String, Type::AnyUri]) {
            Type::String
        } else if only(&[Type::Decimal, Type::Float]) {
            Type::Float
        } else if only(&[Type::Decimal, Type::Float, Type::Double]) {
            Type::Double
        } else {
            return Err(first_atomic(c).map_or_else(|| XPathError::new("FORG0006", format!("{function} cannot take these values")), |a| incompatible(function, a)));
        };
        // A value already of the target type keeps its own (an xs:token stays one: qt3 fn-max-18).
        for item in c.iter_mut() {
            if let Item::Atomic(a) = item
                && !a.ty().is_subtype_of(target)
            {
                let converted = cast(a, target, None)?;
                *item = Item::Atomic(converted);
            }
        }
    }
    if let Some(a) = first_atomic(c)
        && matches!(a.ty().primitive(), Type::QName | Type::Notation)
    {
        return Err(incompatible(function, a));
    }
    Ok(())
}

fn min_max(call: &mut CallContext<'_>, a: &mut Args, max: bool) -> R {
    let collation = call.collation(a.get(1).map(Vec::as_slice))?;
    let mut c = converted(&a[0])?;
    if c.is_empty() {
        return Ok(c);
    }
    let function = if max { "fn:max" } else { "fn:min" };
    unify(&mut c, function)?;
    ordered(&c, function)?;
    let mut best = 0;
    for i in 0..c.len() {
        let Item::Atomic(v) = &c[i] else {
            continue;
        };
        if is_nan(v) {
            return Ok(vec![c.swap_remove(i)]);
        }
        if i > 0
            && let Item::Atomic(b) = &c[best]
            && value_compare(if max { CompareOp::Gt } else { CompareOp::Lt }, v, b, call.dynamic.implicit_timezone, &collation)?
        {
            best = i;
        }
    }
    Ok(vec![c.swap_remove(best)])
}

/// The families of values one call of fn:min, fn:max, fn:sum or fn:avg may hold together (F&O 3.1 section 14.4):
/// numbers, yearMonthDurations, dayTimeDurations; for fn:min and fn:max one date/time type with an order too.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Number,
    YearMonth,
    DayTime,
    Ordered(Type),
    Other,
}

fn family_of(a: &Atomic) -> Family {
    let t = a.ty();
    if t.is_numeric() {
        Family::Number
    } else if t.is_subtype_of(Type::YearMonthDuration) {
        Family::YearMonth
    } else if t.is_subtype_of(Type::DayTimeDuration) {
        Family::DayTime
    } else if matches!(t.primitive(), Type::DateTime | Type::Date | Type::Time) {
        Family::Ordered(t.primitive())
    } else {
        Family::Other
    }
}

/// FORG0006 unless the durations and date/time values among c (already unified) are of one family with an order:
/// xs:duration itself and the g types have none, and yearMonthDurations and dayTimeDurations do not mix.
fn ordered(c: &[Item], function: &str) -> Result<(), XPathError> {
    let mut seen: Option<Family> = None;
    for item in c {
        let Item::Atomic(a) = item else { continue };
        if !a.ty().is_duration() && !a.ty().is_date_time() {
            continue;
        }
        let family = family_of(a);
        if family == Family::Other || seen.is_some_and(|f| f != family) {
            return Err(incompatible(function, a));
        }
        seen = Some(family);
    }
    Ok(())
}

/// The converted sequence of fn:sum and fn:avg: numbers, or yearMonthDurations, or dayTimeDurations (F&O 3.1
/// sections 14.4.1 and 14.4.5); FORG0006 for anything else or a mixture.
fn addable(arg: &[Item], function: &str) -> R {
    let c = converted(arg)?;
    let mut seen: Option<Family> = None;
    for item in &c {
        let Item::Atomic(a) = item else { continue };
        let family = family_of(a);
        if !matches!(family, Family::Number | Family::YearMonth | Family::DayTime) || seen.is_some_and(|f| f != family) {
            return Err(incompatible(function, a));
        }
        seen = Some(family);
    }
    Ok(c)
}

fn total(c: Sequence, implicit_timezone: i16) -> Result<Atomic, XPathError> {
    // The values were converted to xs:anyAtomicType*: atomic, all of them.
    let mut values = c.into_iter().filter_map(|item| match item {
        Item::Atomic(a) => Some(a),
        _ => None,
    });
    let first = values.next().ok_or_else(|| XPathError::new("FORG0006", "there is nothing to add up"))?;
    values.try_fold(first, |total, a| arithmetic(ArithOp::Add, &total, &a, implicit_timezone))
}

fn sum(call: &CallContext<'_>, a: &mut Args) -> R {
    let c = addable(&a[0], "fn:sum")?;
    if c.is_empty() {
        return Ok(if a.len() > 1 { std::mem::take(&mut a[1]) } else { integer_value(0) });
    }
    Ok(atom(total(c, call.dynamic.implicit_timezone)?))
}

fn avg(call: &CallContext<'_>, a: &mut Args) -> R {
    let c = addable(&a[0], "fn:avg")?;
    if c.is_empty() {
        return Ok(Sequence::new());
    }
    let tz = call.dynamic.implicit_timezone;
    let count = Atomic::integer(Integer::from(c.len() as i64));
    Ok(atom(arithmetic(ArithOp::Divide, &total(c, tz)?, &count, tz)?))
}

// --- Numbers ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rounding {
    Abs,
    Ceiling,
    Floor,
    Round,
    HalfEven,
}

/// A float or double rounded as F&O 3.1 section 4.4 says: NaN, the infinities and zeros as they are; the decimal
/// rounding of the exact binary value; a negative value rounded to zero is negative zero.
fn round_binary(v: f64, how: Rounding, precision: i64, is_float: bool) -> f64 {
    match how {
        Rounding::Abs => return v.abs(),
        Rounding::Ceiling => return v.ceil(),
        Rounding::Floor => return v.floor(),
        Rounding::Round | Rounding::HalfEven => {}
    }
    if v.is_nan() || v.is_infinite() || v == 0.0 {
        return v;
    }
    if precision >= 0 && v.abs() >= 9_007_199_254_740_992.0 {
        return v; // 2^53: already a whole number
    }
    let Some(d) = Decimal::from_f64(v) else {
        return v;
    };
    let d = if how == Rounding::Round { d.round(precision) } else { d.round_half_even(precision) };
    let r = if is_float { f64::from(d.to_f32()) } else { d.to_f64() };
    if r == 0.0 && v < 0.0 { -0.0 } else { r }
}

fn rounded(arg: &[Item], how: Rounding, precision: i64) -> R {
    let Some(a) = optional_atomic(arg) else {
        return Ok(Sequence::new());
    };
    Ok(atom(match a.value() {
        AtomicValue::Integer(v) => match how {
            Rounding::Abs => Atomic::integer(if v.sign() < 0 { -v } else { v.clone() }),
            Rounding::Ceiling | Rounding::Floor => Atomic::integer(v.clone()),
            _ if precision >= 0 => Atomic::integer(v.clone()),
            _ => {
                let d = Decimal::from(v.clone());
                Atomic::integer(if how == Rounding::Round { d.round(precision) } else { d.round_half_even(precision) }.to_integer())
            }
        },
        AtomicValue::Decimal(v) => Atomic::decimal(match how {
            Rounding::Abs => {
                if v.sign() < 0 {
                    -v
                } else {
                    v.clone()
                }
            }
            Rounding::Ceiling => v.ceiling(),
            Rounding::Floor => v.floor(),
            Rounding::Round => v.round(precision),
            Rounding::HalfEven => v.round_half_even(precision),
        }),
        AtomicValue::Float(f) => Atomic::float(round_binary(f64::from(*f), how, precision, true) as f32),
        AtomicValue::Double(d) => Atomic::double(round_binary(*d, how, precision, false)),
        _ => return Err(XPathError::new("XPTY0004", format!("xs:{} is not a number", a.ty().local_name()))),
    }))
}

fn number_of(arg: &[Item]) -> Sequence {
    let value = optional_atomic(arg).and_then(|a| cast(a, Type::Double, None).ok()).unwrap_or_else(|| Atomic::double(f64::NAN));
    atom(value)
}

/// The context item converted as an argument of the given type.
fn context_argument(call: &CallContext<'_>, ty: &SeqTypeC) -> R {
    coerce_argument(vec![call.focus.context_item()?.clone()], ty)
}

// --- Errors ---

fn raise_error(a: &Args) -> XPathError {
    let (mut local, mut uri, mut prefix) = ("FOER0000".to_owned(), None, String::new());
    if let Some(q) = a.first().and_then(|arg| optional_atomic(arg)).and_then(Atomic::as_qname) {
        local.clone_from(&q.local);
        uri = (q.uri != ERR_NAMESPACE).then(|| q.uri.clone());
        prefix.clone_from(&q.prefix);
    }
    let message = match a.get(1) {
        Some(m) => optional_atomic(m).and_then(Atomic::as_str).unwrap_or_default().to_owned(),
        None => "fn:error was called".to_owned(),
    };
    let mut e = XPathError::new(local, message);
    e.code_namespace = uri;
    // What xsl:catch sees as err:value, and whether err:description has a value (XSLT 3.0 section 8.3).
    e.detail = Some(crate::core::error::ErrorDetail::with_prefix(a.get(2).cloned().unwrap_or_default(), a.len() >= 2, prefix));
    e
}

/// fn:trace: the value, its description written to the dynamic context's trace (when it has one).
fn trace(call: &mut CallContext<'_>, a: &mut Args) -> R {
    if let Some(sink) = call.dynamic.trace.as_mut() {
        let label = match a.get(1) {
            Some(l) => optional_atomic(l).and_then(Atomic::as_str).unwrap_or_default().to_owned(),
            None => "trace".to_owned(),
        };
        sink(&format!("{label}: {}", describe_sequence(&a[0])));
    }
    Ok(std::mem::take(&mut a[0]))
}

fn string_value_of(v: &[Item]) -> R {
    Ok(string_of(v.first().map(string_value).transpose()?.unwrap_or_default(), Type::String))
}

fn data(v: &[Item]) -> R {
    let mut out = Sequence::new();
    atomize_into(v, &mut out)?;
    Ok(out)
}

pub fn register_core_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    // Booleans.
    define(lib, fn_, "true", &[], |_, _| Ok(boolean_value(true)));
    define(lib, fn_, "false", &[], |_, _| Ok(boolean_value(false)));
    define(lib, fn_, "boolean", &["item()*"], |_, a| Ok(boolean_value(effective_boolean_value(&a[0])?)));
    define(lib, fn_, "not", &["item()*"], |_, a| Ok(boolean_value(!effective_boolean_value(&a[0])?)));
    // Sequences.
    define(lib, fn_, "empty", &["item()*"], |_, a| Ok(boolean_value(a[0].is_empty())));
    define(lib, fn_, "exists", &["item()*"], |_, a| Ok(boolean_value(!a[0].is_empty())));
    define(lib, fn_, "head", &["item()*"], |_, a| Ok(a[0].first().cloned().into_iter().collect()));
    define(lib, fn_, "tail", &["item()*"], |_, a| Ok(if a[0].is_empty() { Sequence::new() } else { a[0].split_off(1) }));
    define(lib, fn_, "insert-before", &["item()*", "xs:integer", "item()*"], |_, a| insert_before(a));
    define(lib, fn_, "remove", &["item()*", "xs:integer"], |_, a| remove(a));
    define(lib, fn_, "reverse", &["item()*"], |_, a| {
        let mut out = std::mem::take(&mut a[0]);
        out.reverse();
        Ok(out)
    });
    define(lib, fn_, "subsequence", &["item()*", "xs:double"], |_, a| subsequence(a));
    define(lib, fn_, "subsequence", &["item()*", "xs:double", "xs:double"], |_, a| subsequence(a));
    define(lib, fn_, "unordered", &["item()*"], |_, a| Ok(std::mem::take(&mut a[0])));
    define(lib, fn_, "distinct-values", &["xs:anyAtomicType*"], distinct_values);
    define(lib, fn_, "distinct-values", &["xs:anyAtomicType*", "xs:string"], distinct_values);
    define(lib, fn_, "index-of", &["xs:anyAtomicType*", "xs:anyAtomicType"], index_of);
    define(lib, fn_, "index-of", &["xs:anyAtomicType*", "xs:anyAtomicType", "xs:string"], index_of);
    define(lib, fn_, "deep-equal", &["item()*", "item()*"], |call, a| {
        let collation = call.collation(None)?;
        Ok(boolean_value(deep_equal(&a[0], &a[1], call.dynamic.implicit_timezone, &collation)?))
    });
    define(lib, fn_, "deep-equal", &["item()*", "item()*", "xs:string"], |call, a| {
        let collation = call.collation(Some(&a[2]))?;
        Ok(boolean_value(deep_equal(&a[0], &a[1], call.dynamic.implicit_timezone, &collation)?))
    });
    define(lib, fn_, "zero-or-one", &["item()*"], |_, a| {
        if a[0].len() > 1 {
            return Err(XPathError::new("FORG0003", format!("fn:zero-or-one was given {} items", a[0].len())));
        }
        Ok(std::mem::take(&mut a[0]))
    });
    define(lib, fn_, "one-or-more", &["item()*"], |_, a| {
        if a[0].is_empty() {
            return Err(XPathError::new("FORG0004", "fn:one-or-more was given an empty sequence"));
        }
        Ok(std::mem::take(&mut a[0]))
    });
    define(lib, fn_, "exactly-one", &["item()*"], |_, a| {
        if a[0].len() != 1 {
            return Err(XPathError::new("FORG0005", format!("fn:exactly-one was given {} items", a[0].len())));
        }
        Ok(std::mem::take(&mut a[0]))
    });
    define(lib, fn_, "count", &["item()*"], |_, a| Ok(integer_value(a[0].len() as i64)));
    // Aggregates.
    define(lib, fn_, "sum", &["xs:anyAtomicType*"], |call, a| sum(call, a));
    define(lib, fn_, "sum", &["xs:anyAtomicType*", "xs:anyAtomicType?"], |call, a| sum(call, a));
    define(lib, fn_, "avg", &["xs:anyAtomicType*"], |call, a| avg(call, a));
    define(lib, fn_, "max", &["xs:anyAtomicType*"], |call, a| min_max(call, a, true));
    define(lib, fn_, "max", &["xs:anyAtomicType*", "xs:string"], |call, a| min_max(call, a, true));
    define(lib, fn_, "min", &["xs:anyAtomicType*"], |call, a| min_max(call, a, false));
    define(lib, fn_, "min", &["xs:anyAtomicType*", "xs:string"], |call, a| min_max(call, a, false));
    // Numbers.
    define(lib, fn_, "abs", &["xs:numeric?"], |_, a| rounded(&a[0], Rounding::Abs, 0));
    define(lib, fn_, "ceiling", &["xs:numeric?"], |_, a| rounded(&a[0], Rounding::Ceiling, 0));
    define(lib, fn_, "floor", &["xs:numeric?"], |_, a| rounded(&a[0], Rounding::Floor, 0));
    define(lib, fn_, "round", &["xs:numeric?"], |_, a| rounded(&a[0], Rounding::Round, 0));
    define(lib, fn_, "round", &["xs:numeric?", "xs:integer"], |_, a| rounded(&a[0], Rounding::Round, clamped_integer(&a[1])?));
    define(lib, fn_, "round-half-to-even", &["xs:numeric?"], |_, a| rounded(&a[0], Rounding::HalfEven, 0));
    define(lib, fn_, "round-half-to-even", &["xs:numeric?", "xs:integer"], |_, a| rounded(&a[0], Rounding::HalfEven, clamped_integer(&a[1])?));
    define(lib, fn_, "number", &[], |call, _| Ok(number_of(&context_argument(call, &SeqTypeC::atomic(Type::AnyAtomic, true))?)));
    define(lib, fn_, "number", &["xs:anyAtomicType?"], |_, a| Ok(number_of(&a[0])));
    // The focus.
    define(lib, fn_, "position", &[], |call, _| Ok(integer_value(call.focus.position()? as i64)));
    define(lib, fn_, "last", &[], |call, _| Ok(integer_value(call.focus.size()? as i64)));
    // Errors and tracing.
    define(lib, fn_, "error", &[], |_, a| Err(raise_error(a)));
    define(lib, fn_, "error", &["xs:QName?"], |_, a| Err(raise_error(a)));
    define(lib, fn_, "error", &["xs:QName?", "xs:string"], |_, a| Err(raise_error(a)));
    define(lib, fn_, "error", &["xs:QName?", "xs:string", "item()*"], |_, a| Err(raise_error(a)));
    define(lib, fn_, "trace", &["item()*"], trace);
    define(lib, fn_, "trace", &["item()*", "xs:string"], trace);
    // Accessors.
    define(lib, fn_, "string", &[], |call, _| string_value_of(std::slice::from_ref(call.focus.context_item()?)));
    define(lib, fn_, "string", &["item()?"], |_, a| string_value_of(&a[0]));
    define(lib, fn_, "data", &[], |call, _| data(std::slice::from_ref(call.focus.context_item()?)));
    define(lib, fn_, "data", &["item()*"], |_, a| data(&a[0]));
    // The static context.
    define(lib, fn_, "static-base-uri", &[], |call, _| {
        Ok(if call.site.base_uri.is_empty() { Sequence::new() } else { string_of(call.site.base_uri.clone(), Type::AnyUri) })
    });
    define(lib, fn_, "default-collation", &[], |call, _| Ok(string_of(call.site.default_collation.to_string(), Type::String)));
    define(lib, fn_, "default-language", &[], |_, _| Ok(string_of("en", Type::Language)));
}
