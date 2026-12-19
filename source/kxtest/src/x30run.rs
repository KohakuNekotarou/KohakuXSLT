//! Running w3c/xslt30-test: every test case that applies to XSLT 3.0 (and to what this processor claims), its
//! stylesheet compiled and run in its environment, the result judged by its assertions the way the suite's
//! admin/catalog-schema.xsd describes them ("kxtest x30run"); two runs compare with "kxtest x30compare" (the qt3run
//! comparison: the same TSV). The cases of a test set run as many at a time as the machine has processors.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use kx::core::error::XPathError;
use kx::host::{read_file, run_with_stack, write_file};
use kx::tree::NodeRef;
use kx::xdm::item::{Item, QNameValue, Sequence, effective_boolean_value, string_value};
use kx::collation::Collations;
use kx::xpath::resources::{Resources, TextResource};
use kx::xpath::{DynamicContext, StaticContext, compile_xpath, evaluate};
use kx::xslt::{CompileOptions, Initial, Message, PackageSource, Transformer, XSLT_NAMESPACE, compile};

use crate::qt3run::{CASE_STACK, Counts, SLOWEST_SHOWN, Verdict, collapse_space, file_uri, is_own_error, compare_xml, is_true_attribute, percent, reason_of, serialize_result, serialize_result_as, trim};
use crate::suite_xml::{attribute, attribute_names, child_elements, field, has_attribute, host, load, load_source, load_stylesheet, local_name, print};

/// How long one case may run.
const CASE_TIME_LIMIT_MS: u32 = 5_000;
/// How long a case of the set catalog may run: the suite's tests of itself, which read every stylesheet of the suite.
const CATALOG_TIME_LIMIT_MS: u32 = 120_000;

/// How much of a failing result a verdict shows: 120 bytes, or what the environment variable KXTEST_SHOWN says
/// (for reading one case's whole result).
pub(crate) fn shown() -> usize {
    std::env::var("KXTEST_SHOWN").ok().and_then(|v| v.parse().ok()).unwrap_or(120)
}
/// The most bytes one test case's transformation may make (KXLM0003 beyond it).
const CASE_MAX_BYTES: u64 = 1 << 30;

/// The standard errors' namespace in braces, as the catalog may write it before a code.
const ERR_IN_BRACES: &str = "Q{http://www.w3.org/2005/xqt-errors}";

/// An error's code as the catalog writes it: the local name for the standard errors, Q{uri}local for one in a
/// namespace of its own (Q{}local in none).
fn code_of(e: &XPathError) -> String {
    match e.code_namespace.as_deref() {
        Some(uri) if format!("Q{{{uri}}}") != ERR_IN_BRACES => format!("Q{{{uri}}}{}", e.code),
        _ => e.code.clone(),
    }
}

/// The code an error element expects, written as code_of writes one: a prefixed code with the prefix the element's
/// namespaces give it (assert-006).
fn expected_code(assertion: &NodeRef, code: &str) -> String {
    let code = code.strip_prefix(ERR_IN_BRACES).unwrap_or(code);
    let Some((prefix, local)) = code.split_once(':').filter(|_| !code.starts_with("Q{")) else {
        return code.to_owned();
    };
    match namespaces_of(assertion).into_iter().find(|(p, _)| p == prefix) {
        Some((_, uri)) if format!("Q{{{uri}}}") == ERR_IN_BRACES => local.to_owned(),
        Some((_, uri)) => format!("Q{{{uri}}}{local}"),
        None => code.to_owned(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct X30RunOptions {
    /// Only the test set of this name ("" for all).
    pub set: String,
    /// Only the test case of this name ("" for all).
    pub test_case: String,
    /// Claim the streaming feature (kxtest claims it unless given --claim none): the cases that depend on it run,
    /// their sources streamed when the stylesheet lets it and constructs declared streamable that are not refused
    /// (XTSE3430), and the ones that want a processor without it do not.
    pub claim_streaming: bool,
}

/// What X30RunOptions::claim_streaming says, for has().
static CLAIM_STREAMING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How many cases read their source as a stream.
static STREAMED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// --- Dependencies ---

/// Whether a spec dependency's value lets the case run under XSLT 3.0.
fn applies_to_xslt30(spec: &str) -> bool {
    spec.trim().is_empty() || spec.split_whitespace().any(|w| matches!(w, "XSLT30" | "XSLT30+" | "XSLT20+" | "XSLT10+"))
}

/// The characters combinations_for_numbering names, as format-integer pictures.
fn numbering_picture(name: &str) -> Option<&'static str> {
    Some(match name {
        "CIRCLED DIGIT ONE" => "\u{2460}",
        "DIGIT ONE FULL STOP" => "\u{2488}",
        "DINGBAT NEGATIVE CIRCLED DIGIT ONE" => "\u{2776}",
        "DINGBAT CIRCLED SANS-SERIF DIGIT ONE" => "\u{2780}",
        "DINGBAT NEGATIVE CIRCLED SANS-SERIF DIGIT ONE" => "\u{278A}",
        "PARENTHESIZED DIGIT ONE" => "\u{2474}",
        "DOUBLE CIRCLED DIGIT ONE" => "\u{24F5}",
        "PARENTHESIZED IDEOGRAPH ONE" => "\u{3220}",
        "CIRCLED IDEOGRAPH ONE" => "\u{3280}",
        "AEGEAN NUMBER ONE" => "\u{10107}",
        "COPTIC EPACT DIGIT ONE" => "\u{102E1}",
        "RUMI DIGIT ONE" => "\u{10E60}",
        "BRAHMI NUMBER ONE" => "\u{11052}",
        "SINHALA ARCHAIC DIGIT ONE" => "\u{111E1}",
        "COUNTING ROD UNIT DIGIT ONE" => "\u{1D360}",
        "MENDE KIKAKUI DIGIT ONE" => "\u{1E8C7}",
        "DIGIT ONE COMMA" => "\u{1F102}",
        _ => return None,
    })
}

/// Whether this processor has what a dependency names (feature, or another kind with its value).
fn has(kind: &str, value: &str) -> bool {
    match kind {
        // XSD_1.1: this processor's types are XSD 1.1's (any string an xs:anyURI ...), as qt3run's xsd-version.
        // disabling_output_escaping: XSLT 3.0 section 26.2, for final result trees that are serialized.
        // dtd: the reader takes the attribute types of a document type declaration (ID attributes have is-id).
        // XML_1.1: the reader takes version="1.1" documents and the serializer writes them.
        // xsl-stylesheet-processing-instruction: a case without a stylesheet runs the one its source names.
        "feature" if value == "streaming" => CLAIM_STREAMING.load(Ordering::Relaxed),
        "feature" => matches!(value, "higher_order_functions" | "XPath_3.1" | "namespace_axis" | "serialization" | "built_in_derived_types" | "HTML5" | "XSD_1.1" | "disabling_output_escaping" | "dtd" | "XML_1.1" | "xsl-stylesheet-processing-instruction" | "backwards_compatibility" | "dynamic_evaluation"),
        // The two test sets that declare it (unicode-90: 9.0, regex-classes: 6.0, with expected documents by
        // version in folders 3.1, 5.2 and 6.0) hold results made from that version's character database. This
        // processor's is Unicode 16: the results of another version are not its own.
        "unicode-version" => value.split('.').next().is_some_and(|major| !major.is_empty() && Some(major) == kx::unicode::UNICODE_VERSION.split('.').next()),
        "year_component_values" => true,
        "additional_normalization_form" | "unparsed_text_encoding" | "default_output_encoding" | "default_calendar_in_date_formatting_functions" => true,
        "supported_calendars_in_date_formatting_functions" => kx::format::datetime::supports_calendar(value),
        "default_html_version" => value == "5",
        "maximum_number_of_decimal_digits" => true,
        "on-multiple-match" => value == "recover",
        // Of the versions a range takes, xsl:use-package takes the highest.
        "package_version_resolution" => value == "highest_version",
        "combinations_for_numbering" => numbering_picture(value).is_some_and(kx::format::numbering::supports_numbering),
        "languages_for_numbering" => kx::format::language(Some(value)).is_some(),
        // How the ordinal attribute names a variation: an ending after a hyphen, or one of CLDR's rule sets.
        "ordinal_scheme_name" => matches!(value, "inflection" | "CLDR"),
        _ => false,
    }
}

/// The dependencies a test set or case declares: (kind, value, satisfied).
fn dependencies_of(owner: &NodeRef) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for d in child_elements(owner).into_iter().filter(|c| local_name(c) == "dependencies") {
        for c in child_elements(&d) {
            out.push((local_name(&c).to_owned(), trim(&attribute(&c, "value")).to_owned(), trim(&attribute(&c, "satisfied")) != "false"));
        }
    }
    out
}

/// None when the dependencies are satisfied, else what is missing.
fn unsatisfied(dependencies: &[(String, String, bool)]) -> Option<String> {
    for (kind, value, wanted) in dependencies {
        if kind == "spec" {
            if !applies_to_xslt30(value) {
                return Some(format!("spec {value}"));
            }
            continue;
        }
        if kind == "enable_assertions" {
            continue; // either way: the case runs with assertions as it asks (Test::assertions)
        }
        if (kind.as_str(), value.as_str()) == ("feature", "dynamic_evaluation") {
            continue; // either way: the case's stylesheet is compiled with xsl:evaluate or without (Test::dynamic_evaluation)
        }
        if (kind.as_str(), value.as_str()) == ("feature", "XML_1.1") {
            continue; // either way: the case runs with XML 1.1's characters or with XML 1.0's (Test::xml11)
        }
        if has(kind, value) != *wanted {
            return Some(format!("dependency {kind}={value}{}", if *wanted { "" } else { " (absent)" }));
        }
    }
    None
}

// --- Environments ---

#[derive(Default)]
struct Environment {
    /// Why this processor cannot provide it ("" when it can): the case is n/a.
    unusable: String,
    /// Why building it failed: the case fails.
    failed: String,
    /// The source with role ".": the global context item.
    context: Option<Item>,
    /// Its file, when the source is to be streamed (streaming="true"): read as a stream when the stylesheet lets it.
    streamed: Option<PathBuf>,
    /// Sources with role "$name" and params: stylesheet parameters.
    params: Vec<(QNameValue, Sequence)>,
    /// Params with static="yes": the static parameters, given when the stylesheet is compiled.
    static_params: Vec<(QNameValue, Sequence)>,
    /// A stylesheet the environment names (used when the test names none).
    stylesheet: Option<PathBuf>,
    /// The packages with role "secondary": the ones xsl:use-package can name.
    packages: Vec<PackageSource>,
    resources: Arc<Resources>,
}

/// A package element with role "secondary": the package in its file, under the name (uri) and the version the
/// element gives it, if it does.
fn package_source(element: &NodeRef, folder: &Path) -> Result<PackageSource, String> {
    let path = folder.join(trim(&attribute(element, "file")));
    let doc = load_stylesheet(&path.to_string_lossy())?;
    let given = |name: &str| has_attribute(element, name).then(|| trim(&attribute(element, name)).to_owned());
    Ok(PackageSource { doc, base_uri: file_uri(&path), name: given("uri"), version: given("package-version") })
}

/// The value of a catalog element's select, evaluated with context as its context item. catalog-schema.xsd calls its
/// as a hint, but the cases read it as a cast (static-013b, -013c): a plain atomic type (xs:NAME, no occurrence
/// indicator) is cast to; another as is left as it is.
fn param_value(element: &NodeRef, context: Option<&Item>) -> Result<Sequence, XPathError> {
    let select = attribute(element, "select");
    let as_type = trim(&attribute(element, "as")).to_owned();
    let plain = as_type.strip_prefix("xs:").is_some_and(|local| !local.is_empty() && local.bytes().all(|b| b.is_ascii_alphabetic()));
    let text = if plain && !select.trim().is_empty() { format!("({select}) cast as {as_type}") } else { select };
    let mut sc = StaticContext::default();
    for (prefix, uri) in namespaces_of(element) {
        if !prefix.is_empty() {
            sc.namespaces.insert(prefix, uri);
        }
    }
    // A relative URI in the expression is taken from the test set's file (mode-1802's doc('mode-14.xml')).
    sc.base_uri = file_uri(Path::new(element.doc.base_uri()));
    let compiled = compile_xpath(if text.trim().is_empty() { "()" } else { &text }, &sc)?;
    let mut dc = DynamicContext::default();
    if let Some(item) = context {
        dc.set_context_item(item.clone());
    }
    evaluate(&compiled, &mut dc)
}

/// The in-scope namespaces of a catalog element: (prefix, URI).
fn namespaces_of(element: &NodeRef) -> Vec<(String, String)> {
    let doc = &element.doc;
    let names = doc.names();
    kx::tree::in_scope_bindings(doc, element.index).iter().map(|b| (names.prefix(b.prefix).to_owned(), names.uri_text(b.uri).to_owned())).collect()
}

/// A param's name (QName in the catalog element's namespaces; none: no namespace).
fn param_name(element: &NodeRef) -> QNameValue {
    let name = trim(&attribute(element, "name")).to_owned();
    let (prefix, local) = name.split_once(':').unwrap_or(("", &name));
    let uri = if prefix.is_empty() { String::new() } else { namespaces_of(element).into_iter().find(|(p, _)| p == prefix).map(|(_, u)| u).unwrap_or_default() };
    QNameValue { prefix: prefix.to_owned(), uri, local: local.to_owned() }
}

/// A case of a test set, judged now (Ok) or by the job of that index (Err).
struct Row {
    case_name: String,
    stylesheet_name: String,
    verdict: Result<Verdict, usize>,
}

/// A case to run: its environment, its test, its stylesheet and its first assertion.
struct Job {
    env: Arc<Environment>,
    test: Test,
    /// None: the stylesheet the source names for itself (an xml-stylesheet processing instruction).
    stylesheet: Option<PathBuf>,
    assertion: NodeRef,
}

/// The jobs run and judged, as many at a time as the machine has processors (each on a stack of CASE_STACK), with
/// the time each took; in the jobs' order.
fn run_jobs(jobs: &[Job], folder: &Path) -> Vec<(Verdict, u128)> {
    let results: Vec<Mutex<Option<(Verdict, u128)>>> = jobs.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(jobs.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(i) else { break };
                    let started = Instant::now();
                    let verdict = run_with_stack(CASE_STACK, || {
                        let outcome = run_case(&job.env, &job.test, job.stylesheet.as_deref());
                        judge_case(&outcome, &job.assertion, folder)
                    })
                    .unwrap_or_else(|e| Verdict::new("fail", format!("EXCEPTION {e}")));
                    if let Ok(mut r) = results[i].lock() {
                        *r = Some((verdict, started.elapsed().as_millis()));
                    }
                }
            });
        }
    });
    results.into_iter().map(|r| r.into_inner().ok().flatten().unwrap_or_else(|| (Verdict::new("fail", "not run"), 0))).collect()
}

