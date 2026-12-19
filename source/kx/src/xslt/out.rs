//! Where instructions write: Out takes the events and items a sequence constructor produces. TreeOut builds a tree
//! from them by XSLT 3.0's rules for constructing complex content (section 5.7.1: adjacent atomic values joined by a
//! space into text, a document node's children in its place, attributes before any child, empty text dropped) and
//! fixes up namespaces (each name's prefix declared, a clash given another prefix). SequenceOut keeps the items: a
//! node built at its top level is a node without a parent.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::flow::Flow;
use super::instructions::OutName;
use crate::core::error::XPathError;
use crate::serialize::emit_subtree;
use crate::tree::{Document, NodeKind, NodeRef, TreeBuilder};
use crate::xpath::Meter;
use crate::xdm::item::{Item, sequence_bytes};
use crate::xml::{ATTR_IS_ID, Name, NamespaceDecl, Receiver, XML_NAMESPACE};

type R = Result<(), XPathError>;

/// What a tree takes beside what Document::bytes sees of it, roughly (Limits::max_bytes): a tree of one small node
/// was measured at about 2,100 bytes, 500 of them seen.
pub(crate) const TREE_BYTES: u64 = 1500;

/// What an attribute or a namespace node held for a start tag takes beside its characters, roughly.
const HELD_BYTES: usize = 64;

/// The rules a tree is built by: XSLT's, or XQuery's (3.1 section 3.9.1.3), which raise other errors and copy a node's
/// namespaces only when preserve (copy-namespaces).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Rules {
    Xslt,
    XQuery { preserve: bool },
}

/// An attribute or namespace node with no element to go on (section 5.7.1): in a document node's content (top: no
/// element is open) XTDE0420, else after an element's children XTDE0410; XQuery's XPTY0004 and XQTY0024.
fn misplaced(rules: Rules, top: bool, what: &str) -> XPathError {
    if rules != Rules::Xslt {
        let code = if top { "XPTY0004" } else { "XQTY0024" };
        XPathError::new(code, format!("{what} cannot be in the content here"))
    } else if top {
        XPathError::new("XTDE0420", format!("{what} is in the content of a document node"))
    } else {
        XPathError::new("XTDE0410", format!("{what} comes after the element's children"))
    }
}

pub(crate) trait Out {
    fn start_element(&mut self, name: &OutName, namespaces: &[NamespaceDecl]) -> R;
    /// start_element with namespaces that are shared, which an output that keeps them need not copy.
    fn start_shared(&mut self, name: &OutName, namespaces: &Arc<[NamespaceDecl]>) -> R {
        self.start_element(name, namespaces)
    }
    fn attribute(&mut self, name: &OutName, value: &str) -> R;
    fn end_element(&mut self) -> R;
    fn text(&mut self, text: &str) -> R;
    /// Text whose output escaping is disabled (section 26.2): marked only in a final result tree, elsewhere text.
    fn text_unescaped(&mut self, text: &str) -> R {
        self.text(text)
    }
    /// Whether text whose output escaping is disabled keeps its mark here: only where final output state writes
    /// (section 26.2).
    fn keeps_marks(&self) -> bool {
        false
    }
    fn comment(&mut self, text: &str) -> R;
    fn processing_instruction(&mut self, target: &str, data: &str) -> R;
    /// A namespace node for the element being built.
    fn namespace(&mut self, prefix: &str, uri: &str) -> R;
    /// The element being built does not pass its namespace nodes to its children (inherit-namespaces="no").
    fn no_inherit(&mut self);
    /// The element being built takes only the namespace bindings declared on the elements around it, not those
    /// namespace fixup made for their names (XQuery 3.1 section 3.9.4: a direct constructor in another's content).
    fn declared_only(&mut self) {}
    /// An item: an atomic value, or a node as it is (xsl:sequence).
    fn item(&mut self, item: &Item) -> R;
    /// A copy of a node (xsl:copy-of): a new node, its namespaces copied unless copy_namespaces is false (then only
    /// the ones its names use).
    fn copy(&mut self, node: &NodeRef, copy_namespaces: bool) -> R;
    /// Said before a copy is written - an element started, or copy called: the base URIs of the copy should it be
    /// a node without a parent (sections 11.9.1, 11.9.2). It keeps the base URI of the node copied, which of gives;
    /// an xml:base attribute it has is resolved against instruction, the base URI of the xsl:copy or xsl:copy-of.
    /// Only an output whose next node has no parent asks of.
    fn copy_bases(&mut self, _of: &dyn Fn() -> Option<String>, _instruction: &str) {}
    /// Said where the xsl:apply-templates a streamed template rule's children go in is evaluated (XsltState::hole):
    /// what comes after is written once the children have been (stream_modes::Split).
    fn hole(&mut self) -> R {
        Ok(())
    }
    /// Whether a document node's content may be written here as it is made, not built into a document first: where
    /// a document node written would only add its children (the top of a final result tree).
    fn takes_document_content(&self) -> bool {
        false
    }
}

