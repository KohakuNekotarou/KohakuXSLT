//! Reading a stylesheet (XSLT 3.0 sections 3 and 4.3): its stylesheet element (or a literal result element as a
//! simplified stylesheet), its declarations, and their sequence constructors compiled into instructions. Whitespace
//! text of the stylesheet is stripped, except in xsl:text and under xml:space="preserve". Each XPath expression is
//! compiled in its element's static context: the in-scope namespaces, the [xsl:]xpath-default-namespace and
//! [xsl:]default-collation in effect, and the variables in scope.

use std::collections::HashSet;
use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::attribute_table::ATTRIBUTES;
use super::declarations::RuleModes;
use super::instructions::{Avt, AvtPart, Body, Content, ContextUse, Expr, Instr, Mode, ModeRef, OutName, Rule, Stylesheet, Template, Value, VarRef};
use super::output::read_output;
use super::patterns::Pattern;
use crate::collation::{CODEPOINT, HTML_ASCII_CASE_INSENSITIVE, UCA};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::serialize::SerializationParams;
use crate::tree::{Document, NodeKind, in_scope_bindings};
use crate::xdm::item::QNameValue;
use crate::xml::{NamespaceDecl, XML_NAMESPACE};
use crate::xpath::functions::FunctionLibrary;
use crate::xpath::sequence_types::parse_resolved_sequence_type;
use crate::xpath::{StaticContext, compile_xpath};

#[derive(Clone, Default)]
pub struct CompileOptions {
    /// The stylesheet's base URI ("": the document's).
    pub base_uri: String,
    /// Where xsl:include and xsl:import read their modules (by default files, as fn:doc reads them).
    pub resources: Arc<crate::xpath::resources::Resources>,
}

/// How deeply sequence constructors may stand inside one another in a stylesheet (literal result elements and
/// instructions with content). Deeper is KXLM0004 when the stylesheet is read, not a crash: reading and running
/// recurse once a level. The deepest stylesheet in xslt30-test nests far less.
pub const MAX_NESTING: usize = 512;

/// Declarations this version reads later (KXNI0001 until then).
const DECLARATIONS_TO_COME: &[&str] = &[
    "accumulator", "attribute-set", "character-map", "decimal-format", "expose", "global-context-item", "import-schema", "key", "mode", "namespace-alias",
    "preserve-space", "strip-space", "use-package",
];

/// Instructions this version runs later (KXNI0001 until then).
const INSTRUCTIONS_TO_COME: &[&str] = &[
    "analyze-string", "array", "assert", "break", "evaluate", "fork", "for-each-group", "iterate", "map", "map-entry", "merge",
    "next-iteration", "number", "on-empty", "on-non-empty", "perform-sort", "result-document", "source-document", "try", "where-populated",
];

pub(super) struct Local {
    pub(super) name: QNameValue,
    pub(super) slot: usize,
}

pub(super) struct Compiler {
    /// The module being read: its document and base URI (Compiler::enter).
    pub(super) doc: Arc<Document>,
    pub(super) base_uri: String,
    /// The local variables in scope, innermost last.
    pub(super) scope: Vec<Local>,
    /// The slots the body being compiled needs so far.
    pub(super) frame_size: usize,
    /// The named templates (each with its index in the stylesheet's templates), known before any body is compiled.
    pub(super) template_names: Vec<(QNameValue, usize)>,
    /// The modes named so far, the unnamed one (None) first.
    pub(super) mode_names: Vec<Option<QNameValue>>,
    pub(super) rules: Vec<(Rule, RuleModes)>,
    /// Each xsl:call-template: the template, and the non-tunnel parameters it passes (checked when all are read).
    pub(super) calls: Vec<(usize, Vec<QNameValue>)>,
    /// The global variables and parameters, in declaration order (known before any expression is compiled).
    pub(super) globals: Vec<QNameValue>,
    /// The functions an expression may call: XSLT's and the stylesheet's own.
    pub(super) library: Arc<FunctionLibrary>,
    /// The sequence constructors being compiled, one inside another (MAX_NESTING).
    pub(super) depth: usize,
    /// By module: the elements [xsl:]use-when leaves out (section 3.13.1), with their content.
    pub(super) excluded: Vec<HashSet<u32>>,
    /// The stylesheet's modules (super::modules), and the one being read.
    pub(super) modules: Vec<super::modules::Module>,
    pub(super) module: usize,
    /// The declaration being compiled: its import precedence, and the lowest precedence of the levels it imports.
    pub(super) precedence: u32,
    pub(super) level_low: u32,
    /// The names of the global variables a declaration of which is being compiled (not in scope there).
    pub(super) declaring_name: Option<QNameValue>,
    /// By global variable (the index of Compiler::globals): whether it is the binding of its name in scope (the one of
    /// the highest import precedence).
    pub(super) global_wins: Vec<bool>,
}

