//! Turning a text resource's octets into a string, as fn:unparsed-text (F&O 3.1 section 14.6.5) and fn:json-doc
//! (17.5.2) do. UTF-8, UTF-16, UTF-32, ISO-8859-1 and US-ASCII are read here; other encodings through the host's
//! DecodeHook. A leading byte order mark is not part of the text.

use super::resources::TextResource;
use crate::core::xmlchars::XmlVersion;
use crate::json::is_xml_char;
use crate::xml::{DecodeHook, ParseOptions, decode_xml_bytes};

/// What reading a text resource raised: FOUT1170, FOUT1190 or FOUT1200, and why.
#[derive(Clone, Debug)]
pub struct TextError {
    pub code: &'static str,
    pub message: String,
}

fn error(code: &'static str, message: impl Into<String>) -> TextError {
    TextError { code, message: message.into() }
}

#[derive(Clone, Copy, PartialEq)]
enum Unicode {
    Utf8,
    Utf16Be,
    Utf16Le,
    Utf32Be,
    Utf32Le,
}

/// The encodings read here (builtin() gives them by name, case-insensitive); "utf-16" and "utf-32" go by their byte
/// order mark, big-endian without one.
enum Builtin {
    Unicode(Unicode),
    /// Either one of the byte orders, by the byte order mark.
    Utf16,
    Utf32,
    Latin1,
    Ascii,
}

fn builtin(name: &str) -> Option<Builtin> {
    Some(match name.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => Builtin::Unicode(Unicode::Utf8),
        "utf-16" | "utf16" => Builtin::Utf16,
        "utf-16be" => Builtin::Unicode(Unicode::Utf16Be),
        "utf-16le" => Builtin::Unicode(Unicode::Utf16Le),
        "utf-32" | "utf32" => Builtin::Utf32,
        "utf-32be" => Builtin::Unicode(Unicode::Utf32Be),
        "utf-32le" => Builtin::Unicode(Unicode::Utf32Le),
        "iso-8859-1" | "iso_8859-1" | "latin1" | "l1" => Builtin::Latin1,
        "us-ascii" | "ascii" => Builtin::Ascii,
        _ => return None,
    })
}

/// EncName (XML 1.0 production 81): [A-Za-z] ([A-Za-z0-9._] | '-')*.
pub(super) fn is_encoding_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Whether name is the name of an encoding that can be read: FOUT1190 when it is not.
pub fn check_encoding(name: &str, decoder: Option<&DecodeHook>) -> Result<(), TextError> {
    if !is_encoding_name(name) {
        return Err(error("FOUT1190", format!("\"{name}\" is not an encoding name")));
    }
    if builtin(name).is_some() || decoder.is_some_and(|d| d(name, &[]).is_some()) {
        return Ok(());
    }
    Err(error("FOUT1190", format!("the encoding {name} is not supported")))
}

/// The byte order mark bytes begins with, and its length.
fn byte_order_mark(bytes: &[u8]) -> Option<(Unicode, usize)> {
    match bytes {
        [0x00, 0x00, 0xFE, 0xFF, ..] => Some((Unicode::Utf32Be, 4)),
        [0xFF, 0xFE, 0x00, 0x00, ..] => Some((Unicode::Utf32Le, 4)),
        [0xEF, 0xBB, 0xBF, ..] => Some((Unicode::Utf8, 3)),
        [0xFE, 0xFF, ..] => Some((Unicode::Utf16Be, 2)),
        [0xFF, 0xFE, ..] => Some((Unicode::Utf16Le, 2)),
        _ => None,
    }
}

/// bytes in one of the Unicode encodings; why not, with the offset of the first octet that is not.
fn decode_unicode(bytes: &[u8], encoding: Unicode) -> Result<String, String> {
    match encoding {
        Unicode::Utf8 => std::str::from_utf8(bytes).map(str::to_owned).map_err(|e| format!("octet {} is not UTF-8", e.valid_up_to())),
        Unicode::Utf16Be | Unicode::Utf16Le => {
            let (units, rest) = bytes.as_chunks::<2>();
            if !rest.is_empty() {
                return Err(format!("{} octets are not a whole number of UTF-16 code units", bytes.len()));
            }
            let big = encoding == Unicode::Utf16Be;
            let units = units.iter().map(|u| if big { u16::from_be_bytes(*u) } else { u16::from_le_bytes(*u) });
            let mut out = String::with_capacity(bytes.len() / 2);
            for (i, c) in char::decode_utf16(units).enumerate() {
                out.push(c.map_err(|_| format!("code unit {i} is half a surrogate pair"))?);
            }
            Ok(out)
        }
        Unicode::Utf32Be | Unicode::Utf32Le => {
            let (units, rest) = bytes.as_chunks::<4>();
            if !rest.is_empty() {
                return Err(format!("{} octets are not a whole number of UTF-32 code units", bytes.len()));
            }
            let big = encoding == Unicode::Utf32Be;
            let mut out = String::with_capacity(bytes.len() / 4);
            for (i, u) in units.iter().enumerate() {
                let value = if big { u32::from_be_bytes(*u) } else { u32::from_le_bytes(*u) };
                out.push(char::from_u32(value).ok_or_else(|| format!("code unit {i} ({value:X}) is not a character"))?);
            }
            Ok(out)
        }
    }
}

