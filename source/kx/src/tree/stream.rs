//! Reading a document as a stream (XSLT 3.0 section 18): the document's tree nodes one at a time, from a pull parser
//! (xml::XmlPull), with only the open part of the document kept: the elements whose start has been read and whose end
//! has not, with their attributes and namespaces.
//!
//! - A step is the start or the end of the document or of an element, or a whole text node, comment or processing
//!   instruction. Adjacent character data is one text node (as in the tree); white space in element content that
//!   the tree has no node for makes no step.
//! - Every tree node of the stream gets a serial number in document order (the document node's is 0).
//! - The spine (StreamCursor::spine) is a small Document that holds the current node and its ancestors, with their
//!   attributes and namespaces, and no other node: what a motionless expression may look at. Its nodes carry the
//!   stream's number and their serials (document::StreamIdentity), so two spines made at different times hold the
//!   same node where the serials agree: in identity, document order and generate-id.
//! - A cut (StreamCursor::cut) reads the rest of the current node's subtree and makes it a tree of its own: what
//!   the shape fn:copy-of gives a streamed node, or with its ancestors, the shape fn:snapshot gives. The processor
//!   cuts to evaluate what a spine cannot hold, so a cut's nodes stand in for the streamed nodes: they carry the
//!   stream's number and their serials too (Cut::serials), and are the same nodes as the spines' and other cuts'
//!   copies of them. What fn:copy-of and fn:snapshot themselves return is made by copying, and is new nodes.
//!
//! Nothing here recurses with the document's depth.

use std::collections::VecDeque;
use std::sync::Arc;

use super::builder::{Leftovers, NameMemo, SpineSpare, TreeBuilder};
use super::document::{Document, NameTable, NodeRef, StreamIdentity, new_document_number};
use crate::core::error::XmlError;
use crate::core::uri::resolve_reference;
use crate::xml::{DtdInfo, NamespaceDecl, UnparsedEntity, OwnedName, Receiver, XML_NAMESPACE, XmlEvent, XmlPull};
use crate::xpath::context::DocumentFilter;

/// One step of a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamStep {
    StartDocument,
    /// The element's start tag has been read whole: its attributes and namespaces are known.
    StartElement,
    EndElement,
    Text,
    Comment,
    ProcessingInstruction,
    EndDocument,
}

/// An element whose start has been read and whose end has not.
#[derive(Clone, Debug)]
struct OpenElement {
    name: OwnedName,
    declared: Vec<NamespaceDecl>,
    attributes: Vec<(OwnedName, String, u8)>,
    /// The line of its start tag (0: not asked for).
    line: u32,
    /// The URI of the external entity its start tag is in, when that is not its parent's.
    entity_base: Option<String>,
    serial: u64,
    /// What has been read under it so far: kept only when the cursor looks ahead (StreamCursor::look_ahead).
    seen: Children,
}

/// Whether a node has children (StreamCursor::children): what fn:has-children needs of a streamed node. A text node
/// whose characters are all white space may be stripped (xsl:strip-space): whether it counts is not the stream's to
/// say, so Whitespace says that such text nodes, and nothing else, are the node's children.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Children {
    #[default]
    None,
    Whitespace,
    Some,
}

/// A text node, comment or processing instruction: the current node of the step that read it.
#[derive(Clone, Debug)]
enum Leaf {
    Text(String),
    Comment(String),
    ProcessingInstruction { target: String, data: String, entity_base: Option<String> },
}

/// A tree made of part of a stream: the tree, whose nodes stand in for the streamed nodes they were read from
/// (Document::streamed, a cut's: the same nodes in identity, document order and generate-id as the spines' and
/// other cuts' copies of them).
#[derive(Debug)]
pub struct Cut {
    pub doc: Arc<Document>,
}

impl Cut {
    /// For each of the cut's tree nodes, the serial of the streamed node it is a copy of.
    pub fn serials(&self) -> &[u64] {
        self.doc.streamed.as_ref().map_or(&[], |s| &s.serials)
    }
}