pub(super) fn same_name(a: &QNameValue, b: &QNameValue) -> bool {
    a.uri == b.uri && a.local == b.local
}

pub(super) fn static_error(code: &str, message: impl Into<String>) -> XPathError {
    XPathError::new(code, message)
}

pub(super) fn not_yet(what: &str) -> XPathError {
    XPathError::new("KXNI0001", format!("{what} is not implemented yet"))
}

/// Of named things (name, index, import precedence), the one of each name with the highest precedence, by name
/// and index; two of one name at that precedence are the error code (message: what is named twice).
pub(super) fn winners(named: &[(QNameValue, usize, u32)], code: &str, message: &str) -> Result<Vec<(QNameValue, usize)>, XPathError> {
    let mut out: Vec<(QNameValue, usize, u32)> = Vec::new();
    for (name, index, precedence) in named {
        match out.iter_mut().find(|(n, _, _)| same_name(n, name)) {
            Some(best) if best.2 == *precedence => return Err(static_error(code, format!("{message} {}", name.local))),
            Some(best) if best.2 < *precedence => *best = (name.clone(), *index, *precedence),
            Some(_) => {}
            None => out.push((name.clone(), *index, *precedence)),
        }
    }
    Ok(out.into_iter().map(|(n, i, _)| (n, i)).collect())
}

/// Whether text (trimmed) is an xs:decimal: digits with an optional sign and point.
pub(super) fn is_decimal(text: &str) -> bool {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    !(whole.is_empty() && fraction.is_empty()) && whole.chars().all(|c| c.is_ascii_digit()) && fraction.chars().all(|c| c.is_ascii_digit())
}

/// The children of e, in order, every one (Compiler::children leaves out the excluded elements).
pub(super) fn child_nodes(doc: &Document, e: u32) -> Vec<u32> {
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
    let mut c = Compiler {
        doc: doc.clone(),
        base_uri: base_uri.clone(),
        scope: Vec::new(),
        frame_size: 0,
        template_names: Vec::new(),
        mode_names: vec![None],
        rules: Vec::new(),
        calls: Vec::new(),
        globals: Vec::new(),
        library: super::functions::library(),
        depth: 0,
        excluded: vec![HashSet::new()],
        modules: vec![super::modules::Module { doc: doc.clone(), base_uri }],
        module: 0,
        precedence: 0,
        level_low: 0,
        declaring_name: None,
        global_wins: Vec::new(),
    };
    let Some(root) = child_nodes(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element) else {
        return Err(static_error("XTSE0010", "the stylesheet document has no element"));
    };
    c.check_attributes(root)?;
    if c.excluded[0].contains(&root) && c.name(root).0 != XSLT_NAMESPACE {
        return Err(static_error("XTSE0010", "the literal result element used as the stylesheet is excluded by its xsl:use-when"));
    }
    let (uri, local) = c.name(root);
    if uri == XSLT_NAMESPACE {
        if local != "stylesheet" && local != "transform" {
            return Err(static_error("XTSE0010", format!("xsl:{local} cannot be the outermost element of a stylesheet")));
        }
        let decls = c.collect(root, &options.resources)?;
        return c.stylesheet(root, &decls).map(Arc::new);
    }
    if c.xsl_attribute(root, "version").is_none() {
        return Err(static_error("XTSE0150", "a literal result element used as the stylesheet needs an xsl:version attribute"));
    }
    let body = vec![c.literal_element(root)?];
    let template = Template { name: None, params: Vec::new(), body, as_type: None, context_use: ContextUse::Optional, context_as: None, frame_size: c.frame_size };
    let rules = vec![Rule { patterns: vec![Pattern::Root], priority: -0.5, template: 0, precedence: 0, low: 0 }];
    Ok(Arc::new(Stylesheet {
        templates: vec![template],
        simplified: Some(0),
        output: xslt_output_defaults(),
        output_method_given: false,
        base_uri: c.base_uri,
        rules,
        modes: vec![Mode { rules: vec![0] }],
        default_mode: 0,
        mode_names: vec![None],
        globals: Vec::new(),
        functions: Vec::new(),
    }))
}

