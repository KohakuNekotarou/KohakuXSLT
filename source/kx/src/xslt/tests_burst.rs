//! xsl:source-document streamable="yes" read as a stream (source_document::Burst): the same results as the document
//! read whole, and the shapes that are read whole after all.

use std::collections::HashMap;
use std::sync::Arc;

use super::source_document::BURSTS;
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

/// The stylesheet's initial template's output with doc served at D, and how many documents were read as a stream.
fn run(declarations: &str, body: &str, doc: &str) -> (String, usize) {
    let xsl = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:err='http://www.w3.org/2005/xqt-errors' xmlns:p='urn:p' exclude-result-prefixes='err p'>{declarations}<xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>"
    );
    let before = BURSTS.with(|n| n.get());
    let out = run_stream_dc(&xsl, None, |dc| {
        let mut resources = crate::xpath::resources::Resources::none();
        resources.resolver = Some(Arc::new(Served(HashMap::from([(D.to_owned(), doc.to_owned())]))));
        dc.resources = Arc::new(resources);
    });
    (out, BURSTS.with(|n| n.get()) - before)
}

/// body inside xsl:source-document href=D, streamed and not: the two outputs, which must be the same, and whether the
/// streamed one was read as a stream.
fn both(declarations: &str, attributes: &str, body: &str, doc: &str) -> (String, bool) {
    let (streamed, bursts) = run(declarations, &format!("<xsl:source-document href='{D}' streamable='yes' {attributes}>{body}</xsl:source-document>"), doc);
    let (whole, none) = run(declarations, &format!("<xsl:source-document href='{D}' {attributes}>{body}</xsl:source-document>"), doc);
    assert_eq!(none, 0);
    assert_eq!(streamed, whole, "streamed and whole differ for {body}");
    (streamed, bursts == 1)
}

const DOC: &str = "<doc a='1'><sec n='1'><item id='i1'>one</item><item id='i2'><b>two</b></item></sec><other/><sec n='2'><item id='i3'/></sec></doc>";

#[test]
fn copies_of_a_path_are_processed_one_by_one() {
    let body = "<xsl:for-each select='copy-of(/doc/sec/item)'><xsl:value-of select='position(), @id, string(.), exists(..)' separator=','/>;</xsl:for-each>";
    assert_eq!(both("", "", body, DOC), ("1,i1,one,false;2,i2,two,false;3,i3,,false;".to_owned(), true));
    // Relative, with a wildcard, and with fn:.
    let body = "<xsl:for-each select='fn:copy-of(*/sec)' xmlns:fn='http://www.w3.org/2005/xpath-functions'><xsl:value-of select='position(), @n, count(item)'/>;</xsl:for-each>";
    assert_eq!(both("", "", body, DOC), ("1 1 2;2 2 1;".to_owned(), true));
    // A named template that asks for no last().
    let body = "<xsl:for-each select='copy-of(//item)'><xsl:call-template name='t'/></xsl:for-each>";
    assert_eq!(both("<xsl:template name='t'><xsl:value-of select='position(), @id'/>;</xsl:template>", "", body, DOC), ("1 i1;2 i2;3 i3;".to_owned(), true));
    // Nothing selected: nothing out.
    assert_eq!(both("", "", "<xsl:for-each select='copy-of(/doc/none)'>x</xsl:for-each>", DOC), (String::new(), true));
}

#[test]
fn nested_selections_come_in_document_order() {
    let doc = "<r><x n='1'><x n='2'><y/><x n='3'/></x></x><z><x n='4'/></z></r>";
    let body = "<xsl:for-each select='copy-of(//x)'><xsl:value-of select='position(), @n, count(.//x)'/>;</xsl:for-each>";
    assert_eq!(both("", "", body, doc), ("1 1 2;2 2 1;3 3 0;4 4 0;".to_owned(), true));
    let body = "<xsl:for-each select='copy-of(//x//x)'><xsl:value-of select='@n'/>;</xsl:for-each>";
    assert_eq!(both("", "", body, doc), ("2;3;".to_owned(), true));
}

#[test]
fn snapshots_keep_their_ancestors() {
    let body = "<xsl:for-each select='snapshot(//item)'><xsl:value-of select='@id, count(ancestor::*), ../@n, /doc/@a, count(../*), root() instance of document-node()'/>;</xsl:for-each>";
    assert_eq!(both("", "", body, DOC), ("i1 2 1 1 1 true;i2 2 1 1 1 true;i3 2 2 1 1 true;".to_owned(), true));
}

