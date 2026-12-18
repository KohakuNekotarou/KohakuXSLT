//! The lexer's tests (ported from the C++ test_xpath_lexer, expectations unchanged).

use super::lexer::{TokenKind, tokenize};
use crate::core::error::{Place, XPathError};

/// The tokens as "K:text" separated by spaces (End left out). K: N name, B braced name ({uri}local), W wildcard,
/// I integer, D decimal, F double, T string (its value), S symbol.
fn dump(expression: &str) -> String {
    let tokens = tokenize(expression).unwrap_or_else(|e| panic!("{expression}: {}", e.describe()));
    tokens
        .iter()
        .filter_map(|t| match t.kind {
            TokenKind::End => None,
            TokenKind::Name => Some(format!("N:{}", t.text)),
            TokenKind::BracedName => Some(format!("B:{{{}}}{}", t.uri, t.local)),
            TokenKind::Wildcard => Some(format!("W:{}", t.text)),
            TokenKind::Integer => Some(format!("I:{}", t.text)),
            TokenKind::Decimal => Some(format!("D:{}", t.text)),
            TokenKind::Double => Some(format!("F:{}", t.text)),
            TokenKind::String => Some(format!("T:{}", t.text)),
            TokenKind::Symbol => Some(format!("S:{}", t.text)),
            TokenKind::Error => Some(format!("E:{}", t.text)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// "<code> <line>:<column>" of the error, or "ok".
fn error(expression: &str) -> String {
    match tokenize(expression) {
        Ok(_) => "ok".into(),
        Err(e) => format!("{} {}:{}", e.code, e.line, e.column),
    }
}

#[test]
fn lexer_symbols_longest_match() {
    assert_eq!(dump("a!=b"), "N:a S:!= N:b");
    assert_eq!(dump("a!b"), "N:a S:! N:b");
    assert_eq!(dump("//x"), "S:// N:x");
    assert_eq!(dump("$a:=1"), "S:$ N:a S::= I:1");
    assert_eq!(dump("f#2"), "N:f S:# I:2");
    assert_eq!(dump("x=>y()"), "N:x S:=> N:y S:( S:)");
    assert_eq!(dump("a<<b>>c<=d>=e||f|g"), "N:a S:<< N:b S:>> N:c S:<= N:d S:>= N:e S:|| N:f S:| N:g");
    assert_eq!(dump("child::a/..[@b]"), "N:child S::: N:a S:/ S:.. S:[ S:@ N:b S:]");
    assert_eq!(dump("map{1:2}?*"), "N:map S:{ I:1 S:: I:2 S:} S:? S:*");
}

#[test]
fn lexer_names_and_wildcards() {
    assert_eq!(dump("a-b"), "N:a-b");
    assert_eq!(dump("a - b"), "N:a S:- N:b");
    assert_eq!(dump("a -1"), "N:a S:- I:1");
    assert_eq!(dump("fn:concat"), "N:fn:concat");
    assert_eq!(dump("p:*"), "W:p:*");
    assert_eq!(dump("*:l"), "W:*:l");
    assert_eq!(dump("2 * 3"), "I:2 S:* I:3");
    assert_eq!(dump("Q{urn:x}l"), "B:{urn:x}l");
    assert_eq!(dump("Q{}l"), "B:{}l");
    assert_eq!(dump("Q{ urn:x  y }*"), "W:Q{urn:x y}*");
    assert_eq!(dump("Q {x}"), "N:Q S:{ N:x S:}");
    assert_eq!(dump("map{a:b}"), "N:map S:{ N:a:b S:}"); // the longest match makes a:b one name
    let t = tokenize("p:l").unwrap();
    assert_eq!(t[0].prefix, "p");
    assert_eq!(t[0].local, "l");
}

#[test]
fn lexer_numbers() {
    assert_eq!(dump("1"), "I:1");
    assert_eq!(dump("1.5"), "D:1.5");
    assert_eq!(dump(".5"), "D:.5");
    assert_eq!(dump("1."), "D:1.");
    assert_eq!(dump("1e3"), "F:1e3");
    assert_eq!(dump("1.5E-2"), "F:1.5E-2");
    assert_eq!(dump(".5e+1"), "F:.5e+1");
    assert_eq!(dump("1.e3"), "F:1.e3");
    assert_eq!(dump("5-3"), "I:5 S:- I:3");
    assert_eq!(dump("."), "S:.");
}

#[test]
fn lexer_number_needs_a_separator() {
    assert_eq!(error("10div 3"), "XPST0003 1:1");
    assert_eq!(error("1e"), "XPST0003 1:1");
    assert_eq!(error("1.2.3"), "XPST0003 1:1");
    assert_eq!(error("1.."), "XPST0003 1:1");
    assert_eq!(error("10 div 3"), "ok");
}

#[test]
fn lexer_strings() {
    assert_eq!(dump("'it''s'"), "T:it's");
    assert_eq!(dump("\"a\"\"b\""), "T:a\"b");
    assert_eq!(dump("'a\"b'"), "T:a\"b");
    assert_eq!(dump("''"), "T:");
    assert_eq!(dump("'\u{65E5}\u{672C} (: not a comment :)'"), "T:\u{65E5}\u{672C} (: not a comment :)");
}

#[test]
fn lexer_comments_nest() {
    assert_eq!(dump("1 (: a (: b :) c :) + 2"), "I:1 S:+ I:2");
    assert_eq!(dump("(::)1"), "I:1");
    assert_eq!(dump("( 1 )"), "S:( I:1 S:)");
}

#[test]
fn lexer_errors_with_positions() {
    assert_eq!(error("'abc"), "XPST0003 1:1");
    assert_eq!(error("1 (: x (: y :)"), "XPST0003 1:3");
    assert_eq!(error("Q{abc"), "XPST0003 1:1");
    assert_eq!(error("Q{a{b}c"), "XPST0003 1:4");
    assert_eq!(error("Q{a}"), "XPST0003 1:5");
    assert_eq!(error("1 +\n  'x"), "XPST0003 2:3");
    assert_eq!(error("1 +\r\n'x"), "XPST0003 2:1");
    assert_eq!(error("1 + ^"), "XPST0003 1:5");
}

#[test]
fn lexer_japanese_names_columns() {
    let t = tokenize("\u{65E5}\u{672C} + x").unwrap();
    assert_eq!(t.len(), 4); // with End
    assert_eq!(t[0].text, "\u{65E5}\u{672C}");
    assert_eq!(t[1].column, 4);
    assert_eq!(t[2].column, 6);
    assert_eq!(t[2].offset, 9);
    assert_eq!(t[3].kind, TokenKind::End);
    assert_eq!(t[3].column, 7);
}

#[test]
fn lexer_xpath_error_describe() {
    let e = XPathError::at("XPST0003", "unexpected ')'", Place { line: 2, column: 5 });
    assert_eq!(e.describe(), "XPST0003: unexpected ')' (2:5 in the expression)");
    let d = XPathError::new("FOAR0001", "division by zero");
    assert_eq!(d.describe(), "FOAR0001: division by zero");
}