/// The base URIs Out::copy_bases is told: the base URI of the node copied, and the instruction's.
pub(crate) type CopyBases = (String, String);

struct Pending {
    name: OutName,
    /// The namespaces given with the start tag, shared, and those the content's namespace nodes add; by prefix,
    /// made at the first namespace node.
    namespaces: Arc<[NamespaceDecl]>,
    added: Vec<NamespaceDecl>,
    by_prefix: Option<HashMap<String, String>>,
    /// The attributes in the order written; one written again is taken out here (None) and put at the end.
    attributes: Vec<Option<(OutName, String)>>,
    /// Where each attribute is in attributes, by namespace URI and local name.
    places: HashMap<(String, String), usize>,
    inherit: bool,
    declared_only: bool,
    /// Receiver::entity_base, for an element copied from a tree that has it.
    entity_base: Option<String>,
    /// The bytes the attributes and namespace nodes held take, roughly.
    bytes: u64,
}

pub(crate) struct TreeOut {
    builder: TreeBuilder,
    /// Where the events go instead of the builder: a final result written to the host as it is made.
    flow: Option<Box<Flow>>,
    pending: Option<Pending>,
    /// The namespace bindings the open elements made, outermost first, in one list (a lookup goes through the
    /// bindings, not the elements: a deep tree with few bindings stays linear), and where each element's begin.
    bindings: Vec<(String, String)>,
    /// Where each prefix is bound in bindings, innermost last.
    bound_at: HashMap<String, Vec<usize>>,
    scopes: Vec<usize>,
    /// For each open element, whether its children have its namespace nodes.
    inherits: Vec<bool>,
    /// Where in bindings namespace fixup made one for a name (XQuery's rules only), in order.
    fixups: Vec<usize>,
    last_atomic: bool,
    error: Option<XPathError>,
    /// A final result tree (section 2.3.6): made by sequence normalization, where a function item at the top is
    /// SENR0001 rather than XTDE0450.
    final_result: bool,
    /// Whether text_unescaped marks its text (section 26.2): in a final result tree, and in the trees of a raw result
    /// that final output state writes.
    marks: bool,
    /// For a tree without a document node whose root is a copy: Out::copy_bases.
    copy_bases: Option<CopyBases>,
    /// Where the bytes the tree takes are counted (KXLM0003), and how many of them have been.
    meter: Meter,
    counted: u64,
    rules: Rules,
}

fn is_xml_id(n: &OutName) -> bool {
    n.uri == XML_NAMESPACE && n.local == "id"
}

/// An xml:id attribute's value space-normalized (sections 11.1.2, 11.3).
fn id_value(value: &str) -> String {
    value.split([' ', '\t', '\n', '\r']).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")
}

fn name_of(n: &OutName) -> Name<'_> {
    Name { prefix: &n.prefix, uri: &n.uri, local: &n.local }
}

impl TreeOut {
    /// A tree under a document node.
    pub(crate) fn document(base_uri: &str, meter: &Meter) -> Self {
        let mut tree = Self::parentless(meter);
        tree.builder.start_document(base_uri);
        tree
    }

    /// A tree under a document node that is a copy of another: of's base URI, and its unparsed entities (sections
    /// 11.9.1, 11.9.2).
    pub(crate) fn document_copy(of: &crate::tree::Document, meter: &Meter) -> Self {
        let mut tree = Self::document(of.base_uri(), meter);
        tree.builder.set_unparsed_entities(of.unparsed_entities.clone());
        tree
    }

    /// The final result tree under a document node (section 2.3.6).
    pub(crate) fn final_result(base_uri: &str, meter: &Meter) -> Self {
        Self { final_result: true, marks: true, ..Self::document(base_uri, meter) }
    }

    /// A final result whose events go to flow, which writes it to the host as they come.
    pub(crate) fn flowing(flow: Flow, meter: &Meter) -> Self {
        Self { flow: Some(Box::new(flow)), ..Self::final_result("", meter) }
    }

    /// The final result flowing has written, closed.
    pub(crate) fn finish_flow(mut self) -> R {
        self.flush()?;
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        self.flow.take().map_or(Ok(()), |f| f.finish())
    }

    /// Where the tree's events go: the builder, or the flow.
    fn sink(&mut self) -> &mut dyn Receiver {
        match &mut self.flow {
            Some(f) => &mut **f,
            None => &mut self.builder,
        }
    }

