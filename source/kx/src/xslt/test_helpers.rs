//! Running a stylesheet in a test: the principal result serialized (no XML declaration), or the error's code.

use crate::serialize::{SerializeOptions, serialize_node};
use crate::tree::{NodeRef, parse_document};
use crate::xdm::item::Item;
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;
use crate::xpath::describe::describe_sequence;

use super::{CompileOptions, Transformer, compile};

pub(crate) const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

/// run_xsl, and the messages xsl:message wrote (each as its string value).
pub(crate) fn run_xsl_messages(xsl: &str, source: Option<&str>) -> (String, Vec<String>) {
    let messages = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = messages.clone();
    let result = run_xsl_with(xsl, source, move |results| {
        if let Ok(mut m) = kept.lock() {
            m.extend(results.messages.iter().map(|m| m.content.iter().map(|i| crate::xdm::item::string_value(i).unwrap_or_default()).collect::<String>()));
        }
    });
    let out = messages.lock().map(|m| m.clone()).unwrap_or_default();
    (result, out)
}

/// The result of xsl on source (the global context item and the initial match selection, when given): a document
/// node serialized, other items as describe_sequence writes them (strings bare); or the code of the error.
pub(crate) fn run_xsl(xsl: &str, source: Option<&str>) -> String {
    run_xsl_with(xsl, source, |_| {})
}

/// run_xsl with the transformer set up by configure first (its parameters, its initial mode or function).
pub(crate) fn run_xsl_configured(xsl: &str, source: Option<&str>, configure: impl FnOnce(&mut Transformer)) -> String {
    run_full(xsl, source, &CompileOptions::default(), configure, |_| {}, false)
}

/// The principal result serialized as the stylesheet's output definition says (or the error's code).
pub(crate) fn serialize_xsl(xsl: &str, source: Option<&str>) -> String {
    run_full(xsl, source, &CompileOptions::default(), |_| {}, |_| {}, true)
}

/// The base URI the main stylesheet of run_modules has; the modules are named relative to it.
pub(crate) const MAIN_URI: &str = "http://example.com/m/main.xsl";

/// CompileOptions for a main stylesheet at MAIN_URI whose modules (relative URI, text) are prepared documents -
/// nothing else is read.
pub(crate) fn module_options(modules: &[(&str, &str)]) -> CompileOptions {
    let mut resources = crate::xpath::resources::Resources::none();
    for (name, text) in modules {
        let uri = crate::core::uri::resolve_reference(name, MAIN_URI).unwrap_or_default();
        let options = ParseOptions { base_uri: uri.clone(), element_lines: true, ..ParseOptions::default() };
        let doc = parse_document(text.as_bytes(), &options).expect("the module parses");
        resources.documents.insert(uri, doc);
    }
    CompileOptions { base_uri: MAIN_URI.to_owned(), resources: std::sync::Arc::new(resources), ..CompileOptions::default() }
}

/// CompileOptions whose packages are the ones the texts hold, each under the name and version its xsl:package gives.
pub(crate) fn package_options(packages: &[&str]) -> CompileOptions {
    let packages = packages
        .iter()
        .map(|text| {
            let doc = parse_document(text.as_bytes(), &ParseOptions::default()).expect("the package parses");
            super::PackageSource { doc, base_uri: String::new(), name: None, version: None }
        })
        .collect();
    CompileOptions { packages, ..CompileOptions::default() }
}

/// run_xsl with the packages xsl:use-package can name.
pub(crate) fn run_packages(xsl: &str, packages: &[&str], source: Option<&str>) -> String {
    run_full(xsl, source, &package_options(packages), |_| {}, |_| {}, false)
}

/// run_xsl compiled with options (its packages, its prepared documents), and what the transformation gave shown to
/// seen.
pub(crate) fn run_options(xsl: &str, source: Option<&str>, options: &CompileOptions, seen: impl FnOnce(&super::Results)) -> String {
    run_full_in(xsl, source, options, |_| {}, seen, false, |dc| dc.resources = options.resources.clone())
}

/// run_packages with the transformer set up by configure first.
pub(crate) fn run_packages_configured(xsl: &str, packages: &[&str], source: Option<&str>, configure: impl FnOnce(&mut Transformer)) -> String {
    run_full(xsl, source, &package_options(packages), configure, |_| {}, false)
}

