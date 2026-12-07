//! The stylesheet a source document names for itself with an xml-stylesheet processing instruction ("Associating
//! Style Sheets with XML documents 1.0 (Second Edition)"; XSLT 3.0 section 3.12 shows it naming a stylesheet module
//! embedded in the document). Support for it is not required of a processor (section 3.12): a host asks for it.

use std::sync::Arc;

use super::compile::child_nodes;
use super::embedded::{embedded_module, stylesheet_module_at};
use crate::core::error::XPathError;
use crate::core::uri::{is_absolute, resolve_reference};
use crate::core::xmlchars::{is_char, is_name, is_name_char, is_whitespace};
use crate::tree::{Document, NodeKind};
use crate::xpath::resources::Resources;

/// The media types that say a stylesheet is XSLT: the registered one (XSLT 3.0 section 3.3), the one browsers took
/// before it was (section 3.12), and XML's own, which XSLT 1.0 gave for it (its section 2.7).
const XSLT_MEDIA_TYPES: &[&str] = &["application/xslt+xml", "text/xsl", "application/xml", "text/xml"];

/// The URI of the stylesheet source names for itself: the href - resolved against the document's base URI - of the
/// first xml-stylesheet processing instruction before the document element whose type is one of XSLT's and which
/// is no alternate. A processing instruction that is not as the Recommendation's section 3 says is none.
pub fn associated_stylesheet(source: &Arc<Document>) -> Option<String> {
    if source.node_count() == 0 || source.kind_of(0) != NodeKind::Document {
        return None;
    }
    for node in child_nodes(source, 0) {
        match source.kind_of(node) {
            NodeKind::Element => break,
            NodeKind::ProcessingInstruction if source.names().local(source.name_of(node).fp) == "xml-stylesheet" => {}
            _ => continue,
        }
        let Some(attributes) = pseudo_attributes(source.text_of(node)) else {
            continue;
        };
        let value = |name: &str| attributes.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str());
        // A media type may have parameters after it, and is matched whatever its case.
        let xslt = value("type").is_some_and(|t| {
            let t = t.split(';').next().unwrap_or_default().trim();
            XSLT_MEDIA_TYPES.iter().any(|m| m.eq_ignore_ascii_case(t))
        });
        if !xslt || value("alternate") == Some("yes") {
            continue;
        }
        if let Some(href) = value("href") {
            let base = source.base_uri();
            return Some(if is_absolute(href) || base.is_empty() { href.to_owned() } else { resolve_reference(href, base).unwrap_or_else(|| href.to_owned()) });
        }
    }
    None
}

/// The stylesheet module source names for itself (associated_stylesheet), None when it names none: one embedded in
/// source is taken from it, another is read through resources. Its base URI is the module's. XTSE0165 when what is
/// named cannot be had.
pub fn associated_module(source: &Arc<Document>, resources: &Resources) -> Result<Option<Arc<Document>>, XPathError> {
    let Some(uri) = associated_stylesheet(source) else {
        return Ok(None);
    };
    let (location, fragment) = uri.split_once('#').unwrap_or((&uri, ""));
    if !fragment.is_empty() && location == source.base_uri() {
        return embedded_module(source, fragment).map(Some);
    }
    stylesheet_module_at(&uri, source.base_uri(), resources).map(Some)
}

/// The pseudo-attributes of a processing instruction's content (name, value), as the Recommendation's section 3
/// parses them: PseudoAtt? (S PseudoAtt)* S?, each Name S? "=" S? and a quoted value. None when the content is not
/// that, or names a pseudo-attribute twice.
fn pseudo_attributes(content: &str) -> Option<Vec<(&str, String)>> {
    let mut out: Vec<(&str, String)> = Vec::new();
    let mut rest = content;
    loop {
        let next = rest.trim_start_matches(is_whitespace);
        if next.is_empty() {
            return Some(out);
        }
        if !out.is_empty() && next.len() == rest.len() {
            return None; // no whitespace after the pseudo-attribute before
        }
        let end = next.find(|c: char| !is_name_char(c)).unwrap_or(next.len());
        let name = &next[..end];
        if !is_name(name) || out.iter().any(|(n, _)| *n == name) {
            return None;
        }
        let quoted = next[end..].trim_start_matches(is_whitespace).strip_prefix('=')?.trim_start_matches(is_whitespace);
        let quote = quoted.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let close = quoted[1..].find(quote)? + 1;
        out.push((name, pseudo_value(&quoted[1..close])?));
        rest = &quoted[close + 1..];
    }
}

/// A pseudo-attribute's value with its character references and predefined entity references replaced; None for
/// "<", for another reference, and for a reference to what is no character of XML.
fn pseudo_value(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        match c {
            '<' => return None,
            '&' => {
                let end = rest.find(';')?;
                let reference = &rest[1..end];
                out.push(match reference {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let code = match reference.strip_prefix("#x") {
                            Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => u32::from_str_radix(hex, 16).ok()?,
                            Some(_) => return None,
                            None => {
                                let decimal = reference.strip_prefix('#').filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))?;
                                decimal.parse::<u32>().ok()?
                            }
                        };
                        char::from_u32(code).filter(|c| is_char(*c))?
                    }
                });
                rest = &rest[end + 1..];
            }
            _ => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    Some(out)
}
