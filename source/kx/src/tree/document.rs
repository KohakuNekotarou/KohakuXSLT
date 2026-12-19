//! A parsed (or constructed) document: an XDM tree held in arrays, immutable once built (and so shareable between
//! threads).
//!
//! The tree's nodes - document, elements, text, comments, processing instructions - are one array in document
//! order (pre-order), so a node's descendants are the entries after it whose depth is greater, and its first child
//! is the next entry when that one is deeper. Attributes and namespace declarations are separate arrays, each
//! element's run contiguous. Names are numbers in the document's own name table: a fingerprint for (namespace URI,
//! local name) and a prefix code.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use super::ids::IdIndex;
use crate::core::error::XPathError;
use crate::xml::{UnparsedEntity, XML_NAMESPACE};

pub type Fingerprint = u32;
pub type PrefixCode = u32;
pub type UriCode = u32;

/// An element's, attribute's or processing instruction's name in its document's table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NodeName {
    pub fp: Fingerprint,
    pub prefix: PrefixCode,
}

/// A namespace declaration: prefix code 0 with a URI code is a default namespace; URI code 0 undeclares it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct NamespaceBinding {
    pub prefix: PrefixCode,
    pub uri: UriCode,
}

/// Interned names: one number for (namespace URI, local name), others for prefixes and URIs. Code 0 is "" for
/// prefixes and URIs; prefix code 1 is xml, URI code 1 the XML namespace.
#[derive(Clone, Debug)]
pub struct NameTable {
    uris: Vec<String>,
    uri_codes: HashMap<String, UriCode>,
    prefixes: Vec<String>,
    prefix_codes: HashMap<String, PrefixCode>,
    names: Vec<(UriCode, String)>,
    /// For each URI code, its local names' fingerprints (looked up by &str, with no key built).
    name_codes: Vec<HashMap<String, Fingerprint>>,
    /// The bytes the table holds, roughly: each entry and its characters, kept twice.
    bytes: u64,
}

/// What an entry of a NameTable takes beside its characters, roughly.
const NAME_ENTRY_BYTES: u64 = 64;

impl Default for NameTable {
    fn default() -> Self {
        let mut t = Self {
            uris: Vec::new(),
            uri_codes: HashMap::new(),
            prefixes: Vec::new(),
            prefix_codes: HashMap::new(),
            names: Vec::new(),
            name_codes: Vec::new(),
            bytes: 0,
        };
        t.allocate_uri("");
        t.allocate_prefix("");
        t.allocate_uri(XML_NAMESPACE);
        t.allocate_prefix("xml");
        t.allocate("", ""); // fingerprint 0: no name
        t
    }
}

impl NameTable {
    pub fn allocate_uri(&mut self, uri: &str) -> UriCode {
        if let Some(&code) = self.uri_codes.get(uri) {
            return code;
        }
        let code = self.uris.len() as UriCode;
        self.bytes += NAME_ENTRY_BYTES + 2 * uri.len() as u64;
        self.uris.push(uri.to_owned());
        self.uri_codes.insert(uri.to_owned(), code);
        self.name_codes.push(HashMap::new());
        code
    }

    pub fn allocate_prefix(&mut self, prefix: &str) -> PrefixCode {
        if let Some(&code) = self.prefix_codes.get(prefix) {
            return code;
        }
        let code = self.prefixes.len() as PrefixCode;
        self.bytes += NAME_ENTRY_BYTES + 2 * prefix.len() as u64;
        self.prefixes.push(prefix.to_owned());
        self.prefix_codes.insert(prefix.to_owned(), code);
        code
    }

    pub fn allocate(&mut self, uri: &str, local: &str) -> Fingerprint {
        let uri = self.allocate_uri(uri);
        if let Some(&fp) = self.name_codes[uri as usize].get(local) {
            return fp;
        }
        let fp = self.names.len() as Fingerprint;
        self.bytes += NAME_ENTRY_BYTES + 2 * local.len() as u64;
        self.names.push((uri, local.to_owned()));
        self.name_codes[uri as usize].insert(local.to_owned(), fp);
        fp
    }

    /// The code of a namespace URI the table has seen.
    pub fn find_uri(&self, uri: &str) -> Option<UriCode> {
        self.uri_codes.get(uri).copied()
    }

