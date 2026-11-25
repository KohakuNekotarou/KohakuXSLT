//! The writer of the XML output method (Serialization 3.1 sections 4 and 5): Receiver events written as markup,
//! with the character expansion of section 4 (character maps, then the escaping XML requires: &, <, >, the
//! quotation mark in attributes, CR, NEL and LINE SEPARATOR, the control characters, and characters the encoding
//! cannot represent, as character references), CDATA sections, the document type declaration and indentation.
//!
//! A start tag is held until its attributes are complete (end_start_tag), and white space only text until the next
//! event shows whether indentation may replace it. Indentation is two spaces a level, at most MAX_INDENT_LEVELS
//! levels deep, so that the output stays proportional to the input.

use std::collections::HashMap;

use super::encoding::Encoding;
use super::params::{ExpandedName, Method, SerializationParams};
use crate::core::error::XPathError;
use crate::xml::{Name, NamespaceDecl, Receiver, XML_NAMESPACE};

/// The deepest indentation written; deeper levels are indented as much.
pub const MAX_INDENT_LEVELS: usize = 32;

const INDENT: &str = "  ";

/// What was written last, for indentation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    Nothing,
    StartTag,
    EndTag,
    Text,
    /// A comment or a processing instruction.
    Markup,
}

struct Open {
    qname: String,
    /// bindings.len() before its declarations.
    bindings: usize,
    /// Within xml:space="preserve".
    preserve: bool,
    /// Within an element of suppress-indentation.
    suppressed: bool,
    /// Its text is written as CDATA sections.
    cdata: bool,
    /// An element child has been seen.
    element_children: bool,
}

struct Pending {
    prefix: String,
    uri: String,
    local: String,
    declared: Vec<NamespaceDecl>,
    /// (prefix, uri, local, value)
    attributes: Vec<(String, String, String, String)>,
}

pub struct MarkupWriter<'a> {
    out: &'a mut String,
    encoding: Encoding,
    indent: bool,
    cdata: Vec<ExpandedName>,
    suppress: Vec<ExpandedName>,
    maps: HashMap<char, String>,
    /// (public identifier, system identifier), written before the first element.
    doctype: Option<(Option<String>, String)>,
    open: Vec<Open>,
    /// The namespace declarations written (prefix, uri), innermost last.
    bindings: Vec<(String, String)>,
    pending: Option<Pending>,
    /// "<name ..." written, its '>' not yet.
    tag_unclosed: bool,
    last: Last,
    /// White space only text, held.
    spaces: String,
    error: Option<XPathError>,
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// The non-whitespace control characters, which are always written as character references.
fn is_control(c: char) -> bool {
    matches!(c as u32, 0x1..=0x8 | 0xB | 0xC | 0xE..=0x1F | 0x7F..=0x9F)
}

fn push_reference(out: &mut String, c: char) {
    out.push_str(&format!("&#x{:X};", c as u32));
}

fn qname(prefix: &str, local: &str) -> String {
    if prefix.is_empty() { local.to_owned() } else { format!("{prefix}:{local}") }
}

fn listed(list: &[ExpandedName], uri: &str, local: &str) -> bool {
    list.iter().any(|n| n.uri == uri && n.local == local)
}

impl<'a> MarkupWriter<'a> {
    pub fn new(out: &'a mut String, params: &SerializationParams, encoding: Encoding, _method: Method) -> Self {
        Self {
            out,
            encoding,
            indent: params.indent,
            cdata: params.cdata_section_elements.clone(),
            suppress: params.suppress_indentation.clone(),
            maps: params.use_character_maps.iter().cloned().collect(),
            doctype: params.doctype_system.clone().map(|system| (params.doctype_public.clone(), system)),
            open: Vec::new(),
            bindings: Vec::new(),
            pending: None,
            tag_unclosed: false,
            last: Last::Nothing,
            spaces: String::new(),
            error: None,
        }
    }