/// A document read as a stream of steps.
pub struct StreamCursor<'a> {
    pull: XmlPull<'a>,
    /// The stream's number: from the same count as documents' numbers, so it orders the stream among documents.
    stream: u64,
    base_uri: String,
    /// The document-uri of the document read (set_document_uri): every tree made from the stream has it.
    document_uri: String,
    /// Events read ahead, in the order read (after a run of character data or a processing instruction, or by
    /// StreamCursor::children): the next steps take them first. Reading ahead changes no serial and no line.
    ahead: VecDeque<XmlEvent>,
    /// Whether the cursor says what the current node has under it (children): set by look_ahead.
    looking: bool,
    /// What children answered at this step, once asked.
    children: Option<Children>,
    /// What has been read under the document node so far (with looking).
    document_seen: Children,
    /// How the documents of the stream are stripped of white space (strip_with): what decides whether a run of white
    /// space alone under a node makes it have children.
    strip: Option<DocumentFilter>,
    open: Vec<OpenElement>,
    /// The element whose end was the last step: still the current node until the next step.
    closed: Option<OpenElement>,
    leaf: Option<(Leaf, u64)>,
    last: Option<StreamStep>,
    next_serial: u64,
    /// The spine of the current node, made on first use since the last step.
    spine: Option<NodeRef>,
    /// The names the trees made from the stream so far hold: each new tree starts from them, so a name is entered
    /// once and not once a tree. Dropped when it grows past NAMES_KEPT.
    names: Arc<NameTable>,
    /// Names looked up in names (or a table it was copied from) by the trees made so far, with their codes.
    memo: NameMemo,
    /// The starts of the spines made, one for each depth, the shallowest first: each copied for the next spine with
    /// the same ancestors, or made longer for a deeper one.
    prefixes: Vec<SpinePrefix>,
    /// The unparsed entities the document type declaration declared, once read: every tree made from the stream has
    /// them.
    entities: Option<Arc<Vec<UnparsedEntity>>>,
    /// What the last cut's builder left for the next cut's (TreeBuilder::reuse), and how many serials it had.
    cut_leftovers: Leftovers,
    cut_serials: usize,
    /// Lists of attributes of elements gone, emptied, for the next elements.
    spare_attributes: Vec<Vec<(OwnedName, String, u8)>>,
    /// What spines no longer held left (StreamCursor::recycle): their buffers, for the next spines'; the boxes
    /// of their identities (Document::streamed) are kept as boxes.
    spine_spare: SpineSpare,
    #[allow(clippy::vec_box)]
    spare_identities: Vec<Box<StreamIdentity>>,
}

/// The most serials a cut makes room for at its start, and the most spare lists of attributes kept.
const ROOM_SERIALS: usize = 4096;
const SPARE_LISTS: usize = 16;

/// The start of a spine (StreamCursor::spine): a builder holding the document node and the ancestors of the spine's
/// last node, and their serials. Copied for each spine of a node with the same ancestors instead of made again.
struct SpinePrefix {
    /// How many elements it holds, and the serial of the last (0 for none).
    depth: usize,
    last: u64,
    builder: TreeBuilder,
    serials: Vec<u64>,
}

/// The most bytes of names a cursor keeps for its next trees (NameTable::bytes): a stream with ever new names
/// keeps no more than this.
const NAMES_KEPT: u64 = 32 * 1024;

fn unexpected(what: &str) -> XmlError {
    XmlError::new("KXNI0001", format!("a stream's events came in an unexpected order: {what}"), "", 0, 0)
}

impl<'a> StreamCursor<'a> {
    /// Makes uri the document-uri property of the trees made from the stream (that of the document read whole).
    pub fn set_document_uri(&mut self, uri: &str) {
        uri.clone_into(&mut self.document_uri);
    }

    pub fn new(pull: XmlPull<'a>) -> Self {
        Self {
            pull,
            stream: new_document_number(),
            base_uri: String::new(),
            document_uri: String::new(),
            ahead: VecDeque::new(),
            looking: false,
            children: None,
            document_seen: Children::None,
            strip: None,
            open: Vec::new(),
            closed: None,
            leaf: None,
            last: None,
            next_serial: 0,
            spine: None,
            names: Arc::new(NameTable::default()),
            memo: NameMemo::default(),
            prefixes: Vec::new(),
            entities: None,
            cut_leftovers: Leftovers::default(),
            cut_serials: 0,
            spare_attributes: Vec::new(),
            spine_spare: SpineSpare::default(),
            spare_identities: Vec::new(),
        }
    }

    /// A builder for a tree of part of the stream, its names the ones kept.
    fn builder(&self) -> TreeBuilder {
        TreeBuilder::with_names(self.names.clone())
    }

    /// A builder for a tree whose names are kept for the next ones (done): the names looked up before go with it.
    fn keeping_builder(&mut self) -> TreeBuilder {
        TreeBuilder::with_names_memo(self.names.clone(), std::mem::take(&mut self.memo))
    }

    /// The tree a keeping_builder made, its names kept for the next trees while they are few enough (with the
    /// names looked up, whose codes hold in them).
    fn done(&mut self, b: TreeBuilder) -> Document {
        let (mut doc, memo) = b.into_parts();
        doc.unparsed_entities = self.entities();
        if doc.names.bytes() <= NAMES_KEPT {
            self.names = doc.names.clone();
            self.memo = memo;
        } else {
            self.names = Arc::new(NameTable::default());
        }
        doc
    }

    /// The stream's number: the order number (Document::order_number) of every spine made from it.
    pub fn stream_number(&self) -> u64 {
        self.stream
    }

