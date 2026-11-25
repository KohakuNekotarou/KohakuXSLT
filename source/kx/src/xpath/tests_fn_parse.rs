//! fn:parse-xml, fn:parse-xml-fragment (F&O 3.1 sections 14.7.1, 14.7.2), fn:collection, fn:uri-collection
//! (14.6.3, 14.6.4) and the environment variables (14.6.8, 14.6.9) - M2f Task 4.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::context::Limits;
use super::resources::Resources;
use super::test_helpers::{EvalSetup, run_with};
use crate::host::write_file;
use crate::tree::{NodeRef, parse_document};
use crate::xdm::item::{Atomic, Item};
use crate::xml::ParseOptions;

fn based() -> EvalSetup {
    EvalSetup { base_uri: "http://example.com/q.xq".into(), ..EvalSetup::default() }
}

fn check(setup: &EvalSetup, cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run_with(expression, setup), *expected, "{expression}");
    }
}

#[test]
fn parse_xml() {
    check(&based(), &[
        ("parse-xml('<alpha>abcd</alpha>')/alpha", "element alpha"),
        ("parse-xml('<a/>') instance of document-node(element(*))", "boolean true"),
        ("parse-xml(\"<?xml version='1.0' encoding='iso-8859-1'?><a>\u{E9}</a>\")/a = '\u{E9}'", "boolean true"),
        ("parse-xml('<a>')", "FODC0006"),
        ("parse-xml('text')", "FODC0006"),
        ("parse-xml('<a/><b/>')", "FODC0006"),
        ("parse-xml('<p:a/>')", "FODC0006"),
        ("parse-xml('')", "FODC0006"),
        ("document-uri(parse-xml('<a/>'))", "()"),
        ("string(base-uri(parse-xml('<a/>')))", "string \"http://example.com/q.xq\""),
        ("string(base-uri(parse-xml('<a/>')/a))", "string \"http://example.com/q.xq\""),
        ("parse-xml(())", "()"),
        ("string(parse-xml('<!DOCTYPE a [<!ENTITY e \"x\">]><a>&amp;&e;</a>'))", "string \"&x\""),
    ]);
    check(&EvalSetup::default(), &[("base-uri(parse-xml('<a/>'))", "()")]);
}