    /// A tree whose root is the first node written (an element, a text node ...), without a parent. What it takes
    /// is counted on meter as it is written.
    pub(crate) fn parentless(meter: &Meter) -> Self {
        Self {
            builder: TreeBuilder::default(),
            flow: None,
            pending: None,
            bindings: Vec::new(),
            bound_at: HashMap::new(),
            scopes: Vec::new(),
            inherits: Vec::new(),
            fixups: Vec::new(),
            last_atomic: false,
            error: None,
            final_result: false,
            marks: false,
            copy_bases: None,
            meter: meter.clone(),
            counted: 0,
            rules: Rules::Xslt,
        }
    }

    /// The same tree, built by rules.
    pub(crate) fn with_rules(mut self, rules: Rules) -> Self {
        self.rules = rules;
        self
    }

    /// Counts what the tree has come to take since it was last counted: KXLM0003 past the limit.
    fn count(&mut self) -> R {
        if let Some(f) = &self.flow {
            return f.failed();
        }
        if !self.meter.counts() {
            return Ok(());
        }
        let now = TREE_BYTES + self.builder.bytes() + self.pending.as_ref().map_or(0, |p| p.bytes);
        if now > self.counted {
            self.meter.charge(now - self.counted)?;
            self.counted = now;
        }
        Ok(())
    }

    /// The same tree, its text_unescaped marking its text when marks: a tree written where final output state writes
    /// (section 26.2).
    pub(crate) fn marking(mut self, marks: bool) -> Self {
        self.marks = marks;
        self
    }

    /// A tree like parentless's, its base URI base_uri.
    pub(crate) fn parentless_with_base(base_uri: &str, meter: &Meter) -> Self {
        let mut tree = Self::parentless(meter);
        tree.builder.set_base_uri(base_uri);
        tree
    }

    /// An attribute node without a parent (section 11.3): a document of its own that holds no tree node. A name in a
    /// namespace is given a prefix when it has none.
    pub(crate) fn parentless_attribute(name: &OutName, value: &str, meter: &Meter) -> Result<NodeRef, XPathError> {
        let mut builder = TreeBuilder::default();
        let prefix = if name.prefix.is_empty() && !name.uri.is_empty() { "ns0" } else { name.prefix.as_str() };
        let (value, flags) = if is_xml_id(name) { (id_value(value), ATTR_IS_ID) } else { (value.to_owned(), 0) };
        builder.parentless_attribute(Name { prefix, uri: &name.uri, local: &name.local }, &value, flags);
        meter.charge(TREE_BYTES + builder.bytes())?;
        let doc = builder.take().map_err(|e| XPathError::new("KXLM0001", e.describe()))?;
        Ok(NodeRef::attribute(&doc, 0))
    }

    /// A namespace node without a parent (section 11.7): a document of its own that holds no tree node.
    pub(crate) fn parentless_namespace(prefix: &str, uri: &str, meter: &Meter) -> Result<NodeRef, XPathError> {
        let mut builder = TreeBuilder::default();
        let code = builder.parentless_namespace(prefix, uri);
        meter.charge(TREE_BYTES + builder.bytes())?;
        let doc = builder.take().map_err(|e| XPathError::new("KXLM0001", e.describe()))?;
        Ok(NodeRef { doc, index: Document::NONE, slot: -2 - code as i32 })
    }

    /// The index the next node written gets in the tree: what is held written first.
    pub(crate) fn next_index(&mut self) -> Result<u32, XPathError> {
        self.flush()?;
        self.builder.flush();
        Ok(self.builder.next_index())
    }

    /// The tree built.
    pub(crate) fn finish(mut self) -> Result<Arc<Document>, XPathError> {
        self.flush()?;
        self.count()?;
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        if let Some((of, instruction)) = self.copy_bases.take() {
            self.builder.set_base_uri(if self.builder.root_has_xml_base() { &instruction } else { &of });
        }
        self.builder.end_document();
        self.builder.take().map_err(|e| XPathError::new("KXLM0001", e.describe()))
    }

    /// The URI prefix is bound to in the output so far, with the bindings about to be made (None for a prefix
    /// undeclared; the default namespace undeclared is "").
    fn bound<'a>(&'a self, prefix: &str, making: &'a Making) -> Option<&'a str> {
        if prefix == "xml" {
            return Some(XML_NAMESPACE);
        }
        making.get(prefix).or_else(|| self.bound_before(prefix, self.bindings.len())).filter(|u| prefix.is_empty() || !u.is_empty())
    }

