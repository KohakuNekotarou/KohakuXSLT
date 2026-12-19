//! The adaptive output method (Serialization 3.1 section 10): each item written in a form a person reads, the
//! item-separator (a newline by default) between them. Nodes are written by the xml method (the parameters passed
//! down), attributes as name="value", namespace nodes as xmlns:p="uri"; atomic values as true(), "string",
//! numbers, Q{uri}local or xs:TYPE("value"); arrays as [a,(b,c)], maps as map{k:v}, functions as name#arity. Nested
//! arrays and maps are written from a stack of frames, never recursively.

use std::collections::HashMap;
use std::sync::Arc;

use super::Written;
use super::encoding::Encoding;
use super::params::{Method, SerializationParams};
use crate::core::error::XPathError;
use crate::core::meter::Meter;
use crate::format::number::{DecimalFormat, Numeric, format_number, parse_number_picture};
use crate::tree::NodeKind;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

enum Frame<'a> {
    /// A member's items in parentheses (a member that is not one item).
    Seq { items: std::slice::Iter<'a, Item>, count: usize },
    Array { members: std::slice::Iter<'a, Arc<Sequence>>, count: usize },
    Map { entries: std::vec::IntoIter<(&'a Atomic, &'a Sequence)>, count: usize },
}

enum Step<'a> {
    Item(&'a Item),
    /// A member or a map value: one item as it is, others in parentheses.
    Member(&'a [Item]),
    Key(&'a Atomic, &'a [Item]),
    Close(char),
}

struct Writer<'p> {
    out: String,
    params: &'p SerializationParams,
    encoding: Encoding,
    maps: HashMap<char, String>,
    written: Written,
}

/// The conventional prefixes adaptive writes function names with.
fn conventional_prefix(uri: &str) -> Option<&'static str> {
    Some(match uri {
        "http://www.w3.org/2005/xpath-functions" => "fn",
        "http://www.w3.org/2005/xpath-functions/math" => "math",
        "http://www.w3.org/2005/xpath-functions/map" => "map",
        "http://www.w3.org/2005/xpath-functions/array" => "array",
        "http://www.w3.org/2001/XMLSchema" => "xs",
        _ => return None,
    })
}

fn escape_attribute(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
    out
}

