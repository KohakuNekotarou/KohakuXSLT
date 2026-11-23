//! The QName functions of F&O 3.1 (section 10): making QNames (fn:resolve-QName, fn:QName), taking them apart
//! (fn:prefix-from-QName, fn:local-name-from-QName, fn:namespace-uri-from-QName), and the namespaces in scope at an
//! element (fn:namespace-uri-for-prefix, fn:in-scope-prefixes - in the order of the document's prefix codes).

use super::context::FN_NAMESPACE;
use super::functions::{FunctionLibrary, define, optional_atomic, string_of};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{NodeRef, in_scope_bindings};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use crate::xdm::types::Type;

type Args = [Sequence];
type R = Result<Sequence, XPathError>;

fn text(arg: &[Item]) -> Option<&str> {
    optional_atomic(arg).and_then(Atomic::as_str)
}

fn qname_of(arg: &[Item]) -> Option<&QNameValue> {
    optional_atomic(arg).and_then(Atomic::as_qname)
}

/// The element of an argument of type element().
fn element_of(arg: &[Item]) -> Option<&NodeRef> {
    match arg.first() {
        Some(Item::Node(n)) => Some(n),
        _ => None,
    }
}

fn qname_value(prefix: &str, uri: String, local: &str) -> Sequence {
    vec![Item::Atomic(Atomic::qname(QNameValue { prefix: prefix.to_owned(), uri, local: local.to_owned() }))]
}

/// A lexical QName - [prefix:]local, both NCNames, white space at either end aside - as (prefix, local); FOCA0002
/// when it is not one.
fn lexical_qname(written: &str) -> Result<(&str, &str), XPathError> {
    let t = written.trim_matches(xmlchars::is_whitespace);
    let (prefix, local) = t.split_once(':').unwrap_or(("", t));
    if !xmlchars::is_ncname(local) || (t.contains(':') && !xmlchars::is_ncname(prefix)) {
        return Err(XPathError::new("FOCA0002", format!("\"{written}\" is not a lexical QName")));
    }
    Ok((prefix, local))
}

/// The URI bound to prefix ("": the default namespace) in scope at element; None when it is not bound there.
fn in_scope_uri(element: &NodeRef, prefix: &str) -> Option<String> {
    let doc = &element.doc;
    let names = doc.names();
    in_scope_bindings(doc, element.index).into_iter().find(|b| names.prefix(b.prefix) == prefix).map(|b| names.uri_text(b.uri).to_owned())
}

/// fn:resolve-QName: the prefix (or, without one, the default namespace) looked up at the element.
fn resolve_qname(a: &Args) -> R {
    let Some(lexical) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    let (prefix, local) = lexical_qname(lexical)?;
    let Some(element) = element_of(&a[1]) else {
        return Ok(Sequence::new());
    };
    let uri = match in_scope_uri(element, prefix) {
        Some(uri) => uri,
        None if prefix.is_empty() => String::new(),
        None => return Err(XPathError::new("FONS0004", format!("the prefix {prefix} is not bound at the element"))),
    };
    Ok(qname_value(prefix, uri, local))
}

/// fn:QName: the namespace as given ("" or none: no namespace, when the name may have no prefix).
fn qname(a: &Args) -> R {
    let uri = text(&a[0]).unwrap_or("");
    let (prefix, local) = lexical_qname(text(&a[1]).unwrap_or(""))?;
    if uri.is_empty() && !prefix.is_empty() {
        return Err(XPathError::new("FOCA0002", format!("{prefix}:{local} has a prefix but no namespace")));
    }
    Ok(qname_value(prefix, uri.to_owned(), local))
}

fn namespace_uri_for_prefix(a: &Args) -> Sequence {
    let prefix = text(&a[0]).unwrap_or("");
    element_of(&a[1]).and_then(|e| in_scope_uri(e, prefix)).map(|uri| string_of(uri, Type::AnyUri)).unwrap_or_default()
}

/// Each prefix in scope as an xs:NCName, the default namespace's as "" (an xs:string).
fn in_scope_prefixes(a: &Args) -> Sequence {
    let Some(element) = element_of(&a[0]) else {
        return Sequence::new();
    };
    let doc = &element.doc;
    in_scope_bindings(doc, element.index)
        .into_iter()
        .map(|b| {
            let prefix = doc.names().prefix(b.prefix);
            Item::Atomic(Atomic::from_string(prefix, if prefix.is_empty() { Type::String } else { Type::NcName }))
        })
        .collect()
}

pub fn register_qname_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "resolve-QName", &["xs:string?", "element()"], |_, a| resolve_qname(a));
    define(lib, fn_, "QName", &["xs:string?", "xs:string"], |_, a| qname(a));
    define(lib, fn_, "prefix-from-QName", &["xs:QName?"], |_, a| {
        Ok(qname_of(&a[0]).filter(|q| !q.prefix.is_empty()).map(|q| string_of(q.prefix.clone(), Type::NcName)).unwrap_or_default())
    });
    define(lib, fn_, "local-name-from-QName", &["xs:QName?"], |_, a| Ok(qname_of(&a[0]).map(|q| string_of(q.local.clone(), Type::NcName)).unwrap_or_default()));
    define(lib, fn_, "namespace-uri-from-QName", &["xs:QName?"], |_, a| Ok(qname_of(&a[0]).map(|q| string_of(q.uri.clone(), Type::AnyUri)).unwrap_or_default()));
    define(lib, fn_, "namespace-uri-for-prefix", &["xs:string?", "element()"], |_, a| Ok(namespace_uri_for_prefix(a)));
    define(lib, fn_, "in-scope-prefixes", &["element()"], |_, a| Ok(in_scope_prefixes(a)));
}