    /// The code of a prefix the table has seen.
    pub fn find_prefix(&self, prefix: &str) -> Option<PrefixCode> {
        self.prefix_codes.get(prefix).copied()
    }

    /// The bytes the table's entries take, roughly.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The fingerprint of a name the table has seen.
    pub fn find(&self, uri: &str, local: &str) -> Option<Fingerprint> {
        let uri = *self.uri_codes.get(uri)?;
        self.name_codes[uri as usize].get(local).copied()
    }

    pub fn uri(&self, fp: Fingerprint) -> &str {
        &self.uris[self.names[fp as usize].0 as usize]
    }

    pub fn uri_code_of(&self, fp: Fingerprint) -> UriCode {
        self.names[fp as usize].0
    }

    pub fn local(&self, fp: Fingerprint) -> &str {
        &self.names[fp as usize].1
    }

    pub fn prefix(&self, prefix: PrefixCode) -> &str {
        &self.prefixes[prefix as usize]
    }

    pub fn uri_text(&self, uri: UriCode) -> &str {
        &self.uris[uri as usize]
    }

    pub const XML_PREFIX: PrefixCode = 1;
    pub const XML_URI: UriCode = 1;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Element,
    Attribute,
    Text,
    Comment,
    ProcessingInstruction,
    Namespace,
}

#[derive(Clone, Debug)]
pub(crate) struct TreeNode {
    pub kind: NodeKind,
    pub depth: u32,
    pub parent: u32,
    pub next: u32,
    pub name: NodeName,
    pub text_start: u32,
    pub text_length: u32,
    pub first_attribute: u32,
    pub attribute_count: u32,
    pub first_namespace: u32,
    pub namespace_count: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct AttributeEntry {
    pub name: NodeName,
    pub element: u32,
    pub value_start: u32,
    pub value_length: u32,
    pub flags: u8,
}

static NEXT_DOCUMENT_NUMBER: AtomicU64 = AtomicU64::new(1);

/// A number no document or stream has had: documents and streams are ordered by these numbers.
pub(crate) fn new_document_number() -> u64 {
    NEXT_DOCUMENT_NUMBER.fetch_add(1, Ordering::Relaxed)
}

/// What makes a document a copy of part of a streamed document (tree::stream): the stream's number, and for each of
/// its tree nodes the node's serial number in the stream (the document node's is 0). Two such copies of the same
/// stream hold the same node where the serials are the same: the same node in identity (is, =), in document order
/// and in generate-id.
#[derive(Clone, Debug)]
pub(crate) struct StreamIdentity {
    pub stream: u64,
    pub serials: Vec<u64>,
    /// A spine holds nothing under its last node (an element or the document node): whether that node has children
    /// in the stream, when the cursor looked ahead to know (StreamCursor::look_ahead); None when it did not.
    pub last_children: Option<bool>,
    /// Whether the copy is a cut (StreamCursor::cut: its last node, or its root, with all under it, standing in for
    /// the streamed nodes it was read from) rather than a spine (StreamCursor::spine: nothing under its last node).
    /// A cut's nodes have their own accumulator values (they are not the stream's now) and children of their own.
    pub cut: bool,
}

impl Document {
    /// Whether tree node i has children: in a spine, for its last node, what the stream said (KXNI0001 where the
    /// stream was not asked: never a wrong answer instead).
    pub(crate) fn has_children(&self, i: u32) -> Result<bool, XPathError> {
        if let Some(s) = &self.streamed
            && !s.cut
            && i as usize + 1 == self.nodes.len()
            && matches!(self.kind_of(i), NodeKind::Element | NodeKind::Document)
        {
            return s.last_children.ok_or_else(|| XPathError::new("KXNI0001", "fn:has-children was asked of a streamed node whose children were not looked at"));
        }
        Ok(self.first_child_of(i) != Self::NONE)
    }

    /// Whether the document is a spine of a stream (StreamCursor::spine): a copy of the stream's open part as it is
    /// now, not a cut.
    pub(crate) fn is_spine(&self) -> bool {
        self.streamed.as_ref().is_some_and(|s| !s.cut)
    }

