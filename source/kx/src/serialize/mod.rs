//! Writing results out: XSLT and XQuery Serialization 3.1 - its parameters (`params`), sequence normalization
//! (`normalize`) and the output methods. Independent of XPath: fn:serialize and XSLT's outputs both call
//! `serialize`.

pub mod encoding;
pub mod normalize;
pub mod params;
pub mod xml;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_params;

pub use params::{ExpandedName, Method, SerializationParams};
pub use xml::{SerializeOptions, XmlSerializer, emit_subtree, serialize_node};

use crate::core::error::XPathError;
use crate::tree::NodeKind;
use crate::xdm::item::Item;
use crate::xml::Receiver;
use normalize::{Normal, normalize};

/// The XML declaration the parameters ask for, or "".
fn xml_declaration(params: &SerializationParams) -> String {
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

/// The normalized sequence written with the XML output method.
fn write_xml(items: &[Normal], params: &SerializationParams, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<String, XPathError> {
    let mut out = xml_declaration(params);
    let mut writer = XmlSerializer::new(&mut out, &SerializeOptions { omit_xml_declaration: true });
    for item in items {
        tick()?;
        match item {
            Normal::Text(text) => writer.characters(text),
            Normal::Node(node) => {
                let doc = &node.doc;
                match node.kind() {
                    NodeKind::Element => emit_subtree(doc, node.index, &mut writer),
                    NodeKind::Comment => writer.comment(doc.text_of(node.index)),
                    NodeKind::ProcessingInstruction => writer.processing_instruction(doc.names().local(doc.name_of(node.index).fp), doc.text_of(node.index)),
                    _ => {}
                }
            }
        }
    }
    writer.end_document();
    Ok(out)
}

/// items serialized as params ask (Serialization 3.1): the string the serializer writes before the encoding
/// stage. tick is called as the work goes on (time limits, cancellation).
pub fn serialize(items: &[Item], params: &SerializationParams, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<String, XPathError> {
    params.check()?;
    match params.method {
        Method::Xml => {
            let normal = normalize(items, params.item_separator.as_deref(), tick)?;
            write_xml(&normal, params, tick)
        }
        other => Err(XPathError::new("KXNI0001", format!("the {other:?} output method is not implemented yet"))),
    }
}
