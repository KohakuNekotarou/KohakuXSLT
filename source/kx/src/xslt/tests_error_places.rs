//! Where an error is: the stylesheet module and the line of the instruction or declaration it came from, the
//! innermost one.

use super::test_helpers::{MAIN_URI, describe, module_options};
use super::{Transformer, compile};
use crate::core::error::XPathError;
use crate::tree::parse_document;
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;

const HEAD: &str = r##"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:err="http://www.w3.org/2005/xqt-errors" xmlns:f="urn:f" exclude-result-prefixes="#all">"##;
const START: &str = r#"<xsl:template name="xsl:initial-template">"#;
const INCLUDED: &str = "http://example.com/m/inc.xsl";

/// What the stylesheet gives - HEAD its first line, lines from its second on - with modules beside it: the result
/// as the other tests describe it, or the error.
fn run(lines: &str, modules: &[(&str, &str)]) -> Result<String, XPathError> {
    let text = format!("{HEAD}\n{lines}\n</xsl:stylesheet>");
    let options = ParseOptions { base_uri: MAIN_URI.to_owned(), element_lines: true, ..ParseOptions::default() };
    let doc = parse_document(text.as_bytes(), &options).expect("the stylesheet parses");
    let transformer = Transformer::new(compile(&doc, &module_options(modules))?);
    let mut dc = DynamicContext::default();
    let results = transformer.run(&mut dc)?;
    Ok(describe(&results))
}

/// The error's code, module and line.
fn place(lines: &str, modules: &[(&str, &str)]) -> (String, String, u32) {
    let e = run(lines, modules).expect_err("it is an error");
    let (module, line) = e.source.as_deref().map(|s| (s.module.to_string(), s.line)).unwrap_or_default();
    (e.code, module, line)
}

fn at(code: &str, module: &str, line: u32) -> (String, String, u32) {
    (code.to_owned(), module.to_owned(), line)
}

fn module(lines: &str) -> String {
    format!("<xsl:stylesheet version=\"3.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\">\n{lines}\n</xsl:stylesheet>")
}

#[test]
fn a_static_error_names_its_element() {
    // An element that is no instruction, in the fourth line.
    assert_eq!(place(&format!("{START}\n<r>\n<xsl:bogus/>\n</r>\n</xsl:template>"), &[]), at("XTSE0010", MAIN_URI, 4));
    // A required attribute that is not there.
    assert_eq!(place(&format!("{START}\n<xsl:for-each>\n<a/>\n</xsl:for-each>\n</xsl:template>"), &[]), at("XTSE0010", MAIN_URI, 3));
    // An expression that is wrong: the element's line, and its place in the expression besides.
    let e = run(&format!("{START}\n<r>\n<xsl:value-of select=\"1 +\"/>\n</r>\n</xsl:template>"), &[]).expect_err("it is an error");
    assert_eq!((e.code.as_str(), e.source.as_deref().map(|s| s.line), e.line), ("XPST0003", Some(4), 1));
    // Declarations.
    assert_eq!(place(&format!("{START}<r/></xsl:template>\n\n<xsl:template/>"), &[]), at("XTSE0500", MAIN_URI, 4));
    assert_eq!(place(&format!("{START}<r/></xsl:template>\n<xsl:variable name=\"v\" select=\"1 +\"/>"), &[]), at("XPST0003", MAIN_URI, 3));
    assert_eq!(place(&format!("{START}<r/></xsl:template>\n<xsl:key name=\"k\" match=\"a\"/>"), &[]), at("XTSE1205", MAIN_URI, 3));
}

#[test]
fn an_error_in_another_module_names_that_module() {
    let broken = module("<xsl:template name=\"t\">\n<xsl:bogus/>\n</xsl:template>");
    let main = format!("<xsl:include href=\"inc.xsl\"/>\n{START}<r/></xsl:template>");
    assert_eq!(place(&main, &[("inc.xsl", &broken)]), at("XTSE0010", INCLUDED, 3));
    let failing = module("<xsl:template name=\"t\">\n<xsl:sequence select=\"1 div 0\"/>\n</xsl:template>");
    let main = format!("<xsl:include href=\"inc.xsl\"/>\n{START}\n<xsl:call-template name=\"t\"/>\n</xsl:template>");
    assert_eq!(place(&main, &[("inc.xsl", &failing)]), at("FOAR0001", INCLUDED, 3));
    // A module that is not there: the line of the xsl:include.
    assert_eq!(place(&format!("{START}<r/></xsl:template>\n<xsl:include href=\"none.xsl\"/>"), &[]), at("XTSE0165", MAIN_URI, 3));
}