    /// The unparsed entities the document type declaration declared (none before the document element's start).
    fn entities(&mut self) -> Option<Arc<Vec<UnparsedEntity>>> {
        if self.entities.is_none() && !self.pull.dtd_info().unparsed_entities.is_empty() {
            self.entities = Some(Arc::new(self.pull.dtd_info().unparsed_entities.clone()));
        }
        self.entities.clone()
    }

    /// What the document type declaration said (once the document element's start has been read).
    pub fn dtd_info(&self) -> &DtdInfo {
        self.pull.dtd_info()
    }

    /// The last step read, if any.
    pub fn last_step(&self) -> Option<&StreamStep> {
        self.last.as_ref()
    }

    /// The local name of the innermost open element, if any.
    pub fn local_name(&self) -> Option<&str> {
        self.open.last().map(|e| &*e.name.local)
    }

    /// The names of the open elements, the document element's first: after an element's start step, the last is
    /// the element's own.
    pub fn open_names(&self) -> impl Iterator<Item = &OwnedName> {
        self.open.iter().map(|e| &e.name)
    }

    /// How many elements are open (the document element's start read and its end not: 1).
    pub fn depth(&self) -> usize {
        self.open.len()
    }

    /// The characters held for the current text node, comment or processing instruction.
    pub fn leaf_text(&self) -> Option<&str> {
        self.leaf.as_ref().map(|(l, _)| match l {
            Leaf::Text(t) | Leaf::Comment(t) => t.as_str(),
            Leaf::ProcessingInstruction { data, .. } => data.as_str(),
        })
    }

    fn event(&mut self) -> Result<Option<XmlEvent>, XmlError> {
        match self.ahead.pop_front() {
            Some(e) => Ok(Some(e)),
            None => self.pull.next_event(),
        }
    }

    /// An event taken by event() and not used, given back to be the next one.
    fn give_back(&mut self, event: Option<XmlEvent>) {
        if let Some(e) = event {
            self.ahead.push_front(e);
        }
    }

    /// Makes the cursor able to say what the current node has under it (children), reading ahead past a start tag
    /// when asked. Without it the cursor reads no event before its step needs it.
    pub fn look_ahead(&mut self) {
        self.looking = true;
    }

    /// With look_ahead: the documents of the stream are stripped of white space as filter strips them (for has_children
    /// and the spines).
    pub fn strip_with(&mut self, filter: Option<DocumentFilter>) {
        self.strip = filter;
    }

    /// Whether the current node has children once white space is stripped as strip_with says (with look_ahead): a
    /// run of white space alone counts when the filter keeps a text node of white space under the node (with the
    /// node's ancestors, their names and xml:space, as they are).
    pub fn has_children(&mut self) -> Result<bool, XmlError> {
        Ok(match self.children()? {
            Children::None => false,
            Children::Some => true,
            Children::Whitespace => match self.strip.clone() {
                None => true,
                Some(filter) => {
                    let trial = Arc::new(self.white_trial());
                    let count = trial.node_count();
                    filter(trial).node_count() == count
                }
            },
        })
    }

    /// A tree of the current node's ancestors and the node (an element), with a text node of white space under it.
    fn white_trial(&self) -> Document {
        let mut b = self.builder();
        b.start_document(&self.base_uri);
        let mut depth = 0;
        for e in self.spine_elements() {
            start(&mut b, e, &e.declared);
            depth += 1;
        }
        b.characters(" ");
        for _ in 0..depth {
            b.end_element();
        }
        b.flush();
        b.into_document()
    }

    /// Whether the current node has children (with look_ahead; KXNI0001 without). After an element's start step or the
    /// document's, the events after it are read ahead, as far as the first that tells (all of a run of white space,
    /// and the event after it): they are still the next steps', and no serial or line moves. After an end step it is
    /// what was read under the node; a text node, comment or processing instruction has none.
    pub fn children(&mut self) -> Result<Children, XmlError> {
        if !self.looking {
            return Err(unexpected("children asked of a cursor that does not look ahead"));
        }
        if let Some(c) = self.children {
            return Ok(c);
        }
        let c = match self.last {
            None => return Err(unexpected("children asked for before the first step")),
            Some(StreamStep::StartElement | StreamStep::StartDocument) => self.read_ahead()?,
            Some(StreamStep::EndElement) => self.closed.as_ref().map_or(Children::None, |e| e.seen),
            Some(StreamStep::EndDocument) => self.document_seen,
            Some(StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction) => Children::None,
        };
        self.children = Some(c);
        Ok(c)
    }

