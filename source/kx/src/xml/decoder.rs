//! Working out a document's encoding and turning it into UTF-8 (XML 1.0 Appendix F).

use super::ParseOptions;
use crate::core::error::XmlError;

const ENC: &str = "XML-ENC";

fn is_utf8_name(n: &str) -> bool {
    n == "utf-8" || n == "utf8"
}

fn is_utf16_name(n: &str) -> bool {
    matches!(n, "utf-16" | "utf-16le" | "utf-16be" | "utf16")
}

fn is_latin1_name(n: &str) -> bool {
    matches!(n, "iso-8859-1" | "iso_8859-1" | "iso8859-1" | "latin1" | "l1" | "cp819" | "ibm819" | "iso-ir-100")
}

fn is_ascii_name(n: &str) -> bool {
    matches!(n, "us-ascii" | "ascii" | "iso646-us" | "ansi_x3.4-1968")
}

fn fail(options: &ParseOptions, message: impl Into<String>, line: u32, column: u32) -> XmlError {
    XmlError::new(ENC, message, options.base_uri.clone(), line, column)
}

/// The line and column (1-based; the column counting code points) of byte offset `end` in UTF-8 text: LF, CR and
/// CRLF end lines.
pub(crate) fn line_and_column(text: &[u8], end: usize) -> (u32, u32) {
    let end = end.min(text.len());
    let (mut line, mut column) = (1u32, 1u32);
    for k in 0..end {
        let c = text[k];
        if c == b'\n' || (c == b'\r' && !(k + 1 < end && text[k + 1] == b'\n')) {
            line += 1;
            column = 1;
        } else if c == b'\r' {
            // the CR of a CRLF: the LF that follows ends the line
        } else if c & 0xC0 != 0x80 {
            column += 1;
        }
    }
    (line, column)
}

/// The encoding name in the XML declaration at the start of ASCII-compatible text.
fn declared_encoding(text: &[u8]) -> Option<String> {
    if !text.starts_with(b"<?xml") {
        return None;
    }
    let end = text.windows(2).position(|w| w == b"?>")?;
    let decl = &text[..end];
    let mut p = decl.windows(8).position(|w| w == b"encoding")? + 8;
    let skip = |p: &mut usize| {
        while *p < decl.len() && matches!(decl[*p], b' ' | b'\t' | b'\r' | b'\n') {
            *p += 1;
        }
    };
    skip(&mut p);
    if decl.get(p) != Some(&b'=') {
        return None;
    }
    p += 1;
    skip(&mut p);
    let quote = *decl.get(p).filter(|c| **c == b'"' || **c == b'\'')?;
    p += 1;
    let close = decl[p..].iter().position(|c| *c == quote)?;
    Some(String::from_utf8_lossy(&decl[p..p + close]).into_owned())
}

/// UTF-8 text, or XML-ENC at the first byte that is not.
fn validated(bytes: &[u8], options: &ParseOptions) -> Result<String, XmlError> {
    match std::str::from_utf8(bytes) {
        Ok(s) => Ok(s.to_owned()),
        Err(e) => {
            let (line, column) = line_and_column(bytes, e.valid_up_to());
            Err(fail(options, "the bytes here are not UTF-8", line, column))
        }
    }
}

fn utf16_to_utf8(bytes: &[u8], start: usize, big_endian: bool, options: &ParseOptions) -> Result<String, XmlError> {
    let body = &bytes[start..];
    if !body.len().is_multiple_of(2) {
        return Err(fail(options, "a UTF-16 document has an odd number of bytes", 1, 1));
    }
    let units = body.as_chunks::<2>().0.iter().map(|c| if big_endian { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) });
    let mut out = String::with_capacity(body.len() / 2 * 3 / 2);
    for unit in char::decode_utf16(units) {
        match unit {
            Ok(c) => out.push(c),
            Err(e) => {
                let message = if (0xD800..=0xDBFF).contains(&e.unpaired_surrogate()) {
                    "a UTF-16 high surrogate is not followed by a low surrogate"
                } else {
                    "a UTF-16 low surrogate stands alone"
                };
                return Err(fail(options, message, 1, 1));
            }
        }
    }
    Ok(out)
}

fn from_utf16(bytes: &[u8], start: usize, big_endian: bool, options: &ParseOptions) -> Result<String, XmlError> {
    let utf8 = utf16_to_utf8(bytes, start, big_endian, options)?;
    if let Some(declared) = declared_encoding(utf8.as_bytes())
        && !is_utf16_name(&declared.to_ascii_lowercase()) {
            return Err(fail(options, format!("the document is UTF-16 but its XML declaration says {declared}"), 1, 1));
        }
    Ok(utf8)
}

/// The document as UTF-8. The byte-order mark decides first, then the first four bytes, then the encoding named by
/// the XML declaration. XML-ENC when the encoding is not supported, the bytes are not valid in it, or the byte-order
/// mark and the declaration disagree. A UTF-8 byte-order mark is dropped.
pub fn decode_xml_bytes(bytes: &[u8], options: &ParseOptions) -> Result<String, XmlError> {
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    if bytes.len() >= 4 && ((at(0) == 0 && at(1) == 0 && at(2) == 0xFE && at(3) == 0xFF) || (at(0) == 0xFF && at(1) == 0xFE && at(2) == 0 && at(3) == 0)) {
        return Err(fail(options, "UTF-32 is not supported", 1, 1));
    }
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        let text = &bytes[3..];
        if let Some(declared) = declared_encoding(text)
            && !is_utf8_name(&declared.to_ascii_lowercase()) {
                return Err(fail(options, format!("the byte-order mark says UTF-8 but the XML declaration says {declared}"), 1, 1));
            }
        return validated(text, options);
    }
    if bytes.len() >= 2 && at(0) == 0xFF && at(1) == 0xFE {
        return from_utf16(bytes, 2, false, options);
    }
    if bytes.len() >= 2 && at(0) == 0xFE && at(1) == 0xFF {
        return from_utf16(bytes, 2, true, options);
    }
    if bytes.len() >= 4 && at(0) == 0x3C && at(1) == 0 && at(2) == 0x3F && at(3) == 0 {
        return from_utf16(bytes, 0, false, options);
    }
    if bytes.len() >= 4 && at(0) == 0 && at(1) == 0x3C && at(2) == 0 && at(3) == 0x3F {
        return from_utf16(bytes, 0, true, options);
    }
    let Some(declared) = declared_encoding(bytes) else {
        return validated(bytes, options);
    };
    let name = declared.to_ascii_lowercase();
    if is_utf8_name(&name) {
        return validated(bytes, options);
    }
    if is_utf16_name(&name) {
        return Err(fail(options, format!("the XML declaration says {declared} but the bytes are not UTF-16"), 1, 1));
    }
    if is_ascii_name(&name) {
        let (mut line, mut column) = (1u32, 1u32);
        for &c in bytes {
            if c >= 0x80 {
                return Err(fail(options, "a byte here is not US-ASCII", line, column));
            }
            if c == b'\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        return validated(bytes, options);
    }
    if is_latin1_name(&name) {
        return Ok(bytes.iter().map(|&b| char::from(b)).collect());
    }
    if let Some(decoder) = &options.decoder {
        return decoder(&declared, bytes)
            .ok_or_else(|| fail(options, format!("the document is not valid {declared}, or that encoding is not known"), 1, 1));
    }
    Err(fail(options, format!("the encoding {declared} is not supported"), 1, 1))
}
