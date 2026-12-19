//! Running w3c/qt3tests: every test case that applies to XPath 3.1 (or with --lang xquery, to XQuery 3.1), evaluated in its environment and judged by its
//! assertions the way the suite's guide (guide/running.html) and the catalog schema describe them ("kxtest qt3run"),
//! and two runs compared ("kxtest qt3compare").

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use kx::collation::{Collation, Collations, html_ascii_case_insensitive};
use kx::core::error::XPathError;
use kx::core::xmlchars::XmlVersion;
use kx::host::{file_uri_of, read_file, run_with_stack, write_file};
use kx::serialize::{SerializationParams, SerializeOptions, serialize, serialize_node};
use kx::tree::{Document, NamespaceBinding, NodeKind, NodeRef, in_scope_bindings, parse_document};
use kx::xdm::deep_equal::deep_equal;
use kx::xdm::item::{Item, QNameValue, Sequence, effective_boolean_value, string_value};
use kx::xdm::types::Type;
use kx::xml::ParseOptions;
use kx::format::number::DecimalFormat;
use kx::xpath::context::{CODEPOINT_COLLATION, DecimalFormats};
use kx::xpath::describe::describe_sequence_within;
use kx::xpath::sequence_types::{coerce_argument, parse_resolved_sequence_type};
use kx::xpath::resources::{Resources, TextResource};
use kx::xpath::{DynamicContext, StaticContext, compile_xpath, compile_xquery, evaluate};
use kx::core::uri::resolve_reference;

use crate::qt3::{applies_to_xpath31, applies_to_xquery31};
use crate::suite_xml::{attribute, child_elements, field, has_attribute, host, load, local_name, print};

/// The stack an evaluation runs on (the parser's nesting limit needs far less; this leaves room).
pub(crate) const CASE_STACK: usize = 64 * 1024 * 1024;

/// The implicit timezone the cases are evaluated and compared in: UTC, the dynamic context's default, so the results
/// do not depend on the machine's timezone.
const JUDGE_TIMEZONE: i16 = 0;

#[derive(Clone, Debug)]
pub struct Qt3RunOptions {
    /// Only the test sets whose name starts with it.
    pub prefix: String,
    /// Only this test set.
    pub set: String,
    /// Only this test case.
    pub test_case: String,
    pub time_limit_ms: u32,
    pub max_sequence_length: usize,
    /// The most bytes one test case's evaluation may make (KXLM0003 beyond it).
    pub max_bytes: u64,
    /// No summary on stdout.
    pub quiet: bool,
    /// The cases that apply to XQuery 3.1, not to XPath 3.1.
    pub xquery: bool,
}

impl Default for Qt3RunOptions {
    fn default() -> Self {
        Self { prefix: String::new(), set: String::new(), test_case: String::new(), time_limit_ms: 5000, max_sequence_length: 2_000_000, max_bytes: 1 << 30, quiet: false, xquery: false }
    }
}

pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

