//! Embedded stylesheet modules (XSLT 3.0 sections 3.11.1 and 3.12): a module that the fragment identifier of an
//! xsl:include or xsl:import names inside another document. The modules are prepared documents
//! (test_helpers::module_options), the main one at MAIN_URI.

use super::test_helpers::{XSL, run_modules};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>{body}</xsl:stylesheet>")
}

/// A main stylesheet that includes or imports (kind) href and calls the template t.
fn calling(kind: &str, href: &str) -> String {
    sheet(&format!("<xsl:{kind} href='{href}'/><xsl:template name='xsl:initial-template'><xsl:call-template name='t'/></xsl:template>"))
}

/// A stylesheet element with the attributes given whose template t makes body.
fn module(attributes: &str, body: &str) -> String {
    format!("<xsl:stylesheet {attributes} version='3.0' xmlns:xsl='{XSL}'><xsl:template name='t'>{body}</xsl:template></xsl:stylesheet>")
}

fn called(kind: &str, href: &str, container: &str) -> String {
    run_modules(&calling(kind, href), &[("doc.xml", container)], None, false)
}

#[test]
fn a_fragment_identifier_names_an_embedded_module() {
    // An attribute that the document type declaration makes an ID.
    let declared = format!("<!DOCTYPE doc [<!ATTLIST xsl:stylesheet id ID #REQUIRED>]><doc><a/>{}</doc>", module("id='s1'", "dtd"));
    assert_eq!(called("include", "doc.xml#s1", &declared), "dtd");
    // xml:id; one document may hold several modules.
    let two = format!("<doc>{}<b>{}</b></doc>", module("xml:id='s1'", "one"), module("xml:id='s2'", "two"));
    assert_eq!(called("include", "doc.xml#s1", &two), "one");
    assert_eq!(called("import", "doc.xml#s2", &two), "two");
    // The fragment identifier is percent-decoded.
    assert_eq!(called("include", "doc.xml#%73%31", &two), "one");
    // The outermost element may be named by its ID too, and an empty fragment identifier names the document.
    assert_eq!(called("include", "doc.xml#top", &module("xml:id='top'", "top")), "top");
    assert_eq!(called("include", "doc.xml#", &module("", "whole")), "whole");
    // A simplified stylesheet module (section 3.8) embedded: a template rule for the document node.
    let simple = format!("<doc><out xml:id='s1' xsl:version='3.0' xmlns:xsl='{XSL}'>simple</out></doc>");
    assert_eq!(run_modules(&sheet("<xsl:include href='doc.xml#s1'/>"), &[("doc.xml", &simple)], Some("<x/>"), false), "<out xml:id=\"s1\">simple</out>");
}

#[test]
fn what_names_no_module_is_an_error() {
    let two = format!("<doc>{}{}<a xml:id='a'/></doc>", module("xml:id='s1'", "one"), module("id='plain'", "plain"));
    // No element has the ID; an id attribute that is no ID; an element that is no stylesheet module.
    assert_eq!(called("include", "doc.xml#nope", &two), "XTSE0165");
    assert_eq!(called("include", "doc.xml#plain", &two), "XTSE0165");
    assert_eq!(called("import", "doc.xml#a", &two), "XTSE0165");
    // Only an ID is taken for a fragment identifier, no XPointer scheme.
    assert_eq!(called("include", "doc.xml#xpointer(id(%22s1%22))", &two), "XTSE0165");
    assert_eq!(called("include", "doc.xml#element(/1/1)", &two), "XTSE0165");
    assert_eq!(called("include", "doc.xml#%", &two), "XTSE0165");
    assert_eq!(called("include", "doc.xml#%+73%31", &two), "XTSE0165");
    // The document cannot be read.
    assert_eq!(called("include", "other.xml#s1", &two), "XTSE0165");
    // Two elements with one ID (xml:id is not checked): the first.
    let twice = format!("<doc>{}{}</doc>", module("xml:id='s1'", "first"), module("xml:id='s1'", "second"));
    assert_eq!(called("include", "doc.xml#s1", &twice), "first");
}