    /// The number a document's accumulator values and applicable accumulators are kept under: a spine's are the
    /// stream's; any other document's (a cut too) its own.
    pub(crate) fn values_number(&self) -> u64 {
        if self.is_spine() { self.order_number() } else { self.number }
    }
}

#[derive(Debug)]
pub struct Document {
    pub(crate) number: u64,
    pub(crate) base_uri: String,
    /// The absolute URI it was retrieved from (fn:doc, a document the host prepared); "" when absent.
    pub(crate) document_uri: String,
    /// The table of its names; documents made from one stream share one, which may hold names none of their nodes
    /// has (a fingerprint means the same name in each).
    pub(crate) names: Arc<NameTable>,
    pub(crate) nodes: Vec<TreeNode>,
    pub(crate) attributes: Vec<AttributeEntry>,
    pub(crate) namespaces: Vec<NamespaceBinding>,
    /// The characters of every text, comment and processing-instruction node and attribute value.
    pub(crate) text: String,
    /// The byte ranges of text whose output escaping is disabled (XSLT 3.0 section 26.2; only in a final result
    /// tree), in order and apart.
    pub(crate) unescaped: Vec<(u32, u32)>,
    /// The IDs and IDREFs, made on first use.
    pub(crate) ids: OnceLock<IdIndex>,
    /// The elements and processing instructions read from another external entity than their parent's, in document
    /// order: the entity's URI, the node's base URI but for an element's xml:base attribute.
    pub(crate) entity_bases: Vec<(u32, Box<str>)>,
    /// The elements whose line in the file was asked for (ParseOptions::element_lines), in document order, each
    /// with the line; none in a document read without it.
    pub(crate) lines: Vec<(u32, u32)>,
    /// The unparsed entities its document type declaration declared (the unparsed-entities property), the first of
    /// each name; None for a document without one. A copy of the document node shares them.
    pub(crate) unparsed_entities: Option<Arc<Vec<UnparsedEntity>>>,
    /// For a copy of the open part of a streamed document (tree::stream): its nodes' identities in the stream.
    pub(crate) streamed: Option<Box<StreamIdentity>>,
}

/// The table with only the names every table has, shared until a document enters one of its own.
fn empty_names() -> Arc<NameTable> {
    static EMPTY: OnceLock<Arc<NameTable>> = OnceLock::new();
    EMPTY.get_or_init(|| Arc::new(NameTable::default())).clone()
}

impl Document {
    pub const NONE: u32 = u32::MAX;

    /// A copy of the document as it is: a document of its own (a new number; its IDs found afresh), with room made
    /// for as many more nodes, attributes and bytes of text, made in spare's buffers when one is given (a document no
    /// longer used, whose parts are all replaced).
    pub(crate) fn copy_into(&self, spare: Option<Document>, nodes: usize, attributes: usize, text: usize) -> Document {
        fn refill<T: Clone>(out: &mut Vec<T>, v: &[T], more: usize) {
            out.clear();
            out.reserve_exact(v.len() + more);
            out.extend_from_slice(v);
        }
        let mut d = spare.unwrap_or_else(Document::new);
        d.number = new_document_number();
        d.base_uri.clone_from(&self.base_uri);
        d.document_uri.clone_from(&self.document_uri);
        d.names = self.names.clone();
        refill(&mut d.nodes, &self.nodes, nodes);
        refill(&mut d.attributes, &self.attributes, attributes);
        refill(&mut d.namespaces, &self.namespaces, 0);
        d.text.clear();
        d.text.reserve_exact(self.text.len() + text);
        d.text.push_str(&self.text);
        refill(&mut d.unescaped, &self.unescaped, 0);
        d.ids = OnceLock::new();
        d.entity_bases.clone_from(&self.entity_bases);
        refill(&mut d.lines, &self.lines, 0);
        d.unparsed_entities.clone_from(&self.unparsed_entities);
        d.streamed.clone_from(&self.streamed);
        d
    }

    pub(crate) fn new() -> Self {
        Self {
            number: new_document_number(),
            base_uri: String::new(),
            document_uri: String::new(),
            names: empty_names(),
            nodes: Vec::new(),
            attributes: Vec::new(),
            namespaces: Vec::new(),
            text: String::new(),
            unescaped: Vec::new(),
            ids: OnceLock::new(),
            entity_bases: Vec::new(),
            lines: Vec::new(),
            unparsed_entities: None,
            streamed: None,
        }
    }