    /// Reads events ahead after a start step to the first that says whether the node has children.
    fn read_ahead(&mut self) -> Result<Children, XmlError> {
        let mut white = false;
        let mut i = 0;
        loop {
            if i == self.ahead.len() {
                match self.pull.next_event()? {
                    Some(e) => self.ahead.push_back(e),
                    None => return Err(unexpected("the stream ended inside a node")),
                }
            }
            match &self.ahead[i] {
                XmlEvent::ElementLine(_) | XmlEvent::ElementContentWhitespace(_) | XmlEvent::InstructionEntityBase(_) => {}
                XmlEvent::EndElement | XmlEvent::EndDocument => return Ok(if white { Children::Whitespace } else { Children::None }),
                XmlEvent::Characters(t) | XmlEvent::CharactersUnescaped(t) => {
                    if !is_white(t) {
                        return Ok(Children::Some);
                    }
                    white |= !t.is_empty();
                }
                XmlEvent::StartElement { .. } | XmlEvent::Comment(_) | XmlEvent::ProcessingInstruction { .. } => return Ok(Children::Some),
                XmlEvent::StartDocument { .. } | XmlEvent::EntityBase(_) | XmlEvent::Attribute { .. } | XmlEvent::EndStartTag => {
                    return Err(unexpected("an event out of place after a start tag"));
                }
            }
            i += 1;
        }
    }

    /// With look_ahead: a child read under the innermost open element (or the document node).
    fn mark_child(&mut self, under: usize, seen: Children) {
        let mark = match under.checked_sub(1).and_then(|i| self.open.get_mut(i)) {
            Some(e) => &mut e.seen,
            None => &mut self.document_seen,
        };
        *mark = (*mark).max(seen);
    }

    fn serial(&mut self) -> u64 {
        let s = self.next_serial;
        self.next_serial += 1;
        s
    }

    /// The next step, or None after the end of the document.
    pub fn next_step(&mut self) -> Result<Option<StreamStep>, XmlError> {
        if let Some(mut e) = self.closed.take() {
            for (_, value, _) in e.attributes.drain(..) {
                self.pull.recycle(value);
            }
            if self.spare_attributes.len() < SPARE_LISTS {
                self.spare_attributes.push(e.attributes);
            }
        }
        if let Some((Leaf::Text(text) | Leaf::Comment(text), _)) = self.leaf.take() {
            self.pull.recycle(text);
        }
        if let Some(spine) = self.spine.take() {
            self.recycle(spine);
        }
        self.children = None;
        let mut line = 0;
        let step = loop {
            let Some(event) = self.event()? else {
                self.last = None;
                return Ok(None);
            };
            match event {
                XmlEvent::StartDocument { base_uri } => {
                    self.base_uri = base_uri;
                    self.serial();
                    break StreamStep::StartDocument;
                }
                XmlEvent::EndDocument => break StreamStep::EndDocument,
                XmlEvent::ElementLine(l) => line = l,
                XmlEvent::StartElement { name, declared_here } => {
                    let serial = self.serial();
                    let attributes = self.spare_attributes.pop().unwrap_or_default();
                    if self.looking {
                        self.mark_child(self.open.len(), Children::Some);
                    }
                    self.open.push(OpenElement { name, declared: declared_here, attributes, line, entity_base: None, serial, seen: Children::None });
                    line = 0;
                }
                XmlEvent::EntityBase(uri) => self.open.last_mut().ok_or_else(|| unexpected("an entity base outside an element"))?.entity_base = Some(uri),
                XmlEvent::Attribute { name, value, flags } => {
                    self.open.last_mut().ok_or_else(|| unexpected("an attribute outside an element"))?.attributes.push((name, value, flags));
                }
                XmlEvent::EndStartTag => break StreamStep::StartElement,
                XmlEvent::EndElement => {
                    self.closed = Some(self.open.pop().ok_or_else(|| unexpected("an end tag with no element open"))?);
                    break StreamStep::EndElement;
                }
                XmlEvent::Characters(mut text) | XmlEvent::CharactersUnescaped(mut text) => {
                    // A run of character data is one text node: read on to the next event that is no character data.
                    loop {
                        match self.event()? {
                            Some(XmlEvent::Characters(more) | XmlEvent::CharactersUnescaped(more)) => {
                                text.push_str(&more);
                                self.pull.recycle(more);
                            }
                            other => {
                                self.give_back(other);
                                break;
                            }
                        }
                    }
                    if text.is_empty() {
                        self.pull.recycle(text);
                        continue;
                    }
                    if self.looking {
                        self.mark_child(self.open.len(), if is_white(&text) { Children::Whitespace } else { Children::Some });
                    }
                    let serial = self.serial();
                    self.leaf = Some((Leaf::Text(text), serial));
                    break StreamStep::Text;
                }
                XmlEvent::ElementContentWhitespace(text) => self.pull.recycle(text),
                XmlEvent::Comment(text) => {
                    if self.looking {
                        self.mark_child(self.open.len(), Children::Some);
                    }
                    let serial = self.serial();
                    self.leaf = Some((Leaf::Comment(text), serial));
                    break StreamStep::Comment;
                }
                XmlEvent::ProcessingInstruction { target, data } => {
                    let entity_base = match self.event()? {
                        Some(XmlEvent::InstructionEntityBase(uri)) => Some(uri),
                        other => {
                            self.give_back(other);
                            None
                        }
                    };
                    if self.looking {
                        self.mark_child(self.open.len(), Children::Some);
                    }
                    let serial = self.serial();
                    self.leaf = Some((Leaf::ProcessingInstruction { target, data, entity_base }, serial));
                    break StreamStep::ProcessingInstruction;
                }
                XmlEvent::InstructionEntityBase(_) => return Err(unexpected("an entity base with no processing instruction")),
            }
        };
        self.last = Some(step.clone());
        Ok(Some(step))
    }

