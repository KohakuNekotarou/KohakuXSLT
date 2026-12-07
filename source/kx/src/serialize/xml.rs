//! Nodes of a Document delivered as Receiver events, and a single node serialized with the XML output method.

use super::encoding::Encoding;
use super::markup::MarkupWriter;
use super::params::{Method, SerializationParams};
use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind, NodeRef, in_scope_bindings};
use crate::xml::{Name, NamespaceDecl, Receiver};

#[derive(Clone, Debug, Default)]
pub struct SerializeOptions {
    pub omit_xml_declaration: bool,
}

/// The subtree at `root` (a document or an element) as events, in document order, closing elements as the depth
/// comes back up; never recursive. An element delivered as the root carries the namespaces it has in scope.
pub fn emit_subtree(doc: &Document, root: u32, out: &mut dyn Receiver) {
    let _ = emit_subtree_ticked(doc, root, out, &mut || Ok(()));
}

/// emit_subtree, calling tick for each node (time limits, cancellation); its error ends the walk.
pub fn emit_subtree_ticked(doc: &Document, root: u32, out: &mut dyn Receiver, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<(), XPathError> {
    let names = doc.names();
    let mut open: Vec<u32> = Vec::new();
    let root_depth = doc.depth_of(root);
    let mut j = root;
    while (j as usize) < doc.node_count() && (j == root || doc.depth_of(j) > root_depth) {
        tick()?;
        while open.last().is_some_and(|&o| doc.depth_of(o) >= doc.depth_of(j)) {
            out.end_element();
            open.pop();
        }
        match doc.kind_of(j) {
            NodeKind::Element => {
                let bindings = if j == root {
                    in_scope_bindings(doc, j) // what it inherits must come with it
                } else {
                    let first = doc.first_namespace_of(j);
                    (first..first + doc.namespace_count_of(j)).map(|n| doc.namespace_declaration(n)).collect()
                };
                let declared: Vec<NamespaceDecl> =
                    bindings.iter().map(|b| NamespaceDecl { prefix: names.prefix(b.prefix).to_owned(), uri: names.uri_text(b.uri).to_owned() }).collect();
                let n = doc.name_of(j);
                out.start_element(Name { prefix: names.prefix(n.prefix), uri: names.uri(n.fp), local: names.local(n.fp) }, &declared);
                // The root's base URI is the business of where it goes.
                if j != root
                    && let Some(uri) = doc.entity_base_of(j)
                {
                    out.entity_base(uri);
                }
                let a0 = doc.first_attribute_of(j);
                for a in a0..a0 + doc.attribute_count_of(j) {
                    let an = doc.attribute_name(a);
                    out.attribute(Name { prefix: names.prefix(an.prefix), uri: names.uri(an.fp), local: names.local(an.fp) }, doc.attribute_value(a), doc.attribute_flags(a));
                }
                out.end_start_tag();
                open.push(j);
            }
            NodeKind::Text => emit_text(doc, j, out),
            NodeKind::Comment => out.comment(doc.text_of(j)),
            NodeKind::ProcessingInstruction => out.processing_instruction(names.local(doc.name_of(j).fp), doc.text_of(j)),
            _ => {} // the document node itself writes nothing
        }
        j += 1;
    }
    while open.pop().is_some() {
        out.end_element();
    }
    Ok(())
}

/// Text node i as characters, the ones whose output escaping is disabled as such.
pub(crate) fn emit_text(doc: &Document, i: u32, out: &mut dyn Receiver) {
    doc.text_runs(i, |text, unescaped| if unescaped { out.characters_unescaped(text) } else { out.characters(text) });
}

/// A node serialized with the XML output method and the default parameters (an XML declaration unless omitted): a
/// document, an element and its subtree, or a text, comment or processing instruction (an attribute or namespace
/// node: its value).
pub fn serialize_node(node: &NodeRef, options: &SerializeOptions) -> String {
    let params = SerializationParams { omit_xml_declaration: options.omit_xml_declaration, ..SerializationParams::default() };
    let mut out = super::xml_declaration(&params);
    let mut writer = MarkupWriter::new(&mut out, &params, Encoding::Unicode, Method::Xml);
    let doc = &node.doc;
    match node.kind() {
        NodeKind::Document => emit_subtree(doc, 0, &mut writer),
        NodeKind::Element => emit_subtree(doc, node.index, &mut writer),
        NodeKind::Text => emit_text(doc, node.index, &mut writer),
        NodeKind::Comment => writer.comment(doc.text_of(node.index)),
        NodeKind::ProcessingInstruction => writer.processing_instruction(doc.names().local(doc.name_of(node.index).fp), doc.text_of(node.index)),
        _ => writer.characters(&node.string_value()),
    }
    writer.end_document();
    // With UTF-8 and no character maps the one thing that can fail is a character XML 1.0 has not (from an XML 1.1
    // document); it is written as a character reference all the same.
    let _ = writer.finish();
    out
}
