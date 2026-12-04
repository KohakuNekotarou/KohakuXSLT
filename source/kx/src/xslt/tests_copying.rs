//! The tests of fn:copy-of, fn:snapshot (XSLT 3.0 sections 18.3, 18.4) and xsl:fork (section 16.1) - M3d Task 2.
//! The expectations are the specification's rules.

use super::test_helpers::{XSL, run_xsl, run_xsl_configured};
use crate::tree::{NodeRef, parse_document};
use crate::xdm::item::Item;
use crate::xml::ParseOptions;

const SOURCE: &str = "<r id='1' xmlns:p='urn:p' xml:base='http://e.x/d/'><a x='1' xml:base='sub/'><b>t</b><c/></a><a x='2'/></r>";

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' exclude-result-prefixes='xs f'><xsl:template match='/'>{body}</xsl:template></xsl:stylesheet>")
}

/// The string value of expr evaluated with the source document as the context item.
fn value(expr: &str) -> String {
    run_xsl(&sheet(&format!("<xsl:value-of select=\"{expr}\"/>")), Some(SOURCE))
}

#[test]
fn copy_of_copies_each_node() {
    assert_eq!(value("count(copy-of(//a)), not(copy-of(//a)[1] is (//a)[1]), deep-equal(copy-of(//a), //a)"), "2 true true");
    assert_eq!(value("empty(copy-of(//a)[1]/..), empty(copy-of(//@x)/..), count(copy-of(//@x))"), "true true 2");
    assert_eq!(value("let $c := copy-of(//a) return (root($c[1]) is $c[1]) and not(root($c[2]) is $c[1])"), "true");
    assert_eq!(value("copy-of(/) instance of document-node(), not(copy-of(/) is /), count(copy-of(/)//a)"), "true true 2");
    assert_eq!(value("string(copy-of(//b)), copy-of(//b)/namespace::p = 'urn:p'"), "t true");
    assert_eq!(value("copy-of((1, 'x'))"), "1 x");
}

#[test]
fn copy_of_keeps_base_uris() {
    assert_eq!(value("base-uri(copy-of(//b)), base-uri(copy-of(//a)[1])"), "http://e.x/d/sub/ http://e.x/d/sub/");
    // A document node's base URI is its document's: the xml:base of its element is not it.
    let options = ParseOptions { base_uri: "http://e.x/doc.xml".to_owned(), ..ParseOptions::default() };
    let doc = parse_document(SOURCE.as_bytes(), &options).expect("the source parses");
    let got = run_xsl_configured(&sheet("<xsl:value-of select='base-uri(copy-of(/)), base-uri(copy-of(//b))'/>"), None, |t| {
        t.global_context_item = Some(Item::Node(NodeRef::root(&doc)));
    });
    assert_eq!(got, "http://e.x/doc.xml http://e.x/d/sub/");
}

#[test]
fn copy_of_with_no_argument_copies_the_context_item() {
    assert_eq!(run_xsl(&sheet("<xsl:for-each select='//b'><xsl:value-of select='name(copy-of()), empty(copy-of()/..)'/></xsl:for-each>"), Some(SOURCE)), "b true");
    let no_context = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f'><xsl:function name='f:c'><xsl:sequence select='copy-of()'/></xsl:function>\
         <xsl:template match='/'><xsl:value-of select='f:c()'/></xsl:template></xsl:stylesheet>"
    );
    assert_eq!(run_xsl(&no_context, Some(SOURCE)), "XPDY0002");
}

#[test]
fn snapshot_keeps_the_ancestors() {
    assert_eq!(value("name(snapshot(//b)/..), count(snapshot(//b)/../*), string(snapshot(//b)/ancestor::r/@id)"), "a 1 1");
    assert_eq!(value("root(snapshot(//b)) instance of document-node(), not(snapshot(//b) is //b), string(snapshot(//b))"), "true true t");
    assert_eq!(value("count(snapshot(//b)/ancestor::node()), count(snapshot(//b)/ancestor::r/node())"), "3 1");
    assert_eq!(value("snapshot(//b)/../namespace::p = 'urn:p', base-uri(snapshot(//b)/..), base-uri(snapshot(//b))"), "true http://e.x/d/sub/ http://e.x/d/sub/");
}

#[test]
fn snapshot_of_attributes_and_namespace_nodes() {
    assert_eq!(value("let $s := snapshot((//@x)[1]) return (name($s), string($s), name($s/..), string($s/../@x), count($s/../node()))"), "x 1 a 1 0");
    assert_eq!(value("let $s := snapshot(//b/namespace::p) return (string($s), name($s/..), count($s/../node()), name($s/../..))"), "urn:p b 0 a");
}

#[test]
fn snapshot_of_roots_and_other_items() {
    assert_eq!(value("snapshot(/) instance of document-node(), not(snapshot(/) is /), count(snapshot(/)//a)"), "true true 2");
    assert_eq!(value("snapshot((1, 'x'))"), "1 x");
    let parentless = "<xsl:variable name='v' as='element()'><v><w/></v></xsl:variable>\
                      <xsl:value-of select='empty(snapshot($v)/..), count(snapshot($v/w)/../*), not(snapshot($v) is $v)'/>";
    assert_eq!(run_xsl(&sheet(parentless), Some(SOURCE)), "true 1 true");
    assert_eq!(run_xsl(&sheet("<xsl:for-each select='//c'><xsl:value-of select='name(snapshot()/..)'/></xsl:for-each>"), Some(SOURCE)), "a");
}

#[test]
fn fork_is_its_sequence_constructor() {
    let fork = "<xsl:fork><xsl:sequence select='1'/><xsl:fallback>x</xsl:fallback><xsl:sequence select='2'/></xsl:fork>";
    assert_eq!(run_xsl(&sheet(fork), Some(SOURCE)), "1 2");
    let grouped = "<xsl:fork><xsl:fallback/><xsl:for-each-group select='1 to 4' group-by='. mod 2'><xsl:sequence select='sum(current-group())'/></xsl:for-each-group><xsl:fallback/></xsl:fork>";
    assert_eq!(run_xsl(&sheet(grouped), Some(SOURCE)), "4 6");
    assert_eq!(run_xsl(&sheet("<a><xsl:fork/></a>"), Some(SOURCE)), "<a/>");
    assert_eq!(value("element-available('xsl:fork')"), "true");
}

#[test]
fn fork_content_is_sequences_or_one_grouping() {
    assert_eq!(run_xsl(&sheet("<xsl:fork><xsl:value-of select='1'/></xsl:fork>"), Some(SOURCE)), "XTSE0010");
    let two = "<xsl:fork><xsl:for-each-group select='1' group-by='.'/><xsl:for-each-group select='1' group-by='.'/></xsl:fork>";
    assert_eq!(run_xsl(&sheet(two), Some(SOURCE)), "XTSE0010");
    let mixed = "<xsl:fork><xsl:sequence select='1'/><xsl:for-each-group select='1' group-by='.'/></xsl:fork>";
    assert_eq!(run_xsl(&sheet(mixed), Some(SOURCE)), "XTSE0010");
    assert_eq!(run_xsl(&sheet("<xsl:fork>text</xsl:fork>"), Some(SOURCE)), "XTSE0010");
}
