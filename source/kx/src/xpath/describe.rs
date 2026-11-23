//! A sequence as one line of text, for tests and diagnostics.

use super::context::{ARRAY_NAMESPACE, FN_NAMESPACE, MAP_NAMESPACE, MATH_NAMESPACE};
use crate::tree::{NodeKind, NodeRef};
use crate::xdm::item::{Atomic, Item, QNameValue};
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

/// A member of an array or a value in a map: "()" when empty, one item as itself, more in parentheses.
fn write_member(member: &[Item], out: &mut String, max_bytes: usize) {
    match member {
        [] => *out += "()",
        [item] => write_item(item, out, max_bytes),
        items => {
            out.push('(');
            write_items(items, out, max_bytes);
            out.push(')');
        }
    }
}

fn write_items(items: &[Item], out: &mut String, max_bytes: usize) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            *out += ", ";
        }
        write_item(item, out, max_bytes);
        if out.len() > max_bytes {
            return;
        }
    }
}

/// An item's description appended to out. A nested array or map is entered only while out is within max_bytes,
/// and each level adds at least a character, so this goes no deeper than max_bytes levels.
fn write_item(item: &Item, out: &mut String, max_bytes: usize) {
    if out.len() > max_bytes {
        return;
    }
    match item {
        Item::Node(node) => *out += &describe_node(node),
        Item::Atomic(a) => *out += &describe_atomic(a),
        Item::Array(array) => {
            out.push('[');
            for (i, member) in array.members().iter().enumerate() {
                if i > 0 {
                    *out += ", ";
                }
                write_member(member, out, max_bytes);
                if out.len() > max_bytes {
                    return;
                }
            }
            out.push(']');
        }
        Item::Map(map) => {
            *out += "map {";
            for (i, (key, value)) in map.entries().enumerate() {
                if i > 0 {
                    *out += ", ";
                }
                *out += &describe_atomic(key);
                *out += ": ";
                write_member(value, out, max_bytes);
                if out.len() > max_bytes {
                    return;
                }
            }
            out.push('}');
        }
        Item::Function(f) => match f.name() {
            Some(name) => *out += &format!("function {}#{}", function_name_text(name), f.arity()),
            None => *out += &format!("function (anonymous)#{}", f.arity()),
        },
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
