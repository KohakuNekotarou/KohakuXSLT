//! The writer of the markup output methods - xml, xhtml and html (Serialization 3.1 sections 4 to 7): Receiver
//! events written as markup, with the character expansion of section 4 (character maps, then the escaping the
//! method requires, and characters the encoding cannot represent as character references), CDATA sections, the
//! document type declaration, indentation, and the HTML rules of the html and xhtml methods (void elements, the raw
//! text of script and style, boolean attributes, URI escaping, the meta element of head, prefix normalization).
//!
//! A start tag is held until its attributes are complete (end_start_tag), and white space only text until the next
//! event shows whether indentation may replace it. Indentation is two spaces a level, at most MAX_INDENT_LEVELS
//! levels deep, so that the output stays proportional to the input.

use std::collections::HashMap;

use super::Written;
use super::chars::{Piece, expand};
use super::encoding::Encoding;
use super::html::{self, MATHML_NAMESPACE, SVG_NAMESPACE, XHTML_NAMESPACE};
use super::params::{ExpandedName, Method, SerializationParams};
use crate::core::error::XPathError;
use crate::core::meter::Meter;
use crate::core::uri::escape_html_uri;
use crate::core::xmlchars::{self, XmlVersion};
use crate::unicode::{Form, is_composing, normalize};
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
    /// Its local name in lower case.
    lower: String,
    /// bindings.len() before its declarations.
    bindings: usize,
    /// Within xml:space="preserve".
    preserve: bool,
    /// No white space is added in its content (suppress-indentation, a formatted or an inline HTML element).
    suppressed: bool,
    /// Its text is written as CDATA sections.
    cdata: bool,
    /// An element child has been seen.
    element_children: bool,
    /// Serialized as an HTML element (by the html or xhtml method).
    html_element: bool,
    inline: bool,
    /// html: written without an end tag; xhtml: written as <x /> when it has no children.
    void: bool,
    /// html: within script or style, whose text is not escaped.
    raw: bool,
    /// The prefix its name is written with.
    prefix: String,
}

struct Pending {
    prefix: String,
    uri: String,
    local: String,
    declared: Vec<NamespaceDecl>,
    /// (prefix, uri, local, value)
    attributes: Vec<(String, String, String, String)>,
}

