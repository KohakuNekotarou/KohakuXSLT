//! The report a validation made, finished: each svrl:failed-assert and svrl:successful-report given kx:line (the
//! line of the node it is about, in the document validated: its own for an element, its element's for any other
//! node) and kx:document (that document's URI), its count limited, and the totals put on svrl:schematron-output.

use std::collections::HashMap;
use std::sync::Arc;

use super::{INTERNAL_NAMESPACE, KX_NAMESPACE, SVRL_NAMESPACE};
use crate::core::error::XPathError;
use crate::serialize::xml::emit_subtree_ticked;
use crate::tree::{Document, NodeKind, TreeBuilder, in_scope_bindings};
use crate::xml::{Name, NamespaceDecl, Receiver};

/// How much of a report is kept.
#[derive(Clone, Debug)]
pub struct ReportLimits {
    /// The most findings kept for one assertion or report of one active pattern (0: no limit).
    pub per_check: u64,
    /// The most findings kept in all (0: no limit).
    pub total: u64,
    /// Whether an svrl:fired-rule no finding follows is kept (SVRL has one for every node a rule fired for).
    pub quiet_rules: bool,
}

impl Default for ReportLimits {
    fn default() -> Self {
        Self { per_check: 100, total: 1000, quiet_rules: false }
    }
}

/// What a report found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    /// svrl:failed-assert and svrl:successful-report, the ones left out included.
    pub failed: u64,
    pub reported: u64,
    /// Of those, the ones whose role (the assertion's, else its rule's) is warning, warn, info, information or
    /// hint, and the others.
    pub warnings: u64,
    pub errors: u64,
    /// The findings left out by the limits.
    pub omitted: u64,
}

impl Findings {
    /// No assertion failed and no report was made.
    pub fn valid(&self) -> bool {
        self.failed == 0 && self.reported == 0
    }
}

fn is_warning(role: &str) -> bool {
    matches!(role.trim().to_ascii_lowercase().as_str(), "warning" | "warn" | "info" | "information" | "hint")
}

struct Attrs<'a> {
    doc: &'a Document,
    e: u32,
}

impl Attrs<'_> {
    fn get(&self, uri: &str, local: &str) -> Option<&str> {
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(self.e);
        (first..first + self.doc.attribute_count_of(self.e)).find_map(|a| {
            let n = self.doc.attribute_name(a);
            (names.uri(n.fp) == uri && names.local(n.fp) == local).then(|| self.doc.attribute_value(a))
        })
    }
}

/// The line, in instance, of the node fn:generate-id gave id for; None for a node of another document and for the
/// document node.
fn line_of(id: &str, instance: &Document) -> Option<u32> {
    let rest = id.strip_prefix('d')?;
    let (number, rest) = rest.split_once('n')?;
    if number.parse::<u64>().ok()? != instance.document_number() {
        return None;
    }
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let mut index: u32 = rest[..digits].parse().ok()?;
    while index != Document::NONE && (index as usize) < instance.node_count() {
        if instance.kind_of(index) == NodeKind::Element {
            let line = instance.line_of(index);
            return (line != 0).then_some(line);
        }
        index = instance.parent_of(index);
    }
    None
}

