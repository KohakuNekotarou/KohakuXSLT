//! Node tests resolved against a static context - name tests with their wildcards, and kind tests - as axis steps
//! and sequence types use them (XPath 3.1 sections 2.5.5 and 3.3.2.1).

use super::ast::{NodeTest, NodeTestKind, QName};
use super::context::StaticContext;
use super::sequence_types::is_known_xs_type_name;
use crate::core::error::{Place, XPathError};
use crate::core::xmlchars;
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::types::XS_NAMESPACE;

const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NameMode {
    /// *
    #[default]
    Any,
    /// a name
    Exact,
    /// p:* or Q{uri}*: any local name in uri
    AnyLocal,
    /// *:local: local in any namespace or none
    AnyUri,
}

/// A name test's names. Documents have names tables of their own, so a name is matched by its text.
#[derive(Clone, Debug, Default)]
pub struct NameMatcher {
    pub mode: NameMode,
    pub uri: String,
    pub local: String,
}

impl NameMatcher {
    /// Whether the node's name (a namespace node's: its prefix, in no namespace) passes.
    pub fn matches(&self, node: &NodeRef) -> bool {
        match self.mode {
            NameMode::Any => true,
            NameMode::Exact => node.local_name() == self.local && node.namespace_uri() == self.uri,
            NameMode::AnyLocal => node.namespace_uri() == self.uri,
            NameMode::AnyUri => node.local_name() == self.local,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeTestCKind {
    /// a name test: a node of the axis's principal node kind with the name
    Principal,
    /// node()
    #[default]
    AnyKind,
    /// document-node(), document-node(element test)
    Document,
    Element,
    Attribute,
    Pi,
    Comment,
    Text,
    NamespaceNode,
}

/// What a type name in element(name, type) or attribute(name, type) admits of nodes without type annotations (every
/// node here: there is no schema validation): Untyped for xs:untyped and xs:anyType (elements) and xs:untypedAtomic
/// and the types it derives from, xs:anyAtomicType, xs:anySimpleType and xs:anyType (attributes), Never for any other
/// type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TypeMatch {
    #[default]
    Any,
    Untyped,
    Never,
}

#[derive(Clone, Debug, Default)]
pub struct NodeTestC {
    pub kind: NodeTestCKind,
    /// Principal, Element and Attribute (Any when no name was written).
    pub name: NameMatcher,
    pub pi_target: Option<String>,
    pub type_match: TypeMatch,
    /// Document: the test its element must pass.
    pub document_element: Option<Box<NodeTestC>>,
}

fn error(code: &str, message: impl Into<String>, at: Place) -> XPathError {
    XPathError::at(code, message, at)
}

/// The namespace URI of a name as written: a braced name's own; a prefixed name's through sc (XPST0081 when the
/// prefix is not bound); unprefixed_uri for a name with neither. XQST0070 for the xmlns namespace. Errors at at.
pub fn resolve_uri(name: &QName, sc: &StaticContext, unprefixed_uri: &str, at: Place) -> Result<String, XPathError> {
    let uri = if name.braced {
        name.uri.clone()
    } else if name.prefix.is_empty() {
        unprefixed_uri.to_owned()
    } else {
        sc.resolve_prefix(&name.prefix).ok_or_else(|| error("XPST0081", format!("the namespace prefix {} is not declared", name.prefix), at))?
    };
    if uri == XMLNS_NAMESPACE {
        return Err(error("XQST0070", format!("a name may not be in the namespace {uri}"), at));
    }
    Ok(uri)
}

fn exact_name(uri: String, local: &str) -> NameMatcher {
    NameMatcher { mode: NameMode::Exact, uri, local: local.to_owned() }
}

/// "*", "p:*", "*:l" or "Q{u}*".
fn wildcard(name: &QName, sc: &StaticContext, at: Place) -> Result<NameMatcher, XPathError> {
    if name.braced || !name.prefix.is_empty() {
        return Ok(NameMatcher { mode: NameMode::AnyLocal, uri: resolve_uri(name, sc, "", at)?, local: String::new() });
    }
    if !name.local.is_empty() {
        return Ok(NameMatcher { mode: NameMode::AnyUri, uri: String::new(), local: name.local.clone() });
    }
    Ok(NameMatcher::default())
}

/// What a type name in an element or attribute test admits of nodes that carry no type annotation.
fn type_match_of(type_name: &QName, element: bool, sc: &StaticContext, at: Place) -> Result<TypeMatch, XPathError> {
    let uri = resolve_uri(type_name, sc, &sc.default_element_namespace, at)?;
    if uri != XS_NAMESPACE || !is_known_xs_type_name(&type_name.local) {
        return Err(error("XPST0008", format!("the type {type_name} is not known"), at));
    }
    let untyped = if element {
        matches!(type_name.local.as_str(), "untyped" | "anyType")
    } else {
        matches!(type_name.local.as_str(), "untypedAtomic" | "anyAtomicType" | "anySimpleType" | "anyType")
    };
    Ok(if untyped { TypeMatch::Untyped } else { TypeMatch::Never })
}

/// The target of processing-instruction("..."): white space normalized, then an NCName (XPTY0004 otherwise).
fn pi_target(written: &str, at: Place) -> Result<String, XPathError> {
    let out = written.split([' ', '\t', '\n', '\r']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if !xmlchars::is_ncname(&out) {
        return Err(error("XPTY0004", format!("the processing-instruction target \"{written}\" is not an NCName"), at));
    }
    Ok(out)
}

/// The test as written in ast, its names resolved: an unprefixed name gets the default element namespace when
/// principal_is_element (the child, descendant, ... axes; element tests), none otherwise (the attribute and
/// namespace axes; attribute tests). Errors at at: XPST0081 (a prefix not bound), XPST0008 (a type name that is not
/// known; schema-element and schema-attribute, which need declarations no schema provides), XQST0070 (the xmlns
/// namespace).
pub fn resolve_node_test(ast: &NodeTest, sc: &StaticContext, principal_is_element: bool, at: Place) -> Result<NodeTestC, XPathError> {
    use NodeTestKind as K;
    let element_default = |element: bool| if element { sc.default_element_namespace.as_str() } else { "" };
    let mut out = NodeTestC::default();
    match ast.kind {
        K::Name => {
            out.kind = NodeTestCKind::Principal;
            out.name = exact_name(resolve_uri(&ast.name, sc, element_default(principal_is_element), at)?, &ast.name.local);
        }
        K::Wildcard => {
            out.kind = NodeTestCKind::Principal;
            out.name = wildcard(&ast.name, sc, at)?;
        }
        K::AnyKind => out.kind = NodeTestCKind::AnyKind,
        K::Document => {
            out.kind = NodeTestCKind::Document;
            if let Some(e) = &ast.document_element {
                out.document_element = Some(Box::new(resolve_node_test(e, sc, true, at)?));
            }
        }
        K::Element | K::Attribute => {
            let element = ast.kind == K::Element;
            out.kind = if element { NodeTestCKind::Element } else { NodeTestCKind::Attribute };
            if ast.has_name && !ast.wildcard_name {
                out.name = exact_name(resolve_uri(&ast.name, sc, element_default(element), at)?, &ast.name.local);
            }
            if ast.has_type {
                out.type_match = type_match_of(&ast.type_name, element, sc, at)?;
            }
        }
        K::SchemaElement | K::SchemaAttribute => {
            // The name is expanded first: an unbound prefix is XPST0081 whether or not a declaration could exist.
            resolve_uri(&ast.name, sc, element_default(ast.kind == K::SchemaElement), at)?;
            return Err(error("XPST0008", format!("there is no schema, so no declaration for {ast}"), at));
        }
        K::Pi => {
            out.kind = NodeTestCKind::Pi;
            if !ast.pi_target.is_empty() {
                out.pi_target = Some(pi_target(&ast.pi_target, at)?);
            }
        }
        K::Comment => out.kind = NodeTestCKind::Comment,
        K::Text => out.kind = NodeTestCKind::Text,
        K::NamespaceNode => out.kind = NodeTestCKind::NamespaceNode,
    }
    Ok(out)
}

/// document-node(E): exactly one element child, which passes E, with only comments and processing instructions
/// beside it (XPath 3.1 section 2.5.5.2).
fn matches_document_element(element_test: &NodeTestC, document: &NodeRef) -> bool {
    let doc = &document.doc;
    let mut element = None;
    let mut child = doc.first_child_of(document.index);
    while child != Document::NONE {
        match doc.kind_of(child) {
            NodeKind::Element if element.is_some() => return false,
            NodeKind::Element => element = Some(child),
            NodeKind::Comment | NodeKind::ProcessingInstruction => {}
            _ => return false,
        }
        child = doc.next_sibling_of(child);
    }
    element.is_some_and(|e| matches_node(element_test, &NodeRef::node(doc, e), NodeKind::Element))
}

/// Whether node passes test. principal: the kind a name test selects (Element, or Attribute or Namespace on those
/// axes).
pub fn matches_node(test: &NodeTestC, node: &NodeRef, principal: NodeKind) -> bool {
    let kind = node.kind();
    let named = || test.name.matches(node) && test.type_match != TypeMatch::Never;
    match test.kind {
        NodeTestCKind::Principal => kind == principal && test.name.matches(node),
        NodeTestCKind::AnyKind => true,
        NodeTestCKind::Document => kind == NodeKind::Document && test.document_element.as_ref().is_none_or(|e| matches_document_element(e, node)),
        NodeTestCKind::Element => kind == NodeKind::Element && named(),
        NodeTestCKind::Attribute => kind == NodeKind::Attribute && named(),
        NodeTestCKind::Pi => kind == NodeKind::ProcessingInstruction && test.pi_target.as_ref().is_none_or(|t| node.local_name() == t),
        NodeTestCKind::Comment => kind == NodeKind::Comment,
        NodeTestCKind::Text => kind == NodeKind::Text,
        NodeTestCKind::NamespaceNode => kind == NodeKind::Namespace,
    }
}
