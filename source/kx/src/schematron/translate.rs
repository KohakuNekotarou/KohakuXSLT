//! A prepared schema translated into an XSLT stylesheet's tree (ISO Schematron's XSLT query bindings): one mode for
//! each active pattern and one template rule for each of its rules, the earlier rule at the higher priority, so that
//! of a pattern's rules only the first whose context a node matches fires for it; the validation walks every node of
//! the document (its attributes, text, comments and processing instructions too) in each pattern's mode once.
//! Each element of the stylesheet that comes from the schema is given a line of its own (Translation::lines says
//! which file and line of the schema it stands for), so that an error in an expression names the schema's place.

use std::collections::HashMap;
use std::sync::Arc;

use super::model::{El, Kid, XML_NAMESPACE};
use super::prepare::{active_patterns, schema_error};
use super::{Binding, Files, INTERNAL_NAMESPACE, SCHEMATRON_NAMESPACE as SCH, SVRL_NAMESPACE};
use crate::core::error::XPathError;
use crate::tree::{Document, TreeBuilder};
use crate::xml::{Name, NamespaceDecl, Receiver};
use crate::xslt::XSLT_NAMESPACE as XSL;

pub(crate) const INTERNAL_PREFIX: &str = "kxsch";

/// The XSLT declarations a schema may hold (ISO Schematron lets foreign elements in; of XSLT's, only these, which
/// write nothing and end nothing).
const DECLARATIONS: &[&str] = &["function", "key", "variable", "param", "accumulator", "decimal-format"];

pub(crate) struct Translation {
    pub doc: Arc<Document>,
    /// Line n of the stylesheet (1-based) is (file, line) of the schema at lines[n - 1].
    pub lines: Vec<(u32, u32)>,
    pub phase: String,
}

struct Out {
    b: TreeBuilder,
    lines: Vec<(u32, u32)>,
}

impl Out {
    fn line(&mut self, at: Option<&El>) {
        if let Some(e) = at
            && e.line != 0
        {
            self.lines.push((e.file, e.line));
            self.b.element_line(self.lines.len() as u32);
        }
    }

    fn open(&mut self, prefix: &str, uri: &str, local: &str, ns: &[NamespaceDecl], attrs: &[(&str, &str, &str, &str)], at: Option<&El>) {
        self.line(at);
        self.b.start_element(Name { prefix, uri, local }, ns);
        for (p, u, l, v) in attrs {
            self.b.attribute(Name { prefix: p, uri: u, local: l }, v, 0);
        }
        self.b.end_start_tag();
    }

    /// An XSLT element whose attributes are in no namespace.
    fn xsl(&mut self, local: &str, attrs: &[(&str, &str)], at: Option<&El>) {
        let attrs: Vec<(&str, &str, &str, &str)> = attrs.iter().map(|(l, v)| ("", "", *l, *v)).collect();
        self.open("xsl", XSL, local, &[], &attrs, at);
    }

    fn svrl(&mut self, local: &str, attrs: &[(&str, &str)]) {
        let attrs: Vec<(&str, &str, &str, &str)> = attrs.iter().map(|(l, v)| ("", "", *l, *v)).collect();
        self.open("svrl", SVRL_NAMESPACE, local, &[], &attrs, None);
    }

    fn text(&mut self, text: &str) {
        self.b.characters(text);
    }

    /// Text that is to stay as it is, white space too.
    fn xsl_text(&mut self, text: &str) {
        if !text.is_empty() {
            self.xsl("text", &[], None);
            self.text(text);
            self.close();
        }
    }

    fn close(&mut self) {
        self.b.end_element();
    }
}

/// value written into an attribute value template as itself.
fn literal(value: &str) -> String {
    value.replace('{', "{{").replace('}', "}}")
}

fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Tx<'a> {
    out: Out,
    files: &'a Files,
    binding: Binding,
    root_base: Arc<str>,
    diagnostics: HashMap<String, &'a El>,
    properties: HashMap<String, &'a El>,
}

