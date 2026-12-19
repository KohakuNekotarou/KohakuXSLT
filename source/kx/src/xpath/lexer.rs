//! The tokens of an XPath 3.1 expression (XPath 3.1 Appendix A.2), or of an XQuery 3.1 query (XQuery 3.1 Appendix
//! A.2). The lexer has no context: whether a name is a keyword, an element name or a function name, and what a bare
//! '*' means, the parser decides. An XQuery parser takes the tokens one by one and reads what is not made of tokens
//! (direct constructors, pragmas, string constructors) as characters with the same lexer.

use crate::core::error::{Place, XPathError};
use crate::core::xmlchars;

const SYNTAX: &str = "XPST0003";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// After the last token.
    End,
    /// NCName or QName: "l" or "p:l".
    Name,
    /// URIQualifiedName: Q{uri}local.
    BracedName,
    /// "p:*", "*:l" or "Q{uri}*" (a bare '*' is a Symbol).
    Wildcard,
    Integer,
    Decimal,
    Double,
    String,
    Symbol,
    /// XQuery: what the lexer could not read here (text: the message, local: the error code). The parser reports it
    /// only if it needs the token: it may read those characters otherwise (as a constructor's content).
    Error,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    /// Name and Wildcard: as written; BracedName: "Q{uri}local" (the uri whitespace-collapsed); numbers: as
    /// written; String: the value (doubled quotes undone); Symbol: the symbol.
    pub text: String,
    /// Name "p:l", Wildcard "p:*".
    pub prefix: String,
    /// BracedName, Wildcard "Q{uri}*".
    pub uri: String,
    /// Name, BracedName, Wildcard "*:l".
    pub local: String,
    /// Where it starts: 1-based, the column counting code points.
    pub line: u32,
    pub column: u32,
    /// Its first byte.
    pub offset: usize,
}

impl Token {
    fn new(line: u32, column: u32, offset: usize) -> Self {
        Self { kind: TokenKind::End, text: String::new(), prefix: String::new(), uri: String::new(), local: String::new(), line, column, offset }
    }

    /// An Error token for e (its offset unknown: 0).
    pub(super) fn failed(e: XPathError) -> Self {
        let mut t = Self::new(e.line, e.column, 0);
        t.kind = TokenKind::Error;
        t.text = e.message;
        t.local = e.code;
        t
    }
}

/// Longest first within each starting character.
const SYMBOLS: &[&str] = &[
    "!=", "..", "//", "||", "<<", "<=", ">>", ">=", "::", ":=", "=>", //
    "!", "(", ")", "[", "]", "{", "}", ",", ".", "@", "$", "/", "|", "=", "<", ">", //
    "+", "-", "*", "?", ":", "#",
];

/// XQuery's symbols besides XPath's: the separator of the prolog, an annotation's '%', the start of a pragma and of
/// a string constructor (whose insides the parser reads as characters).
const XQUERY_SYMBOLS: &[&str] = &["``[", "(#", ";", "%"];

/// The value of a BracedURILiteral as xs:anyURI takes it: leading and trailing white space dropped, every run inside
/// made one space.
pub(crate) fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending = false;
    for c in s.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r') {
            pending = !out.is_empty();
            continue;
        }
        if pending {
            out.push(' ');
            pending = false;
        }
        out.push(c);
    }
    out
}

pub(super) struct Lexer<'a> {
    s: &'a str,
    b: &'a [u8],
    pub(super) pos: usize,
    /// Of pos.
    pub(super) line: u32,
    pub(super) column: u32,
    /// XQuery's tokens: its symbols too, and references in string literals.
    xquery: bool,
}

impl<'a> Lexer<'a> {
    pub(super) fn new(s: &'a str, xquery: bool) -> Self {
        Self { s, b: s.as_bytes(), pos: 0, line: 1, column: 1, xquery }
    }

    pub(super) fn fail(line: u32, column: u32, message: impl Into<String>) -> XPathError {
        XPathError::at(SYNTAX, message, Place { line, column })
    }

