//! Reading a stylesheet (XSLT 3.0 sections 3 and 4.3): its stylesheet element (or a literal result element as a
//! simplified stylesheet), its declarations, and their sequence constructors compiled into instructions. Whitespace
//! text of the stylesheet is stripped, except in xsl:text and under xml:space="preserve". Each XPath expression is
//! compiled in its element's static context: the in-scope namespaces, the [xsl:]xpath-default-namespace and
//! [xsl:]default-collation in effect, and the variables in scope.

use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::instructions::{Avt, AvtPart, Body, Content, ContextUse, Expr, Instr, Mode, ModeRef, OutName, Param, Rule, Stylesheet, Template, Value, VarRef, WithParam};
use super::output::read_output;
use super::patterns::{Pattern, compile_pattern};
use crate::collation::{CODEPOINT, HTML_ASCII_CASE_INSENSITIVE, UCA};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::serialize::SerializationParams;
use crate::tree::{Document, NodeKind, in_scope_bindings};
use crate::xdm::item::QNameValue;
use crate::xml::{NamespaceDecl, XML_NAMESPACE};
use crate::xpath::sequence_types::parse_resolved_sequence_type;
use crate::xpath::{StaticContext, compile_xpath};

#[derive(Clone, Debug, Default)]
pub struct CompileOptions {
    /// The stylesheet's base URI ("": the document's).
    pub base_uri: String,
}

/// Declarations this version reads later (KXNI0001 until then).
const DECLARATIONS_TO_COME: &[&str] = &[
    "accumulator", "attribute-set", "character-map", "decimal-format", "expose", "function", "global-context-item", "import", "import-schema", "include",
    "key", "mode", "namespace-alias", "param", "preserve-space", "strip-space", "use-package", "variable",
];

/// Instructions this version runs later (KXNI0001 until then).
const INSTRUCTIONS_TO_COME: &[&str] = &[
    "analyze-string", "apply-imports", "array", "assert", "break", "evaluate", "fork", "for-each-group", "iterate", "map", "map-entry", "merge",
    "next-iteration", "number", "on-empty", "on-non-empty", "perform-sort", "result-document", "source-document", "try", "where-populated",
];

struct Local {
    name: QNameValue,
    slot: usize,
}

/// The modes a template rule is for.
#[derive(Clone)]
enum RuleModes {
    All,
    Some(Vec<usize>),
}

struct Compiler<'a> {
    doc: &'a Arc<Document>,
    base_uri: String,
    /// The local variables in scope, innermost last.
    scope: Vec<Local>,
    /// The slots the body being compiled needs so far.
    frame_size: usize,
    /// The named templates (each with its index in the stylesheet's templates), known before any body is compiled.
    template_names: Vec<(QNameValue, usize)>,
    /// The modes named so far, the unnamed one (None) first.
    mode_names: Vec<Option<QNameValue>>,
    rules: Vec<(Rule, RuleModes)>,
    /// Each xsl:call-template: the template, and the non-tunnel parameters it passes (checked when all are read).
    calls: Vec<(usize, Vec<QNameValue>)>,
}

fn same_name(a: &QNameValue, b: &QNameValue) -> bool {
    a.uri == b.uri && a.local == b.local
}

/// A priority attribute: an xs:decimal (XTSE0530).
fn priority(text: &str) -> Result<f64, XPathError> {
    let t = text.trim_matches(xmlchars::is_whitespace);
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let decimal = !(whole.is_empty() && fraction.is_empty()) && whole.chars().all(|c| c.is_ascii_digit()) && fraction.chars().all(|c| c.is_ascii_digit());
    match t.parse::<f64>() {
        Ok(p) if decimal => Ok(p),
        _ => Err(static_error("XTSE0530", format!("priority=\"{text}\" is not a decimal"))),
    }
}

fn static_error(code: &str, message: impl Into<String>) -> XPathError {
    XPathError::new(code, message)
}

fn not_yet(what: &str) -> XPathError {
    XPathError::new("KXNI0001", format!("{what} is not implemented yet"))
}

/// The children of e, in order.
fn children(doc: &Document, e: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut c = doc.first_child_of(e);
    while c != Document::NONE {
        out.push(c);
        c = doc.next_sibling_of(c);
    }
    out
}

