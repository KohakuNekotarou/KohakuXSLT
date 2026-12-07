//! fn:doc, fn:doc-available, fn:document-uri, fn:base-uri (F&O 3.1 sections 14.6.1, 14.6.2, 2.6, 2.5) and the
//! resources a dynamic context reads from (M2f Task 2): files in a folder of the test's own, the static base URI
//! pointing into it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::compiler::{compile_xpath, evaluate};
use super::context::{DynamicContext, StaticContext};
use super::resources::Resources;
use super::test_helpers::{EvalSetup, run_on, run_with};
use crate::core::error::XPathError;
use crate::host::{FileEntityResolver, write_file};
use crate::xpath::describe::describe_sequence;

/// A folder of its own for each test, with the files given written into it; the static base URI of a query in it.
fn folder(files: &[(&str, &str)]) -> (String, String) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("kx-doc-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    // Empty: an earlier run with the same process id leaves its files behind.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    for (name, content) in files {
        write_file(&format!("{dir}\\{name}"), content.as_bytes()).unwrap();
    }
    let base = format!("file:///{}/q.xq", dir.replace('\\', "/"));
    (dir, base)
}

fn in_folder(base: &str) -> EvalSetup {
    EvalSetup { base_uri: base.to_owned(), ..EvalSetup::default() }
}

/// The value, or the error's code and message.
fn evaluated(expression: &str, base: &str, dc: &mut DynamicContext) -> Result<String, XPathError> {
    let sc = StaticContext { base_uri: base.to_owned(), ..StaticContext::default() };
    let compiled = compile_xpath(expression, &sc)?;
    Ok(describe_sequence(&evaluate(&compiled, dc)?))
}

const A: &str = r#"<r x="1"><c/></r>"#;

