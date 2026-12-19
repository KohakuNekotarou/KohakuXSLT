//! fn:format-number (F&O 3.1 sections 4.7.1-4.7.5): a decimal format's properties, the analysis of a picture into
//! the variables of its sub-pictures, and the formatting of a number with them. A value is formatted exactly, from
//! its decimal digits: an integer's and a decimal's own, and for a double or a float the fewest digits that read
//! back as it (section 4.7.5 prefers them). Rounding and the scaling for an exponent are done on those digits.

use super::PictureError;
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;
use crate::regex::charset::digit_zero;

/// A decimal format (F&O 3.1 section 4.7.1; the defaults are XPath 3.1 section 2.1.1's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecimalFormat {
    pub decimal_separator: char,
    pub grouping_separator: char,
    pub exponent_separator: char,
    pub infinity: String,
    pub minus_sign: char,
    pub nan: String,
    pub percent: char,
    pub per_mille: char,
    pub zero_digit: char,
    pub digit: char,
    pub pattern_separator: char,
}

impl Default for DecimalFormat {
    fn default() -> Self {
        Self {
            decimal_separator: '.',
            grouping_separator: ',',
            exponent_separator: 'e',
            infinity: "Infinity".into(),
            minus_sign: '-',
            nan: "NaN".into(),
            percent: '%',
            per_mille: '\u{2030}',
            zero_digit: '0',
            digit: '#',
            pattern_separator: ';',
        }
    }
}

impl DecimalFormat {
    /// Whether the format may be used: zero-digit is a decimal digit with the value zero, and the seven characters
    /// a picture gives meaning to are distinct and none of them a digit of the family (F&O 3.1 section 4.7.1).
    pub fn check(&self) -> Result<(), String> {
        if digit_zero(self.zero_digit) != Some(self.zero_digit) {
            return Err(format!("zero-digit {} is not a decimal digit with the value zero", self.zero_digit));
        }
        let picture = [
            ("decimal-separator", self.decimal_separator),
            ("grouping-separator", self.grouping_separator),
            ("exponent-separator", self.exponent_separator),
            ("percent", self.percent),
            ("per-mille", self.per_mille),
            ("digit", self.digit),
            ("pattern-separator", self.pattern_separator),
        ];
        for (i, &(name, c)) in picture.iter().enumerate() {
            if self.digit_value(c).is_some() {
                return Err(format!("{name} {c} is a digit of the decimal digit family"));
            }
            if let Some(&(other, _)) = picture[i + 1..].iter().find(|&&(_, d)| d == c) {
                return Err(format!("{name} and {other} are both {c}"));
            }
        }
        Ok(())
    }

    /// Sets the property named as XSLT's xsl:decimal-format and XQuery's decimal format declaration name it (a
    /// character property takes the first character of value); false for a name that is none of them.
    pub fn set(&mut self, property: &str, value: &str) -> bool {
        let c = value.chars().next().unwrap_or_default();
        match property {
            "decimal-separator" => self.decimal_separator = c,
            "grouping-separator" => self.grouping_separator = c,
            "minus-sign" => self.minus_sign = c,
            "exponent-separator" => self.exponent_separator = c,
            "percent" => self.percent = c,
            "per-mille" => self.per_mille = c,
            "zero-digit" => self.zero_digit = c,
            "digit" => self.digit = c,
            "pattern-separator" => self.pattern_separator = c,
            "infinity" => self.infinity = value.to_owned(),
            "NaN" => self.nan = value.to_owned(),
            _ => return false,
        }
        true
    }

    /// The value of c when it is one of the ten digits from zero-digit.
    fn digit_value(&self, c: char) -> Option<u8> {
        let v = (c as u32).checked_sub(self.zero_digit as u32)?;
        (v < 10).then_some(v as u8)
    }

    fn digit_char(&self, v: u8) -> char {
        char::from_u32(self.zero_digit as u32 + u32::from(v)).unwrap_or(self.zero_digit)
    }
}