/// The stylesheet that validates against schema (prepared) in phase.
pub(crate) fn translate(schema: &El, files: &Files, binding: Binding, phase: Option<&str>) -> Result<Translation, XPathError> {
    let (phase, chosen, active) = active_patterns(schema, phase, files)?;
    let patterns: Vec<&El> = schema.children(SCH, "pattern").collect();
    let active: Vec<&El> = active.into_iter().map(|i| patterns[i]).collect();
    let mut tx = Tx { out: Out { b: TreeBuilder::default(), lines: Vec::new() }, files, binding, root_base: schema.base.clone(), diagnostics: HashMap::new(), properties: HashMap::new() };
    tx.check_schema(schema)?;
    for d in schema.children(SCH, "diagnostics").flat_map(|d| d.children(SCH, "diagnostic")) {
        let Some(id) = d.attr("id") else {
            return Err(schema_error(files, d, "sch:diagnostic needs an id"));
        };
        if tx.diagnostics.insert(id.to_owned(), d).is_some() {
            return Err(schema_error(files, d, format!("two diagnostics have the id \"{id}\"")));
        }
    }
    for p in schema.children(SCH, "properties").flat_map(|d| d.children(SCH, "property")) {
        let Some(id) = p.attr("id") else {
            return Err(schema_error(files, p, "sch:property needs an id"));
        };
        if tx.properties.insert(id.to_owned(), p).is_some() {
            return Err(schema_error(files, p, format!("two properties have the id \"{id}\"")));
        }
    }
    // The namespaces the expressions use: the schema's sch:ns.
    let mut ns = vec![
        NamespaceDecl { prefix: "xsl".into(), uri: XSL.into() },
        NamespaceDecl { prefix: "svrl".into(), uri: SVRL_NAMESPACE.into() },
        NamespaceDecl { prefix: INTERNAL_PREFIX.into(), uri: INTERNAL_NAMESPACE.into() },
    ];
    let mut prefixes: Vec<(String, String)> = Vec::new();
    for n in schema.children(SCH, "ns") {
        let (Some(prefix), Some(uri)) = (n.attr("prefix"), n.attr("uri")) else {
            return Err(schema_error(files, n, "sch:ns needs a prefix and a uri"));
        };
        let (prefix, uri) = (prefix.trim(), uri.trim());
        if !crate::core::xmlchars::is_ncname(prefix) || prefix == "xml" || prefix == "xmlns" {
            return Err(schema_error(files, n, format!("sch:ns prefix=\"{prefix}\" is not a prefix that can be declared")));
        }
        if let Some(fixed) = ns.iter().find(|d| d.prefix == prefix) {
            if fixed.uri != uri {
                return Err(schema_error(files, n, format!("the prefix \"{prefix}\" is {} here; sch:ns cannot bind it to {uri}", fixed.uri)));
            }
            if !prefixes.iter().any(|(p, _)| p == prefix) {
                prefixes.push((prefix.to_owned(), uri.to_owned()));
            }
            continue;
        }
        ns.push(NamespaceDecl { prefix: prefix.to_owned(), uri: uri.to_owned() });
        prefixes.push((prefix.to_owned(), uri.to_owned()));
    }
    tx.out.b.start_document(&schema.base);
    let base = schema.base.to_string();
    tx.out.open("xsl", XSL, "stylesheet", &ns, &[("", "", "version", "3.0"), ("", "", "exclude-result-prefixes", "#all"), ("xml", XML_NAMESPACE, "base", &base)], Some(schema));
    tx.out.xsl("output", &[("method", "xml"), ("indent", "yes")], None);
    tx.out.close();
    for (i, _) in active.iter().enumerate() {
        let mode = format!("{INTERNAL_PREFIX}:p{i}");
        tx.out.xsl("mode", &[("name", &mode), ("on-no-match", "deep-skip")], None);
        tx.out.close();
        // A node no rule matches is not looked into (every node is selected once by the pattern's
        // apply-templates); deep-skip alone would process a document node's children (XSLT 3.0 section 6.7.1).
        tx.out.xsl("template", &[("match", "document-node() | node() | @*"), ("mode", &mode), ("priority", "-1")], None);
        tx.out.close();
    }
    // The schema's XSLT declarations.
    for e in schema.elements() {
        if e.uri == XSL {
            tx.declaration(e)?;
        }
    }
    // Variables: the schema's are parameters (a host may give them); the phase's and the active patterns' are
    // global variables (ISO Schematron: a pattern's variables are seen by the whole schema).
    let mut globals: Vec<(&str, &El)> = Vec::new();
    let lets = schema.children(SCH, "let").map(|l| (true, l));
    let phase_lets = chosen.into_iter().flat_map(|p| p.children(SCH, "let")).map(|l| (false, l));
    let pattern_lets = active.iter().flat_map(|p| p.children(SCH, "let")).map(|l| (false, l));
    for (parameter, l) in lets.chain(phase_lets).chain(pattern_lets) {
        let name = l.attr("name").unwrap_or_default().trim();
        if let Some((_, first)) = globals.iter().find(|(n, _)| *n == name) {
            return Err(schema_error(files, l, format!("two variables of the schema, its phase or its active patterns are named \"{name}\" (the other at line {})", first.line)));
        }
        globals.push((name, l));
        tx.variable(l, if parameter { "param" } else { "variable" })?;
    }
    tx.main(schema, &phase, &prefixes, &active)?;
    for (i, p) in active.iter().enumerate() {
        tx.pattern_rules(p, i)?;
    }
    tx.out.close();
    tx.out.b.end_document();
    let Out { b, lines } = tx.out;
    let doc = b.take().map_err(|e| XPathError::new(e.code, e.message.clone()))?;
    Ok(Translation { doc, lines, phase })
}

