//! Arbitrary-precision integers (xs:integer's value space): an i64 while the value fits, sign and magnitude beyond.
//! Values that fit an i64 are always held in that small form, so the representation is canonical: equal values
//! are equal fields (Eq and Hash are the fields').

use std::cmp::Ordering;
use std::fmt;

/// Base 2^32, least significant first, no high zero limbs.
type Limbs = Vec<u32>;

/// 10^9: the decimal digits a limb-sized step carries.
const CHUNK: u32 = 1_000_000_000;
const CHUNK_DIGITS: usize = 9;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Integer {
    /// The value, when mag is empty.
    small: i64,
    /// The sign, when mag is not empty.
    negative: bool,
    /// The magnitude, when the value does not fit an i64.
    mag: Limbs,
}

fn trim(m: &mut Limbs) {
    while m.last() == Some(&0) {
        m.pop();
    }
}

fn from_u64(mut v: u64) -> Limbs {
    let mut m = Limbs::new();
    while v != 0 {
        m.push(v as u32);
        v >>= 32;
    }
    m
}

fn compare_magnitudes(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add_magnitudes(a: &[u32], b: &[u32]) -> Limbs {
    let (longer, shorter) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut sum = vec![0u32; longer.len() + 1];
    let mut carry = 0u64;
    for i in 0..longer.len() {
        let s = u64::from(longer[i]) + u64::from(shorter.get(i).copied().unwrap_or(0)) + carry;
        sum[i] = s as u32;
        carry = s >> 32;
    }
    sum[longer.len()] = carry as u32;
    trim(&mut sum);
    sum
}

/// a - b, where a >= b.
fn subtract_magnitudes(a: &[u32], b: &[u32]) -> Limbs {
    let mut difference = vec![0u32; a.len()];
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let mut d = i64::from(a[i]) - borrow - i64::from(b.get(i).copied().unwrap_or(0));
        borrow = i64::from(d < 0);
        if d < 0 {
            d += 1 << 32;
        }
        difference[i] = d as u32;
    }
    trim(&mut difference);
    difference
}

fn multiply_magnitudes(a: &[u32], b: &[u32]) -> Limbs {
    if a.is_empty() || b.is_empty() {
        return Limbs::new();
    }
    let mut product = vec![0u32; a.len() + b.len()];
    for i in 0..a.len() {
        let mut carry = 0u64;
        for j in 0..b.len() {
            let t = u64::from(a[i]) * u64::from(b[j]) + u64::from(product[i + j]) + carry;
            product[i + j] = t as u32;
            carry = t >> 32;
        }
        let mut k = i + b.len();
        while carry != 0 {
            let t = u64::from(product[k]) + carry;
            product[k] = t as u32;
            carry = t >> 32;
            k += 1;
        }
    }
    trim(&mut product);
    product
}

/// m = m * factor + addend.
fn multiply_add(m: &mut Limbs, factor: u32, addend: u32) {
    let mut carry = u64::from(addend);
    for limb in m.iter_mut() {
        let t = u64::from(*limb) * u64::from(factor) + carry;
        *limb = t as u32;
        carry = t >> 32;
    }
    if carry != 0 {
        m.push(carry as u32);
    }
}

/// m = m / divisor; the remainder.
fn divide_small(m: &mut Limbs, divisor: u32) -> u32 {
    let mut remainder = 0u64;
    for limb in m.iter_mut().rev() {
        let current = (remainder << 32) | u64::from(*limb);
        *limb = (current / u64::from(divisor)) as u32;
        remainder = current % u64::from(divisor);
    }
    trim(m);
    remainder as u32
}

fn shift_left(m: &[u32], bits: u32) -> Limbs {
    if m.is_empty() {
        return Limbs::new();
    }
    let whole = (bits / 32) as usize;
    let part = bits % 32;
    let mut shifted = vec![0u32; m.len() + whole + 1];
    for (i, &limb) in m.iter().enumerate() {
        let v = u64::from(limb) << part;
        shifted[i + whole] |= v as u32;
        shifted[i + whole + 1] |= (v >> 32) as u32;
    }
    trim(&mut shifted);
    shifted
}

