//! Writing results out: XSLT and XQuery Serialization 3.1 - its parameters (`params`), sequence normalization
//! (`normalize`) and the six output methods (`markup` for xml, xhtml and html, with `html`'s tables; `text`, `json`,
//! `adaptive`). Independent of XPath: fn:serialize and XSLT's outputs both call `serialize`.

pub mod adaptive;
mod chars;
pub mod encoding;
pub mod html;
pub mod json;
pub mod markup;
pub mod normalize;
pub mod params;
pub mod text;
pub mod xml;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_params;

pub use params::{ExpandedName, Method, SerializationParams};
pub use xml::{SerializeOptions, emit_subtree, emit_subtree_ticked, serialize_node};

use crate::core::error::XPathError;
use crate::tree::NodeKind;
use crate::xdm::item::Item;
use crate::xml::Receiver;
use encoding::Encoding;
use markup::MarkupWriter;
use normalize::{Normal, normalize};

/// The XML declaration the parameters ask for, or "".
pub(crate) fn xml_declaration(params: &SerializationParams) -> String {
    if params.omit_xml_declaration {
        return String::new();
    }
    let standalone = match params.standalone {
        Some(true) => " standalone=\"yes\"",
        Some(false) => " standalone=\"no\"",
        None => "",
    };
    format!("<?xml version=\"{}\" encoding=\"{}\"{standalone}?>", params.version, params.encoding.to_ascii_uppercase())
}

/// The normalized sequence written with a markup output method (xml). SEPM0004 when a document type declaration
/// or a standalone declaration is asked for something that is not a document: text, or more than one element, at
/// the top.
pub fn write_markup(items: &[Normal], params: &SerializationParams, method: Method, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<String, XPathError> {
    if method != Method::Html && (params.doctype_system.is_some() || params.standalone.is_some()) {
        let elements = items.iter().filter(|i| matches!(i, Normal::Node(n) if n.kind() == NodeKind::Element)).count();
        if elements > 1 || items.iter().any(|i| matches!(i, Normal::Text(_) | Normal::Unescaped(_))) {
            return Err(XPathError::new("SEPM0004", "doctype-system and standalone need a single element and no text at the top"));
        }
    }
    let encoding = Encoding::from_name(&params.encoding)?;
    let mut out = if method == Method::Html { String::new() } else { xml_declaration(params) };
    let mut writer = MarkupWriter::new(&mut out, params, encoding, method);
    writer.start_document("");
    for item in items {
        tick()?;
        match item {
            Normal::Text(text) => writer.characters(text),
            Normal::Unescaped(text) => writer.characters_unescaped(text),
            Normal::Node(node) => {
                let doc = &node.doc;
                match node.kind() {
                    NodeKind::Element => emit_subtree_ticked(doc, node.index, &mut writer, tick)?,
                    NodeKind::Comment => writer.comment(doc.text_of(node.index)),
                    NodeKind::ProcessingInstruction => writer.processing_instruction(doc.names().local(doc.name_of(node.index).fp), doc.text_of(node.index)),
                    _ => {}
                }
            }
        }
    }
    writer.end_document();
    writer.finish()?;
    Ok(out)
}

/// items serialized as params ask (Serialization 3.1): the string the serializer writes before the encoding
/// stage. tick is called as the work goes on (time limits, cancellation).
pub fn serialize(items: &[Item], params: &SerializationParams, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<String, XPathError> {
    params.check()?;
    match params.method {
        method @ (Method::Xml | Method::Xhtml | Method::Html) => {
            let normal = normalize(items, params.item_separator.as_deref(), tick)?;
            write_markup(&normal, params, method, tick)
        }
        Method::Text => {
            let normal = normalize(items, params.item_separator.as_deref(), tick)?;
            text::write_text(&normal, params, Encoding::from_name(&params.encoding)?, tick)
        }
        Method::Json => json::write_json(items, params, Encoding::from_name(&params.encoding)?, tick),
        Method::Adaptive => adaptive::write_adaptive(items, params, Encoding::from_name(&params.encoding)?, tick),
    }
}