    /// The URI prefix is bound to by the first end of bindings.
    fn bound_before(&self, prefix: &str, end: usize) -> Option<&str> {
        let at = self.bound_at.get(prefix)?.iter().rev().find(|&&i| i < end)?;
        Some(&self.bindings[*at].1)
    }

    /// A prefix for uri that is not bound to another URI: one bound to it already, or a new one - wanted (the
    /// prefix written, bound to another URI) with a number after it, from the number first on (0 for an element,
    /// an attribute's place among the attributes); ns and a number when no prefix was written.
    fn free_prefix(&self, wanted: &str, first: usize, uri: &str, making: &Making) -> String {
        if let Some((p, _)) = making.iter().chain(self.bindings.iter()).find(|(p, u)| u == uri && !p.is_empty() && self.bound(p, making) == Some(uri)) {
            return p.clone();
        }
        let numbered = |n: usize| if wanted.is_empty() { format!("ns{n}") } else { format!("{wanted}_{}", first + n) };
        (0..).map(numbered).find(|p| self.bound(p, making).is_none()).unwrap_or_default()
    }

    /// Writes the start tag held: its namespace declarations made complete (section 5.7.3, namespace fixup). What
    /// was written before it is counted.
    fn flush(&mut self) -> R {
        self.count()?;
        let Some(p) = self.pending.take() else { return Ok(()) };
        let mut making = Making::default();
        // The child of an element that does not pass on its namespace nodes (inherit-namespaces="no", sections
        // 11.1.2, 11.2.3, 11.9.1) has none of them: it has what the nearest enclosing element that passes its own on
        // has (an element that does not passes on nothing it was given either). Each binding that element made is
        // undone - undeclared, or that nearer element's restored; the elements between made theirs undone the same
        // way, so their own are the only ones to undo. This element's own come over them.
        let mut restored: HashSet<String> = HashSet::new();
        if self.inherits.last() == Some(&false)
            && let Some(&begin) = self.scopes.last()
        {
            let passing = self.inherits.iter().rposition(|&i| i).map_or(0, |j| self.scopes.get(j + 1).copied().unwrap_or(begin));
            for (prefix, uri) in &self.bindings[begin..] {
                if !uri.is_empty() {
                    making.set(prefix, self.bound_before(prefix, passing).unwrap_or(""));
                    restored.insert(prefix.clone());
                }
            }
        }
        // A direct constructor in another's content: each binding fixup made for the names around it, still in
        // effect, is undone - the binding declared before it restored, or none.
        if p.declared_only {
            for &i in &self.fixups {
                let prefix = &self.bindings[i].0;
                let at = &self.bound_at[prefix];
                if at.last() == Some(&i) {
                    let before = at.iter().rev().find(|&&j| j < i && self.fixups.binary_search(&j).is_err());
                    making.set(prefix, before.map_or("", |&j| self.bindings[j].1.as_str()));
                    restored.insert(prefix.clone());
                }
            }
        }
        // The prefixes bound below for names (namespace fixup), kept by XQuery's rules for declared_only.
        let mut fixed: HashSet<String> = HashSet::new();
        let track = self.rules != Rules::Xslt;
        let make = |making: &mut Making, restored: &mut HashSet<String>, prefix: &str, uri: &str| {
            restored.remove(prefix);
            making.set(prefix, uri);
        };
        for d in p.namespaces.iter().chain(&p.added) {
            if d.prefix == "xml" || self.bound(&d.prefix, &making) == Some(d.uri.as_str()) || (d.prefix.is_empty() && d.uri.is_empty() && self.bound("", &making).is_none()) {
                continue;
            }
            make(&mut making, &mut restored, &d.prefix, &d.uri);
        }
        let mut fix = |making: &mut Making, restored: &mut HashSet<String>, prefix: &str, uri: &str| {
            if track {
                fixed.insert(prefix.to_owned());
            }
            make(making, restored, prefix, uri);
        };
        let mut name = p.name.clone();
        let element_bound = self.bound(&name.prefix, &making).unwrap_or("").to_owned();
        if element_bound != name.uri {
            let declared_here = making.get(&name.prefix).is_some_and(|u| !u.is_empty()) && !restored.contains(&name.prefix);
            if declared_here {
                name.prefix = self.free_prefix(&name.prefix, 0, &name.uri, &making);
            }
            if self.bound(&name.prefix, &making) != Some(name.uri.as_str()) {
                fix(&mut making, &mut restored, &name.prefix, &name.uri);
            }
        }
        let mut attributes = Vec::with_capacity(p.attributes.len());
        for (place, (an, v)) in p.attributes.into_iter().flatten().enumerate() {
            let mut an = an;
            if an.uri.is_empty() {
                an.prefix.clear();
            } else if an.prefix.is_empty() || self.bound(&an.prefix, &making).is_some_and(|u| u != an.uri) {
                an.prefix = self.free_prefix(&an.prefix, place + 1, &an.uri, &making);
                if self.bound(&an.prefix, &making).is_none() {
                    fix(&mut making, &mut restored, &an.prefix, &an.uri);
                }
            } else if self.bound(&an.prefix, &making).is_none() {
                fix(&mut making, &mut restored, &an.prefix, &an.uri);
            }
            attributes.push((an, v));
        }
        let declared: Vec<NamespaceDecl> = making.iter().map(|(p, u)| NamespaceDecl { prefix: p.clone(), uri: u.clone() }).collect();
        self.sink().start_element(name_of(&name), &declared);
        if let Some(uri) = &p.entity_base {
            self.sink().entity_base(uri);
        }
        for (an, v) in &attributes {
            self.sink().attribute(name_of(an), v, if is_xml_id(an) { ATTR_IS_ID } else { 0 });
        }
        self.sink().end_start_tag();
        self.scopes.push(self.bindings.len());
        self.inherits.push(p.inherit);
        for (prefix, uri) in making.list.into_iter().flatten() {
            if fixed.contains(&prefix) {
                self.fixups.push(self.bindings.len());
            }
            self.bound_at.entry(prefix.clone()).or_default().push(self.bindings.len());
            self.bindings.push((prefix, uri));
        }
        Ok(())
    }

