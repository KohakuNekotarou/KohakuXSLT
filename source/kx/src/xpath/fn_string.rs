//! The string functions of F&O 3.1: code points (section 5.2), comparing strings (5.3.6, 5.3.7, 5.3.9), functions on
//! string values (5.4) and substring matching (5.5). Strings are compared under the collation the call names or the
//! static context's default (crate::collation); positions and lengths count code points. fn:upper-case and
//! fn:lower-case take Rust's standard case mappings; fn:normalize-unicode, the processor's own normalization
//! (crate::unicode).

use std::borrow::Cow;
use std::collections::HashMap;

use super::context::FN_NAMESPACE;
use super::fn_core::round_half_up;
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, define_with, integer_value, optional_atomic, string_of};
use crate::collation::Collation;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::core::xmlchars;
use crate::unicode::{Form, normalize};
use crate::xdm::item::{Atomic, Item, Sequence, string_value};
use crate::xdm::types::Type;

type Args = [Sequence];
type R = Result<Sequence, XPathError>;

/// The value of an xs:string? argument, "" for the empty sequence.
fn text(arg: &[Item]) -> &str {
    optional_atomic(arg).and_then(Atomic::as_str).unwrap_or("")
}

/// The value of an xs:double argument.
fn double_arg(arg: &[Item]) -> f64 {
    optional_atomic(arg).and_then(Atomic::as_double).unwrap_or(f64::NAN)
}

fn string(value: impl Into<String>) -> Sequence {
    string_of(value, Type::String)
}

/// fn:string(.), what the zero-argument forms take (XPDY0002 when the context item is absent).
fn context_string(call: &CallContext<'_>) -> Result<String, XPathError> {
    string_value(call.focus.context_item()?)
}

// --- Code points ---

fn codepoints_to_string(call: &CallContext<'_>, a: &Args) -> R {
    let version = call.dynamic.xml_version;
    let mut out = String::with_capacity(a[0].len());
    for item in &a[0] {
        let Item::Atomic(v) = item else {
            continue;
        };
        let c = v.as_integer().and_then(Integer::as_i64).and_then(|n| u32::try_from(n).ok()).and_then(char::from_u32).filter(|c| version.permits(*c));
        match c {
            Some(c) => out.push(c),
            None => return Err(XPathError::new("FOCH0001", format!("{} is not the code point of an XML character", v.canonical()))),
        }
    }
    Ok(string(out))
}

fn string_to_codepoints(call: &CallContext<'_>, a: &Args) -> R {
    let s = text(&a[0]);
    call.dynamic.check_length(s.chars().count())?;
    Ok(s.chars().map(|c| Item::Atomic(Atomic::integer(Integer::from(i64::from(u32::from(c)))))).collect())
}

// --- Comparing ---

fn compare(call: &mut CallContext<'_>, a: &Args) -> R {
    let collation = call.collation(a.get(2).map(Vec::as_slice))?;
    let (Some(x), Some(y)) = (optional_atomic(&a[0]), optional_atomic(&a[1])) else {
        return Ok(Sequence::new());
    };
    Ok(integer_value(collation.compare(x.as_str().unwrap_or(""), y.as_str().unwrap_or("")) as i64))
}

/// fn:collation-key (section 5.3.8): an xs:base64Binary whose equality and order are the strings' under the
/// collation (every collation here makes keys: FOCH0004 is never raised).
fn collation_key(call: &mut CallContext<'_>, a: &Args) -> R {
    let collation = call.collation(a.get(1).map(Vec::as_slice))?;
    Ok(vec![Item::Atomic(Atomic::binary(collation.key(text(&a[0])), Type::Base64Binary))])
}

fn codepoint_equal(a: &Args) -> Sequence {
    match (optional_atomic(&a[0]), optional_atomic(&a[1])) {
        (Some(x), Some(y)) => boolean_value(x.as_str() == y.as_str()),
        _ => Sequence::new(),
    }
}

/// Whether some string of $input, tokenized at white space, holds a token equal to $token (white space trimmed
/// from its ends) under the collation.
fn contains_token(call: &mut CallContext<'_>, a: &Args) -> R {
    let collation = call.collation(a.get(2).map(Vec::as_slice))?;
    let token = text(&a[1]).trim_matches(xmlchars::is_whitespace);
    if token.is_empty() {
        return Ok(boolean_value(false));
    }
    let found = a[0].iter().any(|item| matches!(item, Item::Atomic(s) if s.as_str().unwrap_or("").split(xmlchars::is_whitespace).any(|t| !t.is_empty() && collation.equal(t, token))));
    Ok(boolean_value(found))
}

