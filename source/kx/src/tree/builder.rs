//! Builds a Document from Receiver events. Adjacent character data becomes one text node; empty character data
//! makes no node.

use std::sync::Arc;

use super::document::{AttributeEntry, Document, NameTable, NamespaceBinding, NodeKind, NodeName, PrefixCode, TreeNode};
use crate::core::error::XmlError;
use crate::xml::{DtdInfo, Name, NamespaceDecl, ParseOptions, Receiver, UnparsedEntity, parse_xml_bytes};

#[derive(Clone)]
struct Open {
    index: u32,
    last_child: u32,
}

/// Names a builder has looked up, with their codes: carried from tree to tree of one stream (tree::stream), whose
/// trees' tables each start from the one before, so that a code found once holds for the next. A short list, looked
/// through in order: no hash is computed for a name in it.
#[derive(Default)]
pub(crate) struct NameMemo {
    entries: Vec<(String, String, String, NodeName)>,
}

/// The most names a NameMemo holds.
const MEMO_ENTRIES: usize = 32;

/// What a builder leaves for the next of a run of like trees (tree::stream's cuts): its work buffers, emptied, and
/// how far its document's parts grew, which the next document's start out holding room for.
#[derive(Default)]
pub(crate) struct Leftovers {
    open: Vec<Open>,
    pending_text: String,
    held_space: String,
    nodes: usize,
    attributes: usize,
    text: usize,
}

/// What the spines of a stream (tree::stream) leave for the next ones: documents and open lists no longer used,
/// a few, whose buffers the next copies are made in.
#[derive(Default)]
pub(crate) struct SpineSpare {
    docs: Vec<Document>,
    opens: Vec<Vec<Open>>,
}

/// The most documents and open lists a SpineSpare keeps: as many as spines are held at once in most streams (a node's
/// and its children's).
const SPARE_SPINES: usize = 8;

impl SpineSpare {
    /// Keeps doc's buffers for a next spine while they are small and few (a spine much larger than the next is let
    /// go).
    pub(crate) fn keep(&mut self, doc: Document) {
        if self.docs.len() < SPARE_SPINES && doc.nodes.capacity() <= ROOM_NODES && doc.attributes.capacity() <= ROOM_NODES && doc.text.capacity() <= ROOM_BYTES {
            self.docs.push(doc);
        }
    }
}

/// The largest sizes Leftovers passes on as room to make (larger trees are not taken for the next one's shape), and
/// the largest work buffer kept.
const ROOM_NODES: usize = 4096;
const ROOM_BYTES: usize = 1 << 16;

pub struct TreeBuilder {
    doc: Document,
    /// Names looked up before, when the builder was given them (with_names_memo).
    memo: Option<NameMemo>,
    open: Vec<Open>,
    pending_text: String,
    /// The byte ranges of pending_text whose output escaping is disabled.
    pending_marks: Vec<(u32, u32)>,
    /// White space in element content that came when no text was pending: the start of a text node if characters
    /// follow it, and nothing otherwise.
    held_space: String,
    /// Offsets into the document's text are 32-bit: past 4GB the build fails.
    too_large: bool,
    /// The line given for the element that comes next (0: none).
    next_line: u32,
}

impl Default for TreeBuilder {
    fn default() -> Self {
        Self { doc: Document::new(), memo: None, open: Vec::new(), pending_text: String::new(), pending_marks: Vec::new(), held_space: String::new(), too_large: false, next_line: 0 }
    }
}

impl TreeBuilder {
    /// A builder whose document starts with names, a table other documents may share: a name in it is not entered
    /// again, and the table is copied only when a new one comes.
    pub(crate) fn with_names(names: Arc<NameTable>) -> Self {
        let mut b = Self::default();
        b.doc.names = names;
        b
    }

    /// TreeBuilder::with_names, with the names memo has: every code in it must be the same in names (names is the
    /// table they were found in, or one copied from it). The memo comes back with the document (into_parts).
    pub(crate) fn with_names_memo(names: Arc<NameTable>, memo: NameMemo) -> Self {
        let mut b = Self::with_names(names);
        b.memo = Some(memo);
        b
    }

    /// The builder, not yet given any event, takes over what another one left: its buffers, and room in the document
    /// for as much as that one's held.
    pub(crate) fn reuse(&mut self, left: Leftovers) {
        let Leftovers { open, pending_text, held_space, nodes, attributes, text } = left;
        (self.open, self.pending_text, self.held_space) = (open, pending_text, held_space);
        self.doc.nodes.reserve_exact(nodes);
        self.doc.attributes.reserve_exact(attributes);
        self.doc.text.reserve_exact(text);
    }

