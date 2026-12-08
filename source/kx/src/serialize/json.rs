//! The JSON output method (Serialization 3.1 section 9): maps as objects (their keys' string values; SERE0022 for
//! two the same unless allow-duplicate-names), arrays as arrays, numbers (SERE0020 for INF and NaN), booleans, other
//! atomic values as strings, () as null, nodes as the string their json-node-output-method writes; SERE0023 for a
//! sequence of more than one item, SERE0021 for a function. Nested maps and arrays are written from a stack of
//! frames, never recursively; indent puts each member on a line of its own, two spaces a level (at most 32).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::chars::{Piece, expand};
use super::Written;
use super::encoding::Encoding;
use super::markup::MAX_INDENT_LEVELS;
use super::params::SerializationParams;
use crate::core::error::XPathError;
use crate::core::meter::Meter;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

enum Frame<'a> {
    Array { members: std::slice::Iter<'a, Arc<Sequence>>, count: usize },
    Map { entries: std::vec::IntoIter<(&'a Atomic, &'a Sequence)>, count: usize, seen: HashSet<String> },
}

/// What the top frame gives next.
enum Step<'a> {
    Value { value: &'a [Item], first: bool, key: Option<String> },
    Close { array: bool, empty: bool },
}

struct Writer<'p> {
    out: String,
    params: &'p SerializationParams,
    encoding: Encoding,
    maps: HashMap<char, String>,
    written: Written,
}

fn is_number(ty: Type) -> bool {
    matches!(ty.primitive(), Type::Decimal | Type::Double | Type::Float)
}

impl Writer<'_> {
    fn newline(&mut self, depth: usize) {
        if self.params.indent {
            self.out.push('\n');
            for _ in 0..depth.min(MAX_INDENT_LEVELS) {
                self.out.push_str("  ");
            }
        }
    }

    /// text as a JSON string (the definition of section 9): mapped characters as their replacements, the others in
    /// the normalization form asked for (section 9.1.9; fully-normalized is NFC) and escaped - the quotation mark,
    /// the reverse solidus, the solidus, \b \f \n \r \t, the other control characters and characters the encoding
    /// cannot represent as \uHHHH (a surrogate pair beyond the BMP).
    fn string(&mut self, text: &str) -> Result<(), XPathError> {
        self.out.push('"');
        let maps = std::mem::take(&mut self.maps);
        let written = self.pieces(text, &maps);
        self.maps = maps;
        written?;
        self.out.push('"');
        Ok(())
    }

    fn pieces(&mut self, text: &str, maps: &HashMap<char, String>) -> Result<(), XPathError> {
        for piece in expand(text, maps, true, self.params.normalization()) {
            match piece {
                Piece::Mapped(replacement) => {
                    if let Some(bad) = replacement.chars().find(|&r| !self.encoding.represents(r)) {
                        return Err(XPathError::new("SERE0008", format!("the character map writes U+{:04X}, which the encoding cannot represent", bad as u32)));
                    }
                    self.out.push_str(replacement);
                    self.written.count(&self.out)?;
                }
                Piece::Text(run) => self.escape(&run),
            }
        }
        Ok(())
    }

    fn escape(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '"' => self.out.push_str("\\\""),
                '\\' => self.out.push_str("\\\\"),
                '/' => self.out.push_str("\\/"),
                '\u{8}' => self.out.push_str("\\b"),
                '\u{C}' => self.out.push_str("\\f"),
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\t' => self.out.push_str("\\t"),
                c if matches!(c as u32, 0x1..=0x1F | 0x7F..=0x9F) || !self.encoding.represents(c) => {
                    let mut units = [0u16; 2];
                    for unit in c.encode_utf16(&mut units) {
                        self.out.push_str(&format!("\\u{:04X}", unit));
                    }
                }
                c => self.out.push(c),
            }
        }
    }

    /// A value: written when it is not a map or an array, else its opening written and its frame pushed.
    fn start<'a>(&mut self, value: &'a [Item], stack: &mut Vec<Frame<'a>>, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<(), XPathError> {
        let item = match value {
            [] => {
                self.out.push_str("null");
                return Ok(());
            }
            [item] => item,
            _ => return Err(XPathError::new("SERE0023", format!("a sequence of {} items cannot be serialized as JSON", value.len()))),
        };
        match item {
            Item::Atomic(a) => {
                let ty = a.ty();
                if ty.primitive() == Type::Boolean {
                    self.out.push_str(if a.as_bool() == Some(true) { "true" } else { "false" });
                } else if is_number(ty) {
                    let lexical = a.canonical();
                    if lexical.contains("INF") || lexical.contains("NaN") {
                        return Err(XPathError::new("SERE0020", format!("{lexical} cannot be written as a JSON number")));
                    }
                    self.out.push_str(&lexical);
                } else {
                    self.string(&a.canonical())?;
                }
            }
            Item::Node(_) => {
                let params = SerializationParams { method: self.params.json_node_output_method, omit_xml_declaration: true, ..SerializationParams::default() };
                let text = super::serialize_metered(std::slice::from_ref(item), &params, tick, self.written.meter())?;
                self.string(&text)?;
            }
            Item::Array(array) => {
                self.out.push('[');
                stack.push(Frame::Array { members: array.members().iter(), count: 0 });
            }
            Item::Map(map) => {
                self.out.push('{');
                stack.push(Frame::Map { entries: map.entries().collect::<Vec<_>>().into_iter(), count: 0, seen: HashSet::new() });
            }
            Item::Function(_) => return Err(XPathError::new("SERE0021", "a function cannot be serialized as JSON")),
        }
        Ok(())
    }
}

pub fn write_json(items: &[Item], params: &SerializationParams, encoding: Encoding, tick: &mut dyn FnMut() -> Result<(), XPathError>, meter: &Meter) -> Result<String, XPathError> {
    let mut w = Writer { out: String::new(), params, encoding, maps: params.use_character_maps.iter().cloned().collect(), written: Written::new(meter) };
    let mut stack: Vec<Frame<'_>> = Vec::new();
    w.start(items, &mut stack, tick)?;
    loop {
        tick()?;
        w.written.count(&w.out)?;
        let step = match stack.last_mut() {
            None => break,
            Some(Frame::Array { members, count }) => match members.next() {
                Some(member) => {
                    *count += 1;
                    Step::Value { value: member.as_slice(), first: *count == 1, key: None }
                }
                None => Step::Close { array: true, empty: *count == 0 },
            },
            Some(Frame::Map { entries, count, seen }) => match entries.next() {
                Some((key, value)) => {
                    let name = key.canonical();
                    if !params.allow_duplicate_names && !seen.insert(name.clone()) {
                        return Err(XPathError::new("SERE0022", format!("the map has two keys whose string value is \"{name}\"")));
                    }
                    *count += 1;
                    Step::Value { value: value.as_slice(), first: *count == 1, key: Some(name) }
                }
                None => Step::Close { array: false, empty: *count == 0 },
            },
        };
        match step {
            Step::Value { value, first, key } => {
                if !first {
                    w.out.push(',');
                }
                w.newline(stack.len());
                if let Some(name) = key {
                    w.string(&name)?;
                    w.out.push(':');
                    if params.indent {
                        w.out.push(' ');
                    }
                }
                w.start(value, &mut stack, tick)?;
            }
            Step::Close { array, empty } => {
                stack.pop();
                if !empty {
                    w.newline(stack.len());
                }
                w.out.push(if array { ']' } else { '}' });
            }
        }
    }
    Ok(w.out)
}