// --- Functions on string values ---

/// The string an atomic value comes to: the value itself when it is a string, not a copy.
fn piece(v: &Atomic) -> Cow<'_, str> {
    v.as_str().map_or_else(|| Cow::Owned(v.canonical()), Cow::Borrowed)
}

/// fn:concat: its length counted before it is made (KXLM0003).
fn concat(call: &mut CallContext<'_>, a: &Args) -> R {
    let parts: Vec<Cow<'_, str>> = a.iter().filter_map(|arg| optional_atomic(arg)).map(piece).collect();
    call.dynamic.charge(parts.iter().map(|p| p.len() as u64).sum())?;
    Ok(string(parts.concat()))
}

/// fn:string-join: its length - the separators' too - counted before it is made (KXLM0003).
fn string_join(call: &mut CallContext<'_>, a: &Args) -> R {
    let separator = if a.len() > 1 { text(&a[1]) } else { "" };
    let parts: Vec<Cow<'_, str>> = a[0]
        .iter()
        .map(|item| match item {
            Item::Atomic(v) => piece(v),
            _ => Cow::Borrowed(""),
        })
        .collect();
    let separators = (parts.len().saturating_sub(1) as u64).saturating_mul(separator.len() as u64);
    call.dynamic.charge(parts.iter().map(|p| p.len() as u64).sum::<u64>().saturating_add(separators))?;
    Ok(string(parts.join(separator)))
}

/// The characters at positions p (from 1) with round($start) <= p < round($start) + round($length), compared as
/// doubles (so NaN selects none); $length infinite when it is not given.
fn substring(a: &Args) -> Sequence {
    let start = round_half_up(double_arg(&a[1]));
    let end = if a.len() > 2 { start + round_half_up(double_arg(&a[2])) } else { f64::INFINITY };
    let mut out = String::new();
    if start.is_nan() || end.is_nan() {
        return string(out);
    }
    for (i, c) in text(&a[0]).chars().enumerate() {
        let p = (i + 1) as f64;
        if p >= end {
            break;
        }
        if p >= start {
            out.push(c);
        }
    }
    string(out)
}

fn string_length(s: &str) -> Sequence {
    integer_value(s.chars().count() as i64)
}