    /// What the builder leaves for the next of a run of like trees (TreeBuilder::reuse); its own buffers are left
    /// empty, so that only flushed text is in the document.
    pub(crate) fn leftovers(&mut self) -> Leftovers {
        let mut open = std::mem::take(&mut self.open);
        open.clear();
        let kept = |s: &mut String| {
            let mut s = std::mem::take(s);
            s.clear();
            if s.capacity() > ROOM_BYTES { String::new() } else { s }
        };
        let (pending_text, held_space) = (kept(&mut self.pending_text), kept(&mut self.held_space));
        let room = |n: usize, most: usize| if n > most { 0 } else { n };
        Leftovers {
            open,
            pending_text,
            held_space,
            nodes: room(self.doc.nodes.len(), ROOM_NODES),
            attributes: room(self.doc.attributes.len(), ROOM_NODES),
            text: room(self.doc.text.len(), ROOM_BYTES),
        }
    }

    /// The URI the document was retrieved from (its document-uri property); none unless set.
    pub fn set_document_uri(&mut self, uri: &str) {
        self.doc.document_uri = uri.to_owned();
    }

    /// What the document type declaration of the document parsed said, as far as the tree keeps it: the unparsed
    /// entities.
    pub fn set_dtd_info(&mut self, info: DtdInfo) {
        if !info.unparsed_entities.is_empty() {
            self.doc.unparsed_entities = Some(Arc::new(info.unparsed_entities));
        }
    }

    /// The document's unparsed entities: those of the document node it is a copy of.
    pub fn set_unparsed_entities(&mut self, entities: Option<Arc<Vec<UnparsedEntity>>>) {
        self.doc.unparsed_entities = entities;
    }

    /// The document built (call after end_document); XML-LIMIT past 4GB of text.
    pub fn take(self) -> Result<Arc<Document>, XmlError> {
        if self.too_large {
            return Err(XmlError::new("XML-LIMIT", "a document's text is limited to 4 GB", self.doc.base_uri.clone(), 1, 1));
        }
        Ok(Arc::new(self.doc))
    }

    /// The pending text made a node now (as the next markup would).
    pub(crate) fn flush(&mut self) {
        self.flush_text();
    }

    /// The index the next node added gets (call after flush).
    pub(crate) fn next_index(&self) -> u32 {
        self.doc.nodes.len() as u32
    }

    /// The document built so far, as it is (no limit checked): for a tree of part of a stream (tree::stream).
    pub(crate) fn into_document(self) -> Document {
        self.doc
    }

    /// A copy of the builder as it is, its document a document of its own (Document::copy_into: with room for as many
    /// more nodes, attributes and bytes of text, made in spare's buffers when it has some), with memo (whose codes
    /// must hold in its names, as with_names_memo says).
    pub(crate) fn fork_into(&self, spare: &mut SpineSpare, memo: Option<NameMemo>, nodes: usize, attributes: usize, text: usize) -> Self {
        let mut open = spare.opens.pop().unwrap_or_default();
        open.reserve_exact(self.open.len() + nodes);
        open.extend_from_slice(&self.open);
        Self {
            doc: self.doc.copy_into(spare.docs.pop(), nodes, attributes, text),
            memo,
            open,
            pending_text: self.pending_text.clone(),
            pending_marks: self.pending_marks.clone(),
            held_space: self.held_space.clone(),
            too_large: self.too_large,
            next_line: self.next_line,
        }
    }

    /// Gives spare the open list's buffer, when it is small, for the next fork_into: the builder is done with it.
    pub(crate) fn leave_open(&mut self, spare: &mut SpineSpare) {
        if spare.opens.len() < SPARE_SPINES && self.open.capacity() <= ROOM_NODES {
            let mut open = std::mem::take(&mut self.open);
            open.clear();
            spare.opens.push(open);
        }
    }

    /// Gives spare the builder's document and open list, when they are small, for the next fork_into: the builder is
    /// done with.
    pub(crate) fn leave(mut self, spare: &mut SpineSpare) {
        self.leave_open(spare);
        spare.keep(self.doc);
    }

    /// Whether the document's names are the table names (not a copy).
    pub(crate) fn shares_names(&self, names: &Arc<NameTable>) -> bool {
        Arc::ptr_eq(&self.doc.names, names)
    }

    /// TreeBuilder::into_document, and the memo the builder was given, with the names looked up since.
    pub(crate) fn into_parts(self) -> (Document, NameMemo) {
        (self.doc, self.memo.unwrap_or_default())
    }

