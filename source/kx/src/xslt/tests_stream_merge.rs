//! xsl:merge with merge sources read as a stream (stream_merge): the same groups as the inputs read whole, and the
//! shapes that are read whole after all.

use std::collections::HashMap;
use std::sync::Arc;

use super::stream_merge::MERGES;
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

const A: &str = "http://example.com/a.xml";
const B: &str = "http://example.com/b.xml";
const C: &str = "http://example.com/c.xml";

const LOG_A: &str = "<log><day n='1'><e t='1' v='a1'/><e t='3' v='a3'/></day><day n='2'><e t='3' v='a3b'/><e t='7' v='a7'/></day></log>";
const LOG_B: &str = "<events><e t='2' v='b2'/><e t='3' v='b3'/><x/><e t='9' v='b9'/></events>";
const LOG_C: &str = "<events><e t='0' v='c0'/><e t='3' v='c3'/></events>";

/// The initial template's output with the three logs served, and how many merges read an input as a stream.
fn run(body: &str, resolver: bool) -> (String, usize) {
    run_with("", body, resolver)
}

/// As run, the stylesheet's other children declarations.
fn run_with(declarations: &str, body: &str, resolver: bool) -> (String, usize) {
    let xsl = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:err='http://www.w3.org/2005/xqt-errors' exclude-result-prefixes='err'>{declarations}<xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>"
    );
    let before = MERGES.with(|n| n.get());
    let out = run_stream_dc(&xsl, None, |dc| {
        if resolver {
            let mut resources = crate::xpath::resources::Resources::none();
            resources.resolver = Some(Arc::new(Served(HashMap::from([(A.to_owned(), LOG_A.to_owned()), (B.to_owned(), LOG_B.to_owned()), (C.to_owned(), LOG_C.to_owned())]))));
            dc.resources = Arc::new(resources);
        }
    });
    (out, MERGES.with(|n| n.get()) - before)
}

/// The merge, its sources' streamable attributes as given and all "no": the two outputs, which must be the same, and
/// whether the first read an input as a stream.
fn both(body: &str) -> (String, bool) {
    let (streamed, merges) = run(body, true);
    let (whole, none) = run(&body.replace("streamable='yes'", "streamable='no'"), true);
    assert_eq!(none, 0);
    assert_eq!(streamed, whole, "streamed and whole differ for {body}");
    (streamed, merges == 1)
}

fn merge(sources: &str, action: &str) -> String {
    format!("<xsl:merge>{sources}<xsl:merge-action>{action}</xsl:merge-action></xsl:merge>")
}

const KEY: &str = "<xsl:merge-key select='xs:integer(@t)' xmlns:xs='http://www.w3.org/2001/XMLSchema'/>";

#[test]
fn streamed_inputs_merge_as_read_whole() {
    let a = format!("<xsl:merge-source name='a' for-each-source=\"'{A}'\" select='/log/day/e' streamable='yes'>{KEY}</xsl:merge-source>");
    let b = format!("<xsl:merge-source name='b' for-each-source=\"'{B}'\" select='events/e' streamable='yes'>{KEY}</xsl:merge-source>");
    let action = "<xsl:value-of select=\"position(), current-merge-key(), current-merge-group('a') ! @v, '|', current-merge-group('b') ! @v, @v\"/>;";
    let expected = "1 1 a1 | a1;2 2 | b2 b2;3 3 a3 a3b | b3 a3;4 7 a7 | a7;5 9 | b9 b9;";
    assert_eq!(both(&merge(&format!("{a}{b}"), action)), (expected.to_owned(), true));
    // One source over two documents: equal keys by source, then by document, then as read.
    let ac = format!("<xsl:merge-source name='a' for-each-source=\"'{C}', '{A}'\" select='//e' streamable='yes'>{KEY}</xsl:merge-source>");
    let action = "<xsl:value-of select='current-merge-group() ! @v' separator=','/>;";
    assert_eq!(both(&merge(&format!("{b}{ac}"), action)), ("c0;a1;b2;b3,c3,a3,a3b;a7;b9;".to_owned(), true));
}

