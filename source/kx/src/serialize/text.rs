//! The text output method (Serialization 3.1 section 8): the string value of the normalized document, without
//! escaping; character maps applied, the other characters in the normalization form asked for (fully-normalized is
//! NFC here: the text method writes no markup whose starts it could constrain); SERE0008 for a character the
//! encoding cannot represent.

use std::collections::HashMap;

use super::Written;
use super::chars::{Piece, expand};
use super::encoding::Encoding;
use super::normalize::Normal;
use super::params::SerializationParams;
use crate::core::error::XPathError;
use crate::core::meter::Meter;
use crate::tree::NodeKind;
use crate::unicode::Form;

pub(crate) fn push(out: &mut String, text: &str, maps: &HashMap<char, String>, form: Option<Form>, encoding: Encoding, written: &mut Written) -> Result<(), XPathError> {
    for piece in expand(text, maps, true, form) {
        written.count(out)?;
        match piece {
            Piece::Mapped(written) => {
                if let Some(bad) = written.chars().find(|&r| !encoding.represents(r)) {
                    return Err(XPathError::new("SERE0008", format!("the character map writes U+{:04X}, which the encoding cannot represent", bad as u32)));
                }
                out.push_str(written);
            }
            Piece::Text(run) => {
                if let Some(c) = run.chars().find(|&c| !encoding.represents(c)) {
                    return Err(XPathError::new("SERE0008", format!("U+{:04X} cannot be represented in the encoding (the text method writes no references)", c as u32)));
                }
                out.push_str(&run);
            }
        }
    }
    Ok(())
}

pub fn write_text(items: &[Normal], params: &SerializationParams, encoding: Encoding, tick: &mut dyn FnMut() -> Result<(), XPathError>, meter: &Meter) -> Result<String, XPathError> {
    let mut written = Written::new(meter);
    let maps: HashMap<char, String> = params.use_character_maps.iter().cloned().collect();
    let form = params.normalization();
    let mut out = String::new();
    for item in items {
        tick()?;
        match item {
            // The text method escapes nothing: output escaping disabled changes nothing (XSLT 3.0 section 26.2).
            Normal::Text(text) | Normal::Unescaped(text) => push(&mut out, text, &maps, form, encoding, &mut written)?,
            Normal::Node(node) if node.kind() == NodeKind::Element => push(&mut out, &node.string_value(), &maps, form, encoding, &mut written)?,
            Normal::Node(_) => {} // comments and processing instructions have no part in the string value
        }
    }
    written.count(&out)?;
    Ok(out)
}
