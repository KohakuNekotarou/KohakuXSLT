//! Results handed to the host as they are made (M5 H7). A host that gives a ResultSink takes the text each final
//! result tree serializes to a piece at a time, so that no result is held whole: the tree's events go to a Flow,
//! which serializes them as they come instead of building the tree. What comes before the first element is held
//! until the output method is known (section 26.1: html for an html element).

use std::collections::HashMap;
use std::sync::Arc;

use super::functions::XsltState;
use crate::core::error::XPathError;
use crate::core::meter::Meter;
use crate::core::xmlchars;
use crate::serialize::encoding::Encoding;
use crate::serialize::html::XHTML_NAMESPACE;
use crate::serialize::markup::MarkupWriter;
use crate::serialize::{Method, SerializationParams, Written, xml_declaration};
use crate::unicode::Form;
use crate::xml::{Name, NamespaceDecl, Receiver};

/// A host that takes results as they are made: the text each serializes to, before the encoding stage (the
/// parameters' encoding names it). The processor writes nothing itself.
pub trait ResultSink: Send + Sync {
    /// Where the result whose absolute URI is uri goes (the principal result's is the base output URI, "" when there
    /// is none), serialized by params.
    fn open(&self, uri: &str, params: &SerializationParams) -> Result<Box<dyn ResultWriter>, XPathError>;
}

/// Where one result's text goes.
pub trait ResultWriter {
    fn write(&mut self, text: &str) -> Result<(), XPathError>;
    /// The result is complete (the transformation may still fail after).
    fn close(self: Box<Self>) -> Result<(), XPathError> {
        Ok(())
    }
}

/// How much text is held before it is handed over.
const PIECE: usize = 64 * 1024;

/// What comes before the first element while the method is not known.
enum Before {
    Text(String, bool),
    Comment(String),
    Instruction(String, String),
}

enum Writer {
    Markup(Box<MarkupWriter>),
    /// The text method (Serialization 3.1 section 8): character maps, the normalization form, the encoding.
    Text { out: String, maps: HashMap<char, String>, form: Option<Form>, encoding: Encoding, written: Written },
}

pub(crate) struct Flow {
    uri: String,
    sink: Arc<dyn ResultSink>,
    state: Arc<XsltState>,
    params: SerializationParams,
    /// The method is to follow the first element (it was not given): with whether html in the XHTML namespace makes
    /// it xhtml.
    detect: Option<bool>,
    claimed: bool,
    before: Vec<Before>,
    writer: Option<(Writer, Box<dyn ResultWriter>)>,
    /// Characters held, to be written with those next to them, as a text node is (and whether escaping is disabled).
    text: String,
    unescaped: bool,
    depth: usize,
    /// Elements at the top (SEPM0004).
    top_elements: usize,
    /// The prefixes met so far, in the order a tree built from the events would number them: an element at the top
    /// declares its namespaces in that order, as the result tree's would (Flow::ordered).
    prefixes: HashMap<String, u32>,
    error: Option<XPathError>,
}

impl Flow {
    /// The result at uri, written to sink by format; detect as Flow::detect. A principal result claims its URI when it
    /// is first written to (an empty one may give way to xsl:result-document's), a secondary one at once.
    pub(crate) fn new(uri: &str, sink: Arc<dyn ResultSink>, state: Arc<XsltState>, params: SerializationParams, detect: Option<bool>, principal: bool) -> Result<Self, XPathError> {
        params.check()?;
        let mut flow = Self { uri: uri.to_owned(), sink, state, params, detect, claimed: false, before: Vec::new(), writer: None, text: String::new(), unescaped: false, depth: 0, top_elements: 0, prefixes: HashMap::new(), error: None };
        if !principal {
            flow.claim()?;
        }
        Ok(flow)
    }

    fn claim(&mut self) -> Result<(), XPathError> {
        if !self.claimed {
            self.claimed = true;
            self.state.claim_output(&self.uri)?;
        }
        Ok(())
    }

    /// The number a tree would give prefix: "" and xml first, then the others as first met.
    fn number(&mut self, prefix: &str) -> u32 {
        match prefix {
            "" => 0,
            "xml" => 1,
            _ => {
                let next = self.prefixes.len() as u32 + 2;
                *self.prefixes.entry(prefix.to_owned()).or_insert(next)
            }
        }
    }