    /// The serial of the current node: the element of a start or end step, the leaf of a leaf step, the document node
    /// of a document step.
    pub fn current_serial(&self) -> Option<u64> {
        match self.last.as_ref()? {
            StreamStep::StartDocument | StreamStep::EndDocument => Some(0),
            StreamStep::StartElement => self.open.last().map(|e| e.serial),
            StreamStep::EndElement => self.closed.as_ref().map(|e| e.serial),
            _ => self.leaf.as_ref().map(|(_, s)| *s),
        }
    }

    /// Whether node is a node of this stream that a spine made now would hold: the current node, an ancestor of it
    /// or an attribute or namespace node of one of these. A streamed node that is not is one the stream has gone
    /// past: using it is an error of the processor's (the streamability analysis should have refused it). A cut's
    /// node is not held: it is in a tree of its own, whole.
    pub fn holds(&self, node: &NodeRef) -> bool {
        if node.doc.order_number() != self.stream || !node.doc.is_spine() {
            return false;
        }
        let Some(serial) = node.doc.stream_serial(node.index) else {
            return false;
        };
        serial == 0
            || self.open.iter().any(|e| e.serial == serial)
            || self.closed.as_ref().is_some_and(|e| e.serial == serial)
            || self.leaf.as_ref().is_some_and(|(_, s)| *s == serial)
    }

    /// node when this stream holds it now (StreamCursor::holds); otherwise the error that says the stream has gone
    /// past it (KXNI0001: never a wrong answer instead).
    pub fn check(&self, node: &NodeRef) -> Result<(), XmlError> {
        if self.holds(node) {
            Ok(())
        } else {
            Err(XmlError::new("KXNI0001", "a streamed node was used after the stream had gone past it", self.base_uri.clone(), 0, 0))
        }
    }

    /// The open elements to put in a spine or a snapshot: the open ones and, after an end step, the one closed.
    fn spine_elements(&self) -> impl Iterator<Item = &OpenElement> {
        self.open.iter().chain(self.closed.as_ref())
    }

    /// The current node in a spine: a Document that holds it, its ancestors and their attributes and namespaces. Made
    /// once a step.
    pub fn spine(&mut self) -> Result<NodeRef, XmlError> {
        if let Some(n) = &self.spine {
            return Ok(n.clone());
        }
        if self.last.is_none() {
            return Err(unexpected("a spine asked for before the first step"));
        }
        // The ancestors of the spine's last node: the elements but the last, or all of them before a leaf.
        let count = self.open.len() + usize::from(self.closed.is_some());
        let ancestors = if self.leaf.is_some() { count } else { count.saturating_sub(1) };
        // Whether the last node has children: asked before the spine is made, the events it reads kept for the steps.
        let last_children = if self.looking && self.leaf.is_none() { Some(self.has_children()?) } else { None };
        let (mut b, mut serials) = self.spine_start(ancestors);
        if self.leaf.is_none()
            && let Some(e) = self.spine_elements().nth(ancestors)
        {
            start(&mut b, e, &e.declared);
            serials.push(e.serial);
        }
        if let Some((leaf, serial)) = &self.leaf {
            add_leaf(&mut b, leaf);
            serials.push(*serial);
        }
        b.flush();
        b.leave_open(&mut self.spine_spare);
        let mut doc = self.done(b);
        let last = (doc.nodes.len() - 1) as u32;
        doc.streamed = Some(match self.spare_identities.pop() {
            Some(mut identity) => {
                *identity = StreamIdentity { stream: self.stream, serials, last_children, cut: false };
                identity
            }
            None => Box::new(StreamIdentity { stream: self.stream, serials, last_children, cut: false }),
        });
        let node = NodeRef::node(&Arc::new(doc), last);
        self.spine = Some(node.clone());
        Ok(node)
    }

    /// Takes the buffers of a spine of this stream for the next spine when nothing else holds it (Arc::try_unwrap):
    /// the step's own, let go at the next step, or one its user is done with.
    pub fn recycle(&mut self, spine: NodeRef) {
        if spine.doc.streamed.as_ref().is_none_or(|s| s.stream != self.stream || s.cut) {
            return;
        }
        let Ok(mut doc) = Arc::try_unwrap(spine.doc) else {
            return;
        };
        if let Some(identity) = doc.streamed.take()
            && identity.serials.capacity() <= ROOM_SERIALS
            && self.spare_identities.len() < SPARE_LISTS
        {
            self.spare_identities.push(identity);
        }
        self.spine_spare.keep(doc);
    }