    /// Copies node (a subtree, a document's children) into the tree.
    pub(super) fn copy_into(&mut self, node: &NodeRef, copy_namespaces: bool) -> R {
        let mut adapter = Copier { out: self, error: None, copy_namespaces };
        emit_subtree(&node.doc, node.index, &mut adapter);
        match adapter.error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// emit_subtree's events into a TreeOut.
struct Copier<'a> {
    out: &'a mut TreeOut,
    error: Option<XPathError>,
    copy_namespaces: bool,
}

impl Copier<'_> {
    /// Whether a call has failed: nothing more is written then.
    fn failed(&self) -> bool {
        self.error.is_some()
    }

    fn keep(&mut self, r: R) {
        if let Err(e) = r
            && self.error.is_none()
        {
            self.error = Some(e);
        }
    }
}

/// The namespace bindings a start tag makes, in order: a prefix bound again moves to the end.
#[derive(Default)]
struct Making {
    list: Vec<Option<(String, String)>>,
    at: HashMap<String, usize>,
}

impl Making {
    fn get(&self, prefix: &str) -> Option<&str> {
        self.at.get(prefix).and_then(|&i| self.list[i].as_ref()).map(|(_, u)| u.as_str())
    }

    fn set(&mut self, prefix: &str, uri: &str) {
        if let Some(i) = self.at.insert(prefix.to_owned(), self.list.len()) {
            self.list[i] = None;
        }
        self.list.push(Some((prefix.to_owned(), uri.to_owned())));
    }

    fn iter(&self) -> impl Iterator<Item = &(String, String)> {
        self.list.iter().flatten()
    }
}

fn out_name(n: Name<'_>) -> OutName {
    OutName { prefix: n.prefix.to_owned(), uri: n.uri.to_owned(), local: n.local.to_owned() }
}

impl Receiver for Copier<'_> {
    fn start_document(&mut self, _base_uri: &str) {}
    fn end_document(&mut self) {}
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        if self.failed() {
            return;
        }
        let r = self.out.start_element(&out_name(name), if self.copy_namespaces { declared_here } else { &[] });
        self.keep(r);
        // copy-namespaces="no" holds for every element copied (section 11.9.2): the namespace nodes fixup gives
        // one are not its copied children's.
        if !self.copy_namespaces {
            self.out.no_inherit();
        }
    }
    fn entity_base(&mut self, uri: &str) {
        if let Some(p) = self.out.pending.as_mut() {
            p.entity_base = Some(uri.to_owned());
        }
    }
    fn attribute(&mut self, name: Name<'_>, value: &str, _flags: u8) {
        if self.failed() {
            return;
        }
        let r = self.out.attribute(&out_name(name), value);
        self.keep(r);
    }
    fn end_start_tag(&mut self) {}
    fn end_element(&mut self) {
        if self.failed() {
            return;
        }
        let r = self.out.end_element();
        self.keep(r);
    }
    fn characters(&mut self, text: &str) {
        if self.failed() {
            return;
        }
        let r = self.out.text(text);
        self.keep(r);
    }
    fn characters_unescaped(&mut self, text: &str) {
        if self.failed() {
            return;
        }
        let r = self.out.text_unescaped(text);
        self.keep(r);
    }
    fn comment(&mut self, text: &str) {
        if self.failed() {
            return;
        }
        let r = self.out.comment(text);
        self.keep(r);
    }
    fn processing_instruction(&mut self, target: &str, data: &str) {
        if self.failed() {
            return;
        }
        let r = self.out.processing_instruction(target, data);
        self.keep(r);
    }
}