/// The source document read last (its path and tree): consecutive cases often share one, and some are large
/// (unicode-90's reach 54 MB), so the next case that names it takes the tree read already.
type LastDocument = Option<(PathBuf, Arc<kx::tree::Document>)>;

/// A source's item where its role says: "." the context item, "$name" a stylesheet parameter.
fn place_source(env: &mut Environment, role: &str, item: Item) {
    if role == "." {
        env.context = Some(item);
    } else if let Some(name) = role.strip_prefix('$') {
        env.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: name.to_owned() }, vec![item]));
    }
}

fn build_environment(element: &NodeRef, folder: &Path, last: &mut LastDocument) -> Arc<Environment> {
    let mut env = Environment { resources: Arc::new(Resources { decoder: host().decoder, ..Resources::files() }), ..Environment::default() };
    for child in child_elements(element) {
        match local_name(&child) {
            "source" => {
                let role = trim(&attribute(&child, "role")).to_owned();
                if has_attribute(&child, "validation") && !matches!(trim(&attribute(&child, "validation")), "skip" | "strip") {
                    env.unusable = "source validation".into();
                    return Arc::new(env);
                }
                if trim(&attribute(&child, "xinclude")) == "true" {
                    env.unusable = "source xinclude".into();
                    return Arc::new(env);
                }
                let doc = if has_attribute(&child, "file") {
                    let path = folder.join(attribute(&child, "file"));
                    if role == "." && trim(&attribute(&child, "streaming")) == "true" && !has_attribute(&child, "select") {
                        env.streamed = Some(path.clone());
                    }
                    match last {
                        Some((p, d)) if *p == path => Ok(d.clone()),
                        _ => load_source(&path.to_string_lossy()).inspect(|d| *last = Some((path.clone(), d.clone()))),
                    }
                } else if let Some(content) = child_elements(&child).into_iter().find(|c| local_name(c) == "content") {
                    // The content is in the test set's file: that is its base URI (backwards-041 asks for it), written
                    // as the URIs of the files beside it are.
                    let own = content.doc.base_uri().rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or("_content.xml");
                    let base = file_uri(&folder.join(own));
                    kx::api::parse_source_document(content.string_value().as_bytes(), &base, &host())
                } else if has_attribute(&child, "select") {
                    // No document: select gives the item by itself (id-043).
                    match param_value(&child, None) {
                        Ok(v) if v.len() == 1 => place_source(&mut env, &role, v.into_iter().next().expect("one item")),
                        Ok(v) => {
                            env.failed = format!("environment: source select gives {} items", v.len());
                            return Arc::new(env);
                        }
                        Err(e) => {
                            env.failed = format!("environment: source select: {} {}", e.code, e.message);
                            return Arc::new(env);
                        }
                    }
                    continue;
                } else {
                    continue;
                };
                let doc = match doc {
                    Ok(d) => d,
                    Err(e) => {
                        env.failed = format!("environment: source not read: {e}");
                        return Arc::new(env);
                    }
                };
                let mut item = Item::Node(NodeRef::root(&doc));
                // select: the item of the document the source stands for, the document its context.
                if has_attribute(&child, "select") {
                    match param_value(&child, Some(&item)) {
                        Ok(v) if v.len() == 1 => item = v.into_iter().next().unwrap_or(item),
                        Ok(v) => {
                            env.failed = format!("environment: source select gives {} items", v.len());
                            return Arc::new(env);
                        }
                        Err(e) => {
                            env.failed = format!("environment: source select: {} {}", e.code, e.message);
                            return Arc::new(env);
                        }
                    }
                }
                place_source(&mut env, &role, item);
            }
            "param" => {
                let statics = trim(&attribute(&child, "static")) == "yes";
                match param_value(&child, None) {
                    Ok(v) if statics => env.static_params.push((param_name(&child), v)),
                    Ok(v) => env.params.push((param_name(&child), v)),
                    Err(e) => {
                        env.failed = format!("environment: param: {} {}", e.code, e.message);
                        return Arc::new(env);
                    }
                }
            }
            "stylesheet" if !matches!(trim(&attribute(&child, "role")), "secondary") => env.stylesheet = Some(folder.join(attribute(&child, "file"))),
            "schema" => {
                env.unusable = "schema".into();
                return Arc::new(env);
            }
            "package" => match package_source(&child, folder) {
                Ok(package) => env.packages.push(package),
                Err(e) => env.failed = e,
            },
            "collation" => {
                let uri = trim(&attribute(&child, "uri")).to_owned();
                if collations().resolve(&uri).is_err() {
                    env.unusable = format!("environment collation {uri}");
                    return Arc::new(env);
                }
            }
            "resource" => {
                let file = trim(&attribute(&child, "file")).to_owned();
                if has_scheme(&file) {
                    env.unusable = "environment resource on the web".into();
                    return Arc::new(env);
                }
                let Ok(bytes) = read_file(&folder.join(&file).to_string_lossy()) else {
                    env.failed = format!("environment: resource not read: {file}");
                    return Arc::new(env);
                };
                let given = |name: &str| has_attribute(&child, name).then(|| trim(&attribute(&child, name)).to_owned());
                let resource = TextResource { bytes, encoding: given("encoding"), media_type: given("media-type") };
                // A query module: known by its target namespace, the URI it is given under.
                let (uri, resources) = (attribute(&child, "uri"), Arc::make_mut(&mut env.resources));
                let uri = trim(&uri);
                if resource.media_type.as_deref() == Some("application/xquery") {
                    resources.modules.entry(uri.to_owned()).or_default().push(absolute(uri, folder));
                }
                resources.texts.insert(absolute(uri, folder), resource);
            }
            "collection" => {
                let (mut items, mut uris) = (Vec::new(), Vec::new());
                for source in child_elements(&child).into_iter().filter(|c| local_name(c) == "source") {
                    match collection_member(&source, folder) {
                        Ok((item, uri)) => {
                            items.push(item);
                            uris.push(uri);
                        }
                        Err(e) => {
                            env.failed = format!("environment: collection: {e}");
                            return Arc::new(env);
                        }
                    }
                }
                // "": the default collection.
                let uri = attribute(&child, "uri");
                let key = if trim(&uri).is_empty() { String::new() } else { absolute(trim(&uri), folder) };
                let resources = Arc::make_mut(&mut env.resources);
                resources.collections.insert(key.clone(), items);
                resources.uri_collections.insert(key, uris);
            }
            // serialize="yes": every result is serialized as well. What else an output says is read on a test's.
            "output" => {
                if let Some(other) = attribute_names(&child).into_iter().find(|name| name != "serialize") {
                    env.unusable = format!("environment output {other}");
                    return Arc::new(env);
                }
            }
            _ => {}
        }
    }
    Arc::new(env)
}