    /// A builder holding the document node and the first ancestors elements of the spine, with their serials, the
    /// names looked up before going with it (keeping_builder): a copy of a start made before that holds the same
    /// elements, or the deepest that holds some of them with the rest added (kept for the next spines), as long as
    /// its names are still the cursor's.
    fn spine_start(&mut self, ancestors: usize) -> (TreeBuilder, Vec<u64>) {
        let serial_at = |c: &Self, depth: usize| if depth == 0 { 0 } else { c.spine_elements().nth(depth - 1).map_or(0, |e| e.serial) };
        // The starts still on the spine's ancestors, with the cursor's names.
        let mut held = 0;
        while held < self.prefixes.len() {
            let p = &self.prefixes[held];
            if p.depth > ancestors || p.last != serial_at(self, p.depth) || !p.builder.shares_names(&self.names) {
                break;
            }
            held += 1;
        }
        for p in self.prefixes.drain(held..) {
            p.builder.leave(&mut self.spine_spare);
        }
        // A copy of a start has room for what the spine adds to it: the elements past the start's (with the spine's
        // last element), their attributes, and the characters of these and of a leaf.
        let room = |c: &Self, from: usize| {
            let (mut nodes, mut attributes, mut text) = (1usize, 0usize, 0usize);
            for e in c.spine_elements().skip(from) {
                nodes += 1;
                attributes += e.attributes.len();
                text += e.attributes.iter().map(|(_, v, _)| v.len()).sum::<usize>();
            }
            if let Some((Leaf::Text(t) | Leaf::Comment(t), _)) = &c.leaf {
                text += t.len();
            }
            (nodes, attributes, text)
        };
        // The start to copy: one holding all the ancestors, or the deepest holding some of them.
        let (mut b, mut serials, from) = match self.prefixes.last() {
            Some(p) => {
                let (nodes, attributes, text) = room(self, p.depth);
                let b = p.builder.fork_into(&mut self.spine_spare, Some(std::mem::take(&mut self.memo)), nodes, attributes, text);
                let mut serials = self.spare_identities.last_mut().map(|i| std::mem::take(&mut i.serials)).unwrap_or_default();
                serials.clear();
                serials.reserve_exact(p.serials.len() + nodes);
                serials.extend_from_slice(&p.serials);
                if p.depth == ancestors {
                    return (b, serials);
                }
                (b, serials, p.depth)
            }
            None => {
                let mut b = self.keeping_builder();
                b.start_document(&self.base_uri);
                b.set_document_uri(&self.document_uri);
                (b, vec![0], 0)
            }
        };
        for e in self.spine_elements().take(ancestors).skip(from) {
            start(&mut b, e, &e.declared);
            serials.push(e.serial);
        }
        self.prefixes.push(SpinePrefix { depth: ancestors, last: serial_at(self, ancestors), builder: b.fork_into(&mut self.spine_spare, None, 0, 0, 0), serials: serials.clone() });
        (b, serials)
    }

    /// The base URI the current element's parent gives (or the current leaf's): the document's, then each open
    /// element's external entity and xml:base in turn.
    fn base_of_parent(&self, include_last: bool) -> String {
        let mut base = self.base_uri.clone();
        let elements: Vec<&OpenElement> = self.spine_elements().collect();
        let n = if include_last { elements.len() } else { elements.len().saturating_sub(1) };
        for e in &elements[..n] {
            if let Some(uri) = &e.entity_base {
                base.clone_from(uri);
            }
            if let Some((_, value, _)) = e.attributes.iter().find(|(a, _, _)| *a.uri == *XML_NAMESPACE && &*a.local == "base") {
                base = resolve_reference(value, &base).unwrap_or(base);
            }
        }
        base
    }

    /// The current node and what is under it as a tree of its own, read to the node's end: after a start step, the
    /// stream is left at the element's end step (or the document's), which has still to be taken as a step's effect
    /// by the caller: the cursor's last step is that end. With snapshot, the node's ancestors come too, each
    /// with its attributes and namespaces and no other child (fn:snapshot, section 18.4); without, the node has no
    /// parent and its in-scope namespaces are declared on it (fn:copy-of, section 18.3). The node is the cut's
    /// tree node 0 without snapshot; with it, it is the last ancestor's child; the index is returned with the cut (0
    /// for the document node). At an end step, what was under the element has been read already: the cut holds the
    /// element and its attributes alone.
    pub fn cut(&mut self, snapshot: bool) -> Result<(Cut, u32), XmlError> {
        self.cut_into(snapshot, None)
    }