impl Out for TreeOut {
    fn start_element(&mut self, name: &OutName, namespaces: &[NamespaceDecl]) -> R {
        self.start_shared(name, &Arc::from(namespaces))
    }

    fn start_shared(&mut self, name: &OutName, namespaces: &Arc<[NamespaceDecl]>) -> R {
        self.flush()?;
        self.last_atomic = false;
        let pending = Pending { name: name.clone(), namespaces: namespaces.clone(), added: Vec::new(), by_prefix: None, attributes: Vec::new(), places: HashMap::new(), inherit: true, declared_only: false, entity_base: None, bytes: 0 };
        self.pending = Some(pending);
        Ok(())
    }

    fn attribute(&mut self, name: &OutName, value: &str) -> R {
        let top = self.scopes.is_empty();
        let Some(p) = self.pending.as_mut() else {
            return Err(misplaced(self.rules, top, &format!("the attribute {}", name.local)));
        };
        if let Some(earlier) = p.places.insert((name.uri.clone(), name.local.clone()), p.attributes.len()) {
            if self.rules != Rules::Xslt {
                return Err(XPathError::new("XQDY0025", format!("the element has two attributes named {}", name.local)));
            }
            p.attributes[earlier] = None;
        }
        // An xml:id attribute is space-normalized (sections 11.1.2, 11.3); it is an ID (flush).
        let value = if is_xml_id(name) { id_value(value) } else { value.to_owned() };
        p.bytes += (HELD_BYTES + name.uri.len() + name.local.len() + value.len()) as u64;
        p.attributes.push(Some((name.clone(), value)));
        self.count()
    }

    fn end_element(&mut self) -> R {
        self.flush()?;
        self.sink().end_element();
        if let Some(begin) = self.scopes.pop() {
            while self.fixups.last().is_some_and(|&i| i >= begin) {
                self.fixups.pop();
            }
            for (prefix, _) in self.bindings.drain(begin..) {
                if let Some(at) = self.bound_at.get_mut(&prefix) {
                    at.pop();
                }
            }
        }
        self.inherits.pop();
        self.last_atomic = false;
        Ok(())
    }

    fn text(&mut self, text: &str) -> R {
        // A zero-length text node adds nothing to content, but it parts the atomic values on either side (section
        // 5.7.1: strings are joined only when adjacent, and the node is removed after that).
        self.last_atomic = false;
        if text.is_empty() {
            return Ok(());
        }
        self.flush()?;
        self.sink().characters(text);
        Ok(())
    }

    fn text_unescaped(&mut self, text: &str) -> R {
        if !self.marks {
            return self.text(text);
        }
        self.last_atomic = false;
        if text.is_empty() {
            return Ok(());
        }
        self.flush()?;
        self.sink().characters_unescaped(text);
        Ok(())
    }

    fn keeps_marks(&self) -> bool {
        self.marks
    }

    fn takes_document_content(&self) -> bool {
        self.final_result && self.pending.is_none() && self.inherits.is_empty()
    }

    fn comment(&mut self, text: &str) -> R {
        self.flush()?;
        self.sink().comment(text);
        self.last_atomic = false;
        Ok(())
    }

    fn processing_instruction(&mut self, target: &str, data: &str) -> R {
        self.flush()?;
        self.sink().processing_instruction(target, data);
        self.last_atomic = false;
        Ok(())
    }

    fn namespace(&mut self, prefix: &str, uri: &str) -> R {
        let top = self.scopes.is_empty();
        let Some(p) = self.pending.as_mut() else {
            return Err(misplaced(self.rules, top, &format!("the namespace node {prefix}")));
        };
        let code = |xslt| if self.rules == Rules::Xslt { xslt } else { "XQDY0102" };
        // A default namespace for an element in no namespace (section 5.7.1).
        if prefix.is_empty() && p.name.uri.is_empty() {
            return Err(XPathError::new(code("XTDE0440"), "an element in no namespace cannot have a default namespace"));
        }
        // The prefix of the element's name is not a namespace node of the content: namespace fixup gives the element
        // another prefix when this one takes it (section 5.7.3).
        let by_prefix = p.by_prefix.get_or_insert_with(|| p.namespaces.iter().rev().map(|d| (d.prefix.clone(), d.uri.clone())).collect());
        match by_prefix.get(prefix) {
            Some(u) if u != uri => return Err(XPathError::new(code("XTDE0430"), format!("two namespace nodes bind the prefix {prefix}"))),
            Some(_) => {}
            None => {
                by_prefix.insert(prefix.to_owned(), uri.to_owned());
                p.bytes += (HELD_BYTES + prefix.len() + uri.len()) as u64;
                p.added.push(NamespaceDecl { prefix: prefix.to_owned(), uri: uri.to_owned() });
            }
        }
        self.count()
    }