    /// The bytes the document holds, roughly: its characters, nodes, attributes and namespace bindings, and its names.
    pub fn bytes(&self) -> u64 {
        let nodes = self.nodes.len() * std::mem::size_of::<TreeNode>();
        let attributes = self.attributes.len() * std::mem::size_of::<AttributeEntry>();
        let namespaces = self.namespaces.len() * std::mem::size_of::<NamespaceBinding>();
        let lines = std::mem::size_of_val(self.lines.as_slice());
        (self.text.len() + nodes + attributes + namespaces + lines) as u64 + self.names.bytes
    }

    /// The line of the file element i's start tag begins in (1-based); 0 for a node that is no element, and in a
    /// document read without ParseOptions::element_lines.
    pub fn line_of(&self, i: u32) -> u32 {
        self.lines.binary_search_by_key(&i, |&(node, _)| node).map_or(0, |at| self.lines[at].1)
    }

    /// A copy of the document without the nodes keep (one entry a node) leaves out, which have no children (XSLT's
    /// whitespace stripping leaves out text nodes), and where each node went (NONE for one left out). One pass in
    /// document order, so no tree is too deep; the attributes, namespaces and text stay as they are.
    pub(crate) fn without(&self, keep: &[bool]) -> (Document, Vec<u32>) {
        let mut place = vec![Self::NONE; self.nodes.len()];
        let mut count = 0;
        for (i, k) in keep.iter().enumerate() {
            if *k {
                place[i] = count;
                count += 1;
            }
        }
        let mut nodes = Vec::with_capacity(count as usize);
        for (i, node) in self.nodes.iter().enumerate() {
            if !keep[i] {
                continue;
            }
            let mut copy = node.clone();
            if copy.parent != Self::NONE {
                copy.parent = place[copy.parent as usize];
            }
            let mut next = node.next;
            while next != Self::NONE && !keep[next as usize] {
                next = self.nodes[next as usize].next;
            }
            copy.next = if next == Self::NONE { Self::NONE } else { place[next as usize] };
            nodes.push(copy);
        }
        let mut doc = Document::new();
        doc.base_uri.clone_from(&self.base_uri);
        doc.document_uri.clone_from(&self.document_uri);
        doc.names = self.names.clone();
        doc.nodes = nodes;
        doc.attributes = self.attributes.iter().map(|a| AttributeEntry { element: place[a.element as usize], ..a.clone() }).collect();
        doc.namespaces.clone_from(&self.namespaces);
        doc.text.clone_from(&self.text);
        doc.unescaped.clone_from(&self.unescaped);
        doc.unparsed_entities.clone_from(&self.unparsed_entities);
        doc.entity_bases = self.entity_bases.iter().filter(|(i, _)| keep[*i as usize]).map(|(i, uri)| (place[*i as usize], uri.clone())).collect();
        doc.lines = self.lines.iter().filter(|(i, _)| keep[*i as usize]).map(|&(i, line)| (place[i as usize], line)).collect();
        // A copy of part of a stream keeps its nodes' identities: the nodes kept are the same streamed nodes.
        doc.streamed = self.streamed.as_ref().map(|s| {
            let serials = s.serials.iter().enumerate().filter(|&(i, _)| keep.get(i).copied().unwrap_or(false)).map(|(_, &serial)| serial).collect();
            let last_kept = keep.last().copied().unwrap_or(false);
            Box::new(StreamIdentity { stream: s.stream, serials, last_children: if last_kept { s.last_children } else { None }, cut: s.cut })
        });
        (doc, place)
    }

