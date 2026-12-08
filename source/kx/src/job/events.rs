//! The principal result of a transformation as the events of a tree, for a host that builds its own tree from it:
//! what shape the result has, and its nodes in document order.

use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::serialize::emit_subtree_ticked;
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::item::Item;
use crate::xml::{Name, NamespaceDecl, Receiver};

/// What the principal result holds at its top - the children of its document node, or the nodes of the sequence
/// when it is not built into a tree. White space there, comments and processing instructions do not count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One element: a document a host can take as one.
    OneElement,
    /// No element and no text.
    Empty,
    /// Text that is not white space, whatever else.
    TextAtTop,
    /// Two elements or more.
    ManyElements,
    /// An item that is no node of a tree: an atomic value, a map, an array, a function, or an attribute or
    /// namespace node on its own.
    NotATree,
}

/// One node at the top: what it adds to the count of elements, and whether it is text that counts.
fn look(doc: &Document, i: u32, elements: &mut usize, text: &mut bool) {
    match doc.kind_of(i) {
        NodeKind::Element => *elements += 1,
        NodeKind::Text => *text = *text || !doc.text_of(i).chars().all(xmlchars::is_whitespace),
        _ => {}
    }
}

/// The node of an item that has events: None for what Shape::NotATree names.
fn tree_node(item: &Item) -> Option<&NodeRef> {
    match item {
        Item::Node(node) if !matches!(node.kind(), NodeKind::Attribute | NodeKind::Namespace) => Some(node),
        _ => None,
    }
}

pub fn shape(principal: &[Item]) -> Shape {
    let (mut elements, mut text) = (0, false);
    for item in principal {
        let Some(node) = tree_node(item) else {
            return Shape::NotATree;
        };
        if node.kind() == NodeKind::Document {
            let mut child = node.doc.first_child_of(node.index);
            while child != Document::NONE {
                look(&node.doc, child, &mut elements, &mut text);
                child = node.doc.next_sibling_of(child);
            }
        } else {
            look(&node.doc, node.index, &mut elements, &mut text);
        }
    }
    match (text, elements) {
        (true, _) => Shape::TextAtTop,
        (false, 0) => Shape::Empty,
        (false, 1) => Shape::OneElement,
        (false, _) => Shape::ManyElements,
    }
}

/// The principal result's nodes to receiver in document order, whatever its shape: every node of each tree but
/// the document nodes (neither start_document nor end_document is called), so the comments, the processing
/// instructions and the white space beside a root element too. An element that is an item of its own is given the
/// namespaces in scope on it. tick is called for each node, and its error ends the events. KXIO0003, before any
/// event, for a result that is Shape::NotATree. Never recursive.
pub fn emit(principal: &[Item], receiver: &mut dyn Receiver, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<(), XPathError> {
    if principal.iter().any(|item| tree_node(item).is_none()) {
        return Err(XPathError::new("KXIO0003", "the result holds an item that is no node of a tree: it has no events"));
    }
    let mut events = WithoutXml(receiver);
    for node in principal.iter().filter_map(tree_node) {
        emit_subtree_ticked(&node.doc, node.index, &mut events, tick)?;
    }
    Ok(())
}

/// A receiver's events without the declaration of the xml prefix, which every element has in scope and no host is
/// to be told: all else goes on as it comes.
struct WithoutXml<'a>(&'a mut dyn Receiver);

impl Receiver for WithoutXml<'_> {
    fn start_document(&mut self, base_uri: &str) {
        self.0.start_document(base_uri);
    }
    fn end_document(&mut self) {
        self.0.end_document();
    }
    fn element_line(&mut self, line: u32) {
        self.0.element_line(line);
    }
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        if declared_here.iter().any(|d| d.prefix == "xml") {
            let kept: Vec<NamespaceDecl> = declared_here.iter().filter(|d| d.prefix != "xml").map(|d| NamespaceDecl { prefix: d.prefix.clone(), uri: d.uri.clone() }).collect();
            self.0.start_element(name, &kept);
        } else {
            self.0.start_element(name, declared_here);
        }
    }
    fn entity_base(&mut self, uri: &str) {
        self.0.entity_base(uri);
    }
    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        self.0.attribute(name, value, flags);
    }
    fn end_start_tag(&mut self) {
        self.0.end_start_tag();
    }
    fn end_element(&mut self) {
        self.0.end_element();
    }
    fn characters(&mut self, text: &str) {
        self.0.characters(text);
    }
    fn element_content_whitespace(&mut self, text: &str) {
        self.0.element_content_whitespace(text);
    }
    fn characters_unescaped(&mut self, text: &str) {
        self.0.characters_unescaped(text);
    }
    fn comment(&mut self, text: &str) {
        self.0.comment(text);
    }
    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.0.processing_instruction(target, data);
    }
    fn instruction_entity_base(&mut self, uri: &str) {
        self.0.instruction_entity_base(uri);
    }
}