    fn no_inherit(&mut self) {
        if let Some(p) = self.pending.as_mut() {
            p.inherit = false;
        }
    }

    fn declared_only(&mut self) {
        if let Some(p) = self.pending.as_mut() {
            p.declared_only = true;
        }
    }

    fn copy(&mut self, node: &NodeRef, copy_namespaces: bool) -> R {
        self.last_atomic = false;
        match node.kind() {
            NodeKind::Attribute | NodeKind::Namespace => self.item(&Item::Node(node.clone())),
            _ => self.copy_into(node, copy_namespaces),
        }
    }

    fn item(&mut self, item: &Item) -> R {
        match item {
            Item::Atomic(a) => {
                self.flush()?;
                if self.last_atomic {
                    self.sink().characters(" ");
                }
                self.sink().characters(&a.canonical());
                self.last_atomic = true;
                Ok(())
            }
            Item::Node(n) => {
                self.last_atomic = false;
                match n.kind() {
                    NodeKind::Attribute => self.attribute(&OutName { prefix: n.prefix().to_owned(), uri: n.namespace_uri().to_owned(), local: n.local_name().to_owned() }, &n.string_value()),
                    NodeKind::Namespace => self.namespace(n.local_name(), &n.string_value()),
                    _ => self.copy_into(n, !matches!(self.rules, Rules::XQuery { preserve: false })),
                }
            }
            // An array stands for its members, flattened (section 5.7.1): taken apart from a list of our own, so
            // that no nesting of arrays is too deep.
            Item::Array(_) => {
                let mut pending = vec![item.clone()];
                while let Some(next) = pending.pop() {
                    match next {
                        Item::Array(a) => pending.extend(a.members().iter().rev().flat_map(|m| m.iter().rev().cloned())),
                        other => self.item(&other)?,
                    }
                }
                Ok(())
            }
            Item::Map(_) | Item::Function(_) if self.final_result && self.scopes.is_empty() && self.pending.is_none() => {
                Err(XPathError::new("SENR0001", "a function item cannot be serialized: it is in the principal result"))
            }
            Item::Map(_) | Item::Function(_) => Err(XPathError::new(if self.rules == Rules::Xslt { "XTDE0450" } else { "XQTY0105" }, "a function item cannot be part of a tree")),
        }
    }
}

/// The items a sequence constructor produces, a node built at the top level without a parent.
pub(crate) struct SequenceOut {
    pub(crate) items: Vec<Item>,
    tree: Option<TreeOut>,
    depth: usize,
    /// Whether its text keeps the mark of disabled output escaping (final output state, section 26.2).
    marks: bool,
    /// Out::copy_bases, for the node about to be written at the top level.
    bases: Option<CopyBases>,
    /// Where the bytes the items and their trees take are counted (KXLM0003).
    meter: Meter,
}

impl SequenceOut {
    /// The items of a sequence constructor, what they take counted on meter.
    pub(crate) fn new(meter: &Meter) -> Self {
        Self::marking(false, meter)
    }

    /// The items of a sequence constructor, its text keeping the mark of disabled output escaping when marks.
    pub(crate) fn marking(marks: bool, meter: &Meter) -> Self {
        Self { items: Vec::new(), tree: None, depth: 0, marks, bases: None, meter: meter.clone() }
    }

    /// Adds an item, counted.
    fn push(&mut self, item: Item) -> R {
        if self.meter.counts() {
            self.meter.charge(sequence_bytes(std::slice::from_ref(&item)))?;
        }
        self.items.push(item);
        Ok(())
    }

    /// A node of its own: one text, comment or processing instruction.
    fn lone(&mut self, write: impl FnOnce(&mut TreeOut) -> R) -> R {
        let mut tree = TreeOut { marks: self.marks, copy_bases: self.bases.take(), ..TreeOut::parentless(&self.meter) };
        write(&mut tree)?;
        let doc = tree.finish()?;
        if doc.node_count() > 0 {
            self.push(Item::Node(NodeRef::node(&doc, 0)))?;
        }
        Ok(())
    }
}