pub struct MarkupWriter {
    out: String,
    method: Method,
    /// The requested HTML version (html), or html-version (xhtml), is 5.0 or more.
    version5: bool,
    /// The requested HTML version (html).
    html_version: f64,
    encoding: Encoding,
    indent: bool,
    cdata: Vec<ExpandedName>,
    suppress: Vec<ExpandedName>,
    maps: HashMap<char, String>,
    /// The normalization form of the characters of text and attribute nodes (normalization-form).
    normalization: Option<Form>,
    /// normalization-form fully-normalized: SERE0012 for a text or attribute value that starts with a composing
    /// character.
    fully_normalized: bool,
    doctype_public: Option<String>,
    doctype_system: Option<String>,
    /// The first element has been met (the document type declaration is decided).
    doctype_done: bool,
    /// Text other than white space has been written outside any element.
    top_text: bool,
    escape_uri: bool,
    /// The version of XML the xml and xhtml methods write (None for html): SERE0006 for a character it does not
    /// permit (section 5.1.1).
    xml_version: Option<XmlVersion>,
    /// undeclare-prefixes: a prefix undeclared in the tree is undeclared in the output (XML 1.1 only); else it is
    /// left declared.
    undeclare: bool,
    /// The content of the meta element added to head; None when none is added.
    content_type: Option<String>,
    open: Vec<Open>,
    /// The namespace declarations written (prefix, uri), innermost last.
    bindings: Vec<(String, String)>,
    pending: Option<Pending>,
    /// "<name ..." written, its '>' not yet.
    tag_unclosed: bool,
    last: Last,
    /// The last tag written was an inline element's.
    last_inline: bool,
    /// White space only text, held.
    spaces: String,
    /// Elements being left out (the meta element the added one replaces), counted.
    skip: usize,
    error: Option<XPathError>,
    /// What has been written, counted as it grows (metered).
    written: Written,
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// The non-whitespace control characters, which are always written as character references.
fn is_control(c: char) -> bool {
    matches!(c as u32, 0x1..=0x8 | 0xB | 0xC | 0xE..=0x1F | 0x7F..=0x9F)
}

fn qname(prefix: &str, local: &str) -> String {
    if prefix.is_empty() { local.to_owned() } else { format!("{prefix}:{local}") }
}

impl MarkupWriter {
    /// A writer that writes after out (an XML declaration, say).
    pub fn new(out: String, params: &SerializationParams, encoding: Encoding, method: Method) -> Self {
        let html_version = params.requested_html_version();
        let version5 = match method {
            Method::Html => html_version >= 5.0,
            _ => params.html_version.is_some_and(|v| v >= 5.0),
        };
        let content_type = (params.include_content_type && matches!(method, Method::Html | Method::Xhtml))
            .then(|| format!("{}; charset={}", params.media_type.as_deref().unwrap_or("text/html"), params.encoding.to_ascii_uppercase()));
        Self {
            out,
            method,
            version5,
            html_version,
            encoding,
            indent: params.indent,
            cdata: params.cdata_section_elements.clone(),
            suppress: params.suppress_indentation.clone(),
            maps: params.use_character_maps.iter().cloned().collect(),
            normalization: params.normalization(),
            fully_normalized: params.fully_normalized(),
            doctype_public: params.doctype_public.clone(),
            doctype_system: params.doctype_system.clone(),
            doctype_done: false,
            top_text: false,
            escape_uri: params.escape_uri_attributes,
            xml_version: match method {
                Method::Html => None,
                _ if params.version == "1.1" => Some(XmlVersion::V1_1),
                _ => Some(XmlVersion::V1_0),
            },
            undeclare: params.undeclare_prefixes,
            content_type,
            open: Vec::new(),
            bindings: Vec::new(),
            pending: None,
            tag_unclosed: false,
            last: Last::Nothing,
            last_inline: false,
            spaces: String::new(),
            skip: 0,
            error: None,
            written: Written::new(&Meter::none()),
        }
    }

    /// The same writer, what it writes counted on meter as it is written (KXLM0003).
    pub fn metered(mut self, meter: &Meter) -> Self {
        self.written = Written::new(meter);
        self
    }

    /// Counts what has been written since the last count. False once writing has failed - the output is of no use
    /// then, and nothing more is written.
    fn going(&mut self) -> bool {
        if self.error.is_none()
            && let Err(e) = self.written.count(&self.out)
        {
            self.error = Some(e);
        }
        self.error.is_none()
    }

    /// The first error met while writing.
    pub fn finish(mut self) -> Result<String, XPathError> {
        self.going();
        match self.error {
            Some(e) => Err(e),
            None => Ok(self.out),
        }
    }

    /// What has been written, whether or not writing has failed.
    pub(crate) fn into_text(self) -> String {
        self.out
    }

    /// The error writing has failed with, should it have.
    pub(crate) fn failed(&self) -> Result<(), XPathError> {
        self.error.clone().map_or(Ok(()), Err)
    }

    /// How much has been written since the last take.
    pub(crate) fn written_len(&self) -> usize {
        self.out.len()
    }

    /// What has been written since the last take, taken out (for a writer that is not metered); the error once
    /// writing has failed.
    pub(crate) fn take_written(&mut self) -> Result<String, XPathError> {
        self.failed()?;
        Ok(std::mem::take(&mut self.out))
    }

    fn fail(&mut self, e: XPathError) {
        if self.error.is_none() {
            self.error = Some(e);
        }
    }

    fn html_like(&self) -> bool {
        matches!(self.method, Method::Html | Method::Xhtml)
    }

    /// SERE0008 unless the encoding represents every character of text (a name, a comment ...).
    fn check_representable(&mut self, text: &str, what: &str) {
        if let Some(c) = text.chars().find(|&c| !self.encoding.represents(c)) {
            self.fail(XPathError::new("SERE0008", format!("U+{:04X} in {what} cannot be represented in the encoding, and a character reference is not allowed there", c as u32)));
        }
    }