    /// A document that holds element with what is under it and nothing else of this one: element is its outermost
    /// element, the namespaces in scope there declared on it. Its base URI is base_uri (the base URI of element's
    /// parent), and it has no document URI. One pass in document order, so no tree is too deep; the text stays as
    /// it is.
    pub(crate) fn subtree(&self, element: u32, base_uri: &str) -> Document {
        let depth = self.nodes[element as usize].depth;
        let end = (element as usize + 1..self.nodes.len()).find(|&i| self.nodes[i].depth <= depth).unwrap_or(self.nodes.len());
        let place = |i: u32| if i == Self::NONE { Self::NONE } else { i - element + 1 };
        let mut doc = Document::new();
        base_uri.clone_into(&mut doc.base_uri);
        doc.names = self.names.clone();
        doc.text.clone_from(&self.text);
        doc.unescaped.clone_from(&self.unescaped);
        doc.unparsed_entities.clone_from(&self.unparsed_entities);
        // The document node: this document's, or one made here when element stands in a tree that has none (a
        // parentless element's).
        let mut root = self.nodes[0].clone();
        if root.kind != NodeKind::Document {
            root = TreeNode { kind: NodeKind::Document, depth: 0, parent: Self::NONE, next: Self::NONE, name: NodeName::default(), text_start: 0, text_length: 0, first_attribute: 0, attribute_count: 0, first_namespace: 0, namespace_count: 0 };
        }
        root.next = Self::NONE;
        doc.nodes.push(root);
        for i in element as usize..end {
            let node = &self.nodes[i];
            let mut copy = node.clone();
            copy.depth = copy.depth - depth + 1;
            let at = doc.nodes.len() as u32;
            copy.first_attribute = doc.attributes.len() as u32;
            let attributes = node.first_attribute as usize..(node.first_attribute + node.attribute_count) as usize;
            doc.attributes.extend(self.attributes[attributes].iter().map(|a| AttributeEntry { element: at, ..a.clone() }));
            copy.first_namespace = doc.namespaces.len() as u32;
            if i == element as usize {
                copy.parent = 0;
                copy.next = Self::NONE;
                doc.namespaces.extend(in_scope_bindings(self, element).into_iter().filter(|b| b.prefix != NameTable::XML_PREFIX));
                copy.namespace_count = doc.namespaces.len() as u32 - copy.first_namespace;
            } else {
                copy.parent = place(node.parent);
                copy.next = place(node.next);
                let namespaces = node.first_namespace as usize..(node.first_namespace + node.namespace_count) as usize;
                doc.namespaces.extend_from_slice(&self.namespaces[namespaces]);
            }
            doc.nodes.push(copy);
        }
        doc.entity_bases = self.entity_bases.iter().filter(|(i, _)| (element as usize..end).contains(&(*i as usize))).map(|(i, uri)| (place(*i), uri.clone())).collect();
        doc.lines = self.lines.iter().filter(|(i, _)| (element as usize..end).contains(&(*i as usize))).map(|&(i, line)| (place(i), line)).collect();
        doc
    }

    /// The document's IDs and IDREFs (made the first time they are asked for; the document is complete by then).
    pub fn id_index(&self) -> &IdIndex {
        self.ids.get_or_init(|| IdIndex::build(self))
    }

    /// The fingerprint of (uri, local), entered in the table if it is new (the table is copied first when shared).
    pub(crate) fn name_code(&mut self, uri: &str, local: &str) -> Fingerprint {
        match self.names.find(uri, local) {
            Some(fp) => fp,
            None => Arc::make_mut(&mut self.names).allocate(uri, local),
        }
    }

    /// The code of prefix, entered in the table if it is new.
    pub(crate) fn prefix_code(&mut self, prefix: &str) -> PrefixCode {
        match self.names.find_prefix(prefix) {
            Some(code) => code,
            None => Arc::make_mut(&mut self.names).allocate_prefix(prefix),
        }
    }

    /// The code of a namespace URI, entered in the table if it is new.
    pub(crate) fn uri_code(&mut self, uri: &str) -> UriCode {
        match self.names.find_uri(uri) {
            Some(code) => code,
            None => Arc::make_mut(&mut self.names).allocate_uri(uri),
        }
    }