/// fn:normalize-space: XML white space collapsed to single spaces and trimmed.
pub(crate) fn collapse_space(s: &str) -> String {
    s.split([' ', '\t', '\r', '\n']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

pub(crate) fn is_true_attribute(element: &NodeRef, name: &str) -> bool {
    matches!(trim(&attribute(element, name)), "true" | "1")
}

/// The library's own errors: not built yet (KXNI), a limit (KXLM), and failures of the run itself.
pub(crate) fn is_own_error(code: &str) -> bool {
    code.starts_with("KX") || code == "EXCEPTION"
}

/// The file: URI of path (made absolute).
pub(crate) fn file_uri(path: &Path) -> String {
    file_uri_of(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

// --- Dependencies ---

/// The suite's case-blind collation: catalog-schema.xsd says its tests compare only ASCII letters, case-blind, in
/// the English alphabet's order - which the HTML ASCII case-insensitive collation is.
pub(crate) const CASEBLIND: &str = "http://www.w3.org/2010/09/qt-fots-catalog/collation/caseblind";

/// The collations the cases can name: InDesign's ICU for the UCA (when it is found), and caseblind.
pub(crate) fn collations() -> Arc<Collations> {
    static COLLATIONS: OnceLock<Arc<Collations>> = OnceLock::new();
    COLLATIONS
        .get_or_init(|| {
            let mut c = Collations { uca: kx_win::icu::uca_provider(), ..Collations::default() };
            c.named.insert(CASEBLIND.to_owned(), html_ascii_case_insensitive());
            Arc::new(c)
        })
        .clone()
}

/// Whether this processor has the feature, language, version ... a dependency names; xquery: for XQuery 3.1, which
/// has modules and serialization (XQuery's optional features) and no XPath 1.0 compatibility mode.
fn has(kind: &str, value: &str, xquery: bool) -> bool {
    match kind {
        "feature" => {
            // xpath-1.0-compatibility: a case that depends on it is evaluated in that mode (compatibility_wanted).
            matches!(value, "fn-transform-XSLT" | "fn-load-xquery-module" | "fn-transform-XSLT30" | "fn-format-integer-CLDR" | "namespace-axis" | "higherOrderFunctions" | "infoset-dtd" | "arbitraryPrecisionDecimal" | "non_empty_sequence_collection" | "non_unicode_codepoint_collation")
                || (matches!(value, "simple-uca-fallback" | "advanced-uca-fallback") && collations().uca.is_some())
                || if xquery { matches!(value, "moduleImport" | "serialization") } else { value == "xpath-1.0-compatibility" }
        }
        "xsd-version" => value == "1.1",
        // A case for XML 1.0's characters or for XML 1.1's is evaluated with them (xml11_wanted); the editions of XML
        // 1.0 before the fifth had other names.
        "xml-version" => value.split_whitespace().any(|v| matches!(v, "1.0" | "1.0:5+" | "1.1")),
        "language" => kx::format::language(Some(value)).is_some(),
        "default-language" => value == "en",
        "format-integer-sequence" => kx::format::numbering::supports_numbering(value),
        "calendar" => kx::format::datetime::supports_calendar(value),
        "unicode-normalization-form" => matches!(value, "NFC" | "NFD" | "NFKC" | "NFKD" | "FULLY-NORMALIZED"),
        _ => false,
    }
}

/// Whether the dependencies ask for XPath 1.0 compatibility mode.
fn compatibility_wanted(dependencies: &[NodeRef]) -> bool {
    dependencies.iter().any(|d| attribute(d, "type") == "feature" && trim(&attribute(d, "value")) == "xpath-1.0-compatibility" && trim(&attribute(d, "satisfied")) != "false")
}

/// Whether the dependencies ask for XML 1.1 and not for XML 1.0: strings may hold XML 1.1's characters, and assert-xml
/// reads XML 1.1.
fn xml11_wanted(dependencies: &[NodeRef]) -> bool {
    dependencies.iter().any(|d| {
        let value = attribute(d, "value");
        let has = |version: &str| value.split_whitespace().any(|v| v == version);
        attribute(d, "type") == "xml-version" && has("1.1") && !has("1.0") && !has("1.0:5+")
    })
}

/// What a case is evaluated with, as its dependencies ask.
#[derive(Clone, Copy, Default)]
struct Mode {
    /// XPath 1.0 compatibility mode.
    compatibility: bool,
    /// XML 1.1's characters, not XML 1.0's.
    xml11: bool,
    /// The test's query is XQuery 3.1 (its assertions stay XPath).
    xquery: bool,
}

/// None when the dependency is satisfied, else what is missing.
fn unsatisfied(dependency: &NodeRef, xquery: bool) -> Option<String> {
    let kind = attribute(dependency, "type");
    if kind == "spec" {
        return None;
    }
    let value = attribute(dependency, "value");
    let value = trim(&value);
    let wanted = trim(&attribute(dependency, "satisfied")) != "false";
    if has(&kind, value, xquery) == wanted {
        return None;
    }
    Some(format!("dependency {kind}={value}{}", if wanted { "" } else { " (absent)" }))
}

// --- Environments ---

#[derive(Clone, Default)]
struct Environment {
    /// Why this processor does not provide it ("" when it does): the case is n/a.
    unusable: String,
    /// Why evaluating a part of it failed ("" when it did not): the case fails.
    failed: String,
    namespaces: BTreeMap<String, String>,
    base_uri: String,
    /// Whether a <static-base-uri> gave base_uri (otherwise a query's is the file it is in).
    static_base_given: bool,
    context_item: Option<Item>,
    variable_names: Vec<QNameValue>,
    variable_values: Vec<Sequence>,
    /// Its <decimal-format> elements; None when it has none.
    decimal_formats: Option<Arc<DecimalFormats>>,
    /// The collation a <collation default="true"> names.
    default_collation: Option<String>,
    /// What fn:doc and the others read: files, and its sources under their URIs.
    resources: Arc<Resources>,
}

type EnvPtr = Arc<Environment>;

/// A static context with env's namespaces: a zero-length prefix declares the default namespace for elements and
/// types (catalog-schema.xsd, the namespace element).
fn static_context_of(env: &Environment) -> StaticContext {
    let mut sc = StaticContext { collations: Some(collations()), ..StaticContext::default() };
    for (prefix, uri) in &env.namespaces {
        if prefix.is_empty() {
            sc.default_element_namespace.clone_from(uri);
        } else {
            sc.namespaces.insert(prefix.clone(), uri.clone());
        }
    }
    sc.decimal_formats.clone_from(&env.decimal_formats);
    if let Some(collation) = &env.default_collation {
        sc.default_collation.clone_from(collation);
    }
    sc
}

/// The namespace URI prefix is bound to at element (its in-scope namespaces), if any.
fn uri_in_scope(element: &NodeRef, prefix: &str) -> Option<String> {
    let names = element.doc.names();
    in_scope_bindings(&element.doc, element.index).into_iter().find(|b| names.prefix(b.prefix) == prefix).map(|b| names.uri_text(b.uri).to_owned())
}

/// The one character of element's attribute name into field, when it has the attribute.
fn read_character(element: &NodeRef, name: &str, field: &mut char) -> Result<(), String> {
    if !has_attribute(element, name) {
        return Ok(());
    }
    let value = attribute(element, name);
    let mut chars = value.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            *field = c;
            Ok(())
        }
        _ => Err(format!("{name}=\"{value}\" is not one character")),
    }
}

/// An environment's <decimal-format>, added to formats: its properties (one character each, but infinity and NaN),
/// checked; its name a lexical QName resolved with the element's own namespaces (the catalog declares them on it).
fn read_decimal_format(element: &NodeRef, formats: &mut DecimalFormats) -> Result<(), String> {
    let mut format = DecimalFormat::default();
    read_character(element, "decimal-separator", &mut format.decimal_separator)?;
    read_character(element, "grouping-separator", &mut format.grouping_separator)?;
    read_character(element, "exponent-separator", &mut format.exponent_separator)?;
    read_character(element, "minus-sign", &mut format.minus_sign)?;
    read_character(element, "percent", &mut format.percent)?;
    read_character(element, "per-mille", &mut format.per_mille)?;
    read_character(element, "zero-digit", &mut format.zero_digit)?;
    read_character(element, "digit", &mut format.digit)?;
    read_character(element, "pattern-separator", &mut format.pattern_separator)?;
    if has_attribute(element, "infinity") {
        format.infinity = attribute(element, "infinity");
    }
    if has_attribute(element, "NaN") {
        format.nan = attribute(element, "NaN");
    }
    format.check()?;
    let name = attribute(element, "name");
    let name = trim(&name);
    if name.is_empty() {
        formats.unnamed = format;
        return Ok(());
    }
    let (prefix, local) = name.split_once(':').unwrap_or(("", name));
    let uri = if prefix.is_empty() { String::new() } else { uri_in_scope(element, prefix).ok_or_else(|| format!("the prefix {prefix} is not bound"))? };
    formats.named.insert((uri, local.to_owned()), format);
    Ok(())
}

/// The value of text evaluated in env (its namespaces, variables and context item); result, when given, is bound to
/// $result.
fn evaluate_in(env: &Environment, text: &str, options: &Qt3RunOptions, result: Option<&Sequence>, query_base: Option<&str>) -> Result<Sequence, XPathError> {
    evaluate_in_mode(env, text, options, result, query_base, Mode::default()).map(|(value, _)| value)
}

/// evaluate_in, as mode says; with a query's serialization parameters.
fn evaluate_in_mode(env: &Environment, text: &str, options: &Qt3RunOptions, result: Option<&Sequence>, query_base: Option<&str>, mode: Mode) -> Result<(Sequence, Option<SerializationParams>), XPathError> {
    let mut sc = static_context_of(env);
    sc.compatibility = mode.compatibility;
    sc.base_uri = match query_base {
        Some(base) if !env.static_base_given => base.to_owned(),
        _ => env.base_uri.clone(),
    };
    sc.variables.clone_from(&env.variable_names);
    let mut dc = DynamicContext::default();
    if mode.xml11 {
        dc.xml_version = XmlVersion::V1_1;
    }
    dc.variables = env.variable_values.iter().cloned().map(Into::into).collect();
    dc.resources = env.resources.clone();
    dc.transform_host = Some(Arc::new(kx::xslt::TransformFn::default()));
    dc.collations = collations();
    if let Some(result) = result {
        sc.variables.push(QNameValue { prefix: String::new(), uri: String::new(), local: "result".into() });
        dc.variables.push(result.clone().into());
    }
    // An assertion over a result of one item, where the environment gives none, has it as the context item (the
    // assertions of some module tests are paths from it).
    match (&env.context_item, result.map(Vec::as_slice)) {
        (Some(item), _) => dc.set_context_item(item.clone()),
        (None, Some([item])) => dc.set_context_item(item.clone()),
        _ => {}
    }
    dc.limits.time_limit_ms = options.time_limit_ms;
    dc.limits.max_sequence_length = options.max_sequence_length;
    dc.limits.max_bytes = options.max_bytes;
    let compiled = if mode.xquery { compile_xquery(text, &sc, &dc.resources)? } else { compile_xpath(text, &sc)? };
    Ok((evaluate(&compiled, &mut dc)?, compiled.output().cloned()))
}

/// The environment an <environment> element describes; folder: where its files are.
fn build_environment(element: &NodeRef, folder: &Path, options: &Qt3RunOptions) -> EnvPtr {
    let mut env = Environment { base_uri: file_uri(&folder.join("catalog.xml")), ..Environment::default() };
    let mut resources = Resources { decoder: host().decoder, ..Resources::files() };
    let mut params = Vec::new();
    let mut context_item = None;
    let mut decimal_formats: Option<DecimalFormats> = None;
    for child in child_elements(element) {
        match local_name(&child) {
            "namespace" => {
                env.namespaces.insert(attribute(&child, "prefix"), attribute(&child, "uri"));
            }
            "static-base-uri" => {
                let uri = attribute(&child, "uri");
                env.base_uri = if uri == "#UNDEFINED" { String::new() } else { uri };
                env.static_base_given = true;
            }
            "source" => {
                let validation = attribute(&child, "validation");
                if !trim(&validation).is_empty() && trim(&validation) != "skip" {
                    env.unusable = "schema validation of a source".into();
                    return Arc::new(env);
                }
                // Read from its file (its base URI); found by fn:doc under its uri, resolved against the
                // environment's base, or else under the file's.
                let location = file_uri(&folder.join(attribute(&child, "file")));
                let uri = attribute(&child, "uri");
                let uri = trim(&uri);
                let document_uri = if uri.is_empty() { location.clone() } else { resolve_reference(uri, &env.base_uri).unwrap_or_else(|| uri.to_owned()) };
                let role = attribute(&child, "role");
                let role = trim(&role);
                let doc = match resources.read_document(&location, "", &document_uri) {
                    Ok(doc) => doc,
                    // Only for fn:doc: left out, so that fn:doc fails on it as the case expects.
                    Err(_) if role.is_empty() => continue,
                    Err(e) => {
                        env.unusable = format!("source not read: {e}");
                        return Arc::new(env);
                    }
                };
                resources.documents.insert(document_uri, doc.clone());
                if role == "." {
                    env.context_item = Some(Item::Node(NodeRef::root(&doc)));
                } else if let Some(name) = role.strip_prefix('$').filter(|n| !n.is_empty()) {
                    env.variable_names.push(QNameValue { prefix: String::new(), uri: String::new(), local: name.to_owned() });
                    env.variable_values.push(vec![Item::Node(NodeRef::root(&doc))]);
                }
            }
            "param" => params.push(child),
            "context-item" => context_item = Some(child),
            "collation" => {
                let uri = trim(&attribute(&child, "uri")).to_owned();
                if uri != CODEPOINT_COLLATION && collations().resolve(&uri).is_err() {
                    env.unusable = format!("collation {uri}");
                    return Arc::new(env);
                }
                if trim(&attribute(&child, "default")) == "true" {
                    env.default_collation = Some(uri);
                }
            }
            "decimal-format" => {
                if let Err(e) = read_decimal_format(&child, decimal_formats.get_or_insert_with(DecimalFormats::default)) {
                    env.failed = format!("environment: decimal-format: {e}");
                    return Arc::new(env);
                }
            }
            "resource" => {
                // Found by fn:unparsed-text and fn:json-doc under its uri (or its file's), its encoding and
                // media-type the external information about it.
                let path = folder.join(attribute(&child, "file"));
                let uri = attribute(&child, "uri");
                let uri = trim(&uri);
                let key = if uri.is_empty() { file_uri(&path) } else { resolve_reference(uri, &env.base_uri).unwrap_or_else(|| uri.to_owned()) };
                let bytes = match read_file(&path.to_string_lossy()) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        env.unusable = format!("resource not read: {e}");
                        return Arc::new(env);
                    }
                };
                let given = |name: &str| Some(attribute(&child, name)).filter(|v| !trim(v).is_empty()).map(|v| trim(&v).to_owned());
                resources.texts.insert(key, TextResource { bytes, encoding: given("encoding"), media_type: given("media-type") });
            }
            "collection" => {
                // Under its uri ("" the default collection): its sources' documents (found by fn:doc under their
                // files' URIs, which fn:uri-collection gives) or the value of its query.
                let uri = attribute(&child, "uri");
                let uri = trim(&uri);
                let key = if uri.is_empty() { String::new() } else { resolve_reference(uri, &env.base_uri).unwrap_or_else(|| uri.to_owned()) };
                let mut items = Sequence::new();
                let mut uris = Vec::new();
                for part in child_elements(&child) {
                    match local_name(&part) {
                        "source" => {
                            let location = file_uri(&folder.join(attribute(&part, "file")));
                            let doc = match resources.documents.get(&location) {
                                Some(doc) => doc.clone(),
                                None => match resources.read_document(&location, "", &location) {
                                    Ok(doc) => doc,
                                    Err(e) => {
                                        env.unusable = format!("collection source not read: {e}");
                                        return Arc::new(env);
                                    }
                                },
                            };
                            resources.documents.insert(location.clone(), doc.clone());
                            items.push(Item::Node(NodeRef::root(&doc)));
                            uris.push(location);
                        }
                        "query" => match evaluate_in(&env, &part.string_value(), options, None, None) {
                            Ok(value) => items.extend(value),
                            Err(e) => {
                                env.failed = format!("environment: collection query: {}: {}", e.code, e.message);
                                return Arc::new(env);
                            }
                        },
                        _ => {}
                    }
                }
                if !uris.is_empty() {
                    resources.uri_collections.insert(key.clone(), uris);
                }
                resources.collections.insert(key, items);
            }
            tag @ ("schema" | "function-library") => {
                env.unusable = format!("environment {tag}");
                return Arc::new(env);
            }
            _ => {}
        }
    }
    env.decimal_formats = decimal_formats.map(Arc::new);
    env.resources = Arc::new(resources);
    if let Err(e) = evaluate_parts(&mut env, &params, context_item.as_ref(), options) {
        env.failed = format!("environment: {}: {}", e.code, e.message);
    }
    Arc::new(env)
}

