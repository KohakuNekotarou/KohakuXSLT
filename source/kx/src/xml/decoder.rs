//! Working out a document's encoding and turning it into UTF-8 (XML 1.0 Appendix F).

use std::rc::Rc;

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

/// Bytes that should be UTF-8 and are not: where they begin in the decoded text, and the error for them.
#[derive(Debug)]
pub(crate) struct BadBytes {
    pub at: usize,
    pub error: XmlError,
}

/// A text decoded to UTF-8. When bytes that should be UTF-8 are not, the text stops where they begin, U+FFFF (which
/// no XML text may hold) standing in their place, and `bad` says so: reading meets any earlier error first, and an
/// error at them is theirs - as when the text is decoded as it is read.
pub(crate) struct DecodedText {
    pub text: String,
    pub bad: Option<Rc<BadBytes>>,
}

impl DecodedText {
    fn whole(text: String) -> Self {
        Self { text, bad: None }
    }
}

/// Text that should be UTF-8, decoded as far as it is (see DecodedText).
fn utf8_text(bytes: &[u8], options: &ParseOptions) -> DecodedText {
    match std::str::from_utf8(bytes) {
        Ok(s) => DecodedText::whole(s.to_owned()),
        Err(e) => {
            let at = e.valid_up_to();
            let (line, column) = line_and_column(bytes, at);
            let mut text = String::from_utf8_lossy(&bytes[..at]).into_owned();
            text.push('\u{FFFF}');
            DecodedText { text, bad: Some(Rc::new(BadBytes { at, error: fail(options, "the bytes here are not UTF-8", line, column) })) }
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
    let decoded = decode_xml_text(bytes, options)?;
    match decoded.bad {
        Some(bad) => Err(bad.error.clone()),
        None => Ok(decoded.text),
    }
}

/// decode_xml_bytes for the parser: bytes that should be UTF-8 and are not are left for reading to meet (see
/// DecodedText).
pub(crate) fn decode_xml_text(bytes: &[u8], options: &ParseOptions) -> Result<DecodedText, XmlError> {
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
        return Ok(utf8_text(text, options));
    }
    if bytes.len() >= 2 && at(0) == 0xFF && at(1) == 0xFE {
        return from_utf16(bytes, 2, false, options).map(DecodedText::whole);
    }
    if bytes.len() >= 2 && at(0) == 0xFE && at(1) == 0xFF {
        return from_utf16(bytes, 2, true, options).map(DecodedText::whole);
    }
    if bytes.len() >= 4 && at(0) == 0x3C && at(1) == 0 && at(2) == 0x3F && at(3) == 0 {
        return from_utf16(bytes, 0, false, options).map(DecodedText::whole);
    }
    if bytes.len() >= 4 && at(0) == 0 && at(1) == 0x3C && at(2) == 0 && at(3) == 0x3F {
        return from_utf16(bytes, 0, true, options).map(DecodedText::whole);
    }
    let Some(declared) = declared_encoding(bytes) else {
        return Ok(utf8_text(bytes, options));
    };
    let name = declared.to_ascii_lowercase();
    if is_utf8_name(&name) {
        return Ok(utf8_text(bytes, options));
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
        return Ok(utf8_text(bytes, options));
    }
    if is_latin1_name(&name) {
        return Ok(DecodedText::whole(bytes.iter().map(|&b| char::from(b)).collect()));
    }
    if let Some(decoder) = &options.decoder {
        return decoder(&declared, bytes)
            .map(DecodedText::whole)
            .ok_or_else(|| fail(options, format!("the document is not valid {declared}, or that encoding is not known"), 1, 1));
    }
    Err(fail(options, format!("the encoding {declared} is not supported"), 1, 1))
}

// ---- decoding a document as it is read

/// Counts lines and columns as line_and_column does, over text given a piece at a time.
#[derive(Clone, Copy)]
pub(crate) struct LineCounter {
    pub line: u32,
    pub column: u32,
    /// The last byte was a CR: an LF next is the same line end.
    cr: bool,
}

impl Default for LineCounter {
    fn default() -> Self {
        Self { line: 1, column: 1, cr: false }
    }
}

impl LineCounter {
    pub fn feed(&mut self, text: &[u8]) {
        let chars = |t: &[u8]| t.iter().filter(|&&c| c & 0xC0 != 0x80).count() as u32;
        if !text.contains(&b'\r') {
            // The usual text, counted a whole piece at a time.
            match text.iter().rposition(|&c| c == b'\n') {
                None => self.column += chars(text),
                Some(last) => {
                    let newlines = text.iter().filter(|&&c| c == b'\n').count() as u32;
                    // A line end split as CR | LF between two pieces is one line end.
                    self.line += newlines - u32::from(self.cr && text[0] == b'\n');
                    self.column = 1 + chars(&text[last + 1..]);
                }
            }
            if !text.is_empty() {
                self.cr = false;
            }
            return;
        }
        for &c in text {
            if c == b'\n' {
                if !self.cr {
                    self.line += 1;
                    self.column = 1;
                }
                self.cr = false;
            } else if c == b'\r' {
                self.line += 1;
                self.column = 1;
                self.cr = true;
            } else {
                self.cr = false;
                if c & 0xC0 != 0x80 {
                    self.column += 1;
                }
            }
        }
    }
}

/// The encodings a document can be decoded in as it is read. Any other (one a DecodeHook knows) is decoded whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StreamEncoding {
    Utf8,
    Utf16 { big_endian: bool },
    Ascii,
    Latin1,
}