#[test]
fn names_are_those_of_the_select() {
    let doc = "<p:doc xmlns:p='urn:p' xmlns='urn:d'><e>1</e><p:e>2</p:e><e>3</e></p:doc>";
    let body = "<xsl:for-each select='copy-of(/p:doc/e)' xpath-default-namespace='urn:d'><xsl:value-of select='.'/>;</xsl:for-each>";
    assert_eq!(both("", "", body, doc), ("1;3;".to_owned(), true));
    let body = "<xsl:for-each select='copy-of(//p:e)'><xsl:value-of select='., in-scope-prefixes(.)[. = \"p\"]'/>;</xsl:for-each>";
    assert_eq!(both("", "", body, doc), ("2 p;".to_owned(), true));
}

#[test]
fn other_shapes_are_read_whole() {
    let each = |select: &str| format!("<xsl:for-each select='{select}'><xsl:value-of select='@id'/>;</xsl:for-each>");
    // last() in the body, or a named template that asks for it.
    assert!(!both("", "", "<xsl:for-each select='copy-of(//item)'><xsl:value-of select='last()'/></xsl:for-each>", DOC).1);
    assert!(!both("<xsl:template name='t'><xsl:value-of select='last()'/></xsl:template>", "", "<xsl:for-each select='copy-of(//item)'><xsl:call-template name='t'/></xsl:for-each>", DOC).1);
    // A predicate, an attribute step, another function, a sort, more than the for-each.
    for select in ["copy-of(//item[1])", "copy-of(//item/@id)", "data(//item)"] {
        assert!(!both("", "", &each(select), DOC).1, "{select}");
    }
    assert!(!both("", "", "<xsl:for-each select='copy-of(//item)'><xsl:sort select='@id' order='descending'/><xsl:value-of select='@id'/></xsl:for-each>", DOC).1);
    assert!(!both("", "", &format!("{}<x/>", each("copy-of(//item)")), DOC).1);
    // An accumulator that does not stream applicable.
    let accumulator = "<xsl:accumulator name='c' initial-value='0'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";
    assert!(!both(accumulator, "use-accumulators='c'", &each("copy-of(//item)"), DOC).1);
}

#[test]
fn whitespace_is_stripped_as_from_the_whole_document() {
    let doc = "<r>\n <s xml:space='preserve'> <i> </i> <k> <i> </i> </k></s>\n <s> <i> </i> <k xml:space='preserve'> <i> </i> </k> </s></r>";
    let body = "<xsl:for-each select='copy-of(//i)'><xsl:value-of select='position(), count(text())'/>;</xsl:for-each>";
    for (declarations, expected) in [("", "1 1;2 1;3 1;4 1;"), ("<xsl:strip-space elements='*'/>", "1 1;2 1;3 0;4 1;"), ("<xsl:strip-space elements='*'/><xsl:preserve-space elements='i'/>", "1 1;2 1;3 1;4 1;")] {
        assert_eq!(both(declarations, "", body, doc), (expected.to_owned(), true), "{declarations}");
    }
    let body = "<xsl:for-each select='copy-of(/r/s)'><xsl:value-of select='count(.//text())'/>;</xsl:for-each>";
    assert_eq!(both("<xsl:strip-space elements='*'/>", "", body, doc), ("6;3;".to_owned(), true));
}

#[test]
fn a_bad_document_is_fodc0002() {
    let body = "<xsl:for-each select='copy-of(//item)'><xsl:value-of select='@id'/></xsl:for-each>";
    let caught = format!("<xsl:try><xsl:source-document href='{D}' streamable='yes'>{body}</xsl:source-document><xsl:catch select='local-name-from-QName($err:code)'/></xsl:try>");
    assert_eq!(run("", &caught, "<doc><item id='a'/><item id='b'></doc>"), ("FODC0002".to_owned(), 1));
    let missing = caught.replace(D, "http://example.com/none.xml");
    assert_eq!(run("", &missing, DOC).0, "FODC0002");
}

#[test]
fn bursts_give_the_accumulators_their_values() {
    let accumulators = "<xsl:accumulator name='n' initial-value='0' streamable='yes'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";
    let body = "<xsl:for-each select='copy-of(//sec)'><xsl:value-of select='accumulator-before(\"n\"), accumulator-after(\"n\"), item ! accumulator-before(\"n\")'/>;</xsl:for-each>";
    assert_eq!(both(accumulators, "use-accumulators='n'", body, DOC), ("0 2 1 2;2 3 3;".to_owned(), true));
}
