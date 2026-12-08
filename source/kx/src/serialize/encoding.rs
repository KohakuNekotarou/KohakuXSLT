//! The encodings the serializer writes for (Serialization 3.1 section 5.1.3): which characters each represents, so
//! that the others are written as character references (or are an error where references are not allowed).

use crate::core::error::XPathError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// UTF-8, UTF-16, UTF-32: every character.
    Unicode,
    /// ISO-8859-1: up to U+00FF.
    Latin1,
    /// US-ASCII: up to U+007F.
    Ascii,
}

impl Encoding {
    /// The encoding of that name (case-insensitive); SESU0007 for one this serializer does not support.
    pub fn from_name(name: &str) -> Result<Encoding, XPathError> {
        Ok(match name.to_ascii_lowercase().as_str() {
            "utf-8" | "utf8" | "utf-16" | "utf16" | "utf-16le" | "utf-16be" | "utf-32" | "utf32" | "utf-32le" | "utf-32be" => Encoding::Unicode,
            "iso-8859-1" | "iso_8859-1" | "latin1" | "l1" => Encoding::Latin1,
            "us-ascii" | "ascii" => Encoding::Ascii,
            _ => return Err(XPathError::new("SESU0007", format!("the encoding {name} is not supported (UTF-8, UTF-16, UTF-32, ISO-8859-1 and US-ASCII are)"))),
        })
    }

    /// Whether c can be written as itself in this encoding.
    pub fn represents(self, c: char) -> bool {
        match self {
            Encoding::Unicode => true,
            Encoding::Latin1 => (c as u32) <= 0xFF,
            Encoding::Ascii => c.is_ascii(),
        }
    }
}

/// text in the encoding of that name (case-insensitive): UTF-8 as it is; UTF-16 and UTF-32 big-endian unless the name
/// says LE; ISO-8859-1 and US-ASCII a byte a character - the serializer has written the characters they do not
/// represent as character references, and one left (where a reference is not allowed) is SERE0008. SESU0007 for an
/// encoding this serializer does not support.
pub fn encode(name: &str, text: &str) -> Result<Vec<u8>, XPathError> {
    encoded(name, text).map(std::borrow::Cow::into_owned)
}

/// encode, without a copy where the encoding is the text's own (UTF-8).
pub fn encoded<'a>(name: &str, text: &'a str) -> Result<std::borrow::Cow<'a, [u8]>, XPathError> {
    let encoding = Encoding::from_name(name)?;
    Ok(std::borrow::Cow::Owned(match (encoding, name.to_ascii_lowercase().as_str()) {
        (Encoding::Unicode, "utf-16" | "utf16" | "utf-16be") => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        (Encoding::Unicode, "utf-16le") => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        (Encoding::Unicode, "utf-32" | "utf32" | "utf-32be") => text.chars().flat_map(|c| u32::from(c).to_be_bytes()).collect(),
        (Encoding::Unicode, "utf-32le") => text.chars().flat_map(|c| u32::from(c).to_le_bytes()).collect(),
        (Encoding::Unicode, _) => return Ok(std::borrow::Cow::Borrowed(text.as_bytes())),
        (single, _) => text
            .chars()
            .map(|c| match u8::try_from(u32::from(c)) {
                Ok(byte) if single.represents(c) => Ok(byte),
                _ => Err(XPathError::new("SERE0008", format!("the character U+{:04X} cannot be written in {name}", u32::from(c)))),
            })
            .collect::<Result<_, _>>()?,
    }))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::{encode, encoded};

    #[test]
    fn utf8_is_not_copied() {
        let text = "a\u{65E5}";
        for name in ["UTF-8", "utf-8", "utf8"] {
            assert!(matches!(encoded(name, text), Ok(Cow::Borrowed(bytes)) if bytes == text.as_bytes()), "{name}");
        }
        assert!(matches!(encoded("UTF-16", text), Ok(Cow::Owned(bytes)) if bytes == [0, b'a', 0x65, 0xE5]));
        assert_eq!(encode("utf-16le", text).expect("it is Unicode"), [b'a', 0, 0xE5, 0x65]);
        assert_eq!(encoded("US-ASCII", text).expect_err("it is not ASCII").code, "SERE0008");
        assert_eq!(encoded("Shift_JIS", text).expect_err("it is not supported").code, "SESU0007");
    }
}