    /// SERE0006 unless the version of XML written permits every character of text: where a character reference can
    /// stand for one (references), the characters the version has; in a comment or a processing instruction, not
    /// those XML 1.1 only takes as character references either.
    fn check_permitted(&mut self, text: &str, references: bool) {
        let Some(version) = self.xml_version else { return };
        let refused = |c: char| !version.permits(c) || (!references && version == XmlVersion::V1_1 && xmlchars::is_restricted_char11(c));
        if let Some(c) = text.chars().find(|&c| refused(c)) {
            let version = if version == XmlVersion::V1_1 { "1.1" } else { "1.0" };
            self.fail(XPathError::new("SERE0006", format!("U+{:04X} cannot be written in XML {version}{}", c as u32, if references { "" } else { " outside text and attribute values" })));
        }
    }

    /// c as a character reference: decimal for html (section 7.4.2), hexadecimal otherwise.
    fn push_reference(&mut self, c: char) {
        if self.method == Method::Html {
            self.out.push_str(&format!("&#{};", c as u32));
        } else {
            self.out.push_str(&format!("&#x{:X};", c as u32));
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

    /// Before a start tag, a comment or a processing instruction: the held white space replaced by indentation
    /// where white space may be added (in an element with element children, or outside any element; for html and
    /// xhtml not next to an inline element), else written as it was.
    fn before_child(&mut self, element: bool, inline: bool) {
        self.close_tag();
        let among_elements = match self.open.last_mut() {
            Some(parent) => {
                parent.element_children |= element;
                parent.element_children
            }
            None => true,
        };
        let spaces = std::mem::take(&mut self.spaces);
        let next_to_inline = self.html_like() && (self.last_inline || inline);
        if self.may_indent() && among_elements && !next_to_inline {
            if self.last != Last::Nothing && self.last != Last::Text {
                self.newline(self.open.len());
            }
        } else {
            self.out.push_str(&spaces);
        }
    }

    /// SERE0012 when normalization-form is fully-normalized and pieces (a text or an attribute value) start with a
    /// composing character - one the character map wrote is not looked at (section 5.1.9's note).
    fn check_start(&mut self, pieces: &[Piece<'_>]) {
        if self.fully_normalized
            && let Some(Piece::Text(text)) = pieces.first()
            && let Some(c) = text.chars().next().filter(|&c| is_composing(c))
        {
            self.fail(XPathError::new("SERE0012", format!("the text starts with the composing character U+{:04X}, which fully-normalized output does not allow", c as u32)));
        }
    }

    /// What the character map writes for a character: SERE0008 for what the encoding cannot represent.
    fn write_mapped(&mut self, replacement: &str) {
        if let Some(bad) = replacement.chars().find(|&r| !self.encoding.represents(r)) {
            self.fail(XPathError::new("SERE0008", format!("the character map writes U+{:04X}, which the encoding cannot represent", bad as u32)));
        }
        self.out.push_str(replacement);
        // A character map makes much of little: counted at each character it replaces.
        self.going();
    }

    /// The characters of a text node or an attribute value - with mapped, the character maps applied and the other
    /// characters normalized (section 4, rules c and d) - escaped as the method requires. Without mapped (a
    /// namespace URI, an escaped URI), the characters only escaped.
    fn write_escaped(&mut self, text: &str, attribute: bool, mapped: bool) {
        if !mapped || (self.maps.is_empty() && self.normalization.is_none()) {
            self.escape(text, attribute);
            return;
        }
        let maps = std::mem::take(&mut self.maps);
        let pieces = expand(text, &maps, true, self.normalization);
        self.check_start(&pieces);
        for piece in &pieces {
            if self.error.is_some() {
                break;
            }
            match piece {
                Piece::Mapped(replacement) => self.write_mapped(replacement),
                Piece::Text(run) => self.escape(run, attribute),
            }
        }
        self.maps = maps;
    }

    /// text escaped as the method requires (section 4, rule e).
    fn escape(&mut self, text: &str, attribute: bool) {
        self.check_permitted(text, true);
        let html = self.method == Method::Html;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if html && self.html_version < 5.0 && is_control(c) {
                self.fail(XPathError::new("SERE0014", format!("U+{:04X} is not allowed in HTML before HTML5", c as u32)));
            }
            match c {
                '&' if html && attribute && chars.peek() == Some(&'{') => self.out.push('&'),
                '&' => self.out.push_str("&amp;"),
                '<' if html && attribute => self.out.push('<'),
                '<' => self.out.push_str("&lt;"),
                '>' => self.out.push_str("&gt;"),
                '"' if attribute => self.out.push_str("&#34;"),
                '\t' | '\n' if attribute => self.push_reference(c),
                '\r' | '\u{85}' | '\u{2028}' => self.push_reference(c),
                c if is_control(c) || !self.encoding.represents(c) => self.push_reference(c),
                c => self.out.push(c),
            }
        }
    }

    /// The text of html's script and style: not escaped (character maps applied); SERE0008 for what the encoding
    /// cannot represent.
    fn write_raw(&mut self, text: &str) {
        let maps = std::mem::take(&mut self.maps);
        let pieces = expand(text, &maps, true, self.normalization);
        self.check_start(&pieces);
        for piece in &pieces {
            if self.error.is_some() {
                break;
            }
            match piece {
                Piece::Mapped(replacement) => self.write_mapped(replacement),
                Piece::Text(run) => {
                    if let Some(bad) = run.chars().find(|&r| !self.encoding.represents(r)) {
                        self.fail(XPathError::new("SERE0008", format!("U+{:04X} in a script or style element cannot be represented in the encoding", bad as u32)));
                    }
                    self.out.push_str(run);
                }
            }
        }
        self.maps = maps;
    }

    /// text as CDATA sections: "]]>" split between two sections, and what a CDATA section cannot hold - characters
    /// the encoding cannot represent, CR, NEL, LINE SEPARATOR and the control characters - written as character
    /// references between sections.
    fn write_cdata(&mut self, text: &str) {
        self.check_permitted(text, true);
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
                flush(&mut self.out, &mut run);
                self.push_reference(c);
            } else {
                run.push(c);
            }
        }
        flush(&mut self.out, &mut run);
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
        self.write_escaped(uri, true, false);
        self.out.push('"');
    }

