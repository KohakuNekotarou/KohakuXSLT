//! The text output method (Serialization 3.1 section 8): the string value of the normalized document, without
//! escaping; character maps applied; SERE0008 for a character the encoding cannot represent.

use std::collections::HashMap;

use super::encoding::Encoding;
use super::normalize::Normal;
use super::params::SerializationParams;
use crate::core::error::XPathError;
use crate::tree::NodeKind;

fn push(out: &mut String, text: &str, maps: &HashMap<char, String>, encoding: Encoding) -> Result<(), XPathError> {
    for c in text.chars() {
        let mapped = maps.get(&c);
        let written: &str = match mapped {
            Some(r) => r,
            None => {
                if !encoding.represents(c) {
                    return Err(XPathError::new("SERE0008", format!("U+{:04X} cannot be represented in the encoding (the text method writes no references)", c as u32)));
                }
                out.push(c);
                continue;
            }
        };
        if let Some(bad) = written.chars().find(|&r| !encoding.represents(r)) {
            return Err(XPathError::new("SERE0008", format!("the character map writes U+{:04X}, which the encoding cannot represent", bad as u32)));
        }
        out.push_str(written);
    }
    Ok(())
}

pub fn write_text(items: &[Normal], params: &SerializationParams, encoding: Encoding, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<String, XPathError> {
    let maps: HashMap<char, String> = params.use_character_maps.iter().cloned().collect();
    let mut out = String::new();
    for item in items {
        tick()?;
        match item {
            Normal::Text(text) => push(&mut out, text, &maps, encoding)?,
            Normal::Node(node) if node.kind() == NodeKind::Element => push(&mut out, &node.string_value(), &maps, encoding)?,
            Normal::Node(_) => {} // comments and processing instructions have no part in the string value
        }
    }
    Ok(out)
}