/// The params and the context item of an environment, evaluated in it.
fn evaluate_parts(env: &mut Environment, params: &[NodeRef], context_item: Option<&NodeRef>, options: &Qt3RunOptions) -> Result<(), XPathError> {
    for param in params {
        let mut value = evaluate_in(env, &attribute(param, "select"), options, None, None)?;
        let declared = attribute(param, "as");
        if !trim(&declared).is_empty() {
            value = coerce_argument(value, &parse_resolved_sequence_type(trim(&declared), &static_context_of(env))?)?;
        }
        let name = attribute(param, "name");
        let name = trim(&name);
        let (uri, local) = match name.split_once(':') {
            // The prefix is declared on the <param> element itself, or in the environment.
            Some((prefix, local)) => (uri_in_scope(param, prefix).or_else(|| env.namespaces.get(prefix).cloned()).unwrap_or_default(), local),
            None => (String::new(), name),
        };
        env.variable_names.push(QNameValue { prefix: String::new(), uri, local: local.to_owned() });
        env.variable_values.push(value);
    }
    if let Some(context_item) = context_item {
        let value = evaluate_in(env, &attribute(context_item, "select"), options, None, None)?;
        if let [item] = value.as_slice() {
            env.context_item = Some(item.clone());
        }
    }
    Ok(())
}

// --- Running a case ---

#[derive(Default)]
struct Outcome {
    error: bool,
    code: String,
    /// Without the code and the place.
    message: String,
    /// "<line>:<column>", or "".
    place: String,
    value: Sequence,
    /// A query's serialization parameters (None: an XPath expression's, the defaults).
    output: Option<SerializationParams>,
}

impl Outcome {
    /// "CODE: message [line:column]"
    fn error_text(&self) -> String {
        if self.place.is_empty() { format!("{}: {}", self.code, self.message) } else { format!("{}: {} [{}]", self.code, self.message, self.place) }
    }
}

fn run_case(env: &Environment, expression: &str, options: &Qt3RunOptions, query_base: &str, mode: Mode) -> Outcome {
    match evaluate_in_mode(env, expression, options, None, Some(query_base), mode) {
        Ok((value, output)) => Outcome { value, output, ..Outcome::default() },
        Err(e) => Outcome {
            error: true,
            place: if e.line != 0 { format!("{}:{}", e.line, e.column) } else { String::new() },
            // An error in a namespace other than err's is written as the catalogue writes it: Q{uri}local.
            code: e.code_namespace.map_or(e.code.clone(), |uri| format!("Q{{{uri}}}{}", e.code)),
            message: e.message,
            ..Outcome::default()
        },
    }
}

// --- Serializing a result, and comparing XML (assert-xml) ---

fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The result serialized as XML (no declaration, no indentation): nodes as they are, a document as its children,
/// adjacent atomic values separated by a space, arrays flattened (Serialization 3.1, sequence normalization). None
/// for what cannot be serialized (attribute and namespace nodes on their own, maps and functions: SENR0001).
pub(crate) fn serialize_result(value: &[Item]) -> Option<String> {
    serialize_result_as(value, false)
}

/// serialize_result; with xml11 as XML 1.1: a prefix the tree undeclares is undeclared, and the characters only XML
/// 1.1 has are character references.
pub(crate) fn serialize_result_as(value: &[Item], xml11: bool) -> Option<String> {
    let options = SerializeOptions { omit_xml_declaration: true };
    let xml11_params = SerializationParams { version: "1.1".into(), undeclare_prefixes: true, omit_xml_declaration: true, ..SerializationParams::default() };
    let mut out = String::new();
    let mut previous_atomic = false;
    let mut pending: Vec<Item> = value.iter().rev().cloned().collect();
    while let Some(item) = pending.pop() {
        match &item {
            Item::Array(array) => {
                for member in array.members().iter().rev() {
                    pending.extend(member.iter().rev().cloned());
                }
            }
            Item::Map(_) | Item::Function(_) => return None,
            Item::Node(node) => {
                if matches!(node.kind(), NodeKind::Attribute | NodeKind::Namespace) {
                    return None;
                }
                if xml11 {
                    out += &serialize(std::slice::from_ref(&item), &xml11_params, &mut || Ok(())).ok()?;
                } else {
                    out += &serialize_node(node, &options);
                }
                previous_atomic = false;
            }
            Item::Atomic(_) => {
                if previous_atomic {
                    out.push(' ');
                }
                out += &escape_text(&string_value(&item).ok()?);
                previous_atomic = true;
            }
        }
    }
    Some(out)
}

fn sorted_bindings(doc: &Document, element: u32) -> Vec<NamespaceBinding> {
    let mut b = in_scope_bindings(doc, element);
    b.sort();
    b
}

fn same_element(doc: &Document, a: u32, b: u32, ignore_prefixes: bool) -> bool {
    let (na, nb) = (doc.name_of(a), doc.name_of(b));
    if na.fp != nb.fp || (!ignore_prefixes && na.prefix != nb.prefix) {
        return false;
    }
    let count = doc.attribute_count_of(a);
    if count != doc.attribute_count_of(b) {
        return false;
    }
    let (first_a, first_b) = (doc.first_attribute_of(a), doc.first_attribute_of(b));
    let attributes_match = (first_a..first_a + count).all(|i| {
        (first_b..first_b + count).any(|j| {
            let (x, y) = (doc.attribute_name(i), doc.attribute_name(j));
            x.fp == y.fp && doc.attribute_value(i) == doc.attribute_value(j) && (ignore_prefixes || x.prefix == y.prefix)
        })
    });
    if !attributes_match {
        return false;
    }
    if ignore_prefixes {
        return true;
    }
    let (ba, bb) = (sorted_bindings(doc, a), sorted_bindings(doc, b));
    ba.len() == bb.len() && ba.iter().zip(&bb).all(|(x, y)| x.prefix == y.prefix && doc.names().uri_text(x.uri) == doc.names().uri_text(y.uri))
}

/// Whether two XML fragments are the same tree: elements (names, attributes, namespaces unless ignore_prefixes),
/// text, comments and processing instructions. Not recursive.
/// Whitespace text outside the elements (at the top of either fragment) is not compared: canonical XML drops it.
#[cfg(test)]
pub(crate) fn same_xml(a: &str, b: &str, ignore_prefixes: bool) -> bool {
    compare_xml(a, b, ignore_prefixes, false, false)
}

#[cfg(test)]
fn same_xml_but_whitespace(a: &str, b: &str, ignore_prefixes: bool) -> bool {
    compare_xml(a, b, ignore_prefixes, true, false)
}