/// A number to format.
#[derive(Clone, Copy, Debug)]
pub enum Numeric<'a> {
    Integer(&'a Integer),
    Decimal(&'a Decimal),
    Double(f64),
    Float(f32),
}

/// Where the integer part's grouping separators go, by the digits to their right.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Grouping {
    None,
    /// Regular: every multiple of the size, as far as the number goes.
    Every(usize),
    /// At these positions, increasing.
    At(Vec<usize>),
}

/// The variables of one sub-picture (F&O 3.1 section 4.7.4).
#[derive(Clone, Debug, PartialEq, Eq)]
struct SubPicture {
    prefix: String,
    suffix: String,
    integer_grouping: Grouping,
    /// The fractional part's grouping separators, by the digits to their left, increasing.
    fraction_grouping: Vec<usize>,
    min_integer: usize,
    scaling: usize,
    min_fraction: usize,
    max_fraction: usize,
    /// 0 when there is no exponent.
    min_exponent: usize,
    percent: bool,
    per_mille: bool,
}

/// A picture analyzed: the variables for positive numbers (and unsigned zero) and for negative ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberPicture {
    positive: SubPicture,
    negative: SubPicture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Digit,
    Optional,
    Decimal,
    Grouping,
    Exponent,
    Passive,
}

/// picture analyzed with format's characters (FODF1310's rules, F&O 3.1 sections 4.7.3 and 4.7.4).
pub fn parse_number_picture(picture: &str, format: &DecimalFormat) -> Result<NumberPicture, PictureError> {
    let chars: Vec<char> = picture.chars().collect();
    let mut separators = chars.iter().enumerate().filter(|&(_, &c)| c == format.pattern_separator).map(|(i, _)| i);
    match (separators.next(), separators.next()) {
        (None, _) => {
            let positive = analyze(&chars, format)?;
            let mut negative = positive.clone();
            negative.prefix = format!("{}{}", format.minus_sign, positive.prefix);
            Ok(NumberPicture { positive, negative })
        }
        (Some(i), None) => Ok(NumberPicture { positive: analyze(&chars[..i], format)?, negative: analyze(&chars[i + 1..], format)? }),
        (Some(_), Some(_)) => Err(PictureError(format!("the picture {picture} has more than one pattern separator"))),
    }
}

