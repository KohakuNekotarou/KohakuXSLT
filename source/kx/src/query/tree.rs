//! A tree the host builds - elements, attributes and text, without namespaces - each of its nodes numbered by the
//! host (HostTreeBuilder), and the tree with those numbers (HostTree): what the host's XPath evaluates over.

use std::collections::HashSet;
use std::sync::Arc;

use crate::core::xmlchars::is_ncname;
use crate::tree::{Document, NodeKind, NodeRef, TreeBuilder};
use crate::xml::{Name, Receiver};

/// A mistake in building a host tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostTreeError {
    pub message: String,
}

impl HostTreeError {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

/// The name of an element or attribute: an NCName, in no namespace.
fn host_name(name: &str) -> Result<Name<'_>, HostTreeError> {
    if !is_ncname(name) {
        return Err(HostTreeError::new(format!("'{name}' is not a name without a prefix (an NCName)")));
    }
    Ok(Name { prefix: "", uri: "", local: name })
}

/// Builds a HostTree from the host's events, in document order: a document node, numbered document_id, and under it
/// elements and text, any number of each. An element's attributes come right after it starts. Adjacent text is one
/// node, numbered by its first part that has characters; text without characters makes no node.
pub struct HostTreeBuilder {
    builder: TreeBuilder,
    document_id: u64,
    /// The elements started and not yet ended.
    open: usize,
    /// Whether the last element started has had no content yet: its attributes may still come.
    in_start_tag: bool,
    /// The names of the attributes given that element so far.
    attribute_names: HashSet<String>,
    /// The numbers of the elements, the text nodes and the attributes, in the order they were made.
    element_ids: Vec<u64>,
    text_ids: Vec<u64>,
    attribute_ids: Vec<u64>,
    /// The number of the text being gathered, once a part of it has characters.
    pending_text: Option<u64>,
}

impl HostTreeBuilder {
    pub fn new(document_id: u64) -> Self {
        let mut builder = TreeBuilder::default();
        builder.start_document("");
        Self {
            builder,
            document_id,
            open: 0,
            in_start_tag: false,
            attribute_names: HashSet::new(),
            element_ids: Vec::new(),
            text_ids: Vec::new(),
            attribute_ids: Vec::new(),
            pending_text: None,
        }
    }

    /// Ends the start tag of the last element started, if its content has not begun.
    fn close_start_tag(&mut self) {
        if self.in_start_tag {
            self.builder.end_start_tag();
            self.in_start_tag = false;
            self.attribute_names.clear();
        }
    }

    /// The text gathered so far becomes a node (the builder makes it when the next node starts or one ends).
    fn end_text(&mut self) {
        if let Some(id) = self.pending_text.take() {
            self.text_ids.push(id);
        }
    }

    pub fn start_element(&mut self, name: &str, id: u64) -> Result<(), HostTreeError> {
        let name = host_name(name)?;
        self.close_start_tag();
        self.end_text();
        self.builder.start_element(name, &[]);
        self.element_ids.push(id);
        self.open += 1;
        self.in_start_tag = true;
        Ok(())
    }

    /// An attribute of the last element started, before any of its content; one of each name.
    pub fn attribute(&mut self, name: &str, value: &str, id: u64) -> Result<(), HostTreeError> {
        if !self.in_start_tag {
            return Err(HostTreeError::new(format!("the attribute '{name}' does not come right after its element starts")));
        }
        let qname = host_name(name)?;
        if self.attribute_names.contains(name) {
            return Err(HostTreeError::new(format!("the element has an attribute named '{name}' already")));
        }
        self.builder.attribute(qname, value, 0);
        self.attribute_ids.push(id);
        self.attribute_names.insert(name.to_owned());
        Ok(())
    }

    /// Characters - any, as they are - in the element open, or under the document node.
    pub fn text(&mut self, text: &str, id: u64) -> Result<(), HostTreeError> {
        self.close_start_tag();
        if !text.is_empty() {
            self.pending_text.get_or_insert(id);
            self.builder.characters(text);
        }
        Ok(())
    }

    pub fn end_element(&mut self) -> Result<(), HostTreeError> {
        if self.open == 0 {
            return Err(HostTreeError::new("end_element with no element open"));
        }
        self.close_start_tag();
        self.end_text();
        self.builder.end_element();
        self.open -= 1;
        Ok(())
    }

    /// The tree, every element ended; its nodes numbered in the order they were made.
    pub fn finish(mut self) -> Result<HostTree, HostTreeError> {
        if self.open > 0 {
            return Err(HostTreeError::new(format!("{} element(s) not ended", self.open)));
        }
        self.end_text();
        self.builder.end_document();
        let document = self.builder.take().map_err(|e| HostTreeError::new(e.describe()))?;
        let mismatch = || HostTreeError::new("the tree and the numbers given do not agree");
        let (mut elements, mut texts) = (self.element_ids.into_iter(), self.text_ids.into_iter());
        let mut node_ids = Vec::with_capacity(document.node_count());
        for i in 0..document.node_count() as u32 {
            node_ids.push(match document.kind_of(i) {
                NodeKind::Document => self.document_id,
                NodeKind::Element => elements.next().ok_or_else(mismatch)?,
                NodeKind::Text => texts.next().ok_or_else(mismatch)?,
                _ => return Err(mismatch()),
            });
        }
        if elements.next().is_some() || texts.next().is_some() || self.attribute_ids.len() != document.attributes.len() {
            return Err(mismatch());
        }
        Ok(HostTree { document, node_ids: node_ids.into(), attribute_ids: self.attribute_ids.into() })
    }
}

/// A tree the host built, with the host's number of each node.
#[derive(Clone)]
pub struct HostTree {
    document: Arc<Document>,
    /// By the node's place in the document (its index): the document node, elements and text.
    node_ids: Arc<[u64]>,
    /// By the attribute's place in the document.
    attribute_ids: Arc<[u64]>,
}

impl HostTree {
    /// The document node.
    pub fn root(&self) -> NodeRef {
        NodeRef::root(&self.document)
    }

    /// The host's number of a node of this tree; None for a node of another tree, or a namespace node.
    pub fn id_of(&self, node: &NodeRef) -> Option<u64> {
        if !Arc::ptr_eq(&node.doc, &self.document) {
            return None;
        }
        match node.slot {
            -1 => self.node_ids.get(node.index as usize).copied(),
            slot if slot >= 0 => self.attribute_ids.get(slot as usize).copied(),
            _ => None,
        }
    }

    pub fn document(&self) -> &Arc<Document> {
        &self.document
    }
}
