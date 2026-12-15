//! A schema's elements as owned values: what reading, including and expanding change before the schema is translated.
//! Only elements and text are kept (comments and processing instructions say nothing to a schema); each element keeps
//! the namespaces in scope on it, its base URI, and where it was written (the file's number and the line).

use std::sync::Arc;

use crate::core::error::XPathError;
use crate::core::uri::resolve_reference;
use crate::tree::{Document, NodeKind};

pub(crate) const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";

/// How deep a schema's elements may nest: deeper is an error, not a stack overflow.
pub(crate) const MAX_DEPTH: u32 = 200;

#[derive(Clone, Debug)]
pub(crate) struct Attr {
    pub uri: String,
    pub local: String,
    pub prefix: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub(crate) enum Kid {
    El(El),
    Text(String),
}

#[derive(Clone, Debug)]
pub(crate) struct El {
    pub uri: String,
    pub local: String,
    pub prefix: String,
    pub attrs: Vec<Attr>,
    /// The namespaces in scope (prefix, URI), the default namespace as prefix "", without the xml prefix.
    pub ns: Vec<(String, String)>,
    pub kids: Vec<Kid>,
    /// The number of the file it was read from (Files) and the line its start tag begins in (0: not known).
    pub file: u32,
    pub line: u32,
    /// Its base URI.
    pub base: Arc<str>,
}

impl El {
    pub fn is(&self, uri: &str, local: &str) -> bool {
        self.uri == uri && self.local == local
    }

    /// The value of the attribute with no namespace named local.
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.uri.is_empty() && a.local == local).map(|a| a.value.as_str())
    }

    pub fn attr_ns(&self, uri: &str, local: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.uri == uri && a.local == local).map(|a| a.value.as_str())
    }

    pub fn set_attr(&mut self, local: &str, value: String) {
        match self.attrs.iter_mut().find(|a| a.uri.is_empty() && a.local == local) {
            Some(a) => a.value = value,
            None => self.attrs.push(Attr { uri: String::new(), local: local.to_owned(), prefix: String::new(), value }),
        }
    }

    /// The child elements.
    pub fn elements(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| if let Kid::El(e) = k { Some(e) } else { None })
    }

    /// The child elements in namespace uri named local.
    pub fn children<'a>(&'a self, uri: &'a str, local: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.elements().filter(move |e| e.is(uri, local))
    }

    /// The element's string value: its text and its descendants' text.
    pub fn string_value(&self) -> String {
        let mut out = String::new();
        let mut stack: Vec<&Kid> = self.kids.iter().rev().collect();
        while let Some(k) = stack.pop() {
            match k {
                Kid::Text(t) => out.push_str(t),
                Kid::El(e) => stack.extend(e.kids.iter().rev()),
            }
        }
        out
    }

    /// The element's name as written: prefix:local or local.
    pub fn qname(&self) -> String {
        if self.prefix.is_empty() { self.local.clone() } else { format!("{}:{}", self.prefix, self.local) }
    }
}

/// The element at index of doc (and what it holds) as an owned value: file is its file's number, inherited the
/// namespaces in scope on its parent, parent_base its parent's base URI. Elements nested more than MAX_DEPTH deep are
/// an error (code KXSC0001, at the file's URI).
pub(crate) fn element_of(doc: &Document, index: u32, file: u32, inherited: &[(String, String)], parent_base: &str) -> Result<El, XPathError> {
    if doc.depth_of(index) > MAX_DEPTH {
        return Err(XPathError::new("KXSC0001", format!("{}: the schema's elements nest more than {MAX_DEPTH} deep", doc.base_uri())));
    }
    let names = doc.names();
    let name = doc.name_of(index);
    let mut ns: Vec<(String, String)> = inherited.to_vec();
    let first = doc.first_namespace_of(index);
    for n in first..first + doc.namespace_count_of(index) {
        let binding = doc.namespace_declaration(n);
        let (prefix, uri) = (names.prefix(binding.prefix).to_owned(), names.uri_text(binding.uri).to_owned());
        ns.retain(|(p, _)| *p != prefix);
        if !uri.is_empty() {
            ns.push((prefix, uri));
        }
    }
    let mut attrs = Vec::new();
    let first = doc.first_attribute_of(index);
    for a in first..first + doc.attribute_count_of(index) {
        let an = doc.attribute_name(a);
        attrs.push(Attr { uri: names.uri(an.fp).to_owned(), local: names.local(an.fp).to_owned(), prefix: names.prefix(an.prefix).to_owned(), value: doc.attribute_value(a).to_owned() });
    }
    let base: Arc<str> = match attrs.iter().find(|a| a.uri == XML_NAMESPACE && a.local == "base") {
        Some(a) => Arc::from(resolve_reference(&a.value, parent_base).unwrap_or_else(|| a.value.clone()).as_str()),
        None => Arc::from(parent_base),
    };
    let mut kids = Vec::new();
    let mut c = doc.first_child_of(index);
    while c != Document::NONE {
        match doc.kind_of(c) {
            NodeKind::Element => kids.push(Kid::El(element_of(doc, c, file, &ns, &base)?)),
            NodeKind::Text => match kids.last_mut() {
                Some(Kid::Text(t)) => t.push_str(doc.text_of(c)),
                _ => kids.push(Kid::Text(doc.text_of(c).to_owned())),
            },
            _ => {}
        }
        c = doc.next_sibling_of(c);
    }
    Ok(El { uri: names.uri(name.fp).to_owned(), local: names.local(name.fp).to_owned(), prefix: names.prefix(name.prefix).to_owned(), attrs, ns, kids, file, line: doc.line_of(index), base })
}

/// The outermost element of doc as an owned value.
pub(crate) fn document_element(doc: &Document, file: u32) -> Result<Option<El>, XPathError> {
    let mut c = doc.first_child_of(0);
    while c != Document::NONE {
        if doc.kind_of(c) == NodeKind::Element {
            return element_of(doc, c, file, &[], doc.base_uri()).map(Some);
        }
        c = doc.next_sibling_of(c);
    }
    Ok(None)
}
