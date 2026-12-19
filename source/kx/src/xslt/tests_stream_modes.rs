//! xsl:source-document streamable="yes" applying templates as the document is read (source_document::StreamApply,
//! stream_modes): the same results as the document read whole, and the stylesheets that read it whole after all.

use std::collections::HashMap;
use std::sync::Arc;

use super::source_document::{CUTS, STREAM_APPLIES};
use super::test_helpers::{XSL, run_stream_dc};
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
    let out = run_stream_dc(&xsl, None, |dc| {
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
    // The same written otherwise.
    for apply in ["<xsl:apply-templates select='node()'/>", "<xsl:apply-templates select=' child::node( ) '/>", "<xsl:apply-templates select='/'/>", "<xsl:apply-templates select='self::node()'/>"] {
        assert_eq!(both(rules, apply, DOC), (expected.to_owned(), true), "{apply}");
    }
    assert_eq!(both(&root, "<xsl:apply-templates select='/'/>", DOC), (format!("<out>{expected}<end/></out>"), true));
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
fn rules_of_modes_that_are_not_reached_do_not_stop_a_stream() {
    let apply = "<xsl:apply-templates mode='s'/>";
    // Rules of modes never applied from here, however they look (the default mode's included).
    let others = "<xsl:template match='item' mode='s'>[<xsl:value-of select='@id'/>]</xsl:template>\
        <xsl:template match='item[1]' mode='u'><xsl:value-of select='count(preceding-sibling::*)'/></xsl:template>\
        <xsl:template match='/'><xsl:value-of select='count(//item)'/></xsl:template>";
    assert_eq!(both(others, apply, DOC), ("[i1][i2][i3]".to_owned(), true));
    // A mode that a rule applied here applies in turn, by name or as the default mode: its rules may meet a cut.
    let fine = "<xsl:template match='sec' mode='s'><xsl:apply-templates mode='u'/></xsl:template><xsl:template match='item' mode='u'><xsl:value-of select='@id'/></xsl:template>";
    assert_eq!(both(fine, apply, DOC), ("i1i2i3".to_owned(), true));
    for reached in [
        "<xsl:template match='sec' mode='s'><xsl:apply-templates mode='u'/></xsl:template><xsl:template match='item[1]' mode='u'>first</xsl:template>",
        "<xsl:template match='sec' mode='s'><b><xsl:apply-templates select='item'/></b></xsl:template><xsl:template match='item[last()]'>last</xsl:template>",
        "<xsl:template match='sec' mode='s'><xsl:apply-templates mode='u'/></xsl:template><xsl:template match='item' mode='u'><xsl:apply-templates select='.' mode='v'/></xsl:template>\
            <xsl:template match='item' mode='v'><xsl:value-of select='count(preceding-sibling::*)'/></xsl:template>",
    ] {
        assert!(!both(reached, apply, DOC).1, "{reached}");
    }
}

#[test]
fn rules_that_filter_the_item_by_its_kind_are_motionless() {
    let apply = "<xsl:apply-templates mode='s'/>";
    let xs = "xmlns:xs='http://www.w3.org/2001/XMLSchema'";
    // ".[p]" with an instance-of test of the item's kind or name, as a path's predicate may be.
    let rules = format!(
        "<xsl:template match='.[. instance of element(item)]' mode='s'>[<xsl:value-of select='@id'/>]</xsl:template>\
        <xsl:template match='.[. instance of xs:integer]' mode='s' {xs}>#</xsl:template>"
    );
    assert_eq!(both(&rules, apply, DOC), ("[i1][i2][i3]".to_owned(), true));
    // A test of what is under the node, a position or a value is no such test.
    for under in [
        "<xsl:template match='.[. instance of document-node(element(doc))]' mode='s'>d</xsl:template>".to_owned(),
        "<xsl:template match='.[1]' mode='s'>f</xsl:template>".to_owned(),
        "<xsl:template match='.[. instance of element(item) and . = \"one\"]' mode='s'>o</xsl:template>".to_owned(),
        format!("<xsl:template match='.[. instance of xs:integer]' mode='s' {xs}><xsl:value-of select='count(../*)'/></xsl:template>"),
    ] {
        assert!(!both(&under, apply, DOC).1, "{under}");
    }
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

#[test]
fn a_shell_whose_output_is_weighed_is_given_the_whole_node() {
    // xsl:on-empty and xsl:on-non-empty beside the hole depend on what the children give: the template is no shell
    // (hole_of finds no hole inside them), and each sec is cut whole.
    let empty = "<xsl:template match='sec'><s><xsl:apply-templates/><xsl:on-empty>none</xsl:on-empty></s></xsl:template><xsl:template match='item'>x</xsl:template>";
    assert_eq!(both(empty, AT, DOC), ("<s>xx</s><s>x</s>".to_owned(), true));
    let filled = "<xsl:template match='sec'><s><xsl:on-non-empty>[</xsl:on-non-empty><xsl:apply-templates/></s></xsl:template><xsl:template match='item'>x</xsl:template>";
    assert_eq!(both(filled, AT, DOC), ("<s>[xx</s><s>[x</s>".to_owned(), true));
    let none = "<xsl:template match='sec'><s><xsl:apply-templates/><xsl:on-empty>none</xsl:on-empty></s></xsl:template><xsl:template match='item'/>";
    assert_eq!(both(none, AT, DOC), ("<s>none</s><s>none</s>".to_owned(), true));
}

const ITEMS: &str = "<xsl:template match='item'><i p='{position()}' sec='{../@n}'><xsl:value-of select='.'/></i></xsl:template><xsl:template match='sec|other|doc'>(<xsl:value-of select='name()'/> <xsl:value-of select='position()'/>)</xsl:template>";

#[test]
fn the_content_may_wrap_what_it_applies_templates_to() {
    let wrapped = "<out n='{name()}' kind='doc'><xsl:element name='inner'><xsl:attribute name='a' select='1'/>[<xsl:apply-templates/>]</xsl:element><xsl:text>end</xsl:text><xsl:value-of select='1 + 1'/></out>";
    assert_eq!(both(ITEMS, wrapped, DOC), ("<out n=\"\" kind=\"doc\"><inner a=\"1\">[(doc1)]</inner>end2</out>".to_owned(), true));
    assert!(both(ITEMS, "<out><xsl:apply-templates select='.'/></out>", DOC).1);
    // Text before and after, with no wrapper.
    assert_eq!(both(ITEMS, "<xsl:text>[</xsl:text><xsl:apply-templates/>]", DOC), ("[(doc1)]".to_owned(), true));
}

#[test]
fn the_content_may_apply_templates_to_a_path_of_children() {
    for (select, expected) in [
        ("doc", "<out>(doc1)</out>"),
        ("./doc", "<out>(doc1)</out>"),
        ("*", "<out>(doc1)</out>"),
        ("/doc/sec", "<out>(sec1)(sec2)</out>"),
        ("doc/*", "<out>(sec1)(other2)(sec3)</out>"),
        ("doc/sec/item", "<out><i p=\"1\" sec=\"1\">one</i><i p=\"2\" sec=\"1\">two</i><i p=\"3\" sec=\"2\"/></out>"),
        ("*/*/item", "<out><i p=\"1\" sec=\"1\">one</i><i p=\"2\" sec=\"1\">two</i><i p=\"3\" sec=\"2\"/></out>"),
        ("doc/other/item", "<out/>"),
        ("nothing", "<out/>"),
    ] {
        assert_eq!(both(ITEMS, &format!("<out><xsl:apply-templates select='{select}'/></out>"), DOC), (expected.to_owned(), true), "{select}");
    }
    // In a named mode, and #current from the initial template's (unnamed) mode.
    let moded = "<xsl:template match='item' mode='m'><xsl:value-of select='@id'/></xsl:template>";
    assert_eq!(both(moded, "<xsl:apply-templates select='doc/sec/item' mode='m'/>", DOC), ("i1i2i3".to_owned(), true));
    assert_eq!(both(ITEMS, "<xsl:apply-templates select='doc/sec' mode='#current'/>", DOC), ("(sec1)(sec2)".to_owned(), true));
}

#[test]
fn what_templates_are_applied_to_may_be_chosen_by_the_document_node_alone() {
    let rules = format!("{ITEMS}<xsl:template match='item' mode='m'><xsl:value-of select='@id'/></xsl:template>");
    let items = "<i p=\"1\" sec=\"1\">one</i><i p=\"2\" sec=\"1\">two</i><i p=\"3\" sec=\"2\"/>";
    for (content, expected) in [
        // xslt30-test si-choose-001 to 005.
        ("<out><xsl:choose><xsl:when test='current-date() lt current-date()'><xsl:apply-templates select='doc/sec/item' mode='m'/></xsl:when><xsl:otherwise><xsl:apply-templates select='doc/sec/item'/></xsl:otherwise></xsl:choose></out>".to_owned(), format!("<out>{items}</out>")),
        ("<xsl:choose><xsl:when test='1 = 1'><xsl:apply-templates select='doc/sec/item' mode='m'/></xsl:when><xsl:otherwise><xsl:apply-templates select='doc/sec/item'/></xsl:otherwise></xsl:choose>".to_owned(), "i1i2i3".to_owned()),
        ("<in/><xsl:if test='true()'><b><xsl:apply-templates select='doc/sec/item' mode='m'/></b></xsl:if><in/>".to_owned(), "<in/><b>i1i2i3</b><in/>".to_owned()),
        // A branch decided by the document node alone, or none taken.
        ("<xsl:choose><xsl:when test='1 = 2'><none/></xsl:when><xsl:otherwise><xsl:apply-templates select='doc/sec/item' mode='m'/></xsl:otherwise></xsl:choose>".to_owned(), "i1i2i3".to_owned()),
        ("<xsl:choose><xsl:when test='1 = 1'><xsl:value-of select='name()'/>none</xsl:when><xsl:otherwise><xsl:apply-templates/></xsl:otherwise></xsl:choose>".to_owned(), "none".to_owned()),
        ("<xsl:if test='false()'><xsl:apply-templates/></xsl:if><end/>".to_owned(), "<end/>".to_owned()),
        // The test may look at the document node.
        ("<xsl:choose><xsl:when test='not(name())'><xsl:apply-templates select='doc/sec/item' mode='m'/></xsl:when><xsl:otherwise>no</xsl:otherwise></xsl:choose>".to_owned(), "i1i2i3".to_owned()),
    ] {
        assert_eq!(both(&rules, &content, DOC), (expected, true), "{content}");
    }
    for content in [
        // The branches apply templates to different nodes, or a test looks below the document node.
        "<xsl:choose><xsl:when test='1 = 1'><xsl:apply-templates/></xsl:when><xsl:otherwise><xsl:apply-templates select='doc/sec/item'/></xsl:otherwise></xsl:choose>",
        "<xsl:if test='doc/@a = 1'><xsl:apply-templates/></xsl:if>",
        "<xsl:choose><xsl:when test='exists(doc)'><xsl:apply-templates/></xsl:when></xsl:choose>",
        // Two holes in a branch, or one beside the xsl:choose.
        "<xsl:if test='true()'><xsl:apply-templates/><xsl:apply-templates/></xsl:if>",
        "<xsl:if test='true()'><xsl:apply-templates/></xsl:if><xsl:apply-templates/>",
    ] {
        assert!(!both(&rules, content, DOC).1, "{content}");
    }
}

#[test]
fn the_content_may_pass_tunnel_parameters_that_hold_no_node_of_the_document() {
    // xslt30-test si-apply-templates-005: they reach templates at every depth, through the built-in rules too.
    let rules = "<xsl:mode name='t' streamable='yes'/>
        <xsl:template match='sec' mode='t'><xsl:param name='a' tunnel='yes'/><xsl:param name='c' tunnel='yes'/>(<xsl:value-of select='@n, $a, $c'/><xsl:apply-templates mode='t'><xsl:with-param name='c' select='string(@n)' tunnel='yes'/></xsl:apply-templates>)</xsl:template>
        <xsl:template match='item' mode='t'><xsl:param name='a' tunnel='yes'/><xsl:param name='b' tunnel='yes'/><xsl:param name='c' tunnel='yes'/>[<xsl:value-of select='@id, $a, $b, $c'/>]</xsl:template>";
    for (content, expected) in [
        ("<xsl:apply-templates mode='t'><xsl:with-param name='a' select='concat(\"x\", 1 + 1)' tunnel='yes'/><xsl:with-param name='b' tunnel='yes'><t n='1'/></xsl:with-param><xsl:with-param name='c' select='()' tunnel='yes'/></xsl:apply-templates>", "(1 x2[i1 x2  1][i2 x2  1])(2 x2[i3 x2  2])"),
        ("<out><xsl:apply-templates select='doc/sec' mode='t'><xsl:with-param name='a' select='name()' tunnel='yes'/></xsl:apply-templates></out>", "<out>(1  [i1   1][i2   1])(2  [i3   2])</out>"),
    ] {
        assert_eq!(both(rules, content, DOC), (expected.to_owned(), true), "{content}");
    }
    for content in [
        // The document node itself, a copy of what is below it.
        "<xsl:apply-templates mode='t'><xsl:with-param name='a' select='.' tunnel='yes'/></xsl:apply-templates>",
        "<xsl:apply-templates mode='t'><xsl:with-param name='a' select='copy-of(doc/sec)' tunnel='yes'/></xsl:apply-templates>",
        "<xsl:apply-templates mode='t'><xsl:with-param name='a' select='count(//item)' tunnel='yes'/></xsl:apply-templates>",
    ] {
        assert!(!both(rules, content, DOC).1, "{content}");
    }
}

#[test]
fn the_content_may_pass_parameters_by_name_to_what_it_applies_to() {
    // xslt30-test streamable-063: they reach the templates applied to what the content applies to, through the
    // built-in rules too, and no further.
    let rules = "<xsl:mode name='t' streamable='yes'/>
        <xsl:template match='sec' mode='t'><xsl:param name='a' select='\"-\"'/>(<xsl:value-of select='@n, $a'/><xsl:apply-templates mode='t'/>)</xsl:template>
        <xsl:template match='item' mode='t'><xsl:param name='a' select='\"-\"'/><xsl:param name='b' select='\"-\"' tunnel='yes'/>[<xsl:value-of select='@id, $a, $b'/>]</xsl:template>
        <xsl:template match='other' mode='t'><xsl:param name='a' select='\"-\"'/>{<xsl:value-of select='$a'/>}</xsl:template>";
    let by = "(1 x[i1 - -][i2 - -]){x}(2 x[i3 - -])";
    for (content, expected) in [
        ("<xsl:apply-templates mode='t'><xsl:with-param name='a' select='\"x\"'/></xsl:apply-templates>", by.to_owned()),
        ("<xsl:apply-templates select='.' mode='t'><xsl:with-param name='a' select='\"x\"'/></xsl:apply-templates>", by.to_owned()),
        ("<out><xsl:apply-templates select='doc/sec' mode='t'><xsl:with-param name='a' select='name()'/><xsl:with-param name='b' select='1' tunnel='yes'/></xsl:apply-templates></out>", "<out>(1 [i1 - 1][i2 - 1])(2 [i3 - 1])</out>".to_owned()),
    ] {
        assert_eq!(both(rules, content, DOC), (expected, true), "{content}");
    }
    // A rule whose own xsl:apply-templates passes one is given its node whole.
    let passing = format!("{rules}<xsl:template match='doc' mode='t'><xsl:param name='a'/><xsl:apply-templates mode='t'><xsl:with-param name='a' select='concat($a, @a)'/></xsl:apply-templates></xsl:template>");
    let content = "<xsl:apply-templates mode='t'><xsl:with-param name='a' select='\"x\"'/></xsl:apply-templates>";
    assert_eq!(both(&passing, content, DOC), ("(1 x1[i1 - -][i2 - -]){x1}(2 x1[i3 - -])".to_owned(), true));
}

#[test]
fn the_built_in_deep_copy_rule_copies_as_the_document_is_read() {
    let doc = "<doc xmlns:p='urn:p' a='1'><!--c--><sec n='1'>\n  <item id='i1' p:x='y'>one<?pi data?></item>\n  <item id='i2'><b>two</b> <q:c xmlns:q='urn:q'/></item></sec><other/><sec n='2'><item id='i3'/></sec></doc>";
    let rules = "<xsl:mode on-no-match='deep-copy'/><xsl:template match='doc'><top>[<xsl:apply-templates/>]</top></xsl:template>";
    let before = CUTS.with(|n| n.get());
    let expected = "<top>[<!--c--><sec xmlns:p=\"urn:p\" n=\"1\">\n  <item id=\"i1\" p:x=\"y\">one<?pi data?></item>\n  <item id=\"i2\"><b>two</b> <q:c xmlns:q=\"urn:q\"/></item></sec><other xmlns:p=\"urn:p\"/><sec xmlns:p=\"urn:p\" n=\"2\"><item id=\"i3\"/></sec>]</top>";
    assert_eq!(both(rules, AT, doc), (expected.to_owned(), true));
    // Stripped whitespace is not copied; nothing was cut from the stream.
    let stripped = format!("<xsl:strip-space elements='*'/>{rules}");
    assert_eq!(both(&stripped, AT, doc), (expected.replace("\n  ", "").replace("</b> <", "</b><"), true));
    assert_eq!(CUTS.with(|n| n.get()), before);
}

#[test]
fn the_content_may_copy_the_children_as_they_are_read() {
    let doc = "<!--c--><doc xmlns:p='urn:p' a='1'><sec n='1'>\n  <item p:x='y'>one<?pi data?></item>\n  <item><b>two</b> <q:c xmlns:q='urn:q'/></item></sec></doc><?end?>";
    let copied = "<!--c--><doc xmlns:p=\"urn:p\" a=\"1\"><sec n=\"1\">\n  <item p:x=\"y\">one<?pi data?></item>\n  <item><b>two</b> <q:c xmlns:q=\"urn:q\"/></item></sec></doc><?end?>";
    let before = CUTS.with(|n| n.get());
    for (content, expected) in [
        ("<w><xsl:copy-of select='child::node()'/></w>", format!("<w>{copied}</w>")),
        ("<head/><xsl:element name='w'><xsl:copy-of select=' node( ) ' copy-namespaces='yes'/></xsl:element><tail/>", format!("<head/><w>{copied}</w><tail/>")),
        ("<xsl:choose><xsl:when test='false()'/><xsl:otherwise><w><xsl:copy-of select='node()'/></w></xsl:otherwise></xsl:choose>", format!("<w>{copied}</w>")),
    ] {
        assert_eq!(both("", content, doc), (expected, true), "{content}");
    }
    let stripped = copied.replace("\n  ", "").replace("</b> <", "</b><");
    assert_eq!(both("<xsl:strip-space elements='*'/>", "<w><xsl:copy-of select='node()'/></w>", doc), (format!("<w>{stripped}</w>"), true));
    assert_eq!(CUTS.with(|n| n.get()), before);
    // Not without namespaces, nor with the accumulators, nor the document node itself.
    for content in ["<w><xsl:copy-of select='node()' copy-namespaces='no'/></w>", "<w><xsl:copy-of select='node()' copy-accumulators='yes'/></w>", "<w><xsl:copy-of select='.'/></w>", "<w><xsl:copy-of select='node()'/><xsl:copy-of select='node()'/></w>"] {
        assert!(!both("", content, doc).1, "{content}");
    }
}

#[test]
fn a_copy_of_the_document_node_in_an_element_is_copied_as_it_is_read() {
    let doc = "<!--c--><doc xmlns:p='urn:p' a='1'><sec n='1'><item p:x='y'>one<?pi data?></item></sec></doc>";
    let copied = "<!--c--><doc xmlns:p=\"urn:p\" a=\"1\"><sec n=\"1\"><item p:x=\"y\">one<?pi data?></item></sec></doc>";
    let in_out = |holder: &str, content: &str| {
        let (start, end) = match holder {
            "out" => ("<out>".to_owned(), "</out>".to_owned()),
            other => (format!("<{other}>"), format!("</{}>", other.split(' ').next().unwrap_or(other))),
        };
        let (streamed, applies) = run("", &format!("{start}<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>{end}"), doc);
        let (whole, none) = run("", &format!("{start}<xsl:source-document href='{D}'>{content}</xsl:source-document>{end}"), doc);
        assert_eq!(none, 0);
        assert_eq!(streamed, whole, "streamed and whole differ for {content}");
        (streamed, applies == 1)
    };
    let before = CUTS.with(|n| n.get());
    for content in [
        "<head/><xsl:copy-of select='.'/><tail/>",
        "<head/><xsl:copy><xsl:copy-of select='child::node()'/></xsl:copy><tail/>",
        "<head/><xsl:document><xsl:copy-of select='node()'/></xsl:document><tail/>",
    ] {
        for holder in ["out", "xsl:element name='out'"] {
            assert_eq!(in_out(holder, content), (format!("<out><head/>{copied}<tail/></out>"), true), "{holder} {content}");
        }
    }
    assert_eq!(CUTS.with(|n| n.get()), before);
    // Not where the document node could be kept as it is, nor where its copy could be given attributes or be validated.
    assert!(!in_out("xsl:sequence", "<xsl:copy-of select='.'/>").1);
    for content in [
        "<xsl:copy-of select='.' copy-namespaces='no'/>",
        "<xsl:copy><xsl:attribute name='a'/><xsl:copy-of select='node()'/></xsl:copy>",
        "<xsl:copy validation='strip'><xsl:copy-of select='node()'/></xsl:copy>",
        "<xsl:document validation='strip'><xsl:copy-of select='node()'/></xsl:document>",
        "<w><xsl:copy><xsl:copy-of select='node()'/></xsl:copy></w>",
    ] {
        assert!(!in_out("out", content).1, "{content}");
    }
}

#[test]
fn template_rules_may_copy_the_children_as_they_are_read() {
    let doc = "<doc xmlns:p='urn:p'><sec n='1'>\n  <item p:x='y'>one<?pi data?></item>\n  <item><b>two</b> <!--c--></item></sec><sec n='2'/></doc>";
    let before = CUTS.with(|n| n.get());
    for (rules, expected) in [
        (
            "<xsl:template match='sec'><section n='{@n}'>[<xsl:copy-of select='node()'/>]</section></xsl:template>",
            "<section n=\"1\">[\n  <item xmlns:p=\"urn:p\" p:x=\"y\">one<?pi data?></item>\n  <item xmlns:p=\"urn:p\"><b>two</b> <!--c--></item>]</section><section n=\"2\">[]</section>",
        ),
        (
            "<xsl:template match='doc'><xsl:copy><xsl:copy-of select='child::node()'/></xsl:copy><end/></xsl:template>",
            "<doc xmlns:p=\"urn:p\"><sec n=\"1\">\n  <item p:x=\"y\">one<?pi data?></item>\n  <item><b>two</b> <!--c--></item></sec><sec n=\"2\"/></doc><end/>",
        ),
        ("<xsl:template match='/'><all><xsl:copy-of select='node()'/></all></xsl:template>", "<all><doc xmlns:p=\"urn:p\"><sec n=\"1\">\n  <item p:x=\"y\">one<?pi data?></item>\n  <item><b>two</b> <!--c--></item></sec><sec n=\"2\"/></doc></all>"),
    ] {
        assert_eq!(both(rules, "<xsl:apply-templates select='.'/>", doc), (expected.to_owned(), true), "{rules}");
    }
    assert_eq!(CUTS.with(|n| n.get()), before);
}

#[test]
fn other_contents_are_read_whole() {
    for content in [
        // Looking below the document node beside the hole.
        "<out n='{count(*)}'><xsl:apply-templates/></out>",
        "<out><xsl:value-of select='doc/@a'/><xsl:apply-templates/></out>",
        // Paths other than plain child steps.
        "<xsl:apply-templates select='//item'/>",
        "<xsl:apply-templates select='doc/sec[1]'/>",
        "<xsl:apply-templates select='doc/sec/@n'/>",
        "<xsl:apply-templates select='doc/sec/text()'/>",
        "<xsl:apply-templates select='doc/..'/>",
        // Two holes, a sort, xsl:copy of the document node.
        "<xsl:apply-templates/><xsl:apply-templates/>",
        "<xsl:apply-templates select='doc/sec'><xsl:sort select='@n' order='descending'/></xsl:apply-templates>",
        "<xsl:copy><xsl:apply-templates/></xsl:copy>",
        // A hole whose output is weighed.
        "<out><xsl:apply-templates select='doc/sec'/><xsl:on-empty>none</xsl:on-empty></out>",
    ] {
        let rules = format!("{ITEMS}<xsl:template match='sec' priority='2'><xsl:param name='p'/>(<xsl:value-of select='@n, $p'/>)</xsl:template>");
        assert!(!both(&rules, content, DOC).1, "{content}");
    }
}

#[test]
fn template_rules_may_call_functions_and_use_attribute_sets_that_stay_within_a_cut() {
    let calls = "<xsl:function name='p:label' xmlns:p='urn:p'><xsl:param name='n'/><xsl:sequence select='concat($n/@id, \":\", string($n), \"/\", $n/../@n)'/></xsl:function>
        <xsl:function name='p:depth' xmlns:p='urn:p'><xsl:param name='n'/><xsl:sequence select='if ($n/*) then 1 + max($n/* ! p:depth(.)) else 0'/></xsl:function>
        <xsl:attribute-set name='p:ids' xmlns:p='urn:p'><xsl:attribute name='id' select='@id'/></xsl:attribute-set>
        <xsl:attribute-set name='p:more' use-attribute-sets='p:ids' xmlns:p='urn:p'><xsl:attribute name='d' select='p:depth(.)'/></xsl:attribute-set>";
    // A shell whose hole is wrapped, and rules that call and use them on each node's cut; a call outside the hole
    // gives the rule the whole node.
    let rules = format!(
        "{calls}<xsl:template match='sec' xmlns:p='urn:p'><section d='{{p:depth(.)}}'><xsl:apply-templates/></section></xsl:template>
        <xsl:template match='item' xmlns:p='urn:p'><i xsl:use-attribute-sets='p:more'><xsl:value-of select='p:label(.)'/></i></xsl:template>
        <xsl:template match='other' xmlns:p='urn:p'><xsl:element name='o' use-attribute-sets='p:ids'/></xsl:template>"
    );
    let expected = "<section xmlns:p=\"urn:p\" d=\"2\"><i id=\"i1\" d=\"0\">i1:one/1</i><i id=\"i2\" d=\"1\">i2:two/1</i></section><o id=\"\"/><section xmlns:p=\"urn:p\" d=\"1\"><i id=\"i3\" d=\"0\">i3:/2</i></section>";
    assert_eq!(both(&rules, AT, DOC), (expected.to_owned(), true));
    for declarations in [
        // A function that looks beside its argument, and one that calls it.
        "<xsl:function name='p:f' xmlns:p='urn:p'><xsl:param name='n'/><xsl:sequence select='count($n/following-sibling::*)'/></xsl:function>
            <xsl:template match='item' xmlns:p='urn:p'><xsl:value-of select='p:f(.)'/></xsl:template>",
        "<xsl:function name='p:f' xmlns:p='urn:p'><xsl:param name='n'/><xsl:sequence select='count($n/following-sibling::*)'/></xsl:function>
            <xsl:function name='p:g' xmlns:p='urn:p'><xsl:param name='n'/><xsl:sequence select='p:f($n)'/></xsl:function>
            <xsl:template match='item' xmlns:p='urn:p'><xsl:value-of select='p:g(.)'/></xsl:template>",
        // An attribute set that looks beside the node, and one asking for last().
        "<xsl:attribute-set name='p:s' xmlns:p='urn:p'><xsl:attribute name='c' select='count(preceding-sibling::*)'/></xsl:attribute-set>
            <xsl:template match='item' xmlns:p='urn:p'><i xsl:use-attribute-sets='p:s'/></xsl:template>",
        "<xsl:attribute-set name='p:s' xmlns:p='urn:p'><xsl:attribute name='n' select='last()'/></xsl:attribute-set>
            <xsl:template match='item' xmlns:p='urn:p'><i xsl:use-attribute-sets='p:s'/></xsl:template>",
    ] {
        assert!(!both(declarations, AT, DOC).1, "{declarations}");
    }
}

#[test]
fn rules_may_hand_their_node_on_and_test_its_ancestors_in_their_patterns() {
    let streams = |rules: &str| both(&format!("<xsl:mode on-no-match='shallow-copy'/>{rules}"), AT, DOC);
    // xsl:next-match applies the mode's next rules to the same node; current() in a pattern is the node matched.
    let next = "<xsl:template match='item' priority='2'><n><xsl:next-match/></n></xsl:template>
        <xsl:template match='item[current()/../@n = \"2\"]' priority='1'><two><xsl:next-match/></two></xsl:template>";
    assert_eq!(streams(next), ("<doc a=\"1\"><sec n=\"1\"><n><item id=\"i1\">one</item></n><n><item id=\"i2\"><b>two</b></item></n></sec><other/><sec n=\"2\"><n><two><item id=\"i3\"/></two></n></sec></doc>".to_owned(), true));
    // A predicate of nodes asks whether there are any: of ancestors, the spine has them.
    for (pattern, matched) in [("item[..[@n = current()/../@n]]", 3), ("b[ancestor::*[name() = name(current()/..)]]", 1), ("item[ancestor::doc[@a]]", 3), ("*[ancestor::*[2]]", 3)] {
        let (out, streamed) = streams(&format!("<xsl:template match='{pattern}'><m/></xsl:template>"));
        assert!(streamed, "{pattern}");
        assert_eq!(out.matches("<m/>").count(), matched, "{pattern}: {out}");
    }
    // Not what is below the node or beside it.
    for pattern in ["item[string(current()) = 'one']", "item[../other]", "sec[..[other]]", "item[current()/b]"] {
        assert!(!streams(&format!("<xsl:template match=\"{pattern}\"><m/></xsl:template>")).1, "{pattern}");
    }
}

#[test]
fn rules_may_go_through_their_node_s_ancestors_and_attributes() {
    let streams = |rules: &str| both(rules, AT, DOC);
    // Each ancestor's name and attributes, and each attribute's value, are in a spine.
    let rule = "<xsl:template match='item'>[<xsl:for-each select='ancestor::*'><xsl:value-of select='name()'/>(<xsl:for-each select='@*'><xsl:value-of select='name(), .' separator='='/></xsl:for-each>)</xsl:for-each>]</xsl:template>";
    assert_eq!(streams(rule), ("[doc(a=1)sec(n=1)][doc(a=1)sec(n=1)][doc(a=1)sec(n=2)]".to_owned(), true));
    let shell = "<xsl:mode on-no-match='shallow-copy'/><xsl:template match='sec'><s><xsl:for-each select='@*'><xsl:attribute name='{name()}' select='.'/></xsl:for-each><xsl:apply-templates/></s></xsl:template>";
    assert!(streams(shell).1);
    // A predicate of nodes only asks whether there are any: it may go up from a child to the node.
    let tested = "<xsl:template match='sec'>[<xsl:value-of select='count(item[parent::sec[@n]]), count(item[..//b])'/>]</xsl:template>";
    assert!(!streams(tested).1);
    let tested = "<xsl:template match='sec'>[<xsl:value-of select='count(item[parent::sec[@n]]), count(ancestor::*[parent::node()])'/>]</xsl:template>";
    assert_eq!(streams(tested), ("[2 1][1 1]".to_owned(), true));
    // An ancestor's string, or an ancestor's position in its parent.
    for rules in [
        "<xsl:template match='item'><xsl:for-each select='ancestor::*'><xsl:value-of select='string(.)'/></xsl:for-each></xsl:template>",
        "<xsl:template match='item'><xsl:for-each select='..'><xsl:value-of select='count(preceding-sibling::*)'/></xsl:for-each></xsl:template>",
    ] {
        assert!(!streams(rules).1, "{rules}");
    }
    // current() in the content is the attribute.
    let current = "<xsl:mode on-no-match='shallow-copy'/><xsl:template match='sec'><s><xsl:for-each select='@*'><xsl:value-of select='name(current()), string(current())'/></xsl:for-each><xsl:apply-templates/></s></xsl:template>";
    let (out, streamed) = streams(current);
    assert!(streamed && out.contains("<s>n 1<item"), "{out}");
}

/// What fn:has-children says of the nodes a shell template meets, streamed and read whole, and how many nodes were
/// cut for it (none: the template ran on spines).
fn children_said(declarations: &str, doc: &str) -> (String, usize) {
    let before = CUTS.with(|n| n.get());
    let (out, streamed) = both(declarations, "<xsl:apply-templates mode='s' select='.'/>", doc);
    assert!(streamed, "{declarations}");
    (out, CUTS.with(|n| n.get()) - before)
}

const SAY: &str = "<xsl:mode name='s' streamable='yes'/>
    <xsl:template match='/' mode='s'><top has='{has-children()}'><xsl:apply-templates mode='s'/></top></xsl:template>
    <xsl:template match='*' mode='s'><xsl:copy><xsl:attribute name='has' select='has-children(.)'/><xsl:attribute name='up' select='has-children(..)'/><xsl:apply-templates mode='s'/></xsl:copy></xsl:template>
    <xsl:template match='text()' mode='s'/>";

const SPACED: &str = "<r><e/><e></e><w> </w><w xml:space='preserve'>  </w><c> <!--x--> </c><k>t</k><n><e/></n><p xml:space='preserve'><w>
</w></p></r>";

#[test]
fn has_children_is_said_on_spines_as_white_space_is_stripped() {
    // No stripping: white space alone is a child.
    let (kept, cuts) = children_said(SAY, SPACED);
    assert_eq!(cuts, 0);
    assert_eq!(
        kept,
        "<top has=\"true\"><r has=\"true\" up=\"true\"><e has=\"false\" up=\"true\"/><e has=\"false\" up=\"true\"/><w has=\"true\" up=\"true\"/><w has=\"true\" up=\"true\"/><c has=\"true\" up=\"true\"/><k has=\"true\" up=\"true\"/><n has=\"true\" up=\"true\"><e has=\"false\" up=\"true\"/></n><p has=\"true\" up=\"true\"><w has=\"true\" up=\"true\"/></p></r></top>"
    );
    // Stripped everywhere but where xml:space='preserve' is in effect.
    let (stripped, cuts) = children_said(&format!("<xsl:strip-space elements='*'/>{SAY}"), SPACED);
    assert_eq!(cuts, 0);
    assert_eq!(
        stripped,
        "<top has=\"true\"><r has=\"true\" up=\"true\"><e has=\"false\" up=\"true\"/><e has=\"false\" up=\"true\"/><w has=\"false\" up=\"true\"/><w has=\"true\" up=\"true\"/><c has=\"true\" up=\"true\"/><k has=\"true\" up=\"true\"/><n has=\"true\" up=\"true\"><e has=\"false\" up=\"true\"/></n><p has=\"true\" up=\"true\"><w has=\"true\" up=\"true\"/></p></r></top>"
    );
    // Stripped by name, one name kept.
    let (some, _) = children_said(&format!("<xsl:strip-space elements='*'/><xsl:preserve-space elements='w'/>{SAY}"), "<r><w> </w><x> </x></r>");
    assert_eq!(some, "<top has=\"true\"><r has=\"true\" up=\"true\"><w has=\"true\" up=\"true\"/><x has=\"false\" up=\"true\"/></r></top>");
}

#[test]
fn has_children_in_a_pattern_chooses_the_rule_on_the_spine() {
    let rules = "<xsl:mode name='s' streamable='yes'/><xsl:strip-space elements='*'/>
        <xsl:template match='*[has-children()]' mode='s'><xsl:copy><xsl:apply-templates mode='s'/></xsl:copy></xsl:template>
        <xsl:template match='*[not(has-children())]' mode='s'><empty name='{name()}'/></xsl:template>";
    let (out, cuts) = children_said(rules, "<r><a> <b/> </a><c>  </c><d>x</d></r>");
    // b and c meet the rule that reads no further, so they are cut as such rules' nodes always are; the rules were
    // chosen on the spine.
    assert_eq!(cuts, 2);
    assert_eq!(out, "<r><a><empty name=\"b\"/></a><empty name=\"c\"/><d>x</d></r>");
}

#[test]
fn a_long_run_of_white_space_and_a_late_child_are_both_seen() {
    let doc = format!("<r><a>{}</a><b>{}<x/></b></r>", " ".repeat(70_000), "\n".repeat(70_000));
    let (out, _) = children_said(&format!("<xsl:strip-space elements='*'/>{SAY}"), &doc);
    assert_eq!(out, "<top has=\"true\"><r has=\"true\" up=\"true\"><a has=\"false\" up=\"true\"/><b has=\"true\" up=\"true\"><x has=\"false\" up=\"true\"/></b></r></top>");
}


#[test]
fn copies_made_of_a_cut_node_are_new_nodes() {
    let rules = "<xsl:mode name='s' streamable='yes'/>
        <xsl:template match='e' mode='s'><x self='{. is .}' copy='{copy-of(.) is .}' snap='{snapshot(.) is .}' up='{snapshot(.)/.. is ..}'/></xsl:template>";
    let (out, _) = both(rules, "<xsl:apply-templates mode='s' select='.'/>", "<r><e><f/></e></r>");
    assert_eq!(out, "<x self=\"true\" copy=\"false\" snap=\"false\" up=\"false\"/>");
}


/// The values of attribute name in out, in order.
fn attribute_values(out: &str, name: &str) -> Vec<String> {
    out.split(&format!(" {name}=\"")).skip(1).map(|rest| rest[..rest.find('"').unwrap()].to_owned()).collect()
}

#[test]
fn generate_id_gives_a_streamed_node_one_id_on_its_spine_and_in_cuts() {
    // The parent's ID taken on its spine (a shell), and seen from each child's cut (the child rule reads no further).
    let rules = "<xsl:mode name='s' streamable='yes'/>
        <xsl:template match='p' mode='s'><xsl:copy><xsl:attribute name='id' select='generate-id()'/><xsl:apply-templates mode='s'/></xsl:copy></xsl:template>
        <xsl:template match='c' mode='s'><c up='{generate-id(..)}' me='{generate-id()}' copy='{generate-id(copy-of(.))}' snap='{generate-id(snapshot(.)/..)}'/></xsl:template>";
    for streamable in ["yes", "no"] {
        let before = CUTS.with(|n| n.get());
        let (out, applies) = run(rules, &format!("<xsl:source-document href='{D}' streamable='{streamable}'><xsl:apply-templates mode='s'/></xsl:source-document>"), "<p><c><x/></c><c/><c>t</c></p>");
        if streamable == "yes" {
            assert_eq!((applies, CUTS.with(|n| n.get()) - before), (1, 3), "{out}");
        }
        let id = &attribute_values(&out, "id")[0];
        let (up, me) = (attribute_values(&out, "up"), attribute_values(&out, "me"));
        assert!(up.iter().all(|u| u == id), "{out}");
        assert!(me[0] != me[1] && me[1] != me[2] && !me.contains(id), "{out}");
        // Copies are new nodes: other IDs.
        assert!(attribute_values(&out, "copy").iter().all(|c| !me.contains(c)), "{out}");
        assert!(attribute_values(&out, "snap").iter().all(|s| s != id), "{out}");
    }
}

#[test]
fn generate_id_in_a_pattern_and_on_ancestors_streams() {
    let rules = "<xsl:mode name='s' streamable='yes'/>
        <xsl:template match='c[generate-id() != generate-id(..)]' mode='s'><n same='{generate-id(..) = generate-id(parent::node())}'/></xsl:template>";
    let (out, streamed) = both(rules, "<xsl:apply-templates mode='s'/>", "<p><c/><c><d/></c></p>");
    assert!(streamed);
    assert_eq!(out, "<n same=\"true\"/><n same=\"true\"/>");
}

#[test]
fn a_source_document_with_streamable_accumulators_streams() {
    let both = |declarations: &str, attrs: &str, apply: &str| {
        let (streamed, applies) = run(declarations, &format!("<xsl:source-document href='{D}' streamable='yes' {attrs}>{apply}</xsl:source-document>"), DOC);
        let (whole, _) = run(declarations, &format!("<xsl:source-document href='{D}' {attrs}>{apply}</xsl:source-document>"), DOC);
        assert_eq!(streamed, whole, "streamed and whole differ for {declarations}");
        (streamed, applies == 1)
    };
    let count = "<xsl:accumulator name='n' initial-value='0' streamable='yes'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";
    let depth = "<xsl:accumulator name='d' initial-value='0' streamable='yes'><xsl:accumulator-rule match='*' select='$value + 1'/><xsl:accumulator-rule match='*' phase='end' select='$value - 1'/></xsl:accumulator>";
    let rules = "<xsl:mode on-no-match='shallow-skip'/>
        <xsl:template match='item'><i id='{@id}' n='{accumulator-before(\"n\")}' d='{accumulator-before(\"d\")}'/></xsl:template>";
    let expected = "<i id=\"i1\" n=\"1\" d=\"3\"/><i id=\"i2\" n=\"2\" d=\"3\"/><i id=\"i3\" n=\"3\" d=\"3\"/>";
    assert_eq!(both(&format!("{count}{depth}{rules}"), "use-accumulators='n d'", AT), (expected.to_owned(), true));
    assert_eq!(both(&format!("{count}{depth}{rules}"), "use-accumulators='#all'", AT), (expected.to_owned(), true));
    // accumulator-after once the element's content has been read.
    let after = format!("{count}<xsl:mode on-no-match='shallow-skip' streamable='yes'/><xsl:template match='sec'><s b='{{accumulator-before(\"n\")}}'><xsl:apply-templates/><xsl:value-of select='accumulator-after(\"n\")'/></s></xsl:template><xsl:template match='item'>i</xsl:template>");
    assert_eq!(both(&after, "use-accumulators='n'", AT), ("<s b=\"0\">ii2</s><s b=\"2\">i3</s>".to_owned(), true));
    // An accumulator that does not stream is not applicable to a streamed document (as before): it is read whole.
    let unstreamed = "<xsl:accumulator name='n' initial-value='0'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";
    let only_n = format!("{unstreamed}<xsl:mode on-no-match='shallow-skip'/><xsl:template match='item'><i n='{{accumulator-before(\"n\")}}'/></xsl:template>");
    assert_eq!(run(&only_n, &format!("<xsl:source-document href='{D}' streamable='yes' use-accumulators='n'>{AT}</xsl:source-document>"), DOC), ("XTDE3362".to_owned(), 0));
}
