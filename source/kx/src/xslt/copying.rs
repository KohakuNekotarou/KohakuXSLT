//! fn:copy-of and fn:snapshot (XSLT 3.0 sections 18.3, 18.4): deep copies of nodes, each node in a tree of its own,
//! as xsl:copy-of makes them with copy-namespaces="yes" (base URIs kept); a snapshot also keeps copies of the node's
//! ancestors, each with its attributes and namespaces and no other child. Atomic values and functions come through
//! unchanged.

use super::instructions::OutName;
use super::out::{Out, TreeOut};
use crate::core::error::XPathError;
use crate::tree::{Axis, NodeKind, NodeRef, iterate_axis};
use crate::xdm::item::{Item, Sequence};
use crate::xml::NamespaceDecl;
use crate::xpath::fn_doc::base_uri_of;
use crate::xpath::functions::CallContext;

/// fn:copy-of: each item's copy, in order.
pub(crate) fn copy_of(call: &mut CallContext<'_>, items: &[Item]) -> Result<Sequence, XPathError> {
    items
        .iter()
        .map(|item| match item {
            Item::Node(n) => Ok(Item::Node(copy_node(call, n)?)),
            other => Ok(other.clone()),
        })
        .collect()
}

/// fn:snapshot: each item's snapshot, in order.
pub(crate) fn snapshot(call: &mut CallContext<'_>, items: &[Item]) -> Result<Sequence, XPathError> {
    items
        .iter()
        .map(|item| match item {
            Item::Node(n) => Ok(Item::Node(snapshot_node(call, n)?)),
            other => Ok(other.clone()),
        })
        .collect()
}

/// copy, a copy of node's subtree, noted as one (its accumulator values are node's, section 18.2.10).
fn noted(call: &CallContext<'_>, copy: std::sync::Arc<crate::tree::Document>, node: &NodeRef) -> std::sync::Arc<crate::tree::Document> {
    super::accumulators::note_copy(call.dynamic, &copy, &node.doc, vec![(0, node.index, copy.node_count() as u32)]);
    copy
}

fn out_name(node: &NodeRef) -> OutName {
    OutName { prefix: node.prefix().to_owned(), uri: node.namespace_uri().to_owned(), local: node.local_name().to_owned() }
}

/// A deep copy of node, without a parent (section 11.9.1). The base URI of an element, text node, comment or
/// processing instruction is the one it had: its tree's is the base URI its parent gave it (an element's own
/// xml:base comes with it).
fn copy_node(call: &mut CallContext<'_>, node: &NodeRef) -> Result<NodeRef, XPathError> {
    match node.kind() {
        NodeKind::Attribute => TreeOut::parentless_attribute(&out_name(node), &node.string_value(), &call.dynamic.meter()),
        NodeKind::Namespace => TreeOut::parentless_namespace(node.local_name(), &node.string_value(), &call.dynamic.meter()),
        NodeKind::Document => {
            let mut tree = TreeOut::document_copy(&node.doc, &call.dynamic.meter());
            tree.copy_into(node, true)?;
            Ok(NodeRef::root(&noted(call, tree.finish()?, node)))
        }
        NodeKind::Element | NodeKind::Text | NodeKind::Comment | NodeKind::ProcessingInstruction => {
            let base = match node.parent() {
                Some(p) => base_uri_of(call, &p)?.unwrap_or_default(),
                None => node.doc.base_uri().to_owned(),
            };
            let mut tree = TreeOut::parentless_with_base(&base, &call.dynamic.meter());
            tree.copy_into(node, true)?;
            Ok(NodeRef::node(&noted(call, tree.finish()?, node), 0))
        }
    }
}

/// A snapshot of node (section 18.4): a copy of it whose ancestors are copies of its ancestors - the same kind, name
/// and base URI, copies of their attributes and namespaces, and no child but the next one down. A node without a
/// parent is copied as fn:copy-of copies it.
fn snapshot_node(call: &mut CallContext<'_>, node: &NodeRef) -> Result<NodeRef, XPathError> {
    let mut ancestors = Vec::new();
    let mut up = node.parent();
    while let Some(p) = up {
        call.dynamic.tick()?;
        up = p.parent();
        ancestors.push(p);
    }
    let Some(root) = ancestors.last().cloned() else {
        return copy_node(call, node);
    };
    ancestors.reverse();
    // The root's base URI is its tree's; each element below keeps its own xml:base, an attribute copied.
    let meter = &call.dynamic.meter();
    let mut tree = if root.kind() == NodeKind::Document { TreeOut::document_copy(&root.doc, meter) } else { TreeOut::parentless_with_base(root.doc.base_uri(), meter) };
    let doc = &node.doc;
    let names = doc.names();
    let mut open = 0;
    for e in ancestors.iter().filter(|e| e.kind() == NodeKind::Element) {
        // Its own declarations: with all its ancestors copied too, they give it the namespaces it had.
        let first = doc.first_namespace_of(e.index);
        let declared: Vec<NamespaceDecl> = (first..first + doc.namespace_count_of(e.index))
            .map(|n| doc.namespace_declaration(n))
            .map(|b| NamespaceDecl { prefix: names.prefix(b.prefix).to_owned(), uri: names.uri_text(b.uri).to_owned() })
            .collect();
        tree.start_element(&out_name(e), &declared)?;
        for a in iterate_axis(e, Axis::Attribute) {
            tree.attribute(&out_name(&a), &a.string_value())?;
        }
        open += 1;
    }
    if matches!(node.kind(), NodeKind::Element | NodeKind::Text | NodeKind::Comment | NodeKind::ProcessingInstruction) {
        tree.copy_into(node, true)?;
    }
    for _ in 0..open {
        tree.end_element()?;
    }
    let copied = tree.finish()?;
    // The tree's nodes in document order: the ancestors' copies, one under another, then the copy of node.
    let at = ancestors.len() as u32;
    let mut runs: Vec<(u32, u32, u32)> = ancestors.iter().enumerate().map(|(k, a)| (k as u32, a.index, 1)).collect();
    if copied.node_count() as u32 > at {
        runs.push((at, node.index, copied.node_count() as u32 - at));
    }
    super::accumulators::note_copy(call.dynamic, &copied, &node.doc, runs);
    let parent = NodeRef::node(&copied, at - 1);
    let copy = match node.kind() {
        NodeKind::Attribute => iterate_axis(&parent, Axis::Attribute).find(|a| a.namespace_uri() == node.namespace_uri() && a.local_name() == node.local_name()),
        NodeKind::Namespace => iterate_axis(&parent, Axis::Namespace).find(|n| n.local_name() == node.local_name()),
        _ => Some(NodeRef::node(&copied, at)),
    };
    copy.ok_or_else(|| XPathError::new("KXNI0001", "the snapshot lost the copy of its node"))
}