/// same_xml; with blank_anywhere, but for whitespace text nodes anywhere (not a pass: a note on a failure); with
/// xml11 the fragments are read as XML 1.1.
pub(crate) fn compare_xml(a: &str, b: &str, ignore_prefixes: bool, blank_anywhere: bool, xml11: bool) -> bool {
    // Both in one document, so their names share codes: <z><z>a</z><z>b</z></z>.
    let declaration = if xml11 { "<?xml version=\"1.1\"?>" } else { "" };
    let Ok(doc) = parse_document(format!("{declaration}<z><z>{a}</z><z>{b}</z></z>").as_bytes(), &ParseOptions::default()) else {
        return false;
    };
    let outer = NodeRef::document_element(&doc).index;
    let first = doc.first_child_of(outer);
    let second = doc.next_sibling_of(first);
    let children = |x: u32| {
        let mut out = Vec::new();
        let mut c = doc.first_child_of(x);
        while c != Document::NONE {
            out.push(c);
            c = doc.next_sibling_of(c);
        }
        out
    };
    let mut work = vec![(first, second)];
    while let Some((x, y)) = work.pop() {
        if doc.kind_of(x) != doc.kind_of(y) {
            return false;
        }
        match doc.kind_of(x) {
            NodeKind::Element => {
                if !same_element(&doc, x, y, ignore_prefixes) {
                    return false;
                }
                let (mut cx, mut cy) = (children(x), children(y));
                if x == first || blank_anywhere {
                    // Outside the result's elements, whitespace text is dropped, as canonicalization drops it.
                    let blank = |c: &u32| doc.kind_of(*c) == NodeKind::Text && doc.text_of(*c).chars().all(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'));
                    cx.retain(|c| !blank(c));
                    cy.retain(|c| !blank(c));
                }
                if cx.len() != cy.len() {
                    return false;
                }
                work.extend(cx.into_iter().zip(cy).rev());
            }
            NodeKind::ProcessingInstruction => {
                if doc.name_of(x).fp != doc.name_of(y).fp || doc.text_of(x) != doc.text_of(y) {
                    return false;
                }
            }
            _ => {
                if doc.text_of(x) != doc.text_of(y) {
                    return false;
                }
            }
        }
    }
    true
}

// --- Judging ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tri {
    False,
    True,
    Unknown,
}

fn of(b: bool) -> Tri {
    if b { Tri::True } else { Tri::False }
}

struct Judge<'a> {
    env: &'a Environment,
    options: &'a Qt3RunOptions,
    folder: &'a Path,
    outcome: &'a Outcome,
    /// What the case was evaluated with: its assertions read XML 1.1 when it did.
    mode: Mode,
    /// What the assertions that failed expected, separated by " | ".
    why: String,
}

impl Judge<'_> {
    fn check(&mut self, assertion: &NodeRef) -> Tri {
        let tag = local_name(assertion);
        match tag {
            "any-of" | "all-of" => {
                let any = tag == "any-of";
                let mut unknown = false;
                for child in child_elements(assertion) {
                    let t = self.check(&child);
                    if t == Tri::Unknown {
                        unknown = true;
                    } else if (t == Tri::True) == any {
                        return t;
                    }
                }
                if unknown { Tri::Unknown } else { of(!any) }
            }
            "not" => match child_elements(assertion).first() {
                None => Tri::Unknown,
                Some(child) => match self.check(child) {
                    Tri::Unknown => Tri::Unknown,
                    t => of(t == Tri::False),
                },
            },
            "error" => {
                let code = attribute(assertion, "code");
                let code = trim(&code);
                if !self.outcome.error || is_own_error(&self.outcome.code) {
                    let expected = if self.outcome.error { format!("the error {code}") } else { format!("an error {code}") };
                    return self.note(&expected);
                }
                if code == "*" || code == self.outcome.code { Tri::True } else { self.note(&format!("the error {code}")) }
            }
            // An error the query raised is no serialization error, but one its output declarations raised is.
            "assert-serialization-error" => {
                let code = attribute(assertion, "code");
                let code = trim(&code);
                let raised = if self.outcome.error { Err(self.outcome.code.clone()) } else { self.serialized().map_err(|e| e.code) };
                match raised {
                    Err(c) if code == "*" || c == code => Tri::True,
                    Err(c) => self.note(&format!("the serialization error {code}, not {c}")),
                    Ok(_) => self.note(&format!("the serialization error {code}")),
                }
            }
            "serialization-matches" => {
                let regex = match attribute(assertion, "file") {
                    file if !trim(&file).is_empty() => match read_file(&self.folder.join(trim(&file)).to_string_lossy()) {
                        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                        Err(e) => return self.note(&format!("{tag} (its file not read: {e})")),
                    },
                    _ => assertion.string_value(),
                };
                let what = format!("{tag} {}", trim(&regex));
                if self.outcome.error {
                    return self.note(&what);
                }
                let serialized = match self.serialized() {
                    Ok(s) => s,
                    Err(e) => return self.note(&format!("{what} (not serialized: {} {})", e.code, e.message)),
                };
                // fn:matches with the assertion's flags, its three arguments as $result.
                let atom = |s: &str| Item::Atomic(kx::xdm::item::Atomic::string(s));
                let args = vec![atom(&serialized), atom(&regex), atom(&attribute(assertion, "flags"))];
                match self.evaluate("matches($result[1], $result[2], $result[3])", self.options, Some(&args), None).and_then(|v| effective_boolean_value(&v)) {
                    Ok(true) => Tri::True,
                    Ok(false) => self.note(&format!("{what} (serialized: {})", serialized.chars().take(200).collect::<String>())),
                    Err(e) => self.note(&format!("{what} (not matched: {} {})", e.code, e.message)),
                }
            }
            _ if self.outcome.error => self.note(&format!("{tag} {}", trim(&assertion.string_value()))),
            _ => self.check_value(tag, assertion),
        }
    }

    fn note(&mut self, expected: &str) -> Tri {
        if self.why.len() < 400 {
            if !self.why.is_empty() {
                self.why += " | ";
            }
            self.why += expected;
        }
        Tri::False
    }

    /// An assertion's expression, with the characters the case was evaluated with.
    fn evaluate(&self, text: &str, options: &Qt3RunOptions, result: Option<&Sequence>, query_base: Option<&str>) -> Result<Sequence, XPathError> {
        evaluate_in_mode(self.env, text, options, result, query_base, Mode { xml11: self.mode.xml11, ..Mode::default() }).map(|(value, _)| value)
    }

    /// The result serialized with the query's serialization parameters.
    /// A case of XML 1.1 writes XML 1.1 where the version is the default 1.0 (K2-Serialization-7, -8).
    fn serialized(&self) -> Result<String, XPathError> {
        let mut params = self.outcome.output.clone().unwrap_or_default();
        if self.mode.xml11 && params.version == "1.0" {
            params.version = "1.1".into();
        }
        serialize(&self.outcome.value, &params, &mut || Ok(()))
    }

    /// A boolean expression with $result bound; false (noted) when it cannot be evaluated.
    fn holds(&mut self, text: &str, what: &str) -> Tri {
        match self.evaluate(text, self.options, Some(&self.outcome.value), None) {
            Ok(v) => match v.as_slice() {
                [Item::Atomic(a)] if a.ty() == Type::Boolean && a.as_bool() == Some(true) => Tri::True,
                _ => self.note(what),
            },
            Err(e) => self.note(&format!("{what} (not checked: {} {})", e.code, e.message)),
        }
    }

    /// The value of an expected-value expression; None (noted) when it cannot be evaluated.
    fn expected(&mut self, text: &str, what: &str) -> Option<Sequence> {
        match self.evaluate(&format!("({text})"), self.options, Some(&self.outcome.value), None) {
            Ok(v) => Some(v),
            Err(e) => {
                self.note(&format!("{what} (not checked: {} {})", e.code, e.message));
                None
            }
        }
    }

    fn check_value(&mut self, tag: &str, assertion: &NodeRef) -> Tri {
        let r = &self.outcome.value;
        let text = assertion.string_value();
        let what = format!("{tag} {}", trim(&text));
        match tag {
            "assert-true" | "assert-false" => {
                let ok = matches!(r.as_slice(), [Item::Atomic(a)] if a.ty().primitive() == Type::Boolean && a.as_bool() == Some(tag == "assert-true"));
                if ok { Tri::True } else { self.note(&what) }
            }
            "assert-empty" => {
                if r.is_empty() {
                    Tri::True
                } else {
                    self.note(&what)
                }
            }
            "assert-count" => {
                if r.len().to_string() == trim(&text) {
                    Tri::True
                } else {
                    self.note(&what)
                }
            }
            "assert-eq" => self.holds(&format!("$result eq ({text})"), &what),
            "assert-type" => self.holds(&format!("$result instance of {text}"), &what),
            "assert" => match self.evaluate(&text, self.options, Some(r), None).and_then(|v| effective_boolean_value(&v)) {
                Ok(true) => Tri::True,
                Ok(false) => self.note(&what),
                Err(e) => self.note(&format!("{what} (not checked: {} {})", e.code, e.message)),
            },
            "assert-deep-eq" => match self.expected(&text, &what) {
                None => Tri::False,
                Some(expected) => match deep_equal(r, &expected, JUDGE_TIMEZONE, &Collation::codepoint()) {
                    Ok(true) => Tri::True,
                    Ok(false) => self.note(&what),
                    Err(e) => self.note(&format!("{what} (not compared: {} {})", e.code, e.message)),
                },
            },
            "assert-permutation" => match self.expected(&text, &what) {
                None => Tri::False,
                Some(expected) if is_permutation(r, &expected) => Tri::True,
                Some(_) => self.note(&what),
            },
            "assert-string-value" => {
                let mut actual = match r.iter().map(string_value).collect::<Result<Vec<_>, _>>() {
                    Ok(values) => values.join(" "),
                    Err(e) => return self.note(&format!("{what} (no string value: {} {})", e.code, e.message)),
                };
                let mut expected = text.clone();
                if is_true_attribute(assertion, "normalize-space") {
                    actual = collapse_space(&actual);
                    expected = collapse_space(&expected);
                }
                if actual == expected { Tri::True } else { self.note(&what) }
            }
            "assert-xml" | "assert-serialization" => self.check_xml(assertion, &what),
            _ => {
                if self.why.is_empty() {
                    self.why = format!("unknown assertion {tag}");
                }
                Tri::Unknown
            }
        }
    }

    fn check_xml(&mut self, assertion: &NodeRef, what: &str) -> Tri {
        let mut expected = assertion.string_value();
        if has_attribute(assertion, "file") {
            match read_file(&self.folder.join(attribute(assertion, "file")).to_string_lossy()) {
                Ok(bytes) => expected = String::from_utf8_lossy(&bytes).into_owned(),
                Err(e) => return self.note(&format!("assert-xml (file not read: {e})")),
            }
        }
        let Some(actual) = serialize_result_as(&self.outcome.value, self.mode.xml11) else {
            return self.note("assert-xml (the result cannot be serialized)");
        };
        // The expected XML is a document (or a fragment): white space before its first markup and after its last is
        // not content (qt3 json-to-xml-039 puts a line break after the element). Text at either end is kept.
        let trimmed = expected.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        if trimmed.starts_with('<') && trimmed.ends_with('>') {
            expected = trimmed.to_owned();
        }
        if actual == expected || compare_xml(&actual, &expected, is_true_attribute(assertion, "ignore-prefixes"), false, self.mode.xml11) {
            return Tri::True;
        }
        self.note(&what[..what.floor_char_boundary(200)])
    }
}