    /// The document type declaration before the first element: the xml method's (doctype-system, with
    /// doctype-public), html's (either one, name html), or HTML5's <!DOCTYPE html> for an html element first.
    fn write_doctype(&mut self, q: &str, local: &str, html_element: bool) {
        if self.doctype_done {
            return;
        }
        self.doctype_done = true;
        let quoted = |s: &str| if s.contains('"') { format!("'{s}'") } else { format!("\"{s}\"") };
        let (public, system) = (self.doctype_public.clone(), self.doctype_system.clone());
        let ids = match (self.method, &public, &system) {
            (Method::Html, Some(p), Some(s)) => Some(("html".to_owned(), format!(" PUBLIC {} {}", quoted(p), quoted(s)))),
            (Method::Html, Some(p), None) => Some(("html".to_owned(), format!(" PUBLIC {}", quoted(p)))),
            (Method::Html, None, Some(s)) => Some(("html".to_owned(), format!(" SYSTEM {}", quoted(s)))),
            (_, Some(p), Some(s)) => Some((q.to_owned(), format!(" PUBLIC {} {}", quoted(p), quoted(s)))),
            (_, None, Some(s)) => Some((q.to_owned(), format!(" SYSTEM {}", quoted(s)))),
            _ => None,
        };
        if let Some((name, ids)) = ids {
            self.check_representable(&ids, "the document type declaration");
            self.out.push_str(&format!("<!DOCTYPE {name}{ids}>"));
        } else if self.html_like() && self.version5 && html_element && local.eq_ignore_ascii_case("html") && !self.top_text {
            let name = if self.method == Method::Html { "html" } else { local };
            self.out.push_str(&format!("<!DOCTYPE {name}>"));
        }
    }

    /// Whether name is in suppress-indentation: for html without regard to case (Serialization-html-57), for xhtml so
    /// in no namespace, and (HTML5) no namespace and XHTML's taken as one.
    fn in_list(&self, list: &[ExpandedName], uri: &str, local: &str) -> bool {
        list.iter().any(|n| {
            if n.uri == uri && n.local == local {
                return true;
            }
            if !self.html_like() || !n.local.eq_ignore_ascii_case(local) {
                return false;
            }
            (n.uri == uri && (uri.is_empty() || self.method == Method::Html)) || (self.version5 && ((n.uri.is_empty() && uri == XHTML_NAMESPACE) || (uri.is_empty() && n.uri == XHTML_NAMESPACE)))
        })
    }