/// (u / v, u % v) for magnitudes with u >= v and v of two limbs or more (Knuth's Algorithm D, as Hacker's Delight's
/// divmnu writes it).
fn divide_magnitudes(u: &[u32], v: &[u32]) -> (Limbs, Limbs) {
    const B: u64 = 1 << 32;
    let n = v.len();
    let m = u.len();
    let s = v[n - 1].leading_zeros(); // normalize: the divisor's top bit set
    let high = |x: u32| if s == 0 { 0 } else { (u64::from(x) >> (32 - s)) as u32 };
    let mut vn = vec![0u32; n];
    for i in (1..n).rev() {
        vn[i] = (v[i] << s) | high(v[i - 1]);
    }
    vn[0] = v[0] << s;
    let mut un = vec![0u32; m + 1];
    un[m] = high(u[m - 1]);
    for i in (1..m).rev() {
        un[i] = (u[i] << s) | high(u[i - 1]);
    }
    un[0] = u[0] << s;
    let mut quotient = vec![0u32; m - n + 1];
    for j in (0..=m - n).rev() {
        let numerator = (u64::from(un[j + n]) << 32) | u64::from(un[j + n - 1]);
        let mut qhat = numerator / u64::from(vn[n - 1]);
        let mut rhat = numerator - qhat * u64::from(vn[n - 1]);
        // The first test keeps the product from overflowing: qhat < B there.
        while qhat >= B || qhat * u64::from(vn[n - 2]) > ((rhat << 32) | u64::from(un[j + n - 2])) {
            qhat -= 1;
            rhat += u64::from(vn[n - 1]);
            if rhat >= B {
                break;
            }
        }
        // Multiply and subtract.
        let mut k = 0i64;
        for i in 0..n {
            let p = qhat * u64::from(vn[i]);
            let t = i64::from(un[i + j]) - k - (p & 0xFFFF_FFFF) as i64;
            un[i + j] = t as u32;
            k = (p >> 32) as i64 - (t >> 32);
        }
        let t = i64::from(un[j + n]) - k;
        un[j + n] = t as u32;
        quotient[j] = qhat as u32;
        if t < 0 {
            // Subtracted once too often: add the divisor back.
            quotient[j] = quotient[j].wrapping_sub(1);
            let mut carry = 0u64;
            for i in 0..n {
                let sum = u64::from(un[i + j]) + u64::from(vn[i]) + carry;
                un[i + j] = sum as u32;
                carry = sum >> 32;
            }
            un[j + n] = un[j + n].wrapping_add(carry as u32);
        }
    }
    let mut remainder = vec![0u32; n];
    for i in 0..n {
        remainder[i] = (un[i] >> s) | if s == 0 { 0 } else { (u64::from(un[i + 1]) << (32 - s)) as u32 };
    }
    trim(&mut quotient);
    trim(&mut remainder);
    (quotient, remainder)
}

/// The decimal digits of a magnitude.
fn magnitude_to_string(mut m: Limbs) -> String {
    if m.is_empty() {
        return "0".into();
    }
    let mut chunks = Vec::new(); // base 10^9, least significant first
    while !m.is_empty() {
        chunks.push(divide_small(&mut m, CHUNK));
    }
    let mut s = chunks.pop().unwrap_or(0).to_string();
    for chunk in chunks.iter().rev() {
        s += &format!("{chunk:0width$}", width = CHUNK_DIGITS);
    }
    s
}

impl From<i64> for Integer {
    fn from(value: i64) -> Self {
        Self { small: value, negative: false, mag: Limbs::new() }
    }
}

impl Integer {
    /// The value of an i128 (a named constructor: a second From would leave Integer::from(10) without a type).
    pub fn from_i128(value: i128) -> Self {
        if let Ok(small) = i64::try_from(value) {
            return Self::from(small);
        }
        let mut magnitude = value.unsigned_abs();
        let mut m = Limbs::new();
        while magnitude != 0 {
            m.push(magnitude as u32);
            magnitude >>= 32;
        }
        Self::from_magnitude(value < 0, m)
    }
}

impl Default for Integer {
    fn default() -> Self {
        Self::from(0)
    }
}

impl Integer {
    /// Any value as a sign and a magnitude.
    fn to_magnitude(&self) -> (bool, Limbs) {
        if !self.mag.is_empty() {
            return (self.negative, self.mag.clone());
        }
        (self.small < 0, from_u64(self.small.unsigned_abs()))
    }

    /// The Integer of a sign and a magnitude, in the small form when it fits.
    fn from_magnitude(negative: bool, mut magnitude: Limbs) -> Self {
        trim(&mut magnitude);
        if magnitude.len() <= 2 {
            let v = magnitude.iter().rev().fold(0u64, |acc, &limb| (acc << 32) | u64::from(limb));
            if !negative && v <= i64::MAX as u64 {
                return Self::from(v as i64);
            }
            if negative && v <= i64::MAX as u64 + 1 {
                return Self::from((v as i64).wrapping_neg());
            }
        }
        Self { small: 0, negative, mag: magnitude }
    }

    /// The value of bytes read as an unsigned number, least significant byte first.
    pub fn from_unsigned_le_bytes(bytes: &[u8]) -> Self {
        let m = bytes.chunks(4).map(|c| c.iter().rev().fold(0u32, |acc, &b| (acc << 8) | u32::from(b))).collect();
        Self::from_magnitude(false, m)
    }