#[test]
fn a_dynamic_error_names_its_instruction() {
    assert_eq!(place(&format!("{START}\n<r>\n<xsl:value-of select=\"1 div 0\"/>\n</r>\n</xsl:template>"), &[]), at("FOAR0001", MAIN_URI, 4));
    // An attribute value template of a literal result element.
    assert_eq!(place(&format!("{START}\n<r>\n<a x=\"{{1 div 0}}\"/>\n</r>\n</xsl:template>"), &[]), at("FOAR0001", MAIN_URI, 4));
    // A value that is not of the type the variable declares.
    let typed = format!("{START}\n<xsl:variable name=\"v\" as=\"xs:integer\" select=\"'a'\"/>\n<r><xsl:value-of select=\"$v\"/></r>\n</xsl:template>");
    assert_eq!(place(&typed, &[]), at("XTTE0570", MAIN_URI, 3));
    // An error the instruction itself raises.
    let message = format!("{START}\n<r>\n<xsl:message terminate=\"yes\">stop</xsl:message>\n</r>\n</xsl:template>");
    assert_eq!(place(&message, &[]), at("XTMM9000", MAIN_URI, 4));
}

#[test]
fn the_innermost_place_wins() {
    // A global variable: where it is declared, not where it is named.
    let global = format!("<xsl:variable name=\"g\" select=\"1 div 0\"/>\n{START}\n<r><xsl:value-of select=\"$g\"/></r>\n</xsl:template>");
    assert_eq!(place(&global, &[]), at("FOAR0001", MAIN_URI, 2));
    // A function's body, not the call.
    let function = format!("<xsl:function name=\"f:f\">\n<xsl:param name=\"p\"/>\n<xsl:sequence select=\"$p div 0\"/>\n</xsl:function>\n{START}\n<r><xsl:value-of select=\"f:f(1)\"/></r>\n</xsl:template>");
    assert_eq!(place(&function, &[]), at("FOAR0001", MAIN_URI, 4));
    // A called template's body, not the xsl:call-template.
    let called = format!("<xsl:template name=\"t\">\n<xsl:sequence select=\"1 div 0\"/>\n</xsl:template>\n{START}\n<xsl:call-template name=\"t\"/>\n</xsl:template>");
    assert_eq!(place(&called, &[]), at("FOAR0001", MAIN_URI, 3));
    // Beside an xsl:on-empty, where each instruction is evaluated apart.
    let beside = format!("{START}\n<r>\n<xsl:sequence select=\"1 div 0\"/>\n<xsl:on-empty select=\"'e'\"/>\n</r>\n</xsl:template>");
    assert_eq!(place(&beside, &[]), at("FOAR0001", MAIN_URI, 4));
}

#[test]
fn a_catch_is_told_the_line() {
    let caught = format!("{START}\n<xsl:try>\n<xsl:sequence select=\"1 div 0\"/>\n<xsl:catch>\n<xsl:sequence select=\"$err:line-number, $err:module\"/>\n</xsl:catch>\n</xsl:try>\n</xsl:template>");
    assert_eq!(run(&caught, &[]).expect("it runs"), format!("4 {MAIN_URI}"));
}

#[test]
fn a_body_of_nothing_evaluated_stays_empty() {
    // A variable nothing refers to leaves nothing in the content: xsl:on-empty's select is still alone.
    let unused = format!("{START}\n<r>\n<xsl:on-empty select=\"'e'\">\n<xsl:variable name=\"u\" select=\"2\"/>\n</xsl:on-empty>\n</r>\n</xsl:template>");
    assert_eq!(run(&unused, &[]).expect("it runs"), "<r>e</r>");
}

#[test]
fn an_error_in_text_names_the_element_the_text_is_in() {
    // A text value template in the fifth line, after an element in the fourth: the element that holds the text
    // begins in the third.
    let failing = format!("{START}\n<r xsl:expand-text=\"yes\">\n<a/>\n{{1 div 0}}\n</r>\n</xsl:template>");
    assert_eq!(place(&failing, &[]), at("FOAR0001", MAIN_URI, 3));
    let wrong = format!("{START}\n<r xsl:expand-text=\"yes\">\n<a/>\n{{1 +}}\n</r>\n</xsl:template>");
    assert_eq!(place(&wrong, &[]), at("XPST0003", MAIN_URI, 3));
}
