//! The version a stylesheet says it is written for, for a host that sends some versions elsewhere.

use super::JobError;
use super::read::{self, Reading};
use crate::api::Host;
use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind};
use crate::xpath::{DynamicContext, Limits};
use crate::xslt::XSLT_NAMESPACE;

/// The most bytes the reading of a stylesheet for its version may make.
const VERSION_BYTES: u64 = 256 << 20;

/// The version of the stylesheet module in the file at path, as it is written but for white space around it: the
/// version attribute of an xsl:stylesheet, xsl:transform or xsl:package, the xsl:version attribute of a simplified
/// stylesheet's literal result element. XTSE0165 for a document that is no stylesheet module, XTSE0010 for one
/// that does not say its version; the errors of reading as a job's.
pub fn stylesheet_version(path: &str, host: &Host) -> Result<String, JobError> {
    let mut dc = DynamicContext::default();
    dc.limits = Limits { max_bytes: VERSION_BYTES, ..Limits::default() };
    dc.begin_outer()?;
    let read = read::file(&mut dc, host, path, Reading::Stylesheet);
    dc.end_outer();
    let (doc, uri) = read?;
    Ok(version_of(&doc, &uri)?)
}

fn version_of(doc: &Document, uri: &str) -> Result<String, XPathError> {
    let mut root = doc.first_child_of(0);
    while root != Document::NONE && doc.kind_of(root) != NodeKind::Element {
        root = doc.next_sibling_of(root);
    }
    if root == Document::NONE {
        return Err(XPathError::new("XTSE0165", format!("{uri} holds no stylesheet module")));
    }
    let names = doc.names();
    let name = doc.name_of(root);
    let module = names.uri(name.fp) == XSLT_NAMESPACE && matches!(names.local(name.fp), "stylesheet" | "transform" | "package");
    // A literal result element says it in the XSLT namespace, the elements of XSLT in none.
    let said_in = if module { "" } else { XSLT_NAMESPACE };
    let first = doc.first_attribute_of(root);
    let version = (first..first + doc.attribute_count_of(root)).find(|&a| {
        let attribute = doc.attribute_name(a);
        names.uri(attribute.fp) == said_in && names.local(attribute.fp) == "version"
    });
    match version {
        Some(a) => Ok(doc.attribute_value(a).trim_matches(crate::core::xmlchars::is_whitespace).to_owned()),
        None if module => Err(XPathError::new("XTSE0010", format!("the stylesheet module {uri} does not say its version"))),
        None => Err(XPathError::new("XTSE0165", format!("{uri} is not a stylesheet module"))),
    }
}