fn is_permutation(actual: &[Item], expected: &[Item]) -> bool {
    if actual.len() != expected.len() {
        return false;
    }
    let mut used = vec![false; expected.len()];
    actual.iter().all(|a| {
        let found = (0..expected.len()).find(|&j| !used[j] && deep_equal(std::slice::from_ref(a), std::slice::from_ref(&expected[j]), JUDGE_TIMEZONE, &Collation::codepoint()) == Ok(true));
        if let Some(j) = found {
            used[j] = true;
        }
        found.is_some()
    })
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Verdict {
    pub(crate) verdict: String,
    pub(crate) detail: String,
}

impl Verdict {
    pub(crate) fn new(verdict: &str, detail: impl Into<String>) -> Self {
        Self { verdict: verdict.into(), detail: detail.into() }
    }
}

/// Whether some acceptable result of the case is an error.
fn expects_error(node: &NodeRef) -> bool {
    local_name(node) == "error" || child_elements(node).iter().any(expects_error)
}

fn judge_case(env: &Environment, outcome: &Outcome, assertion: &NodeRef, options: &Qt3RunOptions, folder: &Path, mode: Mode) -> Verdict {
    let mut judge = Judge { env, options, folder, outcome, mode, why: String::new() };
    let t = judge.check(assertion);
    if t == Tri::True {
        return Verdict::new("pass", if outcome.error { outcome.code.clone() } else { String::new() });
    }
    if t == Tri::Unknown {
        return Verdict::new("n/a", judge.why);
    }
    if outcome.error {
        if !is_own_error(&outcome.code) && expects_error(assertion) {
            return Verdict::new("wrongError", format!("{}; expected {}", outcome.error_text(), judge.why));
        }
        return Verdict::new("fail", outcome.error_text());
    }
    Verdict::new("fail", format!("got {}; expected {}", describe_sequence_within(&outcome.value, crate::x30run::shown()), judge.why))
}

// --- The run ---

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    pub(crate) pass: usize,
    pub(crate) wrong_error: usize,
    pub(crate) fail: usize,
    pub(crate) not_applicable: usize,
}

impl Counts {
    pub(crate) fn add(&mut self, verdict: &str) {
        match verdict {
            "pass" => self.pass += 1,
            "wrongError" => self.wrong_error += 1,
            "fail" => self.fail += 1,
            _ => self.not_applicable += 1,
        }
    }
    pub(crate) fn run(&self) -> usize {
        self.pass + self.wrong_error + self.fail
    }
    pub(crate) fn all(&self) -> usize {
        self.run() + self.not_applicable
    }
}

pub(crate) fn percent(part: usize, whole: usize) -> String {
    if whole == 0 {
        return "-".into();
    }
    format!("{:.1}%", 100.0 * part as f64 / whole as f64)
}

/// What a fail's detail is about, for counting the commonest reasons: an error's code and message without its place,
/// or the kind of assertion a wrong result did not meet.
pub(crate) fn reason_of(detail: &str) -> String {
    if detail.starts_with("got ") {
        let Some(e) = detail.find("; expected ") else {
            return "wrong result".into();
        };
        let expected = &detail[e + 11..];
        if expected.starts_with("an error ") {
            return "a value where an error was expected".into();
        }
        return format!("wrong result ({})", expected.split(' ').next().unwrap_or_default());
    }
    let place = detail.rfind(" [").unwrap_or(detail.len());
    detail[..detail.floor_char_boundary(place.min(90))].to_owned()
}