    /// As cut(true) at an element's start, the element also kept in projector, as Projector::keep keeps it: its
    /// subtree is read once, into both.
    pub fn cut_kept(&mut self, projector: &mut Projector) -> Result<(Cut, u32), XmlError> {
        if self.last != Some(StreamStep::StartElement) {
            return Err(unexpected("an element kept that has not just started"));
        }
        projector.open_ancestors(self);
        let cut = self.cut_into(true, Some(&mut projector.b))?;
        projector.b.end_element();
        projector.serials.extend_from_slice(&cut.0.serials()[cut.1 as usize..]);
        Ok(cut)
    }

    fn cut_into(&mut self, snapshot: bool, mut also: Option<&mut TreeBuilder>) -> Result<(Cut, u32), XmlError> {
        let step = self.last.clone().ok_or_else(|| unexpected("a cut asked for before the first step"))?;
        let mut b = self.keeping_builder();
        b.reuse(std::mem::take(&mut self.cut_leftovers));
        let mut serials = Vec::with_capacity(self.cut_serials);
        // The ancestors are the open elements but, after a start step, the last, which is the cut's own element;
        // after an end step, the element closed is.
        let ancestors = match step {
            StreamStep::StartElement => self.open.len().saturating_sub(1),
            _ => self.open.len(),
        };
        let whole_document = matches!(step, StreamStep::StartDocument | StreamStep::EndDocument);
        if whole_document || snapshot {
            b.start_document(&self.base_uri);
            b.set_document_uri(&self.document_uri);
            serials.push(0);
        } else {
            b.set_base_uri(&self.base_of_parent(self.leaf.is_some()));
        }
        let element_step = matches!(step, StreamStep::StartElement | StreamStep::EndElement);
        if snapshot && !whole_document {
            for e in self.open[..ancestors].iter().chain(if element_step { None } else { self.closed.as_ref() }) {
                start(&mut b, e, &e.declared);
                serials.push(e.serial);
            }
        }
        let node = if whole_document { 0 } else { serials.len() as u32 };
        match step {
            StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction => {
                if let Some((leaf, serial)) = &self.leaf {
                    add_leaf(&mut b, leaf);
                    serials.push(*serial);
                }
            }
            StreamStep::StartElement | StreamStep::EndElement => {
                let own = if step == StreamStep::StartElement { self.open.last() } else { self.closed.as_ref() };
                let Some(e) = own else {
                    return Err(unexpected("no element to cut"));
                };
                if snapshot {
                    start(&mut b, e, &e.declared);
                } else {
                    start(&mut b, e, &in_scope(&self.open[..ancestors], e));
                }
                serials.push(e.serial);
                if step == StreamStep::StartElement {
                    if let Some(also) = also.as_deref_mut() {
                        start(also, e, &e.declared);
                    }
                    self.read_subtree(&mut b, also, &mut serials)?;
                }
                b.end_element();
            }
            StreamStep::StartDocument => self.read_subtree(&mut b, None, &mut serials)?,
            StreamStep::EndDocument => {}
        }
        b.flush();
        self.cut_leftovers = b.leftovers();
        self.cut_serials = if serials.len() > ROOM_SERIALS { 0 } else { serials.len() };
        let mut doc = self.done(b);
        doc.streamed = Some(Box::new(StreamIdentity { stream: self.stream, serials, last_children: None, cut: true }));
        Ok((Cut { doc: Arc::new(doc) }, node))
    }

    /// Reads the steps under the current node (an element just started, or the document) into b (and also, if
    /// given), to the node's end; the cursor is left at that end.
    fn read_subtree(&mut self, b: &mut TreeBuilder, mut also: Option<&mut TreeBuilder>, serials: &mut Vec<u64>) -> Result<(), XmlError> {
        let mut inner = 0usize;
        loop {
            let step = self.next_step()?.ok_or_else(|| unexpected("the stream ended inside a node being cut"))?;
            match step {
                StreamStep::StartElement => {
                    let e = self.open.last().ok_or_else(|| unexpected("no element open"))?;
                    start(b, e, &e.declared);
                    if let Some(also) = also.as_deref_mut() {
                        start(also, e, &e.declared);
                    }
                    serials.push(e.serial);
                    inner += 1;
                }
                StreamStep::EndElement if inner > 0 => {
                    b.end_element();
                    if let Some(also) = also.as_deref_mut() {
                        also.end_element();
                    }
                    inner -= 1;
                }
                StreamStep::EndElement | StreamStep::EndDocument => return Ok(()),
                StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction => {
                    if let Some((leaf, serial)) = &self.leaf {
                        add_leaf(b, leaf);
                        if let Some(also) = also.as_deref_mut() {
                            add_leaf(also, leaf);
                        }
                        serials.push(*serial);
                    }
                }
                StreamStep::StartDocument => return Err(unexpected("a document inside a document")),
            }
        }
    }
}

