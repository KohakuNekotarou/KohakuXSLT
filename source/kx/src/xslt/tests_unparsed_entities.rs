//! fn:unparsed-entity-uri and fn:unparsed-entity-public-id (XSLT 3.0 sections 20.4.2, 20.4.3), and the copies of a
//! document node that keep its unparsed entities (sections 11.9.1, 11.9.2).

use super::test_helpers::{XSL, run_xsl, run_xsl_configured};
use crate::tree::{NodeRef, parse_document};
use crate::xdm::item::Item;
use crate::xml::ParseOptions;

const BASE: &str = "http://example.com/docs/a/source.xml";

const SOURCE: &str = "<!DOCTYPE doc [<!NOTATION gif SYSTEM 'viewer'><!ENTITY pic SYSTEM '../img/pic.gif' NDATA gif><!ENTITY pub PUBLIC '-//X//pub' 'pub.gif' NDATA gif><!ENTITY pic SYSTEM 'second.gif' NDATA gif><!ENTITY text 'not unparsed'>]><doc><a/></doc>";

/// A stylesheet whose rule for the document node holds body in an out element, after decls.
fn sheet(decls: &str, body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' exclude-result-prefixes='#all'>{decls}<xsl:template match='/'><out>{body}</out></xsl:template></xsl:stylesheet>")
}

/// The out element's content (or the error's code) for body, the source SOURCE read from base ("" for no base URI).
fn run_at(base: &str, decls: &str, body: &str) -> String {
    let doc = parse_document(SOURCE.as_bytes(), &ParseOptions { base_uri: base.to_owned(), ..ParseOptions::default() }).expect("the source parses");
    let out = run_xsl_configured(&sheet(decls, body), None, move |t| t.global_context_item = Some(Item::Node(NodeRef::root(&doc))));
    if out == "<out/>" {
        return String::new();
    }
    out.strip_prefix("<out>").and_then(|o| o.strip_suffix("</out>")).map_or(out.clone(), str::to_owned)
}

fn run(decls: &str, body: &str) -> String {
    run_at(BASE, decls, body)
}

fn value(expression: &str) -> String {
    run("", &format!("<xsl:value-of select=\"{expression}\"/>"))
}

#[test]
fn the_uri_of_an_unparsed_entity() {
    // Section 20.4.2: the system identifier, absolute; zero-length for a name that names none.
    assert_eq!(value("unparsed-entity-uri('pic')"), "http://example.com/docs/img/pic.gif");
    assert_eq!(value("unparsed-entity-uri('pub')"), "http://example.com/docs/a/pub.gif");
    assert_eq!(value("concat('[', unparsed-entity-uri('none'), ']')"), "[]");
    // An entity that is parsed is not one.
    assert_eq!(value("concat('[', unparsed-entity-uri('text'), ']')"), "[]");
    assert_eq!(value("unparsed-entity-uri('pic') instance of xs:anyURI, unparsed-entity-uri('none') instance of xs:anyURI"), "true true");
    // Without a base URI: the system identifier as written.
    assert_eq!(run_at("", "", "<xsl:value-of select=\"unparsed-entity-uri('pic')\"/>"), "../img/pic.gif");
    // The context item may be any node of the document; the second argument, a node of another.
    assert_eq!(run("", "<xsl:for-each select='doc/a'><xsl:value-of select=\"unparsed-entity-uri('pic')\"/></xsl:for-each>"), "http://example.com/docs/img/pic.gif");
    assert_eq!(run("", "<xsl:variable name='d' select='/'/><xsl:for-each select='1'><xsl:value-of select=\"unparsed-entity-uri('pic', $d/doc/a)\"/></xsl:for-each>"), "http://example.com/docs/img/pic.gif");
    assert_eq!(value("function-available('unparsed-entity-uri', 1), function-available('unparsed-entity-public-id', 2)"), "true true");
}

#[test]
fn the_public_identifier_of_an_unparsed_entity() {
    // Section 20.4.3: zero-length for an entity without one, and for a name that names none.
    assert_eq!(value("unparsed-entity-public-id('pub')"), "-//X//pub");
    assert_eq!(value("concat('[', unparsed-entity-public-id('pic'), ']', unparsed-entity-public-id('none'), ']')"), "[]]");
    assert_eq!(value("unparsed-entity-public-id('pub', doc/a)"), "-//X//pub");
    assert_eq!(value("unparsed-entity-public-id('pub') instance of xs:string"), "true");
}

