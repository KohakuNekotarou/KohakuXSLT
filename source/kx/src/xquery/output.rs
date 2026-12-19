//! A main module's output declarations (XQuery 3.1 section 2.2.4) made into serialization parameters.

use crate::core::error::XPathError;
use crate::core::uri::resolve_reference;
use crate::serialize::SerializationParams;
use crate::tree::{NodeRef, TreeBuilder};
use crate::xml::{Name, NamespaceDecl, Receiver};
use crate::xpath::StaticContext;
use crate::xpath::resources::Resources;

/// The serialization parameters of the output declarations (local name, value), in order: parameter-document first
/// (XQST0119 when it cannot be read as a document, XQST0115 for what it holds that is wrong), then the others over
/// it. QName values are resolved by sc's namespaces, an unprefixed one in the default element namespace.
pub(crate) fn output_params(declared: &[(String, String)], sc: &StaticContext, resources: &Resources) -> Result<SerializationParams, XPathError> {
    // The XML declaration is written unless omitted (implementation-defined; as XSLT's default).
    let mut params = SerializationParams { omit_xml_declaration: false, ..SerializationParams::default() };
    if let Some((_, href)) = declared.iter().find(|(n, _)| n == "parameter-document") {
        let href = href.trim();
        let uri = resolve_reference(href, &sc.base_uri).unwrap_or_else(|| href.to_owned());
        let doc = resources.load_document(&uri, &sc.base_uri).map_err(|why| XPathError::new("XQST0119", format!("the parameter document {uri} cannot be read: {why}")))?;
        params.apply_element(&NodeRef::document_element(&doc)).map_err(|e| XPathError::new("XQST0115", format!("the parameter document {uri}: {}", e.message)))?;
    }
    // An element with the query's namespaces in scope, for the QNames of the values.
    let mut builder = TreeBuilder::default();
    builder.start_document("");
    let mut scope: Vec<NamespaceDecl> = sc.namespaces.iter().filter(|(p, _)| !p.is_empty() && *p != "xml").map(|(p, u)| NamespaceDecl { prefix: p.clone(), uri: u.clone() }).collect();
    scope.push(NamespaceDecl { prefix: String::new(), uri: sc.default_element_namespace.clone() });
    builder.start_element(Name { prefix: "", uri: "", local: "output" }, &scope);
    builder.end_start_tag();
    builder.end_element();
    builder.end_document();
    let doc = builder.take().map_err(|e| XPathError::new("KXIE0001", e.describe()))?;
    let element = NodeRef::document_element(&doc).index;
    // A value the parameter does not take: SEPM0016 (Serialization 3.1 section 3).
    for (name, value) in declared.iter().filter(|(n, _)| n != "parameter-document") {
        params.set_lexical(&doc, element, name, value).map_err(|e| if e.code == "SEPM0017" { XPathError::new("SEPM0016", e.message) } else { e })?;
    }
    // The html method's version, given without html-version, is the HTML version (as xsl:output's).
    let declares = |n: &str| declared.iter().any(|(d, _)| d == n);
    if params.method == crate::serialize::params::Method::Html && declares("version") && !declares("html-version") {
        params.html_version = None;
    }
    Ok(params)
}
