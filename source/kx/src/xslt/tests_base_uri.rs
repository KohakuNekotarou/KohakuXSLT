//! The base URIs of copies without a parent (XSLT 3.0 sections 11.9.1, 11.9.2) and of the elements read from an
//! external entity (XDM 3.1 section 6.2.2: the infoset's base URI of the element).

use super::test_helpers::{XSL, run_xsl_configured};
use crate::tree::{Document, NodeRef, parse_document};
use crate::xdm::item::Item;
use crate::xml::ParseOptions;
use std::sync::Arc;

const SOURCE: &str = "<doc xml:base='http://www.xmlexample.eu/'><str1 xml:base='/xml/'>text<sub/><abs xml:base='http://www.example.com/abs/'/></str1><plain/><!--c--></doc>";

/// A stylesheet whose base URI is http://www.example.org/s/, its rule for the document node holding body.
fn sheet(decls: &str, body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='#all' xml:base='http://www.example.org/s/'>{decls}<xsl:template match='/'><out>{body}</out></xsl:template></xsl:stylesheet>")
}

fn run_on(doc: Arc<Document>, decls: &str, body: &str) -> String {
    let out = run_xsl_configured(&sheet(decls, body), None, move |t| t.global_context_item = Some(Item::Node(NodeRef::root(&doc))));
    out.strip_prefix("<out>").and_then(|o| o.strip_suffix("</out>")).map_or(out.clone(), str::to_owned)
}

fn run(decls: &str, body: &str) -> String {
    let doc = parse_document(SOURCE.as_bytes(), &ParseOptions { base_uri: "http://source.example/doc.xml".to_owned(), ..ParseOptions::default() }).expect("the source parses");
    run_on(doc, decls, body)
}

/// base-uri() of the one item the sequence constructor made makes, held in a variable.
fn base_of(made: &str) -> String {
    run("", &format!("<xsl:variable name='c' as='node()'>{made}</xsl:variable><xsl:value-of select='base-uri($c)'/>"))
}

#[test]
fn a_deep_copy_without_a_parent_keeps_its_base_uri() {
    // Section 11.9.2: the base URI of a node is copied ...
    assert_eq!(base_of("<xsl:copy-of select='doc/plain'/>"), "http://www.xmlexample.eu/");
    assert_eq!(base_of("<xsl:copy-of select='doc/str1/sub'/>"), "http://www.xmlexample.eu/xml/");
    assert_eq!(base_of("<xsl:copy-of select='doc/str1/text()'/>"), "http://www.xmlexample.eu/xml/");
    assert_eq!(base_of("<xsl:copy-of select='doc/comment()'/>"), "http://www.xmlexample.eu/");
    // ... but an element's xml:base attribute is resolved against the base URI of the xsl:copy-of.
    assert_eq!(base_of("<xsl:copy-of select='doc/str1'/>"), "http://www.example.org/xml/");
    assert_eq!(base_of("<xsl:copy-of select='doc/str1' xml:base='http://other.example/a/b'/>"), "http://other.example/xml/");
    assert_eq!(base_of("<xsl:copy-of select='doc/str1/abs'/>"), "http://www.example.com/abs/");
    // The nodes inside the copy.
    assert_eq!(run("", "<xsl:variable name='c' as='element()'><xsl:copy-of select='doc/str1'/></xsl:variable><xsl:value-of select='base-uri($c/sub), base-uri($c/abs)'/>"), "http://www.example.org/xml/ http://www.example.com/abs/");
    // Each of several copies has its own.
    assert_eq!(
        run("", "<xsl:variable name='c' as='element()*'><xsl:copy-of select='doc/plain, doc/str1/sub, doc/str1'/></xsl:variable><xsl:value-of select='$c ! base-uri(.)'/>"),
        "http://www.xmlexample.eu/ http://www.xmlexample.eu/xml/ http://www.example.org/xml/"
    );
    // A copy attached to a new parent has its parent's.
    assert_eq!(run("", "<xsl:variable name='t'><w><xsl:copy-of select='doc/plain'/></w></xsl:variable><xsl:value-of select='base-uri($t/w/plain)'/>"), "http://www.example.org/s/");
    // Held back by xsl:try, and made again.
    assert_eq!(base_of("<xsl:try><xsl:copy-of select='doc/str1/sub'/><xsl:catch/></xsl:try>"), "http://www.xmlexample.eu/xml/");
    assert_eq!(base_of("<xsl:copy-of select='doc/str1/sub' copy-accumulators='yes'/>"), "http://www.xmlexample.eu/xml/");
}