#[test]
fn the_errors_of_the_node() {
    // A tree whose root is no document node: XTDE1370, XTDE1380.
    let parentless = "<xsl:variable name='e' as='element()'><e><f/></e></xsl:variable>";
    assert_eq!(run("", &format!("{parentless}<xsl:value-of select=\"unparsed-entity-uri('pic', $e/f)\"/>")), "XTDE1370");
    assert_eq!(run("", &format!("{parentless}<xsl:value-of select=\"unparsed-entity-public-id('pic', $e)\"/>")), "XTDE1380");
    assert_eq!(run("", &format!("{parentless}<xsl:for-each select='$e'><xsl:value-of select=\"unparsed-entity-uri('pic')\"/></xsl:for-each>")), "XTDE1370");
    // The context item: absent XPDY0002, no node XPTY0004.
    let f = "<xsl:function name='f:uri'><xsl:sequence select=\"unparsed-entity-uri('pic')\"/></xsl:function><xsl:function name='f:id'><xsl:sequence select=\"unparsed-entity-public-id('pic')\"/></xsl:function>";
    assert_eq!(run(f, "<xsl:value-of select='f:uri()'/>"), "XPDY0002");
    assert_eq!(run(f, "<xsl:value-of select='f:id()'/>"), "XPDY0002");
    assert_eq!(run("", "<xsl:for-each select='1'><xsl:value-of select=\"unparsed-entity-uri('pic')\"/></xsl:for-each>"), "XPTY0004");
    assert_eq!(run("", "<xsl:for-each select='1'><xsl:value-of select=\"unparsed-entity-public-id('pic')\"/></xsl:for-each>"), "XPTY0004");
}

#[test]
fn a_copy_of_the_document_node_keeps_them() {
    // Sections 11.9.1, 11.9.2: xsl:copy and xsl:copy-of of a document node copy its unparsed-entities property;
    // fn:copy-of and fn:snapshot copy as xsl:copy-of does.
    let asked = "<xsl:value-of select=\"unparsed-entity-uri('pic', $p), unparsed-entity-public-id('pub', $p)\"/>";
    let kept = "http://example.com/docs/img/pic.gif -//X//pub";
    assert_eq!(run("", &format!("<xsl:variable name='p' as='document-node()'><xsl:copy-of select='.'/></xsl:variable>{asked}")), kept);
    assert_eq!(run("", &format!("<xsl:variable name='p' as='document-node()'><xsl:copy/></xsl:variable>{asked}")), kept);
    assert_eq!(run("", &format!("<xsl:variable name='p' select='copy-of(.)'/>{asked}")), kept);
    assert_eq!(run("", &format!("<xsl:variable name='p' select='snapshot(.)'/>{asked}")), kept);
    // The snapshot of a node below: its root is a copy of the document node.
    assert_eq!(run("", &format!("<xsl:variable name='p' select='snapshot(doc/a)'/>{asked}")), kept);
    // A copy of the copy.
    assert_eq!(run("", &format!("<xsl:variable name='p' select='copy-of(copy-of(.))'/>{asked}")), kept);
}

#[test]
fn a_stripped_source_keeps_them() {
    // Section 4.4.2: stripping whitespace text nodes changes nothing else of the document.
    let source = SOURCE.replace("<doc><a/></doc>", "<doc> <a/> </doc>");
    let doc = parse_document(source.as_bytes(), &ParseOptions { base_uri: BASE.to_owned(), ..ParseOptions::default() }).expect("the source parses");
    let xsl = sheet("<xsl:strip-space elements='*'/>", "<xsl:value-of select=\"count(doc/node()), unparsed-entity-uri('pic'), unparsed-entity-public-id('pub', doc/a)\"/>");
    let out = run_xsl_configured(&xsl, None, move |t| t.global_context_item = Some(Item::Node(NodeRef::root(&doc))));
    assert_eq!(out, "<out>1 http://example.com/docs/img/pic.gif -//X//pub</out>");
}

#[test]
fn a_new_document_node_has_none() {
    // Sections 9.4, 11.5: the unparsed-entities property of a document node a variable or xsl:document makes is
    // empty - also when its content is a copy of a document's.
    let asked = "<xsl:value-of select=\"concat('[', unparsed-entity-uri('pic', $p), ']')\"/>";
    assert_eq!(run("", &format!("<xsl:variable name='p'><xsl:copy-of select='.'/></xsl:variable>{asked}")), "[]");
    assert_eq!(run("", &format!("<xsl:variable name='p' as='document-node()'><xsl:document><xsl:copy-of select='.'/></xsl:document></xsl:variable>{asked}")), "[]");
    // A document fn:parse-xml reads has its own.
    let parsed = "parse-xml('&lt;!DOCTYPE d [&lt;!NOTATION n SYSTEM &quot;n&quot;>&lt;!ENTITY e SYSTEM &quot;http://example.com/e.png&quot; NDATA n>]>&lt;d/>')";
    assert_eq!(value(&format!("unparsed-entity-uri('e', {parsed})")), "http://example.com/e.png");
}

#[test]
fn a_stylesheet_without_a_source() {
    assert_eq!(run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'><xsl:value-of select=\"unparsed-entity-uri('pic')\"/></xsl:template></xsl:stylesheet>"), None), "XPDY0002");
}