    /// An error at pos.
    pub(super) fn fail_here(&self, message: impl Into<String>) -> XPathError {
        Self::fail(self.line, self.column, message)
    }

    /// The text between two positions.
    pub(super) fn slice(&self, start: usize, end: usize) -> &'a str {
        &self.s[start..end]
    }

    pub(super) fn at_end(&self) -> bool {
        self.pos >= self.b.len()
    }

    fn byte(&self, p: usize) -> Option<u8> {
        self.b.get(p).copied()
    }

    pub(super) fn starts_with(&self, literal: &str) -> bool {
        self.b[self.pos..].starts_with(literal.as_bytes())
    }

    /// The character at p, if any.
    pub(super) fn peek_at(&self, p: usize) -> Option<char> {
        self.s.get(p..).and_then(|rest| rest.chars().next())
    }

    /// The character at pos, if any.
    pub(super) fn current(&self) -> Option<char> {
        self.peek_at(self.pos)
    }

    /// Whether what stands at p, after a '<' where an operand may start, makes it a direct constructor: a name, "!--"
    /// or '?' (XQuery 3.1 A.2.1, lt-is-ambiguous).
    pub(super) fn direct_constructor_at(&self, p: usize) -> bool {
        self.ncname_start_at(p) || self.b.get(p..).is_some_and(|rest| rest.starts_with(b"!--") || rest.starts_with(b"?"))
    }

    /// Moves past one character, counting lines (CRLF is one line end).
    pub(super) fn take_char(&mut self) {
        let c = self.b[self.pos];
        if c == b'\n' || c == b'\r' {
            self.pos += 1;
            if c == b'\r' && self.byte(self.pos) == Some(b'\n') {
                self.pos += 1;
            }
            self.line += 1;
            self.column = 1;
            return;
        }
        self.pos += self.peek_at(self.pos).map_or(1, char::len_utf8);
        self.column += 1;
    }

    /// Moves past n bytes of characters that are not line ends.
    pub(super) fn skip(&mut self, n: usize) {
        self.column += self.b[self.pos..self.pos + n].iter().filter(|&&b| b & 0xC0 != 0x80).count() as u32;
        self.pos += n;
    }

    pub(super) fn ncname_start_at(&self, p: usize) -> bool {
        self.peek_at(p).is_some_and(|c| c != ':' && xmlchars::is_name_start_char(c))
    }

    /// An NCName at pos (its first character already known to start one).
    pub(super) fn take_ncname(&mut self) -> &'a str {
        let start = self.pos;
        while let Some(c) = self.peek_at(self.pos) {
            if c == ':' || !xmlchars::is_name_char(c) {
                break;
            }
            self.pos += c.len_utf8();
            self.column += 1;
        }
        &self.s[start..self.pos]
    }

    /// White space and comments.
    fn skip_separators(&mut self) -> Result<(), XPathError> {
        loop {
            if self.at_end() {
                return Ok(());
            }
            if matches!(self.b[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
                self.take_char();
                continue;
            }
            if !self.starts_with("(:") {
                return Ok(());
            }
            let (line, column) = (self.line, self.column);
            let mut depth = 0usize;
            loop {
                if self.at_end() {
                    return Err(Self::fail(line, column, "the comment is not closed"));
                }
                if self.starts_with("(:") {
                    self.skip(2);
                    depth += 1;
                } else if self.starts_with(":)") {
                    self.skip(2);
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else {
                    self.take_char();
                }
            }
        }
    }

    pub(super) fn next(&mut self) -> Result<Token, XPathError> {
        self.skip_separators()?;
        let mut t = Token::new(self.line, self.column, self.pos);
        if self.at_end() {
            return Ok(t);
        }
        let c = self.b[self.pos];
        let digit_next = self.byte(self.pos + 1).is_some_and(|d| d.is_ascii_digit());
        if c.is_ascii_digit() || (c == b'.' && digit_next) {
            self.take_number(&mut t)?;
        } else if c == b'"' || c == b'\'' {
            self.take_string(&mut t)?;
        } else if self.starts_with("Q{") {
            self.take_braced(&mut t)?;
        } else if c == b'*' && self.byte(self.pos + 1) == Some(b':') && self.ncname_start_at(self.pos + 2) {
            self.take_local_wildcard(&mut t);
        } else if self.ncname_start_at(self.pos) {
            self.take_name(&mut t);
        } else {
            self.take_symbol(&mut t)?;
        }
        Ok(t)
    }

    fn take_number(&mut self, t: &mut Token) -> Result<(), XPathError> {
        let start = self.pos;
        let digits = |lexer: &mut Self| {
            while lexer.byte(lexer.pos).is_some_and(|d| d.is_ascii_digit()) {
                lexer.pos += 1;
            }
        };
        t.kind = TokenKind::Integer;
        digits(self);
        if self.byte(self.pos) == Some(b'.') {
            t.kind = TokenKind::Decimal;
            self.pos += 1;
            digits(self);
        }
        if matches!(self.byte(self.pos), Some(b'e' | b'E')) {
            let mut p = self.pos + 1;
            if matches!(self.byte(p), Some(b'+' | b'-')) {
                p += 1;
            }
            if self.byte(p).is_some_and(|d| d.is_ascii_digit()) {
                t.kind = TokenKind::Double;
                self.pos = p;
                digits(self);
            }
        }
        t.text = self.s[start..self.pos].to_owned();
        self.column += (self.pos - start) as u32;
        // A number must be separated from a name, another number or '.' after it (XPath 3.1 A.2.2).
        if self.byte(self.pos).is_some_and(|d| d.is_ascii_digit() || d == b'.') || self.ncname_start_at(self.pos) {
            return Err(Self::fail(t.line, t.column, format!("the number {} must be separated from what follows it", t.text)));
        }
        Ok(())
    }

    fn take_string(&mut self, t: &mut Token) -> Result<(), XPathError> {
        t.kind = TokenKind::String;
        let quote = self.b[self.pos];
        self.skip(1);
        loop {
            if self.at_end() {
                return Err(Self::fail(t.line, t.column, "the string literal is not closed"));
            }
            if self.b[self.pos] == quote {
                if self.byte(self.pos + 1) == Some(quote) {
                    t.text.push(char::from(quote));
                    self.skip(2);
                    continue;
                }
                self.skip(1);
                return Ok(());
            }
            if self.xquery && self.b[self.pos] == b'&' {
                let c = self.take_reference()?;
                t.text.push(c);
                continue;
            }
            let before = self.pos;
            self.take_char();
            t.text.push_str(&self.s[before..self.pos]);
        }
    }

    /// Q{uri}local or Q{uri}*.
    fn take_braced(&mut self, t: &mut Token) -> Result<(), XPathError> {
        self.skip(2); // "Q{"
        // XQuery expands references in it (XQuery 3.1 A.2.1).
        let mut uri = String::new();
        loop {
            if self.at_end() {
                return Err(Self::fail(t.line, t.column, "the braced URI literal is not closed"));
            }
            match self.b[self.pos] {
                b'}' => break,
                b'{' => return Err(Self::fail(self.line, self.column, "'{' is not allowed in a braced URI literal")),
                b'&' if self.xquery => uri.push(self.take_reference()?),
                _ => {
                    let before = self.pos;
                    self.take_char();
                    uri.push_str(&self.s[before..self.pos]);
                }
            }
        }
        t.uri = collapse_whitespace(&uri);
        self.skip(1); // '}'
        if self.byte(self.pos) == Some(b'*') {
            self.skip(1);
            t.kind = TokenKind::Wildcard;
            t.text = format!("Q{{{}}}*", t.uri);
            return Ok(());
        }
        if !self.ncname_start_at(self.pos) {
            return Err(Self::fail(self.line, self.column, "a local name or '*' must follow the braced URI literal"));
        }
        t.kind = TokenKind::BracedName;
        t.local = self.take_ncname().to_owned();
        t.text = format!("Q{{{}}}{}", t.uri, t.local);
        Ok(())
    }

    /// *:local
    fn take_local_wildcard(&mut self, t: &mut Token) {
        self.skip(2); // "*:"
        t.kind = TokenKind::Wildcard;
        t.local = self.take_ncname().to_owned();
        t.text = format!("*:{}", t.local);
    }

    /// NCName, prefix:local, or prefix:*. The colon of a QName has nothing around it (XPath 3.1 A.2.4.1).
    fn take_name(&mut self, t: &mut Token) {
        let first = self.take_ncname();
        if self.byte(self.pos) == Some(b':') {
            if self.byte(self.pos + 1) == Some(b'*') {
                self.skip(2);
                t.kind = TokenKind::Wildcard;
                t.prefix = first.to_owned();
                t.text = format!("{first}:*");
                return;
            }
            if self.ncname_start_at(self.pos + 1) {
                self.skip(1);
                t.kind = TokenKind::Name;
                t.prefix = first.to_owned();
                t.local = self.take_ncname().to_owned();
                t.text = format!("{}:{}", t.prefix, t.local);
                return;
            }
        }
        t.kind = TokenKind::Name;
        t.local = first.to_owned();
        t.text = t.local.clone();
    }

    fn take_symbol(&mut self, t: &mut Token) -> Result<(), XPathError> {
        let xquery = if self.xquery { XQUERY_SYMBOLS } else { &[] };
        if let Some(symbol) = xquery.iter().chain(SYMBOLS).find(|s| self.starts_with(s)) {
            self.skip(symbol.len());
            t.kind = TokenKind::Symbol;
            t.text = (*symbol).to_owned();
            return Ok(());
        }
        let c = self.peek_at(self.pos).unwrap_or('\u{FFFD}');
        Err(Self::fail(t.line, t.column, format!("'{c}' cannot start a token")))
    }

    /// An XQuery reference at pos ('&'): a predefined entity reference or a character reference, its character
    /// (XQuery 3.1 A.2.1: PredefinedEntityRef, CharRef). XPST0003 when it is neither, XQST0090 when it refers to no
    /// XML character.
    pub(super) fn take_reference(&mut self) -> Result<char, XPathError> {
        let (line, column) = (self.line, self.column);
        let end = self.s[self.pos..].find(';').map(|i| self.pos + i);
        let body = end.map_or("", |e| &self.s[self.pos + 1..e]);
        let c = match body {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => None,
        };
        let c = match (c, body.strip_prefix('#')) {
            (Some(c), _) => c,
            (None, Some(number)) => {
                let value = match number.strip_prefix('x') {
                    Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => u32::from_str_radix(hex, 16).ok(),
                    None if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => number.parse().ok(),
                    _ => return Err(Self::fail(line, column, format!("'&{body};' is not a character reference"))),
                };
                match value.and_then(char::from_u32).filter(|&c| xmlchars::is_char(c)) {
                    Some(c) => c,
                    None => return Err(XPathError::at("XQST0090", format!("'&{body};' refers to no XML character"), Place { line, column })),
                }
            }
            (None, None) => return Err(Self::fail(line, column, "'&' starts no predefined entity or character reference")),
        };
        self.skip(body.len() + 2);
        Ok(c)
    }
}

/// The tokens of expression, ending with an End token. Whitespace and comments (which nest) are dropped. XPST0003
/// at the first malformed token.
pub fn tokenize(expression: &str) -> Result<Vec<Token>, XPathError> {
    let mut lexer = Lexer::new(expression, false);
    let mut tokens = Vec::new();
    loop {
        let t = lexer.next()?;
        let end = t.kind == TokenKind::End;
        tokens.push(t);
        if end {
            return Ok(tokens);
        }
    }
}
