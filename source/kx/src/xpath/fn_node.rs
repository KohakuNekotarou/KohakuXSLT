//! The functions on nodes of F&O 3.1: fn:node-name and fn:nilled (sections 2.1, 2.2), fn:name, fn:local-name and
//! fn:namespace-uri (13.1-13.3), fn:lang (13.4), fn:root (13.5), fn:path (13.6), fn:has-children (13.7),
//! fn:innermost and fn:outermost (13.8, 13.9), fn:generate-id (14.5.4). Each form without its node argument takes
//! the context item: XPDY0002 when it is absent, XPTY0004 when it is not a node.

use super::context::FN_NAMESPACE;
use crate::xml::XML_NAMESPACE;
use super::expr_path::{into_document_order, is_ancestor, root_of};
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, string_of};
use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use crate::xdm::types::Type;

/// The context item, standing for the omitted argument of function.
pub(super) fn context_node(call: &CallContext<'_>, function: &str) -> Result<NodeRef, XPathError> {
    match call.focus.context_item()? {
        Item::Node(n) => Ok(n.clone()),
        Item::Atomic(a) => Err(XPathError::new("XPTY0004", format!("{function} needs a node as the context item, not an xs:{}", a.ty().local_name()))),
        Item::Map(_) | Item::Array(_) | Item::Function(_) => Err(XPathError::new("XPTY0004", format!("{function} needs a node as the context item, not a function"))),
    }
}

/// The node of an argument of type node()? (or node()).
pub(super) fn node_of(arg: &[Item]) -> Option<&NodeRef> {
    match arg.first() {
        Some(Item::Node(n)) => Some(n),
        _ => None,
    }
}

/// dm:node-name: an element's or attribute's name; a processing instruction's target and a namespace node's prefix,
/// in no namespace; none for the other kinds and for the node of the default namespace.
fn node_name(node: &NodeRef) -> Option<QNameValue> {
    match node.kind() {
        NodeKind::Element | NodeKind::Attribute => {
            Some(QNameValue { prefix: node.prefix().to_owned(), uri: node.namespace_uri().to_owned(), local: node.local_name().to_owned() })
        }
        NodeKind::ProcessingInstruction | NodeKind::Namespace => {
            let local = node.local_name();
            (!local.is_empty()).then(|| QNameValue { prefix: String::new(), uri: String::new(), local: local.to_owned() })
        }
        _ => None,
    }
}

fn node_name_value(node: Option<&NodeRef>) -> Sequence {
    node.and_then(node_name).map(|q| vec![Item::Atomic(Atomic::qname(q))]).unwrap_or_default()
}

/// fn:name: the name as written (prefix:local), "" for a node without one.
fn name_value(node: Option<&NodeRef>) -> Sequence {
    let text = match node.and_then(node_name) {
        Some(q) if !q.prefix.is_empty() => format!("{}:{}", q.prefix, q.local),
        Some(q) => q.local,
        None => String::new(),
    };
    string_of(text, Type::String)
}

fn local_name_value(node: Option<&NodeRef>) -> Sequence {
    string_of(node.and_then(node_name).map(|q| q.local).unwrap_or_default(), Type::String)
}

/// fn:namespace-uri: an element's or attribute's namespace, "" for any other node.
fn namespace_uri_value(node: Option<&NodeRef>) -> Sequence {
    let uri = match node {
        Some(n) if matches!(n.kind(), NodeKind::Element | NodeKind::Attribute) => n.namespace_uri().to_owned(),
        _ => String::new(),
    };
    string_of(uri, Type::AnyUri)
}

fn root_value(node: Option<&NodeRef>) -> Sequence {
    node.map(|n| vec![Item::Node(root_of(n))]).unwrap_or_default()
}

fn has_children_value(node: Option<&NodeRef>) -> Result<Sequence, XPathError> {
    Ok(boolean_value(match node {
        Some(n) if n.is_tree_node() => n.doc.has_children(n.index)?,
        _ => false,
    }))
}

/// fn:nilled: false for an element (there is no schema validation, so none is nilled), empty for any other node.
fn nilled_value(node: Option<&NodeRef>) -> Sequence {
    match node {
        Some(n) if n.kind() == NodeKind::Element => boolean_value(false),
        _ => Sequence::new(),
    }
}

/// $nodes except $nodes/ancestor::node(). In document order a node with a descendant in the set (or an attribute or
/// namespace node of its own, or of a descendant) is followed straight away by one, its subtree being contiguous.
fn innermost(nodes: Sequence) -> Sequence {
    let nodes = into_document_order(nodes);
    let mut out = Sequence::with_capacity(nodes.len());
    for (i, item) in nodes.iter().enumerate() {
        let has_one_below = matches!((item, nodes.get(i + 1)), (Item::Node(x), Some(Item::Node(next))) if is_ancestor(x, next));
        if !has_one_below {
            out.push(item.clone());
        }
    }
    out
}