/// Runs the cases of the suite at root (its catalog.xml) and writes one line per case to out_tsv: verdict, test set,
/// test case, detail, expression. The verdicts: pass (the assertion holds); wrongError (an error was expected and
/// another one was raised: counted apart, as the guide asks); fail (anything else; the detail says what came
/// instead - the library's own errors, KXNI and KXLM, never count as an expected error); n/a (not run: a dependency
/// or a part of the environment this processor does not provide, or an assertion it cannot judge). Prints the counts
/// (unless quiet): by verdict, by test set prefix, the commonest reasons for fail, the time. Exit code 0.
pub fn run_qt3(root: &str, out_tsv: &str, options: &Qt3RunOptions) -> u8 {
    let started = Instant::now();
    let folder = Path::new(root);
    let catalog = match load(&folder.join("catalog.xml").to_string_lossy()) {
        Ok(doc) => doc,
        Err(e) => {
            print(&format!("catalog not read\t{e}"));
            return 0;
        }
    };
    let mut catalog_environments: BTreeMap<String, NodeRef> = BTreeMap::new();
    let mut catalog_built: BTreeMap<String, EnvPtr> = BTreeMap::new();
    let mut sets = Vec::new();
    for child in child_elements(&NodeRef::document_element(&catalog)) {
        match local_name(&child) {
            "environment" => {
                catalog_environments.insert(attribute(&child, "name"), child);
            }
            "test-set" => sets.push(child),
            _ => {}
        }
    }
    let empty_environment: EnvPtr = Arc::new(Environment::default());
    let mut tsv = String::from("verdict\tset\tcase\tdetail\texpression\n");
    let mut total = Counts::default();
    let mut by_prefix: BTreeMap<String, Counts> = BTreeMap::new();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    // The cases that took longest: milliseconds, "set\tcase\tverdict".
    let mut slowest: Vec<(u128, String)> = Vec::new();
    let mut sets_run = 0;
    for set_ref in &sets {
        let set_name = attribute(set_ref, "name");
        if (!options.set.is_empty() && set_name != options.set) || !set_name.starts_with(&options.prefix) {
            continue;
        }
        let set_file = folder.join(attribute(set_ref, "file"));
        let set_folder = set_file.parent().unwrap_or(folder).to_path_buf();
        // A query's static base URI, unless its environment gives one: the file it is in (catalog-schema.xsd).
        let set_base = file_uri(&set_file);
        let set_doc = match load(&set_file.to_string_lossy()) {
            Ok(doc) => doc,
            Err(e) => {
                print(&format!("test set not read\t{e}"));
                continue;
            }
        };
        let mut set_spec = String::new();
        let mut set_dependencies = Vec::new();
        let mut set_environments: BTreeMap<String, NodeRef> = BTreeMap::new();
        let mut set_built: BTreeMap<String, EnvPtr> = BTreeMap::new();
        let mut cases = Vec::new();
        for child in child_elements(&NodeRef::document_element(&set_doc)) {
            match local_name(&child) {
                "dependency" if attribute(&child, "type") == "spec" => set_spec = attribute(&child, "value"),
                "dependency" => set_dependencies.push(child),
                "environment" => {
                    set_environments.insert(attribute(&child, "name"), child);
                }
                "test-case" => cases.push(child),
                _ => {}
            }
        }
        let prefix = set_name.split('-').next().unwrap_or_default().to_owned();
        for test_case in &cases {
            let case_name = attribute(test_case, "name");
            if !options.test_case.is_empty() && case_name != options.test_case {
                continue;
            }
            let mut spec = set_spec.clone();
            let mut dependencies = set_dependencies.clone();
            let (mut test, mut result, mut environment) = (None, None, None);
            let mut modules = Vec::new();
            for child in child_elements(test_case) {
                match local_name(&child) {
                    "dependency" if attribute(&child, "type") == "spec" => spec = attribute(&child, "value"),
                    "dependency" => dependencies.push(child),
                    "module" => modules.push((attribute(&child, "uri"), file_uri(&set_folder.join(attribute(&child, "file"))))),
                    "test" => test = Some(child),
                    "result" => result = Some(child),
                    "environment" => environment = Some(child),
                    _ => {}
                }
            }
            if !(if options.xquery { applies_to_xquery31(&spec) } else { applies_to_xpath31(&spec) }) {
                continue;
            }
            let mut verdict = dependencies.iter().find_map(|d| unsatisfied(d, options.xquery)).map(|missing| Verdict::new("n/a", missing));
            // A query may be in a file, which is then its static base URI (catalog-schema.xsd).
            let mut query_base = set_base.clone();
            let expression = match &test {
                Some(t) if options.xquery && has_attribute(t, "file") => {
                    let path = set_folder.join(attribute(t, "file"));
                    query_base = file_uri(&path);
                    match read_file(&path.to_string_lossy()) {
                        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                        Err(e) => {
                            verdict.get_or_insert_with(|| Verdict::new("n/a", format!("query file not read: {e}")));
                            String::new()
                        }
                    }
                }
                _ => test.as_ref().map(NodeRef::string_value).unwrap_or_default(),
            };
            let mode = Mode { compatibility: compatibility_wanted(&dependencies), xml11: xml11_wanted(&dependencies), xquery: options.xquery };
            let mut env = None;
            if verdict.is_none() {
                env = match &environment {
                    None => Some(empty_environment.clone()),
                    Some(environment) => {
                        let reference = attribute(environment, "ref");
                        if reference.is_empty() {
                            Some(build_environment(environment, &set_folder, options))
                        } else if let Some(element) = set_environments.get(&reference) {
                            Some(set_built.entry(reference).or_insert_with(|| build_environment(element, &set_folder, options)).clone())
                        } else if let Some(element) = catalog_environments.get(&reference) {
                            Some(catalog_built.entry(reference).or_insert_with(|| build_environment(element, folder, options)).clone())
                        } else {
                            verdict = Some(Verdict::new("n/a", format!("environment {reference} not found")));
                            None
                        }
                    }
                };
                // The library modules the case names are known by their namespaces.
                if let Some(e) = env.as_mut().filter(|_| !modules.is_empty()) {
                    let mut with_modules = Environment::clone(e);
                    let mut resources = Resources::clone(&with_modules.resources);
                    for (uri, location) in &modules {
                        resources.modules.entry(uri.clone()).or_default().push(location.clone());
                    }
                    with_modules.resources = Arc::new(resources);
                    *e = Arc::new(with_modules);
                }
                if let Some(e) = &env {
                    if !e.unusable.is_empty() {
                        verdict = Some(Verdict::new("n/a", e.unusable.clone()));
                    } else if !e.failed.is_empty() {
                        verdict = Some(Verdict::new("fail", e.failed.clone()));
                    }
                }
            }
            if verdict.is_none() && test.as_ref().is_none_or(|t| !options.xquery && has_attribute(t, "file")) {
                verdict = Some(Verdict::new("n/a", "expression in a file"));
            }
            let case_started = Instant::now();
            let verdict = match (verdict, &result, &env) {
                (Some(v), _, _) => v,
                (None, None, _) => Verdict::new("n/a", "no result"),
                (None, Some(result), Some(env)) => match child_elements(result).first() {
                    None => Verdict::new("n/a", "no assertion"),
                    Some(assertion) => run_with_stack(CASE_STACK, || {
                        let outcome = run_case(env, &expression, options, &query_base, mode);
                        judge_case(env, &outcome, assertion, options, &set_folder, mode)
                    })
                    .unwrap_or_else(|e| Verdict::new("fail", format!("EXCEPTION {e}"))),
                },
                (None, Some(_), None) => Verdict::new("n/a", "no environment"),
            };
            slowest.push((case_started.elapsed().as_millis(), format!("{set_name}\t{case_name}\t{}", verdict.verdict)));
            if slowest.len() > 2 * SLOWEST_SHOWN {
                slowest.sort_by_key(|s| std::cmp::Reverse(s.0));
                slowest.truncate(SLOWEST_SHOWN);
            }
            total.add(&verdict.verdict);
            by_prefix.entry(prefix.clone()).or_default().add(&verdict.verdict);
            if verdict.verdict == "fail" {
                *reasons.entry(reason_of(&verdict.detail)).or_default() += 1;
            }
            tsv += &format!("{}\t{set_name}\t{case_name}\t{}\t{}\n", verdict.verdict, field(&verdict.detail), field(&expression));
        }
        sets_run += 1;
    }
    if let Err(e) = write_file(out_tsv, tsv.as_bytes()) {
        print(&format!("cannot write\t{e}"));
    }
    if options.quiet {
        return 0;
    }
    print(&format!("test sets\t{sets_run}"));
    print(&format!("test cases ({})\t{}", if options.xquery { "XQuery 3.1" } else { "XPath 3.1" }, total.all()));
    print(&format!("pass\t{}\t{} of all, {} of those run", total.pass, percent(total.pass, total.all()), percent(total.pass, total.run())));
    print(&format!("wrongError\t{}", total.wrong_error));
    print(&format!("fail\t{}", total.fail));
    print(&format!("n/a\t{}", total.not_applicable));
    for (p, c) in &by_prefix {
        print(&format!("  {p}\t{} / {} run ({}), n/a {}", c.pass, c.run(), percent(c.pass, c.run()), c.not_applicable));
    }
    let mut top: Vec<(usize, &String)> = reasons.iter().map(|(r, n)| (*n, r)).collect();
    top.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    print("commonest reasons for fail:");
    for (n, r) in top.iter().take(30) {
        print(&format!("  {n}\t{r}"));
    }
    slowest.sort_by_key(|s| std::cmp::Reverse(s.0));
    print("slowest cases:");
    for (ms, case) in slowest.iter().take(SLOWEST_SHOWN) {
        print(&format!("  {ms} ms\t{case}"));
    }
    print(&format!("time\t{:.1} s", started.elapsed().as_secs_f64()));
    0
}

/// How many of the slowest cases the counts name.
pub(crate) const SLOWEST_SHOWN: usize = 10;