#[test]
fn a_streamed_input_merges_with_one_read_whole() {
    let a = format!("<xsl:merge-source for-each-source=\"'{A}'\" select='/log/day/e' streamable='yes'>{KEY}</xsl:merge-source>");
    let n = "<xsl:merge-source for-each-item='1' select='4, 3, 1' sort-before-merge='yes'><xsl:merge-key select='.'/></xsl:merge-source>";
    let action = "<xsl:value-of select='current-merge-key(), count(current-merge-group())'/>;";
    assert_eq!(both(&merge(&format!("{a}{n}"), action)), ("1 2;3 3;4 1;7 1;".to_owned(), true));
}

#[test]
fn streamed_items_are_snapshots() {
    // Section 15.4: whether read as a stream or whole, each item is a snapshot - its ancestors, not their other
    // children.
    let a = format!("<xsl:merge-source for-each-source=\"'{A}'\" select='/log/day/e' streamable='yes'>{KEY}</xsl:merge-source>");
    let action = "<xsl:value-of select='@v, ../@n, count(../*), count(/log/day)'/>;";
    let expected = "a1 1 1 1;a3 1 1 1;a7 2 1 1;";
    assert_eq!(run(&merge(&a, action), true), (expected.to_owned(), 1));
    // Read whole (a select with a predicate): snapshots all the same.
    let whole = format!("<xsl:merge-source for-each-source=\"'{A}'\" select='/log/day/e[@t]' streamable='yes'>{KEY}</xsl:merge-source>");
    assert_eq!(run(&merge(&whole, action), true), (expected.to_owned(), 0));
    // The cut of a path of child steps is the snapshot itself: the same documents' properties.
    let action = "<xsl:value-of select='document-uri(/), base-uri(.), base-uri(/), name(/*), count(/*/*), count(/*/@*), has-children(/)'/>;";
    let (streamed, merges) = run(&merge(&a, action), true);
    assert_eq!((run(&merge(&whole, action), true).0, merges), (streamed, 1));
}

#[test]
fn nested_selections_come_in_document_order() {
    let doc_a = "http://example.com/a.xml";
    let a = format!("<xsl:merge-source for-each-source=\"'{doc_a}'\" select='//*[@t]' streamable='yes'>{KEY}</xsl:merge-source>");
    // //*[@t] has a predicate: read whole.
    assert_eq!(run(&merge(&a, "<xsl:value-of select='@v'/>;"), true), ("a1;a3;a7;".to_owned(), 0));
    let doc = "<r><x t='1'><x t='2'><y/><x t='3'/></x></x><z><x t='4'/></z></r>";
    let xsl = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'>{}</xsl:template></xsl:stylesheet>",
        merge(&format!("<xsl:merge-source for-each-source=\"'{doc_a}'\" select='//x' streamable='yes'>{KEY}</xsl:merge-source>"), "<xsl:value-of select='@t, count(.//x), count(../*)'/>;")
    );
    let before = MERGES.with(|n| n.get());
    let out = run_stream_dc(&xsl, None, |dc| {
        let mut resources = crate::xpath::resources::Resources::none();
        resources.resolver = Some(Arc::new(Served(HashMap::from([(doc_a.to_owned(), doc.to_owned())]))));
        dc.resources = Arc::new(resources);
    });
    assert_eq!((out.as_str(), MERGES.with(|n| n.get()) - before), ("1 2 1;2 1 1;3 0 1;4 0 1;", 1));
}

