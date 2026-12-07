//! xsl:source-document (XSLT 3.0 section 18.1): a document read, and the instruction's content evaluated with its
//! document node as the context item. This processor streams no document: streamable="yes" reads it whole, with the
//! accumulators a streamed document has (Transformer::read_source).

use super::accumulators::Applicable;
use super::compile::Compiler;
use super::eval::{Ctx, Transformer};
use super::instructions::{Avt, Body, Instr};
use super::out::Out;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::NodeRef;
use crate::xdm::item::Item;

/// A compiled xsl:source-document.
pub(crate) struct SourceDocumentC {
    /// The package it is in, by its number: the document is read as that package strips whitespace.
    instance: usize,
    href: Avt,
    streamable: bool,
    /// The accumulators use-accumulators makes applicable (none without it).
    accumulators: Applicable,
    /// Its base URI, which a relative href is resolved against.
    base_uri: String,
    body: Body,
}

impl Compiler {
    /// xsl:source-document (section 18.1): href (XTSE0010 without), streamable, use-accumulators (XTSE3300) and its
    /// content; validation and type are checked as every element's are (XTSE1660: this processor is not
    /// schema-aware).
    pub(super) fn source_document(&mut self, e: u32) -> Result<Instr, XPathError> {
        let href = self.required_avt(e, "href")?;
        let streamable = self.yes_no(e, "streamable", false)?;
        let accumulators = self.applicable(e)?;
        let body = self.body(e)?;
        Ok(Instr::SourceDocument(Box::new(SourceDocumentC { instance: self.instance, href, streamable, accumulators, base_uri: self.element_base_uri(e), body })))
    }
}

impl Transformer {
    /// xsl:source-document: href resolved against the instruction's base URI and the document read (read_source); a
    /// fragment identifier names the element with that ID (docbook-004; FODC0002 for none), else the node is the
    /// document node. The content is evaluated with that node as a singleton focus and no current template rule
    /// (section 6.8: the focus changes).
    pub(super) fn source_document(&self, sd: &SourceDocumentC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let href = self.avt(&sd.href, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
        let (reference, fragment) = match href.split_once('#') {
            Some((r, f)) => (r.to_owned(), Some(f.to_owned())),
            None => (href, None),
        };
        let absolute = if crate::core::uri::is_absolute(&reference) || sd.base_uri.is_empty() {
            reference
        } else {
            crate::core::uri::resolve_reference(&reference, &sd.base_uri).unwrap_or(reference)
        };
        let doc = self.read_source(ctx, &absolute, &sd.base_uri, &sd.accumulators, sd.streamable, sd.instance)?;
        let node = match fragment {
            None => NodeRef::root(&doc),
            Some(id) => match xmlchars::is_ncname(&id).then(|| doc.id_index().element_with_id(&id)).flatten() {
                Some(e) => NodeRef::node(&doc, e),
                None => return Err(XPathError::new("FODC0002", format!("{absolute} has no element with the ID {id}"))),
            },
        };
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(node)), 1, 1);
        let result = self.body(&sd.body, ctx, out);
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        result
    }
}