/// $nodes[not(ancestor::node() intersect $nodes)]/. In document order the outermost ancestor a node has in the set is
/// the last node kept before it.
fn outermost(nodes: Sequence) -> Sequence {
    let mut out = Sequence::new();
    for item in into_document_order(nodes) {
        if let (Item::Node(node), Some(Item::Node(kept))) = (&item, out.last())
            && is_ancestor(kept, node)
        {
            continue;
        }
        out.push(item);
    }
    out
}

/// fn:generate-id (section 14.5.4): "d" and the document's number (never given to another document), "n" and the
/// node's index in it, then "a" and the attribute's index for an attribute, "s" and the prefix's code for a namespace
/// node - letters and digits, a letter first; "" for no node. A node of a copy of part of a stream is named by the
/// stream's number, its serial, its attribute's place on the element and its prefix in hex.
fn generate_id_value(node: Option<&NodeRef>) -> Sequence {
    let Some(n) = node else {
        return string_of("", Type::String);
    };
    let serial = n.doc.stream_serial(n.index);
    let mut id = format!("d{}n{}", n.doc.order_number(), serial.unwrap_or(u64::from(n.index)));
    if n.is_attribute() {
        let slot = if serial.is_some() { n.slot as u32 - n.doc.first_attribute_of(n.index) } else { n.slot as u32 };
        id.push_str(&format!("a{slot}"));
    } else if n.is_namespace() {
        match serial {
            Some(_) => id.push_str(&format!("s{}", n.local_name().bytes().map(|b| format!("{b:02x}")).collect::<String>())),
            None => id.push_str(&format!("s{}", n.namespace_prefix())),
        }
    }
    string_of(id, Type::String)
}

const ROOT_FUNCTION: &str = "Q{http://www.w3.org/2005/xpath-functions}root()";

/// A tree node's position among its parent's children of its kind and name (elements by expanded name, processing
/// instructions by target, text and comments by kind), counting each sibling passed as work.
fn sibling_position(call: &mut CallContext<'_>, node: &NodeRef) -> Result<u64, XPathError> {
    let doc = &node.doc;
    let (kind, name) = (doc.kind_of(node.index), doc.name_of(node.index).fp);
    let named = matches!(kind, NodeKind::Element | NodeKind::ProcessingInstruction);
    let mut position = 1;
    let mut c = doc.first_child_of(doc.parent_of(node.index));
    while c != Document::NONE && c != node.index {
        call.dynamic.tick()?;
        if doc.kind_of(c) == kind && (!named || doc.name_of(c).fp == name) {
            position += 1;
        }
        c = doc.next_sibling_of(c);
    }
    Ok(position)
}

/// One step of fn:path's answer for a node that has a parent.
fn path_step(call: &mut CallContext<'_>, node: &NodeRef) -> Result<String, XPathError> {
    Ok(match node.kind() {
        NodeKind::Element => format!("Q{{{}}}{}[{}]", node.namespace_uri(), node.local_name(), sibling_position(call, node)?),
        NodeKind::Attribute if node.namespace_uri().is_empty() => format!("@{}", node.local_name()),
        NodeKind::Attribute => format!("@Q{{{}}}{}", node.namespace_uri(), node.local_name()),
        NodeKind::Text => format!("text()[{}]", sibling_position(call, node)?),
        NodeKind::Comment => format!("comment()[{}]", sibling_position(call, node)?),
        NodeKind::ProcessingInstruction => format!("processing-instruction({})[{}]", node.local_name(), sibling_position(call, node)?),
        NodeKind::Namespace if node.local_name().is_empty() => "namespace::*[Q{http://www.w3.org/2005/xpath-functions}local-name()=\"\"]".to_owned(),
        NodeKind::Namespace => format!("namespace::{}", node.local_name()),
        NodeKind::Document => String::new(), // a document node has no parent
    })
}

/// fn:path (section 13.6): "/" for a document node; otherwise a step for each ancestor-or-self but the root, after
/// "Q{http://www.w3.org/2005/xpath-functions}root()" when the root is not a document node.
fn path_value(call: &mut CallContext<'_>, node: Option<&NodeRef>) -> Result<Sequence, XPathError> {
    let Some(node) = node else {
        return Ok(Sequence::new());
    };
    if node.kind() == NodeKind::Document {
        return Ok(string_of("/", Type::String));
    }
    let mut steps = Vec::new();
    let mut n = node.clone();
    while let Some(parent) = n.parent() {
        steps.push(path_step(call, &n)?);
        n = parent;
    }
    let mut path = if n.kind() == NodeKind::Document { String::new() } else { ROOT_FUNCTION.to_owned() };
    for step in steps.iter().rev() {
        path.push('/');
        path.push_str(step);
    }
    Ok(string_of(path, Type::String))
}

