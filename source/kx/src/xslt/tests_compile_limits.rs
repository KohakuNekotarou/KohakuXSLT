//! The limits of a compilation (CompileOptions::limits): its static expressions, its xsl:use-when and the modules it
//! reads are one execution scope.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::test_helpers::{MAIN_URI, module_options};
use super::{CompileOptions, compile};
use crate::tree::parse_document;
use crate::xml::ParseOptions;
use crate::xpath::Limits;

/// A stylesheet with the declarations given.
fn stylesheet(declarations: &str) -> String {
    format!(r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">{declarations}<xsl:template name="xsl:initial-template"><r/></xsl:template></xsl:stylesheet>"#)
}

/// "ok" when the stylesheet with the declarations compiles under options, or the code of the error.
fn compiled(declarations: &str, options: &CompileOptions) -> String {
    let doc = parse_document(stylesheet(declarations).as_bytes(), &ParseOptions::default()).expect("the stylesheet parses");
    compile(&doc, options).map_or_else(|e| e.code, |_| "ok".to_owned())
}

fn limited(limits: Limits) -> CompileOptions {
    CompileOptions { limits, ..CompileOptions::default() }
}

fn milliseconds(time_limit_ms: u32) -> CompileOptions {
    limited(Limits { time_limit_ms, ..Limits::default() })
}

fn bytes(max_bytes: u64) -> CompileOptions {
    limited(Limits { max_bytes, ..Limits::default() })
}

/// An expression that would take days.
const ENDLESS: &str = "count(for $i in 1 to 1000000, $j in 1 to 1000000 return 1[$i = -1])";

/// An expression that makes a string of two million characters.
const LARGE: &str = "string-length(string-join((1 to 100000) ! 'xxxxxxxxxxxxxxxxxxxx'))";

#[test]
fn a_static_expression_stops_at_the_time_limit() {
    let started = Instant::now();
    assert_eq!(compiled(&format!(r#"<xsl:variable name="v" static="yes" select="{ENDLESS}"/>"#), &milliseconds(200)), "KXLM0002");
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[test]
fn many_static_expressions_share_one_deadline() {
    let variable = |i: usize| format!(r#"<xsl:variable name="v{i}" static="yes" select="count((1 to 200000)[. mod 7 = {i}])"/>"#);
    let twenty: String = (0..20).map(variable).collect();
    let started = Instant::now();
    assert_eq!(compiled(&twenty, &CompileOptions::default()), "ok");
    // A quarter of what the twenty take: five times what one takes.
    let quarter = u32::try_from(started.elapsed().as_millis() / 4).expect("it is not that long").max(1);
    assert_eq!(compiled(&variable(0), &milliseconds(quarter)), "ok");
    assert_eq!(compiled(&twenty, &milliseconds(quarter)), "KXLM0002");
}

#[test]
fn a_static_expression_stops_at_the_bytes_limit() {
    let declarations = format!(r#"<xsl:variable name="v" static="yes" select="{LARGE}"/>"#);
    assert_eq!(compiled(&declarations, &bytes(1 << 20)), "KXLM0003");
    assert_eq!(compiled(&declarations, &bytes(64 << 20)), "ok");
    // The count is one for all of them.
    let small = |i: usize| format!(r#"<xsl:variable name="v{i}" static="yes" select="string-length(string-join((1 to 1000) ! 'xxxxxxxxxx'))"/>"#);
    assert_eq!(compiled(&small(0), &bytes(1 << 20)), "ok");
    assert_eq!(compiled(&(0..20).map(small).collect::<String>(), &bytes(1 << 20)), "KXLM0003");
}

#[test]
fn use_when_is_limited() {
    assert_eq!(compiled(&format!(r#"<xsl:variable name="v" select="1" use-when="{ENDLESS} = 0"/>"#), &milliseconds(200)), "KXLM0002");
    assert_eq!(compiled(&format!(r#"<xsl:variable name="v" select="1" use-when="{LARGE} = 0"/>"#), &bytes(1 << 20)), "KXLM0003");
}

#[test]
fn the_modules_read_are_counted() {
    let variables: String = (0..3000).map(|i| format!(r#"<xsl:variable name="variable-{i}" select="{i}"/>"#)).collect();
    let module = format!(r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">{variables}</xsl:stylesheet>"#);
    assert!(module.len() > 100_000);
    let include = r#"<xsl:include href="module.xsl"/>"#;
    let options = |max_bytes: u64| CompileOptions { limits: Limits { max_bytes, ..Limits::default() }, ..module_options(&[("module.xsl", &module)]) };
    assert_eq!(compiled(include, &options(50 << 10)), "KXLM0003");
    assert_eq!(compiled(include, &options(64 << 20)), "ok");
    assert_eq!(compiled(include, &options(0)), "ok");
    // The stylesheet handed over is not what the compilation made.
    assert_eq!(compiled(&variables, &CompileOptions { base_uri: MAIN_URI.to_owned(), ..bytes(50 << 10) }), "ok");
}

#[test]
fn a_cancelled_compilation_stops() {
    let cancel = Arc::new(AtomicBool::new(true));
    assert_eq!(compiled("", &limited(Limits { cancel: Some(cancel), ..Limits::default() })), "KXLM0002");
    assert_eq!(compiled("", &limited(Limits { cancel: Some(Arc::new(AtomicBool::new(false))), ..Limits::default() })), "ok");
}

#[test]
fn the_default_compiles_as_before() {
    let declarations = r#"<xsl:variable name="n" static="yes" select="sum(1 to 100000)"/><xsl:variable name="v" select="1" use-when="$n = 5000050000"/>"#;
    assert_eq!(compiled(declarations, &CompileOptions::default()), "ok");
    let limits = CompileOptions::default().limits;
    assert_eq!((limits.time_limit_ms, limits.max_bytes, limits.cancel.is_none()), (0, 0, true));
}

#[test]
fn forwards_compatibility_sets_no_limit_aside() {
    // An unknown XSLT element's use-when may fail unseen where forwards compatible behavior holds (section 3.10):
    // an error of the expression, not the compilation's limits.
    let unknown = |use_when: &str, options: &CompileOptions| {
        let text = format!(r#"<xsl:stylesheet version="4.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"><xsl:frobnicate use-when="{use_when}"/><xsl:template name="xsl:initial-template"><r/></xsl:template></xsl:stylesheet>"#);
        let doc = parse_document(text.as_bytes(), &ParseOptions::default()).expect("the stylesheet parses");
        compile(&doc, options).map_or_else(|e| e.code, |_| "ok".to_owned())
    };
    assert_eq!(unknown("1 div 0", &CompileOptions::default()), "ok");
    assert_eq!(unknown(LARGE, &CompileOptions::default()), "ok");
    assert_eq!(unknown(LARGE, &bytes(1 << 20)), "KXLM0003");
}