/// XSLT's defaults for the serialization parameters (section 26 and the serialization specification's table for
/// xsl:output): an XML declaration is written.
fn xslt_output_defaults() -> SerializationParams {
    SerializationParams { omit_xml_declaration: false, ..SerializationParams::default() }
}

impl Compiler {
    /// e's (namespace URI, local name).
    pub(super) fn name(&self, e: u32) -> (&str, &str) {
        let names = self.doc.names();
        let n = self.doc.name_of(e);
        (names.uri(n.fp), names.local(n.fp))
    }

    /// The value of e's attribute in namespace uri with local name local.
    pub(super) fn attribute_in(&self, e: u32, uri: &str, local: &str) -> Option<&str> {
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(e);
        (first..first + self.doc.attribute_count_of(e)).find(|&a| {
            let n = self.doc.attribute_name(a);
            names.uri(n.fp) == uri && names.local(n.fp) == local
        })
        .map(|a| self.doc.attribute_value(a))
    }

    /// An XSLT element's attribute (in no namespace).
    pub(super) fn attribute(&self, e: u32, local: &str) -> Option<&str> {
        self.attribute_in(e, "", local)
    }

    /// A literal result element's attribute in the XSLT namespace (xsl:version ...).
    pub(super) fn xsl_attribute(&self, e: u32, local: &str) -> Option<&str> {
        self.attribute_in(e, XSLT_NAMESPACE, local)
    }