impl Out for SequenceOut {
    fn start_element(&mut self, name: &OutName, namespaces: &[NamespaceDecl]) -> R {
        if self.depth == 0 {
            self.tree = Some(TreeOut { marks: self.marks, copy_bases: self.bases.take(), ..TreeOut::parentless(&self.meter) });
        }
        self.depth += 1;
        self.tree.as_mut().map_or(Ok(()), |t| t.start_element(name, namespaces))
    }

    fn start_shared(&mut self, name: &OutName, namespaces: &Arc<[NamespaceDecl]>) -> R {
        if self.depth == 0 {
            self.tree = Some(TreeOut { marks: self.marks, copy_bases: self.bases.take(), ..TreeOut::parentless(&self.meter) });
        }
        self.depth += 1;
        self.tree.as_mut().map_or(Ok(()), |t| t.start_shared(name, namespaces))
    }

    fn attribute(&mut self, name: &OutName, value: &str) -> R {
        match self.tree.as_mut() {
            Some(t) => t.attribute(name, value),
            None => {
                self.push(Item::Node(TreeOut::parentless_attribute(name, value, &self.meter)?))?;
                Ok(())
            }
        }
    }

    fn end_element(&mut self) -> R {
        if let Some(t) = self.tree.as_mut() {
            t.end_element()?;
        }
        self.depth = self.depth.saturating_sub(1);
        if self.depth == 0
            && let Some(t) = self.tree.take()
        {
            let doc = t.finish()?;
            self.push(Item::Node(NodeRef::node(&doc, 0)))?;
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> R {
        match self.tree.as_mut() {
            Some(t) => t.text(text),
            // A raw sequence keeps a zero-length text node (section 11.4).
            None if text.is_empty() => self.lone(|t| {
                t.builder.zero_length_text();
                Ok(())
            }),
            None => self.lone(|t| t.text(text)),
        }
    }

    fn text_unescaped(&mut self, text: &str) -> R {
        match self.tree.as_mut() {
            Some(t) => t.text_unescaped(text),
            None if self.marks && !text.is_empty() => self.lone(|t| t.text_unescaped(text)),
            None => self.text(text),
        }
    }

    fn keeps_marks(&self) -> bool {
        self.marks
    }

    fn comment(&mut self, text: &str) -> R {
        match self.tree.as_mut() {
            Some(t) => t.comment(text),
            None => self.lone(|t| t.comment(text)),
        }
    }

    fn processing_instruction(&mut self, target: &str, data: &str) -> R {
        match self.tree.as_mut() {
            Some(t) => t.processing_instruction(target, data),
            None => self.lone(|t| t.processing_instruction(target, data)),
        }
    }

    fn namespace(&mut self, prefix: &str, uri: &str) -> R {
        match self.tree.as_mut() {
            Some(t) => t.namespace(prefix, uri),
            None => {
                self.push(Item::Node(TreeOut::parentless_namespace(prefix, uri, &self.meter)?))?;
                Ok(())
            }
        }
    }

    fn no_inherit(&mut self) {
        if let Some(t) = self.tree.as_mut() {
            t.no_inherit();
        }
    }

    fn declared_only(&mut self) {
        if let Some(t) = self.tree.as_mut() {
            t.declared_only();
        }
    }

    fn item(&mut self, item: &Item) -> R {
        match self.tree.as_mut() {
            Some(t) => t.item(item),
            None => {
                self.push(item.clone())?;
                Ok(())
            }
        }
    }

    fn copy(&mut self, node: &NodeRef, copy_namespaces: bool) -> R {
        if let Some(t) = self.tree.as_mut() {
            return t.copy(node, copy_namespaces);
        }
        match node.kind() {
            NodeKind::Attribute => {
                let name = OutName { prefix: node.prefix().to_owned(), uri: node.namespace_uri().to_owned(), local: node.local_name().to_owned() };
                self.push(Item::Node(TreeOut::parentless_attribute(&name, &node.string_value(), &self.meter)?))?;
                Ok(())
            }
            NodeKind::Namespace => {
                self.push(Item::Node(TreeOut::parentless_namespace(node.local_name(), &node.string_value(), &self.meter)?))?;
                Ok(())
            }
            NodeKind::Document => {
                let mut tree = TreeOut::document_copy(&node.doc, &self.meter);
                tree.copy_into(node, copy_namespaces)?;
                let doc = tree.finish()?;
                self.push(Item::Node(NodeRef::root(&doc)))?;
                Ok(())
            }
            _ => self.lone(|t| t.copy_into(node, copy_namespaces)),
        }
    }

    fn copy_bases(&mut self, of: &dyn Fn() -> Option<String>, instruction: &str) {
        if self.tree.is_none() {
            self.bases = Some((of().unwrap_or_default(), instruction.to_owned()));
        }
    }
}