/// One sub-picture's variables.
fn analyze(sub: &[char], f: &DecimalFormat) -> Result<SubPicture, PictureError> {
    let refuse = |why: &str| Err(PictureError(format!("the sub-picture {}: {why}", sub.iter().collect::<String>())));
    let base: Vec<Class> = sub
        .iter()
        .map(|&c| {
            if f.digit_value(c).is_some() {
                Class::Digit
            } else if c == f.digit {
                Class::Optional
            } else if c == f.decimal_separator {
                Class::Decimal
            } else if c == f.grouping_separator {
                Class::Grouping
            } else if c == f.exponent_separator {
                Class::Exponent
            } else {
                Class::Passive
            }
        })
        .collect();
    // An exponent separator is an exponent sign only with active characters before and after it.
    let definite = |k: &Class| matches!(k, Class::Digit | Class::Optional | Class::Decimal | Class::Grouping);
    let (first_definite, last_definite) = (base.iter().position(definite), base.iter().rposition(definite));
    let classes: Vec<Class> = base
        .iter()
        .enumerate()
        .map(|(i, &k)| match k {
            Class::Exponent if first_definite.is_some_and(|a| a < i) && last_definite.is_some_and(|b| b > i) => Class::Exponent,
            Class::Exponent => Class::Passive,
            other => other,
        })
        .collect();
    let active = |k: &Class| *k != Class::Passive;
    let (Some(first), Some(last)) = (classes.iter().position(active), classes.iter().rposition(active)) else {
        return refuse("it has no digit");
    };
    if classes[first..=last].contains(&Class::Passive) {
        return refuse("a passive character stands between active ones");
    }
    let count = |k: Class| classes.iter().filter(|&&c| c == k).count();
    if count(Class::Decimal) > 1 {
        return refuse("it has more than one decimal separator");
    }
    if count(Class::Exponent) > 1 {
        return refuse("it has more than one exponent separator");
    }
    let percent = sub.contains(&f.percent);
    let per_mille = sub.contains(&f.per_mille);
    if sub.iter().filter(|&&c| c == f.percent || c == f.per_mille).count() > 1 {
        return refuse("it has more than one percent or per-mille sign");
    }
    let exponent_at = classes.iter().position(|&k| k == Class::Exponent);
    let mantissa_end = exponent_at.unwrap_or(last + 1);
    let mantissa = &classes[first..mantissa_end];
    if !mantissa.iter().any(|&k| matches!(k, Class::Digit | Class::Optional)) {
        return refuse("its mantissa has no digit");
    }
    let mut min_exponent = 0;
    if let Some(e) = exponent_at {
        if percent || per_mille {
            return refuse("it has both an exponent and a percent or per-mille sign");
        }
        let exponent = &classes[e + 1..=last];
        if exponent.iter().any(|&k| k != Class::Digit) {
            return refuse("its exponent has an active character that is not a digit");
        }
        min_exponent = exponent.len();
    }
    let decimal_at = mantissa.iter().position(|&k| k == Class::Decimal);
    let (integer, fraction) = match decimal_at {
        Some(d) => (&mantissa[..d], &mantissa[d + 1..]),
        None => (mantissa, &mantissa[mantissa.len()..]),
    };
    for (i, &k) in mantissa.iter().enumerate() {
        if k != Class::Grouping {
            continue;
        }
        let next = mantissa.get(i + 1).copied();
        let previous = i.checked_sub(1).map(|p| mantissa[p]);
        if next == Some(Class::Grouping) {
            return refuse("two grouping separators are next to each other");
        }
        if next == Some(Class::Decimal) || previous == Some(Class::Decimal) {
            return refuse("a grouping separator is next to the decimal separator");
        }
        if decimal_at.is_none() && i + 1 == mantissa.len() {
            return refuse("a grouping separator ends the integer part");
        }
    }
    if let Some(d) = integer.iter().position(|&k| k == Class::Digit)
        && integer[d..].contains(&Class::Optional)
    {
        return refuse("an optional digit follows a mandatory digit in the integer part");
    }
    if let Some(o) = fraction.iter().position(|&k| k == Class::Optional)
        && fraction[o..].contains(&Class::Digit)
    {
        return refuse("a mandatory digit follows an optional digit in the fractional part");
    }
    let is_digit_sign = |k: Class| matches!(k, Class::Digit | Class::Optional);
    let mut positions: Vec<usize> = Vec::new();
    let mut right = 0;
    for &k in integer.iter().rev() {
        if k == Class::Grouping {
            positions.push(right);
        } else if is_digit_sign(k) {
            right += 1;
        }
    }
    let integer_grouping = match positions.first() {
        None => Grouping::None,
        Some(&size) if size > 0
            && positions.iter().all(|p| p.is_multiple_of(size))
            && (1..).map(|k| k * size).take_while(|&m| m < right).all(|m| positions.binary_search(&m).is_ok()) =>
        {
            Grouping::Every(size)
        }
        Some(_) => Grouping::At(positions),
    };
    let mut fraction_grouping = Vec::new();
    let mut left = 0;
    for &k in fraction {
        if k == Class::Grouping {
            fraction_grouping.push(left);
        } else if is_digit_sign(k) {
            left += 1;
        }
    }
    let mut min_integer = integer.iter().filter(|&&k| k == Class::Digit).count();
    let scaling = min_integer;
    let mut min_fraction = fraction.iter().filter(|&&k| k == Class::Digit).count();
    let mut max_fraction = fraction.iter().filter(|&&k| is_digit_sign(k)).count();
    if min_integer == 0 && max_fraction == 0 {
        if min_exponent > 0 {
            min_fraction = 1;
            max_fraction = 1;
        } else {
            min_integer = 1;
        }
    }
    if min_exponent > 0 && min_integer == 0 && integer.contains(&Class::Optional) {
        min_integer = 1;
    }
    if min_integer == 0 && min_fraction == 0 {
        min_fraction = 1;
    }
    Ok(SubPicture {
        prefix: sub[..first].iter().collect(),
        suffix: sub[last + 1..].iter().collect(),
        integer_grouping,
        fraction_grouping,
        min_integer,
        scaling,
        min_fraction,
        max_fraction,
        min_exponent,
        percent,
        per_mille,
    })
}

