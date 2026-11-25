//! Sequence normalization (Serialization 3.1 section 2), for the xml, xhtml, html and text output methods: the
//! sequence made the children of one document node - arrays flattened, atomic values as strings (joined by a space,
//! or with the item-separator between all items), documents replaced by their children, adjacent text joined and
//! empty text dropped. Nothing is copied: the result names the nodes it holds.

use std::sync::Arc;

use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::item::{Item, Sequence, string_value};

/// A child of the normalized document: text (joined from strings and text nodes), or an element, comment or
/// processing instruction.
#[derive(Clone, Debug)]
pub enum Normal {
    Text(String),
    Node(NodeRef),
}

enum Frame<'a> {
    Items(std::slice::Iter<'a, Item>),
    Members(std::slice::Iter<'a, Arc<Sequence>>),
}

/// The items with every array replaced by its members, flattened in turn (array:flatten), in order; never
/// recursive.
fn flattened<'a>(items: &'a [Item], tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<Vec<&'a Item>, XPathError> {
    let mut out = Vec::with_capacity(items.len());
    let mut stack = vec![Frame::Items(items.iter())];
    while let Some(frame) = stack.last_mut() {
        tick()?;
        match frame {
            Frame::Items(it) => match it.next() {
                Some(Item::Array(array)) => stack.push(Frame::Members(array.members().iter())),
                Some(item) => out.push(item),
                None => {
                    stack.pop();
                }
            },
            Frame::Members(it) => match it.next() {
                Some(member) => stack.push(Frame::Items(member.iter())),
                None => {
                    stack.pop();
                }
            },
        }
    }
    Ok(out)
}

fn push_text(out: &mut Vec<Normal>, text: &str) {
    match out.last_mut() {
        Some(Normal::Text(t)) => t.push_str(text),
        _ => out.push(Normal::Text(text.to_owned())),
    }
}

fn cannot(what: &str) -> XPathError {
    XPathError::new("SENR0001", format!("{what} cannot be serialized by this output method"))
}

/// The normalized sequence: the document node's children. SENR0001 for an attribute, a namespace node, a map or
/// another function.
pub fn normalize(items: &[Item], separator: Option<&str>, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<Vec<Normal>, XPathError> {
    let mut out = Vec::new();
    let mut after_string = false;
    for (i, item) in flattened(items, tick)?.into_iter().enumerate() {
        tick()?;
        if let Some(sep) = separator
            && i > 0
        {
            push_text(&mut out, sep);
        }
        match item {
            Item::Atomic(_) => {
                if separator.is_none() && after_string {
                    push_text(&mut out, " ");
                }
                push_text(&mut out, &string_value(item)?);
                after_string = true;
                continue;
            }
            Item::Node(n) => match n.kind() {
                NodeKind::Document => {
                    let doc = &n.doc;
                    let mut c = doc.first_child_of(n.index);
                    while c != Document::NONE {
                        tick()?;
                        match doc.kind_of(c) {
                            NodeKind::Text => push_text(&mut out, doc.text_of(c)),
                            _ => out.push(Normal::Node(NodeRef::node(doc, c))),
                        }
                        c = doc.next_sibling_of(c);
                    }
                }
                NodeKind::Text => push_text(&mut out, n.doc.text_of(n.index)),
                NodeKind::Attribute => return Err(cannot("an attribute node")),
                NodeKind::Namespace => return Err(cannot("a namespace node")),
                _ => out.push(Normal::Node(n.clone())),
            },
            Item::Map(_) => return Err(cannot("a map")),
            Item::Function(_) => return Err(cannot("a function")),
            Item::Array(_) => return Err(cannot("an array")), // flattened() leaves none
        }
        after_string = false;
    }
    out.retain(|n| !matches!(n, Normal::Text(t) if t.is_empty()));
    Ok(out)
}