/// A projection of a stream: a tree of the elements kept (Projector::keep), each with all under it, and their
/// ancestors with their attributes and namespaces and no other child; nothing else of the stream.
pub struct Projector {
    b: TreeBuilder,
    /// How many of the open elements (outermost first) have been started in the tree.
    opened: usize,
    /// The stream, and the serial of each tree node added so far: the projection's nodes stand in for the streamed
    /// nodes, as a cut's do.
    stream: u64,
    serials: Vec<u64>,
}

impl Projector {
    /// A projection of the stream the cursor reads, its document's start the cursor's last step.
    pub fn new(cursor: &StreamCursor<'_>) -> Self {
        let mut b = cursor.builder();
        b.start_document(&cursor.base_uri);
        b.set_document_uri(&cursor.document_uri);
        Projector { b, opened: 0, stream: cursor.stream, serials: vec![0] }
    }

    /// The element the cursor's last step started kept, with all under it, and its ancestors not yet in the tree:
    /// the cursor is left at the element's end.
    pub fn keep(&mut self, cursor: &mut StreamCursor<'_>) -> Result<(), XmlError> {
        if cursor.last != Some(StreamStep::StartElement) {
            return Err(unexpected("an element kept that has not just started"));
        }
        self.open_ancestors(cursor);
        let e = &cursor.open[cursor.open.len() - 1];
        start(&mut self.b, e, &e.declared);
        self.serials.push(e.serial);
        cursor.read_subtree(&mut self.b, None, &mut self.serials)?;
        self.b.end_element();
        Ok(())
    }

    /// The leaf the cursor's last step read (a text node, comment or processing instruction) kept, with its
    /// ancestors not yet in the tree.
    pub fn keep_leaf(&mut self, cursor: &StreamCursor<'_>) -> Result<(), XmlError> {
        let Some((leaf, serial)) = &cursor.leaf else {
            return Err(unexpected("a leaf kept that has not just been read"));
        };
        self.open_to(cursor, cursor.open.len());
        add_leaf(&mut self.b, leaf);
        self.serials.push(*serial);
        Ok(())
    }

    /// The ancestors of the element the cursor's last step started that are not yet in the tree started in it.
    fn open_ancestors(&mut self, cursor: &StreamCursor<'_>) {
        self.open_to(cursor, cursor.open.len().saturating_sub(1));
    }

    /// The first own open elements started in the tree, those not yet in it.
    fn open_to(&mut self, cursor: &StreamCursor<'_>, own: usize) {
        for e in &cursor.open[self.opened.min(own)..own] {
            start(&mut self.b, e, &e.declared);
            self.serials.push(e.serial);
        }
        self.opened = self.opened.max(own);
    }

    /// The cursor's last step ended an element: in the tree, it is ended too.
    pub fn ended(&mut self, cursor: &StreamCursor<'_>) {
        if cursor.open.len() < self.opened {
            self.b.end_element();
            self.opened -= 1;
        }
    }

    /// The tree, once the document's end has been read from cursor.
    pub fn finish(mut self, cursor: &mut StreamCursor<'_>) -> Document {
        self.b.flush();
        let mut doc = self.b.into_document();
        doc.unparsed_entities = cursor.entities();
        doc.streamed = Some(Box::new(StreamIdentity { stream: self.stream, serials: self.serials, last_children: None, cut: true }));
        doc
    }
}

/// The namespace declarations that put on e make its in-scope namespaces the ones it has in the stream: the
/// ancestors' bindings, innermost first, then e's own (an undeclared default leaves none).
fn in_scope(ancestors: &[OpenElement], e: &OpenElement) -> Vec<NamespaceDecl> {
    let mut out: Vec<NamespaceDecl> = Vec::new();
    for a in ancestors.iter().chain(std::iter::once(e)) {
        for d in &a.declared {
            out.retain(|o| o.prefix != d.prefix);
            out.push(d.clone());
        }
    }
    out.retain(|d| !d.uri.is_empty());
    out
}

/// Whether a text is all white space (XML's: space, tab, carriage return, line feed).
fn is_white(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
}

fn start(b: &mut TreeBuilder, e: &OpenElement, declared: &[NamespaceDecl]) {
    if e.line != 0 {
        b.element_line(e.line);
    }
    b.start_element(e.name.as_name(), declared);
    if let Some(uri) = &e.entity_base {
        b.entity_base(uri);
    }
    for (name, value, flags) in &e.attributes {
        b.attribute(name.as_name(), value, *flags);
    }
    b.end_start_tag();
}

fn add_leaf(b: &mut TreeBuilder, leaf: &Leaf) {
    match leaf {
        Leaf::Text(t) => b.characters(t),
        Leaf::Comment(t) => b.comment(t),
        Leaf::ProcessingInstruction { target, data, entity_base } => {
            b.processing_instruction(target, data);
            if let Some(uri) = entity_base {
                b.instruction_entity_base(uri);
            }
        }
    }
}
