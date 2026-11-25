//! The functions that read what the dynamic context makes available (F&O 3.1 section 14.6) and the ones on the URIs
//! of nodes (sections 2.5, 2.6): fn:doc, fn:doc-available, fn:document-uri, fn:base-uri. URIs are resolved against
//! the static base URI; what may be read is DynamicContext::resources' business.

use super::context::FN_NAMESPACE;
use super::fn_node::{context_node, node_of};
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, optional_atomic, string_of};
use crate::core::error::XPathError;
use crate::core::uri::{check_reference, is_absolute, resolve_reference};
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;
use crate::xml::XML_NAMESPACE;

type Args = [Sequence];

fn text(arg: &[Item]) -> Option<&str> {
    optional_atomic(arg).and_then(Atomic::as_str)
}

/// Why a URI names nothing that can be read.
pub(super) enum Unresolved {
    /// It is not a URI reference at all.
    Invalid(String),
    /// It is relative, and there is no absolute static base URI to resolve it against.
    NoBase,
}

/// uri resolved against the static base URI.
pub(super) fn absolute_uri(call: &CallContext<'_>, uri: &str) -> Result<String, Unresolved> {
    check_reference(uri).map_err(Unresolved::Invalid)?;
    if is_absolute(uri) {
        return Ok(uri.to_owned());
    }
    resolve_reference(uri, &call.site.base_uri).ok_or(Unresolved::NoBase)
}

/// The document fn:doc returns for uri; the error it raises.
fn document(call: &mut CallContext<'_>, uri: &str) -> Result<std::sync::Arc<Document>, XPathError> {
    let absolute = match absolute_uri(call, uri) {
        Ok(a) => a,
        Err(Unresolved::Invalid(why)) => return Err(XPathError::new("FODC0005", format!("\"{uri}\" is not a valid URI: {why}"))),
        Err(Unresolved::NoBase) => return Err(XPathError::new("FODC0002", format!("\"{uri}\" is relative, and there is no static base URI to resolve it against"))),
    };
    if absolute.contains('#') {
        return Err(XPathError::new("FODC0002", format!("{absolute}: a fragment identifier (#) is not read")));
    }
    let base = call.site.base_uri.clone();
    call.dynamic.document(&absolute, &base).map_err(|why| XPathError::new("FODC0002", format!("cannot read {absolute}: {why}")))
}

fn doc(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(uri) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    Ok(vec![Item::Node(NodeRef::root(&document(call, uri)?))])
}

/// The base URI the value of an xml:base attribute gives, against the base of the element's parent.
fn with_xml_base(value: &str, parent: Option<String>) -> String {
    match parent {
        Some(base) if !is_absolute(value) => resolve_reference(value, &base).unwrap_or_else(|| value.to_owned()),
        _ => value.to_owned(),
    }
}

/// dm:base-uri (XDM 3.1 section 5.2): a namespace node has none; an attribute, a text node, a comment and a
/// processing instruction have their parent's; an element has its xml:base attribute resolved against its parent's
/// base URI, or its parent's; the document node has the URI it was read from, when it has one.
fn base_uri_of(call: &mut CallContext<'_>, node: &NodeRef) -> Result<Option<String>, XPathError> {
    if node.kind() == NodeKind::Namespace {
        return Ok(None);
    }
    let doc = &node.doc;
    let xml_base = doc.find_name(XML_NAMESPACE, "base");
    // The xml:base values on the element (an attribute's: its element) and its ancestors, innermost first.
    let mut values = Vec::new();
    let mut e = if node.is_tree_node() && doc.kind_of(node.index) != NodeKind::Element { doc.parent_of(node.index) } else { node.index };
    while e != Document::NONE {
        call.dynamic.tick()?;
        if let Some(name) = xml_base
            && doc.kind_of(e) == NodeKind::Element
        {
            let first = doc.first_attribute_of(e);
            if let Some(a) = (first..first + doc.attribute_count_of(e)).find(|&a| doc.attribute_name(a).fp == name) {
                values.push(doc.attribute_value(a));
                if is_absolute(doc.attribute_value(a)) {
                    break; // the outer ones do not matter
                }
            }
        }
        e = doc.parent_of(e);
    }
    let mut base = (!doc.base_uri().is_empty()).then(|| doc.base_uri().to_owned());
    for value in values.into_iter().rev() {
        base = Some(with_xml_base(value, base));
    }
    Ok(base)
}

fn base_uri_value(call: &mut CallContext<'_>, node: Option<&NodeRef>) -> Result<Sequence, XPathError> {
    match node {
        Some(n) => Ok(base_uri_of(call, n)?.map_or_else(Sequence::new, |b| string_of(b, Type::AnyUri))),
        None => Ok(Sequence::new()),
    }
}

/// dm:document-uri: a document node's, when it has one; nothing for the other kinds.
fn document_uri_value(node: Option<&NodeRef>) -> Sequence {
    match node {
        Some(n) if n.kind() == NodeKind::Document => n.doc.document_uri().map_or_else(Sequence::new, |u| string_of(u, Type::AnyUri)),
        _ => Sequence::new(),
    }
}

pub fn register_doc_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "doc", &["xs:string?"], |call, a| doc(call, a));
    // 14.6.2: whether fn:doc would return a document; false for whatever it would raise.
    define(lib, fn_, "doc-available", &["xs:string?"], |call, a| {
        let Some(uri) = text(&a[0]) else {
            return Ok(boolean_value(false));
        };
        match document(call, uri) {
            Ok(_) => Ok(boolean_value(true)),
            Err(e) if matches!(e.code.as_str(), "FODC0002" | "FODC0005") => Ok(boolean_value(false)),
            Err(e) => Err(e),
        }
    });
    define(lib, fn_, "document-uri", &[], |call, _| Ok(document_uri_value(Some(&context_node(call, "fn:document-uri")?))));
    define(lib, fn_, "document-uri", &["node()?"], |_, a| Ok(document_uri_value(node_of(&a[0]))));
    define(lib, fn_, "base-uri", &[], |call, _| {
        let node = context_node(call, "fn:base-uri")?;
        base_uri_value(call, Some(&node))
    });
    define(lib, fn_, "base-uri", &["node()?"], |call, a| base_uri_value(call, node_of(&a[0])));
}