/// Unicode's caseless match, near enough with the standard library's case mappings: upper case, then lower case.
fn caseless(s: &str) -> String {
    s.to_uppercase().to_lowercase()
}

/// Whether testlang names the language value or one it is a sublanguage of: value itself, or value up to one of its
/// hyphens, caselessly.
fn language_matches(testlang: &str, value: &str) -> bool {
    let wanted = caseless(testlang);
    caseless(value) == wanted || value.match_indices('-').any(|(i, _)| caseless(&value[..i]) == wanted)
}

/// fn:lang (section 13.4): the language of (ancestor-or-self::*/@xml:lang)[last()], an attribute's or namespace
/// node's taken from its element; false when there is none.
fn lang_value(call: &mut CallContext<'_>, testlang: &str, node: &NodeRef) -> Result<Sequence, XPathError> {
    let doc = &node.doc;
    let Some(xml_lang) = doc.find_name(XML_NAMESPACE, "lang") else {
        return Ok(boolean_value(false));
    };
    let mut e = node.index; // an attribute's and a namespace node's index is its element's
    while e != Document::NONE {
        call.dynamic.tick()?;
        if doc.kind_of(e) == NodeKind::Element {
            let first = doc.first_attribute_of(e);
            if let Some(a) = (first..first + doc.attribute_count_of(e)).find(|&a| doc.attribute_name(a).fp == xml_lang) {
                return Ok(boolean_value(language_matches(testlang, doc.attribute_value(a))));
            }
        }
        e = doc.parent_of(e);
    }
    Ok(boolean_value(false))
}

/// The value of an xs:string? argument, "" for the empty sequence.
fn optional_text(arg: &[Item]) -> &str {
    match arg.first() {
        Some(Item::Atomic(a)) => a.as_str().unwrap_or(""),
        _ => "",
    }
}

pub fn register_node_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "node-name", &[], |call, _| Ok(node_name_value(Some(&context_node(call, "fn:node-name")?))));
    define(lib, fn_, "node-name", &["node()?"], |_, a| Ok(node_name_value(node_of(&a[0]))));
    define(lib, fn_, "nilled", &[], |call, _| Ok(nilled_value(Some(&context_node(call, "fn:nilled")?))));
    define(lib, fn_, "nilled", &["node()?"], |_, a| Ok(nilled_value(node_of(&a[0]))));
    define(lib, fn_, "name", &[], |call, _| Ok(name_value(Some(&context_node(call, "fn:name")?))));
    define(lib, fn_, "name", &["node()?"], |_, a| Ok(name_value(node_of(&a[0]))));
    define(lib, fn_, "local-name", &[], |call, _| Ok(local_name_value(Some(&context_node(call, "fn:local-name")?))));
    define(lib, fn_, "local-name", &["node()?"], |_, a| Ok(local_name_value(node_of(&a[0]))));
    define(lib, fn_, "namespace-uri", &[], |call, _| Ok(namespace_uri_value(Some(&context_node(call, "fn:namespace-uri")?))));
    define(lib, fn_, "namespace-uri", &["node()?"], |_, a| Ok(namespace_uri_value(node_of(&a[0]))));
    define(lib, fn_, "root", &[], |call, _| Ok(root_value(Some(&context_node(call, "fn:root")?))));
    define(lib, fn_, "root", &["node()?"], |_, a| Ok(root_value(node_of(&a[0]))));
    define(lib, fn_, "has-children", &[], |call, _| has_children_value(Some(&context_node(call, "fn:has-children")?)));
    define(lib, fn_, "has-children", &["node()?"], |_, a| has_children_value(node_of(&a[0])));
    define(lib, fn_, "innermost", &["node()*"], |_, a| Ok(innermost(std::mem::take(&mut a[0]))));
    define(lib, fn_, "outermost", &["node()*"], |_, a| Ok(outermost(std::mem::take(&mut a[0]))));
    define(lib, fn_, "generate-id", &[], |call, _| Ok(generate_id_value(Some(&context_node(call, "fn:generate-id")?))));
    define(lib, fn_, "generate-id", &["node()?"], |_, a| Ok(generate_id_value(node_of(&a[0]))));
    define(lib, fn_, "path", &[], |call, _| {
        let node = context_node(call, "fn:path")?;
        path_value(call, Some(&node))
    });
    define(lib, fn_, "path", &["node()?"], |call, a| path_value(call, node_of(&a[0])));
    define(lib, fn_, "lang", &["xs:string?"], |call, a| {
        let node = context_node(call, "fn:lang")?;
        lang_value(call, optional_text(&a[0]), &node)
    });
    define(lib, fn_, "lang", &["xs:string?", "node()"], |call, a| match node_of(&a[1]) {
        Some(node) => lang_value(call, optional_text(&a[0]), node),
        None => Err(XPathError::new("XPTY0004", "fn:lang needs a node")),
    });
}