    /// An element's declarations numbered; at the top, in the order the result tree's element hands them on in
    /// (in_scope_bindings: by number, with no undeclaring).
    fn ordered(&mut self, element: &str, declared: &[NamespaceDecl]) -> Option<Vec<NamespaceDecl>> {
        self.number(element);
        let numbers: Vec<u32> = declared.iter().map(|d| self.number(&d.prefix)).collect();
        if self.depth != 0 || (numbers.is_sorted() && declared.iter().all(|d| !d.uri.is_empty())) {
            return None;
        }
        let mut order: Vec<(u32, &NamespaceDecl)> = numbers.into_iter().zip(declared).filter(|(_, d)| !d.uri.is_empty()).collect();
        order.sort_by_key(|&(n, _)| n);
        Some(order.into_iter().map(|(_, d)| d.clone()).collect())
    }

    fn fail(&mut self, e: XPathError) {
        self.error.get_or_insert(e);
    }

    /// The first error met, should there be one.
    pub(crate) fn failed(&self) -> Result<(), XPathError> {
        self.error.clone().map_or(Ok(()), Err)
    }

    /// The method decided (by the first element, uri and local, when there is one) and the writer opened, with what
    /// was held written.
    fn begin(&mut self, first: Option<(&str, &str)>) -> Result<(), XPathError> {
        let mut params = self.params.clone();
        if let (Some(xhtml), Some((uri, local))) = (self.detect, first) {
            if uri.is_empty() && local.eq_ignore_ascii_case("html") {
                params.method = Method::Html;
            } else if xhtml && uri == XHTML_NAMESPACE && local == "html" {
                params.method = Method::Xhtml;
            }
        }
        let encoding = Encoding::from_name(&params.encoding)?;
        let mut out = if params.byte_order_mark && encoding == Encoding::Unicode { "\u{feff}".to_owned() } else { String::new() };
        let writer = match params.method {
            Method::Text => Writer::Text { out, maps: params.use_character_maps.iter().cloned().collect(), form: params.normalization(), encoding, written: Written::new(&Meter::none()) },
            method => {
                if method != Method::Html {
                    out.push_str(&xml_declaration(&params));
                }
                let mut w = MarkupWriter::new(out, &params, encoding, method);
                w.start_document("");
                Writer::Markup(Box::new(w))
            }
        };
        let to = self.sink.open(&self.uri, &params)?;
        self.params = params;
        self.writer = Some((writer, to));
        for b in std::mem::take(&mut self.before) {
            match b {
                Before::Text(t, unescaped) => self.write_text(&t, unescaped)?,
                Before::Comment(t) => self.markup(|w| w.comment(&t)),
                Before::Instruction(target, data) => self.markup(|w| w.processing_instruction(&target, &data)),
            }
        }
        Ok(())
    }

    fn markup(&mut self, write: impl FnOnce(&mut MarkupWriter)) {
        if let Some((Writer::Markup(w), _)) = &mut self.writer {
            write(w);
        }
    }

    fn write_text(&mut self, text: &str, unescaped: bool) -> Result<(), XPathError> {
        match &mut self.writer {
            Some((Writer::Markup(w), _)) if unescaped => w.characters_unescaped(text),
            Some((Writer::Markup(w), _)) => w.characters(text),
            // The text method escapes nothing: output escaping disabled changes nothing.
            Some((Writer::Text { out, maps, form, encoding, written }, _)) => crate::serialize::text::push(out, text, maps, *form, *encoding, written)?,
            None => {}
        }
        Ok(())
    }

    /// Hands over what is written once it comes to a piece.
    fn hand_over(&mut self) -> Result<(), XPathError> {
        let Some((writer, to)) = &mut self.writer else { return Ok(()) };
        let out = match writer {
            Writer::Markup(w) => {
                w.failed()?;
                if w.written_len() < PIECE {
                    return Ok(());
                }
                w.take_written()?
            }
            Writer::Text { out, .. } if out.len() >= PIECE => std::mem::take(out),
            Writer::Text { .. } => return Ok(()),
        };
        to.write(&out)
    }