#[test]
fn errors_in_a_streamed_input() {
    // Out of order (XTDE2220): keys 2, 3, 9 under order='descending'.
    let rev = format!("<xsl:merge-source for-each-source=\"'{B}'\" select='events/e' streamable='yes'><xsl:merge-key select='xs:integer(@t)' order='descending' xmlns:xs='http://www.w3.org/2001/XMLSchema'/></xsl:merge-source>");
    let caught = |m: &str| format!("<xsl:try>{m}<xsl:catch select='local-name-from-QName($err:code)'/></xsl:try>");
    assert_eq!(run(&caught(&merge(&rev, "<xsl:value-of select='@v'/>;")), true), ("XTDE2220".to_owned(), 1));
    // Keys that do not compare (XTTE2230): a number, then a string.
    let mixed = format!("<xsl:merge-source for-each-source=\"'{B}'\" select='events/*' streamable='yes'><xsl:merge-key select=\"if (@t) then xs:integer(@t) else 'x'\" xmlns:xs='http://www.w3.org/2001/XMLSchema'/></xsl:merge-source>");
    assert_eq!(run(&caught(&merge(&mixed, "<xsl:value-of select='@v'/>;")), true), ("XTTE2230".to_owned(), 1));
    // A document that is not served (FODC0002).
    let missing = format!("<xsl:merge-source for-each-source=\"'http://example.com/none.xml'\" select='events/e' streamable='yes'>{KEY}</xsl:merge-source>");
    assert_eq!(run(&caught(&merge(&missing, "<xsl:value-of select='@v'/>;")), true).0, "FODC0002");
}

#[test]
fn shapes_read_whole() {
    let a = |extra: &str| format!("<xsl:merge-source for-each-source=\"'{A}'\" select='/log/day/e' streamable='yes' {extra}>{KEY}</xsl:merge-source>");
    // last() in the action: the number of groups is needed.
    assert_eq!(run(&merge(&a(""), "<xsl:value-of select='position(), last()'/>;"), true), ("1 3;2 3;3 3;".to_owned(), 0));
    // sort-before-merge.
    assert_eq!(run(&merge(&a("sort-before-merge='yes'"), "<xsl:value-of select='@t'/>;"), true), ("1;3;7;".to_owned(), 0));
    // No resolver: read whole (and fn:doc cannot read it either).
    assert_eq!(run(&format!("<xsl:try>{}<xsl:catch select='local-name-from-QName($err:code)'/></xsl:try>", merge(&a(""), "x")), false), ("FODC0002".to_owned(), 0));
}

#[test]
fn streamed_inputs_give_the_accumulators_their_values() {
    let accumulators = "<xsl:accumulator name='n' initial-value='0' streamable='yes'><xsl:accumulator-rule match='e' select='$value + 1'/></xsl:accumulator>
        <xsl:accumulator name='d' initial-value='()' streamable='yes'><xsl:accumulator-rule match='day' select='string(@n)'/></xsl:accumulator>";
    let a = format!("<xsl:merge-source name='a' for-each-source=\"'{A}'\" select='/log/day/e' streamable='yes' use-accumulators='n d'>{KEY}</xsl:merge-source>");
    let b = format!("<xsl:merge-source name='b' for-each-source=\"'{B}'\" select='events/e' streamable='yes' use-accumulators='n'>{KEY}</xsl:merge-source>");
    let action = "<xsl:value-of select=\"current-merge-key(), current-merge-group('a') ! (accumulator-before('n'), accumulator-before('d')), '|', current-merge-group('b') ! accumulator-after('n')\"/>;";
    let body = merge(&format!("{a}{b}"), action);
    let both = |body: &str| {
        let (streamed, merges) = run_with(accumulators, body, true);
        let (whole, _) = run_with(accumulators, &body.replace("streamable='yes'", "streamable='no'"), true);
        assert_eq!(streamed, whole, "streamed and whole differ for {body}");
        (streamed, merges == 1)
    };
    let expected = "1 1 1 |;2 | 1;3 2 1 3 2 | 2;7 4 2 |;9 | 3;";
    assert_eq!(both(&body), (expected.to_owned(), true));
    // An accumulator that does not stream is not applicable to a source read as a stream (as before): it is read whole.
    let unstreamed = accumulators.replace("name='d' initial-value='()' streamable='yes'", "name='d' initial-value='()'");
    assert_eq!(run_with(&unstreamed, &body, true).0, "XTDE3362");
}