/// bytes in the encoding name names (its byte order mark, when it has one, skipped); FOUT1190 when they are not.
pub(crate) fn decode_named(bytes: &[u8], name: &str, decoder: Option<&DecodeHook>) -> Result<String, TextError> {
    let failed = |why: String| error("FOUT1190", format!("the resource is not in {name}: {why}"));
    let mark = byte_order_mark(bytes);
    let unicode = |encoding: Unicode| {
        let skip = match mark {
            Some((m, length)) if m == encoding => length,
            _ => 0,
        };
        decode_unicode(&bytes[skip..], encoding).map_err(failed)
    };
    match builtin(name) {
        Some(Builtin::Unicode(encoding)) => unicode(encoding),
        Some(Builtin::Utf16) => unicode(match mark {
            Some((Unicode::Utf16Le, _)) => Unicode::Utf16Le,
            _ => Unicode::Utf16Be,
        }),
        Some(Builtin::Utf32) => unicode(match mark {
            Some((Unicode::Utf32Le, _)) => Unicode::Utf32Le,
            _ => Unicode::Utf32Be,
        }),
        Some(Builtin::Latin1) => Ok(bytes.iter().map(|&b| char::from(b)).collect()),
        Some(Builtin::Ascii) => match bytes.iter().position(|b| !b.is_ascii()) {
            Some(i) => Err(failed(format!("octet {i} is not ASCII"))),
            None => Ok(bytes.iter().map(|&b| char::from(b)).collect()),
        },
        None => {
            check_encoding(name, decoder)?;
            match decoder.and_then(|d| d(name, bytes)) {
                Some(text) => Ok(text.strip_prefix('\u{FEFF}').map(str::to_owned).unwrap_or(text)),
                None => Err(failed("it cannot be decoded".into())),
            }
        }
    }
}

/// Whether media_type (its parameters aside) is XML's: text/xml, application/xml, text/*+xml, application/*+xml.
fn is_xml_media_type(media_type: &str) -> bool {
    let t = media_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(t.as_str(), "text/xml" | "application/xml") || ((t.starts_with("text/") || t.starts_with("application/")) && t.ends_with("+xml"))
}

/// FOUT1190 for the first character of text that the version of XML does not allow.
fn check_xml_characters(text: &str, version: XmlVersion) -> Result<(), TextError> {
    match text.chars().enumerate().find(|(_, c)| !version.permits(*c)) {
        Some((i, c)) => Err(error("FOUT1190", format!("character {} (U+{:04X}) is not an XML character", i + 1, c as u32))),
        None => Ok(()),
    }
}

/// The string fn:unparsed-text makes of resource (14.6.5): in the encoding external information gives; by XML's
/// rules for an XML media type; in $encoding; by its byte order mark; or else UTF-8 (FOUT1200 when it is not).
/// $encoding, when given, must name an encoding that can be read, whether it is used or not. FOUT1190 for a character
/// that is none of version's.
pub fn decode_text(resource: &TextResource, encoding: Option<&str>, decoder: Option<&DecodeHook>, version: XmlVersion) -> Result<String, TextError> {
    if let Some(name) = encoding {
        check_encoding(name, decoder)?;
    }
    let bytes = resource.bytes.as_slice();
    let text = if let Some(name) = resource.encoding.as_deref().filter(|n| !n.is_empty()) {
        decode_named(bytes, name, decoder)?
    } else if resource.media_type.as_deref().is_some_and(is_xml_media_type) {
        let options = ParseOptions { decoder: decoder.cloned(), ..ParseOptions::default() };
        let text = decode_xml_bytes(bytes, &options).map_err(|e| error("FOUT1190", e.describe()))?;
        text.strip_prefix('\u{FEFF}').map(str::to_owned).unwrap_or(text)
    } else if let Some(name) = encoding {
        decode_named(bytes, name, decoder)?
    } else if let Some((mark, _)) = byte_order_mark(bytes).filter(|(m, _)| matches!(m, Unicode::Utf8 | Unicode::Utf16Be | Unicode::Utf16Le)) {
        decode_named(bytes, if mark == Unicode::Utf8 { "utf-8" } else { "utf-16" }, decoder)?
    } else {
        decode_unicode(bytes, Unicode::Utf8).map_err(|why| error("FOUT1200", format!("no encoding is given, and the resource is not UTF-8: {why}")))?
    };
    check_xml_characters(&text, version)?;
    Ok(text)
}

/// The JSON text fn:json-doc makes of resource (17.5.2): in the encoding external information gives, or else
/// UTF-8, UTF-16 or UTF-32 as its first octets tell (RFC 4627 section 3); each character XML does not allow written
/// as a JSON backslash-u escape, for parse-json's fallback to see.
pub fn decode_json(resource: &TextResource, decoder: Option<&DecodeHook>) -> Result<String, TextError> {
    let bytes = resource.bytes.as_slice();
    let text = if let Some(name) = resource.encoding.as_deref().filter(|n| !n.is_empty()) {
        decode_named(bytes, name, decoder)?
    } else {
        let (encoding, skip) = byte_order_mark(bytes).unwrap_or(match bytes {
            [0, 0, 0, _, ..] => (Unicode::Utf32Be, 0),
            [_, 0, 0, 0, ..] => (Unicode::Utf32Le, 0),
            [0, _, ..] => (Unicode::Utf16Be, 0),
            [_, 0, ..] => (Unicode::Utf16Le, 0),
            _ => (Unicode::Utf8, 0),
        });
        let code = if encoding == Unicode::Utf8 && skip == 0 { "FOUT1200" } else { "FOUT1190" };
        decode_unicode(&bytes[skip..], encoding).map_err(|why| error(code, format!("the JSON resource cannot be decoded: {why}")))?
    };
    if text.chars().all(|c| is_xml_char(u32::from(c))) {
        return Ok(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        if is_xml_char(u32::from(c)) {
            out.push(c);
        } else {
            out.push_str(&format!("\\u{:04X}", c as u32));
        }
    }
    Ok(out)
}