    /// The first error met while writing.
    pub fn finish(self) -> Result<(), XPathError> {
        match self.error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn fail(&mut self, e: XPathError) {
        if self.error.is_none() {
            self.error = Some(e);
        }
    }

    /// SERE0008 unless the encoding represents every character of text (a name, a comment ...).
    fn check_representable(&mut self, text: &str, what: &str) {
        if let Some(c) = text.chars().find(|&c| !self.encoding.represents(c)) {
            self.fail(XPathError::new("SERE0008", format!("U+{:04X} in {what} cannot be represented in the encoding, and a character reference is not allowed there", c as u32)));
        }
    }

    /// Whether white space may be added in the content of the innermost open element (or outside any element).
    fn may_indent(&self) -> bool {
        self.indent && self.open.last().is_none_or(|o| !o.preserve && !o.suppressed)
    }

    fn newline(&mut self, level: usize) {
        self.out.push('\n');
        for _ in 0..level.min(MAX_INDENT_LEVELS) {
            self.out.push_str(INDENT);
        }
    }

    fn close_tag(&mut self) {
        if self.tag_unclosed {
            self.out.push('>');
            self.tag_unclosed = false;
        }
    }

    /// Before a start tag (element), a comment or a processing instruction: the held white space replaced by
    /// indentation where whitespace may be added (in an element with element children, or outside any element),
    /// else written as it was.
    fn before_child(&mut self, element: bool) {
        self.close_tag();
        let among_elements = match self.open.last_mut() {
            Some(parent) => {
                parent.element_children |= element;
                parent.element_children
            }
            None => true,
        };
        let spaces = std::mem::take(&mut self.spaces);
        if self.may_indent() && among_elements {
            if self.last != Last::Nothing && self.last != Last::Text {
                self.newline(self.open.len());
            }
        } else {
            self.out.push_str(&spaces);
        }
    }

    /// The characters of a text node or an attribute value, mapped by the character maps, else escaped.
    fn write_escaped(&mut self, text: &str, attribute: bool) {
        for c in text.chars() {
            if let Some(replacement) = self.maps.get(&c).cloned() {
                if let Some(bad) = replacement.chars().find(|&r| !self.encoding.represents(r)) {
                    self.fail(XPathError::new("SERE0008", format!("the character map writes U+{:04X}, which the encoding cannot represent", bad as u32)));
                }
                self.out.push_str(&replacement);
                continue;
            }
            match c {
                '&' => self.out.push_str("&amp;"),
                '<' => self.out.push_str("&lt;"),
                '>' if !attribute => self.out.push_str("&gt;"),
                '"' if attribute => self.out.push_str("&quot;"),
                '\t' | '\n' if attribute => push_reference(self.out, c),
                '\r' | '\u{85}' | '\u{2028}' => push_reference(self.out, c),
                c if is_control(c) || !self.encoding.represents(c) => push_reference(self.out, c),
                c => self.out.push(c),
            }
        }
    }

    /// text as CDATA sections: "]]>" split between two sections, and what a CDATA section cannot hold - characters
    /// the encoding cannot represent, CR, NEL, LINE SEPARATOR and the control characters - written as character
    /// references between sections.
    fn write_cdata(&mut self, text: &str) {
        let encoding = self.encoding;
        let outside = |c: char| !encoding.represents(c) || matches!(c, '\r' | '\u{85}' | '\u{2028}') || is_control(c);
        let mut run = String::new();
        let flush = |out: &mut String, run: &mut String| {
            if !run.is_empty() {
                out.push_str("<![CDATA[");
                out.push_str(&run.replace("]]>", "]]]]><![CDATA[>"));
                out.push_str("]]>");
                run.clear();
            }
        };
        for c in text.chars() {
            if outside(c) {
                flush(self.out, &mut run);
                push_reference(self.out, c);
            } else {
                run.push(c);
            }
        }
        flush(self.out, &mut run);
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
        self.write_escaped(uri, true);
        self.out.push('"');
    }

    fn write_doctype(&mut self, name: &str) {
        let Some((public, system)) = self.doctype.take() else {
            return;
        };
        let quoted = |s: &str| if s.contains('"') { format!("'{s}'") } else { format!("\"{s}\"") };
        self.check_representable(&system, "the system identifier");
        self.out.push_str("<!DOCTYPE ");
        self.out.push_str(name);
        match public {
            Some(p) => {
                self.out.push_str(" PUBLIC ");
                self.out.push_str(&quoted(&p));
                self.out.push(' ');
            }
            None => self.out.push_str(" SYSTEM "),
        }
        self.out.push_str(&quoted(&system));
        self.out.push('>');
    }

    /// The held start tag written (its '>' left for its content or its end).
    fn write_start_tag(&mut self, tag: Pending) {
        let q = qname(&tag.prefix, &tag.local);
        self.check_representable(&q, "an element name");
        if self.open.is_empty() {
            self.write_doctype(&q);
        }
        let (parent_preserve, parent_suppressed) = self.open.last().map_or((false, false), |o| (o.preserve, o.suppressed));
        let mut preserve = parent_preserve;
        for (_, uri, local, value) in &tag.attributes {
            if uri == XML_NAMESPACE && local == "space" {
                preserve = value.trim() == "preserve";
            }
        }
        self.out.push('<');
        self.out.push_str(&q);
        let mark = self.bindings.len();
        for d in &tag.declared {
            if d.prefix != "xml" && !self.bound_to(&d.prefix, &d.uri) {
                self.declare(&d.prefix, &d.uri);
            }
        }
        if !self.bound_to(&tag.prefix, &tag.uri) {
            self.declare(&tag.prefix, &tag.uri);
        }
        for (prefix, uri, local, value) in &tag.attributes {
            if !prefix.is_empty() && !self.bound_to(prefix, uri) {
                self.declare(prefix, uri);
            }
            let name = qname(prefix, local);
            self.check_representable(&name, "an attribute name");
            self.out.push(' ');
            self.out.push_str(&name);
            self.out.push_str("=\"");
            self.write_escaped(value, true);
            self.out.push('"');
        }
        self.open.push(Open {
            qname: q,
            bindings: mark,
            preserve,
            suppressed: parent_suppressed || listed(&self.suppress, &tag.uri, &tag.local),
            cdata: listed(&self.cdata, &tag.uri, &tag.local),
            element_children: false,
        });
        self.tag_unclosed = true;
        self.last = Last::StartTag;
    }
}

impl Receiver for MarkupWriter<'_> {
    fn start_document(&mut self, _base_uri: &str) {}