/// Compiles the stylesheet doc holds.
pub fn compile(doc: &Arc<Document>, options: &CompileOptions) -> Result<Arc<Stylesheet>, XPathError> {
    let base_uri = if options.base_uri.is_empty() { doc.base_uri().to_owned() } else { options.base_uri.clone() };
    let mut c = Compiler { doc, base_uri, scope: Vec::new(), frame_size: 0, template_names: Vec::new(), mode_names: vec![None], rules: Vec::new(), calls: Vec::new() };
    let Some(root) = children(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element) else {
        return Err(static_error("XTSE0010", "the stylesheet document has no element"));
    };
    let (uri, local) = c.name(root);
    if uri == XSLT_NAMESPACE {
        if local != "stylesheet" && local != "transform" {
            return Err(static_error("XTSE0010", format!("xsl:{local} cannot be the outermost element of a stylesheet")));
        }
        return c.stylesheet(root).map(Arc::new);
    }
    if c.xsl_attribute(root, "version").is_none() {
        return Err(static_error("XTSE0150", "a literal result element used as the stylesheet needs an xsl:version attribute"));
    }
    let body = vec![c.literal_element(root)?];
    let template = Template { name: None, params: Vec::new(), body, as_type: None, context_use: ContextUse::Optional, context_as: None, frame_size: c.frame_size };
    let rules = vec![Rule { patterns: vec![Pattern::Root], priority: -0.5, template: 0 }];
    Ok(Arc::new(Stylesheet {
        templates: vec![template],
        simplified: Some(0),
        output: xslt_output_defaults(),
        output_method_given: false,
        base_uri: c.base_uri,
        rules,
        modes: vec![Mode { rules: vec![0] }],
        default_mode: 0,
    }))
}

/// XSLT's defaults for the serialization parameters (section 26 and the serialization specification's table for
/// xsl:output): an XML declaration is written.
fn xslt_output_defaults() -> SerializationParams {
    SerializationParams { omit_xml_declaration: false, ..SerializationParams::default() }
}