#[test]
fn a_shallow_copy_without_a_parent_keeps_its_base_uri() {
    // Section 11.9.1: its base URI is copied (the attributes are not: the element copied has no xml:base).
    assert_eq!(base_of("<xsl:copy select='doc/str1'>new</xsl:copy>"), "http://www.xmlexample.eu/xml/");
    assert_eq!(base_of("<xsl:copy select='doc/plain'/>"), "http://www.xmlexample.eu/");
    assert_eq!(base_of("<xsl:for-each select='doc/str1/abs'><xsl:copy/></xsl:for-each>"), "http://www.example.com/abs/");
    assert_eq!(base_of("<xsl:copy select='doc/str1/text()'/>"), "http://www.xmlexample.eu/xml/");
    // With an xml:base attribute of its own, that is resolved against the base URI of the xsl:copy.
    assert_eq!(base_of("<xsl:copy select='doc/plain'><xsl:attribute name='xml:base'>rel/</xsl:attribute></xsl:copy>"), "http://www.example.org/s/rel/");
    assert_eq!(base_of("<xsl:copy select='doc/plain' xml:base='/main/'><xsl:attribute name='xml:base'>rel/</xsl:attribute></xsl:copy>"), "http://www.example.org/main/rel/");
    // What it holds.
    assert_eq!(run("", "<xsl:variable name='c' as='element()'><xsl:copy select='doc/str1'><z/></xsl:copy></xsl:variable><xsl:value-of select='base-uri($c/z)'/>"), "http://www.xmlexample.eu/xml/");
}

#[test]
fn the_built_in_copies_keep_the_base_uri() {
    // Section 6.7: the shallow-copy and deep-copy rules copy as xsl:copy and xsl:copy-of do.
    let modes = "<xsl:mode name='s' on-no-match='shallow-copy'/><xsl:mode name='d' on-no-match='deep-copy'/>";
    let made = |select: &str, mode: &str| run(modes, &format!("<xsl:variable name='c' as='node()'><xsl:apply-templates select='{select}' mode='{mode}'/></xsl:variable><xsl:value-of select='base-uri($c)'/>"));
    assert_eq!(made("doc/plain", "s"), "http://www.xmlexample.eu/");
    assert_eq!(made("doc/str1/sub", "s"), "http://www.xmlexample.eu/xml/");
    assert_eq!(made("doc/plain", "d"), "http://www.xmlexample.eu/");
    assert_eq!(made("doc/str1/sub", "d"), "http://www.xmlexample.eu/xml/");
}

/// The files of a document with an external entity in another folder, in a folder of the test's own: the document.
fn with_entity(name: &str) -> Arc<Document> {
    let dir = std::env::temp_dir().join("kx-test").join("base").join(name);
    std::fs::create_dir_all(dir.join("dir")).expect("the folder is made");
    std::fs::write(dir.join("doc.xml"), "<!DOCTYPE doc [<!ENTITY e SYSTEM 'dir/data.xml'><!ENTITY i '<in/>'>]><doc><chap><para>one</para>&i;</chap><chap>&e;</chap></doc>").expect("written");
    std::fs::write(dir.join("dir").join("data.xml"), "<para><list><item>two</item><item xml:base='dir2/data.xml'>three</item>&i;</list></para><para xml:base='dir5/data.xml'>five</para>").expect("written");
    crate::api::read_source_document(&dir.join("doc.xml").to_string_lossy(), &crate::api::Host::default()).expect("the document is read")
}

#[test]
fn an_element_read_from_an_external_entity_has_the_entity_as_its_base() {
    let tail = |expr: &str| format!("<v><xsl:value-of select=\"replace({expr}, '^.*/kx-test/base/[a-z]+/', '')\"/></v>");
    let asked = [tail("base-uri(//para[.='one'])"), tail("base-uri((//in)[1])"), tail("base-uri(//item[.='two'])"), tail("base-uri(//item[.='two']/text())"), tail("base-uri(//item[.='three'])"), tail("base-uri(//list)"), tail("base-uri((//in)[2])"), tail("base-uri(//para[.='five'])"), tail("base-uri(//chap[2])")].concat();
    let expected = "<v>doc.xml</v><v>doc.xml</v><v>dir/data.xml</v><v>dir/data.xml</v><v>dir/dir2/data.xml</v><v>dir/data.xml</v><v>dir/data.xml</v><v>dir/dir5/data.xml</v><v>doc.xml</v>";
    assert_eq!(run_on(with_entity("plain"), "", &asked), expected);
    // Whitespace stripping leaves it so.
    assert_eq!(run_on(with_entity("stripped"), "<xsl:strip-space elements='*'/>", &asked), expected);
    // A copy of the document keeps it; a copy without a parent has it too.
    let copied = [tail("base-uri($c//item[.='two'])"), tail("base-uri($c//para[.='five'])"), tail("base-uri($e)"), tail("base-uri($e/list/item[2])")].concat();
    let made = "<xsl:variable name='c' select='copy-of(/)'/><xsl:variable name='e' as='element()'><xsl:copy-of select='(//para)[2]'/></xsl:variable>";
    assert_eq!(run_on(with_entity("copied"), "", &format!("{made}{copied}")), "<v>dir/data.xml</v><v>dir/dir5/data.xml</v><v>dir/data.xml</v><v>dir/dir2/data.xml</v>");
}