/// White space (XML's S) trimmed from both ends, each run inside made one space.
fn normalize_space(s: &str) -> Sequence {
    string(s.split(xmlchars::is_whitespace).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
}

/// Each character of $mapString maps to the one at the same position of $transString, or to nothing past its end;
/// the first occurrence counts.
fn translate(a: &Args) -> Sequence {
    let mut to: Vec<char> = text(&a[2]).chars().collect();
    to.reverse();
    let mut map: HashMap<char, Option<char>> = HashMap::new();
    for c in text(&a[1]).chars() {
        let target = to.pop();
        map.entry(c).or_insert(target);
    }
    let out: String = text(&a[0]).chars().filter_map(|c| map.get(&c).copied().unwrap_or(Some(c))).collect();
    string(out)
}

// --- Substring matching ---

fn contains(c: &Collation, x: &str, y: &str) -> Sequence {
    boolean_value(c.contains(x, y))
}

fn starts_with(c: &Collation, x: &str, y: &str) -> Sequence {
    boolean_value(c.starts_with(x, y))
}

fn ends_with(c: &Collation, x: &str, y: &str) -> Sequence {
    boolean_value(c.ends_with(x, y))
}

/// What precedes the first match of y in x ("" when there is none, or y is "").
fn substring_before(c: &Collation, x: &str, y: &str) -> Sequence {
    string(c.substring_before(x, y))
}

/// What follows the first match of y in x ("" when there is none; x when y is "").
fn substring_after(c: &Collation, x: &str, y: &str) -> Sequence {
    string(c.substring_after(x, y))
}

/// fn:normalize-unicode (section 5.4.6): s in the form fn:upper-case(fn:normalize-space(form)) names - NFC, NFD,
/// NFKC, NFKD or FULLY-NORMALIZED; "" leaves s as it is. FOCH0003 for any other.
fn normalize_unicode(s: &str, form: &str) -> R {
    let words: Vec<&str> = form.split(['\x20', '\t', '\n', '\r']).filter(|w| !w.is_empty()).collect();
    let form = match words.join(" ").to_uppercase().as_str() {
        "" => return Ok(string(s)),
        "NFC" => Form::Nfc,
        "NFD" => Form::Nfd,
        "NFKC" => Form::Nfkc,
        "NFKD" => Form::Nfkd,
        "FULLY-NORMALIZED" => Form::FullyNormalized,
        other => return Err(XPathError::new("FOCH0003", format!("the normalization form {other} is not supported"))),
    };
    Ok(string(normalize(s, form)))
}

/// name($arg1 as xs:string?, $arg2 as xs:string?) and name(..., $collation as xs:string): under the default
/// collation, or the one named; FOCH0004 for one without collation units.
fn define_matching(lib: &mut FunctionLibrary, name: &str, f: fn(&Collation, &str, &str) -> Sequence) {
    define(lib, FN_NAMESPACE, name, &["xs:string?", "xs:string?"], move |call, a| {
        let collation = call.collation(None)?;
        collation.check_units()?;
        Ok(f(&collation, text(&a[0]), text(&a[1])))
    });
    define(lib, FN_NAMESPACE, name, &["xs:string?", "xs:string?", "xs:string"], move |call, a| {
        let collation = call.collation(Some(&a[2]))?;
        collation.check_units()?;
        Ok(f(&collation, text(&a[0]), text(&a[1])))
    });
}

pub fn register_string_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "codepoints-to-string", &["xs:integer*"], |call, a| codepoints_to_string(call, a));
    define(lib, fn_, "string-to-codepoints", &["xs:string?"], |call, a| string_to_codepoints(call, a));
    define(lib, fn_, "compare", &["xs:string?", "xs:string?"], |call, a| compare(call, a));
    define(lib, fn_, "compare", &["xs:string?", "xs:string?", "xs:string"], |call, a| compare(call, a));
    define(lib, fn_, "codepoint-equal", &["xs:string?", "xs:string?"], |_, a| Ok(codepoint_equal(a)));
    define(lib, fn_, "collation-key", &["xs:string"], |call, a| collation_key(call, a));
    define(lib, fn_, "collation-key", &["xs:string", "xs:string"], |call, a| collation_key(call, a));
    define(lib, fn_, "contains-token", &["xs:string*", "xs:string"], |call, a| contains_token(call, a));
    define(lib, fn_, "contains-token", &["xs:string*", "xs:string", "xs:string"], |call, a| contains_token(call, a));
    define_with(lib, fn_, "concat", &["xs:anyAtomicType?", "xs:anyAtomicType?"], true, |call, a| concat(call, a));
    define(lib, fn_, "string-join", &["xs:anyAtomicType*"], |call, a| string_join(call, a));
    define(lib, fn_, "string-join", &["xs:anyAtomicType*", "xs:string"], |call, a| string_join(call, a));
    define(lib, fn_, "substring", &["xs:string?", "xs:double"], |_, a| Ok(substring(a)));
    define(lib, fn_, "substring", &["xs:string?", "xs:double", "xs:double"], |_, a| Ok(substring(a)));
    define(lib, fn_, "string-length", &[], |call, _| Ok(string_length(&context_string(call)?)));
    define(lib, fn_, "string-length", &["xs:string?"], |_, a| Ok(string_length(text(&a[0]))));
    define(lib, fn_, "normalize-space", &[], |call, _| Ok(normalize_space(&context_string(call)?)));
    define(lib, fn_, "normalize-space", &["xs:string?"], |_, a| Ok(normalize_space(text(&a[0]))));
    define(lib, fn_, "translate", &["xs:string?", "xs:string", "xs:string"], |_, a| Ok(translate(a)));
    // Unicode's default case conversion: full mappings, Final_Sigma, nothing tailored to a language (5.4.7, 5.4.8).
    define(lib, fn_, "upper-case", &["xs:string?"], |_, a| Ok(string(text(&a[0]).to_uppercase())));
    define(lib, fn_, "lower-case", &["xs:string?"], |_, a| Ok(string(text(&a[0]).to_lowercase())));
    define(lib, fn_, "normalize-unicode", &["xs:string?"], |_, a| normalize_unicode(text(&a[0]), "NFC"));
    define(lib, fn_, "normalize-unicode", &["xs:string?", "xs:string"], |_, a| normalize_unicode(text(&a[0]), text(&a[1])));
    define_matching(lib, "contains", contains);
    define_matching(lib, "starts-with", starts_with);
    define_matching(lib, "ends-with", ends_with);
    define_matching(lib, "substring-before", substring_before);
    define_matching(lib, "substring-after", substring_after);
}