#[test]
fn parse_xml_reads_its_dtd_as_documents_are_read() {
    let dir = std::env::temp_dir().join(format!("kx-parse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    write_file(&format!("{dir}\\a.dtd"), br#"<!ENTITY e "from the DTD">"#).unwrap();
    let setup = EvalSetup { base_uri: format!("file:///{}/q.xq", dir.replace('\\', "/")), ..EvalSetup::default() };
    check(&setup, &[("string(parse-xml('<!DOCTYPE a SYSTEM \"a.dtd\"><a>&e;</a>'))", "string \"from the DTD\"")]);
    let nothing = EvalSetup { resources: Some(Arc::new(Resources::none())), ..setup };
    check(&nothing, &[("parse-xml('<!DOCTYPE a SYSTEM \"a.dtd\"><a>&e;</a>')", "FODC0006")]);
}

#[test]
fn parse_xml_fragment() {
    check(&based(), &[
        ("parse-xml-fragment('<alpha>abcd</alpha><beta>abcd</beta>')/*", "element alpha, element beta"),
        ("parse-xml-fragment('He was <i>so</i> kind') ! count(node())", "integer 3"),
        ("parse-xml-fragment('He was <i>so</i> kind')/node()[1]", "text \"He was \""),
        ("count(parse-xml-fragment('')/node())", "integer 0"),
        ("parse-xml-fragment(' ')/node()", "text \" \""),
        ("parse-xml-fragment(\"<?xml version='1.0' encoding='utf-8'?><a/>\")/*", "element a"),
        ("parse-xml-fragment(\"<?xml encoding='utf-8' ?><a/>\")/node()", "element a"),
        ("parse-xml-fragment(\"<?xml version='1.0'?><a/>\")", "FODC0006"),
        ("parse-xml-fragment(\"<?xml version='1.0' encoding='utf-8' standalone='yes'?><a/>\")", "FODC0006"),
        ("parse-xml-fragment(\"<?xml encoding='u t f'?><a/>\")", "FODC0006"),
        ("parse-xml-fragment(\"<?xml encoding='utf-8'\")", "FODC0006"),
        ("count(parse-xml-fragment(\"<?xml-stylesheet href='x'?><a/>\")/node())", "integer 2"),
        ("parse-xml-fragment('<!DOCTYPE a><a/>')", "FODC0006"),
        ("parse-xml-fragment('&nbsp;')", "FODC0006"),
        ("string(parse-xml-fragment('&lt;&amp;&#65;'))", "string \"<&A\""),
        ("parse-xml-fragment('</w><w>')", "FODC0006"),
        ("parse-xml-fragment('</kxfragment><kxfragment>')", "FODC0006"),
        ("parse-xml-fragment('</kxfragment>')", "FODC0006"),
        ("parse-xml-fragment('<a>')", "FODC0006"),
        ("parse-xml-fragment(\"<a xmlns:p='u'><p:b/></a>\")//*:b ! namespace-uri()", "anyURI \"u\""),
        ("parse-xml-fragment('<p:b/>')", "FODC0006"),
        ("count(parse-xml-fragment('<a/>')/a/namespace::*)", "integer 1"),
        ("parse-xml-fragment('<a/>')/a/..", "document"),
        ("parse-xml-fragment('<a/>') instance of document-node()", "boolean true"),
        ("document-uri(parse-xml-fragment('<a/>'))", "()"),
        ("string(base-uri(parse-xml-fragment('<a/>')))", "string \"http://example.com/q.xq\""),
        ("parse-xml-fragment(())", "()"),
    ]);
}

#[test]
fn parse_xml_review_focus() {
    let started = Instant::now();
    check(&based(), &[
        ("count(parse-xml(string-join((1 to 100000) ! '<a>') || string-join((1 to 100000) ! '</a>'))//*)", "integer 100000"),
        ("count(parse-xml-fragment(string-join((1 to 100000) ! '<a/>'))/a)", "integer 100000"),
        ("count(parse-xml-fragment(string-join((1 to 100000) ! '<a>') || string-join((1 to 100000) ! '</a>'))//a)", "integer 100000"),
    ]);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

#[test]
fn collections_and_environment() {
    let a = parse_document(b"<a/>", &ParseOptions::default()).unwrap();
    let b = parse_document(b"<b/>", &ParseOptions::default()).unwrap();
    let mut collections = HashMap::new();
    collections.insert("urn:c".to_owned(), vec![Item::Node(NodeRef::root(&a)), Item::Node(NodeRef::root(&b))]);
    collections.insert(String::new(), vec![Item::Atomic(Atomic::string("x"))]);
    collections.insert("http://x/rel".to_owned(), Vec::new());
    let mut uri_collections = HashMap::new();
    uri_collections.insert("urn:c".to_owned(), vec!["urn:c/1".to_owned(), "urn:c/2".to_owned()]);
    let environment = vec![("QTTEST".to_owned(), "42".to_owned()), ("QTTEST2".to_owned(), "x".to_owned())];
    let resources = Arc::new(Resources { collections, uri_collections, environment, ..Resources::none() });
    let setup = EvalSetup { base_uri: "http://x/q.xq".into(), resources: Some(resources.clone()), ..EvalSetup::default() };
    check(&setup, &[
        ("count(collection('urn:c'))", "integer 2"),
        ("collection('urn:c')/*", "element a, element b"),
        ("collection('urn:c')[1] is collection('urn:c')[1]", "boolean true"),
        ("collection()", "string \"x\""),
        ("collection(())", "string \"x\""),
        ("collection('rel')", "()"),
        ("collection('urn:none')", "FODC0002"),
        ("collection('%gg')", "FODC0004"),
        ("uri-collection('urn:c')", "anyURI \"urn:c/1\", anyURI \"urn:c/2\""),
        ("uri-collection()", "FODC0002"),
        ("uri-collection(())", "FODC0002"),
        ("uri-collection('urn:none')", "FODC0002"),
        ("uri-collection(':/')", "FODC0004"),
        ("environment-variable('QTTEST')", "string \"42\""),
        ("environment-variable('qttest')", "()"),
        ("environment-variable('NONE')", "()"),
        ("available-environment-variables()", "string \"QTTEST\", string \"QTTEST2\""),
        ("environment-variable(1)", "XPTY0004"),
        ("environment-variable(())", "XPTY0004"),
    ]);
    let no_base = EvalSetup { resources: Some(resources.clone()), ..EvalSetup::default() };
    check(&no_base, &[("collection('rel')", "FODC0002")]);
    let short = EvalSetup { limits: Limits { max_sequence_length: 1, ..Limits::default() }, ..setup };
    check(&short, &[("count(collection('urn:c'))", "KXLM0001"), ("count(uri-collection('urn:c'))", "KXLM0001")]);
    // By default: no collection, no environment variable.
    check(&EvalSetup::default(), &[
        ("available-environment-variables()", "()"),
        ("environment-variable('PATH')", "()"),
        ("collection()", "FODC0002"),
        ("uri-collection()", "FODC0002"),
    ]);
}
