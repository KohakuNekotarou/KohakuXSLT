//! "kxtest schrun <schematron testsuite root> <scratch folder>": runs the XSLT-binding Schematron test suite
//! (github.com/rkottmann/schxslt-testsuite, fetched separately, never into this repository) through kx::job::schematron:
//! each testcase's documents and schema are written under the scratch folder, the primary document is validated
//! with each query binding the schema can be read with (xslt, xslt2, xslt3), and the outcome is judged by the
//! testcase's expectValid (a failed assertion or a successful report makes a document invalid) and its
//! expectations (XPath expressions on the SVRL report, true when the case passes).

use std::collections::BTreeMap;
use std::path::Path;

use kx::job::{SchematronRequest, SourceInput};
use kx::schematron::{Binding, SCHEMATRON_NAMESPACE, SVRL_NAMESPACE};
use kx::serialize::xml::{SerializeOptions, serialize_node};
use kx::tree::NodeRef;
use kx::xdm::item::{Item, effective_boolean_value};
use kx::xpath::{DynamicContext, StaticContext, compile_xpath, evaluate};

use crate::suite_xml::{attribute, child_elements, find_attribute, host, load, local_name, print};

const TESTSUITE_NAMESPACE: &str = "tag:dmaus@dmaus.name,2019:Schematron:Testsuite";

/// Testcases whose own documents cannot meet their expectations, skipped: svrl-name-path expects the value of an
/// attribute its document does not have, svrl-value-of the text of a child element its document does not have.
const UNSOUND: [&str; 2] = ["svrl-name-path", "svrl-value-of"];

/// The outcome of one testcase with one binding: None when it passed, else why not.
fn judge(case: &NodeRef, schema: &NodeRef, binding: Binding, folder: &Path) -> Result<Option<String>, String> {
    let documents = child_elements(case).into_iter().find(|e| local_name(e) == "documents").ok_or("no documents")?;
    let schemas = child_elements(case).into_iter().find(|e| local_name(e) == "schemas").ok_or("no schemas")?;
    let primary = attribute(&schemas, "document");
    let mut primary_path = None;
    for d in child_elements(&documents) {
        let filename = attribute(&d, "filename");
        let path = folder.join(&filename);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let content = child_elements(&d).into_iter().next().ok_or("an empty document")?;
        kx::host::write_file(&path.to_string_lossy(), serialize_node(&content, &SerializeOptions { omit_xml_declaration: false }).as_bytes())?;
        if find_attribute(&d, "id") == Some(primary.as_str()) {
            primary_path = Some(path);
        }
    }
    let primary_path = primary_path.ok_or("no primary document")?;
    let schema_path = folder.join("schema.sch");
    kx::host::write_file(&schema_path.to_string_lossy(), serialize_node(schema, &SerializeOptions { omit_xml_declaration: false }).as_bytes())?;
    let mut request = SchematronRequest::new(schema_path.to_string_lossy().into_owned(), SourceInput::File(primary_path.to_string_lossy().into_owned()));
    request.phase = find_attribute(&schemas, "phase").map(str::to_owned);
    request.without_binding = binding;
    request.host = host();
    request.limits.time_limit_ms = 60_000;
    request.report.quiet_rules = true;
    let outcome = match kx::job::schematron(&request) {
        Ok(outcome) => outcome,
        Err(e) => return Ok(Some(format!("error: {}", e.text))),
    };
    let expect_valid = attribute(case, "expectValid") == "true";
    if outcome.findings.valid() != expect_valid {
        return Ok(Some(format!("valid is {}, expected {expect_valid}: {}", outcome.findings.valid(), outcome.svrl.replace('\n', " "))));
    }
    let Some(expectations) = child_elements(case).into_iter().find(|e| local_name(e) == "expectations") else {
        return Ok(None);
    };
    let report = kx::tree::parse_document(outcome.svrl.as_bytes(), &kx::xml::ParseOptions::default()).map_err(|e| e.describe())?;
    for x in child_elements(&expectations) {
        let test = attribute(&x, "test");
        let mut namespaces = BTreeMap::new();
        namespaces.insert("svrl".to_owned(), SVRL_NAMESPACE.to_owned());
        namespaces.insert("sch".to_owned(), SCHEMATRON_NAMESPACE.to_owned());
        let sc = StaticContext { namespaces, ..StaticContext::default() };
        let mut dc = DynamicContext::default();
        dc.set_context_item(Item::Node(NodeRef::root(&report)));
        let held = compile_xpath(&test, &sc).and_then(|c| evaluate(&c, &mut dc)).and_then(|v| effective_boolean_value(&v)).map_err(|e| e.describe())?;
        if !held {
            return Ok(Some(format!("expectation false: {test}: {}", outcome.svrl.replace('\n', " "))));
        }
    }
    Ok(None)
}