/// xslt30-test's name for a collation that is blind to case (for-each-group's group086).
const CASEBLIND: &str = "http://www.w3.org/xslts/collation/caseblind";

/// The collations the cases can name: qt3run's, and its caseblind under the name this suite gives it.
fn collations() -> Arc<Collations> {
    static COLLATIONS: OnceLock<Arc<Collations>> = OnceLock::new();
    COLLATIONS
        .get_or_init(|| {
            let mut c = (*crate::qt3run::collations()).clone();
            if let Some(caseblind) = c.named.get(crate::qt3run::CASEBLIND).cloned() {
                c.named.insert(CASEBLIND.to_owned(), caseblind);
            }
            Arc::new(c)
        })
        .clone()
}

/// Whether a catalog's file or uri names something by a scheme (http://...), not a file of the test set's folder.
fn has_scheme(reference: &str) -> bool {
    reference.split_once(':').is_some_and(|(scheme, rest)| scheme.len() > 1 && rest.starts_with("//") && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')))
}

/// The absolute URI a catalog's uri stands for: itself with a scheme, else the file of that name in the folder.
fn absolute(uri: &str, folder: &Path) -> String {
    if has_scheme(uri) { uri.to_owned() } else { file_uri(&folder.join(uri)) }
}

/// A source of a collection: the document in its file, or the element of it a fragment identifier names by its
/// ID (collection-004's doc15.xml#frag2), with the URI fn:uri-collection gives for it.
fn collection_member(source: &NodeRef, folder: &Path) -> Result<(Item, String), String> {
    let file = trim(&attribute(source, "file")).to_owned();
    let (path, fragment) = match file.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (file.as_str(), None),
    };
    let doc = load_source(&folder.join(path).to_string_lossy())?;
    let root = Item::Node(NodeRef::root(&doc));
    let uri = file_uri(&folder.join(path));
    let Some(fragment) = fragment else { return Ok((root, uri)) };
    let found = compile_xpath(&format!("id('{}')", fragment.replace('\'', "''")), &StaticContext::default()).and_then(|compiled| {
        let mut dc = DynamicContext::default();
        dc.set_context_item(root.clone());
        evaluate(&compiled, &mut dc)
    });
    match found.map_err(|e| format!("{} {}", e.code, e.message))?.into_iter().next() {
        Some(item) => Ok((item, format!("{uri}#{fragment}"))),
        None => Err(format!("{path} has no element with the ID {fragment}")),
    }
}

// --- Running a case ---

#[derive(Default)]
struct Outcome {
    error: Option<XPathError>,
    principal: Sequence,
    serialized: Option<Result<String, XPathError>>,
    messages: Vec<Message>,
    /// The warnings the transformation gave (assert-warning).
    warnings: Vec<String>,
    /// output/@result-var: the variable an assert has the raw result in.
    result_var: String,
    /// The base output URI the case ran with, against which assert-result-document's uri is resolved.
    base_output_uri: String,
    /// The secondary results: each URI, raw result and serialization.
    secondary: Vec<Secondary>,
}

/// A secondary result of a case, for assert-result-document.
struct Secondary {
    uri: String,
    items: Sequence,
    serialized: Result<String, XPathError>,
}

impl Outcome {
    fn error_text(&self) -> String {
        self.error.as_ref().map(|e| format!("{}: {}", code_of(e), e.message)).unwrap_or_default()
    }
}

/// What the test element asks for: the stylesheet, the parameters, the initial template or mode, the output.
struct Test {
    stylesheet: Option<PathBuf>,
    params: Vec<(QNameValue, Sequence)>,
    static_params: Vec<(QNameValue, Sequence)>,
    initial: Initial,
    /// An initial mode's select: evaluated with the source as its context item when the case runs.
    mode_select: Option<NodeRef>,
    /// output/@result-var.
    result_var: String,
    /// The params of initial-template or initial-mode: the non-tunnel ones and the tunnel ones.
    initial_params: Vec<(QNameValue, Sequence)>,
    initial_tunnel_params: Vec<(QNameValue, Sequence)>,
    /// output tree="no": the raw result, not a tree.
    tree: Option<bool>,
    serialize: bool,
    /// The enable_assertions dependency: xsl:assert is evaluated.
    assertions: bool,
    /// The dynamic_evaluation feature: false when the case wants a processor without it.
    dynamic_evaluation: bool,
    /// The XML_1.1 feature: strings may hold XML 1.1's characters when the case depends on it.
    xml11: bool,
    /// How long the case may run.
    time_limit_ms: u32,
    /// The base output URI: output/@file against the test set's folder ("#absent": none), results/<case>.out there
    /// when output gives no file.
    base_output_uri: String,
    /// The packages with role "secondary": the ones xsl:use-package can name, besides the environment's.
    packages: Vec<PackageSource>,
    unusable: String,
    failed: String,
}

/// The param children of initial-template or initial-mode: tunnel="yes" ones are tunnel parameters.
fn read_initial_params(t: &mut Test, element: &NodeRef) {
    for p in child_elements(element).into_iter().filter(|p| local_name(p) == "param") {
        match param_value(&p, None) {
            Ok(v) if trim(&attribute(&p, "tunnel")) == "yes" => t.initial_tunnel_params.push((param_name(&p), v)),
            Ok(v) => t.initial_params.push((param_name(&p), v)),
            Err(e) => t.failed = format!("initial param: {} {}", e.code, e.message),
        }
    }
}

fn read_test(test: &NodeRef, folder: &Path, case_name: &str) -> Test {
    let base_output_uri = file_uri(&folder.join("results").join(format!("{case_name}.out")));
    let mut t = Test { stylesheet: None, params: Vec::new(), static_params: Vec::new(), initial: Initial::Default, mode_select: None, initial_params: Vec::new(), initial_tunnel_params: Vec::new(), result_var: String::new(), tree: None, serialize: false, assertions: false, dynamic_evaluation: true, xml11: false, time_limit_ms: CASE_TIME_LIMIT_MS, base_output_uri, packages: Vec::new(), unusable: String::new(), failed: String::new() };
    for child in child_elements(test) {
        match local_name(&child) {
            "stylesheet" if !matches!(trim(&attribute(&child, "role")), "secondary") => t.stylesheet = Some(folder.join(attribute(&child, "file"))),
            "param" => {
                let statics = trim(&attribute(&child, "static")) == "yes";
                match param_value(&child, None) {
                    Ok(v) if statics => t.static_params.push((param_name(&child), v)),
                    Ok(v) => t.params.push((param_name(&child), v)),
                    Err(e) => t.failed = format!("param: {} {}", e.code, e.message),
                }
            }
            "initial-template" => {
                let name = if has_attribute(&child, "name") {
                    param_name(&child)
                } else {
                    QNameValue { prefix: "xsl".into(), uri: XSLT_NAMESPACE.into(), local: "initial-template".into() }
                };
                t.initial = Initial::Template(name);
                read_initial_params(&mut t, &child);
            }
            "initial-mode" => {
                let name = match trim(&attribute(&child, "name")) {
                    "" | "#default" | "#unnamed" => None,
                    _ => Some(param_name(&child)),
                };
                let unnamed = trim(&attribute(&child, "name")) == "#unnamed";
                t.initial = Initial::Mode { unnamed, name, select: None };
                t.mode_select = has_attribute(&child, "select").then(|| child.clone());
                read_initial_params(&mut t, &child);
            }
            "initial-function" => {
                let mut args = Vec::new();
                for p in child_elements(&child).into_iter().filter(|p| local_name(p) == "param") {
                    match param_value(&p, None) {
                        Ok(v) => args.push(v),
                        Err(e) => t.failed = format!("initial-function param: {} {}", e.code, e.message),
                    }
                }
                t.initial = Initial::Function { name: param_name(&child), args };
            }
            "output" => {
                t.serialize = trim(&attribute(&child, "serialize")) == "yes";
                t.result_var = attribute(&child, "result-var");
                if has_attribute(&child, "tree") {
                    t.tree = Some(trim(&attribute(&child, "tree")) != "no");
                }
                if has_attribute(&child, "file") {
                    let file = attribute(&child, "file");
                    t.base_output_uri = if trim(&file) == "#absent" { String::new() } else { file_uri(&folder.join(trim(&file))) };
                }
            }
            "package" => match trim(&attribute(&child, "role")) {
                "secondary" => match package_source(&child, folder) {
                    Ok(package) => t.packages.push(package),
                    Err(e) => t.failed = e,
                },
                _ => t.stylesheet = Some(folder.join(attribute(&child, "file"))),
            },
            _ => {}
        }
    }
    t
}

