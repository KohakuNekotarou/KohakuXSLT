//! The functions that read what the dynamic context makes available (F&O 3.1 section 14.6, and fn:json-doc of
//! 17.5.2) and the ones on the URIs of nodes (sections 2.5, 2.6): fn:doc, fn:doc-available, fn:unparsed-text and its
//! -lines and -available, fn:json-doc, fn:collection, fn:uri-collection, the environment variables, fn:document-uri
//! and fn:base-uri. URIs are resolved against the static base URI; what may be read is DynamicContext::resources'
//! business, and what was read is kept there for the rest of the execution.

use std::sync::Arc;

use super::context::FN_NAMESPACE;
use super::fn_json::parse_json_text;
use super::fn_node::{context_node, node_of};
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, optional_atomic, string_of};
use super::resources::TextResource;
use super::text_decode::{TextError, check_encoding, decode_json, decode_text};
use crate::core::error::XPathError;
use crate::core::uri::{check_reference, is_absolute, resolve_reference, scheme};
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

/// uri resolved against the static base URI. A one-letter scheme is a Windows drive, not a URI: a file is named by
/// a file: URI (file:///C:/...).
pub(super) fn absolute_uri(call: &CallContext<'_>, uri: &str) -> Result<String, Unresolved> {
    check_reference(uri).map_err(Unresolved::Invalid)?;
    if let Some(s) = scheme(uri) {
        if s.len() == 1 {
            return Err(Unresolved::Invalid(format!("{s}: is a drive, not a URI scheme (a file is named file:///{s}:/...)")));
        }
        return Ok(uri.to_owned());
    }
    resolve_reference(uri, &call.site.base_uri).ok_or(Unresolved::NoBase)
}

/// The text resource of fn:unparsed-text and fn:json-doc at href (14.6.5): FOUT1170 for a URI that is not one, or
/// has a fragment, or cannot be resolved or read.
fn text_resource(call: &mut CallContext<'_>, href: &str) -> Result<Arc<TextResource>, TextError> {
    let unread = |message: String| TextError { code: "FOUT1170", message };
    let absolute = match absolute_uri(call, href) {
        Ok(a) => a,
        Err(Unresolved::Invalid(why)) => return Err(unread(format!("\"{href}\" is not a valid URI: {why}"))),
        Err(Unresolved::NoBase) => return Err(unread(format!("\"{href}\" is relative, and there is no static base URI to resolve it against"))),
    };
    if absolute.contains('#') {
        return Err(unread(format!("{absolute}: a URI with a fragment identifier (#) is not read")));
    }
    let base = call.site.base_uri.clone();
    if let Some((code, message)) = call.dynamic.unreadable(&absolute) {
        return Err(TextError { code, message: message.to_owned() });
    }
    call.dynamic.text_resource(&absolute, &base).map_err(|why| unread(format!("cannot read {absolute}: {why}")))
}

/// fn:unparsed-text's string for href, in encoding when given.
fn unparsed(call: &mut CallContext<'_>, href: &str, encoding: Option<&str>) -> Result<String, TextError> {
    if let Some(name) = encoding {
        check_encoding(name, call.dynamic.resources.decoder.as_ref())?;
    }
    let resource = text_resource(call, href)?;
    decode_text(&resource, encoding, call.dynamic.resources.decoder.as_ref(), call.dynamic.xml_version)
}

fn raised(e: TextError) -> XPathError {
    XPathError::new(e.code, e.message)
}

fn encoding_argument(a: &Args) -> Option<&str> {
    a.get(1).and_then(|arg| text(arg))
}

fn unparsed_text(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(href) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    Ok(string_of(unparsed(call, href, encoding_argument(a)).map_err(raised)?, Type::String))
}

/// fn:unparsed-text-lines (14.6.6): the lines, split at x0A, x0D and x0Dx0A; no empty line after a final newline.
fn unparsed_text_lines(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(href) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    let text = unparsed(call, href, encoding_argument(a)).map_err(raised)?;
    let mut lines = Sequence::new();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        call.dynamic.tick()?;
        let (line, after) = match rest.find(['\n', '\r']) {
            Some(i) => {
                let newline = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                (&rest[..i], &rest[i + newline..])
            }
            None => (rest, ""),
        };
        lines.push(Item::Atomic(Atomic::string(line)));
        call.dynamic.check_length(lines.len())?;
        rest = after;
    }
    Ok(lines)
}

/// fn:unparsed-text-available (14.6.7): whether fn:unparsed-text would return a string.
fn unparsed_text_available(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(href) = text(&a[0]) else {
        return Ok(boolean_value(false));
    };
    Ok(boolean_value(unparsed(call, href, encoding_argument(a)).is_ok()))
}