    /// The held start tag written (its '>' left for its content or its end), or left out with its content (the
    /// meta element the added one replaces).
    fn write_start_tag(&mut self, tag: Pending) {
        let lower = tag.local.to_ascii_lowercase();
        let html_element = match self.method {
            Method::Html => tag.uri.is_empty() || (self.version5 && tag.uri == XHTML_NAMESPACE),
            Method::Xhtml => tag.uri == XHTML_NAMESPACE || (self.version5 && tag.uri.is_empty() && html::is_html5_element(&tag.local)),
            _ => false,
        };
        let parent_is_head = self.open.last().is_some_and(|o| o.html_element && o.lower == "head");
        if html_element && lower == "meta" && parent_is_head && self.content_type.is_some() {
            let content_type = tag.attributes.iter().any(|(_, uri, local, value)| uri.is_empty() && local.eq_ignore_ascii_case("http-equiv") && value.trim().eq_ignore_ascii_case("content-type"));
            if content_type {
                self.skip = 1;
                return;
            }
        }
        let inline = html_element && (html::is_inline(&tag.local) || (self.method == Method::Html && !html::is_html5_element(&tag.local)));
        self.before_child(true, inline);
        // HTML5's prefix normalization: an element in the XHTML, SVG or MathML namespace written unprefixed.
        let normalized = self.html_like() && self.version5 && [XHTML_NAMESPACE, SVG_NAMESPACE, MATHML_NAMESPACE].contains(&tag.uri.as_str());
        let prefix = if normalized { String::new() } else { tag.prefix.clone() };
        let q = qname(&prefix, &tag.local);
        self.check_representable(&q, "an element name");
        if self.open.is_empty() {
            self.write_doctype(&q, &tag.local, html_element);
        }
        let parent = self.open.last();
        let (parent_preserve, parent_suppressed, parent_raw) = parent.map_or((false, false, false), |o| (o.preserve, o.suppressed, o.raw));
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
            let used_by_attribute = tag.attributes.iter().any(|(p, _, _, _)| *p == d.prefix);
            // The declarations of those three namespaces go from every element (Serialization 3.1 section 6.1.1's
            // prefix normalization, which the test suite reads into the html method too); an attribute that needs
            // one declares it below.
            let html5_namespace = self.html_like() && self.version5 && [XHTML_NAMESPACE, SVG_NAMESPACE, MATHML_NAMESPACE].contains(&d.uri.as_str());
            let dropped = (html5_namespace || (normalized && d.prefix.is_empty())) && !used_by_attribute;
            let kept_undeclared = !d.prefix.is_empty() && d.uri.is_empty() && !self.undeclare;
            if d.prefix != "xml" && !dropped && !kept_undeclared && !self.bound_to(&d.prefix, &d.uri) {
                self.declare(&d.prefix, &d.uri);
            }
        }
        if !self.bound_to(&prefix, &tag.uri) {
            self.declare(&prefix, &tag.uri);
        }
        for (aprefix, auri, local, value) in &tag.attributes {
            if !aprefix.is_empty() && !self.bound_to(aprefix, auri) {
                self.declare(aprefix, auri);
            }
            let name = qname(aprefix, local);
            self.check_representable(&name, "an attribute name");
            self.out.push(' ');
            self.out.push_str(&name);
            if self.method == Method::Html && html_element && auri.is_empty() && html::is_boolean_attribute(&tag.local, local) && value.eq_ignore_ascii_case(local) {
                continue; // minimized
            }
            self.out.push_str("=\"");
            if self.html_like() && html_element && auri.is_empty() && self.escape_uri && html::is_uri_attribute(&tag.local, local) {
                // URI escaping: NFC, then fn:escape-html-uri, then the method's escaping (section 4, rule a).
                let escaped = escape_html_uri(&normalize(value, Form::Nfc));
                self.write_escaped(&escaped, true, false);
            } else if parent_raw {
                // Inside html's script or style an attribute is not escaped either (Serialization-html-9), but for
                // the quote that would end it.
                for (i, part) in value.split('"').enumerate() {
                    if i > 0 {
                        self.out.push_str("&#34;");
                    }
                    self.write_raw(part);
                }
            } else {
                self.write_escaped(value, true, true);
            }
            self.out.push('"');
        }
        let void = html_element && html::is_void(&tag.local, if self.method == Method::Html { self.html_version } else if self.version5 { 5.0 } else { 4.0 });
        let formatted = html_element && html::is_formatted(&tag.local);
        self.open.push(Open {
            qname: q,
            lower,
            bindings: mark,
            preserve,
            suppressed: parent_suppressed || self.in_list(&self.suppress, &tag.uri, &tag.local) || formatted || inline,
            // cdata-section-elements by exact name: no case or namespace taken as another (Serialization-xhtml-19c).
            cdata: !(self.method == Method::Html && html_element) && self.cdata.iter().any(|n| n.uri == tag.uri && n.local == tag.local),
            element_children: false,
            html_element,
            inline,
            void,
            raw: parent_raw || (self.method == Method::Html && html_element && html::is_raw_text(&tag.local)),
            prefix,
        });
        self.tag_unclosed = true;
        self.last = Last::StartTag;
        self.last_inline = inline;
        if self.method == Method::Html && void {
            self.close_tag();
        }
        self.add_meta();
    }