/// run_xsl with the main stylesheet at MAIN_URI and its modules prepared; serialized: by its output definition.
pub(crate) fn run_modules(xsl: &str, modules: &[(&str, &str)], source: Option<&str>, serialized: bool) -> String {
    run_full(xsl, source, &module_options(modules), |_| {}, |_| {}, serialized)
}

/// run_xsl with static parameters (name, value as xs:untypedAtomic) given when the stylesheet is compiled.
pub(crate) fn run_static(xsl: &str, params: &[(&str, &str)]) -> String {
    let static_params = params
        .iter()
        .map(|(name, value)| {
            let name = crate::xdm::item::QNameValue { prefix: String::new(), uri: String::new(), local: (*name).to_owned() };
            (name, vec![Item::Atomic(crate::xdm::item::Atomic::from_string(*value, crate::xdm::types::Type::UntypedAtomic))])
        })
        .collect();
    run_full(xsl, None, &CompileOptions { static_params, ..CompileOptions::default() }, |_| {}, |_| {}, false)
}

fn run_xsl_with(xsl: &str, source: Option<&str>, seen: impl FnOnce(&super::Results)) -> String {
    run_full(xsl, source, &CompileOptions::default(), |_| {}, seen, false)
}

/// run_xsl with the dynamic context set up by setup first (its collations, its resources).
pub(crate) fn run_xsl_dc(xsl: &str, source: Option<&str>, setup: impl FnOnce(&mut DynamicContext)) -> String {
    run_full_in(xsl, source, &CompileOptions::default(), |_| {}, |_| {}, false, setup)
}

/// run_xsl_dc for the tests of how a stream is read: what section 19 does not find streamable runs too
/// (CompileOptions::allow_unstreamable), read whole or as a stream as the processor can.
pub(crate) fn run_stream_dc(xsl: &str, source: Option<&str>, setup: impl FnOnce(&mut DynamicContext)) -> String {
    run_full_in(xsl, source, &CompileOptions { allow_unstreamable: true, ..CompileOptions::default() }, |_| {}, |_| {}, false, setup)
}

fn run_full(xsl: &str, source: Option<&str>, options: &CompileOptions, configure: impl FnOnce(&mut Transformer), seen: impl FnOnce(&super::Results), serialized: bool) -> String {
    run_full_in(xsl, source, options, configure, seen, serialized, |_| {})
}

pub(crate) fn run_full_in(xsl: &str, source: Option<&str>, options: &CompileOptions, configure: impl FnOnce(&mut Transformer), seen: impl FnOnce(&super::Results), serialized: bool, setup: impl FnOnce(&mut DynamicContext)) -> String {
    // With the lines of its elements, as a stylesheet module is read: every test runs with the places in it.
    let doc = match parse_document(xsl.as_bytes(), &ParseOptions { element_lines: true, ..ParseOptions::default() }) {
        Ok(d) => d,
        Err(e) => return format!("XML: {}", e.describe()),
    };
    let stylesheet = match compile(&doc, options) {
        Ok(s) => s,
        Err(e) => return code_of(&e),
    };
    let mut transformer = Transformer::new(stylesheet);
    if let Some(source) = source {
        let doc = parse_document(source.as_bytes(), &ParseOptions::default()).expect("the source parses");
        transformer.global_context_item = Some(Item::Node(NodeRef::root(&doc)));
    }
    configure(&mut transformer);
    let mut dc = DynamicContext::default();
    setup(&mut dc);
    match transformer.run(&mut dc) {
        Ok(results) if serialized => transformer.serialize(&results, &mut dc).unwrap_or_else(|e| code_of(&e)),
        Ok(results) => {
            seen(&results);
            describe(&results)
        }
        Err(e) => code_of(&e),
    }
}

/// An error's code: the local name for the standard errors, Q{uri}local for one in a namespace of its own.
fn code_of(e: &crate::core::error::XPathError) -> String {
    match e.code_namespace.as_deref() {
        Some(uri) if uri != crate::xpath::context::ERR_NAMESPACE => format!("Q{{{uri}}}{}", e.code),
        _ => e.code.clone(),
    }
}

pub(crate) fn describe(results: &super::Results) -> String {
    {
        match results.principal.as_slice() {
            [Item::Node(n)] if n.kind() == crate::tree::NodeKind::Document => serialize_node(n, &SerializeOptions { omit_xml_declaration: true }),
            items => describe_sequence(items),
        }
    }
}