    pub fn names(&self) -> &NameTable {
        &self.names
    }
    /// The fingerprint of (namespace URI, local name) in this document, or None when no node of it has that name.
    pub fn find_name(&self, uri: &str, local: &str) -> Option<Fingerprint> {
        self.names.find(uri, local)
    }
    pub fn document_number(&self) -> u64 {
        self.number
    }
    /// The number that orders the document among others and names it in generate-id: its own, or for a copy of
    /// part of a streamed document, the stream's.
    pub fn order_number(&self) -> u64 {
        self.streamed.as_ref().map_or(self.number, |s| s.stream)
    }
    /// The serial number in its stream of tree node i of a copy of part of a streamed document; None for a document
    /// that is no such copy.
    pub fn stream_serial(&self, i: u32) -> Option<u64> {
        self.streamed.as_ref().and_then(|s| s.serials.get(i as usize).copied())
    }
    pub fn base_uri(&self) -> &str {
        &self.base_uri
    }
    /// The URI of the external entity the element or processing instruction was read from, when that is not its
    /// parent's.
    pub fn entity_base_of(&self, element: u32) -> Option<&str> {
        if self.entity_bases.is_empty() {
            return None;
        }
        self.entity_bases.binary_search_by_key(&element, |(i, _)| *i).ok().map(|k| &*self.entity_bases[k].1)
    }
    /// The unparsed entity of the name, when the document has one.
    pub fn unparsed_entity(&self, name: &str) -> Option<&UnparsedEntity> {
        self.unparsed_entities.as_ref()?.iter().find(|e| e.name == name)
    }
    /// The URI the document was retrieved from, when it has one (its document-uri property).
    pub fn document_uri(&self) -> Option<&str> {
        (!self.document_uri.is_empty()).then_some(self.document_uri.as_str())
    }
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
    pub fn kind_of(&self, i: u32) -> NodeKind {
        self.nodes[i as usize].kind
    }
    pub fn depth_of(&self, i: u32) -> u32 {
        self.nodes[i as usize].depth
    }
    pub fn parent_of(&self, i: u32) -> u32 {
        self.nodes[i as usize].parent
    }
    pub fn next_sibling_of(&self, i: u32) -> u32 {
        self.nodes[i as usize].next
    }
    pub fn first_child_of(&self, i: u32) -> u32 {
        let next = i as usize + 1;
        if next < self.nodes.len() && self.nodes[next].depth > self.nodes[i as usize].depth { i + 1 } else { Self::NONE }
    }
    pub fn name_of(&self, i: u32) -> NodeName {
        self.nodes[i as usize].name
    }
    pub fn text_of(&self, i: u32) -> &str {
        let n = &self.nodes[i as usize];
        &self.text[n.text_start as usize..(n.text_start + n.text_length) as usize]
    }
    /// The ranges of text whose output escaping is disabled that meet the bytes start..end (by binary search).
    pub fn unescaped_within(&self, start: u32, end: u32) -> &[(u32, u32)] {
        let first = self.unescaped.partition_point(|r| r.1 <= start);
        let last = self.unescaped.partition_point(|r| r.0 < end);
        if first < last { &self.unescaped[first..last] } else { &[] }
    }
    /// The characters of text node i in runs, in order, each with whether its output escaping is disabled.
    pub fn text_runs(&self, i: u32, mut run: impl FnMut(&str, bool)) {
        let n = &self.nodes[i as usize];
        let (start, end) = (n.text_start, n.text_start + n.text_length);
        let marks = self.unescaped_within(start, end);
        if marks.is_empty() {
            run(&self.text[start as usize..end as usize], false);
            return;
        }
        let mut at = start;
        for &(a, b) in marks {
            let (a, b) = (a.max(at), b.min(end));
            if a > at {
                run(&self.text[at as usize..a as usize], false);
            }
            if b > a {
                run(&self.text[a as usize..b as usize], true);
                at = b;
            }
        }
        if at < end {
            run(&self.text[at as usize..end as usize], false);
        }
    }
    pub fn first_attribute_of(&self, element: u32) -> u32 {
        self.nodes[element as usize].first_attribute
    }
    pub fn attribute_count_of(&self, element: u32) -> u32 {
        self.nodes[element as usize].attribute_count
    }
    pub fn attribute_name(&self, attribute: u32) -> NodeName {
        self.attributes[attribute as usize].name
    }
    pub fn attribute_value(&self, attribute: u32) -> &str {
        let a = &self.attributes[attribute as usize];
        &self.text[a.value_start as usize..(a.value_start + a.value_length) as usize]
    }
    pub fn attribute_flags(&self, attribute: u32) -> u8 {
        self.attributes[attribute as usize].flags
    }
    /// The namespace declarations written on an element (not the ones it inherits).
    pub fn first_namespace_of(&self, element: u32) -> u32 {
        self.nodes[element as usize].first_namespace
    }
    pub fn namespace_count_of(&self, element: u32) -> u32 {
        self.nodes[element as usize].namespace_count
    }
    pub fn namespace_declaration(&self, n: u32) -> NamespaceBinding {
        self.namespaces[n as usize]
    }
}

/// A node of a Document. slot -1 is the tree node at index; slot >= 0 is the attribute with that index (index is
/// then its element); slot <= -2 is the namespace node of element index whose prefix code is -2 - slot. An attribute
/// or namespace node whose index is Document::NONE has no parent: its document holds it alone, and no tree node.
#[derive(Clone, Debug)]
pub struct NodeRef {
    pub doc: Arc<Document>,
    pub index: u32,
    pub slot: i32,
}

impl PartialEq for NodeRef {
    fn eq(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.doc, &other.doc) {
            return self.index == other.index && self.slot == other.slot;
        }
        match (stream_key(self), stream_key(other)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }
}

/// A node of a copy of part of a streamed document, as the same in every such copy, ordered as document order
/// orders it: the stream, the tree node's serial, then the tree node itself (0), its namespace nodes (1, by prefix
/// text: prefix codes differ between copies) and its attributes (2, by their place on the element).
type StreamKey = (u64, u64, u8, u32, String);

fn stream_key(n: &NodeRef) -> Option<StreamKey> {
    let s = n.doc.streamed.as_ref()?;
    let serial = *s.serials.get(n.index as usize)?;
    Some(if n.slot == -1 {
        (s.stream, serial, 0, 0, String::new())
    } else if n.slot <= -2 {
        (s.stream, serial, 1, 0, n.doc.names.prefix((-2 - n.slot) as PrefixCode).to_owned())
    } else {
        (s.stream, serial, 2, n.slot as u32 - n.doc.first_attribute_of(n.index), String::new())
    })
}

impl NodeRef {
    pub fn node(doc: &Arc<Document>, index: u32) -> Self {
        Self { doc: doc.clone(), index, slot: -1 }
    }
    pub fn root(doc: &Arc<Document>) -> Self {
        Self::node(doc, 0)
    }
    /// The first element child of the root, or the root itself when there is none.
    pub fn document_element(doc: &Arc<Document>) -> Self {
        let mut c = doc.first_child_of(0);
        while c != Document::NONE {
            if doc.kind_of(c) == NodeKind::Element {
                return Self::node(doc, c);
            }
            c = doc.next_sibling_of(c);
        }
        Self::root(doc)
    }
    pub fn attribute(doc: &Arc<Document>, attribute: u32) -> Self {
        Self { doc: doc.clone(), index: doc.attributes[attribute as usize].element, slot: attribute as i32 }
    }