    /// The standard attribute local in effect at e: on the nearest element that has it - an XSLT element's own
    /// attribute, a literal result element's xsl: one (section 3.5).
    pub(super) fn inherited(&self, e: u32, local: &str) -> Option<&str> {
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
    pub(super) fn bindings(&self, e: u32) -> Vec<(String, String)> {
        let names = self.doc.names();
        in_scope_bindings(&self.doc, e).iter().map(|b| (names.prefix(b.prefix).to_owned(), names.uri_text(b.uri).to_owned())).filter(|(p, _)| p != "xml").collect()
    }

    /// A QName (or URIQualifiedName) written at e: a prefix from e's namespaces, none in no namespace (XTSE0280 for
    /// an undeclared prefix, XTSE0020 for what is not a QName).
    pub(super) fn qname(&self, e: u32, lexical: &str) -> Result<QNameValue, XPathError> {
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

    /// A stylesheet whose main module's root is root, from the declarations of its modules (super::modules): the
    /// unknown ones reported before anything is compiled, the named templates (the one of the highest import
    /// precedence of each name), the globals and functions declared, then each compiled in its module.
    pub(super) fn stylesheet(&mut self, root: u32, decls: &[super::modules::Decl]) -> Result<Stylesheet, XPathError> {
        let mut templates: Vec<Template> = Vec::new();
        let mut output = xslt_output_defaults();
        let mut output_method_given = false;
        for d in decls {
            self.enter(d.module);
            if self.doc.kind_of(d.element) == NodeKind::Element
                && let (XSLT_NAMESPACE, local) = self.name(d.element)
                && !matches!(local, "template" | "output" | "variable" | "param" | "function")
                && !DECLARATIONS_TO_COME.contains(&local)
            {
                return Err(static_error("XTSE0010", format!("xsl:{local} is not a declaration")));
            }
        }
        let mut named: Vec<(QNameValue, usize, u32)> = Vec::new();
        let mut index = 0;
        for d in decls {
            self.enter(d.module);
            if d.simplified {
                index += 1;
                continue;
            }
            if self.doc.kind_of(d.element) == NodeKind::Element && self.name(d.element) == (XSLT_NAMESPACE, "template") {
                if let Some(name) = self.attribute(d.element, "name") {
                    named.push((self.qname(d.element, name)?, index, d.precedence));
                }
                index += 1;
            }
        }
        self.template_names = winners(&named, "XTSE0660", "two templates are named")?;
        self.declare_globals_and_functions(decls)?;
        self.enter(0);
        let default_mode = self.default_mode(root)?;
        let mut globals = Vec::new();
        let mut functions = Vec::new();
        for d in decls {
            self.enter(d.module);
            (self.precedence, self.level_low) = (d.precedence, d.low);
            let child = d.element;
            if d.simplified {
                let index = templates.len();
                templates.push(self.simplified_template(child, index)?);
                continue;
            }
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
                            "output" => read_output(&self.doc, child, &mut output, &mut output_method_given)?,
                            "variable" | "param" => {
                                let index = globals.len();
                                globals.push(self.global(child, local == "param", index)?);
                            }
                            "function" => functions.push(self.function(child)?),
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
        self.enter(0);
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
        Ok(Stylesheet {
            templates,
            simplified: None,
            output,
            output_method_given,
            base_uri: self.base_uri.clone(),
            rules,
            modes,
            default_mode,
            mode_names: self.mode_names.clone(),
            globals,
            functions,
        })
    }

    /// The attributes of the stylesheet's elements (sections 3.5, 11.1.2), before anything is compiled: an XSLT
    /// element's attributes in no namespace or the XSLT namespace are its own or the standard ones (XTSE0090), a
    /// literal result element's in the XSLT namespace the ones section 11.1.2 defines (XTSE0805) - not where a
    /// version above 3.0 is in effect (forwards-compatible, section 3.10); expand-text is a boolean (XTSE0020), version
    /// a decimal (XTSE0110). [xsl:]use-when, attribute sets, types and validation on a literal result element come
    /// later (KXNI0001). The children of a top-level element in another namespace are data, not checked.
    pub(super) fn check_attributes(&mut self, root: u32) -> Result<(), XPathError> {
        const STANDARD: &[&str] =
            &["default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "use-when", "version", "xpath-default-namespace"];
        const LITERAL: &[&str] = &[
            "default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "inherit-namespaces",
            "type", "use-attribute-sets", "use-when", "validation", "version", "xpath-default-namespace",
        ];
        // Each element with whether a version above 3.0 is in effect at its parent (so no element looks at its
        // ancestors: a deep stylesheet costs its size, not its size times its depth).
        let doc = self.doc.clone();
        let mut pending = vec![(root, false)];
        while let Some((e, outer)) = pending.pop() {
            // Names borrowed from the document, not from the compiler (which marks exclusions as it goes).
            let n = doc.name_of(e);
            let (uri, local) = (doc.names().uri(n.fp), doc.names().local(n.fp));
            let xslt = uri == XSLT_NAMESPACE;
            let own_version = if xslt { self.attribute(e, "version") } else { self.xsl_attribute(e, "version") };
            let forwards = own_version.map_or(outer, |v| v.trim().parse::<f64>().is_ok_and(|v| v > 3.0));
            let own = ATTRIBUTES.iter().find(|(name, _)| *name == local).map(|(_, a)| *a);
            let use_when = if xslt { self.attribute(e, "use-when") } else { self.xsl_attribute(e, "use-when") }.map(str::to_owned);
            if let Some(text) = use_when
                && !self.use_when(e, &text)?
            {
                // Excluded with its content; the outermost element keeps its attributes (section 3.13.1).
                self.excluded[self.module].insert(e);
                if e != root {
                    continue;
                }
            }
            let first = self.doc.first_attribute_of(e);
            for a in first..first + self.doc.attribute_count_of(e) {
                let n = self.doc.attribute_name(a);
                let names = self.doc.names();
                let (a_uri, a_local) = (names.uri(n.fp), names.local(n.fp));
                let value = self.doc.attribute_value(a).trim();
                let standard = if xslt { a_uri.is_empty() } else { a_uri == XSLT_NAMESPACE };
                if xslt && a_uri.is_empty() && a_local.starts_with('_') {
                    return Err(not_yet("a shadow attribute (section 3.13.2)"));
                }
                if standard && a_local == "expand-text" && !matches!(value, "yes" | "no" | "true" | "false" | "1" | "0") {
                    return Err(static_error("XTSE0020", format!("[xsl:]expand-text=\"{value}\" is not yes or no")));
                }
                if standard && a_local == "version" && !is_decimal(value) {
                    return Err(static_error("XTSE0110", format!("[xsl:]version=\"{value}\" is not a number")));
                }
                if xslt && own.is_some() && (a_uri.is_empty() || a_uri == XSLT_NAMESPACE) {
                    let known = a_uri.is_empty() && (STANDARD.contains(&a_local) || own.is_some_and(|o| o.contains(&a_local)));
                    if !known && !forwards {
                        return Err(static_error("XTSE0090", format!("xsl:{local} has no attribute {a_local}")));
                    }
                }
                if !xslt && a_uri == XSLT_NAMESPACE {
                    if !LITERAL.contains(&a_local) && !forwards {
                        return Err(static_error("XTSE0805", format!("xsl:{a_local} is not an attribute of a literal result element")));
                    }
                    if matches!(a_local, "use-attribute-sets" | "type" | "validation") || (a_local == "inherit-namespaces" && matches!(value, "no" | "false" | "0")) {
                        return Err(not_yet(&format!("xsl:{a_local} on a literal result element")));
                    }
                }
            }
            let data = !xslt && e != root && self.doc.parent_of(e) == root;
            if !data && !self.excluded[self.module].contains(&e) {
                // In reverse, so that the elements come off the stack in document order (static evaluation needs it).
                pending.extend(child_nodes(&doc, e).into_iter().rev().filter(|&c| doc.kind_of(c) == NodeKind::Element).map(|c| (c, forwards)));
            }
        }
        Ok(())
    }

    /// Whether [xsl:]use-when's expression at e is true (section 3.13.1): evaluated statically - no focus, the core
    /// functions and system-property() - its errors reported. function-available(), element-available(),
    /// type-available() and static variables come later (KXNI0001).
    fn use_when(&self, e: u32, text: &str) -> Result<bool, XPathError> {
        const STATIC_FUNCTIONS: &[&str] = &["function-available", "element-available", "type-available"];
        let later = |err: XPathError| {
            let missing = (err.code == "XPST0017" && STATIC_FUNCTIONS.iter().any(|f| err.message.contains(&format!(" {f}#")))) || err.code == "XPST0008";
            if missing { not_yet("a use-when that calls function-available() and the like, or reads a static variable,") } else { err }
        };
        let compiled = compile_xpath(text, &self.static_context(e)?).map_err(later)?;
        let value = crate::xpath::evaluate(&compiled, &mut crate::xpath::DynamicContext::default()).map_err(later)?;
        crate::xdm::item::effective_boolean_value(&value)
    }

    /// e's children but the elements [xsl:]use-when excludes (none when e itself is excluded).
    pub(super) fn children(&self, e: u32) -> Vec<u32> {
        let excluded = &self.excluded[self.module];
        if excluded.contains(&e) {
            return Vec::new();
        }
        child_nodes(&self.doc, e).into_iter().filter(|c| !excluded.contains(c)).collect()
    }

    /// A simplified stylesheet module included or imported (section 3.8): its literal result element as the body of a
    /// template rule match="/" in the unnamed mode (index: the template's place).
    fn simplified_template(&mut self, root: u32, index: usize) -> Result<Template, XPathError> {
        self.scope.clear();
        self.frame_size = 0;
        let body = vec![self.literal_element(root)?];
        let template = Template { name: None, params: Vec::new(), body, as_type: None, context_use: ContextUse::Optional, context_as: None, frame_size: self.frame_size };
        let rule = Rule { patterns: vec![Pattern::Root], priority: -0.5, template: index, precedence: self.precedence, low: self.level_low };
        self.rules.push((rule, RuleModes::Some(vec![0])));
        Ok(template)
    }

    /// e's base URI (section 5.4's static base URI): the stylesheet's, with the xml:base attributes of e and its
    /// ancestors resolved against it, outermost first.
    pub(super) fn element_base_uri(&self, e: u32) -> String {
        let mut values = Vec::new();
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            if let Some(v) = self.attribute_in(x, XML_NAMESPACE, "base") {
                values.push(v.trim());
                if crate::core::uri::is_absolute(v.trim()) {
                    break;
                }
            }
            x = self.doc.parent_of(x);
        }
        let mut base = self.base_uri.clone();
        for v in values.into_iter().rev() {
            base = if crate::core::uri::is_absolute(v) || base.is_empty() { v.to_owned() } else { crate::core::uri::resolve_reference(v, &base).unwrap_or_else(|| v.to_owned()) };
        }
        base
    }

    /// Whether xml:space="preserve" is in effect at e.
    pub(super) fn preserves_space(&self, e: u32) -> bool {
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
    pub(super) fn expands_text(&self, e: u32) -> bool {
        self.inherited(e, "expand-text").is_some_and(|v| matches!(v.trim(), "yes" | "true" | "1"))
    }

    /// Text of the stylesheet as an instruction: a text value template where expand-text is in effect at e.
    pub(super) fn text_instruction(&mut self, e: u32, text: &str) -> Result<Instr, XPathError> {
        if self.expands_text(e) {
            let avt = self.avt(e, text)?;
            return Ok(Instr::TextTemplate(avt));
        }
        Ok(Instr::Text(text.to_owned()))
    }

    /// The sequence constructor that is parent's content. A variable it binds is in scope for the instructions after
    /// it, to the end of parent.
    pub(super) fn body(&mut self, parent: u32) -> Result<Body, XPathError> {
        let mark = self.scope.len();
        let result = self.body_in_scope(parent);
        self.scope.truncate(mark);
        result
    }

    pub(super) fn body_in_scope(&mut self, parent: u32) -> Result<Body, XPathError> {
        let nodes = self.children(parent);
        self.body_of(parent, &nodes)
    }

    /// The sequence constructor of nodes, children of parent (KXLM0004 past MAX_NESTING of them inside one another).
    pub(super) fn body_of(&mut self, parent: u32, nodes: &[u32]) -> Result<Body, XPathError> {
        if self.depth >= MAX_NESTING {
            return Err(XPathError::new("KXLM0004", format!("the stylesheet's sequence constructors nest deeper than the limit of {MAX_NESTING}")));
        }
        self.depth += 1;
        let result = self.body_nodes(parent, nodes);
        self.depth -= 1;
        result
    }

    fn body_nodes(&mut self, parent: u32, nodes: &[u32]) -> Result<Body, XPathError> {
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
    pub(super) fn owned(&self, e: u32, local: &str) -> Option<String> {
        self.attribute(e, local).map(str::to_owned)
    }

    /// The expression of a required attribute (XTSE0010 when it is missing).
    pub(super) fn required_xpath(&mut self, e: u32, local: &str) -> Result<Expr, XPathError> {
        let Some(text) = self.owned(e, local) else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a {local} attribute", self.name(e).1)));
        };
        self.xpath(e, &text)
    }

    pub(super) fn optional_xpath(&mut self, e: u32, local: &str) -> Result<Option<Expr>, XPathError> {
        self.owned(e, local).map(|s| self.xpath(e, &s)).transpose()
    }

    pub(super) fn optional_avt(&mut self, e: u32, local: &str) -> Result<Option<Avt>, XPathError> {
        self.owned(e, local).map(|s| self.avt(e, &s)).transpose()
    }

    pub(super) fn required_avt(&mut self, e: u32, local: &str) -> Result<Avt, XPathError> {
        let Some(text) = self.owned(e, local) else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a {local} attribute", self.name(e).1)));
        };
        self.avt(e, &text)
    }

    /// Simple content (section 5.7.2): the select attribute or the content, not both (code: the instruction's error).
    /// xsl:comment, xsl:processing-instruction and xsl:namespace join content's strings with a space too.
    pub(super) fn content(&mut self, e: u32, both: &str) -> Result<Content, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let separator = self.optional_avt(e, "separator")?;
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error(both, format!("xsl:{} has both a select attribute and content", self.name(e).1)));
        }
        let spaced = matches!(self.name(e).1, "comment" | "processing-instruction" | "namespace");
        Ok(Content { select, body, separator, spaced })
    }