/// The report result holds (the document the translated stylesheet made), finished; instance is the document
/// validated (its elements' lines kept). tick is called as the report is walked.
pub fn finish(result: &Arc<Document>, instance: Option<&Arc<Document>>, limits: &ReportLimits, tick: &mut dyn FnMut() -> Result<(), XPathError>) -> Result<(Arc<Document>, Findings), XPathError> {
    let doc = result.as_ref();
    let names = doc.names();
    let mut root = doc.first_child_of(0);
    while root != Document::NONE && doc.kind_of(root) != NodeKind::Element {
        root = doc.next_sibling_of(root);
    }
    if root == Document::NONE {
        return Err(XPathError::new("KXIN0001", "the validation made no report"));
    }
    let name_of = |i: u32| {
        let n = doc.name_of(i);
        (names.uri(n.fp), names.local(n.fp))
    };
    // First what is kept, then the report written.
    let mut children = Vec::new();
    let mut c = doc.first_child_of(root);
    while c != Document::NONE {
        children.push(c);
        c = doc.next_sibling_of(c);
    }
    let mut keep = vec![true; children.len()];
    let mut findings = Findings::default();
    let mut per_check: HashMap<String, u64> = HashMap::new();
    let mut kept_total = 0u64;
    let (mut pattern, mut rule_at, mut rule_context) = (0usize, None::<usize>, String::new());
    let mut rule_has_finding = false;
    let close_rule = |keep: &mut Vec<bool>, rule_at: Option<usize>, had: bool| {
        if let Some(r) = rule_at
            && !had
            && !limits.quiet_rules
        {
            keep[r] = false;
        }
    };
    for (i, &c) in children.iter().enumerate() {
        tick()?;
        if doc.kind_of(c) != NodeKind::Element {
            continue;
        }
        match name_of(c) {
            (SVRL_NAMESPACE, "active-pattern") => {
                close_rule(&mut keep, rule_at.take(), rule_has_finding);
                pattern += 1;
            }
            (SVRL_NAMESPACE, "fired-rule") => {
                close_rule(&mut keep, rule_at.take(), rule_has_finding);
                rule_at = Some(i);
                rule_has_finding = false;
                rule_context = Attrs { doc, e: c }.get("", "context").unwrap_or_default().to_owned();
            }
            (SVRL_NAMESPACE, local @ ("failed-assert" | "successful-report")) => {
                let a = Attrs { doc, e: c };
                if local == "failed-assert" {
                    findings.failed += 1;
                } else {
                    findings.reported += 1;
                }
                let role = a.get("", "role").or_else(|| a.get(INTERNAL_NAMESPACE, "role")).unwrap_or_default();
                if is_warning(role) {
                    findings.warnings += 1;
                } else {
                    findings.errors += 1;
                }
                let key = format!("{pattern}\u{0}{rule_context}\u{0}{local}\u{0}{}\u{0}{}", a.get("", "id").unwrap_or_default(), a.get("", "test").unwrap_or_default());
                let count = per_check.entry(key).or_insert(0);
                *count += 1;
                if (limits.per_check != 0 && *count > limits.per_check) || (limits.total != 0 && kept_total >= limits.total) {
                    keep[i] = false;
                    findings.omitted += 1;
                } else {
                    kept_total += 1;
                    rule_has_finding = true;
                }
            }
            _ => {}
        }
    }
    close_rule(&mut keep, rule_at.take(), rule_has_finding);

    let mut out = TreeBuilder::default();
    out.start_document(doc.base_uri());
    let mut declared: Vec<NamespaceDecl> = in_scope_bindings(doc, root)
        .iter()
        .map(|b| NamespaceDecl { prefix: names.prefix(b.prefix).to_owned(), uri: names.uri_text(b.uri).to_owned() })
        .filter(|d| d.uri != INTERNAL_NAMESPACE && d.prefix != "kx")
        .collect();
    declared.push(NamespaceDecl { prefix: "kx".into(), uri: KX_NAMESPACE.into() });
    let n = doc.name_of(root);
    out.start_element(Name { prefix: names.prefix(n.prefix), uri: names.uri(n.fp), local: names.local(n.fp) }, &declared);
    copy_attributes(doc, root, &mut out);
    for (local, value) in [("failed", findings.failed), ("reported", findings.reported), ("errors", findings.errors), ("warnings", findings.warnings), ("omitted", findings.omitted)] {
        out.attribute(Name { prefix: "kx", uri: KX_NAMESPACE, local }, &value.to_string(), 0);
    }
    out.end_start_tag();
    for (i, &c) in children.iter().enumerate() {
        if !keep[i] {
            continue;
        }
        if doc.kind_of(c) == NodeKind::Element && matches!(name_of(c), (SVRL_NAMESPACE, "failed-assert" | "successful-report")) {
            let a = Attrs { doc, e: c };
            let node = a.get(INTERNAL_NAMESPACE, "node").unwrap_or_default().to_owned();
            let document = a.get(INTERNAL_NAMESPACE, "document").unwrap_or_default().to_owned();
            let first = doc.first_namespace_of(c);
            let own: Vec<NamespaceDecl> = (first..first + doc.namespace_count_of(c))
                .map(|k| doc.namespace_declaration(k))
                .map(|b| NamespaceDecl { prefix: names.prefix(b.prefix).to_owned(), uri: names.uri_text(b.uri).to_owned() })
                .filter(|d| d.uri != INTERNAL_NAMESPACE)
                .collect();
            let n = doc.name_of(c);
            out.start_element(Name { prefix: names.prefix(n.prefix), uri: names.uri(n.fp), local: names.local(n.fp) }, &own);
            copy_attributes(doc, c, &mut out);
            if let Some(line) = instance.and_then(|i| line_of(&node, i)) {
                out.attribute(Name { prefix: "kx", uri: KX_NAMESPACE, local: "line" }, &line.to_string(), 0);
            }
            if !document.is_empty() {
                out.attribute(Name { prefix: "kx", uri: KX_NAMESPACE, local: "document" }, &document, 0);
            }
            out.end_start_tag();
            let mut k = doc.first_child_of(c);
            while k != Document::NONE {
                emit_subtree_ticked(doc, k, &mut Clean(&mut out), tick)?;
                k = doc.next_sibling_of(k);
            }
            out.end_element();
        } else {
            emit_subtree_ticked(doc, c, &mut Clean(&mut out), tick)?;
        }
    }
    out.end_element();
    out.end_document();
    let finished = out.take().map_err(|e| XPathError::new(e.code, e.message.clone()))?;
    Ok((finished, findings))
}

/// The attributes of element e, but the internal ones.
fn copy_attributes(doc: &Document, e: u32, out: &mut TreeBuilder) {
    let names = doc.names();
    let first = doc.first_attribute_of(e);
    for a in first..first + doc.attribute_count_of(e) {
        let n = doc.attribute_name(a);
        if names.uri(n.fp) == INTERNAL_NAMESPACE {
            continue;
        }
        out.attribute(Name { prefix: names.prefix(n.prefix), uri: names.uri(n.fp), local: names.local(n.fp) }, doc.attribute_value(a), 0);
    }
}

/// The events of a part of the report, but the internal namespace's declarations and attributes.
struct Clean<'a>(&'a mut TreeBuilder);

impl Receiver for Clean<'_> {
    fn start_document(&mut self, base_uri: &str) {
        self.0.start_document(base_uri);
    }
    fn end_document(&mut self) {
        self.0.end_document();
    }
    fn element_line(&mut self, line: u32) {
        self.0.element_line(line);
    }
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        let kept: Vec<NamespaceDecl> = declared_here.iter().filter(|d| d.uri != INTERNAL_NAMESPACE).cloned().collect();
        self.0.start_element(name, &kept);
    }
    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        if name.uri != INTERNAL_NAMESPACE {
            self.0.attribute(name, value, flags);
        }
    }
    fn end_start_tag(&mut self) {
        self.0.end_start_tag();
    }
    fn end_element(&mut self) {
        self.0.end_element();
    }
    fn characters(&mut self, text: &str) {
        self.0.characters(text);
    }
    fn comment(&mut self, text: &str) {
        self.0.comment(text);
    }
    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.0.processing_instruction(target, data);
    }
}
