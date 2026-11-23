//! The functions on nodes of F&O 3.1: fn:node-name and fn:nilled (sections 2.1, 2.2), fn:name, fn:local-name and
//! fn:namespace-uri (13.1-13.3), fn:root (13.5), fn:has-children (13.7), fn:innermost and fn:outermost (13.8, 13.9).
//! Each zero-argument form takes the context item: XPDY0002 when it is absent, XPTY0004 when it is not a node.

use super::context::FN_NAMESPACE;
use super::expr_path::{into_document_order, is_ancestor, root_of};
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, string_of};
use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use crate::xdm::types::Type;

/// The context item, standing for the omitted argument of function.
fn context_node(call: &CallContext<'_>, function: &str) -> Result<NodeRef, XPathError> {
    match call.focus.context_item()? {
        Item::Node(n) => Ok(n.clone()),
        Item::Atomic(a) => Err(XPathError::new("XPTY0004", format!("{function} needs a node as the context item, not an xs:{}", a.ty().local_name()))),
        Item::Map(_) | Item::Array(_) | Item::Function(_) => Err(XPathError::new("XPTY0004", format!("{function} needs a node as the context item, not a function"))),
    }
}

/// The node of an argument of type node()?.
fn node_of(arg: &[Item]) -> Option<&NodeRef> {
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

fn has_children_value(node: Option<&NodeRef>) -> Sequence {
    boolean_value(node.is_some_and(|n| n.is_tree_node() && n.doc.first_child_of(n.index) != Document::NONE))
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
    define(lib, fn_, "has-children", &[], |call, _| Ok(has_children_value(Some(&context_node(call, "fn:has-children")?))));
    define(lib, fn_, "has-children", &["node()?"], |_, a| Ok(has_children_value(node_of(&a[0]))));
    define(lib, fn_, "innermost", &["node()*"], |_, a| Ok(innermost(std::mem::take(&mut a[0]))));
    define(lib, fn_, "outermost", &["node()*"], |_, a| Ok(outermost(std::mem::take(&mut a[0]))));
}