impl Tx<'_> {
    fn err(&self, e: &El, message: impl Into<String>) -> XPathError {
        schema_error(self.files, e, message)
    }

    /// The attributes an element with expressions from e is given: its base URI when it is not the schema's, and
    /// version 1.0 for the xslt binding (XPath 1.0 compatibility mode).
    fn expression_attrs(&self, e: &El, own: bool) -> Vec<(String, String)> {
        let mut attrs = Vec::new();
        if *e.base != *self.root_base {
            attrs.push(("xml:base".to_owned(), e.base.to_string()));
        }
        if own && self.binding == Binding::Xslt {
            attrs.push(("version".to_owned(), "1.0".to_owned()));
        }
        attrs
    }

    /// An XSLT element made from schema element e, with attrs, and the base URI and version expression_attrs gives.
    fn xsl_from(&mut self, local: &str, attrs: &[(&str, &str)], e: &El, version: bool) {
        let extra = self.expression_attrs(e, version);
        let mut all: Vec<(&str, &str, &str, &str)> = attrs.iter().map(|(l, v)| ("", "", *l, *v)).collect();
        for (n, v) in &extra {
            if n == "xml:base" {
                all.push(("xml", XML_NAMESPACE, "base", v));
            } else {
                all.push(("", "", n, v));
            }
        }
        self.out.open("xsl", XSL, local, &[], &all, Some(e));
    }

    /// The schema's own element names: which sch: elements may stand where.
    fn check_schema(&self, schema: &El) -> Result<(), XPathError> {
        if let Some(e) = schema.elements().find(|e| e.uri == SCH && !matches!(e.local.as_str(), "title" | "ns" | "p" | "let" | "phase" | "pattern" | "diagnostics" | "properties")) {
            return Err(self.err(e, format!("sch:{} cannot stand in sch:schema", e.local)));
        }
        for p in schema.children(SCH, "phase") {
            if p.attr("id").is_none() {
                return Err(self.err(p, "sch:phase needs an id"));
            }
            self.only(p, &["p", "let", "active"])?;
        }
        for d in schema.children(SCH, "diagnostics") {
            self.only(d, &["diagnostic"])?;
        }
        for d in schema.children(SCH, "properties") {
            self.only(d, &["property"])?;
        }
        Ok(())
    }

    /// e holds of the sch: elements only those named allowed, and of XSLT's none.
    fn only(&self, e: &El, allowed: &[&str]) -> Result<(), XPathError> {
        for c in e.elements() {
            if c.uri == SCH && !allowed.contains(&c.local.as_str()) {
                return Err(self.err(c, format!("sch:{} cannot stand in sch:{}", c.local, e.local)));
            }
            if c.uri == XSL {
                return Err(self.err(c, format!("xsl:{} cannot stand in sch:{} (XSLT declarations go in sch:schema)", c.local, e.local)));
            }
        }
        Ok(())
    }

    /// An XSLT declaration of the schema, copied.
    fn declaration(&mut self, e: &El) -> Result<(), XPathError> {
        if !DECLARATIONS.contains(&e.local.as_str()) {
            return Err(self.err(e, format!("xsl:{} cannot stand in a schema: of XSLT's elements a schema holds only the declarations xsl:{}", e.local, DECLARATIONS.join(", xsl:"))));
        }
        self.check_copied(e)?;
        self.copy(e, true, self.binding == Binding::Xslt && e.attr("version").is_none())
    }

    /// No instruction that writes a result document is copied (a schema writes nothing).
    fn check_copied(&self, e: &El) -> Result<(), XPathError> {
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if x.uri == XSL && x.local == "result-document" {
                return Err(self.err(x, "xsl:result-document cannot stand in a schema: validation writes nothing"));
            }
            stack.extend(x.elements());
        }
        Ok(())
    }

    /// e copied as it is written (top: the copy's outermost element, which is given its base URI when it is not the
    /// schema's, and version 1.0 when version). Elements in no XSLT namespace become literal result elements: their
    /// attributes are written so that they stay as they are, unless they are inside an XSLT element. The schema's
    /// elements nest at most model::MAX_DEPTH deep, so the recursion is bounded.
    fn copy(&mut self, e: &El, top: bool, version: bool) -> Result<(), XPathError> {
        self.copy_in(e, top, version, e.uri == XSL);
        Ok(())
    }

    fn copy_in(&mut self, x: &El, top: bool, version: bool, in_xslt: bool) {
        let ns: Vec<NamespaceDecl> = x.ns.iter().map(|(p, u)| NamespaceDecl { prefix: p.clone(), uri: u.clone() }).collect();
        let values: Vec<String> = x.attrs.iter().map(|a| if !in_xslt && a.uri != XML_NAMESPACE { literal(&a.value) } else { a.value.clone() }).collect();
        let mut attrs: Vec<(&str, &str, &str, &str)> = x.attrs.iter().zip(&values).map(|(a, v)| (a.prefix.as_str(), a.uri.as_str(), a.local.as_str(), v.as_str())).collect();
        let base = x.base.to_string();
        if top && *x.base != *self.root_base && x.attr_ns(XML_NAMESPACE, "base").is_none() {
            attrs.push(("xml", XML_NAMESPACE, "base", &base));
        }
        if version {
            attrs.push(("", "", "version", "1.0"));
        }
        self.out.open(&x.prefix, &x.uri, &x.local, &ns, &attrs, Some(x));
        for k in &x.kids {
            match k {
                Kid::Text(t) => self.out.text(t),
                Kid::El(c) => self.copy_in(c, false, false, in_xslt || c.uri == XSL),
            }
        }
        self.out.close();
    }

    /// A variable (sch:let) as xsl:param or xsl:variable: its value the expression value or, with none, what it holds.
    fn variable(&mut self, l: &El, local: &str) -> Result<(), XPathError> {
        let Some(name) = l.attr("name").map(str::trim).filter(|n| !n.is_empty()) else {
            return Err(self.err(l, "sch:let needs a name"));
        };
        let value = l.attr("value");
        let has_content = l.elements().next().is_some();
        if value.is_some() && has_content {
            return Err(self.err(l, format!("sch:let \"{name}\" has both a value and content")));
        }
        if value.is_none() && !has_content {
            return Err(self.err(l, format!("sch:let \"{name}\" has no value")));
        }
        let mut attrs = vec![("name", name)];
        if let Some(v) = value {
            attrs.push(("select", v));
        }
        if let Some(t) = l.attr("as") {
            attrs.push(("as", t));
        }
        self.xsl_from(local, &attrs, l, true);
        for k in &l.kids {
            match k {
                Kid::El(c) if c.uri == SCH => return Err(self.err(c, format!("sch:{} cannot stand in sch:let", c.local))),
                Kid::El(c) => {
                    self.check_copied(c)?;
                    self.copy(c, false, false)?;
                }
                Kid::Text(t) if !t.trim().is_empty() => self.out.xsl_text(t),
                Kid::Text(_) => {}
            }
        }
        self.out.close();
        Ok(())
    }

    /// The template the validation starts at: the report's outermost element, and each active pattern applied to
    /// every node of its documents.
    fn main(&mut self, schema: &El, phase: &str, prefixes: &[(String, String)], active: &[&El]) -> Result<(), XPathError> {
        self.out.xsl("template", &[("match", "/")], None);
        let mut attrs: Vec<(String, String)> = Vec::new();
        if let Some(t) = schema.children(SCH, "title").next() {
            attrs.push(("title".into(), literal(&normalized(&t.string_value()))));
        }
        attrs.push(("phase".into(), literal(phase)));
        if let Some(v) = schema.attr("schemaVersion") {
            attrs.push(("schemaVersion".into(), literal(v)));
        }
        let attrs_ref: Vec<(&str, &str)> = attrs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        self.out.svrl("schematron-output", &attrs_ref);
        for p in schema.children(SCH, "p") {
            self.human_text(p)?;
        }
        for (prefix, uri) in prefixes {
            self.out.svrl("ns-prefix-in-attribute-values", &[("prefix", &literal(prefix)), ("uri", &literal(uri))]);
            self.out.close();
        }
        for (i, p) in active.iter().enumerate() {
            self.only(p, &["title", "p", "let", "rule"])?;
            match p.attr("documents") {
                Some(d) => {
                    let select = format!("document({d})");
                    self.xsl_from("for-each", &[("select", &select)], p, true);
                }
                None => self.out.xsl("for-each", &[("select", ".")], None),
            }
            let mut attrs: Vec<(String, String)> = Vec::new();
            if let Some(id) = p.attr("id") {
                attrs.push(("id".into(), literal(id)));
            }
            if let Some(t) = p.children(SCH, "title").next() {
                attrs.push(("name".into(), literal(&normalized(&t.string_value()))));
            }
            if let Some(r) = p.attr("role") {
                attrs.push(("role".into(), literal(r)));
            }
            let attrs_ref: Vec<(&str, &str)> = attrs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            self.out.svrl("active-pattern", &attrs_ref);
            self.out.xsl("if", &[("test", "string(document-uri(.))")], None);
            self.out.xsl("attribute", &[("name", "documents"), ("select", "document-uri(.)")], None);
            self.out.close();
            self.out.close();
            self.out.close();
            let mode = format!("{INTERNAL_PREFIX}:p{i}");
            self.out.xsl("apply-templates", &[("select", ". | descendant::node() | descendant::*/@*"), ("mode", &mode)], None);
            self.out.close();
            self.out.close();
        }
        self.out.close();
        self.out.close();
        Ok(())
    }

    /// The template rules of pattern p, active as the i-th.
    fn pattern_rules(&mut self, p: &El, i: usize) -> Result<(), XPathError> {
        let rules: Vec<&El> = p.children(SCH, "rule").collect();
        let mode = format!("{INTERNAL_PREFIX}:p{i}");
        for (j, r) in rules.iter().enumerate() {
            let Some(context) = r.attr("context").filter(|c| !c.trim().is_empty()) else {
                return Err(self.err(r, "sch:rule needs a context (or is abstract, with an id)"));
            };
            self.only(r, &["let", "assert", "report", "p"])?;
            let priority = (rules.len() - j).to_string();
            self.xsl_from("template", &[("match", context), ("mode", &mode), ("priority", &priority)], r, true);
            for l in r.children(SCH, "let") {
                self.variable(l, "variable")?;
            }
            let mut attrs: Vec<(String, String)> = Vec::new();
            if let Some(id) = r.attr("id") {
                attrs.push(("id".into(), literal(id)));
            }
            attrs.push(("context".into(), literal(context)));
            for a in ["role", "flag"] {
                if let Some(v) = r.attr(a) {
                    attrs.push((a.into(), literal(v)));
                }
            }
            let attrs_ref: Vec<(&str, &str)> = attrs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            self.out.svrl("fired-rule", &attrs_ref);
            self.out.close();
            for a in r.elements().filter(|e| e.is(SCH, "assert") || e.is(SCH, "report")) {
                self.check(a, r)?;
            }
            self.out.close();
        }
        Ok(())
    }

    /// An assertion (sch:assert: reported when test is false) or a report (sch:report: when test is true).
    fn check(&mut self, a: &El, rule: &El) -> Result<(), XPathError> {
        let Some(test) = a.attr("test").filter(|t| !t.trim().is_empty()) else {
            return Err(self.err(a, format!("sch:{} needs a test", a.local)));
        };
        let assert = a.local == "assert";
        // An error in the test is placed at xsl:choose by the compiler: it stands on the assertion's line too.
        self.out.xsl("choose", &[], Some(a));
        self.xsl_from("when", &[("test", test)], a, false);
        if assert {
            self.out.close();
            self.out.xsl("otherwise", &[], Some(a));
        }
        // The node reported: the subject's first node (the assertion's subject, else the rule's), else the context.
        let subject = a.attr("subject").or_else(|| rule.attr("subject"));
        match subject {
            Some(s) => {
                let at = if a.attr("subject").is_some() { a } else { rule };
                self.xsl_from("variable", &[("name", "kxsch:subject"), ("select", s)], at, false);
                self.out.close();
                self.out.xsl("variable", &[("name", "kxsch:at"), ("select", "($kxsch:subject[. instance of node()], .)[1]")], None);
                self.out.close();
            }
            None => {
                self.out.xsl("variable", &[("name", "kxsch:at"), ("select", ".")], None);
                self.out.close();
            }
        }
        let mut attrs: Vec<(String, String)> = Vec::new();
        if let Some(id) = a.attr("id") {
            attrs.push(("id".into(), literal(id)));
        }
        attrs.push(("test".into(), literal(test)));
        for n in ["role", "flag"] {
            if let Some(v) = a.attr(n) {
                attrs.push((n.into(), literal(v)));
            }
        }
        let attrs_ref: Vec<(&str, &str)> = attrs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        self.out.svrl(if assert { "failed-assert" } else { "successful-report" }, &attrs_ref);
        self.out.xsl("attribute", &[("name", "location"), ("select", "path($kxsch:at)")], None);
        self.out.close();
        self.out.xsl("attribute", &[("name", "kxsch:node"), ("select", "generate-id($kxsch:at)")], None);
        self.out.close();
        self.out.xsl("attribute", &[("name", "kxsch:document"), ("select", "string(document-uri(root($kxsch:at)))")], None);
        self.out.close();
        // The rule's role is what the report's own does not say: kept apart, for the count of errors and warnings.
        if a.attr("role").is_none()
            && let Some(r) = rule.attr("role")
        {
            self.out.xsl("attribute", &[("name", "kxsch:role")], None);
            self.out.xsl_text(r);
            self.out.close();
        }
        for id in a.attr("diagnostics").unwrap_or_default().split_whitespace() {
            let Some(d) = self.diagnostics.get(id).copied() else {
                return Err(self.err(a, format!("diagnostics=\"{id}\" names no sch:diagnostic")));
            };
            self.out.svrl("diagnostic-reference", &[("diagnostic", &literal(id))]);
            self.human_text(d)?;
            self.out.close();
        }
        for id in a.attr("properties").unwrap_or_default().split_whitespace() {
            let Some(p) = self.properties.get(id).copied() else {
                return Err(self.err(a, format!("properties=\"{id}\" names no sch:property")));
            };
            let mut attrs: Vec<(String, String)> = vec![("property".into(), literal(id))];
            for n in ["role", "scheme"] {
                if let Some(v) = p.attr(n) {
                    attrs.push((n.into(), literal(v)));
                }
            }
            let attrs_ref: Vec<(&str, &str)> = attrs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            self.out.svrl("property-reference", &attrs_ref);
            self.human_text(p)?;
            self.out.close();
        }
        self.human_text(a)?;
        self.out.close();
        self.out.close();
        self.out.close();
        Ok(())
    }

    /// svrl:text holding e's text (with its xml:lang, see, icon and fpi).
    fn human_text(&mut self, e: &El) -> Result<(), XPathError> {
        let mut attrs: Vec<(&str, &str, &str, String)> = Vec::new();
        for n in ["see", "icon", "fpi"] {
            if let Some(v) = e.attr(n) {
                attrs.push(("", "", n, literal(v)));
            }
        }
        for n in ["lang", "space"] {
            if let Some(v) = e.attr_ns(XML_NAMESPACE, n) {
                attrs.push(("xml", XML_NAMESPACE, n, literal(v)));
            }
        }
        let attrs: Vec<(&str, &str, &str, &str)> = attrs.iter().map(|(p, u, l, v)| (*p, *u, *l, v.as_str())).collect();
        self.out.open("svrl", SVRL_NAMESPACE, "text", &[], &attrs, None);
        self.rich(e)?;
        self.out.close();
        Ok(())
    }

    /// The text e holds, with sch:value-of and sch:name evaluated and sch:emph, sch:dir and sch:span as SVRL's.
    fn rich(&mut self, e: &El) -> Result<(), XPathError> {
        for k in &e.kids {
            match k {
                Kid::Text(t) => self.out.xsl_text(t),
                Kid::El(c) if c.uri == SCH => match c.local.as_str() {
                    "value-of" => {
                        let Some(select) = c.attr("select").filter(|s| !s.trim().is_empty()) else {
                            return Err(self.err(c, "sch:value-of needs a select"));
                        };
                        self.xsl_from("value-of", &[("select", select)], c, false);
                        self.out.close();
                    }
                    "name" => {
                        let select = match c.attr("path") {
                            Some(p) => format!("name({p})"),
                            None => "name()".to_owned(),
                        };
                        self.xsl_from("value-of", &[("select", &select)], c, false);
                        self.out.close();
                    }
                    "emph" | "dir" | "span" => {
                        let mut attrs: Vec<(&str, String)> = Vec::new();
                        if let Some(v) = c.attr("class") {
                            attrs.push(("class", literal(v)));
                        }
                        if c.local == "dir"
                            && let Some(v) = c.attr("value")
                        {
                            attrs.push(("dir", literal(v)));
                        }
                        let attrs: Vec<(&str, &str)> = attrs.iter().map(|(a, b)| (*a, b.as_str())).collect();
                        self.out.svrl(&c.local, &attrs);
                        self.rich(c)?;
                        self.out.close();
                    }
                    other => return Err(self.err(c, format!("sch:{other} cannot stand in sch:{}", e.local))),
                },
                Kid::El(c) if c.uri == XSL => {
                    if !matches!(c.local.as_str(), "copy-of" | "value-of") {
                        return Err(self.err(c, format!("xsl:{} cannot stand in sch:{} (xsl:copy-of and xsl:value-of can)", c.local, e.local)));
                    }
                    self.copy(c, true, false)?;
                }
                Kid::El(c) => {
                    self.check_copied(c)?;
                    self.copy(c, false, false)?;
                }
            }
        }
        Ok(())
    }
}
