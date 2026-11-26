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
    run_full(xsl, source, configure, |_| {}, false)
}

/// The principal result serialized as the stylesheet's output definition says (or the error's code).
pub(crate) fn serialize_xsl(xsl: &str, source: Option<&str>) -> String {
    run_full(xsl, source, |_| {}, |_| {}, true)
}

fn run_xsl_with(xsl: &str, source: Option<&str>, seen: impl FnOnce(&super::Results)) -> String {
    run_full(xsl, source, |_| {}, seen, false)
}

fn run_full(xsl: &str, source: Option<&str>, configure: impl FnOnce(&mut Transformer), seen: impl FnOnce(&super::Results), serialized: bool) -> String {
    let doc = match parse_document(xsl.as_bytes(), &ParseOptions::default()) {
        Ok(d) => d,
        Err(e) => return format!("XML: {}", e.describe()),
    };
    let stylesheet = match compile(&doc, &CompileOptions::default()) {
        Ok(s) => s,
        Err(e) => return e.code,
    };
    let mut transformer = Transformer::new(stylesheet);
    if let Some(source) = source {
        let doc = parse_document(source.as_bytes(), &ParseOptions::default()).expect("the source parses");
        transformer.global_context_item = Some(Item::Node(NodeRef::root(&doc)));
    }
    configure(&mut transformer);
    let mut dc = DynamicContext::default();
    match transformer.run(&mut dc) {
        Ok(results) if serialized => transformer.serialize(&results, &mut dc).unwrap_or_else(|e| e.code),
        Ok(results) => {
            seen(&results);
            describe(&results)
        }
        Err(e) => e.code,
    }
}

fn describe(results: &super::Results) -> String {
    {
        match results.principal.as_slice() {
            [Item::Node(n)] if n.kind() == crate::tree::NodeKind::Document => serialize_node(n, &SerializeOptions { omit_xml_declaration: true }),
            items => describe_sequence(items),
        }
    }
}