/// A finite magnitude as decimal digits: digits (0-9, no leading zeros; none for zero) times 10^exponent.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Exact {
    digits: Vec<u8>,
    exponent: i64,
}

impl Exact {
    /// From ASCII digits with an optional point, sign and leading zeros dropped ("0.005", "100").
    fn from_plain(text: &str) -> Self {
        let text = text.trim_start_matches('-');
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        let digits: Vec<u8> = whole.bytes().chain(fraction.bytes()).map(|b| b.wrapping_sub(b'0')).skip_while(|&d| d == 0).collect();
        Self { digits, exponent: -(fraction.len() as i64) }
    }

    /// From Rust's shortest scientific form of a finite magnitude ("1.2345e3", "5e-324", "0e0").
    fn from_scientific(text: &str) -> Self {
        let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
        let fraction = mantissa.split_once('.').map_or(0, |(_, f)| f.len()) as i64;
        let exponent: i64 = exponent.parse().unwrap_or(0);
        let mut plain = Self::from_plain(&mantissa.replace('.', ""));
        plain.exponent = exponent - fraction;
        plain
    }

    /// Rounded half to even to at most places fraction digits.
    fn round(&mut self, places: usize) {
        let lowest = -(places as i64);
        if self.exponent >= lowest || self.digits.is_empty() {
            return;
        }
        let drop = (lowest - self.exponent) as u64;
        let length = self.digits.len() as u64;
        if drop > length {
            self.digits.clear();
            self.exponent = lowest;
            return;
        }
        let keep = (length - drop) as usize;
        let first = self.digits[keep];
        let beyond = self.digits[keep + 1..].iter().any(|&d| d != 0);
        let odd = self.digits[..keep].last().is_some_and(|d| d % 2 == 1);
        let up = first > 5 || (first == 5 && (beyond || odd));
        self.digits.truncate(keep);
        self.exponent = lowest;
        if up {
            let mut i = self.digits.len();
            loop {
                if i == 0 {
                    self.digits.insert(0, 1);
                    break;
                }
                i -= 1;
                if self.digits[i] == 9 {
                    self.digits[i] = 0;
                } else {
                    self.digits[i] += 1;
                    break;
                }
            }
        }
        let zeros = self.digits.iter().take_while(|&&d| d == 0).count();
        self.digits.drain(..zeros);
    }
}

