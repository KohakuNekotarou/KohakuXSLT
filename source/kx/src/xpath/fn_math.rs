//! The math functions of F&O 3.1 section 4.8: math:pi, math:exp, math:exp10, math:log, math:log10, math:pow,
//! math:sqrt and the six trigonometric functions with math:atan2, on xs:double values. They follow IEEE 754-2008 as
//! the platform's floating-point library computes them (the special values - signed zeros, infinities, NaN - come
//! out as the specification's examples have them); math:exp10 of a whole number is the correctly rounded power of
//! ten, and math:pow with an xs:integer exponent is IEEE's pown, its sign taken from the exact exponent.

use std::f64::consts::PI;

use super::context::MATH_NAMESPACE;
use super::functions::{FunctionLibrary, atomic_of, define, optional_atomic};
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::xdm::item::{Atomic, AtomicValue, Item, Sequence};

fn double_value(v: f64) -> Sequence {
    vec![Item::Atomic(Atomic::double(v))]
}

/// The value of an xs:double? argument; None for an empty sequence.
fn double_arg(arg: &[Item]) -> Option<f64> {
    optional_atomic(arg).and_then(Atomic::as_double)
}

/// The value of an xs:double argument (the conversion made sure there is one).
fn required_double(arg: &[Item]) -> Result<f64, XPathError> {
    atomic_of(arg)?.as_double().ok_or_else(|| XPathError::new("XPTY0004", "an xs:double is required"))
}

/// x raised to the integer y (IEEE 754-2008 pown): 1 for y = 0, whatever x is; otherwise |x| to the power y, negative
/// when x is negative (its sign bit set: -0 too) and y odd. The parity comes from y's exact value, so an odd exponent
/// past 2^53 keeps the sign that rounding it to a double would lose.
pub fn pown(x: f64, y: &Integer) -> f64 {
    if y.sign() == 0 {
        return 1.0;
    }
    let odd = Integer::div_mod(y, &Integer::from(2)).is_some_and(|(_, r)| r.sign() != 0);
    let magnitude = x.abs().powf(y.to_f64());
    if odd && x.is_sign_negative() { -magnitude } else { magnitude }
}

/// Ten raised to x: for a whole number up to 400 in magnitude, the double nearest 10^x (read from its decimal form;
/// beyond the doubles' range that is an infinity or zero); otherwise the platform's pow.
pub fn exp10(x: f64) -> f64 {
    if x.fract() == 0.0 && x.abs() <= 400.0 {
        return format!("1e{}", x as i32).parse().unwrap_or(f64::NAN);
    }
    10f64.powf(x)
}

/// math:pow's exponent (xs:numeric): an integer of any size, or any other number as an xs:double.
enum Exponent<'a> {
    Integer(&'a Integer),
    Real(f64),
}

fn exponent(arg: &[Item]) -> Result<Exponent<'_>, XPathError> {
    let a = atomic_of(arg)?;
    Ok(match a.value() {
        AtomicValue::Integer(i) => Exponent::Integer(i),
        AtomicValue::Decimal(d) => Exponent::Real(d.to_f64()),
        AtomicValue::Double(d) => Exponent::Real(*d),
        AtomicValue::Float(f) => Exponent::Real(f64::from(*f)),
        AtomicValue::String(_)
        | AtomicValue::Boolean(_)
        | AtomicValue::QName(_)
        | AtomicValue::DateTime(_)
        | AtomicValue::Duration(_)
        | AtomicValue::Binary(_) => return Err(XPathError::new("XPTY0004", "the exponent of math:pow must be a number")),
    })
}

/// A function of one xs:double? giving an xs:double?.
fn define_unary(lib: &mut FunctionLibrary, local: &str, f: fn(f64) -> f64) {
    define(lib, MATH_NAMESPACE, local, &["xs:double?"], move |_, a| Ok(double_arg(&a[0]).map(|x| double_value(f(x))).unwrap_or_default()));
}

pub fn register_math_functions(lib: &mut FunctionLibrary) {
    define(lib, MATH_NAMESPACE, "pi", &[], |_, _| Ok(double_value(PI)));
    define_unary(lib, "exp", f64::exp);
    define_unary(lib, "exp10", exp10);
    define_unary(lib, "log", f64::ln);
    define_unary(lib, "log10", f64::log10);
    define_unary(lib, "sqrt", f64::sqrt);
    define_unary(lib, "sin", f64::sin);
    define_unary(lib, "cos", f64::cos);
    define_unary(lib, "tan", f64::tan);
    define_unary(lib, "asin", f64::asin);
    define_unary(lib, "acos", f64::acos);
    define_unary(lib, "atan", f64::atan);
    define(lib, MATH_NAMESPACE, "pow", &["xs:double?", "xs:numeric"], |_, a| {
        let Some(x) = double_arg(&a[0]) else {
            return Ok(Sequence::new());
        };
        Ok(double_value(match exponent(&a[1])? {
            Exponent::Integer(y) => pown(x, y),
            Exponent::Real(y) => x.powf(y),
        }))
    });
    define(lib, MATH_NAMESPACE, "atan2", &["xs:double", "xs:double"], |_, a| Ok(double_value(required_double(&a[0])?.atan2(required_double(&a[1])?))));
}