/// The source's document when it names a stylesheet for itself.
fn naming_a_stylesheet(env: &Environment) -> Option<&Arc<kx::tree::Document>> {
    match &env.context {
        Some(Item::Node(n)) if kx::xslt::associated_stylesheet(&n.doc).is_some() => Some(&n.doc),
        _ => None,
    }
}

/// The case run with the stylesheet in the file or, without one, with the one its source names for itself.
fn run_case(env: &Environment, test: &Test, stylesheet: Option<&Path>) -> Outcome {
    let fail = |e: XPathError| Outcome { error: Some(e), ..Outcome::default() };
    let (doc, base_uri) = match stylesheet {
        Some(stylesheet) => match load_stylesheet(&stylesheet.to_string_lossy()) {
            Ok(d) => (d, file_uri(stylesheet)),
            Err(e) => return fail(XPathError::new("XTSE0010", format!("the stylesheet is not well-formed: {e}"))),
        },
        None => match naming_a_stylesheet(env).map(|source| kx::xslt::associated_module(source, &env.resources)) {
            Some(Ok(Some(module))) => {
                let base_uri = module.base_uri().to_owned();
                (module, base_uri)
            }
            Some(Err(e)) => return fail(e),
            _ => return fail(XPathError::new("XTSE0165", "the source names no stylesheet")),
        },
    };
    let compiled = match compile(&doc, &CompileOptions { base_uri, resources: env.resources.clone(), static_params: env.static_params.iter().chain(&test.static_params).cloned().collect(), packages: env.packages.iter().chain(&test.packages).cloned().collect(), dynamic_evaluation: test.dynamic_evaluation, allow_transform: true, limits: kx::xpath::Limits::default(), allow_unstreamable: !CLAIM_STREAMING.load(Ordering::Relaxed) }) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    let mut transformer = Transformer::new(compiled);
    transformer.global_context_item = env.context.clone();
    transformer.params = env.params.iter().chain(&test.params).cloned().collect();
    transformer.initial = test.initial.clone();
    // No initial-template, -mode or -function: with a source, templates are applied to it (function-lookup-008),
    // though the stylesheet has xsl:initial-template; without one, Initial::Default calls that template.
    if matches!(test.initial, Initial::Default) && env.context.is_some() {
        transformer.initial = Initial::Mode { unnamed: false, name: None, select: None };
    }
    transformer.assertions = test.assertions;
    transformer.base_output_uri = test.base_output_uri.clone();
    transformer.initial_params = test.initial_params.clone();
    transformer.initial_tunnel_params = test.initial_tunnel_params.clone();
    if let Some(tree) = test.tree {
        transformer.build_tree = tree;
    }
    if let (Initial::Mode { unnamed, name, .. }, Some(select)) = (&test.initial, &test.mode_select) {
        match param_value(select, env.context.as_ref()) {
            Ok(items) => transformer.initial = Initial::Mode { unnamed: *unnamed, name: name.clone(), select: Some(items) },
            Err(e) => return fail(e),
        }
    }
    if CLAIM_STREAMING.load(Ordering::Relaxed)
        && let Some(path) = &env.streamed
        && transformer.can_stream_source()
    {
        let path = path.clone();
        transformer.global_context_item = None;
        transformer.stream_source = Some(kx::xslt::StreamedSource {
            uri: file_uri(&path),
            open: Arc::new(move || std::fs::File::open(&path).map(|f| Box::new(f) as Box<dyn std::io::Read + Send>).map_err(|e| e.to_string())),
        });
        STREAMED.fetch_add(1, Ordering::Relaxed);
    } else if CLAIM_STREAMING.load(Ordering::Relaxed)
        && env.streamed.is_some()
        && let Initial::Mode { select: select @ None, .. } = &mut transformer.initial
    {
        // Read whole in its place, the source a streamed one stands for is still no global context item.
        *select = transformer.global_context_item.take().map(|item| vec![item]);
    }
    let new_dc = || {
        let mut dc = DynamicContext::default();
        if test.xml11 {
            dc.xml_version = kx::core::xmlchars::XmlVersion::V1_1;
        }
        dc.resources = env.resources.clone();
        // fn:transform may name the packages the case has (package-name).
        dc.transform_host = Some(Arc::new(kx::xslt::TransformFn { packages: env.packages.iter().chain(&test.packages).cloned().collect(), dynamic_evaluation: test.dynamic_evaluation, allow_unstreamable: !CLAIM_STREAMING.load(Ordering::Relaxed) }));
        dc.collations = collations();
        dc.limits.time_limit_ms = test.time_limit_ms;
        dc.limits.max_bytes = CASE_MAX_BYTES;
        dc
    };
    let mut dc = new_dc();
    let outcome = match transformer.run(&mut dc) {
        Ok(results) => {
            let serialized = Some(transformer.serialize(&results, &mut dc));
            let secondary = results.secondary.iter().map(|s| Secondary { uri: s.uri.clone(), items: s.items.clone(), serialized: transformer.serialize_secondary(s, &mut dc) }).collect();
            Outcome { error: None, principal: results.principal, serialized, messages: results.messages, warnings: results.warnings, result_var: test.result_var.clone(), base_output_uri: test.base_output_uri.clone(), secondary }
        }
        Err(e) => fail(e),
    };
    if std::env::var_os("KX_FLOW_CHECK").is_some() {
        flow_check(&transformer, &new_dc);
    }
    outcome
}

/// Local check (KX_FLOW_CHECK): the results written as they are made (ResultSink) are the results kept and
/// serialized, by URI; differences on the standard error. A case whose kept results differ between two runs is not
/// compared.
fn flow_check(transformer: &Transformer, new_dc: &dyn Fn() -> DynamicContext) {
    type Texts = std::collections::BTreeMap<String, String>;
    struct Sink(Arc<Mutex<Texts>>);
    struct Writer(Arc<Mutex<Texts>>, String);
    impl kx::xslt::ResultSink for Sink {
        fn open(&self, uri: &str, _: &kx::serialize::SerializationParams) -> Result<Box<dyn kx::xslt::ResultWriter>, XPathError> {
            self.0.lock().unwrap().insert(uri.to_owned(), String::new());
            Ok(Box::new(Writer(self.0.clone(), uri.to_owned())))
        }
    }
    impl kx::xslt::ResultWriter for Writer {
        fn write(&mut self, text: &str) -> Result<(), XPathError> {
            self.0.lock().unwrap().get_mut(&self.1).unwrap().push_str(text);
            Ok(())
        }
    }
    let kept = |t: &Transformer| -> Result<Texts, String> {
        let mut dc = new_dc();
        let r = t.run(&mut dc).map_err(|e| e.code)?;
        let mut texts = Texts::new();
        if !r.written.contains(&t.base_output_uri) {
            texts.insert(t.base_output_uri.clone(), t.serialize(&r, &mut dc).map_err(|e| e.code)?);
        }
        for s in &r.secondary {
            texts.insert(s.uri.clone(), t.serialize_secondary(s, &mut dc).map_err(|e| e.code)?);
        }
        Ok(texts)
    };
    let (first, second) = (kept(transformer), kept(transformer));
    if first != second {
        return;
    }
    let texts = Arc::new(Mutex::new(Texts::new()));
    let mut flowing = transformer.clone();
    flowing.sink = Some(Arc::new(Sink(texts.clone())));
    let flowed = kept(&flowing).map(|mut k| {
        k.extend(texts.lock().unwrap().clone());
        k
    });
    if flowed != first {
        eprintln!("FLOWDIFF\t{}\tkept {:?}\tflowed {:?}", transformer.base_output_uri, first, flowed);
    }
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
    folder: &'a Path,
    outcome: &'a Outcome,
    why: String,
}