#[test]
fn an_embedded_module_includes_and_imports() {
    // A module of the same document, by a fragment identifier alone.
    let same = format!("<doc><xsl:stylesheet xml:id='s1' version='3.0' xmlns:xsl='{XSL}'><xsl:import href='#s2'/></xsl:stylesheet>{}</doc>", module("xml:id='s2'", "two"));
    assert_eq!(called("include", "doc.xml#s1", &same), "two");
    // A module that includes itself, or imports itself through another: XTSE0180, XTSE0210.
    let itself = format!("<doc><xsl:stylesheet xml:id='s1' version='3.0' xmlns:xsl='{XSL}'><xsl:include href='#s1'/></xsl:stylesheet></doc>");
    assert_eq!(called("include", "doc.xml#s1", &itself), "XTSE0180");
    let around = format!(
        "<doc><xsl:stylesheet xml:id='s1' version='3.0' xmlns:xsl='{XSL}'><xsl:import href='#s2'/></xsl:stylesheet><xsl:stylesheet xml:id='s2' version='3.0' xmlns:xsl='{XSL}'><xsl:import href='doc.xml#s1'/></xsl:stylesheet></doc>"
    );
    assert_eq!(called("include", "doc.xml#s1", &around), "XTSE0210");
    // The main module's own document, when it can be read.
    let main = sheet(&format!("<xsl:include href='#s1'/><xsl:template name='xsl:initial-template'><xsl:call-template name='t'/></xsl:template><d:data xmlns:d='urn:d'>{}</d:data>", module("xml:id='s1'", "inside")));
    assert_eq!(run_modules(&main, &[("main.xsl", &main)], None, false), "inside");
}

#[test]
fn the_containing_document_gives_namespaces_and_base_uri_and_nothing_else() {
    // The namespaces in scope are the module's, where ever they are declared.
    let outside = "<doc xmlns:xsl='http://www.w3.org/1999/XSL/Transform' xmlns:p='urn:p'><head><xsl:stylesheet xml:id='s1' version='3.0'><xsl:template name='t'><p:e/></xsl:template></xsl:stylesheet></head></doc>";
    assert_eq!(called("include", "doc.xml#s1", outside), "<p:e xmlns:p=\"urn:p\"/>");
    // The base URI is the element's: the document's, with the xml:base attributes of the element and its ancestors.
    assert_eq!(called("include", "doc.xml#s1", &format!("<doc>{}</doc>", module("xml:id='s1'", "<xsl:value-of select='static-base-uri()'/>"))), "http://example.com/m/doc.xml");
    let deep = module("", "deep");
    let on_ancestor = format!("<doc xml:base='sub/'><xsl:stylesheet xml:id='s1' version='3.0' xmlns:xsl='{XSL}'><xsl:include href='b.xsl'/></xsl:stylesheet></doc>");
    assert_eq!(run_modules(&calling("include", "doc.xml#s1"), &[("doc.xml", &on_ancestor), ("sub/b.xsl", &deep)], None, false), "deep");
    let on_itself = format!("<doc xml:base='nowhere/'><xsl:stylesheet xml:id='s1' xml:base='http://example.com/m/sub/' version='3.0' xmlns:xsl='{XSL}'><xsl:include href='b.xsl'/></xsl:stylesheet></doc>");
    assert_eq!(run_modules(&calling("include", "doc.xml#s1"), &[("doc.xml", &on_itself), ("sub/b.xsl", &deep)], None, false), "deep");
    // The standard attributes on the elements around the module do nothing (section 3.12: the module's outermost
    // element is the stylesheet element).
    let around = format!(
        "<doc xmlns:xsl='{XSL}' xsl:version='1.0' xsl:use-when='false()' xsl:expand-text='yes' xsl:xpath-default-namespace='urn:other'>{}</doc>",
        module("xml:id='s1'", "{1}<xsl:value-of select='(1, 2)'/>")
    );
    assert_eq!(called("include", "doc.xml#s1", &around), "{1}1 2");
}
