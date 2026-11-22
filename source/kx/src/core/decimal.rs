//! Arbitrary-precision decimals (xs:decimal's value space): an Integer mantissa times 10 to the power -scale.
//! Normalized - scale >= 0, and a mantissa with scale > 0 does not end in a zero digit - so equal values are equal
//! fields (Eq and Hash are the fields').

use std::cmp::Ordering;
use std::fmt;

use super::integer::Integer;

/// Division and modulus keep this many significant digits, truncated (XPath leaves the precision to the
/// implementation, at least 16 digits for XSD 1.1; a W3C test needs the 19th).
pub const DECIMAL_DIVISION_DIGITS: i64 = 40;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Decimal {
    mantissa: Integer,
    scale: i64,
}

/// A count of decimal digits as a power of ten (no value has more digits than fit a u32).
fn digits(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn abs(v: &Integer) -> Integer {
    if v.sign() < 0 { -v } else { v.clone() }
}

/// The mantissas of a and b brought to the same scale, and that scale.
fn align(a: &Decimal, b: &Decimal) -> (Integer, Integer, i64) {
    let scale = a.scale.max(b.scale);
    (a.mantissa.multiply_pow10(digits(scale - a.scale)), b.mantissa.multiply_pow10(digits(scale - b.scale)), scale)
}

impl From<Integer> for Decimal {
    fn from(value: Integer) -> Self {
        Self { mantissa: value, scale: 0 }
    }
}

impl From<i64> for Decimal {
    fn from(value: i64) -> Self {
        Self::from(Integer::from(value))
    }
}

impl Decimal {
    /// mantissa * 10^-scale, normalized (a negative scale multiplies the mantissa out).
    fn make(mantissa: Integer, scale: i64) -> Self {
        if mantissa.sign() == 0 {
            return Self::default();
        }
        let (mut mantissa, mut scale) = if scale < 0 { (mantissa.multiply_pow10(digits(-scale)), 0) } else { (mantissa, scale) };
        // Strip trailing zeros of the fraction.
        let ten = Integer::from(10);
        while scale > 0 {
            let Some((q, r)) = Integer::div_mod(&mantissa, &ten) else { break };
            if r.sign() != 0 {
                break;
            }
            mantissa = q;
            scale -= 1;
        }
        Self { mantissa, scale }
    }

    /// [+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+) (XSD 1.1, no white space); None for anything else.
    pub fn parse(lexical: &str) -> Option<Self> {
        let bytes = lexical.as_bytes();
        let mut p = 0;
        let mut digit_text = String::with_capacity(bytes.len());
        if let Some(&sign @ (b'+' | b'-')) = bytes.first() {
            if sign == b'-' {
                digit_text.push('-');
            }
            p = 1;
        }
        let mut integer_digits = 0;
        while p < bytes.len() && bytes[p].is_ascii_digit() {
            digit_text.push(char::from(bytes[p]));
            p += 1;
            integer_digits += 1;
        }
        let mut fraction_digits = 0i64;
        if bytes.get(p) == Some(&b'.') {
            p += 1;
            while p < bytes.len() && bytes[p].is_ascii_digit() {
                digit_text.push(char::from(bytes[p]));
                p += 1;
                fraction_digits += 1;
            }
        }
        if p != bytes.len() || integer_digits + fraction_digits == 0 {
            return None;
        }
        Some(Self::make(Integer::parse(&digit_text)?, fraction_digits))
    }

    /// The double's exact binary value; None for NaN and the infinities.
    pub fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        if value == value.trunc() {
            return Some(Self::from(Integer::from_f64(value)));
        }
        // |value| = m * 2^e with e < 0 (the value is not an integer) = m * 5^k / 10^k, k = -e.
        let bits = value.abs().to_bits();
        let exponent_bits = ((bits >> 52) & 0x7FF) as i64;
        let fraction = bits & ((1 << 52) - 1);
        let (m, e) = if exponent_bits == 0 { (fraction, -1074) } else { (fraction | (1 << 52), exponent_bits - 1075) };
        let k = -e;
        let mut power = Integer::from(1);
        let mut five = Integer::from(5);
        let mut bit = k;
        while bit > 0 {
            if bit & 1 == 1 {
                power = &power * &five;
            }
            bit >>= 1;
            if bit > 0 {
                five = &five * &five;
            }
        }
        let m = &Integer::from(m as i64) * &power;
        Some(Self::make(if value < 0.0 { -&m } else { m }, k))
    }

    pub fn mantissa(&self) -> &Integer {
        &self.mantissa
    }

    pub fn scale(&self) -> i64 {
        self.scale
    }

    pub fn sign(&self) -> i32 {
        self.mantissa.sign()
    }

    pub fn is_integer(&self) -> bool {
        self.scale == 0
    }

    /// Truncated toward zero.
    pub fn to_integer(&self) -> Integer {
        if self.scale == 0 {
            return self.mantissa.clone();
        }
        Integer::div_mod(&self.mantissa, &Integer::pow10(digits(self.scale))).map_or_else(Integer::default, |(q, _)| q)
    }

    /// The nearest double (beyond the range an infinity, below it a signed zero: parsing the digits gives both).
    pub fn to_f64(&self) -> f64 {
        self.to_string().parse().unwrap_or(0.0)
    }

    /// The nearest float, as to_f64.
    pub fn to_f32(&self) -> f32 {
        self.to_string().parse().unwrap_or(0.0)
    }

    /// a / b to DECIMAL_DIVISION_DIGITS significant digits, truncated (exact when it ends sooner); None when b is 0.
    pub fn divide(a: &Self, b: &Self) -> Option<Self> {
        if b.sign() == 0 {
            return None;
        }
        if a.sign() == 0 {
            return Some(Self::default());
        }
        // a / b = (ma / mb) * 10^(sb - sa); ma * 10^k / mb carries at least DECIMAL_DIVISION_DIGITS + 1 digits.
        let k = (DECIMAL_DIVISION_DIGITS + 1 - a.mantissa.decimal_digits() as i64 + b.mantissa.decimal_digits() as i64).max(0);
        let (mut q, r) = Integer::div_mod(&a.mantissa.multiply_pow10(digits(k)), &b.mantissa)?;
        let mut scale = k + a.scale - b.scale;
        if r.sign() != 0 {
            // Not exact: keep DECIMAL_DIVISION_DIGITS significant digits, truncated.
            let extra = q.decimal_digits() as i64 - DECIMAL_DIVISION_DIGITS;
            if extra > 0 {
                q = Integer::div_mod(&q, &Integer::pow10(digits(extra)))?.0;
                scale -= extra;
            }
        }
        Some(Self::make(q, scale))
    }

    /// a / b truncated toward zero, exactly; None when b is 0.
    pub fn integer_divide(a: &Self, b: &Self) -> Option<Integer> {
        if b.sign() == 0 {
            return None;
        }
        let (am, bm, _) = align(a, b);
        Integer::div_mod(&am, &bm).map(|(q, _)| q)
    }

    /// a - b * trunc(a / b), exactly (the sign of a); None when b is 0.
    pub fn modulo(a: &Self, b: &Self) -> Option<Self> {
        if b.sign() == 0 {
            return None;
        }
        let (am, bm, scale) = align(a, b);
        Integer::div_mod(&am, &bm).map(|(_, r)| Self::make(r, scale))
    }

    /// The nearest multiple of 10^-precision; half_even picks how a tie goes.
    fn round_to(&self, precision: i64, half_even: bool) -> Self {
        if precision >= self.scale || self.mantissa.sign() == 0 {
            return self.clone();
        }
        // Whole digits of the value: a multiple of 10^-precision with -precision beyond them is 0, nearer than any other.
        let whole_digits = self.mantissa.decimal_digits() as i64 - self.scale;
        if precision < -whole_digits {
            // (not -precision: it overflows for the smallest i64)
            return Self::default();
        }
        let drop = self.scale - precision; // digits to drop, >= 1
        let unit = Integer::pow10(digits(drop));
        let Some((mut q, r)) = Integer::div_mod(&self.mantissa, &unit) else { return self.clone() }; // truncated toward zero
        if r.sign() != 0 {
            let c = (&abs(&r) * &Integer::from(2)).cmp(&unit); // the dropped part against a half
            let negative = self.mantissa.sign() < 0;
            let away = match c {
                Ordering::Greater => true,
                Ordering::Less => false,
                // A tie: to the even neighbour (q odd moves), or toward positive infinity.
                Ordering::Equal if half_even => Integer::div_mod(&q, &Integer::from(2)).is_some_and(|(_, r2)| r2.sign() != 0),
                Ordering::Equal => !negative,
            };
            if away {
                q = if negative { &q - &Integer::from(1) } else { &q + &Integer::from(1) };
            }
        }
        Self::make(q, precision)
    }

    /// The nearest multiple of 10^-precision, a tie toward positive infinity (fn:round).
    pub fn round(&self, precision: i64) -> Self {
        self.round_to(precision, false)
    }

    /// The nearest multiple of 10^-precision, a tie to the even neighbour (fn:round-half-to-even).
    pub fn round_half_even(&self, precision: i64) -> Self {
        self.round_to(precision, true)
    }

    /// The whole part and what is left, truncated toward zero.
    fn whole_and_rest(&self) -> (Integer, Integer) {
        Integer::div_mod(&self.mantissa, &Integer::pow10(digits(self.scale))).unwrap_or_default()
    }

    pub fn floor(&self) -> Self {
        if self.scale == 0 {
            return self.clone();
        }
        let (q, r) = self.whole_and_rest();
        Self::from(if r.sign() < 0 { &q - &Integer::from(1) } else { q })
    }

    pub fn ceiling(&self) -> Self {
        if self.scale == 0 {
            return self.clone();
        }
        let (q, r) = self.whole_and_rest();
        Self::from(if r.sign() > 0 { &q + &Integer::from(1) } else { q })
    }
}