    pub fn is_tree_node(&self) -> bool {
        self.slot == -1
    }
    pub fn is_attribute(&self) -> bool {
        self.slot >= 0
    }
    pub fn is_namespace(&self) -> bool {
        self.slot <= -2
    }

    pub fn kind(&self) -> NodeKind {
        if self.slot >= 0 {
            NodeKind::Attribute
        } else if self.slot <= -2 {
            NodeKind::Namespace
        } else {
            self.doc.kind_of(self.index)
        }
    }

    /// An element's, attribute's or processing instruction's name; the default (fingerprint 0) for anything else.
    /// A namespace node's name is its prefix: see `local_name`.
    pub fn name(&self) -> NodeName {
        if self.slot >= 0 {
            return self.doc.attribute_name(self.slot as u32);
        }
        if self.slot == -1 && matches!(self.doc.kind_of(self.index), NodeKind::Element | NodeKind::ProcessingInstruction) {
            return self.doc.name_of(self.index);
        }
        NodeName::default()
    }

    /// The prefix code of a namespace node.
    pub fn namespace_prefix(&self) -> PrefixCode {
        (-2 - self.slot) as PrefixCode
    }

    /// The local name: an element's, attribute's or processing instruction's, a namespace node's prefix, "" else.
    pub fn local_name(&self) -> &str {
        if self.is_namespace() {
            return self.doc.names.prefix(self.namespace_prefix());
        }
        self.doc.names.local(self.name().fp)
    }

    /// The namespace URI of the name ("" for none, and for namespace nodes).
    pub fn namespace_uri(&self) -> &str {
        if self.is_namespace() {
            return "";
        }
        self.doc.names.uri(self.name().fp)
    }

    /// The prefix of the name ("" for none, and for namespace nodes).
    pub fn prefix(&self) -> &str {
        if self.is_namespace() {
            return "";
        }
        self.doc.names.prefix(self.name().prefix)
    }