/// fn:json-doc (17.5.2): fn:parse-json of the resource, read as JSON is.
fn json_doc(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(href) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    let resource = text_resource(call, href).map_err(raised)?;
    let json = decode_json(&resource, call.dynamic.resources.decoder.as_ref()).map_err(raised)?;
    parse_json_text(call, &json, a.get(1))
}

/// The document fn:doc returns for uri; the error it raises.
fn document(call: &mut CallContext<'_>, uri: &str) -> Result<Arc<Document>, XPathError> {
    let absolute = match absolute_uri(call, uri) {
        Ok(a) => a,
        Err(Unresolved::Invalid(why)) => return Err(XPathError::new("FODC0005", format!("\"{uri}\" is not a valid URI: {why}"))),
        Err(Unresolved::NoBase) => return Err(XPathError::new("FODC0002", format!("\"{uri}\" is relative, and there is no static base URI to resolve it against"))),
    };
    if absolute.contains('#') {
        return Err(XPathError::new("FODC0002", format!("{absolute}: a fragment identifier (#) is not read")));
    }
    let base = call.site.base_uri.clone();
    call.dynamic.check_readable(&absolute)?;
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

/// dm:base-uri (node_base_uri), each step up the tree counted.
pub(crate) fn base_uri_of(call: &mut CallContext<'_>, node: &NodeRef) -> Result<Option<String>, XPathError> {
    node_base_uri(node, &mut || call.dynamic.tick())
}

/// dm:base-uri (XDM 3.1 section 5.2): a namespace node has none; an attribute, a text node, a comment and a
/// processing instruction have their parent's; an element has its xml:base attribute resolved against its parent's
/// base URI, or its parent's - for an element read from another external entity than its parent, that entity's URI
/// stands for its parent's; the document node has the URI it was read from, when it has one. tick is called for the
/// node and each of its ancestors.
pub(crate) fn node_base_uri(node: &NodeRef, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<Option<String>, XPathError> {
    if node.kind() == NodeKind::Namespace {
        return Ok(None);
    }
    let doc = &node.doc;
    // A processing instruction written in another external entity than its parent (XDM 3.1 section 6.5.3).
    if node.kind() == NodeKind::ProcessingInstruction
        && let Some(entity) = doc.entity_base_of(node.index)
    {
        return Ok(Some(entity.to_owned()));
    }
    let xml_base = doc.find_name(XML_NAMESPACE, "base");
    // The xml:base values on the element (an attribute's: its element) and its ancestors, innermost first.
    let mut values = Vec::new();
    let mut outermost = doc.base_uri();
    let mut e = if node.is_tree_node() && doc.kind_of(node.index) != NodeKind::Element { doc.parent_of(node.index) } else { node.index };
    while e != Document::NONE {
        tick()?;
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
        if let Some(entity) = doc.entity_base_of(e) {
            outermost = entity;
            break;
        }
        e = doc.parent_of(e);
    }
    let mut base = (!outermost.is_empty()).then(|| outermost.to_owned());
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

/// The absolute URI of a collection (14.6.3, 14.6.4): "" for the default collection (no argument, or the empty
/// sequence); FODC0004 for a URI that is not one, FODC0002 for a relative one without a static base URI.
fn collection_uri(call: &CallContext<'_>, a: &Args) -> Result<String, XPathError> {
    let Some(uri) = a.first().and_then(|arg| text(arg)) else {
        return Ok(String::new());
    };
    match absolute_uri(call, uri) {
        Ok(absolute) => Ok(absolute),
        Err(Unresolved::Invalid(why)) => Err(XPathError::new("FODC0004", format!("\"{uri}\" is not a valid URI: {why}"))),
        Err(Unresolved::NoBase) => Err(XPathError::new("FODC0002", format!("\"{uri}\" is relative, and there is no static base URI to resolve it against"))),
    }
}

fn no_collection(uri: &str) -> XPathError {
    XPathError::new("FODC0002", if uri.is_empty() { "there is no default collection".to_owned() } else { format!("there is no collection {uri}") })
}

/// fn:doc-available (14.6.2): whether fn:doc would return a document; false for whatever it would raise.
pub(crate) fn doc_available(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(uri) = text(&a[0]) else {
        return Ok(boolean_value(false));
    };
    match document(call, uri) {
        Ok(_) => Ok(boolean_value(true)),
        Err(e) if matches!(e.code.as_str(), "FODC0002" | "FODC0005") => Ok(boolean_value(false)),
        Err(e) => Err(e),
    }
}

/// fn:stream-available (XSLT 3.0 section 18.1.4): whether the resource can be read and is well-formed XML at least
/// as far as the end of its first start tag - a document fn:doc gives, or one that goes wrong after that tag.
pub(crate) fn stream_available(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(uri) = text(&a[0]) else {
        return Ok(boolean_value(false));
    };
    match document(call, uri) {
        Ok(_) => return Ok(boolean_value(true)),
        Err(e) if e.code == "FODC0005" => return Ok(boolean_value(false)),
        Err(e) if e.code != "FODC0002" => return Err(e),
        Err(_) => {}
    }
    let Ok(absolute) = absolute_uri(call, uri) else {
        return Ok(boolean_value(false));
    };
    if absolute.contains('#') || call.dynamic.check_readable(&absolute).is_err() {
        return Ok(boolean_value(false));
    }
    let resources = call.dynamic.resources.clone();
    Ok(boolean_value(resources.begins_as_xml(&absolute, &call.site.base_uri)))
}

/// fn:collection: the items the host made the collection.
fn collection(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let uri = collection_uri(call, a)?;
    let items = call.dynamic.collection(&uri).ok_or_else(|| no_collection(&uri))?;
    call.dynamic.check_length(items.len())?;
    Ok(items)
}

/// fn:uri-collection: the URIs the host gave for the collection.
fn uri_collection(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let uri = collection_uri(call, a)?;
    let resources = call.dynamic.resources.clone();
    let uris = resources.uri_collections.get(&uri).ok_or_else(|| no_collection(&uri))?;
    call.dynamic.check_length(uris.len())?;
    Ok(uris.iter().map(|u| Item::Atomic(Atomic::from_string(u.as_str(), Type::AnyUri))).collect())
}

pub fn register_doc_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "doc", &["xs:string?"], |call, a| doc(call, a));
    define(lib, fn_, "doc-available", &["xs:string?"], |call, a| doc_available(call, a));
    define(lib, fn_, "document-uri", &[], |call, _| Ok(document_uri_value(Some(&context_node(call, "fn:document-uri")?))));
    define(lib, fn_, "document-uri", &["node()?"], |_, a| Ok(document_uri_value(node_of(&a[0]))));
    define(lib, fn_, "base-uri", &[], |call, _| {
        let node = context_node(call, "fn:base-uri")?;
        base_uri_value(call, Some(&node))
    });
    define(lib, fn_, "base-uri", &["node()?"], |call, a| base_uri_value(call, node_of(&a[0])));
    define(lib, fn_, "unparsed-text", &["xs:string?"], |call, a| unparsed_text(call, a));
    define(lib, fn_, "unparsed-text", &["xs:string?", "xs:string"], |call, a| unparsed_text(call, a));
    define(lib, fn_, "unparsed-text-lines", &["xs:string?"], |call, a| unparsed_text_lines(call, a));
    define(lib, fn_, "unparsed-text-lines", &["xs:string?", "xs:string"], |call, a| unparsed_text_lines(call, a));
    define(lib, fn_, "unparsed-text-available", &["xs:string?"], |call, a| unparsed_text_available(call, a));
    define(lib, fn_, "unparsed-text-available", &["xs:string?", "xs:string"], |call, a| unparsed_text_available(call, a));
    define(lib, fn_, "json-doc", &["xs:string?"], |call, a| json_doc(call, a));
    define(lib, fn_, "json-doc", &["xs:string?", "map(*)"], |call, a| json_doc(call, a));
    define(lib, fn_, "collection", &[], |call, a| collection(call, a));
    define(lib, fn_, "collection", &["xs:string?"], |call, a| collection(call, a));
    define(lib, fn_, "uri-collection", &[], |call, a| uri_collection(call, a));
    define(lib, fn_, "uri-collection", &["xs:string?"], |call, a| uri_collection(call, a));
    // 14.6.8, 14.6.9: the (name, value) pairs the host gives - none by default; names compared as they are.
    define(lib, fn_, "environment-variable", &["xs:string"], |call, a| {
        let name = text(&a[0]).unwrap_or_default();
        Ok(call.dynamic.resources.environment.iter().find(|(n, _)| n == name).map_or_else(Sequence::new, |(_, value)| string_of(value.as_str(), Type::String)))
    });
    define(lib, fn_, "available-environment-variables", &[], |call, _| {
        Ok(call.dynamic.resources.environment.iter().map(|(name, _)| Item::Atomic(Atomic::string(name.as_str()))).collect())
    });
}