impl Compiler<'_> {
    /// e's (namespace URI, local name).
    fn name(&self, e: u32) -> (&str, &str) {
        let names = self.doc.names();
        let n = self.doc.name_of(e);
        (names.uri(n.fp), names.local(n.fp))
    }

    /// The value of e's attribute in namespace uri with local name local.
    fn attribute_in(&self, e: u32, uri: &str, local: &str) -> Option<&str> {
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(e);
        (first..first + self.doc.attribute_count_of(e)).find(|&a| {
            let n = self.doc.attribute_name(a);
            names.uri(n.fp) == uri && names.local(n.fp) == local
        })
        .map(|a| self.doc.attribute_value(a))
    }

    /// An XSLT element's attribute (in no namespace).
    fn attribute(&self, e: u32, local: &str) -> Option<&str> {
        self.attribute_in(e, "", local)
    }

    /// A literal result element's attribute in the XSLT namespace (xsl:version ...).
    fn xsl_attribute(&self, e: u32, local: &str) -> Option<&str> {
        self.attribute_in(e, XSLT_NAMESPACE, local)
    }

    /// The standard attribute local in effect at e: on the nearest element that has it - an XSLT element's own
    /// attribute, a literal result element's xsl: one (section 3.5).
    fn inherited(&self, e: u32, local: &str) -> Option<&str> {
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            let found = if self.name(x).0 == XSLT_NAMESPACE { self.attribute(x, local) } else { self.xsl_attribute(x, local) };
            if found.is_some() {
                return found;
            }
            x = self.doc.parent_of(x);
        }
        None
    }

    /// The (prefix, URI) bindings in scope at e, the default namespace among them as prefix "".
    fn bindings(&self, e: u32) -> Vec<(String, String)> {
        let names = self.doc.names();
        in_scope_bindings(self.doc, e).iter().map(|b| (names.prefix(b.prefix).to_owned(), names.uri_text(b.uri).to_owned())).filter(|(p, _)| p != "xml").collect()
    }

    /// A QName (or URIQualifiedName) written at e: a prefix from e's namespaces, none in no namespace (XTSE0280 for
    /// an undeclared prefix, XTSE0020 for what is not a QName).
    fn qname(&self, e: u32, lexical: &str) -> Result<QNameValue, XPathError> {
        let text = lexical.trim_matches(xmlchars::is_whitespace);
        if let Some(rest) = text.strip_prefix("Q{")
            && let Some((uri, local)) = rest.split_once('}')
            && xmlchars::is_ncname(local)
        {
            return Ok(QNameValue { prefix: String::new(), uri: uri.to_owned(), local: local.to_owned() });
        }
        let (prefix, local) = text.split_once(':').unwrap_or(("", text));
        if !xmlchars::is_ncname(local) || (!prefix.is_empty() && !xmlchars::is_ncname(prefix)) {
            return Err(static_error("XTSE0020", format!("\"{text}\" is not a QName")));
        }
        if prefix.is_empty() {
            return Ok(QNameValue { prefix: String::new(), uri: String::new(), local: local.to_owned() });
        }
        let uri = if prefix == "xml" { Some(XML_NAMESPACE.to_owned()) } else { self.bindings(e).into_iter().find(|(p, _)| p == prefix).map(|(_, u)| u) };
        match uri {
            Some(uri) => Ok(QNameValue { prefix: prefix.to_owned(), uri, local: local.to_owned() }),
            None => Err(static_error("XTSE0280", format!("the prefix {prefix} of {text} is not declared"))),
        }
    }

    fn stylesheet(&mut self, root: u32) -> Result<Stylesheet, XPathError> {
        if self.attribute(root, "version").is_none() {
            return Err(static_error("XTSE0010", "xsl:stylesheet needs a version attribute"));
        }
        let mut templates: Vec<Template> = Vec::new();
        let mut output = xslt_output_defaults();
        let mut output_method_given = false;
        let mut index = 0;
        // The declarations are known before any body is read: an unknown one is reported first (XTSE0010).
        for child in children(self.doc, root) {
            if self.doc.kind_of(child) == NodeKind::Element
                && let (XSLT_NAMESPACE, local) = self.name(child)
                && local != "template"
                && local != "output"
                && !DECLARATIONS_TO_COME.contains(&local)
            {
                return Err(static_error("XTSE0010", format!("xsl:{local} is not a declaration")));
            }
        }
        for child in children(self.doc, root) {
            if self.doc.kind_of(child) == NodeKind::Element && self.name(child) == (XSLT_NAMESPACE, "template") {
                if let Some(name) = self.attribute(child, "name") {
                    let name = self.qname(child, name)?;
                    if self.template_names.iter().any(|(n, _)| same_name(n, &name)) {
                        return Err(static_error("XTSE0660", format!("two templates are named {}", name.local)));
                    }
                    self.template_names.push((name, index));
                }
                index += 1;
            }
        }
        let default_mode = self.default_mode(root)?;
        for child in children(self.doc, root) {
            match self.doc.kind_of(child) {
                NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => {
                    return Err(static_error("XTSE0120", "text is not allowed among the declarations"));
                }
                NodeKind::Element => {
                    let (uri, local) = self.name(child);
                    if uri == XSLT_NAMESPACE {
                        match local {
                            "template" => {
                                let index = templates.len();
                                templates.push(self.template(child, index)?);
                            }
                            "output" => read_output(self.doc, child, &mut output, &mut output_method_given)?,
                            d if DECLARATIONS_TO_COME.contains(&d) => return Err(not_yet(&format!("xsl:{d}"))),
                            _ => return Err(static_error("XTSE0010", format!("xsl:{local} is not a declaration"))),
                        }
                    } else if uri.is_empty() {
                        return Err(static_error("XTSE0130", format!("the top-level element {local} is in no namespace")));
                    }
                    // Any other namespace: a user-defined data element, set aside.
                }
                _ => {}
            }
        }
        for (t, passed) in &self.calls {
            let params = &templates[*t].params;
            if let Some(n) = passed.iter().find(|n| !params.iter().any(|p| !p.tunnel && same_name(&p.name, n))) {
                return Err(static_error("XTSE0680", format!("xsl:call-template passes {}, which the template does not declare", n.local)));
            }
            if let Some(p) = params.iter().find(|p| p.required && !p.tunnel && !passed.iter().any(|n| same_name(&p.name, n))) {
                return Err(static_error("XTSE0690", format!("xsl:call-template does not pass the required parameter {}", p.name.local)));
            }
        }
        let modes = self.modes();
        let rules = std::mem::take(&mut self.rules).into_iter().map(|(r, _)| r).collect();
        Ok(Stylesheet { templates, simplified: None, output, output_method_given, base_uri: self.base_uri.clone(), rules, modes, default_mode })
    }

    /// Each mode with its rules (the ones for all modes among them), the one to choose first first: the highest
    /// priority, of equals the last declared (section 6.4).
    fn modes(&self) -> Vec<Mode> {
        let mut modes: Vec<Mode> = self.mode_names.iter().map(|_| Mode { rules: Vec::new() }).collect();
        for (i, (_, which)) in self.rules.iter().enumerate() {
            match which {
                RuleModes::All => modes.iter_mut().for_each(|m| m.rules.push(i)),
                RuleModes::Some(list) => list.iter().for_each(|&m| modes[m].rules.push(i)),
            }
        }
        for m in &mut modes {
            m.rules.sort_by(|&a, &b| self.rules[b].0.priority.total_cmp(&self.rules[a].0.priority).then(b.cmp(&a)));
        }
        modes
    }

    /// The mode named name, registered when first named.
    fn mode_index(&mut self, name: QNameValue) -> usize {
        if let Some(i) = self.mode_names.iter().position(|m| m.as_ref().is_some_and(|n| same_name(n, &name))) {
            return i;
        }
        self.mode_names.push(Some(name));
        self.mode_names.len() - 1
    }

    /// The default mode at e (section 3.7.2): [xsl:]default-mode on the nearest element that has it, else unnamed.
    fn default_mode(&mut self, e: u32) -> Result<usize, XPathError> {
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            let found = if self.name(x).0 == XSLT_NAMESPACE { self.attribute(x, "default-mode") } else { self.xsl_attribute(x, "default-mode") };
            if let Some(v) = found.map(|v| v.trim().to_owned()) {
                if v == "#unnamed" {
                    return Ok(0);
                }
                let name = self.qname(x, &v)?;
                return Ok(self.mode_index(name));
            }
            x = self.doc.parent_of(x);
        }
        Ok(0)
    }

    /// The modes xsl:template's mode attribute names (section 6.6.1): #all, or a list of #default, #unnamed and names
    /// (XTSE0550 for an empty list, a name twice, #all with others); the default mode when it is absent.
    fn template_modes(&mut self, e: u32) -> Result<RuleModes, XPathError> {
        let Some(list) = self.owned(e, "mode") else {
            return Ok(RuleModes::Some(vec![self.default_mode(e)?]));
        };
        let tokens: Vec<&str> = list.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()).collect();
        if tokens.contains(&"#all") {
            return if tokens.len() == 1 { Ok(RuleModes::All) } else { Err(static_error("XTSE0550", "mode=\"#all\" goes alone")) };
        }
        let mut modes = Vec::new();
        for token in &tokens {
            let m = match *token {
                "#default" => self.default_mode(e)?,
                "#unnamed" => 0,
                t if t.starts_with('#') => return Err(static_error("XTSE0550", format!("{t} cannot be a template's mode"))),
                t => {
                    let name = self.qname(e, t)?;
                    self.mode_index(name)
                }
            };
            if modes.contains(&m) {
                return Err(static_error("XTSE0550", format!("mode=\"{list}\" names a mode twice")));
            }
            modes.push(m);
        }
        if modes.is_empty() {
            return Err(static_error("XTSE0550", "mode=\"\" names no mode"));
        }
        Ok(RuleModes::Some(modes))
    }

    /// An xsl:param of a template (section 9.2): in scope for the parameters after it and the body (XTSE0580 for a
    /// name twice, XTSE0010 for required="yes" with a default value).
    fn param(&mut self, e: u32, before: &[Param]) -> Result<Param, XPathError> {
        let Some(name) = self.owned(e, "name") else {
            return Err(static_error("XTSE0010", "xsl:param needs a name attribute"));
        };
        let name = self.qname(e, &name)?;
        if before.iter().any(|p| same_name(&p.name, &name)) {
            return Err(static_error("XTSE0580", format!("two parameters are named {}", name.local)));
        }
        let required = self.yes_no(e, "required", false)?;
        let tunnel = self.yes_no(e, "tunnel", false)?;
        let value = self.value(e)?;
        if required && (value.select.is_some() || !value.body.is_empty()) {
            return Err(static_error("XTSE0010", "a required parameter has no default value"));
        }
        let slot = self.frame_size;
        self.frame_size += 1;
        self.scope.push(Local { name: name.clone(), slot });
        Ok(Param { name, slot, value, required, tunnel })
    }

    /// The xsl:with-param children of e (section 10.1.1; XTSE0670 for a name twice); xsl:sort is to come, xsl:fallback
    /// is ignored.
    fn with_params(&mut self, e: u32) -> Result<Vec<WithParam>, XPathError> {
        let sorts = self.name(e).1 == "apply-templates";
        let mut params: Vec<WithParam> = Vec::new();
        for child in children(self.doc, e) {
            match self.doc.kind_of(child) {
                NodeKind::Element => match self.name(child) {
                    (XSLT_NAMESPACE, "with-param") => {
                        let Some(name) = self.owned(child, "name") else {
                            return Err(static_error("XTSE0010", "xsl:with-param needs a name attribute"));
                        };
                        let name = self.qname(child, &name)?;
                        let tunnel = self.yes_no(child, "tunnel", false)?;
                        if params.iter().any(|p| same_name(&p.name, &name)) {
                            return Err(static_error("XTSE0670", format!("two xsl:with-param elements are named {}", name.local)));
                        }
                        let value = self.value(child)?;
                        params.push(WithParam { name, tunnel, value });
                    }
                    (XSLT_NAMESPACE, "sort") if sorts => return Err(not_yet("xsl:sort")),
                    (XSLT_NAMESPACE, "fallback") => {}
                    (_, local) => return Err(static_error("XTSE0010", format!("{local} cannot be a child of xsl:{}", self.name(e).1))),
                },
                NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => {
                    return Err(static_error("XTSE0010", format!("xsl:{} holds no text", self.name(e).1)));
                }
                _ => {}
            }
        }
        Ok(params)
    }

    /// An xsl:template (section 6.4, 10.1): its parameters, its body, and with a match pattern its rules.
    fn template(&mut self, e: u32, index: usize) -> Result<Template, XPathError> {
        let name = self.attribute(e, "name").map(|n| self.qname(e, n)).transpose()?;
        let match_text = self.owned(e, "match");
        if name.is_none() && match_text.is_none() {
            return Err(static_error("XTSE0500", "xsl:template needs a match or a name attribute"));
        }
        if match_text.is_none() && (self.attribute(e, "mode").is_some() || self.attribute(e, "priority").is_some()) {
            return Err(static_error("XTSE0500", "xsl:template has a mode or a priority only with a match attribute"));
        }
        if let Some(text) = match_text {
            let alternatives = compile_pattern(&text, &self.static_context(e)?, &[])?;
            let modes = self.template_modes(e)?;
            match self.owned(e, "priority") {
                Some(p) => {
                    let priority = priority(&p)?;
                    let patterns = alternatives.into_iter().map(|(p, _)| p).collect();
                    self.rules.push((Rule { patterns, priority, template: index }, modes));
                }
                None => {
                    for (pattern, priority) in alternatives {
                        self.rules.push((Rule { patterns: vec![pattern], priority, template: index }, modes.clone()));
                    }
                }
            }
        }
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        self.scope.clear();
        self.frame_size = 0;
        let nodes = children(self.doc, e);
        let mut params: Vec<Param> = Vec::new();
        let mut rest = 0;
        let (mut context_use, mut context_as, mut context_seen) = (ContextUse::Optional, None, false);
        for (i, &n) in nodes.iter().enumerate() {
            match self.doc.kind_of(n) {
                NodeKind::Element if self.name(n) == (XSLT_NAMESPACE, "param") => {
                    let p = self.param(n, &params)?;
                    params.push(p);
                    rest = i + 1;
                }
                NodeKind::Element if self.name(n) == (XSLT_NAMESPACE, "context-item") => {
                    if context_seen || !params.is_empty() {
                        return Err(static_error("XTSE0010", "xsl:context-item is the first child of xsl:template, once"));
                    }
                    (context_use, context_as) = self.context_item(n, name.is_some())?;
                    context_seen = true;
                    rest = i + 1;
                }
                NodeKind::Element => break,
                NodeKind::Text if !self.doc.text_of(n).chars().all(xmlchars::is_whitespace) => break,
                _ => {}
            }
        }
        let body = self.body_of(e, &nodes[rest..])?;
        Ok(Template { name, params, body, as_type, context_use, context_as, frame_size: self.frame_size })
    }

    /// xsl:context-item (section 10.1.4): use (required, optional, absent; a template rule's only required, XTSE0020)
    /// and the item type as (not with absent, XTSE3088).
    fn context_item(&mut self, e: u32, named: bool) -> Result<(ContextUse, Option<crate::xpath::sequence_types::SeqTypeC>), XPathError> {
        let context_use = match self.attribute(e, "use").map(str::trim) {
            None | Some("optional") => ContextUse::Optional,
            Some("required") => ContextUse::Required,
            Some("absent") => ContextUse::Absent,
            Some(other) => return Err(static_error("XTSE0020", format!("use=\"{other}\" is not required, optional or absent"))),
        };
        if !named && self.attribute(e, "use").is_some() && context_use != ContextUse::Required {
            return Err(static_error("XTSE0020", "the xsl:context-item of a template rule can only be required"));
        }
        let as_type = match self.owned(e, "as") {
            Some(_) if context_use == ContextUse::Absent => return Err(static_error("XTSE3088", "xsl:context-item use=\"absent\" has no as")),
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        Ok((context_use, as_type))
    }

    /// Whether xml:space="preserve" is in effect at e.
    fn preserves_space(&self, e: u32) -> bool {
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            match self.attribute_in(x, XML_NAMESPACE, "space") {
                Some("preserve") => return true,
                Some("default") => return false,
                _ => {}
            }
            x = self.doc.parent_of(x);
        }
        false
    }

    /// Whether expand-text="yes" (or true, 1) is in effect at e.
    fn expands_text(&self, e: u32) -> bool {
        self.inherited(e, "expand-text").is_some_and(|v| matches!(v.trim(), "yes" | "true" | "1"))
    }

    /// Text of the stylesheet as an instruction: a text value template where expand-text is in effect at e.
    fn text_instruction(&mut self, e: u32, text: &str) -> Result<Instr, XPathError> {
        if self.expands_text(e) {
            let avt = self.avt(e, text)?;
            return Ok(Instr::TextTemplate(avt));
        }
        Ok(Instr::Text(text.to_owned()))
    }

    /// The sequence constructor that is parent's content. A variable it binds is in scope for the instructions after
    /// it, to the end of parent.
    fn body(&mut self, parent: u32) -> Result<Body, XPathError> {
        let mark = self.scope.len();
        let result = self.body_in_scope(parent);
        self.scope.truncate(mark);
        result
    }

    fn body_in_scope(&mut self, parent: u32) -> Result<Body, XPathError> {
        let nodes = children(self.doc, parent);
        self.body_of(parent, &nodes)
    }

    /// The sequence constructor of nodes, children of parent.
    fn body_of(&mut self, parent: u32, nodes: &[u32]) -> Result<Body, XPathError> {
        let mut out = Vec::new();
        for &child in nodes {
            match self.doc.kind_of(child) {
                NodeKind::Text => {
                    let text = self.doc.text_of(child).to_owned();
                    if text.chars().all(xmlchars::is_whitespace) && !self.preserves_space(parent) {
                        continue;
                    }
                    out.push(self.text_instruction(parent, &text)?);
                }
                NodeKind::Element => {
                    if self.name(child).0 == XSLT_NAMESPACE {
                        if let Some(instruction) = self.instruction(child)? {
                            out.push(instruction);
                        }
                    } else {
                        out.push(self.literal_element(child)?);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// An attribute's value as owned text (so the compiler may go on borrowing itself).
    fn owned(&self, e: u32, local: &str) -> Option<String> {
        self.attribute(e, local).map(str::to_owned)
    }

    /// The expression of a required attribute (XTSE0010 when it is missing).
    fn required_xpath(&mut self, e: u32, local: &str) -> Result<Expr, XPathError> {
        let Some(text) = self.owned(e, local) else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a {local} attribute", self.name(e).1)));
        };
        self.xpath(e, &text)
    }

    fn optional_xpath(&mut self, e: u32, local: &str) -> Result<Option<Expr>, XPathError> {
        self.owned(e, local).map(|s| self.xpath(e, &s)).transpose()
    }

    fn optional_avt(&mut self, e: u32, local: &str) -> Result<Option<Avt>, XPathError> {
        self.owned(e, local).map(|s| self.avt(e, &s)).transpose()
    }

    fn required_avt(&mut self, e: u32, local: &str) -> Result<Avt, XPathError> {
        let Some(text) = self.owned(e, local) else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a {local} attribute", self.name(e).1)));
        };
        self.avt(e, &text)
    }

    /// Simple content (section 5.7.2): the select attribute or the content, not both (code: the instruction's error).
    fn content(&mut self, e: u32, both: &str) -> Result<Content, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let separator = self.optional_avt(e, "separator")?;
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error(both, format!("xsl:{} has both a select attribute and content", self.name(e).1)));
        }
        Ok(Content { select, body, separator })
    }

    /// yes/no attribute (with its default): yes, true, 1 or no, false, 0 (XTSE0020 for anything else).
    fn yes_no(&self, e: u32, local: &str, default: bool) -> Result<bool, XPathError> {
        match self.attribute(e, local).map(str::trim) {
            None => Ok(default),
            Some("yes" | "true" | "1") => Ok(true),
            Some("no" | "false" | "0") => Ok(false),
            Some(other) => Err(static_error("XTSE0020", format!("{local}=\"{other}\" is not yes or no"))),
        }
    }

    /// An xsl:variable (section 9.3): its value compiled outside its own scope, then the name bound to a new slot.
    fn variable(&mut self, e: u32) -> Result<Instr, XPathError> {
        let Some(name) = self.owned(e, "name") else {
            return Err(static_error("XTSE0010", "xsl:variable needs a name attribute"));
        };
        let name = self.qname(e, &name)?;
        let value = self.value(e)?;
        let slot = self.frame_size;
        self.frame_size += 1;
        self.scope.push(Local { name, slot });
        Ok(Instr::Variable { slot, value })
    }

    /// A variable's or parameter's value: select or content (XTSE0620 for both), and as.
    fn value(&mut self, e: u32) -> Result<Value, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error("XTSE0620", "a variable has both a select attribute and content"));
        }
        Ok(Value { select, body, as_type, base_uri: self.base_uri.clone() })
    }

    /// An XSLT instruction (None for one that produces nothing, xsl:fallback).
    fn instruction(&mut self, e: u32) -> Result<Option<Instr>, XPathError> {
        let local = self.name(e).1.to_owned();
        Ok(Some(match local.as_str() {
            "value-of" => Instr::ValueOf(self.content(e, "XTSE0870")?),
            "text" => {
                let mut text = String::new();
                for child in children(self.doc, e) {
                    match self.doc.kind_of(child) {
                        NodeKind::Text => text.push_str(self.doc.text_of(child)),
                        NodeKind::Element => return Err(static_error("XTSE0010", "xsl:text holds text only")),
                        _ => {}
                    }
                }
                if text.is_empty() {
                    return Ok(None);
                }
                self.text_instruction(e, &text)?
            }
            "if" => {
                let test = self.required_xpath(e, "test")?;
                Instr::If { test, body: self.body(e)? }
            }
            "choose" => {
                let mut whens = Vec::new();
                let mut otherwise = None;
                for child in children(self.doc, e) {
                    match self.doc.kind_of(child) {
                        NodeKind::Element if self.name(child) == (XSLT_NAMESPACE, "when") && otherwise.is_none() => {
                            let test = self.required_xpath(child, "test")?;
                            whens.push((test, self.body(child)?));
                        }
                        NodeKind::Element if self.name(child) == (XSLT_NAMESPACE, "otherwise") && otherwise.is_none() => otherwise = Some(self.body(child)?),
                        NodeKind::Element => return Err(static_error("XTSE0010", "xsl:choose holds xsl:when elements, then at most one xsl:otherwise")),
                        NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => {
                            return Err(static_error("XTSE0010", "xsl:choose holds no text"));
                        }
                        _ => {}
                    }
                }
                if whens.is_empty() {
                    return Err(static_error("XTSE0010", "xsl:choose needs at least one xsl:when"));
                }
                Instr::Choose { whens, otherwise }
            }
            "for-each" => {
                let select = self.required_xpath(e, "select")?;
                let first = children(self.doc, e).into_iter().find(|&c| self.doc.kind_of(c) == NodeKind::Element);
                if first.is_some_and(|c| self.name(c) == (XSLT_NAMESPACE, "sort")) {
                    return Err(not_yet("xsl:sort"));
                }
                Instr::ForEach { select, body: self.body(e)? }
            }
            "variable" => self.variable(e)?,
            "copy-of" => {
                let select = self.required_xpath(e, "select")?;
                Instr::CopyOf { select, copy_namespaces: self.yes_no(e, "copy-namespaces", true)? }
            }
            "copy" => {
                let select = self.optional_xpath(e, "select")?;
                let copy_namespaces = self.yes_no(e, "copy-namespaces", true)?;
                Instr::Copy { select, copy_namespaces, body: self.body(e)? }
            }
            "element" => {
                let name = self.required_avt(e, "name")?;
                let namespace = self.optional_avt(e, "namespace")?;
                let bindings = self.bindings(e);
                Instr::ComputedElement { name, namespace, bindings, body: self.body(e)? }
            }
            "attribute" => {
                let name = self.required_avt(e, "name")?;
                let namespace = self.optional_avt(e, "namespace")?;
                let bindings = self.bindings(e);
                Instr::ComputedAttribute { name, namespace, bindings, value: self.content(e, "XTSE0840")? }
            }
            "comment" => Instr::Comment(self.content(e, "XTSE0940")?),
            "processing-instruction" => {
                let name = self.required_avt(e, "name")?;
                Instr::ProcessingInstruction { name, value: self.content(e, "XTSE0880")? }
            }
            "namespace" => {
                let name = self.required_avt(e, "name")?;
                Instr::Namespace { name, value: self.content(e, "XTSE0910")? }
            }
            "document" => Instr::Document(self.body(e)?),
            "message" => {
                let terminate = self.optional_avt(e, "terminate")?;
                let error_code = self.optional_avt(e, "error-code")?;
                let bindings = self.bindings(e);
                Instr::Message { value: self.content(e, "XTSE0010")?, terminate, error_code, bindings }
            }
            "sequence" => {
                let select = self.attribute(e, "select").unwrap_or("()").to_owned();
                Instr::Sequence(self.xpath(e, &select)?)
            }
            "apply-templates" => {
                let select = match self.owned(e, "select") {
                    Some(s) => self.xpath(e, &s)?,
                    None => self.xpath(e, "child::node()")?,
                };
                let mode_text = self.owned(e, "mode");
                let mode = match mode_text.as_deref().map(str::trim) {
                    None | Some("#default") => ModeRef::Mode(self.default_mode(e)?),
                    Some("#current") => ModeRef::Current,
                    Some("#unnamed") => ModeRef::Mode(0),
                    Some(q) => {
                        let name = self.qname(e, q)?;
                        ModeRef::Mode(self.mode_index(name))
                    }
                };
                Instr::ApplyTemplates { select, mode, params: self.with_params(e)? }
            }
            "call-template" => {
                let Some(name) = self.owned(e, "name") else {
                    return Err(static_error("XTSE0010", "xsl:call-template needs a name attribute"));
                };
                let name = self.qname(e, &name)?;
                let Some(template) = self.template_names.iter().find(|(n, _)| same_name(n, &name)).map(|(_, i)| *i) else {
                    return Err(static_error("XTSE0650", format!("there is no template named {}", name.local)));
                };
                let params = self.with_params(e)?;
                self.calls.push((template, params.iter().filter(|p| !p.tunnel).map(|p| p.name.clone()).collect()));
                Instr::CallTemplate { template, params }
            }
            "next-match" => Instr::NextMatch { params: self.with_params(e)? },
            "fallback" => return Ok(None),
            i if INSTRUCTIONS_TO_COME.contains(&i) => return Err(not_yet(&format!("xsl:{i}"))),
            _ => return Err(static_error("XTSE0010", format!("xsl:{local} is not an instruction"))),
        }))
    }

    /// A literal result element (section 11.1): its name, the namespace nodes it copies (those in scope but the
    /// XSLT namespace and the ones [xsl:]exclude-result-prefixes names), its attributes (value templates) but the
    /// xsl: ones.
    fn literal_element(&mut self, e: u32) -> Result<Instr, XPathError> {
        let names = self.doc.names();
        let n = self.doc.name_of(e);
        let name = OutName { prefix: names.prefix(n.prefix).to_owned(), uri: names.uri(n.fp).to_owned(), local: names.local(n.fp).to_owned() };
        let excluded = self.excluded_uris(e)?;
        let namespaces = self
            .bindings(e)
            .into_iter()
            .filter(|(_, u)| u != XSLT_NAMESPACE && !excluded.contains(u))
            .map(|(prefix, uri)| NamespaceDecl { prefix, uri })
            .collect();
        let mut attributes = Vec::new();
        let first = self.doc.first_attribute_of(e);
        for a in first..first + self.doc.attribute_count_of(e) {
            let an = self.doc.attribute_name(a);
            let uri = self.doc.names().uri(an.fp).to_owned();
            if uri == XSLT_NAMESPACE {
                continue;
            }
            let aname = OutName { prefix: self.doc.names().prefix(an.prefix).to_owned(), uri, local: self.doc.names().local(an.fp).to_owned() };
            let value = self.doc.attribute_value(a).to_owned();
            attributes.push((aname, self.avt(e, &value)?));
        }
        let body = self.body(e)?;
        Ok(Instr::Element { name, namespaces, attributes, body })
    }

    /// The namespace URIs [xsl:]exclude-result-prefixes excludes at e (on e and its ancestors): #all is every
    /// namespace in scope there, #default the default one (XTSE0808 for a prefix not declared).
    fn excluded_uris(&self, e: u32) -> Result<Vec<String>, XPathError> {
        let mut out = Vec::new();
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            let list = if self.name(x).0 == XSLT_NAMESPACE { self.attribute(x, "exclude-result-prefixes") } else { self.xsl_attribute(x, "exclude-result-prefixes") };
            if let Some(list) = list {
                let bindings = self.bindings(x);
                for token in list.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
                    match token {
                        "#all" => out.extend(bindings.iter().map(|(_, u)| u.clone())),
                        "#default" => match bindings.iter().find(|(p, _)| p.is_empty()) {
                            Some((_, u)) => out.push(u.clone()),
                            None => return Err(static_error("XTSE0809", "#default is excluded where there is no default namespace")),
                        },
                        p => match bindings.iter().find(|(q, _)| q == p) {
                            Some((_, u)) => out.push(u.clone()),
                            None => return Err(static_error("XTSE0808", format!("the excluded prefix {p} is not declared"))),
                        },
                    }
                }
            }
            x = self.doc.parent_of(x);
        }
        Ok(out)
    }

    /// The XPath static context at e (section 5.4).
    fn static_context(&self, e: u32) -> Result<StaticContext, XPathError> {
        let mut sc = StaticContext::default();
        sc.namespaces.clear();
        for (prefix, uri) in self.bindings(e) {
            if !prefix.is_empty() {
                sc.namespaces.insert(prefix, uri);
            }
        }
        sc.default_element_namespace = self.inherited(e, "xpath-default-namespace").unwrap_or("").trim().to_owned();
        sc.base_uri.clone_from(&self.base_uri);
        sc.functions = Some(super::functions::library());
        if let Some(list) = self.inherited(e, "default-collation") {
            let known = list.split(xmlchars::is_whitespace).find(|u| *u == CODEPOINT || *u == HTML_ASCII_CASE_INSENSITIVE || u.starts_with(UCA));
            match known {
                Some(uri) => sc.default_collation = uri.to_owned(),
                None => return Err(static_error("XTSE0125", format!("[xsl:]default-collation names no collation this processor knows: {list}"))),
            }
        }
        Ok(sc)
    }

    /// The XPath expression text written at e, compiled in e's static context with the variables in scope.
    fn xpath(&mut self, e: u32, text: &str) -> Result<Expr, XPathError> {
        let mut sc = self.static_context(e)?;
        let mut vars = Vec::new();
        for local in self.scope.iter().rev() {
            sc.variables.push(local.name.clone());
            vars.push(VarRef::Local(local.slot));
        }
        let xpath = compile_xpath(text, &sc)?;
        Ok(Expr { xpath, vars })
    }

    /// An attribute value template written at e (section 5.6): {expr} parts and fixed parts, {{ and }} for braces
    /// (XTSE0350 for a { without its }, XTSE0370 for a } alone). An expression ends at the } that closes it, string
    /// literals, comments and nested braces (map and function constructors) skipped.
    fn avt(&mut self, e: u32, text: &str) -> Result<Avt, XPathError> {
        let chars: Vec<char> = text.chars().collect();
        let mut parts = Vec::new();
        let mut fixed = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '{' if chars.get(i + 1) == Some(&'{') => {
                    fixed.push('{');
                    i += 2;
                }
                '{' => {
                    let end = expression_end(&chars, i + 1).ok_or_else(|| static_error("XTSE0350", format!("a {{ without its }} in \"{text}\"")))?;
                    if !fixed.is_empty() {
                        parts.push(AvtPart::Text(std::mem::take(&mut fixed)));
                    }
                    let expression: String = chars[i + 1..end].iter().collect();
                    let expression = if expression.trim().is_empty() { "()".to_owned() } else { expression };
                    parts.push(AvtPart::Expr(self.xpath(e, &expression)?));
                    i = end + 1;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    fixed.push('}');
                    i += 2;
                }
                '}' => return Err(static_error("XTSE0370", format!("a }} that closes nothing in \"{text}\""))),
                c => {
                    fixed.push(c);
                    i += 1;
                }
            }
        }
        if !fixed.is_empty() {
            parts.push(AvtPart::Text(fixed));
        }
        Ok(Avt(parts))
    }
}

/// The index of the } that ends the expression beginning at start (string literals, comments and nested braces
/// skipped); None when there is none.
fn expression_end(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            q @ ('\'' | '"') => {
                i += 1;
                loop {
                    let c = *chars.get(i)?;
                    i += 1;
                    if c == q {
                        if chars.get(i) == Some(&q) {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                }
                continue;
            }
            '(' if chars.get(i + 1) == Some(&':') => {
                let mut nesting = 1usize;
                i += 2;
                while nesting > 0 {
                    if chars.get(i) == Some(&'(') && chars.get(i + 1) == Some(&':') {
                        nesting += 1;
                        i += 2;
                    } else if chars.get(i) == Some(&':') && chars.get(i + 1) == Some(&')') {
                        nesting -= 1;
                        i += 2;
                    } else {
                        chars.get(i)?;
                        i += 1;
                    }
                }
                continue;
            }
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}
