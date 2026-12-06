//! The functions on regular expressions (F&O 3.1 section 5.6): fn:matches, fn:replace, fn:tokenize and
//! fn:analyze-string. A search's work is counted against the dynamic context: its time limit and cancel flag, and
//! Limits::max_regex_states.

use std::sync::Arc;

use super::context::{DynamicContext, FN_NAMESPACE, bytes_limit_error};
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, optional_atomic, string_of};
use crate::core::error::XPathError;
use crate::regex::{Budget, Match, Regex};
use crate::tree::{NodeRef, TreeBuilder};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;
use crate::xml::{Name, NamespaceDecl, Receiver};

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
    // Each match's output counted before it is added (KXLM0003): a replacement can be longer than what it replaces.
    // The result is counted again when the call returns, so only half of what is left may be made here.
    let (room, max_bytes) = (call.dynamic.bytes_left() / 2, call.dynamic.limits.max_bytes);
    let mut out = String::with_capacity(input.len());
    let mut copied = 0;
    each_match(call.dynamic, &regex, input, |m| {
        let replacement: usize = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(t) => t.len(),
                Piece::Group(g) => m.group(*g).map_or(0, |(s, e)| e - s),
            })
            .sum();
        if (out.len() + (m.start - copied) + replacement) as u64 > room {
            return Err(bytes_limit_error(max_bytes));
        }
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
    call.dynamic.charge(out.len() as u64)?;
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

fn fn_name(local: &str) -> Name<'_> {
    Name { prefix: "fn", uri: FN_NAMESPACE, local }
}

fn text_element(out: &mut TreeBuilder, local: &str, text: &str) {
    out.start_element(fn_name(local), &[]);
    out.end_start_tag();
    out.characters(text);
    out.end_element();
}

/// The fn:match element of m (F&O 3.1 section 5.6.6): its text, with an fn:group element around each group's
/// capture. A group goes inside the groups that enclose it in the expression; one whose capture is not inside the
/// capture of the nearest enclosing group that captured anything (the two come from different iterations of a
/// repetition) is left out, its text staying where it is.
fn write_match(out: &mut TreeBuilder, regex: &Regex, input: &str, m: &Match) {
    let captured: Vec<(usize, usize, usize)> = (1..=regex.group_count()).filter_map(|g| m.group(g).map(|(s, e)| (s, e, g))).collect();
    let mut kept = vec![false; regex.group_count() + 1];
    let mut groups: Vec<(usize, usize, usize)> = Vec::with_capacity(captured.len());
    for &(start, end, g) in &captured {
        let mut a = regex.parent_group(g);
        while a != 0 && m.group(a).is_none() {
            a = regex.parent_group(a);
        }
        let (lo, hi) = if a == 0 { (m.start, m.end) } else { m.group(a).unwrap_or((m.start, m.end)) };
        if lo <= start && end <= hi && (a == 0 || kept[a]) {
            kept[g] = true;
            groups.push((start, end, g));
        }
    }
    // By where they start; at the same place, an enclosing group (numbered first) before what it encloses, and an
    // empty group before a later one.
    groups.sort_unstable_by_key(|&(start, _, g)| (start, g));
    out.start_element(fn_name("match"), &[]);
    out.end_start_tag();
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut at = m.start;
    for (start, end, g) in groups {
        while let Some(&(top, top_end)) = open.last() {
            if regex.is_ancestor(top, g) {
                break;
            }
            out.characters(&input[at..top_end]);
            out.end_element();
            at = top_end;
            open.pop();
        }
        let limit = open.last().map_or(m.end, |&(_, top_end)| top_end);
        if start < at || end > limit {
            continue;
        }
        out.characters(&input[at..start]);
        out.start_element(fn_name("group"), &[]);
        out.attribute(Name { prefix: "", uri: "", local: "nr" }, &g.to_string(), 0);
        out.end_start_tag();
        open.push((g, end));
        at = start;
    }
    while let Some((_, end)) = open.pop() {
        out.characters(&input[at..end]);
        out.end_element();
        at = end;
    }
    out.characters(&input[at..m.end]);
    out.end_element();
}

/// fn:analyze-string($input, $pattern[, $flags]): an fn:analyze-string-result element, of a tree of its own with
/// no document node, holding the fn:match and fn:non-match elements that divide the input.
fn analyze_string(call: &mut CallContext<'_>, a: &Args) -> R {
    let input = text(&a[0]);
    let regex = non_empty_regex(call.dynamic, text(&a[1]), flags(a, 2))?;
    let mut out = TreeBuilder::default();
    out.start_element(fn_name("analyze-string-result"), &[NamespaceDecl { prefix: "fn".into(), uri: FN_NAMESPACE.into() }]);
    out.end_start_tag();
    let mut copied = 0;
    each_match(call.dynamic, &regex, input, |m| {
        if m.start > copied {
            text_element(&mut out, "non-match", &input[copied..m.start]);
        }
        write_match(&mut out, &regex, input, m);
        copied = m.end;
        Ok(())
    })?;
    if copied < input.len() {
        text_element(&mut out, "non-match", &input[copied..]);
    }
    out.end_element();
    let tree = out.take().map_err(|e| XPathError::new(e.code, e.message))?;
    // The tree is counted as made (KXLM0003).
    call.dynamic.charge(tree.bytes())?;
    Ok(vec![Item::Node(NodeRef::root(&tree))])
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
    define(lib, fn_, "analyze-string", &["xs:string?", "xs:string"], |call, a| analyze_string(call, a));
    define(lib, fn_, "analyze-string", &["xs:string?", "xs:string", "xs:string"], |call, a| analyze_string(call, a));
}