impl Writer<'_> {
    /// text as the text method writes it: mapped characters as their replacements; a character the encoding cannot
    /// represent as a character reference (adaptive allows them, and has no error of its own).
    fn text(&mut self, text: &str) -> Result<(), XPathError> {
        for c in text.chars() {
            if let Some(replacement) = self.maps.get(&c) {
                self.out.push_str(replacement);
                self.written.count(&self.out)?;
            } else if self.encoding.represents(c) {
                self.out.push(c);
            } else {
                self.out.push_str(&format!("&#x{:X};", c as u32));
            }
        }
        Ok(())
    }

    fn atomic(&mut self, a: &Atomic) -> Result<(), XPathError> {
        let ty = a.ty();
        match ty.primitive() {
            Type::Boolean => self.out.push_str(if a.as_bool() == Some(true) { "true()" } else { "false()" }),
            Type::String | Type::UntypedAtomic | Type::AnyUri => {
                let quoted = format!("\"{}\"", a.canonical().replace('"', "\"\""));
                self.text(&quoted)?;
            }
            Type::Decimal => self.out.push_str(&a.canonical()),
            Type::Double => {
                let format = DecimalFormat { infinity: "INF".into(), nan: "NaN".into(), ..DecimalFormat::default() };
                let picture = parse_number_picture("0.0##########################e0", &format).map_err(|_| XPathError::new("KXIN0001", "the adaptive method's picture"))?;
                let text = format_number(Numeric::Double(a.as_double().unwrap_or(f64::NAN)), &picture, &format);
                self.out.push_str(&text);
            }
            Type::QName | Type::Notation => match a.as_qname() {
                Some(q) => self.out.push_str(&format!("Q{{{}}}{}", q.uri, q.local)),
                None => self.out.push_str(&a.canonical()),
            },
            primitive => {
                let quoted = format!("xs:{}(\"{}\")", primitive.local_name(), a.canonical().replace('"', "\"\""));
                self.text(&quoted)?;
            }
        }
        Ok(())
    }

    /// An item: written when it is not an array or a map, else its opening written and its frame pushed.
    fn start<'a>(&mut self, item: &'a Item, stack: &mut Vec<Frame<'a>>, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<(), XPathError> {
        match item {
            Item::Atomic(a) => self.atomic(a)?,
            Item::Node(n) => match n.kind() {
                NodeKind::Attribute => {
                    let name = if n.prefix().is_empty() { n.local_name().to_owned() } else { format!("{}:{}", n.prefix(), n.local_name()) };
                    let value = escape_attribute(&n.string_value());
                    self.text(&format!("{name}=\"{value}\""))?;
                }
                NodeKind::Namespace => {
                    let prefix = n.local_name();
                    let name = if prefix.is_empty() { "xmlns".to_owned() } else { format!("xmlns:{prefix}") };
                    let value = escape_attribute(&n.string_value());
                    self.text(&format!("{name}=\"{value}\""))?;
                }
                // A comment or processing instruction on its own: what the encoding lacks becomes a character
                // reference, not SERE0008 (xslt30-test output-0707, result-document-1407: no errors).
                NodeKind::Comment => self.text(&format!("<!--{}-->", n.string_value()))?,
                NodeKind::ProcessingInstruction => {
                    let data = n.string_value();
                    let gap = if data.is_empty() { "" } else { " " };
                    self.text(&format!("<?{}{gap}{data}?>", n.local_name()))?;
                }
                _ => {
                    let params = SerializationParams { method: Method::Xml, item_separator: None, byte_order_mark: false, ..self.params.clone() };
                    let text = super::serialize_metered(std::slice::from_ref(item), &params, tick, self.written.meter())?;
                    self.out.push_str(&text);
                }
            },
            Item::Array(array) => {
                self.out.push('[');
                stack.push(Frame::Array { members: array.members().iter(), count: 0 });
            }
            Item::Map(map) => {
                self.out.push_str("map{");
                stack.push(Frame::Map { entries: map.entries().collect::<Vec<_>>().into_iter(), count: 0 });
            }
            Item::Function(f) => {
                let name = match f.name() {
                    Some(q) => match conventional_prefix(&q.uri) {
                        Some(prefix) => format!("{prefix}:{}", q.local),
                        None => format!("Q{{{}}}{}", q.uri, q.local),
                    },
                    None => "(anonymous-function)".to_owned(),
                };
                self.text(&format!("{name}#{}", f.arity()))?;
            }
        }
        Ok(())
    }

    /// A member or map value: one item as it is; otherwise "(" its items ")" (a frame).
    fn member<'a>(&mut self, items: &'a [Item], stack: &mut Vec<Frame<'a>>, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<(), XPathError> {
        match items {
            [item] => self.start(item, stack, tick),
            _ => {
                self.out.push('(');
                stack.push(Frame::Seq { items: items.iter(), count: 0 });
                Ok(())
            }
        }
    }

    /// One item of the sequence and all it holds.
    fn item(&mut self, item: &Item, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<(), XPathError> {
        let mut stack: Vec<Frame<'_>> = Vec::new();
        self.start(item, &mut stack, tick)?;
        loop {
            tick()?;
            self.written.count(&self.out)?;
            let step = match stack.last_mut() {
                None => return Ok(()),
                Some(Frame::Seq { items, count }) => match items.next() {
                    Some(i) => {
                        *count += 1;
                        if *count > 1 {
                            self.out.push(',');
                        }
                        Step::Item(i)
                    }
                    None => Step::Close(')'),
                },
                Some(Frame::Array { members, count }) => match members.next() {
                    Some(m) => {
                        *count += 1;
                        if *count > 1 {
                            self.out.push(',');
                        }
                        Step::Member(m.as_slice())
                    }
                    None => Step::Close(']'),
                },
                Some(Frame::Map { entries, count }) => match entries.next() {
                    Some((k, v)) => {
                        *count += 1;
                        if *count > 1 {
                            self.out.push(',');
                        }
                        Step::Key(k, v.as_slice())
                    }
                    None => Step::Close('}'),
                },
            };
            match step {
                Step::Item(i) => self.start(i, &mut stack, tick)?,
                Step::Member(m) => self.member(m, &mut stack, tick)?,
                Step::Key(k, v) => {
                    self.atomic(k)?;
                    self.out.push(':');
                    self.member(v, &mut stack, tick)?;
                }
                Step::Close(c) => {
                    stack.pop();
                    self.out.push(c);
                }
            }
        }
    }
}

pub fn write_adaptive(items: &[Item], params: &SerializationParams, encoding: Encoding, tick: &mut dyn FnMut() -> Result<(), XPathError>, meter: &Meter) -> Result<String, XPathError> {
    let separator = params.item_separator.clone().unwrap_or_else(|| "\n".to_owned());
    let mut w = Writer { out: String::new(), params, encoding, maps: params.use_character_maps.iter().cloned().collect(), written: Written::new(meter) };
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            w.text(&separator)?;
        }
        w.item(item, tick)?;
    }
    Ok(w.out)
}