/// Turns a document's bytes into UTF-8 a piece at a time: the same text, and the same errors (but met where they
/// are read, not before the first byte is parsed), as decode_xml_text.
pub(crate) struct StreamDecoder {
    encoding: StreamEncoding,
    /// Bytes of a character not yet whole.
    carry: Vec<u8>,
    /// Over the text given out (UTF-8), for the place of bytes that are not UTF-8.
    lines: LineCounter,
    /// Over the bytes read (US-ASCII), for the place of one that is not US-ASCII.
    ascii_line: u32,
    ascii_column: u32,
    base_uri: String,
}

/// What one piece of bytes decoded to: the text, and - when bytes in it should be UTF-8 and are not - the text stops
/// there with U+FFFF standing in their place (see DecodedText), the error for them.
pub(crate) struct DecodedPiece {
    pub text: String,
    pub bad: Option<XmlError>,
}

impl StreamDecoder {
    /// The decoder for a document whose first bytes are `head` (all of it when it is shorter than what a declaration
    /// could need), and how many of them it skips (a byte-order mark). Nothing when the document is to be decoded
    /// whole: an encoding only a DecodeHook knows, or one whose start decode_xml_text refuses (so that the error is
    /// its, word for word).
    pub fn for_head(head: &[u8], options: &ParseOptions) -> Option<(Self, usize)> {
        let at = |i: usize| head.get(i).copied().unwrap_or(0);
        let make = |encoding| Self { encoding, carry: Vec::new(), lines: LineCounter::default(), ascii_line: 1, ascii_column: 1, base_uri: options.base_uri.clone() };
        if head.len() >= 4 && ((at(0) == 0 && at(1) == 0 && at(2) == 0xFE && at(3) == 0xFF) || (at(0) == 0xFF && at(1) == 0xFE && at(2) == 0 && at(3) == 0)) {
            return None;
        }
        if head.starts_with(b"\xEF\xBB\xBF") {
            if declared_encoding(&head[3..]).is_some_and(|d| !is_utf8_name(&d.to_ascii_lowercase())) {
                return None;
            }
            return Some((make(StreamEncoding::Utf8), 3));
        }
        let utf16 = |skip: usize, big_endian: bool| {
            // The declaration must not name another encoding (from_utf16): decode the head to see it.
            let body = &head[skip..head.len() - (head.len() - skip) % 2];
            let units = body.as_chunks::<2>().0.iter().map(|c| if big_endian { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) });
            let text: String = char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect();
            if declared_encoding(text.as_bytes()).is_some_and(|d| !is_utf16_name(&d.to_ascii_lowercase())) {
                return None;
            }
            Some((make(StreamEncoding::Utf16 { big_endian }), skip))
        };
        if head.len() >= 2 && at(0) == 0xFF && at(1) == 0xFE {
            return utf16(2, false);
        }
        if head.len() >= 2 && at(0) == 0xFE && at(1) == 0xFF {
            return utf16(2, true);
        }
        if head.len() >= 4 && at(0) == 0x3C && at(1) == 0 && at(2) == 0x3F && at(3) == 0 {
            return utf16(0, false);
        }
        if head.len() >= 4 && at(0) == 0 && at(1) == 0x3C && at(2) == 0 && at(3) == 0x3F {
            return utf16(0, true);
        }
        let Some(declared) = declared_encoding(head) else {
            return Some((make(StreamEncoding::Utf8), 0));
        };
        let name = declared.to_ascii_lowercase();
        if is_utf8_name(&name) {
            Some((make(StreamEncoding::Utf8), 0))
        } else if is_ascii_name(&name) {
            Some((make(StreamEncoding::Ascii), 0))
        } else if is_latin1_name(&name) {
            Some((make(StreamEncoding::Latin1), 0))
        } else {
            None
        }
    }

    fn error(&self, message: &str, line: u32, column: u32) -> XmlError {
        XmlError::new(ENC, message, self.base_uri.clone(), line, column)
    }

    /// The next piece of bytes decoded; `last` when no more follow. Once a piece reports bytes that are not UTF-8,
    /// nothing more is to be decoded.
    pub fn decode(&mut self, bytes: &[u8], last: bool) -> Result<DecodedPiece, XmlError> {
        let mut input = std::mem::take(&mut self.carry);
        input.extend_from_slice(bytes);
        let piece = match self.encoding {
            StreamEncoding::Utf8 => self.utf8(input, last),
            StreamEncoding::Ascii => {
                for &c in &input {
                    if c >= 0x80 {
                        return Err(self.error("a byte here is not US-ASCII", self.ascii_line, self.ascii_column));
                    }
                    if c == b'\n' {
                        self.ascii_line += 1;
                        self.ascii_column = 1;
                    } else {
                        self.ascii_column += 1;
                    }
                }
                self.utf8(input, last)
            }
            StreamEncoding::Latin1 => DecodedPiece { text: input.iter().map(|&b| char::from(b)).collect(), bad: None },
            StreamEncoding::Utf16 { big_endian } => self.utf16(&input, big_endian, last)?,
        };
        self.lines.feed(piece.text.as_bytes());
        Ok(piece)
    }

    fn utf8(&mut self, input: Vec<u8>, last: bool) -> DecodedPiece {
        match String::from_utf8(input) {
            Ok(text) => DecodedPiece { text, bad: None },
            Err(e) => {
                let error = e.utf8_error();
                let at = error.valid_up_to();
                let mut bytes = e.into_bytes();
                if error.error_len().is_none() && !last {
                    // A character cut by the end of the piece: kept for the next.
                    self.carry = bytes.split_off(at);
                    return DecodedPiece { text: String::from_utf8(bytes).unwrap_or_default(), bad: None };
                }
                bytes.truncate(at);
                let mut text = String::from_utf8(bytes).unwrap_or_default();
                let mut place = self.lines;
                place.feed(text.as_bytes());
                text.push('\u{FFFF}');
                DecodedPiece { text, bad: Some(self.error("the bytes here are not UTF-8", place.line, place.column)) }
            }
        }
    }

    fn utf16(&mut self, input: &[u8], big_endian: bool, last: bool) -> Result<DecodedPiece, XmlError> {
        let whole = input.len() - input.len() % 2;
        let mut units: Vec<u16> = input[..whole].as_chunks::<2>().0.iter().map(|c| if big_endian { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        let mut keep = input[whole..].to_vec();
        if !last && units.last().is_some_and(|u| (0xD800..=0xDBFF).contains(u)) {
            // A high surrogate whose low one is in the next piece.
            units.pop();
            keep.splice(0..0, input[whole - 2..whole].iter().copied());
        }
        if last && !keep.is_empty() {
            return Err(self.error("a UTF-16 document has an odd number of bytes", 1, 1));
        }
        self.carry = keep;
        let mut text = String::with_capacity(units.len() * 3 / 2);
        for unit in char::decode_utf16(units) {
            match unit {
                Ok(c) => text.push(c),
                Err(e) => {
                    let message = if (0xD800..=0xDBFF).contains(&e.unpaired_surrogate()) {
                        "a UTF-16 high surrogate is not followed by a low surrogate"
                    } else {
                        "a UTF-16 low surrogate stands alone"
                    };
                    return Err(self.error(message, 1, 1));
                }
            }
        }
        Ok(DecodedPiece { text, bad: None })
    }
}