    /// The bytes the document holds so far (Document::bytes), with the characters that are not in a node yet.
    pub(crate) fn bytes(&self) -> u64 {
        self.doc.bytes() + (self.pending_text.len() + self.held_space.len()) as u64
    }

    /// Appends text to the document's characters: (start, length).
    fn store(&mut self, text: &str) -> (u32, u32) {
        let start = self.doc.text.len();
        if start + text.len() > u32::MAX as usize {
            self.too_large = true;
            return (0, 0);
        }
        self.doc.text.push_str(text);
        (start as u32, text.len() as u32)
    }

    fn add_node(&mut self, kind: NodeKind, name: NodeName, text: &str) -> u32 {
        let (depth, parent) = match self.open.last() {
            Some(o) => (self.doc.nodes[o.index as usize].depth + 1, o.index),
            None => (0, Document::NONE),
        };
        let (text_start, text_length) = if text.is_empty() { (0, 0) } else { self.store(text) };
        let index = self.doc.nodes.len() as u32;
        self.doc.nodes.push(TreeNode {
            kind,
            depth,
            parent,
            next: Document::NONE,
            name,
            text_start,
            text_length,
            first_attribute: 0,
            attribute_count: 0,
            first_namespace: 0,
            namespace_count: 0,
        });
        if let Some(parent) = self.open.last_mut() {
            if parent.last_child != Document::NONE {
                self.doc.nodes[parent.last_child as usize].next = index;
            }
            parent.last_child = index;
        }
        index
    }

    /// A zero-length text node: one that only a transformation makes (XSLT 3.0 section 11.4), never inside an
    /// element it builds, where such a node is dropped (section 5.7.1).
    pub(crate) fn zero_length_text(&mut self) {
        self.flush_text();
        self.add_node(NodeKind::Text, NodeName::default(), "");
    }

    /// An attribute without a parent element (XSLT 3.0 section 11.3): the document holds it and no tree node.
    pub(crate) fn parentless_attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        let name = self.intern(name);
        let (value_start, value_length) = self.store(value);
        self.doc.attributes.push(AttributeEntry { name, element: Document::NONE, value_start, value_length, flags });
    }

    /// A namespace node without a parent element (section 11.7): the document holds its binding and no tree node.
    /// The prefix's code.
    pub(crate) fn parentless_namespace(&mut self, prefix: &str, uri: &str) -> PrefixCode {
        let binding = NamespaceBinding { prefix: self.doc.prefix_code(prefix), uri: self.doc.uri_code(uri) };
        self.doc.namespaces.push(binding);
        binding.prefix
    }

    /// Whether the tree's first node is an element with an xml:base attribute.
    pub(crate) fn root_has_xml_base(&self) -> bool {
        let Some(base) = self.doc.names.find(crate::xml::XML_NAMESPACE, "base") else {
            return false;
        };
        self.doc.nodes.first().is_some_and(|n| n.kind == NodeKind::Element && (n.first_attribute..n.first_attribute + n.attribute_count).any(|a| self.doc.attributes[a as usize].name.fp == base))
    }

    /// The base URI of a tree built without a document node (its root's, the start of its nodes').
    pub(crate) fn set_base_uri(&mut self, base_uri: &str) {
        self.doc.base_uri = base_uri.to_owned();
    }

    fn flush_text(&mut self) {
        self.held_space.clear();
        if self.pending_text.is_empty() {
            return;
        }
        // Taken out while it is stored, and put back empty unless large: its room is kept for the next text.
        let mut text = std::mem::take(&mut self.pending_text);
        let index = self.add_node(NodeKind::Text, NodeName::default(), &text);
        if !self.pending_marks.is_empty() {
            let node = &self.doc.nodes[index as usize];
            if node.text_length as usize == text.len() {
                let start = node.text_start;
                self.doc.unescaped.extend(self.pending_marks.iter().map(|&(a, b)| (start + a, start + b)));
            }
            self.pending_marks.clear();
        }
        if text.capacity() <= ROOM_BYTES {
            text.clear();
            self.pending_text = text;
        }
    }

    /// The white space held becomes the start of the pending text.
    fn take_held_space(&mut self) {
        if !self.held_space.is_empty() {
            self.pending_text.push_str(&self.held_space);
            self.held_space.clear();
        }
    }

    fn intern(&mut self, name: Name<'_>) -> NodeName {
        if let Some(memo) = &self.memo
            && let Some((_, _, _, code)) = memo.entries.iter().find(|(p, u, l, _)| l == name.local && u == name.uri && p == name.prefix)
        {
            return *code;
        }
        let code = NodeName { fp: self.doc.name_code(name.uri, name.local), prefix: self.doc.prefix_code(name.prefix) };
        if let Some(memo) = &mut self.memo
            && memo.entries.len() < MEMO_ENTRIES
        {
            memo.entries.push((name.prefix.to_owned(), name.uri.to_owned(), name.local.to_owned(), code));
        }
        code
    }
}

