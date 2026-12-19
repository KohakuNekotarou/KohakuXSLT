//! xsl:result-document (XSLT 3.0 sections 25.1 to 25.3): secondary results, which the transformation's state keeps
//! (XsltState::add_output) until it ends and gives the caller with the principal result - the processor writes no
//! file; the output states and the current output URI (Dynamic::final_output, Dynamic::output).

use std::sync::Arc;

use super::compile::{Compiler, static_error, xslt_output_defaults};
use super::eval::{Ctx, Initial, OutputFormat, SecondaryResult, Transformer};
use super::group::Dynamic;
use super::instructions::{Avt, AvtPart, Body, Instr, Stylesheet};
use super::out::{Out, SequenceOut, TreeOut};
use super::output::{read_output, read_parameter_document};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::serialize::params::Method;
use crate::tree::{Document, NodeRef};
use crate::xdm::item::{Item, Sequence};

/// The attributes of xsl:result-document that set serialization parameters (section 25.1), value templates all.
const PARAMETERS: &[&str] = &[
    "method", "allow-duplicate-names", "build-tree", "byte-order-mark", "cdata-section-elements", "doctype-public", "doctype-system", "encoding",
    "escape-uri-attributes", "html-version", "include-content-type", "indent", "item-separator", "json-node-output-method", "media-type",
    "normalization-form", "omit-xml-declaration", "parameter-document", "standalone", "suppress-indentation", "undeclare-prefixes", "output-version",
];

