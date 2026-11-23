//! A sequence as one line of text, for tests and diagnostics.

use std::sync::Arc;

use super::context::{ARRAY_NAMESPACE, FN_NAMESPACE, MAP_NAMESPACE, MATH_NAMESPACE};
use crate::tree::{NodeKind, NodeRef};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use crate::xdm::types::{Type, XS_NAMESPACE};

/// prefix:local, or local when there is no prefix (a namespace node: its prefix).
fn name_text(node: &NodeRef) -> String {
    let prefix = node.prefix();
    if prefix.is_empty() { node.local_name().to_owned() } else { format!("{prefix}:{}", node.local_name()) }
}

fn describe_node(node: &NodeRef) -> String {
    match node.kind() {
        NodeKind::Document => "document".into(),
        NodeKind::Element => format!("element {}", name_text(node)),
        NodeKind::Attribute => format!("attribute {}=\"{}\"", name_text(node), node.string_value()),
        NodeKind::Text => format!("text \"{}\"", node.string_value()),
        NodeKind::Comment => format!("comment \"{}\"", node.string_value()),
        NodeKind::ProcessingInstruction => format!("processing-instruction {}", name_text(node)),
        NodeKind::Namespace => format!("namespace {}", name_text(node)),
    }
}

fn is_string_like(ty: Type) -> bool {
    ty.is_subtype_of(Type::String) || ty == Type::UntypedAtomic || ty == Type::AnyUri
}

fn describe_atomic(a: &Atomic) -> String {
    let ty = a.ty().local_name();
    if let (true, Some(s)) = (is_string_like(a.ty()), a.as_str()) {
        return format!("{ty} \"{s}\"");
    }
    if let Some(q) = a.as_qname() {
        let name = if q.prefix.is_empty() { q.local.clone() } else { format!("{}:{}", q.prefix, q.local) };
        return format!("{ty} {{{}}}{name}", q.uri);
    }
    format!("{ty} {}", a.canonical())
}

/// A function's name with the prefix its specification uses (fn, math, map, array, xs), Q{uri}local otherwise.
fn function_name_text(name: &QNameValue) -> String {
    let prefix = match name.uri.as_str() {
        FN_NAMESPACE => "fn",
        MATH_NAMESPACE => "math",
        MAP_NAMESPACE => "map",
        ARRAY_NAMESPACE => "array",
        XS_NAMESPACE => "xs",
        _ => return format!("Q{{{}}}{}", name.uri, name.local),
    };
    format!("{prefix}:{}", name.local)
}

/// Where the writing of one sequence, array or map has got to: the rest of it, and whether a separator comes before
/// the next part.
enum Frame<'a> {
    /// Items with ", " between them, then close: the sequence itself (close "") or a member of several items (")").
    Items { items: std::slice::Iter<'a, Item>, first: bool, close: &'static str },
    /// An array's members, then "]".
    Members { members: std::slice::Iter<'a, Arc<Sequence>>, first: bool },
    /// A map's entries, then "}".
    Entries { entries: std::slice::Iter<'a, Arc<(Atomic, Sequence)>>, first: bool },
}

/// What a frame gives next.
enum Next<'a> {
    Item(&'a Item),
    /// A member of an array or a value in a map: "()" when empty, one item as itself, more in parentheses.
    Member(&'a [Item]),
    End(&'static str),
}

/// An item written to out; an array or a map is begun, its frame pushed.
fn begin_item<'a>(item: &'a Item, out: &mut String, frames: &mut Vec<Frame<'a>>) {
    match item {
        Item::Node(node) => *out += &describe_node(node),
        Item::Atomic(a) => *out += &describe_atomic(a),
        Item::Array(array) => {
            out.push('[');
            frames.push(Frame::Members { members: array.members().iter(), first: true });
        }
        Item::Map(map) => {
            *out += "map {";
            frames.push(Frame::Entries { entries: map.shared_entries().iter(), first: true });
        }
        Item::Function(f) => match f.name() {
            Some(name) => *out += &format!("function {}#{}", function_name_text(name), f.arity()),
            None => *out += &format!("function (anonymous)#{}", f.arity()),
        },
    }
}

/// The items' descriptions appended to out, until out is past max_bytes. Arrays and maps nested in them are written
/// from a list of frames of our own, so values nested any number of levels deep are written without recursion.
fn write_items(sequence: &[Item], out: &mut String, max_bytes: usize) {
    let mut frames = vec![Frame::Items { items: sequence.iter(), first: true, close: "" }];
    while let Some(top) = frames.last_mut() {
        if out.len() > max_bytes {
            return;
        }
        let next = match top {
            Frame::Items { items, first, close } => match items.next() {
                Some(item) => {
                    if !std::mem::take(first) {
                        *out += ", ";
                    }
                    Next::Item(item)
                }
                None => Next::End(close),
            },
            Frame::Members { members, first } => match members.next() {
                Some(member) => {
                    if !std::mem::take(first) {
                        *out += ", ";
                    }
                    Next::Member(member)
                }
                None => Next::End("]"),
            },
            Frame::Entries { entries, first } => match entries.next() {
                Some(entry) => {
                    if !std::mem::take(first) {
                        *out += ", ";
                    }
                    *out += &describe_atomic(&entry.0);
                    *out += ": ";
                    Next::Member(&entry.1)
                }
                None => Next::End("}"),
            },
        };
        match next {
            Next::End(close) => {
                *out += close;
                frames.pop();
            }
            Next::Item(item) => begin_item(item, out, &mut frames),
            Next::Member(member) => match member {
                [] => *out += "()",
                [item] => begin_item(item, out, &mut frames),
                items => {
                    out.push('(');
                    frames.push(Frame::Items { items: items.iter(), first: true, close: ")" });
                }
            },
        }
    }
}

/// The items separated by ", ", "()" for none. An atomic value is "<type> <value>": the type's local name, the value
/// in its canonical form, in double quotes for strings, untyped atomic values and URIs ("string \"a\""), as
/// {uri}prefix:local for QNames ("QName {urn:p}p:a"). A node is "document", "element p:a", "attribute id=\"1\"",
/// "text \"x\"", "comment \"c\"", "processing-instruction t" or "namespace p". An array is "[integer 1, (integer 2,
/// integer 3), ()]", a map "map {string \"a\": integer 1}", a function "function fn:abs#1" or "function
/// (anonymous)#2". Past 300 characters the text is cut and ends in "...".
pub fn describe_sequence(sequence: &[Item]) -> String {
    describe_sequence_within(sequence, 300)
}

/// describe_sequence, cut past max_bytes (at a character's end).
pub fn describe_sequence_within(sequence: &[Item], max_bytes: usize) -> String {
    if sequence.is_empty() {
        return "()".into();
    }
    let mut out = String::new();
    write_items(sequence, &mut out, max_bytes);
    if out.len() > max_bytes {
        out.truncate(out.floor_char_boundary(max_bytes));
        out += "...";
    }
    out
}