impl Receiver for TreeBuilder {
    fn start_document(&mut self, base_uri: &str) {
        self.doc.base_uri = base_uri.to_owned();
        let index = self.add_node(NodeKind::Document, NodeName::default(), "");
        self.open.push(Open { index, last_child: Document::NONE });
    }

    fn element_line(&mut self, line: u32) {
        self.next_line = line;
    }

    fn end_document(&mut self) {
        self.flush_text();
        self.open.pop();
    }

    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        self.flush_text();
        let name = self.intern(name);
        let index = self.add_node(NodeKind::Element, name, "");
        if self.next_line != 0 {
            self.doc.lines.push((index, self.next_line));
            self.next_line = 0;
        }
        let first_namespace = self.doc.namespaces.len() as u32;
        for d in declared_here {
            let binding = NamespaceBinding { prefix: self.doc.prefix_code(&d.prefix), uri: self.doc.uri_code(&d.uri) };
            self.doc.namespaces.push(binding);
        }
        let node = &mut self.doc.nodes[index as usize];
        node.first_namespace = first_namespace;
        node.namespace_count = declared_here.len() as u32;
        node.first_attribute = self.doc.attributes.len() as u32;
        self.open.push(Open { index, last_child: Document::NONE });
    }

    fn entity_base(&mut self, uri: &str) {
        if let Some(o) = self.open.last() {
            self.doc.entity_bases.push((o.index, uri.into()));
        }
    }

    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        let element = self.open.last().map_or(0, |o| o.index);
        let name = self.intern(name);
        let (value_start, value_length) = self.store(value);
        self.doc.attributes.push(AttributeEntry { name, element, value_start, value_length, flags });
        self.doc.nodes[element as usize].attribute_count += 1;
    }

    fn end_start_tag(&mut self) {}

    fn end_element(&mut self) {
        self.flush_text();
        self.open.pop();
    }

    fn characters(&mut self, text: &str) {
        if !text.is_empty() {
            self.take_held_space();
        }
        self.pending_text.push_str(text);
    }

    fn element_content_whitespace(&mut self, text: &str) {
        if self.pending_text.is_empty() {
            self.held_space.push_str(text);
        } else {
            self.pending_text.push_str(text);
        }
    }

    fn characters_unescaped(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.take_held_space();
        let start = self.pending_text.len();
        self.pending_text.push_str(text);
        // Offsets past 4GB fail the build (store), so the ones kept here are only read below that.
        let (start, end) = (start as u32, self.pending_text.len() as u32);
        match self.pending_marks.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => self.pending_marks.push((start, end)),
        }
    }

    fn comment(&mut self, text: &str) {
        self.flush_text();
        self.add_node(NodeKind::Comment, NodeName::default(), text);
    }

    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.flush_text();
        let name = NodeName { fp: self.doc.name_code("", target), prefix: 0 };
        self.add_node(NodeKind::ProcessingInstruction, name, data);
    }

    fn instruction_entity_base(&mut self, uri: &str) {
        if let Some(last) = self.doc.nodes.len().checked_sub(1) {
            self.doc.entity_bases.push((last as u32, uri.into()));
        }
    }
}

/// Parses bytes (any encoding parse_xml_bytes knows) into a Document.
pub fn parse_document(bytes: &[u8], options: &ParseOptions) -> Result<Arc<Document>, XmlError> {
    let mut builder = TreeBuilder::default();
    let info = parse_xml_bytes(bytes, options, &mut builder)?;
    builder.set_dtd_info(info);
    builder.take()
}

/// parse_document for a document retrieved from document_uri (its document-uri property: fn:doc's result).
pub fn parse_document_at(bytes: &[u8], options: &ParseOptions, document_uri: &str) -> Result<Arc<Document>, XmlError> {
    let mut builder = TreeBuilder::default();
    builder.set_document_uri(document_uri);
    let info = parse_xml_bytes(bytes, options, &mut builder)?;
    builder.set_dtd_info(info);
    builder.take()
}
