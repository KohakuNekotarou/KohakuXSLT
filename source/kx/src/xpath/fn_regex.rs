//! The functions on regular expressions (F&O 3.1 section 5.6): fn:matches, fn:replace and fn:tokenize. A search's
//! work is counted against the dynamic context: its time limit and cancel flag, and Limits::max_regex_states.

use std::sync::Arc;

use super::context::{DynamicContext, FN_NAMESPACE};
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, optional_atomic, string_of};
use crate::core::error::XPathError;
use crate::regex::{Budget, Match, Regex};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

type Args = [Sequence];
type R = Result<Sequence, XPathError>;

impl Budget for DynamicContext {
    fn check(&mut self) -> Result<(), XPathError> {
        self.check_time()
    }

    fn max_states(&self) -> usize {
        self.limits.max_regex_states
    }
}

/// The value of an xs:string? or xs:string argument ("" for the empty sequence).
fn text(arg: &[Item]) -> &str {
    optional_atomic(arg).and_then(Atomic::as_str).unwrap_or("")
}

/// The flags argument when there is one.
fn flags(a: &Args, at: usize) -> &str {
    a.get(at).map_or("", |arg| text(arg))
}

/// fn:matches($input, $pattern[, $flags]): whether some substring of the input matches.
fn matches(call: &mut CallContext<'_>, a: &Args) -> R {
    let regex = call.dynamic.regex(text(&a[1]), flags(a, 2))?;
    Ok(boolean_value(regex.search(text(&a[0]), 0, call.dynamic)?.is_some()))
}

/// The regular expression of a function that splits or rewrites its input, which may not match the zero-length
/// string (FORX0003: it would find an empty match everywhere).
fn non_empty_regex(dc: &mut DynamicContext, pattern: &str, flags: &str) -> Result<Arc<Regex>, XPathError> {
    let regex = dc.regex(pattern, flags)?;
    if regex.matches_empty(dc)? {
        return Err(XPathError::new("FORX0003", format!("the regular expression '{pattern}' matches the zero-length string")));
    }
    Ok(regex)
}

/// The matches of regex in input, one after another, each starting where the one before ended: what f is given,
/// in order. An empty match cannot come (non_empty_regex): one would be passed over.
fn each_match(dc: &mut DynamicContext, regex: &Regex, input: &str, mut f: impl FnMut(&Match) -> Result<(), XPathError>) -> Result<(), XPathError> {
    let mut from = 0;
    while let Some(m) = regex.search(input, from, dc)? {
        if m.end > m.start {
            f(&m)?;
            from = m.end;
        } else {
            match input[m.end..].chars().next() {
                Some(c) => from = m.end + c.len_utf8(),
                None => break,
            }
        }
    }
    Ok(())
}

/// A piece of a replacement string: text as it is, or a group's capture (0: the whole match).
enum Piece {
    Text(String),
    Group(usize),
}

/// The pieces of $replacement for an expression with groups capturing groups (F&O 3.1 section 5.6.4): $N takes
/// all the digits that follow it; N past the groups and past 9 gives its last digit back as text, again and again;
/// a group from groups + 1 to 9 is the zero-length string. \\ is \ and \$ is $; any other \ and a $ before no digit
/// are FORX0004. Under q the replacement is its own text.
fn replacement_pieces(replacement: &str, groups: usize, literal: bool) -> Result<Vec<Piece>, XPathError> {
    if literal {
        return Ok(vec![Piece::Text(replacement.to_owned())]);
    }
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut rest = replacement;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '\\' => match rest.chars().next() {
                Some(e @ ('\\' | '$')) => {
                    text.push(e);
                    rest = &rest[1..];
                }
                _ => return Err(XPathError::new("FORX0004", "a '\\' in a replacement string is followed by '\\' or '$'")),
            },
            '$' => {
                let digits = &rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())];
                if digits.is_empty() {
                    return Err(XPathError::new("FORX0004", "a '$' in a replacement string is followed by a digit"));
                }
                rest = &rest[digits.len()..];
                let (group, literal_digits) = group_reference(digits, groups);
                if let Some(group) = group {
                    if !text.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(Piece::Group(group));
                }
                text.push_str(literal_digits);
            }
            _ => text.push(c),
        }
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

