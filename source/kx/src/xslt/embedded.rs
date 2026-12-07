//! Embedded stylesheet modules (XSLT 3.0 section 3.12): a stylesheet module whose outermost element is not the
//! outermost element of its document. A URI reference names one by a fragment identifier (section 3.11.1), which
//! here is the ID of the element (an attribute its document type declaration declares an ID, or xml:id); the module
//! is then a document of its own, so that nothing around it in its document counts but the namespaces in scope and
//! the base URI.

use std::sync::Arc;

use super::compile::static_error;
use crate::core::error::XPathError;
use crate::core::xmlchars::is_ncname;
use crate::tree::{Document, NodeRef};
use crate::xpath::fn_doc::node_base_uri;
use crate::xpath::resources::Resources;

/// The stylesheet module that uri (absolute; static_base for the resolver) names: the document there or, with a
/// fragment identifier, the module embedded in it (embedded_module). XTSE0165 when there is none to be had.
pub fn stylesheet_module_at(uri: &str, static_base: &str, resources: &Resources) -> Result<Arc<Document>, XPathError> {
    let (location, fragment) = uri.split_once('#').unwrap_or((uri, ""));
    let doc = resources.load_document(location, static_base).map_err(|why| static_error("XTSE0165", format!("the module {location} cannot be read: {why}")))?;
    if fragment.is_empty() { Ok(doc) } else { embedded_module(&doc, fragment) }
}

/// The element of container whose ID is the fragment identifier (percent-encoded as in a URI; the first element when
/// several have the ID), as a document of its own: the element is its outermost, with the namespaces in scope, and
/// its base URI is what the element's was. XTSE0165 when no element has the ID.
pub fn embedded_module(container: &Arc<Document>, fragment: &str) -> Result<Arc<Document>, XPathError> {
    let id = percent_decoded(fragment).filter(|id| is_ncname(id));
    let Some(element) = id.and_then(|id| container.id_index().element_with_id(&id)) else {
        return Err(static_error("XTSE0165", format!("no element of {} has the ID {fragment}", container.base_uri())));
    };
    let parent = NodeRef::node(container, container.parent_of(element));
    let base = node_base_uri(&parent, &mut || Ok(()))?.unwrap_or_default();
    Ok(Arc::new(container.subtree(element, &base)))
}

/// text with each %XX as the octet it stands for; None when one is cut short or the octets are not UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let mut octets = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&b, after)) = rest.split_first() {
        if b == b'%' {
            let digits = std::str::from_utf8(after.get(..2)?).ok().filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))?;
            octets.push(u8::from_str_radix(digits, 16).ok()?);
            rest = &after[2..];
        } else {
            octets.push(b);
            rest = after;
        }
    }
    String::from_utf8(octets).ok()
}