impl Judge<'_> {
    /// The raw result as the variable output/@result-var names, or as $result.
    fn result_variable(&self) -> Vec<(&str, Sequence)> {
        // $result without a declared name (on-empty-115b), as in the assertions of QT3.
        let name = trim(&self.outcome.result_var);
        vec![(if name.is_empty() { "result" } else { name }, self.outcome.principal.clone())]
    }

    fn note(&mut self, expected: &str) -> Tri {
        if self.why.len() < 400 {
            if !self.why.is_empty() {
                self.why += " | ";
            }
            self.why += &expected[..expected.floor_char_boundary(200)];
        }
        Tri::False
    }

    /// The assertion's expression evaluated with the result (a document node) as context item, in the assertion
    /// element's namespaces (no default element namespace).
    fn evaluate(&self, assertion: &NodeRef, text: &str, context: &[Item], extra: &[(&str, Sequence)]) -> Result<Sequence, XPathError> {
        let mut sc = StaticContext::default();
        for (prefix, uri) in namespaces_of(assertion) {
            if !prefix.is_empty() {
                sc.namespaces.insert(prefix, uri);
            }
        }
        let mut dc = DynamicContext::default();
        for (name, value) in extra {
            sc.variables.push(QNameValue { prefix: String::new(), uri: String::new(), local: (*name).to_owned() });
            dc.variables.push(value.clone().into());
        }
        let compiled = compile_xpath(text, &sc)?;
        if let [item] = context {
            dc.set_context_item(item.clone());
        }
        evaluate(&compiled, &mut dc)
    }

    fn check(&mut self, assertion: &NodeRef) -> Tri {
        let tag = local_name(assertion).to_owned();
        match tag.as_str() {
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
                let code = trim(&attribute(assertion, "code")).to_owned();
                // A serialization error counts when the transformation itself succeeded.
                let serialization = match (&self.outcome.error, &self.outcome.serialized) {
                    (None, Some(Err(e))) => Some(e),
                    _ => None,
                };
                match self.outcome.error.as_ref().or(serialization) {
                    Some(e) if !is_own_error(&e.code) && (code == "*" || code_of(e) == expected_code(assertion, &code)) => Tri::True,
                    Some(_) => self.note(&format!("the error {code}")),
                    None => self.note(&format!("an error {code}")),
                }
            }
            // The secondary result at uri (against the base output URI), judged by the assertion inside.
            "assert-result-document" => {
                let href = trim(&attribute(assertion, "uri")).to_owned();
                let base = &self.outcome.base_output_uri;
                let uri = if base.is_empty() || kx::core::uri::is_absolute(&href) { href.clone() } else { kx::core::uri::resolve_reference(&href, base).unwrap_or(href) };
                let Some(s) = self.outcome.secondary.iter().find(|s| s.uri == uri) else {
                    return self.note(&format!("a result document {uri}"));
                };
                let inner = child_elements(assertion);
                let Some(inner) = inner.first() else { return Tri::Unknown };
                let sub = Outcome { principal: s.items.clone(), serialized: Some(s.serialized.clone()), ..Outcome::default() };
                let mut judge = Judge { folder: self.folder, outcome: &sub, why: String::new() };
                match judge.check(inner) {
                    Tri::False => self.note(&format!("the result document {uri}: {}", judge.why)),
                    t => t,
                }
            }
            "assert-warning" if !self.outcome.warnings.is_empty() => Tri::True,
            "assert-warning" => self.note("a warning"),
            "assert-message" => {
                let messages: Vec<Sequence> = self.outcome.messages.iter().map(|m| m.content.clone()).collect();
                let inner = child_elements(assertion);
                let Some(inner) = inner.first() else { return Tri::Unknown };
                for content in messages {
                    let sub = Outcome { principal: content, ..Outcome::default() };
                    let mut judge = Judge { folder: self.folder, outcome: &sub, why: String::new() };
                    if judge.check(inner) == Tri::True {
                        return Tri::True;
                    }
                }
                self.note("assert-message")
            }
            _ if self.outcome.error.is_some() => self.note(&format!("{tag} {}", trim(&assertion.string_value()))),
            "assert-serialization-error" => match &self.outcome.serialized {
                Some(Err(e)) if trim(&attribute(assertion, "code")) == e.code || trim(&attribute(assertion, "code")) == "*" => Tri::True,
                _ => self.note(&format!("the serialization error {}", trim(&attribute(assertion, "code")))),
            },
            _ => self.check_value(&tag, assertion),
        }
    }

    fn check_value(&mut self, tag: &str, assertion: &NodeRef) -> Tri {
        let r = self.outcome.principal.clone();
        let text = assertion.string_value();
        let what = format!("{tag} {}", trim(&text));
        match tag {
            "assert" => match self.evaluate(assertion, &text, &r, &self.result_variable()).and_then(|v| effective_boolean_value(&v)) {
                Ok(true) => Tri::True,
                Ok(false) => self.note(&what),
                Err(e) => self.note(&format!("{what} (not checked: {} {})", e.code, e.message)),
            },
            "assert-eq" | "assert-type" | "assert-deep-eq" | "assert-count" | "assert-empty" => {
                let expression = match tag {
                    "assert-eq" => format!("$result eq ({text})"),
                    "assert-type" => format!("$result instance of {text}"),
                    "assert-deep-eq" => format!("deep-equal($result, ({text}))"),
                    "assert-count" => format!("count($result) eq {text}"),
                    _ => "empty($result)".to_owned(),
                };
                match self.evaluate(assertion, &expression, &[], &[("result", r)]) {
                    Ok(v) if effective_boolean_value(&v) == Ok(true) => Tri::True,
                    Ok(_) => self.note(&what),
                    Err(e) => self.note(&format!("{what} (not checked: {} {})", e.code, e.message)),
                }
            }
            "assert-string-value" => {
                let mut actual = match r.iter().map(string_value).collect::<Result<Vec<_>, _>>() {
                    Ok(values) => values.join(" "),
                    Err(e) => return self.note(&format!("{what} (no string value: {} {})", e.code, e.message)),
                };
                let mut expected = text.clone();
                // normalize-space is true unless it says otherwise (catalog-schema.xsd).
                if !matches!(attribute(assertion, "normalize-space").trim(), "false" | "0") {
                    actual = collapse_space(&actual);
                    expected = collapse_space(&expected);
                }
                if actual == expected { Tri::True } else { self.note(&what) }
            }
            "assert-xml" => self.check_xml(assertion, &serialize_result_as(&r, attribute(assertion, "xml-version") == "1.1"), &what),
            "assert-serialization" => {
                let serialized = match &self.outcome.serialized {
                    Some(Ok(s)) => Some(s.clone()),
                    _ => None,
                };
                self.check_xml(assertion, &serialized.map(|s| strip_declaration(&s)), &what)
            }
            "serialization-matches" => {
                let Some(Ok(serialized)) = &self.outcome.serialized else {
                    return self.note(&format!("{what} (not serialized)"));
                };
                let flags = attribute(assertion, "flags");
                let values = [("s", vec![Item::Atomic(kx::xdm::item::Atomic::string(serialized.clone()))]), ("p", vec![Item::Atomic(kx::xdm::item::Atomic::string(text.clone()))]), ("f", vec![Item::Atomic(kx::xdm::item::Atomic::string(flags))])];
                match self.evaluate(assertion, "matches($s, $p, $f)", &[], &values) {
                    Ok(v) if effective_boolean_value(&v) == Ok(true) => Tri::True,
                    Ok(_) => self.note(&what),
                    Err(e) => self.note(&format!("{what} (not checked: {} {})", e.code, e.message)),
                }
            }
            _ => {
                if self.why.is_empty() {
                    self.why = format!("unknown assertion {tag}");
                }
                Tri::Unknown
            }
        }
    }

    fn check_xml(&mut self, assertion: &NodeRef, actual: &Option<String>, what: &str) -> Tri {
        let mut expected = assertion.string_value();
        if has_attribute(assertion, "file") {
            match read_file(&self.folder.join(attribute(assertion, "file")).to_string_lossy()) {
                // A file's line ends are the checkout's (CRLF on Windows); a parsed result's are LF.
                // encoding: the file's own (select-6101's ISO-8859-1), UTF-8 without it.
                Ok(bytes) if attribute(assertion, "encoding").eq_ignore_ascii_case("iso-8859-1") => expected = bytes.iter().map(|&b| char::from(b)).collect::<String>().replace("\r\n", "\n"),
                Ok(bytes) => expected = String::from_utf8_lossy(&bytes).replace("\r\n", "\n"),
                Err(e) => return self.note(&format!("{what} (file not read: {e})")),
            }
        }
        let Some(actual) = actual else {
            return self.note(&format!("{what} (the result cannot be serialized)"));
        };
        let expected = strip_declaration(&expected);
        let trimmed = expected.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        let expected = if trimmed.starts_with('<') && trimmed.ends_with('>') { trimmed.to_owned() } else { expected };
        let actual = strip_declaration(actual);
        if actual == expected {
            return Tri::True;
        }
        // A document type declaration is compared apart (its whitespace collapsed), the rest as XML.
        let ((actual_doctype, actual_rest), (expected_doctype, expected_rest)) = (split_doctype(&actual), split_doctype(&expected));
        let ignore_prefixes = is_true_attribute(assertion, "ignore-prefixes");
        // xml-version="1.1": the expected XML is XML 1.1 (prefixes undeclared, the characters XML 1.0 has not).
        let xml11 = attribute(assertion, "xml-version") == "1.1";
        if actual_doctype == expected_doctype && compare_xml(actual_rest, expected_rest, ignore_prefixes, false, xml11) {
            return Tri::True;
        }
        // Canonical XML keeps whitespace text, so this stays a failure; it is told apart for the ledger.
        if actual_doctype == expected_doctype && compare_xml(actual_rest, expected_rest, ignore_prefixes, true, xml11) {
            return self.note(&format!("[only whitespace text differs] {what}"));
        }
        self.note(what)
    }
}

/// An XML text without its XML declaration (and the white space after it).
fn strip_declaration(s: &str) -> String {
    let t = s.trim_start_matches('\u{FEFF}');
    if t.starts_with("<?xml ")
        && let Some(end) = t.find("?>")
    {
        return t[end + 2..].trim_start_matches(['\r', '\n']).to_owned();
    }
    t.to_owned()
}

/// A serialization's leading document type declaration (no internal subset), its whitespace collapsed, and the
/// rest; None and all of s when it has none.
fn split_doctype(s: &str) -> (Option<String>, &str) {
    let t = s.trim_start_matches([' ', '\t', '\r', '\n']);
    if t.starts_with("<!DOCTYPE")
        && let Some(end) = t.find('>')
        && !t[..end].contains('[')
    {
        return (Some(collapse_space(&t[..=end])), &t[end + 1..]);
    }
    (None, s)
}

fn expects_error(node: &NodeRef) -> bool {
    local_name(node) == "error" || child_elements(node).iter().any(expects_error)
}

/// Whether the assertion, or one in it, is of the serialization.
fn is_about_serialization(node: &NodeRef) -> bool {
    matches!(local_name(node), "assert-serialization" | "serialization-matches") || child_elements(node).iter().any(is_about_serialization)
}

fn judge_case(outcome: &Outcome, assertion: &NodeRef, folder: &Path) -> Verdict {
    let mut judge = Judge { folder, outcome, why: String::new() };
    let t = judge.check(assertion);
    if t == Tri::True {
        return Verdict::new("pass", outcome.error.as_ref().map(code_of).unwrap_or_default());
    }
    if t == Tri::Unknown {
        return Verdict::new("n/a", judge.why);
    }
    if let Some(e) = &outcome.error {
        if !is_own_error(&e.code) && expects_error(assertion) {
            return Verdict::new("wrongError", format!("{}; expected {}", outcome.error_text(), judge.why));
        }
        return Verdict::new("fail", outcome.error_text());
    }
    // A serialization assertion is shown the serialization; any other the raw result written as XML.
    let got = match &outcome.serialized {
        Some(Ok(s)) if is_about_serialization(assertion) => format!("(serialized) {s}"),
        _ => serialize_result(&outcome.principal).unwrap_or_else(|| "(not serializable)".into()),
    };
    Verdict::new("fail", format!("got {}; expected {}", &got[..got.floor_char_boundary(shown())], judge.why))
}

// --- The run ---