/// The group the digits of $N name (None: the zero-length string) and the digits left over as text.
fn group_reference(digits: &str, groups: usize) -> (Option<usize>, &str) {
    let leading_zeros = digits.len() - digits.trim_start_matches('0').len();
    let mut length = digits.len();
    loop {
        let significant = &digits[leading_zeros.min(length)..length];
        if significant.is_empty() {
            return (Some(0), &digits[length..]);
        }
        // More than 19 significant digits are past any group and past 9.
        if significant.len() <= 19 {
            let n: u64 = significant.parse().unwrap_or(u64::MAX);
            if usize::try_from(n).is_ok_and(|n| n <= groups) {
                return (Some(n as usize), &digits[length..]);
            }
            if n <= 9 {
                return (None, &digits[length..]);
            }
        }
        length -= 1;
    }
}

/// fn:replace($input, $pattern, $replacement[, $flags]).
fn replace(call: &mut CallContext<'_>, a: &Args) -> R {
    let (input, pattern, flags) = (text(&a[0]), text(&a[1]), flags(a, 3));
    let regex = call.dynamic.regex(pattern, flags)?;
    let pieces = replacement_pieces(text(&a[2]), regex.group_count(), flags.contains('q'))?;
    let regex = non_empty_regex(call.dynamic, pattern, flags)?;
    let mut out = String::with_capacity(input.len());
    let mut copied = 0;
    each_match(call.dynamic, &regex, input, |m| {
        out.push_str(&input[copied..m.start]);
        for piece in &pieces {
            match piece {
                Piece::Text(t) => out.push_str(t),
                Piece::Group(g) => out.push_str(m.group(*g).map_or("", |(s, e)| &input[s..e])),
            }
        }
        copied = m.end;
        Ok(())
    })?;
    out.push_str(&input[copied..]);
    Ok(string_of(out, Type::String))
}

/// fn:tokenize($input): the input's words, split at white space (fn:tokenize(fn:normalize-space($input), ' ')).
fn tokenize_words(call: &mut CallContext<'_>, a: &Args) -> R {
    let mut out = Sequence::new();
    for word in text(&a[0]).split([' ', '\t', '\n', '\r']).filter(|w| !w.is_empty()) {
        call.dynamic.check_length(out.len() + 1)?;
        out.push(Item::Atomic(Atomic::string(word)));
    }
    Ok(out)
}

/// fn:tokenize($input, $pattern[, $flags]): the substrings between the matches (empty ones too).
fn tokenize(call: &mut CallContext<'_>, a: &Args) -> R {
    let input = text(&a[0]);
    let regex = non_empty_regex(call.dynamic, text(&a[1]), flags(a, 2))?;
    let mut out = Sequence::new();
    if input.is_empty() {
        return Ok(out);
    }
    let mut start = 0;
    let max = call.dynamic.limits.max_sequence_length;
    each_match(call.dynamic, &regex, input, |m| {
        if out.len() >= max {
            return Err(XPathError::new("KXLM0001", format!("tokenize makes more than the limit of {max} strings")));
        }
        out.push(Item::Atomic(Atomic::string(&input[start..m.start])));
        start = m.end;
        Ok(())
    })?;
    call.dynamic.check_length(out.len() + 1)?;
    out.push(Item::Atomic(Atomic::string(&input[start..])));
    Ok(out)
}

pub fn register_regex_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "matches", &["xs:string?", "xs:string"], |call, a| matches(call, a));
    define(lib, fn_, "matches", &["xs:string?", "xs:string", "xs:string"], |call, a| matches(call, a));
    define(lib, fn_, "replace", &["xs:string?", "xs:string", "xs:string"], |call, a| replace(call, a));
    define(lib, fn_, "replace", &["xs:string?", "xs:string", "xs:string", "xs:string"], |call, a| replace(call, a));
    define(lib, fn_, "tokenize", &["xs:string?"], |call, a| tokenize_words(call, a));
    define(lib, fn_, "tokenize", &["xs:string?", "xs:string"], |call, a| tokenize(call, a));
    define(lib, fn_, "tokenize", &["xs:string?", "xs:string", "xs:string"], |call, a| tokenize(call, a));
}
