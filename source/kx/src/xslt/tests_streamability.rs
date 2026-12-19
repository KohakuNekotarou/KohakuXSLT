//! The streamability check (XSLT 3.0 section 19): a construct declared streamable that is not guaranteed streamable
//! is XTSE3430, unless the host's compile options allow running it without streaming.

use crate::tree::parse_document;
use crate::xml::ParseOptions;

use super::test_helpers::{XSL, run_options, run_xsl};
use super::{CompileOptions, compile};

const SOURCE: &str = "<doc><item/><item/><item/></doc>";

/// A stylesheet whose unnamed mode is streamable, with a template for doc whose body is body.
fn streamable(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:mode streamable='yes'/><xsl:template match='doc'>{body}</xsl:template></xsl:stylesheet>")
}

#[test]
fn a_single_downward_pass_is_accepted() {
    assert_eq!(run_xsl(&streamable("<xsl:value-of select='count(item)'/>"), Some(SOURCE)), "3");
}

#[test]
fn descendants_reached_through_double_slash_are_accepted() {
    assert_eq!(run_xsl(&streamable("<xsl:value-of select='count(.//item)'/>"), Some(SOURCE)), "3");
}

#[test]
fn two_downward_passes_are_xtse3430() {
    assert_eq!(run_xsl(&streamable("<xsl:value-of select='count(item) + count(item)'/>"), Some(SOURCE)), "XTSE3430");
}

#[test]
fn a_streamable_function_that_reads_its_argument_twice_is_xtse3430() {
    let xsl = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='f'><xsl:function name='f:twice' streamability='absorbing'><xsl:param name='n' as='node()'/><xsl:sequence select='count($n/*) + count($n/*)'/></xsl:function><xsl:template name='xsl:initial-template'><xsl:sequence select='1'/></xsl:template></xsl:stylesheet>"
    );
    assert_eq!(run_xsl(&xsl, None), "XTSE3430");
}

#[test]
fn the_host_can_run_an_unstreamable_construct_without_streaming() {
    let options = CompileOptions { allow_unstreamable: true, ..CompileOptions::default() };
    assert_eq!(run_options(&streamable("<xsl:value-of select='count(item) + count(item)'/>"), Some(SOURCE), &options, |_| {}), "6");
}

#[test]
fn the_message_says_why_and_names_the_switch() {
    let xsl = streamable("<xsl:value-of select='count(item) + count(item)'/>");
    let doc = parse_document(xsl.as_bytes(), &ParseOptions { element_lines: true, ..ParseOptions::default() }).expect("the stylesheet parses");
    let Err(e) = compile(&doc, &CompileOptions::default()) else { panic!("the stylesheet compiles") };
    assert_eq!(e.code, "XTSE3430");
    let text = format!("{e:?}");
    assert!(text.contains("not guaranteed streamable"), "{text}");
    assert!(text.contains("allow_unstreamable"), "{text}");
}
