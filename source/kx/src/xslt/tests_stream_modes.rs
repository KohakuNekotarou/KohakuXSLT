//! xsl:source-document streamable="yes" applying templates as the document is read (source_document::StreamApply,
//! stream_modes): the same results as the document read whole, and the stylesheets that read it whole after all.

use std::collections::HashMap;
use std::sync::Arc;

use super::source_document::STREAM_APPLIES;
use super::test_helpers::{XSL, run_xsl_dc};
use crate::xml::{EntityResolver, Fetched};

/// Documents by URI, read through a resolver (as files are).
struct Served(HashMap<String, String>);

impl EntityResolver for Served {
    fn fetch(&self, system_id: &str, _base_uri: &str) -> Fetched {
        match self.0.get(system_id) {
            Some(text) => Fetched::Read { bytes: text.as_bytes().to_vec(), resolved_uri: system_id.to_owned() },
            None => Fetched::Failed(format!("{system_id} is not served")),
        }
    }
}

const D: &str = "http://example.com/d.xml";

/// The stylesheet's initial template's output with doc served at D, and how many documents templates were applied
/// to as a stream.
fn run(declarations: &str, body: &str, doc: &str) -> (String, usize) {
    let xsl = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:err='http://www.w3.org/2005/xqt-errors' exclude-result-prefixes='err'>{declarations}<xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>"
    );
    let before = STREAM_APPLIES.with(|n| n.get());
    let out = run_xsl_dc(&xsl, None, |dc| {
        let mut resources = crate::xpath::resources::Resources::none();
        resources.resolver = Some(Arc::new(Served(HashMap::from([(D.to_owned(), doc.to_owned())]))));
        dc.resources = Arc::new(resources);
    });
    (out, STREAM_APPLIES.with(|n| n.get()) - before)
}

/// Templates applied (apply: the xsl:apply-templates) inside xsl:source-document href=D, streamed and not: the
/// output, which must be the same both ways, and whether the streamed one applied them as a stream.
fn both(declarations: &str, apply: &str, doc: &str) -> (String, bool) {
    let (streamed, applies) = run(declarations, &format!("<xsl:source-document href='{D}' streamable='yes'>{apply}</xsl:source-document>"), doc);
    let (whole, none) = run(declarations, &format!("<xsl:source-document href='{D}'>{apply}</xsl:source-document>"), doc);
    assert_eq!(none, 0);
    assert_eq!(streamed, whole, "streamed and whole differ for {declarations}");
    (streamed, applies == 1)
}

const AT: &str = "<xsl:apply-templates/>";

const DOC: &str = "<doc a='1'><sec n='1'><item id='i1'>one</item><item id='i2'><b>two</b></item></sec><other/><sec n='2'><item id='i3'/></sec></doc>";

#[test]
fn shells_wrap_the_children_as_they_are_read() {
    let rules = "<xsl:mode on-no-match='shallow-copy'/>
        <xsl:template match='sec'><section n='{@n}' depth='{count(ancestor::*)}'>[<xsl:apply-templates/>]</section></xsl:template>
        <xsl:template match='item'><i at='{position()}' parent='{../@n}' top='{ancestor::doc/@a}'><xsl:value-of select='string(.)'/></i></xsl:template>";
    let expected = "<doc a=\"1\"><section n=\"1\" depth=\"1\">[<i at=\"1\" parent=\"1\" top=\"1\">one</i><i at=\"2\" parent=\"1\" top=\"1\">two</i>]</section><other/><section n=\"2\" depth=\"1\">[<i at=\"1\" parent=\"2\" top=\"1\"/>]</section></doc>";
    assert_eq!(both(rules, AT, DOC), (expected.to_owned(), true));
    // The document node itself, by a rule for "/" and by the built-in rule.
    let root = format!("{rules}<xsl:template match='/'><out><xsl:apply-templates/><end/></out></xsl:template>");
    assert_eq!(both(&root, "<xsl:apply-templates select='.'/>", DOC), (format!("<out>{expected}<end/></out>"), true));
    assert_eq!(both(rules, "<xsl:apply-templates select='.'/>", DOC), (expected.to_owned(), true));
}

#[test]
fn the_identity_template_streams() {
    let identity = "<xsl:template match='@*|node()'><xsl:copy><xsl:apply-templates select='@*|node()'/></xsl:copy></xsl:template>";
    let rules = format!("{identity}<xsl:template match='b'><strong><xsl:value-of select='.'/></strong></xsl:template><xsl:template match='@id'><xsl:attribute name='key' select='.'/></xsl:template>");
    let expected = "<doc a=\"1\"><sec n=\"1\"><item key=\"i1\">one</item><item key=\"i2\"><strong>two</strong></item></sec><other/><sec n=\"2\"><item key=\"i3\"/></sec></doc>";
    assert_eq!(both(&rules, AT, DOC), (expected.to_owned(), true));
    // Positions count the attributes first, as "@*|node()" selects them.
    let positions = format!("{identity}<xsl:template match='item'><item p='{{position()}}'/></xsl:template>");
    assert_eq!(both(&positions, AT, DOC).0, "<doc a=\"1\"><sec n=\"1\"><item p=\"2\"/><item p=\"3\"/></sec><other/><sec n=\"2\"><item p=\"2\"/></sec></doc>");
}