/// XPath's form: an integer value without a decimal point ("1"), any other with the fewest digits ("-0.25"), never
/// "-0".
impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.scale == 0 {
            return write!(f, "{}", self.mantissa);
        }
        let digit_text = abs(&self.mantissa).to_string();
        if self.mantissa.sign() < 0 {
            f.write_str("-")?;
        }
        let scale = self.scale as usize;
        if digit_text.len() <= scale {
            write!(f, "0.{}{digit_text}", "0".repeat(scale - digit_text.len()))
        } else {
            let (whole, fraction) = digit_text.split_at(digit_text.len() - scale);
            write!(f, "{whole}.{fraction}")
        }
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        let (a, b) = (self.sign(), other.sign());
        if a != b {
            return a.cmp(&b);
        }
        if self.scale == other.scale {
            return self.mantissa.cmp(&other.mantissa);
        }
        let (am, bm, _) = align(self, other);
        am.cmp(&bm)
    }
}

impl std::ops::Add<&Decimal> for &Decimal {
    type Output = Decimal;
    fn add(self, b: &Decimal) -> Decimal {
        let (am, bm, scale) = align(self, b);
        Decimal::make(&am + &bm, scale)
    }
}

impl std::ops::Neg for &Decimal {
    type Output = Decimal;
    fn neg(self) -> Decimal {
        Decimal { mantissa: -&self.mantissa, scale: self.scale }
    }
}

impl std::ops::Sub<&Decimal> for &Decimal {
    type Output = Decimal;
    fn sub(self, b: &Decimal) -> Decimal {
        self + &-b
    }
}

impl std::ops::Mul<&Decimal> for &Decimal {
    type Output = Decimal;
    fn mul(self, b: &Decimal) -> Decimal {
        Decimal::make(&self.mantissa * &b.mantissa, self.scale + b.scale)
    }
}