    /// The value of bytes read as a two's complement number, least significant byte first (none: zero).
    pub fn from_signed_le_bytes(bytes: &[u8]) -> Self {
        match bytes.last() {
            Some(&top) if top & 0x80 != 0 => {
                // -(~x + 1): the magnitude is the bytes inverted, plus one.
                let inverted: Vec<u8> = bytes.iter().map(|b| !b).collect();
                let magnitude = &Self::from_unsigned_le_bytes(&inverted) + &Self::from(1);
                -&magnitude
            }
            _ => Self::from_unsigned_le_bytes(bytes),
        }
    }

    /// The low size bytes of this value's two's complement form, least significant byte first: the higher bits are
    /// dropped.
    pub fn to_twos_complement_le(&self, size: usize) -> Vec<u8> {
        let (negative, m) = self.to_magnitude();
        let mut bytes: Vec<u8> = (0..size).map(|i| m.get(i / 4).map_or(0, |limb| (limb >> (8 * (i % 4))) as u8)).collect();
        if negative {
            // ~magnitude + 1, over the size bytes kept.
            let mut carry = true;
            for b in &mut bytes {
                let (v, c) = (!*b).overflowing_add(u8::from(carry));
                *b = v;
                carry = c;
            }
        }
        bytes
    }

    /// [+-]?[0-9]+ (XSD's lexical form, no white space); None for anything else.
    pub fn parse(lexical: &str) -> Option<Self> {
        let bytes = lexical.as_bytes();
        let mut p = 0;
        let mut negative = false;
        if let Some(&sign @ (b'+' | b'-')) = bytes.first() {
            negative = sign == b'-';
            p = 1;
        }
        if p == bytes.len() || !bytes[p..].iter().all(u8::is_ascii_digit) {
            return None;
        }
        while p + 1 < bytes.len() && bytes[p] == b'0' {
            p += 1; // leading zeros
        }
        let digits = &bytes[p..];
        if digits.len() <= 18 {
            let v = digits.iter().fold(0i64, |v, &c| v * 10 + i64::from(c - b'0'));
            return Some(Self::from(if negative { -v } else { v }));
        }
        let mut m = Limbs::new();
        let first = match digits.len() % CHUNK_DIGITS {
            0 => CHUNK_DIGITS,
            r => r,
        };
        let mut start = 0;
        while start < digits.len() {
            let length = if start == 0 { first } else { CHUNK_DIGITS };
            let chunk = digits[start..start + length].iter().fold(0u32, |v, &c| v * 10 + u32::from(c - b'0'));
            multiply_add(&mut m, 10u32.pow(length as u32), chunk);
            start += length;
        }
        Some(Self::from_magnitude(negative, m))
    }

    /// The value of a finite double, truncated toward zero, exactly as its binary value is.
    pub fn from_f64(value: f64) -> Self {
        let t = value.trunc();
        if t > -9_223_372_036_854_775_808.0 && t < 9_223_372_036_854_775_808.0 {
            return Self::from(t as i64);
        }
        if t == -9_223_372_036_854_775_808.0 {
            return Self::from(i64::MIN);
        }
        // |t| >= 2^63: its 53-bit mantissa times a power of two of 11 or more.
        let bits = t.abs().to_bits();
        let exponent = ((bits >> 52) & 0x7FF) as u32 - 1075;
        let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
        Self::from_magnitude(t < 0.0, shift_left(&from_u64(mantissa), exponent))
    }

    /// 10 to the power n.
    pub fn pow10(mut n: u32) -> Self {
        let mut m: Limbs = vec![1];
        while n as usize >= CHUNK_DIGITS {
            multiply_add(&mut m, CHUNK, 0);
            n -= CHUNK_DIGITS as u32;
        }
        multiply_add(&mut m, 10u32.pow(n), 0);
        Self::from_magnitude(false, m)
    }

    /// -1, 0 or 1.
    pub fn sign(&self) -> i32 {
        if !self.mag.is_empty() {
            return if self.negative { -1 } else { 1 };
        }
        self.small.signum() as i32
    }

    pub fn fits_i64(&self) -> bool {
        self.mag.is_empty()
    }

    /// The value as an i64, when it fits.
    pub fn as_i64(&self) -> Option<i64> {
        self.fits_i64().then_some(self.small)
    }

    /// The value as an i128, when it fits.
    pub fn to_i128(&self) -> Option<i128> {
        if self.mag.is_empty() {
            return Some(i128::from(self.small));
        }
        if self.mag.len() > 4 {
            return None;
        }
        let magnitude = self.mag.iter().rev().fold(0u128, |acc, &limb| (acc << 32) | u128::from(limb));
        if self.negative {
            // -2^127 is the one magnitude past i128::MAX that is still an i128.
            0i128.checked_sub_unsigned(magnitude)
        } else {
            i128::try_from(magnitude).ok()
        }
    }