/// The bindings a schema is tested with: the one it names, else all three.
fn bindings_of(schema: &NodeRef) -> Vec<Binding> {
    match find_attribute(schema, "queryBinding") {
        Some("xslt") => vec![Binding::Xslt],
        Some("xslt2") => vec![Binding::Xslt2],
        Some("xslt3") => vec![Binding::Xslt3],
        Some(_) => Vec::new(),
        None => vec![Binding::Xslt, Binding::Xslt2, Binding::Xslt3],
    }
}

/// Runs every testcase under root/testsuite/tests (or root itself, when it holds the testcases); 0 when all passed.
pub fn run_schematron(root: &str, scratch: &str, only: &str) -> u8 {
    let dir = [Path::new(root).join("testsuite").join("tests"), Path::new(root).to_path_buf()].into_iter().find(|d| d.join("rule-order.xml").exists()).unwrap_or_else(|| Path::new(root).to_path_buf());
    let mut files: Vec<_> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "xml")).collect(),
        Err(e) => {
            print(&format!("{}: {e}", dir.display()));
            return 2;
        }
    };
    files.sort();
    let (mut passed, mut failed, mut skipped) = (0, 0, 0);
    for file in files {
        let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if !only.is_empty() && name != only {
            continue;
        }
        if only.is_empty() && UNSOUND.contains(&name.as_str()) {
            print(&format!("{name}\tskipped: the testcase cannot pass as written"));
            skipped += 1;
            continue;
        }
        let case = match load(&file.to_string_lossy()) {
            Ok(doc) => doc,
            Err(e) => {
                print(&format!("{name}\tunreadable\t{e}"));
                failed += 1;
                continue;
            }
        };
        let Some(case) = child_elements(&NodeRef::root(&case)).into_iter().find(|e| e.namespace_uri() == TESTSUITE_NAMESPACE) else {
            continue;
        };
        let Some(schemas) = child_elements(&case).into_iter().find(|e| local_name(e) == "schemas") else {
            continue;
        };
        for schema in child_elements(&schemas) {
            for binding in bindings_of(&schema) {
                let folder = Path::new(scratch).join(&name).join(binding.name());
                let _ = std::fs::create_dir_all(&folder);
                let (case, schema) = (case.clone(), schema.clone());
                let outcome = kx::host::run_with_stack(crate::qt3run::CASE_STACK, move || judge(&case, &schema, binding, &folder).unwrap_or_else(|e| Some(format!("harness: {e}")))).unwrap_or_else(|e| Some(format!("harness: {e}")));
                match outcome {
                    None => passed += 1,
                    Some(why) => {
                        failed += 1;
                        let why: String = why.chars().take(600).collect();
                        print(&format!("{name}\t{}\tFAIL\t{why}", binding.name()));
                    }
                }
            }
        }
    }
    print(&format!("{passed} passed, {failed} failed, {skipped} testcases skipped"));
    u8::from(failed != 0)
}
