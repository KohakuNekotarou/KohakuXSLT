//! A sequence as one line of text, for tests and diagnostics.

use crate::tree::{NodeKind, NodeRef};
use crate::xdm::item::{Atomic, Item};
use crate::xdm::types::Type;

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

fn describe_item(item: &Item) -> String {
    match item {
        Item::Node(node) => describe_node(node),
        Item::Atomic(a) => describe_atomic(a),
    }
}

/// The items separated by ", ", "()" for none. An atomic value is "<type> <value>": the type's local name, the value
/// in its canonical form, in double quotes for strings, untyped atomic values and URIs ("string \"a\""), as
/// {uri}prefix:local for QNames ("QName {urn:p}p:a"). A node is "document", "element p:a", "attribute id=\"1\"",
/// "text \"x\"", "comment \"c\"", "processing-instruction t" or "namespace p". Past 300 characters the text is cut
/// and ends in "...".
pub fn describe_sequence(sequence: &[Item]) -> String {
    describe_sequence_within(sequence, 300)
}

/// describe_sequence, cut past max_bytes (at a character's end).
pub fn describe_sequence_within(sequence: &[Item], max_bytes: usize) -> String {
    if sequence.is_empty() {
        return "()".into();
    }
    let mut out = String::new();
    for item in sequence {
        if !out.is_empty() {
            out += ", ";
        }
        out += &describe_item(item);
        if out.len() > max_bytes {
            break;
        }
    }
    if out.len() > max_bytes {
        out.truncate(out.floor_char_boundary(max_bytes));
        out += "...";
    }
    out
}