/// value under picture with format's characters (F&O 3.1 section 4.7.5).
pub fn format_number(value: Numeric<'_>, picture: &NumberPicture, format: &DecimalFormat) -> String {
    let negative = match value {
        Numeric::Integer(i) => i.sign() < 0,
        Numeric::Decimal(d) => d.sign() < 0,
        Numeric::Double(v) if v.is_nan() => return format.nan.clone(),
        Numeric::Float(v) if v.is_nan() => return format.nan.clone(),
        Numeric::Double(v) => v.is_sign_negative(),
        Numeric::Float(v) => v.is_sign_negative(),
    };
    let sub = if negative { &picture.negative } else { &picture.positive };
    let shift: i64 = if sub.percent {
        2
    } else if sub.per_mille {
        3
    } else {
        0
    };
    let factor = 10f64.powi(shift as i32);
    let exact = match value {
        Numeric::Integer(i) => {
            let mut e = Exact::from_plain(&i.to_string());
            e.exponent += shift;
            Some(e)
        }
        Numeric::Decimal(d) => {
            let mut e = Exact::from_plain(&d.to_string());
            e.exponent += shift;
            Some(e)
        }
        Numeric::Double(v) => {
            let adjusted = v * factor;
            adjusted.is_finite().then(|| Exact::from_scientific(&format!("{:e}", adjusted.abs())))
        }
        Numeric::Float(v) => {
            let adjusted = v * factor as f32;
            adjusted.is_finite().then(|| Exact::from_scientific(&format!("{:e}", adjusted.abs())))
        }
    };
    let Some(mut exact) = exact else {
        return format!("{}{}{}", sub.prefix, format.infinity, sub.suffix);
    };
    let mut exponent = None;
    if sub.min_exponent > 0 {
        if exact.digits.is_empty() {
            exponent = Some(0);
        } else {
            let k = exact.digits.len() as i64;
            let n = sub.scaling as i64;
            exponent = Some(exact.exponent + k - n);
            exact.exponent = n - k;
        }
    }
    exact.round(sub.max_fraction);
    let mut out = sub.prefix.clone();
    write_mantissa(&exact, sub, format, &mut out);
    if let Some(x) = exponent {
        out.push(format.exponent_separator);
        if x < 0 {
            out.push(format.minus_sign);
        }
        let digits = x.unsigned_abs().to_string();
        for _ in digits.len()..sub.min_exponent {
            out.push(format.digit_char(0));
        }
        out.extend(digits.bytes().map(|b| format.digit_char(b - b'0')));
    }
    out.push_str(&sub.suffix);
    out
}

/// exact's digits with the sub-picture's minimum sizes, grouping separators and decimal separator.
fn write_mantissa(exact: &Exact, sub: &SubPicture, f: &DecimalFormat, out: &mut String) {
    let length = exact.digits.len() as i64;
    let (whole, fraction): (Vec<u8>, Vec<u8>) = if exact.digits.is_empty() {
        (Vec::new(), Vec::new())
    } else if exact.exponent >= 0 {
        (exact.digits.iter().copied().chain(std::iter::repeat_n(0, exact.exponent as usize)).collect(), Vec::new())
    } else {
        let places = (-exact.exponent) as u64;
        if places >= length as u64 {
            (Vec::new(), std::iter::repeat_n(0, (places - length as u64) as usize).chain(exact.digits.iter().copied()).collect())
        } else {
            let split = (length as u64 - places) as usize;
            (exact.digits[..split].to_vec(), exact.digits[split..].to_vec())
        }
    };
    let fraction_end = fraction.iter().rposition(|&d| d != 0).map_or(0, |i| i + 1);
    let fraction = &fraction[..fraction_end];
    let padding = sub.min_integer.saturating_sub(whole.len());
    let count = padding + whole.len();
    for (i, d) in std::iter::repeat_n(0, padding).chain(whole.iter().copied()).enumerate() {
        let position = count - i;
        let grouped = i > 0
            && match &sub.integer_grouping {
                Grouping::None => false,
                Grouping::Every(size) => position.is_multiple_of(*size),
                Grouping::At(positions) => positions.binary_search(&position).is_ok(),
            };
        if grouped {
            out.push(f.grouping_separator);
        }
        out.push(f.digit_char(d));
    }
    // The decimal separator stays only with digits after it - also when the sub-picture has none but an exponent
    // made the minimum fractional part one digit (the W3C tests: 0.2 under #e0 is 0.2e0).
    let fraction_count = fraction.len().max(sub.min_fraction);
    if fraction_count > 0 {
        out.push(f.decimal_separator);
    }
    for (j, d) in fraction.iter().copied().chain(std::iter::repeat_n(0, fraction_count - fraction.len())).enumerate() {
        if j > 0 && sub.fraction_grouping.binary_search(&j).is_ok() {
            out.push(f.grouping_separator);
        }
        out.push(f.digit_char(d));
    }
}
