//! Receiver events written as UTF-8 XML, and nodes of a Document delivered as events.

use crate::tree::{Document, NodeKind, NodeRef, in_scope_bindings};
use crate::xml::{Name, NamespaceDecl, Receiver, XML_NAMESPACE};

#[derive(Clone, Debug, Default)]
pub struct SerializeOptions {
    pub omit_xml_declaration: bool,
}

fn escape_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#xD;"),
            _ => out.push(c),
        }
    }
}

fn escape_attribute(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            _ => out.push(c),
        }
    }
}

/// Writes Receiver events as UTF-8 XML. A start tag stays open until content or the end comes, so an element with no
/// content is written as <a/>. Namespace fixup: a prefix an element or attribute uses without a declaration in scope
/// gets one on that element.
pub struct XmlSerializer<'a> {
    out: &'a mut String,
    options: SerializeOptions,
    /// The XML declaration has been dealt with.
    started: bool,
    /// "<name ..." written, its '>' not yet.
    tag_open: bool,
    /// The qualified names of the open elements.
    open: Vec<String>,
    /// The declarations written (prefix, uri), innermost last.
    bindings: Vec<(String, String)>,
    /// bindings.len() at each open element.
    scopes: Vec<usize>,
}

impl<'a> XmlSerializer<'a> {
    pub fn new(out: &'a mut String, options: &SerializeOptions) -> Self {
        Self { out, options: options.clone(), started: false, tag_open: false, open: Vec::new(), bindings: Vec::new(), scopes: Vec::new() }
    }

    fn begin(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        if !self.options.omit_xml_declaration {
            self.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        }
    }

    fn close_tag(&mut self) {
        if self.tag_open {
            self.out.push('>');
            self.tag_open = false;
        }
    }

    fn bound_to(&self, prefix: &str, uri: &str) -> bool {
        if let Some((_, u)) = self.bindings.iter().rev().find(|(p, _)| p == prefix) {
            return u == uri;
        }
        if prefix == "xml" {
            return uri == XML_NAMESPACE;
        }
        prefix.is_empty() && uri.is_empty() // nothing declared: the default namespace is "none"
    }

    fn declare(&mut self, prefix: &str, uri: &str) {
        self.bindings.push((prefix.to_owned(), uri.to_owned()));
        if prefix.is_empty() {
            self.out.push_str(" xmlns=\"");
        } else {
            self.out.push_str(" xmlns:");
            self.out.push_str(prefix);
            self.out.push_str("=\"");
        }
        escape_attribute(self.out, uri);
        self.out.push('"');
    }
}

fn qname(name: &Name<'_>) -> String {
    if name.prefix.is_empty() { name.local.to_owned() } else { format!("{}:{}", name.prefix, name.local) }
}

impl Receiver for XmlSerializer<'_> {
    fn start_document(&mut self, _base_uri: &str) {
        self.begin();
    }

    fn end_document(&mut self) {
        self.close_tag();
    }

    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        self.begin();
        self.close_tag();
        let q = qname(&name);
        self.out.push('<');
        self.out.push_str(&q);
        self.tag_open = true;
        self.scopes.push(self.bindings.len());
        self.open.push(q);
        for d in declared_here {
            if d.prefix != "xml" && !self.bound_to(&d.prefix, &d.uri) {
                self.declare(&d.prefix, &d.uri);
            }
        }
        if !self.bound_to(name.prefix, name.uri) {
            self.declare(name.prefix, name.uri);
        }
    }

    fn attribute(&mut self, name: Name<'_>, value: &str, _flags: u8) {
        if !name.prefix.is_empty() && !self.bound_to(name.prefix, name.uri) {
            self.declare(name.prefix, name.uri);
        }
        self.out.push(' ');
        self.out.push_str(&qname(&name));
        self.out.push_str("=\"");
        escape_attribute(self.out, value);
        self.out.push('"');
    }

    fn end_start_tag(&mut self) {}

    fn end_element(&mut self) {
        let q = self.open.pop().unwrap_or_default();
        if self.tag_open {
            self.out.push_str("/>");
            self.tag_open = false;
        } else {
            self.out.push_str("</");
            self.out.push_str(&q);
            self.out.push('>');
        }
        let scope = self.scopes.pop().unwrap_or(0);
        self.bindings.truncate(scope);
    }

    fn characters(&mut self, text: &str) {
        self.begin();
        self.close_tag();
        escape_text(self.out, text);
    }

    fn comment(&mut self, text: &str) {
        self.begin();
        self.close_tag();
        self.out.push_str("<!--");
        self.out.push_str(text);
        self.out.push_str("-->");
    }

    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.begin();
        self.close_tag();
        self.out.push_str("<?");
        self.out.push_str(target);
        if !data.is_empty() {
            self.out.push(' ');
            self.out.push_str(data);
        }
        self.out.push_str("?>");
    }
}

/// The subtree at `root` (a document or an element) as events, in document order, closing elements as the depth
/// comes back up; never recursive. An element delivered as the root carries the namespaces it has in scope.
pub fn emit_subtree(doc: &Document, root: u32, out: &mut dyn Receiver) {
    let names = doc.names();
    let mut open: Vec<u32> = Vec::new();
    let root_depth = doc.depth_of(root);
    let mut j = root;
    while (j as usize) < doc.node_count() && (j == root || doc.depth_of(j) > root_depth) {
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
                let a0 = doc.first_attribute_of(j);
                for a in a0..a0 + doc.attribute_count_of(j) {
                    let an = doc.attribute_name(a);
                    out.attribute(Name { prefix: names.prefix(an.prefix), uri: names.uri(an.fp), local: names.local(an.fp) }, doc.attribute_value(a), doc.attribute_flags(a));
                }
                out.end_start_tag();
                open.push(j);
            }
            NodeKind::Text => out.characters(doc.text_of(j)),
            NodeKind::Comment => out.comment(doc.text_of(j)),
            NodeKind::ProcessingInstruction => out.processing_instruction(names.local(doc.name_of(j).fp), doc.text_of(j)),
            _ => {} // the document node itself writes nothing
        }
        j += 1;
    }
    while open.pop().is_some() {
        out.end_element();
    }
}

/// A node serialized: a document, an element and its subtree, or a text, comment or processing instruction (an
/// attribute or namespace node: its value).
pub fn serialize_node(node: &NodeRef, options: &SerializeOptions) -> String {
    let mut out = String::new();
    let mut serializer = XmlSerializer::new(&mut out, options);
    let doc = &node.doc;
    match node.kind() {
        NodeKind::Document => {
            serializer.start_document(doc.base_uri());
            emit_subtree(doc, 0, &mut serializer);
            serializer.end_document();
        }
        NodeKind::Element => {
            emit_subtree(doc, node.index, &mut serializer);
            serializer.end_document();
        }
        NodeKind::Text => serializer.characters(doc.text_of(node.index)),
        NodeKind::Comment => serializer.comment(doc.text_of(node.index)),
        NodeKind::ProcessingInstruction => serializer.processing_instruction(doc.names().local(doc.name_of(node.index).fp), doc.text_of(node.index)),
        _ => serializer.characters(&node.string_value()),
    }
    out
}