    pub fn string_value(&self) -> String {
        if self.slot >= 0 {
            return self.doc.attribute_value(self.slot as u32).to_owned();
        }
        if self.slot <= -2 {
            return namespace_uri_in_scope(&self.doc, self.index, self.namespace_prefix()).to_owned();
        }
        let kind = self.doc.kind_of(self.index);
        if kind != NodeKind::Document && kind != NodeKind::Element {
            return self.doc.text_of(self.index).to_owned();
        }
        let mut value = String::new();
        let depth = self.doc.depth_of(self.index);
        let mut i = self.index + 1;
        while (i as usize) < self.doc.node_count() && self.doc.depth_of(i) > depth {
            if self.doc.kind_of(i) == NodeKind::Text {
                value.push_str(self.doc.text_of(i));
            }
            i += 1;
        }
        value
    }

    pub fn parent(&self) -> Option<NodeRef> {
        if self.slot != -1 {
            return (self.index != Document::NONE).then(|| Self::node(&self.doc, self.index));
        }
        let parent = self.doc.parent_of(self.index);
        (parent != Document::NONE).then(|| Self::node(&self.doc, parent))
    }
}

/// The URI the prefix is bound to in scope at element (it is bound: namespace nodes exist only for bound prefixes).
fn namespace_uri_in_scope(doc: &Document, element: u32, prefix: PrefixCode) -> &str {
    if prefix == NameTable::XML_PREFIX {
        return XML_NAMESPACE;
    }
    if element == Document::NONE {
        // A namespace node without a parent: its document holds its binding alone.
        return doc.namespaces.iter().find(|b| b.prefix == prefix).map_or("", |b| doc.names.uri_text(b.uri));
    }
    let mut e = element;
    while e != Document::NONE {
        if doc.kind_of(e) == NodeKind::Element {
            let first = doc.first_namespace_of(e);
            for n in first..first + doc.namespace_count_of(e) {
                if doc.namespace_declaration(n).prefix == prefix {
                    return doc.names.uri_text(doc.namespace_declaration(n).uri);
                }
            }
        }
        e = doc.parent_of(e);
    }
    ""
}

/// Document order: Less when a comes first, Equal when they are the same node. Nodes of different documents order
/// by the documents' numbers.
pub fn compare_order(a: &NodeRef, b: &NodeRef) -> std::cmp::Ordering {
    // Two nodes of one tree: their places in it, as a stream key would order them (serials follow document order)
    // but for namespace nodes, which stream keys order by prefix text.
    let same = Arc::ptr_eq(&a.doc, &b.doc);
    if same && a.index != b.index && a.slot > -2 && b.slot > -2 {
        return a.index.cmp(&b.index);
    }
    if let (Some(x), Some(y)) = (stream_key(a), stream_key(b)) {
        return x.cmp(&y);
    }
    if !same {
        return a.doc.order_number().cmp(&b.doc.order_number());
    }
    if a.index != b.index {
        return a.index.cmp(&b.index);
    }
    // The same element: the element itself, then its namespace nodes, then its attributes.
    let rank = |n: &NodeRef| -> i64 {
        if n.slot == -1 {
            -1
        } else if n.slot <= -2 {
            -2 - i64::from(n.slot)
        } else {
            (1i64 << 32) + i64::from(n.slot)
        }
    };
    rank(a).cmp(&rank(b))
}

/// The namespace bindings in scope at an element - what its namespace axis holds: every prefix bound (the innermost
/// declaration wins), always xml, never an undeclared default. Ordered by prefix code.
pub fn in_scope_bindings(doc: &Document, element: u32) -> Vec<NamespaceBinding> {
    let mut seen: Vec<NamespaceBinding> = Vec::new();
    let mut x = element;
    while x != Document::NONE {
        if doc.kind_of(x) == NodeKind::Element {
            let first = doc.first_namespace_of(x);
            for n in first..first + doc.namespace_count_of(x) {
                let b = doc.namespace_declaration(n);
                if !seen.iter().any(|s| s.prefix == b.prefix) {
                    seen.push(b);
                }
            }
        }
        x = doc.parent_of(x);
    }
    if !seen.iter().any(|s| s.prefix == NameTable::XML_PREFIX) {
        seen.push(NamespaceBinding { prefix: NameTable::XML_PREFIX, uri: NameTable::XML_URI });
    }
    seen.sort();
    seen.retain(|s| s.uri != 0); // xmlns="": no default namespace here
    seen
}