    /// yes/no attribute (with its default): yes, true, 1 or no, false, 0 (XTSE0020 for anything else).
    pub(super) fn yes_no(&self, e: u32, local: &str, default: bool) -> Result<bool, XPathError> {
        match self.attribute(e, local).map(str::trim) {
            None => Ok(default),
            Some("yes" | "true" | "1") => Ok(true),
            Some("no" | "false" | "0") => Ok(false),
            Some(other) => Err(static_error("XTSE0020", format!("{local}=\"{other}\" is not yes or no"))),
        }
    }

    /// An xsl:variable (section 9.3): its value compiled outside its own scope, then the name bound to a new slot.
    pub(super) fn variable(&mut self, e: u32) -> Result<Instr, XPathError> {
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
    pub(super) fn value(&mut self, e: u32) -> Result<Value, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error("XTSE0620", "a variable has both a select attribute and content"));
        }
        Ok(Value { select, body, as_type, base_uri: self.element_base_uri(e) })
    }

    /// An XSLT instruction (None for one that produces nothing, xsl:fallback).
    pub(super) fn instruction(&mut self, e: u32) -> Result<Option<Instr>, XPathError> {
        let local = self.name(e).1.to_owned();
        Ok(Some(match local.as_str() {
            "value-of" => Instr::ValueOf(self.content(e, "XTSE0870")?),
            "text" => {
                let mut text = String::new();
                for child in self.children(e) {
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
                for child in self.children(e) {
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
                let first = self.children(e).into_iter().find(|&c| self.doc.kind_of(c) == NodeKind::Element);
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
                let implicit = self.attribute(e, "select").is_none();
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
                Instr::ApplyTemplates { select, implicit, mode, params: self.with_params(e)? }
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
            "apply-imports" => Instr::ApplyImports { params: self.with_params(e)? },
            "include" => return Err(static_error("XTSE0170", "xsl:include is a top-level element")),
            "import" => return Err(static_error("XTSE0190", "xsl:import is a top-level element")),
            "fallback" => return Ok(None),
            i if INSTRUCTIONS_TO_COME.contains(&i) => return Err(not_yet(&format!("xsl:{i}"))),
            _ => return Err(static_error("XTSE0010", format!("xsl:{local} is not an instruction"))),
        }))
    }

    /// A literal result element (section 11.1): its name, the namespace nodes it copies (those in scope but the
    /// XSLT namespace and the ones [xsl:]exclude-result-prefixes names), its attributes (value templates) but the
    /// xsl: ones.
    pub(super) fn literal_element(&mut self, e: u32) -> Result<Instr, XPathError> {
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
    pub(super) fn excluded_uris(&self, e: u32) -> Result<Vec<String>, XPathError> {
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
    pub(super) fn static_context(&self, e: u32) -> Result<StaticContext, XPathError> {
        let mut sc = StaticContext::default();
        sc.namespaces.clear();
        for (prefix, uri) in self.bindings(e) {
            if !prefix.is_empty() {
                sc.namespaces.insert(prefix, uri);
            }
        }
        sc.default_element_namespace = self.inherited(e, "xpath-default-namespace").unwrap_or("").trim().to_owned();
        sc.base_uri = self.element_base_uri(e);
        sc.functions = Some(self.library.clone());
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
    pub(super) fn xpath(&mut self, e: u32, text: &str) -> Result<Expr, XPathError> {
        let mut sc = self.static_context(e)?;
        let mut vars = Vec::new();
        for local in self.scope.iter().rev() {
            sc.variables.push(local.name.clone());
            vars.push(VarRef::Local(local.slot));
        }
        vars.extend(self.global_variables(&mut sc));
        let xpath = compile_xpath(text, &sc)?;
        Ok(Expr { xpath, vars })
    }

    /// An attribute value template written at e (section 5.6): {expr} parts and fixed parts, {{ and }} for braces
    /// (XTSE0350 for a { without its }, XTSE0370 for a } alone). An expression ends at the } that closes it, string
    /// literals, comments and nested braces (map and function constructors) skipped.
    pub(super) fn avt(&mut self, e: u32, text: &str) -> Result<Avt, XPathError> {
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