    /// The nearest double (a tie goes to even; beyond the range, an infinity).
    pub fn to_f64(&self) -> f64 {
        if self.mag.is_empty() {
            return self.small as f64;
        }
        // Parsing the digits rounds correctly, and gives an infinity beyond the range.
        self.to_string().parse().unwrap_or(if self.negative { f64::NEG_INFINITY } else { f64::INFINITY })
    }

    /// The number of decimal digits of the absolute value (0 has one).
    pub fn decimal_digits(&self) -> usize {
        if self.mag.is_empty() {
            return self.small.unsigned_abs().checked_ilog10().map_or(1, |l| l as usize + 1);
        }
        magnitude_to_string(self.mag.clone()).len()
    }

    /// This times 10 to the power n.
    pub fn multiply_pow10(&self, n: u32) -> Self {
        if n == 0 {
            return self.clone();
        }
        self * &Self::pow10(n)
    }

    /// Division truncated toward zero, the remainder with the dividend's sign; None when b is zero.
    pub fn div_mod(a: &Self, b: &Self) -> Option<(Self, Self)> {
        if b.sign() == 0 {
            return None;
        }
        if a.mag.is_empty() && b.mag.is_empty() && !(a.small == i64::MIN && b.small == -1) {
            // Rust divides toward zero and gives the remainder the dividend's sign, as XPath does.
            return Some((Self::from(a.small / b.small), Self::from(a.small % b.small)));
        }
        let (an, am) = a.to_magnitude();
        let (bn, bm) = b.to_magnitude();
        if compare_magnitudes(&am, &bm) == Ordering::Less {
            return Some((Self::default(), a.clone()));
        }
        let (q, r) = if bm.len() == 1 {
            let mut q = am;
            let r = divide_small(&mut q, bm[0]);
            (q, from_u64(u64::from(r)))
        } else {
            divide_magnitudes(&am, &bm)
        };
        Some((Self::from_magnitude(an != bn, q), Self::from_magnitude(an, r)))
    }
}

/// The canonical form: -?[1-9][0-9]* or 0.
impl fmt::Display for Integer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mag.is_empty() {
            return write!(f, "{}", self.small);
        }
        if self.negative {
            f.write_str("-")?;
        }
        f.write_str(&magnitude_to_string(self.mag.clone()))
    }
}

impl PartialOrd for Integer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Integer {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.mag.is_empty() && other.mag.is_empty() {
            return self.small.cmp(&other.small);
        }
        let (a, b) = (self.sign(), other.sign());
        if a != b {
            return a.cmp(&b);
        }
        let c = compare_magnitudes(&self.to_magnitude().1, &other.to_magnitude().1);
        if a < 0 { c.reverse() } else { c }
    }
}

impl std::ops::Add<&Integer> for &Integer {
    type Output = Integer;
    fn add(self, b: &Integer) -> Integer {
        if self.mag.is_empty() && b.mag.is_empty()
            && let Some(sum) = self.small.checked_add(b.small)
        {
            return Integer::from(sum);
        }
        let (an, am) = self.to_magnitude();
        let (bn, bm) = b.to_magnitude();
        if an == bn {
            return Integer::from_magnitude(an, add_magnitudes(&am, &bm));
        }
        match compare_magnitudes(&am, &bm) {
            Ordering::Equal => Integer::default(),
            Ordering::Greater => Integer::from_magnitude(an, subtract_magnitudes(&am, &bm)),
            Ordering::Less => Integer::from_magnitude(bn, subtract_magnitudes(&bm, &am)),
        }
    }
}

impl std::ops::Neg for &Integer {
    type Output = Integer;
    fn neg(self) -> Integer {
        if self.mag.is_empty() && self.small != i64::MIN {
            return Integer::from(-self.small);
        }
        let (negative, m) = self.to_magnitude();
        Integer::from_magnitude(!negative, m)
    }
}

impl std::ops::Sub<&Integer> for &Integer {
    type Output = Integer;
    fn sub(self, b: &Integer) -> Integer {
        self + &-b
    }
}

impl std::ops::Mul<&Integer> for &Integer {
    type Output = Integer;
    fn mul(self, b: &Integer) -> Integer {
        if self.mag.is_empty() && b.mag.is_empty()
            && let Some(product) = self.small.checked_mul(b.small)
        {
            return Integer::from(product);
        }
        let (an, am) = self.to_magnitude();
        let (bn, bm) = b.to_magnitude();
        Integer::from_magnitude(an != bn, multiply_magnitudes(&am, &bm))
    }
}
