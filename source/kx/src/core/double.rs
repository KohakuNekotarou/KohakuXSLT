//! xs:double and xs:float as XPath writes and reads them.

/// F&O 3.1 section 19.1.2.2 for a finite non-zero value, from its shortest round-trip digits in Rust's scientific
/// form ("-1.2345e-7"): between 10^-6 (inclusive) and 10^6 (exclusive) the plain decimal form, elsewhere
/// d.dddE[-]n. The shortest digits also decide which side of 10^-6 and 10^6 the value is on.
fn format_scientific(scientific: &str) -> String {
    let (negative, rest) = match scientific.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, scientific),
    };
    let (mantissa, exponent) = rest.split_once('e').unwrap_or((rest, "0"));
    let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let mut out = String::from(if negative { "-" } else { "" });
    if (-6..=5).contains(&exponent) {
        // From 10^-6 up to (not including) 10^6: the plain decimal form.
        if exponent >= 0 {
            let whole = exponent as usize + 1;
            if digits.len() <= whole {
                out += &digits;
                out += &"0".repeat(whole - digits.len());
            } else {
                out += &format!("{}.{}", &digits[..whole], &digits[whole..]);
            }
        } else {
            out += &format!("0.{}{digits}", "0".repeat((-exponent - 1) as usize));
        }
        return out;
    }
    let fraction = if digits.len() > 1 { &digits[1..] } else { "0" };
    out += &format!("{}.{fraction}E{exponent}", &digits[..1]);
    out
}

/// NaN, INF, -INF, 0, -0; between 10^-6 (inclusive) and 10^6 (exclusive) the plain decimal form, elsewhere
/// d.dddE[-]n, with the fewest digits that read back as the same value (F&O 3.1 section 19.1.2.2).
pub fn format_double(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-INF" } else { "INF" }.into();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.into();
    }
    format_scientific(&format!("{value:e}"))
}

/// format_double for a float: the fewest digits that read back as the same float.
pub fn format_float(value: f32) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-INF" } else { "INF" }.into();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.into();
    }
    format_scientific(&format!("{value:e}"))
}

/// A lexical form of XSD 1.1's double and float, read.
enum RealLexical<'a> {
    Infinity,
    NegativeInfinity,
    NaN,
    /// A number: its sign, and the text after the sign.
    Number { negative: bool, unsigned: &'a str },
}

/// [+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([Ee][+-]?[0-9]+)?|[+-]?INF|NaN, or None. The grammar is checked here, as Rust's
/// own reading would take "inf", "nan" and others.
fn real_lexical(s: &str) -> Option<RealLexical<'_>> {
    match s {
        "INF" | "+INF" => return Some(RealLexical::Infinity),
        "-INF" => return Some(RealLexical::NegativeInfinity),
        "NaN" => return Some(RealLexical::NaN),
        _ => {}
    }
    let b = s.as_bytes();
    let mut p = 0;
    let negative = b.first() == Some(&b'-');
    if matches!(b.first(), Some(b'+' | b'-')) {
        p = 1;
    }
    let start = p;
    let digits = |p: &mut usize| {
        let from = *p;
        while *p < b.len() && b[*p].is_ascii_digit() {
            *p += 1;
        }
        *p - from
    };
    let mut count = digits(&mut p);
    if b.get(p) == Some(&b'.') {
        p += 1;
        count += digits(&mut p);
    }
    if count == 0 {
        return None;
    }
    if matches!(b.get(p), Some(b'e' | b'E')) {
        p += 1;
        if matches!(b.get(p), Some(b'+' | b'-')) {
            p += 1;
        }
        if digits(&mut p) == 0 {
            return None;
        }
    }
    (p == b.len()).then(|| RealLexical::Number { negative, unsigned: &s[start..] })
}

/// XSD 1.1's lexical forms: [+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([Ee][+-]?[0-9]+)?|[+-]?INF|NaN, no white space. A value
/// beyond the range is an infinity, one below it a signed zero (as Rust reads it). None for anything else.
pub fn parse_double(lexical: &str) -> Option<f64> {
    match real_lexical(lexical)? {
        RealLexical::Infinity => Some(f64::INFINITY),
        RealLexical::NegativeInfinity => Some(f64::NEG_INFINITY),
        RealLexical::NaN => Some(f64::NAN),
        RealLexical::Number { negative, unsigned } => {
            let v: f64 = unsigned.parse().ok()?;
            Some(if negative { -v } else { v })
        }
    }
}

/// parse_double for a float, rounded once (to the nearest float, not by way of a double).
pub fn parse_float(lexical: &str) -> Option<f32> {
    match real_lexical(lexical)? {
        RealLexical::Infinity => Some(f32::INFINITY),
        RealLexical::NegativeInfinity => Some(f32::NEG_INFINITY),
        RealLexical::NaN => Some(f32::NAN),
        RealLexical::Number { negative, unsigned } => {
            let v: f32 = unsigned.parse().ok()?;
            Some(if negative { -v } else { v })
        }
    }
}