    /// An event is to be written: what is held before it first; the result claimed.
    fn next(&mut self) -> Result<(), XPathError> {
        self.claim()?;
        if !self.text.is_empty() {
            let text = std::mem::take(&mut self.text);
            if self.writer.is_some() {
                self.write_text(&text, self.unescaped)?;
            } else if self.depth == 0 && text.chars().all(xmlchars::is_whitespace) {
                self.before.push(Before::Text(text, self.unescaped));
            } else {
                self.begin(None)?;
                self.write_text(&text, self.unescaped)?;
            }
            if self.depth == 0 {
                self.top_text()?;
            }
        }
        self.hand_over()
    }

    /// SEPM0004: a document type declaration or a standalone declaration is asked for something that is not a
    /// document - text, or more than one element, at the top (not with html).
    fn top_text(&self) -> Result<(), XPathError> {
        if matches!(self.params.method, Method::Xml | Method::Xhtml) && (self.params.doctype_system.is_some() || self.params.standalone.is_some()) {
            return Err(XPathError::new("SEPM0004", "doctype-system and standalone need a single element and no text at the top"));
        }
        Ok(())
    }

    fn event(&mut self, write: impl FnOnce(&mut Self) -> Result<(), XPathError>) {
        if self.error.is_none()
            && let Err(e) = self.next().and_then(|()| write(self))
        {
            self.fail(e);
        }
    }

    /// The result complete: written out and closed. A principal result that nothing was written to is written
    /// empty, unless xsl:result-document wrote one at its URI.
    pub(crate) fn finish(mut self) -> Result<(), XPathError> {
        self.failed()?;
        if !self.claimed && self.text.is_empty() && self.state.output_claimed(&self.uri) {
            return Ok(());
        }
        self.next()?;
        if self.writer.is_none() {
            self.begin(None)?;
        }
        let Some((writer, mut to)) = self.writer.take() else { return Ok(()) };
        let rest = match writer {
            Writer::Markup(mut w) => {
                w.end_document();
                w.finish()?
            }
            Writer::Text { out, .. } => out,
        };
        if !rest.is_empty() {
            to.write(&rest)?;
        }
        to.close()
    }
}

impl Receiver for Flow {
    fn start_document(&mut self, _base_uri: &str) {}

    fn end_document(&mut self) {}

    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        self.event(|f| {
            if f.depth == 0 {
                f.top_elements += 1;
                if f.top_elements > 1 {
                    f.top_text()?;
                }
            }
            if f.writer.is_none() {
                f.begin(Some((name.uri, name.local)))?;
            }
            let ordered = f.ordered(name.prefix, declared_here);
            f.depth += 1;
            f.markup(|w| w.start_element(name, ordered.as_deref().unwrap_or(declared_here)));
            Ok(())
        });
    }

    fn entity_base(&mut self, uri: &str) {
        self.markup(|w| w.entity_base(uri));
    }

    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        self.number(name.prefix);
        self.markup(|w| w.attribute(name, value, flags));
    }

    fn end_start_tag(&mut self) {
        self.markup(|w| w.end_start_tag());
    }

    fn end_element(&mut self) {
        self.event(|f| {
            f.depth -= 1;
            f.markup(|w| w.end_element());
            Ok(())
        });
    }

    fn characters(&mut self, text: &str) {
        self.held(text, false);
    }

    fn characters_unescaped(&mut self, text: &str) {
        self.held(text, true);
    }

    fn comment(&mut self, text: &str) {
        self.event(|f| {
            match f.writer {
                Some(_) => f.markup(|w| w.comment(text)),
                None => f.before.push(Before::Comment(text.to_owned())),
            }
            Ok(())
        });
    }

    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.event(|f| {
            match f.writer {
                Some(_) => f.markup(|w| w.processing_instruction(target, data)),
                None => f.before.push(Before::Instruction(target.to_owned(), data.to_owned())),
            }
            Ok(())
        });
    }
}

impl Flow {
    /// Characters held with those next to them; written when another event comes, or when they come to a piece.
    fn held(&mut self, text: &str, unescaped: bool) {
        if !self.text.is_empty() && self.unescaped != unescaped {
            self.event(|_| Ok(()));
        }
        self.unescaped = unescaped;
        self.text.push_str(text);
        if self.text.len() >= PIECE {
            self.event(|_| Ok(()));
        }
    }
}