/// Runs the cases of the suite at root (its catalog.xml) and writes one line per case to out_tsv: verdict, test set,
/// test case, detail, stylesheet (as qt3run does). Prints the counts, the commonest reasons for fail and the
/// slowest cases. Exit code 0.
pub fn run_x30(root: &str, out_tsv: &str, options: &X30RunOptions) -> u8 {
    CLAIM_STREAMING.store(options.claim_streaming, Ordering::Relaxed);
    let started = Instant::now();
    let folder = Path::new(root);
    let catalog = match load(&folder.join("catalog.xml").to_string_lossy()) {
        Ok(doc) => doc,
        Err(e) => {
            print(&format!("catalog not read\t{e}"));
            return 0;
        }
    };
    let mut tsv = String::from("verdict\tset\tcase\tdetail\tstylesheet\n");
    let mut total = Counts::default();
    let mut by_folder: BTreeMap<String, Counts> = BTreeMap::new();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut slowest: Vec<(u128, String)> = Vec::new();
    let mut sets_run = 0;
    for set_ref in child_elements(&NodeRef::document_element(&catalog)).into_iter().filter(|c| local_name(c) == "test-set") {
        let set_name = attribute(&set_ref, "name");
        if !options.set.is_empty() && set_name != options.set {
            continue;
        }
        let file = attribute(&set_ref, "file");
        let group = file.split('/').nth(1).unwrap_or_default().to_owned();
        let set_file = folder.join(&file);
        let set_folder = set_file.parent().unwrap_or(folder).to_path_buf();
        let set_doc = match load(&set_file.to_string_lossy()) {
            Ok(doc) => doc,
            Err(e) => {
                print(&format!("test set not read\t{e}"));
                continue;
            }
        };
        let set_element = NodeRef::document_element(&set_doc);
        let set_dependencies = dependencies_of(&set_element);
        let mut environments: BTreeMap<String, NodeRef> = BTreeMap::new();
        let mut built: BTreeMap<String, Arc<Environment>> = BTreeMap::new();
        let mut last: LastDocument = None;
        let mut rows: Vec<Row> = Vec::new();
        let mut jobs: Vec<Job> = Vec::new();
        let mut cases = Vec::new();
        for child in child_elements(&set_element) {
            match local_name(&child) {
                "environment" => {
                    environments.insert(attribute(&child, "name"), child);
                }
                "test-case" => cases.push(child),
                _ => {}
            }
        }
        for case in &cases {
            let case_name = attribute(case, "name");
            if !options.test_case.is_empty() && case_name != options.test_case {
                continue;
            }
            let mut dependencies = set_dependencies.clone();
            dependencies.extend(dependencies_of(case));
            let (mut test, mut result, mut environment) = (None, None, None);
            for child in child_elements(case) {
                match local_name(&child) {
                    "test" => test = Some(child),
                    "result" => result = Some(child),
                    "environment" => environment = Some(child),
                    _ => {}
                }
            }
            let mut verdict = unsatisfied(&dependencies).map(|missing| Verdict::new("n/a", missing));
            if verdict.as_ref().is_some_and(|v| v.detail.starts_with("spec ")) {
                continue; // not a case of XSLT 3.0
            }
            let env = match &environment {
                None => Arc::new(Environment::default()),
                Some(e) => {
                    let reference = attribute(e, "ref");
                    if reference.is_empty() {
                        build_environment(e, &set_folder, &mut last)
                    } else if let Some(element) = environments.get(&reference) {
                        built.entry(reference).or_insert_with(|| build_environment(element, &set_folder, &mut last)).clone()
                    } else {
                        verdict.get_or_insert_with(|| Verdict::new("n/a", format!("environment {reference} not found")));
                        Arc::new(Environment::default())
                    }
                }
            };
            if verdict.is_none() {
                if !env.unusable.is_empty() {
                    verdict = Some(Verdict::new("n/a", env.unusable.clone()));
                } else if !env.failed.is_empty() {
                    verdict = Some(Verdict::new("fail", env.failed.clone()));
                }
            }
            // The case's enable_assertions over its set's.
            let assertions = dependencies.iter().rev().find(|(kind, ..)| kind == "enable_assertions").is_some_and(|(.., wanted)| *wanted);
            let dynamic_evaluation = !dependencies.iter().any(|(kind, value, wanted)| kind == "feature" && value == "dynamic_evaluation" && !*wanted);
            let xml11 = dependencies.iter().any(|(kind, value, wanted)| kind == "feature" && value == "XML_1.1" && *wanted);
            let time_limit_ms = if set_name == "catalog" { CATALOG_TIME_LIMIT_MS } else { CASE_TIME_LIMIT_MS };
            let t = test.as_ref().map(|t| Test { assertions, dynamic_evaluation, xml11, time_limit_ms, ..read_test(t, &set_folder, &case_name) });
            let stylesheet = t.as_ref().and_then(|t| t.stylesheet.clone()).or_else(|| env.stylesheet.clone());
            if verdict.is_none() {
                verdict = match (&t, &stylesheet) {
                    (Some(t), _) if !t.unusable.is_empty() => Some(Verdict::new("n/a", t.unusable.clone())),
                    (Some(t), _) if !t.failed.is_empty() => Some(Verdict::new("fail", t.failed.clone())),
                    (_, None) if naming_a_stylesheet(&env).is_none() => Some(Verdict::new("n/a", "no stylesheet")),
                    _ => None,
                };
            }
            let stylesheet_name = stylesheet.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let verdict = match (verdict, &result, t, stylesheet) {
                (Some(v), _, _, _) => Ok(v),
                (None, None, _, _) => Ok(Verdict::new("n/a", "no result")),
                (None, Some(result), Some(t), stylesheet) => match child_elements(result).first() {
                    None => Ok(Verdict::new("n/a", "no assertion")),
                    Some(assertion) => {
                        jobs.push(Job { env: env.clone(), test: t, stylesheet, assertion: assertion.clone() });
                        Err(jobs.len() - 1)
                    }
                },
                _ => Ok(Verdict::new("n/a", "no test")),
            };
            rows.push(Row { case_name, stylesheet_name, verdict });
        }
        let mut done: Vec<Option<(Verdict, u128)>> = run_jobs(&jobs, &set_folder).into_iter().map(Some).collect();
        for Row { case_name, stylesheet_name, verdict } in rows {
            let (verdict, ms) = match verdict {
                Ok(v) => (v, 0),
                Err(i) => done[i].take().unwrap_or_else(|| (Verdict::new("fail", "not run"), 0)),
            };
            slowest.push((ms, format!("{set_name}\t{case_name}\t{}", verdict.verdict)));
            if slowest.len() > 2 * SLOWEST_SHOWN {
                slowest.sort_by_key(|s| std::cmp::Reverse(s.0));
                slowest.truncate(SLOWEST_SHOWN);
            }
            total.add(&verdict.verdict);
            by_folder.entry(group.clone()).or_default().add(&verdict.verdict);
            if verdict.verdict == "fail" {
                *reasons.entry(reason_of(&verdict.detail)).or_default() += 1;
            }
            tsv += &format!("{}\t{set_name}\t{case_name}\t{}\t{}\n", verdict.verdict, field(&verdict.detail), field(&stylesheet_name));
        }
        sets_run += 1;
    }
    if let Err(e) = write_file(out_tsv, tsv.as_bytes()) {
        print(&format!("cannot write\t{e}"));
    }
    print(&format!("test sets\t{sets_run}"));
    print(&format!("test cases (XSLT 3.0)\t{}", total.all()));
    print(&format!("pass\t{}\t{} of all, {} of those run", total.pass, percent(total.pass, total.all()), percent(total.pass, total.run())));
    print(&format!("wrongError\t{}", total.wrong_error));
    print(&format!("fail\t{}", total.fail));
    print(&format!("n/a\t{}", total.not_applicable));
    for (g, c) in &by_folder {
        print(&format!("  {g}\t{} / {} run ({}), n/a {}", c.pass, c.run(), percent(c.pass, c.run()), c.not_applicable));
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
    print(&format!("streamed sources\t{}", STREAMED.load(Ordering::Relaxed)));
    print(&format!("time\t{:.1} s", started.elapsed().as_secs_f64()));
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suite_xml::testing::{scratch, write};
    use kx::tree::parse_document;
    use kx::xml::ParseOptions;

    const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

    fn initial(body: &str) -> String {
        format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>")
    }

    #[test]
    fn unicode_version_is_ours_only() {
        assert!(has("unicode-version", "16.0"));
        assert!(!has("unicode-version", "9.0"));
        assert!(!has("unicode-version", "6.0"));
        assert!(!has("unicode-version", "17.0"));
        assert!(!has("unicode-version", ""));
    }

    #[test]
    fn a_dtd_and_xml_1_1_are_claimed() {
        assert!(has("feature", "dtd"));
        assert!(has("feature", "XML_1.1"));
        assert!(has("feature", "backwards_compatibility"));
        assert!(!has("feature", "streaming"));
    }

    #[test]
    fn an_environment_provides_resources_collections_and_collations() {
        let root = scratch("x30run-environment");
        let folder = Path::new(&root);
        write(&format!("{root}/a.xml"), "<a/>");
        write(&format!("{root}/b.xml"), "<!DOCTYPE b [<!ATTLIST c id ID #IMPLIED>]><b><c id='f'/></b>");
        write(&format!("{root}/t.txt"), "text");
        let env = |xml: &str| {
            let doc = parse_document(xml.as_bytes(), &ParseOptions::default()).unwrap();
            build_environment(&NodeRef::document_element(&doc), folder, &mut None)
        };
        let usable = |e: &Environment| e.unusable.is_empty() && e.failed.is_empty();

        // A resource: its octets under its URI (a relative one is in the test set's folder), with what is known of them.
        let e = env("<environment><resource file='t.txt' uri='t.txt' media-type='text/plain' encoding='utf-16'/><resource file='t.txt' uri='http://example.com/t'/></environment>");
        assert!(usable(&e), "{} {}", e.unusable, e.failed);
        let t = &e.resources.texts[&file_uri(&folder.join("t.txt"))];
        assert_eq!((t.bytes.as_slice(), t.encoding.as_deref(), t.media_type.as_deref()), (b"text".as_slice(), Some("utf-16"), Some("text/plain")));
        let t = &e.resources.texts["http://example.com/t"];
        assert_eq!((t.bytes.as_slice(), t.encoding.as_deref(), t.media_type.as_deref()), (b"text".as_slice(), None, None));
        // One whose content is on the web is not at hand, and one that is not there fails.
        assert_eq!(env("<environment><resource file='http://www.w3.org/x' uri='http://www.w3.org/x'/></environment>").unusable, "environment resource on the web");
        assert!(env("<environment><resource file='none.txt' uri='none.txt'/></environment>").failed.contains("none.txt"));

        // A collection: its documents (or the element a fragment identifies), and their URIs; "" is the default one.
        let e = env("<environment><collection uri='c'><source file='a.xml' uri='a.xml'/><source file='b.xml#f' uri='b.xml#f'/></collection><collection uri=''/></environment>");
        assert!(usable(&e), "{} {}", e.unusable, e.failed);
        let key = file_uri(&folder.join("c"));
        let names: Vec<String> = e.resources.collections[&key].iter().map(|i| match i {
            Item::Node(n) if n.parent().is_none() => "/".to_owned(),
            Item::Node(n) => local_name(n).to_owned(),
            _ => "?".to_owned(),
        }).collect();
        assert_eq!(names, ["/", "c"]);
        assert_eq!(e.resources.uri_collections[&key], [file_uri(&folder.join("a.xml")), format!("{}#f", file_uri(&folder.join("b.xml")))]);
        assert!(e.resources.collections[""].is_empty());
        assert!(env("<environment><collection uri='c'><source file='b.xml#nope' uri='b.xml#nope'/></collection></environment>").failed.contains("nope"));

        // A collation: one this processor has, or the case is not its own.
        assert!(usable(&env("<environment><collation uri='http://www.w3.org/xslts/collation/caseblind'/></environment>")));
        assert!(usable(&env("<environment><collation uri='http://www.w3.org/2005/xpath-functions/collation/codepoint'/></environment>")));
        assert_eq!(env("<environment><collation uri='http://example.com/none'/></environment>").unusable, "environment collation http://example.com/none");

        // An output that asks for serialization asks for what is always done; anything else is not read.
        assert!(usable(&env("<environment><output serialize='yes'/></environment>")));
        assert_eq!(env("<environment><output serialize='yes' file='x.xml'/></environment>").unusable, "environment output file");
    }

    #[test]
    fn a_param_is_cast_to_a_plain_atomic_as() {
        // The value is cast to a plain atomic as (xslt30-test static-013b: select="111" as="xs:untypedAtomic" is the
        // xs:untypedAtomic 111; static-013c: as="xs:string" the string, which a parameter of xs:integer rejects).
        let value = |param: &str| {
            let doc = parse_document(param.as_bytes(), &ParseOptions::default()).unwrap();
            param_value(&NodeRef::document_element(&doc), None).unwrap()
        };
        let ty = |v: &Sequence| match v.as_slice() {
            [Item::Atomic(a)] => a.ty(),
            _ => panic!("not one atomic value"),
        };
        assert_eq!(ty(&value("<param as='xs:untypedAtomic' select='111'/>")), kx::xdm::types::Type::UntypedAtomic);
        assert_eq!(ty(&value("<param as='xs:string' select='111'/>")), kx::xdm::types::Type::String);
        assert_eq!(ty(&value("<param as='xs:string' select=\"'a'\"/>")), kx::xdm::types::Type::String);
        // Another as is left as it is.
        assert_eq!(value("<param as='xs:string*' select='1, 2'/>").len(), 2);
        assert_eq!(ty(&value("<param as='item()' select='1'/>")), kx::xdm::types::Type::Integer);
    }

    /// case name -> (verdict, detail), from an x30run TSV.
    fn verdicts(tsv: &str) -> BTreeMap<String, (String, String)> {
        let text = String::from_utf8_lossy(&read_file(tsv).unwrap_or_default()).into_owned();
        text.lines()
            .skip(1)
            .filter_map(|line| {
                let f: Vec<&str> = line.splitn(5, '\t').collect();
                (f.len() == 5).then(|| (f[2].to_owned(), (f[0].to_owned(), f[3].to_owned())))
            })
            .collect()
    }

    #[test]
    fn judges_a_small_suite() {
        let root = scratch("x30run-judge");
        write(&format!("{root}/catalog.xml"), "<catalog xmlns='http://www.w3.org/2012/10/xslt-test-catalog'><test-set name='t' file='tests/t/_t-test-set.xml'/></catalog>");
        write(&format!("{root}/tests/t/one.xsl"), &initial("<out>1</out>"));
        write(&format!("{root}/tests/t/bad.xsl"), &format!("<xsl:stylesheet xmlns:xsl='{XSL}'/>"));
        write(&format!("{root}/tests/t/count.xsl"), &initial("<out><xsl:value-of select='count(//a)'/></out>"));
        write(&format!("{root}/tests/t/name.xsl"), &initial("<out><xsl:value-of select='name(.)'/></out>"));
        let static_param = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:param name='p' static='yes' select=\"'d'\"/><xsl:template name='xsl:initial-template'><out xsl:use-when=\"$p = 's'\"><xsl:value-of select='$p'/></out></xsl:template></xsl:stylesheet>");
        write(&format!("{root}/tests/t/static.xsl"), &static_param);
        write(&format!("{root}/tests/t/coded.xsl"), &initial("<xsl:message terminate='yes' error-code='Q{{urn:e}}E1'/>"));
        let xhtml = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:output method='xhtml' html-version='5'/><xsl:template name='xsl:initial-template'><html xmlns='http://www.w3.org/1999/xhtml'><body/></html></xsl:template></xsl:stylesheet>");
        write(&format!("{root}/tests/t/xhtml.xsl"), &xhtml);
        let params = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:template name='t'><xsl:param name='a'/><xsl:param name='b' tunnel='yes'/><out><xsl:value-of select='$a, $b'/></out></xsl:template><xsl:template match='.'><xsl:param name='a'/><out><xsl:value-of select='. + $a'/></out></xsl:template></xsl:stylesheet>");
        write(&format!("{root}/tests/t/params.xsl"), &params);
        write(&format!("{root}/tests/t/both.xsl"), &format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'><out>t</out></xsl:template><xsl:template match='/'><out>m</out></xsl:template></xsl:stylesheet>"));
        write(&format!("{root}/tests/t/rd.xsl"), &initial("<out>p</out><xsl:result-document href='r/sec.xml' method='text'>s</xsl:result-document>"));
        write(&format!("{root}/tests/t/json2.xsl"), &format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:output method='json'/><xsl:template name='xsl:initial-template'><xsl:sequence select='1, 2'/></xsl:template></xsl:stylesheet>"));
        write(&format!("{root}/tests/t/evaluate.xsl"), &initial("<out><xsl:value-of select=\"system-property('xsl:supports-dynamic-evaluation')\"/></out>"));
        write(&format!("{root}/tests/t/xml11.xsl"), &initial("<a xmlns:n='urn:n' xsl:inherit-namespaces='no'><xsl:element name='b'><xsl:value-of select='codepoints-to-string(7)'/></xsl:element></a>"));
        write(&format!("{root}/tests/t/cou.xsl"), &initial("<out><xsl:value-of select='empty(current-output-uri())'/></out>"));
        write(&format!("{root}/tests/t/cou2.xsl"), &initial("<out><xsl:value-of select='current-output-uri()'/></out>"));
        write(&format!("{root}/tests/t/spaced.xsl"), &format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template' expand-text='yes'>\n  {{'s'}}\n</xsl:template></xsl:stylesheet>"));
        write(&format!("{root}/tests/t/text.xsl"), &format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:output method='text'/><xsl:template name='xsl:initial-template'><xsl:text>a&amp;&#10;b&#10;</xsl:text></xsl:template></xsl:stylesheet>"));
        write(&format!("{root}/tests/t/crlf.out"), "a&\r\nb\r\n");
        let case = |name: &str, stylesheet: &str, extra: &str, result: &str| {
            format!("<test-case name='{name}'>{extra}<test><stylesheet file='{stylesheet}'/><initial-template name='xsl:initial-template' xmlns:xsl='{XSL}'/></test><result>{result}</result></test-case>")
        };
        let cases = [
            case("xml", "one.xsl", "", "<assert-xml><![CDATA[<out>1</out>]]></assert-xml>"),
            case("xml-space", "one.xsl", "", "<assert-xml><![CDATA[ <out>1</out>\n ]]></assert-xml>"),
            // assert-string-value normalizes space unless normalize-space="false" (catalog-schema.xsd: default true).
            case("string-spaced", "spaced.xsl", "", "<assert-string-value>s</assert-string-value>"),
            case("string-exact", "spaced.xsl", "", "<assert-string-value normalize-space='false'>s</assert-string-value>"),
            // An error code in a namespace of its own is compared as Q{uri}local.
            case("coded", "coded.xsl", "", "<error code='Q{urn:e}E1'/>"),
            // A prefixed code: the prefix is the error element's (assert-006).
            case("coded-prefixed", "coded.xsl", "", "<error xmlns:e='urn:e' code='e:E1'/>"),
            case("assert", "one.xsl", "", "<assert>/out = '1'</assert>"),
            case("string", "one.xsl", "", "<assert-string-value>1</assert-string-value>"),
            case("wrong", "one.xsl", "", "<assert-xml><![CDATA[<out>2</out>]]></assert-xml>"),
            case("error", "bad.xsl", "", "<error code='XTSE0010'/>"),
            case("wrong-error", "bad.xsl", "", "<error code='XTSE0130'/>"),
            case("any", "one.xsl", "", "<any-of><error code='XTDE0001'/><assert-xml><![CDATA[<out>1</out>]]></assert-xml></any-of>"),
            case("not", "one.xsl", "", "<not><assert>/out = '2'</assert></not>"),
            case("streaming", "one.xsl", "<dependencies><feature value='streaming'/></dependencies>", "<assert>true()</assert>"),
            // assert-serialization: the whitespace around a document type declaration is no difference.
            case("doctype", "xhtml.xsl", "", "<assert-serialization><![CDATA[<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><body></body></html>]]></assert-serialization>"),
            case("doctype-other", "xhtml.xsl", "", "<assert-serialization><![CDATA[<!DOCTYPE html SYSTEM \"x\"><html xmlns=\"http://www.w3.org/1999/xhtml\"><body></body></html>]]></assert-serialization>"),
            // This processor's types are XSD 1.1's (as qt3run's xsd-version).
            case("xsd10", "one.xsl", "<dependencies><feature value='XSD_1.1' satisfied='false'/></dependencies>", "<assert>true()</assert>"),
            // The dynamic_evaluation feature: a case runs with xsl:evaluate, or without when it wants a processor without.
            case("evaluate-on", "evaluate.xsl", "<dependencies><feature value='dynamic_evaluation'/></dependencies>", "<assert>/out = 'yes'</assert>"),
            case("evaluate-off", "evaluate.xsl", "<dependencies><feature value='dynamic_evaluation' satisfied='false'/></dependencies>", "<assert>/out = 'no'</assert>"),
            // No stylesheet: the one the source names with an xml-stylesheet processing instruction, here embedded.
            "<test-case name='associated'><environment><source role='.'><content><![CDATA[<?xml-stylesheet type='text/xsl' href='#s'?><doc><xsl:stylesheet xml:id='s' version='3.0' xmlns:xsl='http://www.w3.org/1999/XSL/Transform'><xsl:template match='/'><out><xsl:value-of select='doc/p'/></out></xsl:template></xsl:stylesheet><p>v</p></doc>]]></content></source></environment><dependencies><feature value='xsl-stylesheet-processing-instruction'/></dependencies><test/><result><assert-xml><![CDATA[<out>v</out>]]></assert-xml></result></test-case>".to_owned(),
            "<test-case name='not-associated'><environment><source role='.'><content><![CDATA[<doc/>]]></content></source></environment><test/><result><assert>true()</assert></result></test-case>".to_owned(),
            // The XML_1.1 feature: a case runs with XML 1.1's characters, or with XML 1.0's when it wants a processor
            // without; assert-xml xml-version="1.1" reads XML 1.1 (a prefix undeclared, a control character).
            case("xml11", "xml11.xsl", "<dependencies><feature value='XML_1.1'/></dependencies>", "<assert-xml xml-version='1.1'><![CDATA[<a xmlns:n=\"urn:n\"><b xmlns:n=\"\">&#7;</b></a>]]></assert-xml>"),
            case("xml11-declared", "xml11.xsl", "<dependencies><feature value='XML_1.1'/></dependencies>", "<assert-xml xml-version='1.1'><![CDATA[<a xmlns:n=\"urn:n\"><b>&#7;</b></a>]]></assert-xml>"),
            case("xml10", "xml11.xsl", "<dependencies><feature value='XML_1.1' satisfied='false'/></dependencies>", "<error code='FOCH0001'/>"),
            case("matches", "one.xsl", "", "<serialization-matches flags='i'>^&lt;\\?XML</serialization-matches>"),
            case("source", "count.xsl", "<environment ref='two-a'/>", "<assert-xml><![CDATA[<out>2</out>]]></assert-xml>"),
            case("source-select", "name.xsl", "<environment><source role='.' select='/r/a'><content><![CDATA[<r><a/></r>]]></content></source></environment>", "<assert-xml><![CDATA[<out>a</out>]]></assert-xml>"),
            format!("<test-case name='static'><test><stylesheet file='static.xsl'/><param name='p' static='yes' select=\"'s'\"/><initial-template name='xsl:initial-template' xmlns:xsl='{XSL}'/></test><result><assert-xml><![CDATA[<out>s</out>]]></assert-xml></result></test-case>"),
            // The params of initial-template and initial-mode go to the template called (initial-template-002).
            "<test-case name='initial-params'><test><stylesheet file='params.xsl'/><initial-template name='t'><param name='a' select='1'/><param name='b' tunnel='yes' select='2'/></initial-template></test><result><assert-xml><![CDATA[<out>1 2</out>]]></assert-xml></result></test-case>".to_owned(),
            "<test-case name='initial-mode-params'><test><stylesheet file='params.xsl'/><initial-mode select='5'><param name='a' select='1'/></initial-mode></test><result><assert-xml><![CDATA[<out>6</out>]]></assert-xml></result></test-case>".to_owned(),
            // output/@result-var: the raw result as a variable of the assert (initial-template-004).
            "<test-case name='result-var'><test><stylesheet file='params.xsl'/><initial-mode select='5'><param name='a' select='1'/></initial-mode><output tree='no' result-var='result'/></test><result><assert>count($result) = 1 and $result/self::out = '6'</assert></result></test-case>".to_owned(),
            // assert-xml compares whitespace text too; a failure that is only that says so.
            case("xml-whitespace", "xhtml.xsl", "", "<assert-xml><![CDATA[<html xmlns=\"http://www.w3.org/1999/xhtml\">\n  <body/>\n</html>]]></assert-xml>"),
            // Without initial-template, -mode or -function, a source is processed by applying templates to it, though
            // the stylesheet has xsl:initial-template (function-lookup-008); without a source, that template is called.
            "<test-case name='source-apply'><environment ref='two-a'/><test><stylesheet file='both.xsl'/></test><result><assert-xml><![CDATA[<out>m</out>]]></assert-xml></result></test-case>".to_owned(),
            "<test-case name='no-source-call'><test><stylesheet file='both.xsl'/></test><result><assert-xml><![CDATA[<out>t</out>]]></assert-xml></result></test-case>".to_owned(),
            // assert-result-document: the secondary result whose URI is uri resolved against the base output URI
            // (results/<case>.out in the test set's folder when output/@file does not give one).
            case("result-doc", "rd.xsl", "", "<all-of><assert-xml><![CDATA[<out>p</out>]]></assert-xml><assert-result-document uri='r/sec.xml'><all-of><assert-serialization>s</assert-serialization><assert>ends-with(base-uri(/), '/tests/t/results/r/sec.xml')</assert></all-of></assert-result-document></all-of>"),
            // An error expected: a serialization error counts when the transformation itself succeeded.
            case("serialization-error", "json2.xsl", "", "<error code='SERE0023'/>"),
            case("result-doc-missing", "rd.xsl", "", "<assert-result-document uri='r/other.xml'><assert>true()</assert></assert-result-document>"),
            // output/@file: the base output URI, against the test set's folder; #absent for none (current-output-uri-013).
            format!("<test-case name='output-absent'><test><stylesheet file='cou.xsl'/><initial-template name='xsl:initial-template' xmlns:xsl='{XSL}'/><output file='#absent'/></test><result><assert-xml><![CDATA[<out>true</out>]]></assert-xml></result></test-case>"),
            format!("<test-case name='output-file'><test><stylesheet file='cou2.xsl'/><initial-template name='xsl:initial-template' xmlns:xsl='{XSL}'/><output file='results/x.xml'/></test><result><assert>ends-with(/out, '/tests/t/results/x.xml')</assert></result></test-case>"),
            // A file's line ends are the checkout's: CRLF is no difference from LF (output-0303).
            case("file-crlf", "text.xsl", "", "<assert-serialization method='text' file='crlf.out'/>"),
            // A serialization assertion that fails shows the serialization, not the raw result written as XML.
            case("got-serialized", "text.xsl", "", "<assert-serialization>x</assert-serialization>"),
            "<test-case name='old'><dependencies><spec value='XSLT20'/></dependencies><test><stylesheet file='one.xsl'/></test><result><assert>true()</assert></result></test-case>".to_owned(),
        ];
        write(
            &format!("{root}/tests/t/_t-test-set.xml"),
            &format!("<test-set name='t' xmlns='http://www.w3.org/2012/10/xslt-test-catalog'><environment name='two-a'><source role='.'><content><![CDATA[<r><a/><a/></r>]]></content></source></environment>{}</test-set>", cases.concat()),
        );
        let out = format!("{root}/out.tsv");
        run_x30(&root, &out, &X30RunOptions::default());
        let v = verdicts(&out);
        let verdict = |name: &str| v.get(name).map(|(verdict, detail)| format!("{verdict} {detail}")).unwrap_or_else(|| "(none)".into());
        for name in ["evaluate-on", "evaluate-off", "xml11", "xml10", "associated", "xml", "xml-space", "assert", "string", "string-spaced", "coded", "coded-prefixed", "error", "any", "not", "matches", "source", "source-select", "static", "doctype", "initial-params", "initial-mode-params", "result-var", "source-apply", "no-source-call", "result-doc", "output-absent", "output-file", "serialization-error", "file-crlf"] {
            assert!(verdict(name).starts_with("pass"), "{name}: {}", verdict(name));
        }
        assert!(verdict("xml11-declared").starts_with("fail"), "{}", verdict("xml11-declared"));
        assert_eq!(verdict("not-associated"), "n/a no stylesheet");
        assert!(verdict("wrong").starts_with("fail"), "{}", verdict("wrong"));
        assert!(!verdict("wrong").contains("whitespace"), "{}", verdict("wrong"));
        assert!(verdict("xml-whitespace").starts_with("fail ") && verdict("xml-whitespace").contains("expected [only whitespace text differs] assert-xml"), "{}", verdict("xml-whitespace"));
        assert!(verdict("doctype-other").starts_with("fail"), "{}", verdict("doctype-other"));
        assert!(verdict("result-doc-missing").starts_with("fail") && verdict("result-doc-missing").contains("r/other.xml"), "{}", verdict("result-doc-missing"));
        assert!(verdict("string-exact").starts_with("fail"), "{}", verdict("string-exact"));
        assert!(verdict("wrong-error").starts_with("wrongError"), "{}", verdict("wrong-error"));
        assert!(verdict("streaming").starts_with("n/a"), "{}", verdict("streaming"));
        assert!(verdict("xsd10").starts_with("n/a"), "{}", verdict("xsd10"));
        assert_eq!(verdict("old"), "(none)"); // not a case of XSLT 3.0
        assert!(verdict("got-serialized").starts_with("fail got (serialized) a&"), "{}", verdict("got-serialized"));
    }
}
