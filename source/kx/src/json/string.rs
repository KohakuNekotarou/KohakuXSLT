//! The characters of JSON strings: decoding what a string holds into XDM text (F&O 3.1 sections 17.5.1 and 17.5.3,
//! the escape and fallback options).

use crate::core::xmlchars::XmlVersion;

/// What a JSON string holds as written between its quotation marks; the reader has checked its escapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawString<'a>(pub &'a str);

/// The escape option: the characters as they are (escapes expanded), or the special characters escaped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escaping {
    Unescaped,
    Escaped,
}

/// Whether the code point is a character of XML 1.0 (its Char production).
pub fn is_xml_char(c: u32) -> bool {
    matches!(c, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x1_0000..=0x10_FFFF)
}

/// The characters escape: true writes as JSON escapes - x00 to x1F, x7F to x9F, what is not an XML character, and
/// the backslash.
fn is_special(c: u32) -> bool {
    c <= 0x1F || (0x7F..=0x9F).contains(&c) || !is_xml_char(c) || c == u32::from('\\')
}

/// c as a JSON escape: the two-character form where there is one, \uXXXX (upper-case hex) otherwise.
fn push_escape(out: &mut String, c: u32) {
    match c {
        0x08 => out.push_str("\\b"),
        0x0C => out.push_str("\\f"),
        0x0A => out.push_str("\\n"),
        0x0D => out.push_str("\\r"),
        0x09 => out.push_str("\\t"),
        0x5C => out.push_str("\\\\"),
        _ => out.push_str(&format!("\\u{c:04X}")),
    }
}

fn hex4(s: &str) -> Option<u32> {
    let digits = s.get(..4)?;
    if digits.bytes().all(|b| b.is_ascii_hexdigit()) { u32::from_str_radix(digits, 16).ok() } else { None }
}

fn is_high_surrogate(u: u32) -> bool {
    (0xD800..=0xDBFF).contains(&u)
}

fn is_low_surrogate(u: u32) -> bool {
    (0xDC00..=0xDFFF).contains(&u)
}

impl RawString<'_> {
    /// The string's characters. Unescaped: escapes expanded (a surrogate pair is one character); a code point that
    /// is not an XML character - an unpaired surrogate, U+0000, U+FFFF, U+0008 - is replaced by what fallback returns
    /// for its escape as written (or, for such a character written as it is, for its \uXXXX). Escaped: the special
    /// characters (is_special) as escapes, every other character as it is, whether or not it was escaped; fallback
    /// is not called.
    /// version says which code points are XML characters.
    pub fn decode<E>(&self, escaping: Escaping, version: XmlVersion, fallback: &mut dyn FnMut(&str) -> Result<String, E>) -> Result<String, E> {
        let s = self.0;
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            let rest = &s[i..];
            let Some(escaped) = rest.strip_prefix('\\') else {
                let Some(c) = rest.chars().next() else { break };
                i += c.len_utf8();
                emit(&mut out, u32::from(c), None, escaping, version, fallback)?;
                continue;
            };
            let (unit, written) = match escaped.as_bytes().first() {
                Some(b'u') => match hex4(&escaped[1..]) {
                    Some(unit) => (unit, 6),
                    None => (u32::from('\\'), 1), // not an escape (the reader would have refused it): itself
                },
                Some(b'b') => (0x08, 2),
                Some(b'f') => (0x0C, 2),
                Some(b'n') => (0x0A, 2),
                Some(b'r') => (0x0D, 2),
                Some(b't') => (0x09, 2),
                Some(&b) if b == b'"' || b == b'\\' || b == b'/' => (u32::from(b), 2),
                _ => (u32::from('\\'), 1),
            };
            // A high surrogate followed by an escaped low surrogate is one character.
            if is_high_surrogate(unit)
                && let Some(next) = rest[written..].strip_prefix("\\u")
                && let Some(low) = hex4(next).filter(|&u| is_low_surrogate(u))
            {
                let c = 0x1_0000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                emit(&mut out, c, None, escaping, version, fallback)?;
                i += 12;
                continue;
            }
            emit(&mut out, unit, Some(&rest[..written]), escaping, version, fallback)?;
            i += written;
        }
        Ok(out)
    }
}

/// An invalid JSON escape sequence, at this byte of the text (F&O 3.1 section 17.5.4: FOJS0007).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidEscape {
    pub offset: usize,
}

/// The valid escape sequence at the start of s (which starts with a backslash): its length in bytes and the UTF-16
/// unit it stands for.
fn escape_at(s: &str) -> Option<(usize, u16)> {
    let unit = match s.as_bytes().get(1)? {
        b'u' => return hex4(s.get(2..)?).map(|u| (6, u as u16)),
        b'"' => b'"',
        b'\\' => b'\\',
        b'/' => b'/',
        b'b' => 0x08,
        b'f' => 0x0C,
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        _ => return None,
    };
    Some((2, u16::from(unit)))
}

/// Writes text as the content of a JSON string (without its quotation marks), by F&O 3.1 section 17.5.4. Unescaped
/// text: a backslash as \\, a quotation mark and the control characters with two-character escapes as \" \b \f \n
/// \r \t, other code points 1-31 and 127-159 as \uHHHH (upper-case). Escaped text (escaped="true"): its valid escape
/// sequences copied, an invalid one an error; an unescaped quotation mark, control character or solidus escaped as
/// above (the solidus as \/).
pub fn write_string(out: &mut String, text: &str, escaped: bool) -> Result<(), InvalidEscape> {
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if escaped && rest.starts_with('\\') {
            let (length, _) = escape_at(rest).ok_or(InvalidEscape { offset: i })?;
            out.push_str(&rest[..length]);
            i += length;
            continue;
        }
        let Some(c) = rest.chars().next() else { break };
        i += c.len_utf8();
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '/' if escaped => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if matches!(u32::from(c), 1..=31 | 127..=159) => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            _ => out.push(c),
        }
    }
    Ok(())
}

/// A map entry's key as fn:xml-to-json compares keys (the normalized key of 17.5.4): its UTF-16 units, the escape
/// sequences of an escaped key replaced by what they stand for (so \n and \u000A are the same key).
pub fn normalized_key(key: &str, escaped: bool) -> Result<Vec<u16>, InvalidEscape> {
    if !escaped {
        return Ok(key.encode_utf16().collect());
    }
    let mut units = Vec::with_capacity(key.len());
    let mut i = 0;
    while i < key.len() {
        let rest = &key[i..];
        if rest.starts_with('\\') {
            let (length, unit) = escape_at(rest).ok_or(InvalidEscape { offset: i })?;
            units.push(unit);
            i += length;
            continue;
        }
        let Some(c) = rest.chars().next() else { break };
        let mut buffer = [0u16; 2];
        units.extend_from_slice(c.encode_utf16(&mut buffer));
        i += c.len_utf8();
    }
    Ok(units)
}

/// Writes code point c, written in the input as written (an escape) or as itself (None).
fn emit<E>(out: &mut String, c: u32, written: Option<&str>, escaping: Escaping, version: XmlVersion, fallback: &mut dyn FnMut(&str) -> Result<String, E>) -> Result<(), E> {
    match escaping {
        Escaping::Escaped if is_special(c) => push_escape(out, c),
        Escaping::Unescaped if !char::from_u32(c).is_some_and(|ch| version.permits(ch)) => {
            let escape = match written {
                Some(w) => w.to_owned(),
                None => format!("\\u{c:04X}"),
            };
            out.push_str(&fallback(&escape)?);
        }
        _ => out.push(char::from_u32(c).unwrap_or('\u{FFFD}')),
    }
    Ok(())
}