#[test]
fn doc_reads_files() {
    let (dir, base) = folder(&[
        ("a.xml", A),
        ("bad.xml", "<r>"),
        ("d.xml", r#"<!DOCTYPE r SYSTEM "r.dtd"><r>&e;</r>"#),
        ("r.dtd", r#"<!ENTITY e "from the DTD">"#),
    ]);
    let setup = in_folder(&base);
    for (expression, expected) in [
        ("doc('a.xml')/r/@x", "attribute x=\"1\""),
        ("doc('a.xml') is doc('a.xml')", "boolean true"),
        ("doc(resolve-uri('a.xml')) is doc('a.xml')", "boolean true"),
        ("ends-with(string(document-uri(doc('a.xml'))), '/a.xml')", "boolean true"),
        ("string(document-uri(doc('a.xml'))) eq string(resolve-uri('a.xml'))", "boolean true"),
        ("doc(())", "()"),
        ("doc('missing.xml')", "FODC0002"),
        ("doc-available('missing.xml')", "boolean false"),
        ("doc-available('a.xml')", "boolean true"),
        ("doc-available(())", "boolean false"),
        ("doc('bad.xml')", "FODC0002"),
        ("doc-available('bad.xml')", "boolean false"),
        ("doc('a.xml#frag')", "FODC0002"),
        ("doc('a%zz.xml')", "FODC0005"),
        ("doc-available('a%zz.xml')", "boolean false"),
        ("string(doc('d.xml')/r)", "string \"from the DTD\""),
    ] {
        assert_eq!(run_with(expression, &setup), expected, "{expression} in {dir}");
    }
    assert_eq!(run_with("doc('a.xml')", &EvalSetup::default()), "FODC0002"); // no static base URI
    let nothing = EvalSetup { resources: Some(Arc::new(Resources::none())), ..in_folder(&base) };
    assert_eq!(run_with("doc('a.xml')", &nothing), "FODC0002");
    assert_eq!(run_with("doc-available('a.xml')", &nothing), "boolean false");
}

#[test]
fn doc_answers_stay_the_same() {
    // Review Focus 2: what was read once is the answer for the rest of the execution, also after the file changes.
    let (dir, base) = folder(&[("a.xml", A)]);
    let mut dc = DynamicContext::default();
    assert_eq!(evaluated("string(doc('a.xml')/r/@x)", &base, &mut dc).unwrap(), "string \"1\"");
    write_file(&format!("{dir}\\a.xml"), br#"<r x="2"/>"#).unwrap();
    assert_eq!(evaluated("string(doc('a.xml')/r/@x)", &base, &mut dc).unwrap(), "string \"1\"");
    assert_eq!(evaluated("doc-available('later.xml')", &base, &mut dc).unwrap(), "boolean false");
    write_file(&format!("{dir}\\later.xml"), b"<l/>").unwrap();
    assert_eq!(evaluated("doc-available('later.xml')", &base, &mut dc).unwrap(), "boolean false");
    // A new execution reads afresh.
    assert_eq!(evaluated("string(doc('a.xml')/r/@x)", &base, &mut DynamicContext::default()).unwrap(), "string \"2\"");
}

#[test]
fn doc_refuses() {
    // Review Focus 1: no devices, no other machine, no other scheme, nothing larger than the limit.
    let (_, base) = folder(&[("big.xml", &format!("<r>{}</r>", "x".repeat(100)))]);
    for (expression, why) in [
        ("doc('nul')", "device"),
        ("doc('COM1.xml')", "device"),
        ("doc('file://other-machine/share/x.xml')", "another machine"),
        ("doc('http://example.com/x.xml')", "only files"),
    ] {
        let e = evaluated(expression, &base, &mut DynamicContext::default()).unwrap_err();
        assert_eq!(e.code, "FODC0002", "{expression}");
        assert!(e.message.contains(why), "{expression}: {}", e.message);
    }
    let mut small = DynamicContext::default();
    small.resources = Arc::new(Resources { resolver: Some(Arc::new(FileEntityResolver { max_bytes: 10 })), ..Resources::none() });
    let e = evaluated("doc('big.xml')", &base, &mut small).unwrap_err();
    assert_eq!(e.code, "FODC0002");
    assert!(e.message.contains("larger than"), "{}", e.message);
}

#[test]
fn document_and_base_uris() {
    let (_, base) = folder(&[("a.xml", A), ("b.xml", r#"<r xml:base="http://e.com/d/"><s xml:base="sub/"><t a="1"/><?p x?></s><u xml:base="http://f.com/"/></r>"#)]);
    let setup = in_folder(&base);
    for (expression, expected) in [
        ("document-uri(doc('a.xml')/r)", "()"),
        ("document-uri(())", "()"),
        ("ends-with(string(base-uri(doc('a.xml'))), '/a.xml')", "boolean true"),
        ("ends-with(string(base-uri(doc('a.xml')/r/c)), '/a.xml')", "boolean true"),
        ("string(base-uri(doc('b.xml')/r))", "string \"http://e.com/d/\""),
        ("string(base-uri(doc('b.xml')//t))", "string \"http://e.com/d/sub/\""),
        ("string(base-uri(doc('b.xml')//t/@a))", "string \"http://e.com/d/sub/\""),
        ("string(base-uri(doc('b.xml')//processing-instruction()))", "string \"http://e.com/d/sub/\""),
        ("string(base-uri(doc('b.xml')//u))", "string \"http://f.com/\""),
        ("base-uri(doc('b.xml')/r/namespace::xml)", "()"),
        ("base-uri(())", "()"),
        ("doc('a.xml')/r ! string(base-uri()) = string(base-uri(doc('a.xml')))", "boolean true"),
        ("doc('a.xml') ! string(document-uri()) = string(document-uri(doc('a.xml')))", "boolean true"),
        ("base-uri()", "XPDY0002"),
        ("1 ! base-uri()", "XPTY0004"),
        ("document-uri()", "XPDY0002"),
        ("1 ! document-uri()", "XPTY0004"),
    ] {
        assert_eq!(run_with(expression, &setup), expected, "{expression}");
    }
    // A document read from text has neither a base URI nor a document URI here.
    assert_eq!(run_on("<r/>", "base-uri(/)"), "()");
    assert_eq!(run_on("<r/>", "document-uri(/)"), "()");
}

/// XDM 3.1 section 6.5.3: a processing instruction's base URI is its information item's, the URI of the external
/// entity it is written in (xslt30-test resolve-uri-021).
#[test]
fn a_processing_instruction_of_an_external_entity_has_its_base() {
    let (dir, base) = folder(&[
        ("m.xml", r#"<!DOCTYPE r [<!ENTITY e SYSTEM "e.ent"><!ENTITY p SYSTEM "p.ent">]><r><?here d?>&e;&p;<?after d?></r>"#),
        ("e.ent", "<c><?inner d?></c>"),
        ("p.ent", "<?pi d?>"),
    ]);
    let setup = in_folder(&base);
    for (expression, expected) in [
        ("ends-with(base-uri(doc('m.xml')/r/processing-instruction('pi')), '/p.ent')", "boolean true"),
        ("ends-with(base-uri(doc('m.xml')/r/processing-instruction('here')), '/m.xml')", "boolean true"),
        ("ends-with(base-uri(doc('m.xml')/r/processing-instruction('after')), '/m.xml')", "boolean true"),
        ("ends-with(base-uri(doc('m.xml')/r/c), '/e.ent')", "boolean true"),
        ("ends-with(base-uri(doc('m.xml')/r/c/processing-instruction()), '/e.ent')", "boolean true"),
    ] {
        assert_eq!(run_with(expression, &setup), expected, "{expression} in {dir}");
    }
}