/// A compiled xsl:result-document.
pub(crate) struct ResultDocumentC {
    /// The package it is in, by its number: the output definitions are that package's (section 3.5.5).
    instance: usize,
    format: Option<Avt>,
    href: Option<Avt>,
    /// The serialization attributes it has: each name and value template.
    parameters: Vec<(&'static str, Avt)>,
    /// The mappings of the character maps its use-character-maps names, after the output definition's.
    character_maps: Vec<(char, String)>,
    /// The namespaces in scope, for the EQName format gives.
    bindings: Vec<(String, String)>,
    /// Its stylesheet module and element, for the EQNames of the parameters' values (read_output).
    doc: Arc<Document>,
    element: u32,
    /// Its base URI, for parameter-document.
    base_uri: String,
    body: Body,
}

impl Compiler {
    /// xsl:result-document (section 25.1); format is looked up when it is evaluated (XTDE1460 then, not before).
    pub(super) fn result_document(&mut self, e: u32) -> Result<Instr, XPathError> {
        let character_maps = match self.attribute(e, "use-character-maps") {
            Some(value) => self.used_character_maps(e, value)?,
            None => Vec::new(),
        };
        let format = self.optional_avt(e, "format")?;
        let href = self.optional_avt(e, "href")?;
        let mut parameters = Vec::new();
        for name in PARAMETERS {
            if let Some(avt) = self.optional_avt(e, name)? {
                if let Some(value) = fixed(&avt) {
                    self.check_fixed_parameter(e, name, &value)?;
                }
                parameters.push((*name, avt));
            }
        }
        let body = self.body(e)?;
        Ok(Instr::ResultDocument(Box::new(ResultDocumentC { instance: self.instance, format, href, parameters, character_maps, bindings: self.bindings(e), doc: self.doc.clone(), element: e, base_uri: self.element_base_uri(e), body })))
    }
}

impl Compiler {
    /// A serialization attribute written without curly brackets, checked as the stylesheet is compiled (section 2.12):
    /// XTSE0020 for a value it does not take, XTSE1570 for a method.
    fn check_fixed_parameter(&self, e: u32, name: &str, value: &str) -> Result<(), XPathError> {
        match name {
            "parameter-document" | "item-separator" => Ok(()),
            "build-tree" => yes_no(value).map(|_| ()).ok_or_else(|| static_error("XTSE0020", format!("build-tree=\"{value}\" is not yes or no"))),
            _ => {
                let parameter = if name == "output-version" { "version" } else { name };
                read_output(&self.doc, e, &[(parameter.to_owned(), value.to_owned())], &mut xslt_output_defaults(), &mut false)
            }
        }
    }
}

/// The value of an attribute value template with no expression in it.
fn fixed(avt: &Avt) -> Option<String> {
    avt.0
        .iter()
        .map(|part| match part {
            AvtPart::Text(text) => Some(text.as_str()),
            AvtPart::Expr(_) | AvtPart::First(_) => None,
        })
        .collect()
}

impl Stylesheet {
    /// The unnamed output definition (section 26) as a format.
    pub(crate) fn unnamed_format(&self) -> OutputFormat {
        OutputFormat { params: self.output.clone(), method_given: self.output_method_given, build_tree: self.build_tree }
    }
}

/// An EQName's namespace URI and local name: a prefix from bindings, none in no namespace; None for what is not one.
fn eqname(text: &str, bindings: &[(String, String)]) -> Option<(String, String)> {
    let text = text.trim_matches(xmlchars::is_whitespace);
    if let Some(rest) = text.strip_prefix("Q{") {
        let (uri, local) = rest.split_once('}')?;
        return xmlchars::is_ncname(local).then(|| (uri.to_owned(), local.to_owned()));
    }
    let (prefix, local) = text.split_once(':').unwrap_or(("", text));
    if !xmlchars::is_ncname(local) || (text.contains(':') && !xmlchars::is_ncname(prefix)) {
        return None;
    }
    if prefix.is_empty() {
        return Some((String::new(), local.to_owned()));
    }
    bindings.iter().find(|(p, _)| p == prefix).map(|(_, uri)| (uri.clone(), local.to_owned()))
}

fn yes_no(value: &str) -> Option<bool> {
    match value.trim_matches(xmlchars::is_whitespace) {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

/// href made absolute against base; as it is when it is absolute or there is no base.
fn resolved(href: String, base: &str) -> String {
    if crate::core::uri::is_absolute(&href) || base.is_empty() { href } else { crate::core::uri::resolve_reference(&href, base).unwrap_or(href) }
}

impl Transformer {
    /// The initial template or mode (section 2.3.3) in final output state, the base output URI the current output URI
    /// (sections 25.2, 25.3.1); an initial function in temporary output state.
    pub(super) fn initial_in_output_state(&self, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        if matches!(self.initial, Initial::Function { .. }) {
            return self.initial_call(ctx, out);
        }
        let output = (!self.base_output_uri.is_empty()).then(|| Arc::<str>::from(self.base_output_uri.as_str()));
        self.with_dynamic(Dynamic { final_output: true, output, ..Dynamic::default() }, ctx, |s, ctx| s.initial_call(ctx, out))
    }

    /// The raw result write makes, as a final result tree (section 2.3.6.1) when build_tree - by sequence
    /// normalization with separator when there is one, else built as the result comes - whose base URI is base_uri.
    pub(super) fn final_result(
        &self,
        base_uri: &str,
        build_tree: bool,
        separator: Option<&str>,
        flow: Option<super::flow::Flow>,
        ctx: &mut Ctx<'_>,
        write: impl FnOnce(&Self, &mut Ctx<'_>, &mut dyn Out) -> Result<(), XPathError>,
    ) -> Result<Sequence, XPathError> {
        if let Some(flow) = flow {
            let mut tree = TreeOut::flowing(flow, &ctx.dc.meter());
            write(self, ctx, &mut tree)?;
            tree.finish_flow()?;
            return Ok(Vec::new());
        }
        if build_tree && let Some(separator) = separator {
            let mut items = SequenceOut::marking(true, &ctx.dc.meter());
            write(self, ctx, &mut items)?;
            let meter = ctx.dc.meter();
            let normal = crate::serialize::normalize::normalize(&items.items, Some(separator), &mut || ctx.dc.tick(), &meter)?;
            let mut tree = TreeOut::final_result(base_uri, &ctx.dc.meter());
            for n in &normal {
                match n {
                    crate::serialize::normalize::Normal::Text(t) => tree.text(t)?,
                    crate::serialize::normalize::Normal::Unescaped(t) => tree.text_unescaped(t)?,
                    crate::serialize::normalize::Normal::Node(node) => tree.copy(node, true)?,
                }
            }
            return Ok(vec![Item::Node(NodeRef::root(&tree.finish()?))]);
        }
        if build_tree {
            let mut tree = TreeOut::final_result(base_uri, &ctx.dc.meter());
            write(self, ctx, &mut tree)?;
            return Ok(vec![Item::Node(NodeRef::root(&tree.finish()?))]);
        }
        let mut items = SequenceOut::marking(true, &ctx.dc.meter());
        write(self, ctx, &mut items)?;
        Ok(items.items)
    }

    /// xsl:result-document (sections 25.1, 25.2): XTDE1480 in temporary output state; its raw result (a final result
    /// tree when build-tree says so) kept as the secondary result named by href's absolute URI - as the principal
    /// result when that is the base output URI. XTDE1500 when the resource was read before; reading it after is
    /// XTDE1500 too.
    pub(super) fn result_document(&self, rd: &ResultDocumentC, ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        let d = ctx.state.dynamic();
        if !d.final_output || ctx.dc.in_function_item_call() {
            return Err(XPathError::new("XTDE1480", "xsl:result-document is evaluated in temporary output state"));
        }
        let href = match &rd.href {
            Some(avt) => self.avt(avt, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned(),
            None => String::new(),
        };
        let base = &self.base_output_uri;
        let uri = if href.is_empty() { base.clone() } else { resolved(href, base) };
        if ctx.dc.has_read(&uri) {
            return Err(XPathError::new("XTDE1500", format!("{uri} is written after it was read")));
        }
        let mut format = self.result_format(rd, ctx)?;
        if let Some(build_tree) = self.secondary_build_tree {
            format.build_tree = build_tree;
        }
        let output = (!uri.is_empty()).then(|| Arc::<str>::from(uri.as_str()));
        let flow = self.flow(&uri, &format, true, ctx)?;
        let flowing = flow.is_some();
        let items = self.with_dynamic(Dynamic { final_output: true, output, ..d }, ctx, |s, ctx| {
            s.final_result(&uri, format.build_tree, format.params.item_separator.as_deref(), flow, ctx, |s, ctx, out| s.body(&rd.body, ctx, out))
        })?;
        if !flowing {
            let principal = uri == *base;
            ctx.state.add_output(SecondaryResult { uri: uri.clone(), items, format }, principal)?;
        }
        let message = format!("{uri} is read after it was written");
        ctx.dc.forbid_reading(uri, "XTDE1500", message);
        Ok(())
    }

    /// The format a result document is written by (section 25.1): the output definition format names (XTDE1460 for
    /// none), its parameters overridden by the attributes the instruction has (XTDE0030 for a value one does not
    /// take), then by the parameter document; cdata-section-elements and suppress-indentation put together.
    fn result_format(&self, rd: &ResultDocumentC, ctx: &mut Ctx<'_>) -> Result<OutputFormat, XPathError> {
        let s = &self.stylesheet;
        // The output definitions of the package the instruction is in.
        let library = s.libraries.iter().find(|l| l.instance == rd.instance);
        let mut format = match &rd.format {
            None => library.map_or_else(|| s.unnamed_format(), |l| l.unnamed.clone()),
            Some(avt) => {
                let text = self.avt(avt, ctx)?;
                let (uri, local) = eqname(&text, &rd.bindings).ok_or_else(|| XPathError::new("XTDE1460", format!("format=\"{text}\" is not an EQName")))?;
                let named = library.map_or(&s.named_outputs, |l| &l.named).iter().find(|(n, _)| n.uri == uri && n.local == local);
                named.map(|(_, f)| f.clone()).ok_or_else(|| XPathError::new("XTDE1460", format!("there is no output definition named {text}")))?
            }
        };
        let dynamic = |e: XPathError| if matches!(e.code.as_str(), "XTSE0020" | "XTSE1570") { XPathError::new("XTDE0030", e.message) } else { e };
        let (mut build_tree, mut method, mut version, mut html_version, mut parameter_document) = (None, false, false, false, None);
        for (name, avt) in &rd.parameters {
            let value = self.avt(avt, ctx)?;
            match *name {
                "parameter-document" => parameter_document = Some(value),
                "build-tree" => build_tree = Some(yes_no(&value).ok_or_else(|| XPathError::new("XTDE0030", format!("build-tree=\"{value}\" is not yes or no")))?),
                // "#absent" leaves the parameter absent, over the output definition's value.
                "item-separator" if value == "#absent" => format.params.item_separator = None,
                "cdata-section-elements" | "suppress-indentation" => {
                    let mut one = xslt_output_defaults();
                    read_output(&rd.doc, rd.element, &[((*name).to_owned(), value)], &mut one, &mut false).map_err(dynamic)?;
                    format.params.cdata_section_elements.append(&mut one.cdata_section_elements);
                    format.params.suppress_indentation.append(&mut one.suppress_indentation);
                }
                _ => {
                    // output-version is xsl:output's version.
                    let parameter = if *name == "output-version" { "version" } else { name };
                    method |= parameter == "method";
                    version |= parameter == "version";
                    html_version |= parameter == "html-version";
                    read_output(&rd.doc, rd.element, &[(parameter.to_owned(), value)], &mut format.params, &mut format.method_given).map_err(dynamic)?;
                }
            }
        }
        if format.params.method == Method::Html && version && !html_version {
            format.params.html_version = None;
        }
        format.params.use_character_maps.extend(rd.character_maps.iter().cloned());
        if let Some(href) = parameter_document {
            let uri = resolved(href.trim_matches(xmlchars::is_whitespace).to_owned(), &rd.base_uri);
            let resources = ctx.dc.resources.clone();
            read_parameter_document(&resources, &uri, &rd.base_uri, &mut format.params, &mut format.method_given)?;
        }
        format.build_tree = match build_tree {
            Some(b) => b,
            None if method => !matches!(format.params.method, Method::Json | Method::Adaptive),
            None => format.build_tree,
        };
        Ok(format)
    }
}