/// "set\tcase" -> verdict, from a qt3run TSV (its header skipped); None when it cannot be read.
fn read_verdicts(path: &str) -> Option<BTreeMap<String, String>> {
    let bytes = match read_file(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            print(&format!("cannot read\t{e}"));
            return None;
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut out = BTreeMap::new();
    for line in text.lines().skip(1) {
        let mut fields = line.splitn(4, '\t');
        let (Some(verdict), Some(set), Some(case), Some(_)) = (fields.next(), fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        out.insert(format!("{set}\t{case}"), verdict.to_owned());
    }
    Some(out)
}

/// Compares two qt3run TSVs: the cases that passed before and do not now (regressions), and the new passes. Exit code
/// 1 when there is a regression.
pub fn compare_qt3(before_tsv: &str, after_tsv: &str) -> u8 {
    let (Some(before), Some(after)) = (read_verdicts(before_tsv), read_verdicts(after_tsv)) else {
        return 1;
    };
    let passed = |m: &BTreeMap<String, String>, k: &str| m.get(k).is_some_and(|v| v == "pass");
    let mut regressions = Vec::new();
    let mut pass_before = 0;
    for (case, verdict) in &before {
        if verdict != "pass" {
            continue;
        }
        pass_before += 1;
        if !passed(&after, case) {
            regressions.push(format!("{case}\t{}", after.get(case).map_or("(missing)", String::as_str)));
        }
    }
    let pass_after = after.values().filter(|v| *v == "pass").count();
    let gains = after.iter().filter(|(case, v)| *v == "pass" && !passed(&before, case)).count();
    print(&format!("pass before\t{pass_before}"));
    print(&format!("pass after\t{pass_after}"));
    print(&format!("new passes\t{gains}"));
    print(&format!("regressions\t{}", regressions.len()));
    for r in regressions.iter().take(50) {
        print(&format!("  {r}"));
    }
    u8::from(!regressions.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suite_xml::testing::{scratch, write};

    #[test]
    fn same_xml_drops_whitespace_outside_the_elements() {
        // Canonicalization drops the whitespace outside the document element; inside it, whitespace counts.
        assert!(same_xml("\n<a/>\n", "<a/>", false));
        assert!(same_xml(" <a/> <b/>", "<a/><b/>", false));
        assert!(!same_xml("<a> </a>", "<a/>", false));
        assert!(!same_xml("x<a/>", "<a/>", false));
        assert!(same_xml_but_whitespace("<a> <b/>\n</a>", "<a><b/></a>", false));
        assert!(!same_xml_but_whitespace("<a> x<b/></a>", "<a><b/></a>", false));
    }

    /// case name -> verdict, from a qt3run TSV.
    fn verdicts(tsv: &str) -> BTreeMap<String, String> {
        let text = String::from_utf8_lossy(&read_file(tsv).unwrap_or_default()).into_owned();
        text.lines()
            .skip(1)
            .filter_map(|line| {
                let f: Vec<&str> = line.splitn(4, '\t').collect();
                (f.len() == 4).then(|| (f[2].to_owned(), f[0].to_owned()))
            })
            .collect()
    }

    const CATALOG: &str = r#"<catalog xmlns="http://www.w3.org/2010/09/qt-fots-catalog" test-suite="QT3" version="3.1">
  <environment name="empty"/>
  <environment name="doc1">
    <namespace prefix="p" uri="urn:p"/>
    <source role="." file="doc1.xml"/>
  </environment>
  <test-set name="mini" file="mini.xml"/>
</catalog>"#;

    const DOC1: &str = r#"<r xmlns:p="urn:p"><p:a>x</p:a><b>y</b></r>"#;

    const MINI: &str = r#"<test-set xmlns="http://www.w3.org/2010/09/qt-fots-catalog" name="mini">
  <dependency type="spec" value="XP31+ XQ31+"/>
  <test-case name="true"><test>1 = 1</test><result><assert-true/></result></test-case>
  <test-case name="true-fails"><test>1 = 2</test><result><assert-true/></result></test-case>
  <test-case name="true-not-boolean"><test>1</test><result><assert-true/></result></test-case>
  <test-case name="false"><test>1 = 2</test><result><assert-false/></result></test-case>
  <test-case name="eq"><test>12.0</test><result><assert-eq>12</assert-eq></result></test-case>
  <test-case name="eq-fails"><test>13</test><result><assert-eq>12</assert-eq></result></test-case>
  <test-case name="deep-eq"><test>(1, 2)</test><result><assert-deep-eq>1, 2</assert-deep-eq></result></test-case>
  <test-case name="permutation"><test>(1, 2)</test><result><assert-permutation>2, 1</assert-permutation></result></test-case>
  <test-case name="permutation-fails"><test>(1, 1)</test><result><assert-permutation>2, 1</assert-permutation></result></test-case>
  <test-case name="string-value"><test>(1, '  a  b ')</test><result><assert-string-value normalize-space="true">1 a b</assert-string-value></result></test-case>
  <test-case name="string-value-exact"><test>(1, 'a')</test><result><assert-string-value>1 a</assert-string-value></result></test-case>
  <test-case name="count"><test>(1, 2, 3)</test><result><assert-count>3</assert-count></result></test-case>
  <test-case name="empty"><test>()</test><result><assert-empty/></result></test-case>
  <test-case name="type"><test>(1, 2)</test><result><assert-type>xs:integer+</assert-type></result></test-case>
  <test-case name="assert"><test>2</test><result><assert>$result = 2</assert></result></test-case>
  <test-case name="xml"><environment ref="doc1"/><test>.</test><result><assert-xml><![CDATA[<r xmlns:p="urn:p"><p:a>x</p:a><b>y</b></r>]]></assert-xml></result></test-case>
  <test-case name="xml-as-tree"><environment ref="doc1"/><test>.</test><result><assert-xml><![CDATA[<r xmlns:p='urn:p'><p:a>x</p:a><b>y</b></r>]]></assert-xml></result></test-case>
  <test-case name="xml-fails"><environment ref="doc1"/><test>.</test><result><assert-xml><![CDATA[<r><b>z</b></r>]]></assert-xml></result></test-case>
  <test-case name="xml-spaced"><environment ref="doc1"/><test>.</test><result><assert-xml><![CDATA[
      <r xmlns:p="urn:p"><p:a>x</p:a><b>y</b></r>
      ]]></assert-xml></result></test-case>
  <test-case name="xml-text-spaced"><test>' a '</test><result><assert-xml><![CDATA[ a ]]></assert-xml></result></test-case>
  <test-case name="error"><test>(1, 2) + 1</test><result><error code="XPTY0004"/></result></test-case>
  <test-case name="error-any"><test>1 div 0</test><result><error code="*"/></result></test-case>
  <test-case name="wrong-error"><test>1 div 0</test><result><error code="XPTY0004"/></result></test-case>
  <test-case name="not-implemented"><test>map { 1: 2 }</test><result><error code="XPST0017"/></result></test-case>
  <test-case name="not-implemented-any"><test>map { 1: 2 }</test><result><error code="*"/></result></test-case>
  <test-case name="any-of"><test>1</test><result><any-of><assert-eq>2</assert-eq><assert-eq>1</assert-eq></any-of></result></test-case>
  <test-case name="all-of"><test>1</test><result><all-of><assert-eq>1</assert-eq><assert-type>xs:string</assert-type></all-of></result></test-case>
  <test-case name="not"><test>1</test><result><not><assert-eq>2</assert-eq></not></result></test-case>
  <test-case name="compatibility"><dependency type="feature" value="xpath-1.0-compatibility"/><test>'3' + 1</test><result><assert-eq>4</assert-eq></result></test-case>
  <test-case name="no-compatibility"><test>'3' + 1</test><result><error code="XPTY0004"/></result></test-case>
  <test-case name="xml11"><dependency type="xml-version" value="1.1"/><test>codepoints-to-string(8)</test><result><all-of><assert>string-to-codepoints($result) eq 8</assert><assert-eq>codepoints-to-string(8)</assert-eq></all-of></result></test-case>
  <test-case name="xml10"><dependency type="xml-version" value="1.0"/><test>codepoints-to-string(8)</test><result><error code="FOCH0001"/></result></test-case>
  <test-case name="xml-either"><dependency type="xml-version" value="1.0:5+ 1.1"/><test>codepoints-to-string(8)</test><result><error code="FOCH0001"/></result></test-case>
  <test-case name="xml10-old"><dependency type="xml-version" value="1.0:4-"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="dependency"><dependency type="feature" value="schemaImport"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="dependency-absent"><dependency type="feature" value="staticTyping" satisfied="false"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="serialization"><test>1</test><result><serialization-matches>1</serialization-matches></result></test-case>
  <test-case name="serialization-or-eq"><test>1</test><result><any-of><serialization-matches>1</serialization-matches><assert-eq>1</assert-eq></any-of></result></test-case>
  <test-case name="xquery-only"><dependency type="spec" value="XQ31+"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="namespace"><environment ref="doc1"/><test>('p:x' cast as xs:QName) instance of xs:QName</test><result><assert-true/></result></test-case>
  <test-case name="default-namespace"><environment><namespace prefix="" uri="urn:d"/></environment><test>namespace-uri-from-QName(xs:QName("n"))</test><result><assert-string-value>urn:d</assert-string-value></result></test-case>
  <test-case name="variable"><environment><source role="$d" file="doc1.xml"/></environment><test>$d instance of document-node()</test><result><assert-true/></result></test-case>
  <test-case name="source-uri"><environment><source role="$d" file="doc1.xml" uri="http://www.w3.org/fots/docs/d.xml"/></environment><test>doc('http://www.w3.org/fots/docs/d.xml') is $d</test><result><assert-true/></result></test-case>
  <test-case name="source-document-uri"><environment><source role="$d" file="doc1.xml" uri="http://www.w3.org/fots/docs/d.xml"/></environment><test>document-uri($d) = 'http://www.w3.org/fots/docs/d.xml'</test><result><assert-true/></result></test-case>
  <test-case name="source-relative-uri"><environment><source role="$d" file="doc1.xml" uri="sub/d.xml"/></environment><test>doc('sub/d.xml') is $d</test><result><assert-true/></result></test-case>
  <test-case name="source-base-uri"><environment><source role="." file="doc1.xml"/></environment><test>starts-with(string(base-uri(.)), 'file:///') and ends-with(string(base-uri(.)), '/doc1.xml') and doc(document-uri(.)) is .</test><result><assert-true/></result></test-case>
  <test-case name="doc-file"><test>doc('doc1.xml')/*/b = 'y'</test><result><assert-true/></result></test-case>
  <test-case name="resource"><environment><resource file="t.txt" uri="http://x/t.txt" media-type="text/plain" encoding="iso-8859-1"/></environment><test>unparsed-text('http://x/t.txt')</test><result><assert-string-value>caf&#xE9;</assert-string-value></result></test-case>
  <test-case name="resource-json"><environment><resource file="j.json" uri="http://x/j.json"/></environment><test>json-doc('http://x/j.json')?a</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="collection"><environment><collection uri="urn:c"><source file="doc1.xml"/><source file="doc1.xml"/></collection></environment><test>count(collection('urn:c')) = 2 and doc(uri-collection('urn:c')[1]) is collection('urn:c')[1]</test><result><assert-true/></result></test-case>
  <test-case name="feature-collection"><dependency type="feature" value="non_empty_sequence_collection"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="collection-default"><environment><collection uri=""><query>1 to 3</query></collection></environment><test>sum(collection())</test><result><assert-eq>6</assert-eq></result></test-case>
  <test-case name="source-unreadable"><environment><source file="bad.xml" uri="bad.xml"/></environment><test>doc('bad.xml')</test><result><error code="FODC0002"/></result></test-case>
  <test-case name="source-unreadable-role"><environment><source role="." file="bad.xml"/></environment><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="param"><environment><param name="x" select="40 + 2" declared="true"/></environment><test>$x</test><result><assert-eq>42</assert-eq></result></test-case>
  <test-case name="schema"><environment><schema uri="urn:s" file="s.xsd"/></environment><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="environment-fails"><environment><param name="x" select="map { 1: 2 }"/></environment><test>$x</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="decimal-format"><environment><decimal-format minus-sign="_"/></environment><test>format-number(-1, '0')</test><result><assert-string-value>_1</assert-string-value></result></test-case>
  <test-case name="decimal-format-named"><environment><decimal-format xmlns:x="urn:x" name="x:one" decimal-separator="," grouping-separator="."/></environment><test>format-number(12.34, '0.000,00', 'Q{urn:x}one')</test><result><assert-string-value>0.012,34</assert-string-value></result></test-case>
  <test-case name="decimal-format-invalid"><environment><decimal-format decimal-separator="," grouping-separator=","/></environment><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
</test-set>"#;

    #[test]
    fn qt3run_judges_each_assertion() {
        let dir = scratch("qt3run");
        write(&format!("{dir}\\catalog.xml"), CATALOG);
        write(&format!("{dir}\\doc1.xml"), DOC1);
        write(&format!("{dir}\\bad.xml"), "<r>");
        std::fs::write(format!("{dir}\\t.txt"), b"caf\xE9").unwrap();
        write(&format!("{dir}\\j.json"), r#"{"a":1}"#);
        write(&format!("{dir}\\mini.xml"), MINI);
        let tsv = format!("{dir}\\out.tsv");
        let _ = std::fs::remove_file(&tsv);
        assert_eq!(run_qt3(&dir, &tsv, &Qt3RunOptions { quiet: true, ..Qt3RunOptions::default() }), 0);
        let v = verdicts(&tsv);
        let expected = [
            ("true", "pass"),
            ("true-fails", "fail"),
            ("true-not-boolean", "fail"),
            ("false", "pass"),
            ("eq", "pass"),
            ("eq-fails", "fail"),
            ("deep-eq", "pass"),
            ("permutation", "pass"),
            ("permutation-fails", "fail"),
            ("string-value", "pass"),
            ("string-value-exact", "pass"),
            ("count", "pass"),
            ("empty", "pass"),
            ("type", "pass"),
            ("assert", "pass"),
            ("xml", "pass"),
            ("xml-as-tree", "pass"),
            ("xml-fails", "fail"),
            ("xml-spaced", "pass"),
            ("xml-text-spaced", "pass"),
            ("error", "pass"),
            ("error-any", "pass"),
            ("wrong-error", "wrongError"),
            ("not-implemented", "fail"),
            ("not-implemented-any", "fail"),
            ("any-of", "pass"),
            ("all-of", "fail"),
            ("not", "pass"),
            ("compatibility", "pass"),
            ("no-compatibility", "pass"),
            // A case for XML 1.1 is evaluated with its characters, one for XML 1.0 (or for either) with XML 1.0's.
            ("xml11", "pass"),
            ("xml10", "pass"),
            ("xml-either", "pass"),
            ("xml10-old", "n/a"),
            ("dependency", "n/a"),
            ("dependency-absent", "pass"),
            ("serialization", "n/a"),
            ("serialization-or-eq", "pass"),
            ("namespace", "pass"),
            // A zero-length prefix declares the default namespace for elements and types (catalog-schema.xsd).
            ("default-namespace", "pass"),
            ("variable", "pass"),
            // A source with a uri is found by fn:doc under it (resolved against the environment's base); one
            // without, under its file's URI, which is also its base URI.
            ("source-uri", "pass"),
            ("source-document-uri", "pass"),
            ("source-relative-uri", "pass"),
            ("source-base-uri", "pass"),
            ("doc-file", "pass"),
            // A source only for fn:doc that cannot be read is left out (fn:doc then fails on it); one with a role
            // leaves the case without its context.
            // A resource is found under its uri, its encoding the external encoding information.
            ("resource", "pass"),
            ("resource-json", "pass"),
            // A collection of sources (each also found by fn:doc under its file's URI) or of a query's value.
            ("collection", "pass"),
            ("collection-default", "pass"),
            // A collection may hold any items, not only documents.
            ("feature-collection", "pass"),
            ("source-unreadable", "pass"),
            ("source-unreadable-role", "n/a"),
            ("param", "pass"),
            ("schema", "n/a"),
            // What this processor cannot evaluate yet in an environment is its own failure, not a missing feature.
            ("environment-fails", "fail"),
            ("decimal-format", "pass"),
            // The name's prefix is declared on the <decimal-format> element itself, as the W3C catalog does.
            ("decimal-format-named", "pass"),
            // A decimal format whose separators coincide fails the case (as an XSLT stylesheet would not compile).
            ("decimal-format-invalid", "fail"),
        ];
        for (case, verdict) in expected {
            assert_eq!(format!("{case} {}", v.get(case).map_or("", String::as_str)), format!("{case} {verdict}"));
        }
        assert!(!v.contains_key("xquery-only")); // not XPath: not run, not counted
        assert_eq!(v.len(), expected.len());
    }

    #[test]
    fn qt3run_runs_the_xquery_cases_with_xquery() {
        let dir = scratch("qt3run-xquery");
        write(&format!("{dir}\\catalog.xml"), r#"<catalog xmlns="http://www.w3.org/2010/09/qt-fots-catalog"><test-set name="q" file="q.xml"/></catalog>"#);
        write(&format!("{dir}\\q.xq"), "ends-with(string(static-base-uri()), '/q.xq')");
        write(
            &format!("{dir}\\q.xml"),
            r#"<test-set xmlns="http://www.w3.org/2010/09/qt-fots-catalog" name="q">
  <dependency type="spec" value="XQ10+"/>
  <test-case name="inline"><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="file"><test file="q.xq"/><result><assert-true/></result></test-case>
  <test-case name="missing-file"><test file="none.xq"/><result><assert-true/></result></test-case>
  <test-case name="module"><dependency type="feature" value="moduleImport"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="compatibility"><dependency type="feature" value="xpath-1.0-compatibility"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="schema"><dependency type="feature" value="schemaImport"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
  <test-case name="xpath"><dependency type="spec" value="XP31+"/><test>1</test><result><assert-eq>1</assert-eq></result></test-case>
</test-set>"#,
        );
        let run = |xquery| {
            let tsv = format!("{dir}\\{xquery}.tsv");
            assert_eq!(run_qt3(&dir, &tsv, &Qt3RunOptions { quiet: true, xquery, ..Qt3RunOptions::default() }), 0);
            verdicts(&tsv).into_iter().map(|(case, verdict)| format!("{case} {verdict}")).collect::<Vec<_>>().join(", ")
        };
        // A query in a file is read from it (its static base URI); XQuery has modules, no XPath 1.0 compatibility.
        assert_eq!(run(true), "compatibility n/a, file pass, inline pass, missing-file n/a, module pass, schema n/a");
        assert_eq!(run(false), "xpath pass");
    }

    #[test]
    fn qt3compare_reports_regressions() {
        let dir = scratch("qt3compare");
        let header = "verdict\tset\tcase\tdetail\texpression\n";
        write(&format!("{dir}\\before.tsv"), &format!("{header}pass\ts\ta\t\t1\npass\ts\tb\t\t1\nfail\ts\tc\tx\t1\n"));
        write(&format!("{dir}\\same.tsv"), &format!("{header}pass\ts\ta\t\t1\npass\ts\tb\t\t1\npass\ts\tc\t\t1\n"));
        write(&format!("{dir}\\worse.tsv"), &format!("{header}pass\ts\ta\t\t1\nfail\ts\tb\tx\t1\npass\ts\tc\t\t1\n"));
        assert_eq!(compare_qt3(&format!("{dir}\\before.tsv"), &format!("{dir}\\same.tsv")), 0);
        assert_eq!(compare_qt3(&format!("{dir}\\before.tsv"), &format!("{dir}\\worse.tsv")), 1);
    }
}