    /// The meta element include-content-type adds as the first child of head.
    fn add_meta(&mut self) {
        let Some(content) = self.content_type.clone() else {
            return;
        };
        let Some(head) = self.open.last() else {
            return;
        };
        if !(head.html_element && head.lower == "head") {
            return;
        }
        let meta = qname(&head.prefix, "meta");
        self.close_tag();
        if let Some(head) = self.open.last_mut() {
            head.element_children = true;
        }
        if self.may_indent() {
            self.newline(self.open.len());
        }
        // Added before character expansion (section 4), its attribute values are mapped as the tree's are.
        self.out.push_str(&format!("<{meta} http-equiv=\""));
        self.write_escaped("Content-Type", true, true);
        self.out.push_str("\" content=\"");
        self.write_escaped(&content, true, true);
        self.out.push_str(if self.method == Method::Html { "\">" } else { "\" />" });
        self.last = Last::EndTag;
        self.last_inline = false;
    }
}

impl Receiver for MarkupWriter {
    fn start_document(&mut self, _base_uri: &str) {}

    fn end_document(&mut self) {
        if !self.going() {
            return;
        }
        self.close_tag();
        if !self.may_indent() {
            let spaces = std::mem::take(&mut self.spaces);
            self.out.push_str(&spaces);
        }
    }

    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        if !self.going() {
            return;
        }
        if self.skip > 0 {
            self.skip += 1;
            return;
        }
        if let Some(tag) = self.pending.take() {
            self.write_start_tag(tag);
            if self.skip > 0 {
                self.skip += 1;
                return;
            }
        }
        self.pending = Some(Pending { prefix: name.prefix.to_owned(), uri: name.uri.to_owned(), local: name.local.to_owned(), declared: declared_here.to_vec(), attributes: Vec::new() });
    }

    fn attribute(&mut self, name: Name<'_>, value: &str, _flags: u8) {
        if !self.going() {
            return;
        }
        if let Some(tag) = &mut self.pending {
            tag.attributes.push((name.prefix.to_owned(), name.uri.to_owned(), name.local.to_owned(), value.to_owned()));
        }
    }

    fn end_start_tag(&mut self) {
        if !self.going() {
            return;
        }
        if let Some(tag) = self.pending.take() {
            self.write_start_tag(tag);
        }
    }

    fn end_element(&mut self) {
        if !self.going() {
            return;
        }
        if let Some(tag) = self.pending.take() {
            self.write_start_tag(tag);
        }
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        let may = self.may_indent();
        let Some(element) = self.open.pop() else {
            return;
        };
        let spaces = std::mem::take(&mut self.spaces);
        if self.method == Method::Html && element.void {
            self.close_tag();
            self.out.push_str(&spaces); // a void element has no content to indent
        } else if self.tag_unclosed && spaces.is_empty() {
            self.tag_unclosed = false;
            match (self.method, element.html_element) {
                (Method::Html, true) => self.out.push_str(&format!("></{}>", element.qname)),
                // xhtml minimizes the void elements only, in any namespace (Serialization-xhtml-23, -51).
                (Method::Xhtml, _) if element.void => self.out.push_str(" />"),
                (Method::Xhtml, _) => self.out.push_str(&format!("></{}>", element.qname)),
                _ => self.out.push_str("/>"),
            }
        } else {
            self.close_tag();
            let replace = may && element.element_children && !(self.html_like() && self.last_inline);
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
        self.last_inline = element.inline;
    }

    fn characters(&mut self, text: &str) {
        if !self.going() {
            return;
        }
        if self.skip > 0 || text.is_empty() {
            return;
        }
        if let Some(tag) = self.pending.take() {
            self.write_start_tag(tag);
            if self.skip > 0 {
                return;
            }
        }
        let (cdata, raw) = self.open.last().map_or((false, false), |o| (o.cdata, o.raw));
        if cdata || raw {
            self.close_tag();
            let spaces = std::mem::take(&mut self.spaces);
            self.out.push_str(&spaces);
            if cdata {
                // A CDATA section's characters are normalized (no character map applies in one).
                let no_maps = HashMap::new();
                let pieces = expand(text, &no_maps, false, self.normalization);
                self.check_start(&pieces);
                for piece in pieces {
                    if let Piece::Text(run) = piece {
                        self.write_cdata(&run);
                    }
                }
            } else {
                self.write_raw(text);
            }
            self.last = Last::Text;
            return;
        }
        if text.chars().all(is_xml_space) && self.may_indent() {
            self.spaces.push_str(text);
            return;
        }
        if self.open.is_empty() && !text.chars().all(is_xml_space) {
            self.top_text = true;
        }
        self.close_tag();
        let spaces = std::mem::take(&mut self.spaces);
        self.out.push_str(&spaces);
        self.write_escaped(text, false, true);
        self.last = Last::Text;
    }

    /// Characters written as they are: not escaped, not in a CDATA section, no character map applied (Serialization
    /// 3.1 section 11) - but one the encoding cannot represent is a character reference still (XSLT 3.0 section 26.2).
    fn characters_unescaped(&mut self, text: &str) {
        if !self.going() {
            return;
        }
        if self.skip > 0 || text.is_empty() {
            return;
        }
        if let Some(tag) = self.pending.take() {
            self.write_start_tag(tag);
            if self.skip > 0 {
                return;
            }
        }
        let (cdata, raw) = self.open.last().map_or((false, false), |o| (o.cdata, o.raw));
        let spaces_only = text.chars().all(is_xml_space);
        if !cdata && !raw && spaces_only && self.may_indent() {
            self.spaces.push_str(text);
            return;
        }
        if self.open.is_empty() && !spaces_only {
            self.top_text = true;
        }
        self.close_tag();
        let spaces = std::mem::take(&mut self.spaces);
        self.out.push_str(&spaces);
        for c in text.chars() {
            if self.encoding.represents(c) {
                self.out.push(c);
            } else {
                self.push_reference(c);
            }
        }
        self.last = Last::Text;
    }

    fn comment(&mut self, text: &str) {
        if !self.going() {
            return;
        }
        if self.skip > 0 {
            return;
        }
        self.before_child(false, false);
        self.check_representable(text, "a comment");
        self.check_permitted(text, false);
        self.out.push_str("<!--");
        self.out.push_str(text);
        self.out.push_str("-->");
        self.last = Last::Markup;
        self.last_inline = false;
    }

    fn processing_instruction(&mut self, target: &str, data: &str) {
        if !self.going() {
            return;
        }
        if self.skip > 0 {
            return;
        }
        self.before_child(false, false);
        self.check_representable(target, "a processing instruction");
        self.check_representable(data, "a processing instruction");
        self.check_permitted(data, false);
        let html = self.method == Method::Html;
        if html && (data.contains('>') || target.contains('>')) {
            self.fail(XPathError::new("SERE0015", "the html output method ends a processing instruction with '>', so it cannot contain one"));
        }
        self.out.push_str("<?");
        self.out.push_str(target);
        if !data.is_empty() {
            self.out.push(' ');
            self.out.push_str(data);
        }
        self.out.push_str(if html { ">" } else { "?>" });
        self.last = Last::Markup;
        self.last_inline = false;
    }
}
