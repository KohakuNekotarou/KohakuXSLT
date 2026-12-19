//! Evaluating XPath expressions in tests: the value as describe_sequence writes it, or the error's code (the C++
//! tests' XPathHelpers).

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use super::compiler::{compile_xpath, compile_xquery, evaluate};
use super::context::{DecimalFormats, DynamicContext, Limits, StaticContext};
use super::describe::describe_sequence;
use super::resources::Resources;
use crate::collation::Collations;
use crate::core::error::XPathError;
use crate::tree::{NodeRef, parse_document};
use crate::xdm::item::Item;
use crate::xml::ParseOptions;

#[derive(Default)]
pub(crate) struct EvalSetup {
    /// When not empty: parsed, and its document node is the context item.
    pub xml: String,
    /// (prefix, URI) added to the static context.
    pub namespaces: Vec<(String, String)>,
    pub default_element_namespace: String,
    /// The static base URI ("" is none).
    pub base_uri: String,
    pub limits: Limits,
    /// The cancel flag is set before the evaluation starts.
    pub cancelled: bool,
    /// Where fn:trace's lines go.
    pub trace: Option<Arc<Mutex<Vec<String>>>>,
    /// The implicit timezone, in minutes (the specifications' examples take -05:00: -300).
    pub implicit_timezone: i16,
    /// The static context's decimal formats (None: the default unnamed one).
    pub decimal_formats: Option<Arc<DecimalFormats>>,
    /// What the evaluation may read (None: the default, files only).
    pub resources: Option<Arc<Resources>>,
    /// The static context's default collation ("": the codepoint collation).
    pub default_collation: String,
    /// The collations the evaluation can name (None: the default ones, no UCA implementation).
    pub collations: Option<Arc<Collations>>,
    /// XPath 1.0 compatibility mode.
    pub compatibility: bool,
    /// The version of XML whose characters strings may hold.
    pub xml_version: crate::core::xmlchars::XmlVersion,
    /// The expression is an XQuery 3.1 main module.
    pub xquery: bool,
}

/// Compiles and evaluates; the value described, or what compiling or evaluating raised.
fn described(expression: &str, setup: &EvalSetup) -> Result<String, XPathError> {
    let mut sc = StaticContext::default();
    for (prefix, uri) in &setup.namespaces {
        sc.namespaces.insert(prefix.clone(), uri.clone());
    }
    sc.default_element_namespace.clone_from(&setup.default_element_namespace);
    sc.base_uri.clone_from(&setup.base_uri);
    sc.decimal_formats.clone_from(&setup.decimal_formats);
    if !setup.default_collation.is_empty() {
        sc.default_collation.clone_from(&setup.default_collation);
    }
    sc.compatibility = setup.compatibility;
    let mut dc = DynamicContext::default();
    if let Some(resources) = &setup.resources {
        dc.resources = resources.clone();
    }
    let compiled = if setup.xquery { compile_xquery(expression, &sc, &dc.resources)? } else { compile_xpath(expression, &sc)? };
    if !setup.xml.is_empty() {
        let doc = parse_document(setup.xml.as_bytes(), &ParseOptions::default()).unwrap_or_else(|e| panic!("{}", e.describe()));
        dc.set_context_item(Item::Node(NodeRef::root(&doc)));
    }
    dc.limits = setup.limits.clone();
    dc.implicit_timezone = setup.implicit_timezone;
    dc.xml_version = setup.xml_version;
    if let Some(collations) = &setup.collations {
        dc.collations = collations.clone();
    }
    if setup.cancelled {
        dc.limits.cancel = Some(Arc::new(AtomicBool::new(true)));
    }
    if let Some(lines) = &setup.trace {
        let lines = lines.clone();
        dc.trace = Some(Box::new(move |line: &str| {
            if let Ok(mut l) = lines.lock() {
                l.push(line.to_owned());
            }
        }));
    }
    Ok(describe_sequence(&evaluate(&compiled, &mut dc)?))
}

/// The value of expression with no context item, or the code of the error it raised.
pub(crate) fn run(expression: &str) -> String {
    run_with(expression, &EvalSetup::default())
}

/// The value of expression with the document xml as the context item, or the error's code.
pub(crate) fn run_on(xml: &str, expression: &str) -> String {
    run_with(expression, &EvalSetup { xml: xml.to_owned(), ..EvalSetup::default() })
}

pub(crate) fn run_with(expression: &str, setup: &EvalSetup) -> String {
    described(expression, setup).unwrap_or_else(|e| e.code)
}

/// The value, or "<code>: <message>" of the error.
pub(crate) fn run_or_message(expression: &str, setup: &EvalSetup) -> String {
    described(expression, setup).unwrap_or_else(|e| format!("{}: {}", e.code, e.message))
}

/// "<code> at <line>:<column>" of the error expression raises, or "no error".
pub(crate) fn error_at(expression: &str) -> String {
    match described(expression, &EvalSetup::default()) {
        Ok(_) => "no error".into(),
        Err(e) => format!("{} at {}:{}", e.code, e.line, e.column),
    }
}