    fn end_document(&mut self) {
        self.close_tag();
        if !self.may_indent() {
            let spaces = std::mem::take(&mut self.spaces);
            self.out.push_str(&spaces);
        }
    }

    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        self.before_child(true);
        self.pending = Some(Pending { prefix: name.prefix.to_owned(), uri: name.uri.to_owned(), local: name.local.to_owned(), declared: declared_here.to_vec(), attributes: Vec::new() });
    }

    fn attribute(&mut self, name: Name<'_>, value: &str, _flags: u8) {
        if let Some(tag) = &mut self.pending {
            tag.attributes.push((name.prefix.to_owned(), name.uri.to_owned(), name.local.to_owned(), value.to_owned()));
        }
    }

    fn end_start_tag(&mut self) {
        if let Some(tag) = self.pending.take() {
            self.write_start_tag(tag);
        }
    }

    fn end_element(&mut self) {
        if let Some(tag) = self.pending.take() {
            self.write_start_tag(tag);
        }
        let may = self.may_indent();
        let Some(element) = self.open.pop() else {
            return;
        };
        let spaces = std::mem::take(&mut self.spaces);
        if self.tag_unclosed && spaces.is_empty() {
            self.out.push_str("/>");
            self.tag_unclosed = false;
        } else {
            self.close_tag();
            let replace = may && element.element_children;
            if !replace {
                self.out.push_str(&spaces);
            } else if self.last == Last::EndTag || self.last == Last::Markup || !spaces.is_empty() {
                self.newline(self.open.len());
            }
            self.out.push_str("</");
            self.out.push_str(&element.qname);
            self.out.push('>');
        }
        self.bindings.truncate(element.bindings);
        self.last = Last::EndTag;
    }

    fn characters(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.open.last().is_some_and(|o| o.cdata) {
            self.close_tag();
            let spaces = std::mem::take(&mut self.spaces);
            self.out.push_str(&spaces);
            self.write_cdata(text);
            self.last = Last::Text;
            return;
        }
        if text.chars().all(is_xml_space) && self.may_indent() {
            self.spaces.push_str(text);
            return;
        }
        self.close_tag();
        let spaces = std::mem::take(&mut self.spaces);
        self.out.push_str(&spaces);
        self.write_escaped(text, false);
        self.last = Last::Text;
    }

    fn comment(&mut self, text: &str) {
        self.before_child(false);
        self.check_representable(text, "a comment");
        self.out.push_str("<!--");
        self.out.push_str(text);
        self.out.push_str("-->");
        self.last = Last::Markup;
    }

    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.before_child(false);
        self.check_representable(target, "a processing instruction");
        self.check_representable(data, "a processing instruction");
        self.out.push_str("<?");
        self.out.push_str(target);
        if !data.is_empty() {
            self.out.push(' ');
            self.out.push_str(data);
        }
        self.out.push_str("?>");
        self.last = Last::Markup;
    }
}