#[test]
fn built_in_rules_stream() {
    let text = "<xsl:template match='item'><xsl:value-of select='@id'/>;</xsl:template>";
    assert_eq!(both(text, AT, DOC), ("i1;i2;i3;".to_owned(), true));
    let skip = format!("<xsl:mode on-no-match='shallow-skip'/>{text}<xsl:template match='@n'>n<xsl:value-of select='.'/>:</xsl:template>");
    assert_eq!(both(&skip, AT, DOC), ("n1:i1;i2;n2:i3;".to_owned(), true));
    let deep = format!("<xsl:mode on-no-match='deep-skip'/>{text}<xsl:template match='doc|sec'><xsl:copy><xsl:apply-templates/></xsl:copy></xsl:template>");
    assert_eq!(both(&deep, AT, DOC), ("<doc><sec>i1;i2;</sec><sec>i3;</sec></doc>".to_owned(), true));
    // A named mode, from the source-document's xsl:apply-templates.
    let named = "<xsl:mode name='m' on-no-match='shallow-copy'/><xsl:template match='b' mode='m'/>";
    assert_eq!(both(named, "<xsl:apply-templates mode='m'/>", DOC).0, "<doc a=\"1\"><sec n=\"1\"><item id=\"i1\">one</item><item id=\"i2\"/></sec><other/><sec n=\"2\"><item id=\"i3\"/></sec></doc>");
}

#[test]
fn whitespace_and_positions_are_those_of_the_whole_document() {
    let doc = "<r>\n <s xml:space='preserve'> <i/> <k> <i/> </k></s>\n <s> <i/> <k xml:space='preserve'> <i/> </k> </s></r>";
    let rules = "<xsl:mode on-no-match='shallow-skip'/><xsl:template match='i'><xsl:value-of select='position()'/>;</xsl:template><xsl:template match='text()'>t</xsl:template>";
    for (declarations, expected) in [("", "tt2;tt2;ttt2;tt2;tt"), ("<xsl:strip-space elements='*'/>", "t2;tt2;t1;t2;t")] {
        assert_eq!(both(&format!("{declarations}{rules}"), AT, doc), (expected.to_owned(), true), "{declarations}");
    }
}

#[test]
fn other_stylesheets_are_read_whole() {
    let streams = |rules: &str| both(rules, AT, DOC).1;
    let sideways = "<xsl:template match='item'><xsl:value-of select='count(preceding-sibling::*)'/></xsl:template>";
    let positional = "<xsl:template match='item[1]'>first</xsl:template>";
    let last = "<xsl:template match='item'><xsl:value-of select='last()'/></xsl:template>";
    let parent = "<xsl:template match='item'><xsl:copy-of select='..'/></xsl:template>";
    let up_and_down = "<xsl:template match='item'><xsl:value-of select='count(../item)'/></xsl:template>";
    let root = "<xsl:template match='item'><xsl:value-of select='count(//item)'/></xsl:template>";
    let named = "<xsl:template match='item'><xsl:call-template name='t'/></xsl:template><xsl:template name='t'>t</xsl:template>";
    let number = "<xsl:template match='item'><xsl:number/></xsl:template>";
    let key = "<xsl:key name='k' match='item' use='@id'/><xsl:template match='item'><xsl:value-of select='count(key(\"k\", @id))'/></xsl:template>";
    let clash = "<xsl:mode on-multiple-match='fail'/><xsl:template match='item'>x</xsl:template>";
    let content = "<xsl:template match='sec[item]'>has items</xsl:template>";
    for rules in [sideways, positional, last, parent, up_and_down, root, named, number, key, clash, content] {
        assert!(!streams(rules), "{rules}");
    }
    // Templates that only look at the node, its subtree and its ancestors' attributes are fine.
    assert!(streams("<xsl:template match='sec[@n = \"2\"]'><xsl:copy-of select='.'/><xsl:value-of select='count(.//*), name(..)'/></xsl:template>"));
}

#[test]
fn a_shell_that_looks_below_the_node_is_given_the_whole_node() {
    // The rule for sec reads its children (string(.)) beside xsl:apply-templates: sec is cut whole and the rule run
    // on the cut; the rest is still streamed.
    let rules = "<xsl:mode on-no-match='shallow-copy'/><xsl:template match='sec'><s text='{string(.)}'><xsl:apply-templates/></s></xsl:template>";
    let expected = "<doc a=\"1\"><s text=\"onetwo\"><item id=\"i1\">one</item><item id=\"i2\"><b>two</b></item></s><other/><s text=\"\"><item id=\"i3\"/></s></doc>";
    assert_eq!(both(rules, AT, DOC), (expected.to_owned(), true));
}

#[test]
fn a_bad_document_is_fodc0002() {
    let caught = format!("<xsl:try><xsl:source-document href='{D}' streamable='yes'><xsl:apply-templates/></xsl:source-document><xsl:catch select='local-name-from-QName($err:code)'/></xsl:try>");
    assert_eq!(run("<xsl:template match='item'/>", &caught, "<doc><item id='a'/><item id='b'></doc>"), ("FODC0002".to_owned(), 1));
}
