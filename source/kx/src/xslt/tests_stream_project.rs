//! xsl:source-document streamable="yes" evaluated on a projection of the document read as a stream, or with its
//! aggregates folded as the stream is read (source_document's third and fourth shapes, stream_project): the same
//! results as the document read whole, and the contents that read it whole after all.

use std::collections::HashMap;
use std::sync::Arc;

use super::source_document::{EACHES, FOLDS, FORKS, PROJECTIONS};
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

const DOC: &str = "<doc a='1'>\n <sec n='1'><item id='i1'>one</item><item id='i2'><b>two</b></item></sec>\n <other/>\n <sec n='2'><item id='i3'/><note><item id='i4'>four</item></note></sec>\n</doc>";

/// How a streamable xsl:source-document's document was read.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Read {
    Whole,
    Projected,
    Folded,
    Each,
    Fork,
}

/// The initial template's output (body in it, the stylesheet's other children declarations) with doc served at D,
/// and how many documents were read into a projection and folded.
fn run(declarations: &str, body: &str, doc: &str) -> (String, usize, usize, usize) {
    let xsl = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:p='urn:p' exclude-result-prefixes='p'>{declarations}<xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>");
    let before = (PROJECTIONS.with(|n| n.get()), FOLDS.with(|n| n.get()), EACHES.with(|n| n.get()) + 100 * FORKS.with(|n| n.get()));
    let out = run_stream_dc(&xsl, None, |dc| {
        let mut resources = crate::xpath::resources::Resources::none();
        resources.resolver = Some(Arc::new(Served(HashMap::from([(D.to_owned(), doc.to_owned())]))));
        dc.resources = Arc::new(resources);
    });
    (out, PROJECTIONS.with(|n| n.get()) - before.0, FOLDS.with(|n| n.get()) - before.1, EACHES.with(|n| n.get()) + 100 * FORKS.with(|n| n.get()) - before.2)
}

/// content inside xsl:source-document href=D, streamed and not: the output, which must be the same both ways, and
/// how the streamed one read the document.
fn read_with(declarations: &str, content: &str, doc: &str) -> (String, Read) {
    read_using(declarations, "", content, doc)
}

/// As read_with, the xsl:source-document given attributes too.
fn read_using(declarations: &str, attributes: &str, content: &str, doc: &str) -> (String, Read) {
    let (streamed, projections, folds, eaches) = run(declarations, &format!("<xsl:source-document href='{D}' streamable='yes' {attributes}>{content}</xsl:source-document>"), doc);
    let (whole, none, nothing, nil) = run(declarations, &format!("<xsl:source-document href='{D}' {attributes}>{content}</xsl:source-document>"), doc);
    assert_eq!((none, nothing, nil), (0, 0, 0));
    assert_eq!(streamed, whole, "streamed and whole differ for {content}");
    let read = match (projections, folds, eaches) {
        (0, 0, 0) => Read::Whole,
        (1, 0, 0) => Read::Projected,
        (0, 1, 0) => Read::Folded,
        (0, 0, 1) => Read::Each,
        (0, 0, 100) => Read::Fork,
        other => panic!("{other:?} for {content}"),
    };
    (streamed, read)
}

/// As read_with: whether the streamed one was read as a stream (into a projection, or folded).
fn both_with(declarations: &str, content: &str, doc: &str) -> (String, bool) {
    let (out, read) = read_with(declarations, content, doc);
    (out, read != Read::Whole)
}

fn both(content: &str) -> (String, bool) {
    both_with("", content, DOC)
}

#[test]
fn values_over_paths_down_are_read_from_a_projection() {
    for (content, expected) in [
        ("<out><xsl:value-of select='count(/doc/sec/item)'/></out>", "<out>3</out>"),
        ("<xsl:value-of select='count(//item)'/>", "4"),
        ("<xsl:value-of select='sum(//item/string-length(.))'/>", "10"),
        ("<xsl:value-of select='string-join(//item/@id, \",\")'/>", "i1,i2,i3,i4"),
        ("<xsl:value-of select='string-join(/descendant::item!@id, \",\")'/>", "i1,i2,i3,i4"),
        ("<xsl:value-of select='doc/@a'/>", "1"),
        ("<xsl:copy-of select='doc/sec[@n=2]'/>", "<sec n=\"2\"><item id=\"i3\"/><note><item id=\"i4\">four</item></note></sec>"),
        ("<xsl:copy-of select='/doc/sec/item[1]'/>", "<item id=\"i1\">one</item><item id=\"i3\"/>"),
        ("<xsl:copy-of select='//item[position() = 2]'/>", "<item id=\"i2\"><b>two</b></item>"),
        ("<xsl:value-of select='doc/sec/item[2]/b'/>", "two"),
        ("<xsl:value-of select='doc/sec[2]/item/@id'/>", "i3"),
        // A predicate that looks below: the elements it filters are kept whole.
        ("<xsl:value-of select='count(doc/sec[item]/note)'/>", "1"),
        ("<xsl:value-of select='doc/*[2]/name()'/>", "other"),
        ("<xsl:value-of select='exists(doc/other), empty(doc/none)'/>", "true true"),
        ("<xsl:value-of select='//*:item[b]/@id'/>", "i2"),
        ("<xsl:value-of select='doc/sec/item/b/text()'/>", "two"),
        ("<xsl:value-of select='doc/sec/item/../@n'/>", "1 2"),
        ("<xsl:value-of select='(doc/sec/item)[3]/@id'/>", "i3"),
        // fn:trace gives its items unchanged (xslt30-test sf-trace-030, 031).
        ("<xsl:value-of select='string-join(trace(doc/sec/item/ancestor::*, \"t\") ! name(), \",\")'/>", "doc,sec,sec"),
        ("<out n='{count(doc/sec)}'>{doc/other/name()}</out>", "<out n=\"2\">{doc/other/name()}</out>"),
    ] {
        assert_eq!(both(content), (expected.to_owned(), true), "{content}");
    }
}

#[test]
fn instructions_that_only_evaluate_and_build_are_run_on_the_projection() {
    let for_each = "<list><xsl:for-each select='doc/sec/item'><xsl:sort select='@id' order='descending'/><i p='{position()}' n='{../@n}' depth='{count(ancestor::*)}'><xsl:value-of select='.'/></i></xsl:for-each></list>";
    let expected = "<list><i p=\"1\" n=\"2\" depth=\"2\"/><i p=\"2\" n=\"1\" depth=\"2\">two</i><i p=\"3\" n=\"1\" depth=\"2\">one</i></list>";
    assert_eq!(both(for_each), (expected.to_owned(), true));
    let variables = "<xsl:variable name='s' select='doc/sec'/><xsl:variable name='n' as='xs:integer' select='count($s/item)' xmlns:xs='http://www.w3.org/2001/XMLSchema'/><xsl:choose><xsl:when test='$n gt 2'><many n='{$n}'/></xsl:when><xsl:otherwise><few/></xsl:otherwise></xsl:choose><xsl:if test='doc/other'><xsl:element name='e{count(//item)}'><xsl:attribute name='a' select='doc/@a'/></xsl:element></xsl:if>";
    assert_eq!(both(variables), ("<many n=\"3\"/><e4 a=\"1\"/>".to_owned(), true));
    let wrappers = "<out><xsl:where-populated><w><xsl:sequence select='doc/none'/></w></xsl:where-populated><xsl:on-empty>none</xsl:on-empty></out>";
    assert_eq!(both(wrappers), ("<out>none</out>".to_owned(), true));
    let tried = "<xsl:try><xsl:value-of select='xs:integer(doc/sec[1]/item[1])' xmlns:xs='http://www.w3.org/2001/XMLSchema'/><xsl:catch><caught/></xsl:catch></xsl:try>";
    assert_eq!(both(tried), ("<caught/>".to_owned(), true));
}

#[test]
fn the_document_node_s_uris_are_as_in_the_whole_document() {
    // xslt30-test si-choose-009, si-on-empty-025.
    for (content, expected, read) in [
        ("<xsl:choose><xsl:when test='document-uri(.) = \"x\"'><no/></xsl:when><xsl:when test='.//b'><yes/></xsl:when></xsl:choose>", "<yes/>", Read::Projected),
        ("<xsl:value-of select='document-uri(/), base-uri(), base-uri(.), ends-with(document-uri(), \"d.xml\") and exists(doc/sec)'/>", "http://example.com/d.xml http://example.com/d.xml http://example.com/d.xml true", Read::Projected),
        ("<xsl:value-of select='document-uri(.)'/>|<xsl:value-of select='count(//item)'/>", "http://example.com/d.xml|4", Read::Folded),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), read), "{content}");
    }
    // An element's, or the document-uri of what a path selects: read whole.
    for content in ["<xsl:value-of select='base-uri(doc)'/>", "<xsl:value-of select='doc/document-uri(.)'/>", "<xsl:value-of select='doc ! base-uri()'/>"] {
        assert_eq!(read_with("", content, DOC).1, Read::Whole, "{content}");
    }
}

#[test]
fn names_and_whitespace_are_as_in_the_whole_document() {
    let doc = "<p:doc xmlns:p='urn:p' xmlns:q='urn:q'>\n <p:x q:a='1'> 1 </p:x>\n <x/>\n <p:x xml:space='preserve'> <p:y/> </p:x>\n</p:doc>";
    assert_eq!(both_with("", "<xsl:value-of select='count(/p:doc/p:x)'/>", doc), ("2".to_owned(), true));
    assert!(both_with("<xsl:strip-space elements='*'/>", "<xsl:copy-of select='/p:doc/p:x'/>", doc).1);
    assert_eq!(both_with("<xsl:strip-space elements='*'/>", "<xsl:value-of select='count(/p:doc/p:x/node())'/>", doc), ("4".to_owned(), true));
    assert_eq!(both_with("", "<xsl:value-of select='count(/*:doc/x)'/>", doc), ("1".to_owned(), true));
}

#[test]
fn other_contents_are_read_whole() {
    for content in [
        // The document node itself, or what defaults to it.
        "<xsl:value-of select='.'/>",
        "<xsl:value-of select='string()'/>",
        "<xsl:copy-of select='/'/>",
        "<xsl:value-of select='count(/)'/>",
        "<xsl:value-of select='has-children()'/>",
        // What tells the projection from the document.
        "<xsl:value-of select='path(doc/sec[2])'/>",
        "<xsl:value-of select='root(doc) is /'/>",
        "<xsl:value-of select='doc/sec[1] is doc/sec[1]'/>",
        // Beside, or up to what is not kept whole.
        "<xsl:value-of select='count(doc/sec/preceding-sibling::*)'/>",
        "<xsl:value-of select='string-join(doc/sec/.. ! string())'/>",
        "<xsl:value-of select='count(doc/sec[1]/following::item)'/>",
        "<xsl:value-of select='count(//text()[ancestor::b])'/>",
        "<xsl:value-of select='doc/sec[last()]/@n'/>",
        "<xsl:copy-of select='//item[last()]'/>",
        // Inside a for-each, the document again.
        "<xsl:for-each select='doc/sec'><xsl:value-of select='count(/doc/other)'/></xsl:for-each>",
        "<xsl:for-each select='doc/sec'><xsl:value-of select='last()'/></xsl:for-each>",
        // Instructions this cannot see into, or rules that look beside their node.
        "<xsl:apply-templates select='doc/sec/item' mode='m'/><xsl:value-of select='count(//item)'/>",
        "<xsl:call-template name='t'/><xsl:value-of select='count(//item)'/>",
        "<xsl:number value='count(//item)'/>",
        "<out xsl:use-attribute-sets='s'><xsl:value-of select='count(//item)'/></out>",
    ] {
        let declarations = "<xsl:template name='t'>t</xsl:template><xsl:template match='*' mode='m'><xsl:value-of select='count(preceding-sibling::*)'/></xsl:template><xsl:attribute-set name='s'><xsl:attribute name='a' select='1'/></xsl:attribute-set>";
        assert!(!both_with(declarations, content, DOC).1, "{content}");
    }
}

#[test]
fn generate_id_of_projected_nodes_is_the_streamed_nodes_id() {
    // The projection's nodes carry the streamed nodes' identities: one node, one ID; two nodes, two.
    let content = "<xsl:value-of select='generate-id(doc) = generate-id(doc), generate-id(doc/sec[1]) = generate-id(doc/sec[2]), generate-id(doc/sec[1]/item[1]) = generate-id((doc/sec/item)[1])'/>";
    assert_eq!(both_with("", content, DOC), ("true false true".to_owned(), true));
}

#[test]
fn aggregates_over_paths_down_are_folded_as_the_stream_is_read() {
    for (content, expected) in [
        ("<out><xsl:value-of select='count(/doc/sec/item)'/></out>", "<out>3</out>"),
        ("<xsl:value-of select='count(//item)'/>", "4"),
        ("<xsl:value-of select='fn:count(//item)' xmlns:fn='http://www.w3.org/2005/xpath-functions'/>", "4"),
        ("<xsl:value-of select='count(//item/@id)'/>", "4"),
        ("<xsl:value-of select='count(doc/sec/item/b)'/>", "1"),
        ("<xsl:value-of select='sum(//item/string-length(.))'/>", "10"),
        ("<xsl:value-of select='sum(doc/sec/@n)'/>", "3"),
        ("<xsl:value-of select='sum(doc/none)'/>", "0"),
        ("<xsl:value-of select='avg(doc/sec/@n)'/>", "1.5"),
        ("<xsl:value-of select='avg(//item/string-length(.))'/>", "2.5"),
        ("<out><xsl:sequence select='avg(doc/none)'/></out>", "<out/>"),
        ("<xsl:value-of select='min(//item/string-length(.))'/>", "0"),
        ("<xsl:value-of select='max(//item/@id/string())'/>", "i4"),
        ("<xsl:value-of select='min(doc/sec/@n)'/>", "1"),
        ("<out><xsl:sequence select='max(doc/none)'/></out>", "<out/>"),
        ("<xsl:value-of select='exists(doc/other)'/>", "true"),
        ("<xsl:value-of select='exists(doc/none)'/>", "false"),
        ("<xsl:value-of select='empty(//item[b])'/>", "false"),
        ("<xsl:value-of select='empty(//item[@id = \"i9\"])'/>", "true"),
        // The last element step's predicate looks below; those before it at names and attributes.
        ("<xsl:value-of select='count(doc/sec[@n = 2]/item)'/>", "1"),
        ("<xsl:value-of select='count(doc/sec/item[not(b)])'/>", "2"),
        ("<xsl:value-of select='count(//item[starts-with(@id, \"i\")])'/>", "4"),
        ("<xsl:value-of select='sum(//item/(string-length(@id) * 2))'/>", "16"),
        // Several in one content, with what builds around them.
        ("<r n='x'><xsl:value-of select='count(//item)'/>/<xsl:value-of select='sum(doc/sec/@n)'/><xsl:if test='true()'><xsl:sequence select='max(doc/sec/@n)'/></xsl:if></r>", "<r n=\"x\">4/32</r>"),
        ("<xsl:value-of select='count(//item)' separator='-'/><xsl:text>|</xsl:text><xsl:sequence select='exists(//b)'/>", "4|true"),
        ("<xsl:variable name='v'><xsl:value-of select='count(//item)'/></xsl:variable><xsl:value-of select='$v + 1'/>", "5"),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), Read::Folded), "{content}");
    }
}

#[test]
fn folds_give_the_errors_and_types_the_whole_document_gives() {
    let doc = "<doc><v>1</v><v>2.5</v><w>x</w><d>2</d><d>3</d></doc>";
    for (content, expected) in [
        ("<xsl:value-of select='sum(doc/v)'/>", "3.5"),
        ("<xsl:value-of select='avg(doc/d)'/>", "2.5"),
        ("<xsl:value-of select='sum(doc/d/xs:integer(.))' xmlns:xs='http://www.w3.org/2001/XMLSchema'/>", "5"),
        ("<xsl:value-of select='avg(doc/d/xs:integer(.))' xmlns:xs='http://www.w3.org/2001/XMLSchema'/>", "2.5"),
        ("<xsl:value-of select='sum(doc/d/xs:dayTimeDuration(concat(\"PT\", ., \"S\")))' xmlns:xs='http://www.w3.org/2001/XMLSchema'/>", "PT5S"),
        ("<xsl:value-of select='avg(doc/d/xs:dayTimeDuration(concat(\"PT\", ., \"S\")))' xmlns:xs='http://www.w3.org/2001/XMLSchema'/>", "PT2.5S"),
        ("<xsl:value-of select='max(doc/*/string())'/>", "x"),
        ("<xsl:try><xsl:value-of select='sum(doc/*)'/><xsl:catch><xsl:value-of select='$err:code' xmlns:err='http://www.w3.org/2005/xqt-errors'/></xsl:catch></xsl:try>", "err:FORG0001"),
    ] {
        let (out, read) = read_with("", content, doc);
        assert_eq!(out, expected, "{content}");
        assert_eq!(read, Read::Folded, "{content}");
    }
    let (streamed, _, folds, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'><xsl:value-of select='sum(doc/*)'/></xsl:source-document>"), doc);
    assert_eq!(folds, 1);
    assert!(streamed.contains("FORG0001"), "{streamed}");
    // An error raised in folding is raised where the instruction is, if it is evaluated.
    let skipped = "<xsl:if test='false()'><xsl:value-of select='sum(doc/*)'/></xsl:if><xsl:value-of select='count(doc/v)'/>";
    assert_eq!(read_with("", skipped, doc), ("2".to_owned(), Read::Folded));
}

#[test]
fn a_fold_whose_values_are_known_stops_reading() {
    // exists() and empty() are known at their first item: the rest is not read, so a malformed part past it goes
    // unreported (chapter 2, streamed validation). Read whole, the document is an error.
    let broken = "<doc><a/><b/><oops></doc>";
    for (content, expected) in [
        ("<xsl:value-of select='exists(doc/a)'/>", "true"),
        ("<xsl:value-of select='empty(//b)'/>", "false"),
        ("<xsl:value-of select='exists(doc/a)'/>|<xsl:value-of select='empty(doc/b)'/>", "true|false"),
    ] {
        let (streamed, _, folds, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
        let (whole, _, _, _) = run("", &format!("<xsl:source-document href='{D}'>{content}</xsl:source-document>"), broken);
        assert_eq!((streamed.as_str(), folds), (expected, 1), "{content}");
        assert!(whole.contains("FODC0002"), "{whole}");
    }
    // A value not yet known keeps the reading going: count(), sum() and the like, and exists() or empty() with no
    // item found yet.
    for content in ["<xsl:value-of select='exists(doc/a)'/><xsl:value-of select='count(doc/b)'/>", "<xsl:value-of select='exists(doc/c)'/>", "<xsl:value-of select='empty(doc/c)'/>"] {
        let (streamed, _, folds, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
        assert_eq!(folds, 1, "{content}");
        assert!(streamed.contains("FODC0002"), "{content}: {streamed}");
    }
}

#[test]
fn aggregates_over_leaves_are_folded_at_each_leaf() {
    let doc = "<doc>\n <a>7<b>y</b><!--c--></a>7\n <c> </c><?p x?>\n</doc>";
    for (declarations, content, expected) in [
        ("", "<xsl:value-of select='count(//text())'/>", "6"),
        ("<xsl:strip-space elements='*'/>", "<xsl:value-of select='count(//text())'/>", "3"),
        ("", "<xsl:value-of select='count(.//text()[normalize-space()])'/>", "3"),
        ("", "<xsl:value-of select='exists(//text())'/>", "true"),
        ("", "<xsl:value-of select='sum(//text()[. = \"7\"])'/>", "7"),
        ("", "<xsl:value-of select='empty(//comment())'/>|<xsl:value-of select='count(//comment())'/>", "false|1"),
        ("", "<xsl:value-of select='count(//processing-instruction(p))'/>", "1"),
    ] {
        assert_eq!(read_with(declarations, content, doc), (expected.to_owned(), Read::Folded), "{content}");
    }
    // exists() stops at the first leaf: a malformed part past it goes unreported.
    let broken = "<doc><a>x</a><oops></doc>";
    let (streamed, _, folds, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'><xsl:value-of select='exists(//text())'/></xsl:source-document>"), broken);
    assert_eq!((streamed.as_str(), folds), ("true", 1));
    // Leaves and elements are not folded together, nor leaves of two kinds.
    for content in ["<xsl:value-of select='count(//text())'/><xsl:value-of select='count(//b)'/>", "<xsl:value-of select='count(//text())'/><xsl:value-of select='count(//comment())'/>"] {
        let (out, read) = read_with("", content, doc);
        assert_ne!(read, Read::Folded, "{content}");
        assert!(!out.is_empty(), "{content}");
    }
}

#[test]
fn aggregates_over_unions_of_nodes_are_folded_at_each_node() {
    let doc = "<doc>\n <a>7<b>y</b><!--c--></a>7\n <c> </c><?p x?>\n</doc>";
    for (declarations, content, expected) in [
        // xslt30-test sf-count-010, sf-boolean-010 and the like: a crawling union.
        ("", "<xsl:value-of select='count(.//* | .//text())'/>", "10"),
        ("<xsl:strip-space elements='*'/>", "<xsl:value-of select='count(//node())'/>", "9"),
        ("", "<xsl:value-of select='count(//b | //c)'/>", "2"),
        ("", "<xsl:value-of select='boolean(//* | //comment())'/>", "true"),
        ("", "<xsl:value-of select='not(//b | //text())'/>", "false"),
        ("", "<xsl:value-of select='empty(//comment() | //processing-instruction())'/>", "false"),
        ("", "<xsl:value-of select='exists(//x | //y)'/>", "false"),
        // xslt30-test sx-instance-of-001 and 010.
        ("", "<xsl:value-of select='(.//node()) instance of element()*'/>", "false"),
        ("", "<xsl:value-of select='(//* | //comment()) instance of node()+'/>", "true"),
        ("", "<xsl:value-of select='(//b | //c) instance of element()+'/>", "true"),
        ("", "<xsl:value-of select='//text() instance of text()?'/>", "false"),
        ("", "<xsl:value-of select='//b instance of element(b)'/>", "true"),
    ] {
        assert_eq!(read_with(declarations, content, doc), (expected.to_owned(), Read::Folded), "{content}");
    }
    // exists() stops at the first node: a malformed part past it goes unreported.
    let broken = "<doc><a>x</a><oops></doc>";
    let (streamed, _, folds, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'><xsl:value-of select='exists(//x | //text())'/></xsl:source-document>"), broken);
    assert_eq!((streamed.as_str(), folds), ("true", 1));
    // A predicate in the union, atomic values, or a union beside a fold of another kind.
    for content in [
        "<xsl:value-of select='count(//*[b] | //text())'/>",
        "<xsl:value-of select='boolean(//a/string())'/>",
        "<xsl:value-of select='count(//b | //text())'/><xsl:value-of select='count(//text())'/>",
    ] {
        let (out, read) = read_with("", content, doc);
        assert_ne!(read, Read::Folded, "{content}");
        assert!(!out.is_empty(), "{content}");
    }
}

#[test]
fn the_first_leaf_of_a_kind_is_kept_in_the_projection() {
    let doc = "<?p0 z?><!--c0-->\n<doc>\n <a>7<b>y</b><!--c--></a>8\n <c> </c><?p x?>\n</doc>";
    for (declarations, content, expected) in [
        ("", "<xsl:value-of select='string-length(head(//text()))'/>", "2"),
        ("<xsl:strip-space elements='*'/>", "<xsl:value-of select='head(//text())'/>", "7"),
        ("<xsl:strip-space elements='*'/>", "<xsl:value-of select='head(//text())/../name(), count(head(//text())/ancestor::*)'/>", "a 2"),
        ("", "<out><xsl:attribute name='a' select='1, head(//comment()), head(//processing-instruction())'/></out>", "<out a=\"1 c0 z\"/>"),
        // An element kept whole may hold the first: a later one is kept too, and head() still gives the first.
        ("<xsl:strip-space elements='*'/>", "<xsl:value-of select='head(//text()), count(//a/b)'/>", "7 1"),
        ("<xsl:strip-space elements='*'/>", "<xsl:value-of select='head(//text()), //b'/>", "7 y"),
    ] {
        assert_eq!(read_with(declarations, content, doc), (expected.to_owned(), Read::Projected), "{content}");
    }
}

#[test]
fn tests_of_an_ancestor_by_its_name_or_kind_are_projected() {
    let functions = "<xsl:function name='p:in-sec'><xsl:param name='n'/><xsl:sequence select='$n[parent::sec]'/></xsl:function>";
    for (content, expected) in [
        // A predicate that is a path ending in an upward step asks only whether there is such an ancestor.
        ("<xsl:value-of select='//item[parent::sec]/@id'/>", "i1 i2 i3"),
        ("<xsl:value-of select='(//item)[ancestor::note]/@id, //b[../../self::sec]'/>", "i4 two"),
        ("<xsl:value-of select='(//item) ! p:in-sec(.) / @id'/>", "i1 i2 i3"),
        // instance of asks an ancestor's kind and name; treat as gives it on to what names it.
        ("<xsl:value-of select='(//item ! ..) instance of element(sec)+, (//b ! ancestor::*) instance of element(item)*'/>", "false false"),
        ("<xsl:value-of select='(doc/sec/item ! ..) instance of element(sec)+, (//b/..) instance of element()'/>", "true true"),
        ("<xsl:value-of select='((//b ! ancestor::*) treat as element()+) ! name()'/>", "doc sec item"),
    ] {
        assert_eq!(read_with(functions, content, DOC), (expected.to_owned(), Read::Projected), "{content}");
    }
    // A type that looks into a document node's content is not asked of a spine.
    assert_eq!(read_with("", "<xsl:value-of select='(//b/ancestor::node()) instance of document-node(element(doc))+'/>", DOC), ("false".to_owned(), Read::Whole));
    assert_eq!(read_with("", "<xsl:value-of select='(//b/ancestor::node()) instance of document-node()+'/>", DOC), ("false".to_owned(), Read::Projected));
}

#[test]
fn element_tests_without_a_type_are_taken_as_names() {
    for (content, expected, read) in [
        ("<xsl:value-of select='//element(item)/@id, /element()/element(sec)/@n'/>", "i1 i2 i3 i4 1 2", Read::Projected),
        ("<xsl:value-of select='outermost(descendant::element()[name() = (\"item\", \"note\")]) ! name()'/>", "item item item note", Read::Projected),
        ("<xsl:value-of select='count(//element(*))'/>", "10", Read::Folded),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), read), "{content}");
    }
    // One with a type is not.
    assert_eq!(read_with("", "<xsl:value-of select='count(//element(item, xs:untyped))' xmlns:xs='http://www.w3.org/2001/XMLSchema'/>", DOC).1, Read::Whole);
}

#[test]
fn parameters_from_variables_declared_outside_the_document_are_grounded() {
    let rules = "<xsl:param name='g' select='5'/><xsl:template match='item'><xsl:param name='a'/><xsl:param name='b'/><i id='{@id}' a='{$a}' b='{$b}'/></xsl:template>";
    let apply = "<xsl:apply-templates select='//item'><xsl:with-param name='a' select='$v'/><xsl:with-param name='b' select='$g + 1'/></xsl:apply-templates>";
    let at = |inner: &str, streamable: &str| run(rules, &format!("<xsl:variable name='v' select='7'/><xsl:source-document href='{D}' streamable='{streamable}'>{inner}{apply}</xsl:source-document>"), DOC);
    let expected = "<i id=\"i1\" a=\"7\" b=\"6\"/><i id=\"i2\" a=\"7\" b=\"6\"/><i id=\"i3\" a=\"7\" b=\"6\"/><i id=\"i4\" a=\"7\" b=\"6\"/>";
    assert_eq!(at("", "yes"), (expected.to_owned(), 1, 0, 0));
    assert_eq!(at("", "no").0, expected);
    // A variable of the same name declared inside the document is no such variable.
    let (out, projections, _, _) = at("<xsl:variable name='v' select='//sec[1]'/>", "yes");
    assert_eq!((out.as_str(), projections), (at("<xsl:variable name='v' select='//sec[1]'/>", "no").0.as_str(), 0));
}

#[test]
fn functions_that_look_at_a_spine_alone_are_projected() {
    let functions = "<xsl:function name='p:depth' as='xs:integer' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:param name='n'/>\
        <xsl:sequence select='if ($n/.. instance of document-node()) then 1 else p:depth($n/..) + 1'/></xsl:function>\
        <xsl:function name='p:outer'><xsl:param name='n'/>\
        <xsl:sequence select='if ($n/ancestor::sec) then p:outer($n/ancestor::sec[1]) else $n'/></xsl:function>\
        <xsl:function name='p:twice' as='xs:integer' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:param name='x' as='xs:integer'/><xsl:sequence select='$x * 2'/></xsl:function>\
        <xsl:function name='p:text'><xsl:param name='n'/><xsl:sequence select='string($n)'/></xsl:function>\
        <xsl:function name='p:kids'><xsl:param name='n'/><xsl:sequence select='$n/..//item'/></xsl:function>\
        <xsl:function name='p:in-sec'><xsl:param name='n'/><xsl:sequence select='$n[parent::sec]'/></xsl:function>";
    for (content, expected) in [
        // A function climbing from what it is given, by itself.
        ("<xsl:value-of select='//b ! p:depth(.), //item ! p:depth(..)'/>", "4 2 2 2 3"),
        // Its value an ancestor, of which only an attribute is read.
        ("<xsl:value-of select='//item ! p:outer(.) ! @n, name(p:outer(//b))'/>", "1 1 2 2 sec"),
        // A function of atomic values only.
        ("<xsl:value-of select='//item ! p:twice(count(ancestor::*))'/>", "4 4 4 6"),
        // One that also looks no further than a cut from what it is given: a step down from its value.
        ("<xsl:value-of select='(//item) ! p:in-sec(.) / b, //item ! p:twice(1)'/>", "two 2 2 2 2"),
    ] {
        assert_eq!(read_with(functions, content, DOC), (expected.to_owned(), Read::Projected), "{content}");
    }
    // An ancestor's string value, or a step down from one, is not on a spine.
    for content in ["<xsl:value-of select='//b ! p:text(..)'/>", "<xsl:value-of select='//item ! string(p:outer(.))'/>", "<xsl:value-of select='//b ! count(p:kids(.))'/>"] {
        assert_eq!(read_with(functions, content, DOC).1, Read::Whole, "{content}");
    }
}

#[test]
fn the_document_node_s_own_kind_name_and_position_are_projected() {
    for (content, expected) in [
        ("<xsl:value-of select='. instance of document-node(), position(), last(), doc/@a'/>", "true 1 1 1"),
        ("<xsl:value-of select='name(), local-name(.), for $i in 1 to 2 return position(), count(//item)'/>", "  1 1 4"),
        ("<out p='{position()}' d='{name((.) treat as document-node())}'><xsl:value-of select='//b'/></out>", "<out p=\"1\" d=\"\">two</out>"),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), Read::Projected), "{content}");
    }
    // The document node's string value, or the node itself, is still all of it.
    for content in ["<xsl:value-of select='string(.), doc/@a'/>", "<xsl:copy-of select='., doc/@a'/>", "<out d='{(.) treat as document-node()}'/>"] {
        assert_eq!(read_with("", content, DOC).1, Read::Whole, "{content}");
    }
}

#[test]
fn other_aggregates_are_projected_or_read_whole() {
    for (content, read) in [
        // Beside a path that is not folded.
        ("<xsl:value-of select='count(//item)'/><xsl:value-of select='doc/@a'/>", Read::Projected),
        // Going up after the element steps, or a position.
        ("<xsl:value-of select='count(//item/../@n)'/>", Read::Projected),
        ("<xsl:value-of select='count(//item[position() = 1])'/>", Read::Projected),
        ("<xsl:value-of select='count(doc/sec[item]/note)'/>", Read::Projected),
        // Not one of the folded functions, or not over a path alone.
        ("<xsl:value-of select='string-join(//item/@id)'/>", Read::Projected),
        ("<xsl:value-of select='count(//item) + 1'/>", Read::Projected),
        ("<xsl:value-of select='sum(//item/string-length(.), 0)'/>", Read::Projected),
        ("<xsl:value-of select='min((doc/sec/@n, //item/string-length(.)))'/>", Read::Projected),
        // Inside a for-each, or in an instruction that is not a value-of or a sequence.
        ("<xsl:variable name='n' select='count(//item)'/><xsl:value-of select='$n'/>", Read::Projected),
        ("<xsl:for-each select='1 to 2'><xsl:value-of select='count(//item)'/></xsl:for-each>", Read::Whole),
        // Of the document node itself, only that it is there (no paths: the projection is empty).
        ("<xsl:value-of select='count(.)'/>", Read::Projected),
        ("<xsl:value-of select='count(/)'/>", Read::Whole),
    ] {
        assert_eq!(read_with("", content, DOC).1, read, "{content}");
    }
}

#[test]
fn a_for_each_over_a_path_down_runs_on_each_item_as_it_is_read() {
    for (content, expected) in [
        ("<xsl:for-each select='doc/sec/item'><i><xsl:value-of select='@id'/></i></xsl:for-each>", "<i>i1</i><i>i2</i><i>i3</i>"),
        ("<list n='x'><xsl:for-each select='//item'><i p='{position()}' n='{../@n}'><xsl:value-of select='.'/></i></xsl:for-each></list>", "<list n=\"x\"><i p=\"1\" n=\"1\">one</i><i p=\"2\" n=\"1\">two</i><i p=\"3\" n=\"2\"/><i p=\"4\" n=\"\">four</i></list>"),
        ("<xsl:for-each select='/doc/sec/item/@id'><xsl:value-of select='string(.)'/>,</xsl:for-each>", "i1,i2,i3,"),
        ("<xsl:for-each select='doc/sec[@n = 2]'><xsl:copy-of select='.'/></xsl:for-each>", "<sec n=\"2\"><item id=\"i3\"/><note><item id=\"i4\">four</item></note></sec>"),
        ("<xsl:for-each select='doc/sec/item[b]'><xsl:value-of select='count(ancestor::*)'/><xsl:copy-of select='b'/></xsl:for-each>", "2<b>two</b>"),
        ("<a><xsl:element name='b'><xsl:for-each select='doc/sec'><xsl:variable name='n' select='count(item)'/><xsl:if test='$n gt 0'><s c='{$n}'/></xsl:if></xsl:for-each></xsl:element><after/></a>", "<a><b><s c=\"2\"/><s c=\"1\"/></b><after/></a>"),
        ("<xsl:for-each select='doc/sec'><xsl:for-each select='item'><xsl:sort select='@id' order='descending'/><xsl:value-of select='@id'/></xsl:for-each>;</xsl:for-each>", "i2i1;i3;"),
        ("<xsl:for-each select='doc/none'><x/></xsl:for-each><end/>", "<end/>"),
        ("<xsl:for-each select='doc/sec/item[position() = 1]'><xsl:value-of select='@id'/></xsl:for-each>", "i1i3"),
        // is, << and >> may have an upward step for an operand: they ask only which node it is and where.
        ("<xsl:for-each select='doc/sec'><xsl:value-of select='*[.. is current()]/@id'/>;</xsl:for-each>", "i1 i2;i3;"),
        ("<xsl:for-each select='//item'><xsl:value-of select='.. is ancestor::sec, ancestor::doc &lt;&lt; ., b &gt;&gt; ..'/>;</xsl:for-each>", "true true;true true true;true true;false true;"),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), Read::Each), "{content}");
    }
    for (content, read) in [
        // Asking for last(), sorted, or looking beside the item.
        ("<xsl:for-each select='doc/sec/item'><xsl:value-of select='last()'/></xsl:for-each>", Read::Whole),
        ("<xsl:for-each select='doc/sec/item'><xsl:sort select='@id'/><xsl:value-of select='@id'/></xsl:for-each>", Read::Projected),
        ("<xsl:for-each select='doc/sec/item'><xsl:value-of select='count(../item)'/></xsl:for-each>", Read::Whole),
        // Something besides it that looks at the document.
        ("<xsl:value-of select='doc/@a'/><xsl:for-each select='doc/sec/item'><xsl:value-of select='@id'/></xsl:for-each>", Read::Projected),
        ("<xsl:for-each select='doc/sec'>s</xsl:for-each><xsl:for-each select='doc/other'>o</xsl:for-each>", Read::Projected),
    ] {
        assert_eq!(read_with("", content, DOC).1, read, "{content}");
    }
}

#[test]
fn an_iterate_over_a_path_down_runs_on_each_item_as_it_is_read() {
    let xs = "xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='xs'";
    for (content, expected) in [
        (format!("<xsl:iterate select='//item' {xs}><xsl:param name='n' as='xs:integer' select='0'/><xsl:on-completion><total n='{{$n}}'/></xsl:on-completion><i at='{{$n}}'><xsl:value-of select='@id'/></i><xsl:next-iteration><xsl:with-param name='n' select='$n + string-length(.)'/></xsl:next-iteration></xsl:iterate>"), "<i at=\"0\">i1</i><i at=\"3\">i2</i><i at=\"6\">i3</i><i at=\"6\">i4</i><total n=\"10\"/>"),
        (format!("<out><xsl:iterate select='doc/sec/item' {xs}><xsl:param name='seen' as='xs:string*' select='()'/><xsl:choose><xsl:when test='@id = \"i2\"'><xsl:break select='string-join(($seen, \"stop\"), \",\")'/></xsl:when><xsl:otherwise><xsl:next-iteration><xsl:with-param name='seen' select='($seen, string(@id))'/></xsl:next-iteration></xsl:otherwise></xsl:choose></xsl:iterate></out>"), "<out>i1,stop</out>"),
        ("<xsl:iterate select='doc/sec'><xsl:on-completion select='\"done\"'/><s><xsl:value-of select='count(.//item)'/></s></xsl:iterate>".to_owned(), "<s>2</s><s>2</s>done"),
        ("<xsl:iterate select='doc/none'><xsl:on-completion>empty</xsl:on-completion><x/></xsl:iterate>".to_owned(), "empty"),
    ] {
        assert_eq!(read_with("", &content, DOC), (expected.to_owned(), Read::Each), "{content}");
    }
    for (content, read) in [
        // A parameter that may carry a node from one item to the next (an xsl:iterate is not projected either).
        ("<xsl:iterate select='doc/sec/item'><xsl:param name='prev' select='()'/><xsl:value-of select='$prev/@id'/><xsl:next-iteration><xsl:with-param name='prev' select='.'/></xsl:next-iteration></xsl:iterate>", Read::Whole),
        // A parameter whose default looks at the document.
        ("<xsl:iterate select='doc/sec/item' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:param name='a' as='xs:string' select='string(doc/@a)'/><xsl:value-of select='$a'/></xsl:iterate>", Read::Whole),
    ] {
        assert_eq!(read_with("", content, DOC).1, read, "{content}");
    }
    // After an xsl:break the rest is not read: a malformed part past it goes unreported (chapter 2, streamed
    // validation). Read whole, the document is an error.
    let broken = "<doc><item id='a'/><item id='b'/><oops></doc>";
    let content = "<xsl:iterate select='doc/item'><xsl:value-of select='@id'/><xsl:break/></xsl:iterate>";
    let (streamed, _, _, eaches) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    let (whole, _, _, _) = run("", &format!("<xsl:source-document href='{D}'>{content}</xsl:source-document>"), broken);
    assert_eq!(eaches, 1);
    assert_eq!(streamed, "a");
    assert!(whole.contains("FODC0002"), "{whole}");
    // A malformed part before the xsl:break is still an error.
    let early = "<doc><item id='a'><oops></item><item id='b'/></doc>";
    let content = "<xsl:iterate select='doc/item'><xsl:value-of select='@id'/><xsl:if test='@id = \"b\"'><xsl:break/></xsl:if></xsl:iterate>";
    let (streamed, _, _, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), early);
    assert!(streamed.contains("FODC0002"), "{streamed}");
}

#[test]
fn an_iterate_may_carry_copies_from_one_item_to_the_next() {
    for (content, expected) in [
        ("<xsl:iterate select='doc/sec/item'><xsl:param name='prev' select='()' as='element(item)?'/><xsl:on-completion><y><xsl:value-of select='$prev/@id'/></y></xsl:on-completion><x><xsl:value-of select='$prev/@id, exists($prev/..)'/></x><xsl:next-iteration><xsl:with-param name='prev' select='copy-of(.)'/></xsl:next-iteration></xsl:iterate>", "<x>false</x><x>i1 false</x><x>i2 false</x><y>i3</y>"),
        // Through a local variable, and from one parameter to another.
        ("<xsl:iterate select='//item'><xsl:param name='a' select='()'/><xsl:param name='b' as='element()*'/><xsl:variable name='this' select='copy-of()'/><xsl:value-of select='$a/@id, \"/\", $b/@id'/>;<xsl:next-iteration><xsl:with-param name='a' select='$this'/><xsl:with-param name='b' select='if ($a) then $a else ()'/></xsl:next-iteration></xsl:iterate>", "/;i1 /;i2 / i1;i3 / i2;"),
        // A map of atomic values.
        ("<xsl:iterate select='//item' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:map='http://www.w3.org/2005/xpath-functions/map'><xsl:param name='m' as='map(xs:string, array(xs:integer))' select='map{}'/><xsl:on-completion><xsl:value-of select='for $k in sort(map:keys($m)) return ($k, map:get($m, $k))'/></xsl:on-completion><xsl:next-iteration><xsl:with-param name='m' select='map:put($m, string(@id), [string-length(.)])'/></xsl:next-iteration></xsl:iterate>", "i1 3 i2 3 i3 0 i4 4"),
        // Filtered, and gathered.
        ("<xsl:iterate select='//item'><xsl:param name='kept' select='()'/><xsl:on-completion><xsl:value-of select='$kept/@id'/></xsl:on-completion><xsl:next-iteration><xsl:with-param name='kept' select='($kept, copy-of(.)[string(.)])'/></xsl:next-iteration></xsl:iterate>", "i1 i2 i4"),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), Read::Each), "{content}");
    }
    // The item itself, through a variable or a parameter's content; a variable not in scope where it is passed.
    for content in [
        "<xsl:iterate select='//item'><xsl:param name='p' select='()'/><xsl:value-of select='$p/@id'/><xsl:next-iteration><xsl:with-param name='p' select='($p, .)'/></xsl:next-iteration></xsl:iterate>",
        "<xsl:iterate select='//item'><xsl:param name='m' as='map(*)' select='map{}'/><xsl:value-of select='exists($m?x/..)'/><xsl:next-iteration><xsl:with-param name='m' select='map{\"x\": .}'/></xsl:next-iteration></xsl:iterate>",
        "<xsl:iterate select='//item'><xsl:param name='p' select='()'/><xsl:variable name='this' select='.'/><xsl:value-of select='$p/@id'/><xsl:next-iteration><xsl:with-param name='p' select='$this'/></xsl:next-iteration></xsl:iterate>",
        "<xsl:iterate select='//item'><xsl:param name='p' select='()'/><xsl:value-of select='$p/@id'/><xsl:next-iteration><xsl:with-param name='p' as='element()'><xsl:sequence select='.'/></xsl:with-param></xsl:next-iteration></xsl:iterate>",
        "<xsl:variable name='this' select='doc/sec[1]/item[1]'/><xsl:iterate select='//item'><xsl:param name='p' select='()'/><xsl:if test='true()'><xsl:variable name='this' select='copy-of()'/><xsl:value-of select='$this/@id'/></xsl:if><xsl:value-of select='exists($p/..)'/><xsl:next-iteration><xsl:with-param name='p' select='$this'/></xsl:next-iteration></xsl:iterate>",
    ] {
        assert_eq!(read_with("", content, DOC).1, Read::Whole, "{content}");
    }
}

#[test]
fn a_range_of_a_path_s_items_is_taken_as_the_stream_is_read() {
    let xs = "xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='xs'";
    for (content, expected) in [
        ("<xsl:for-each select='subsequence(//item, 2, 2)'><i p='{position()}'><xsl:value-of select='@id'/></i></xsl:for-each>".to_owned(), "<i p=\"1\">i2</i><i p=\"2\">i3</i>"),
        ("<xsl:for-each select='head(doc/sec/item)'><xsl:value-of select='@id'/></xsl:for-each>".to_owned(), "i1"),
        ("<xsl:for-each select='( //item )[position() lt 4]'><xsl:value-of select='@id'/></xsl:for-each>".to_owned(), "i1i2i3"),
        ("<xsl:for-each select='(//item)[position() = 2 to 3]'><xsl:value-of select='position(), @id'/>;</xsl:for-each>".to_owned(), "1 i2;2 i3;"),
        ("<xsl:for-each select='(//item)[3]'><xsl:value-of select='@id'/></xsl:for-each>".to_owned(), "i3"),
        ("<xsl:for-each select='(//item)[position() ge 3]'><xsl:value-of select='@id'/></xsl:for-each>".to_owned(), "i3i4"),
        ("<xsl:for-each select='subsequence(//item/@id (: the ids :), 3)'><xsl:value-of select='string(.)'/></xsl:for-each>".to_owned(), "i3i4"),
        ("<xsl:for-each select='subsequence(doc/sec/item, 9)'><x/></xsl:for-each><end/>".to_owned(), "<end/>"),
        (format!("<xsl:iterate select='subsequence(//item, 2)' {xs}><xsl:param name='n' as='xs:integer' select='0'/><xsl:on-completion><total n='{{$n}}'/></xsl:on-completion><xsl:value-of select='@id'/><xsl:next-iteration><xsl:with-param name='n' select='$n + 1'/></xsl:next-iteration></xsl:iterate>"), "i2i3i4<total n=\"3\"/>"),
        ("<xsl:iterate select='(//item)[position() le 2]'><xsl:on-completion select='\"done\"'/><xsl:value-of select='@id'/></xsl:iterate>".to_owned(), "i1i2done"),
        // Atomized items of a path (xslt30-test si-iterate-004).
        ("<xsl:iterate select='subsequence(data(//item/@id), 2, 2)'><i p='{position()}'><xsl:value-of select='.'/></i></xsl:iterate>".to_owned(), "<i p=\"1\">i2</i><i p=\"2\">i3</i>"),
        ("<xsl:for-each select='head(fn:data(doc/sec/item/@id))' xmlns:fn='http://www.w3.org/2005/xpath-functions'><xsl:value-of select='. || \"!\"'/></xsl:for-each>".to_owned(), "i1!"),
        ("<xsl:for-each select='(data(//item))[position() ge 3]'><xsl:value-of select='string-length(.)'/></xsl:for-each>".to_owned(), "04"),
    ] {
        assert_eq!(read_with("", &content, DOC), (expected.to_owned(), Read::Each), "{content}");
    }
    for content in [
        // Positions not written as integers, and groups.
        "<xsl:for-each select='(//item)[last()]'><xsl:value-of select='@id'/></xsl:for-each>",
        "<xsl:for-each select='subsequence(//item, 1 + 1)'><xsl:value-of select='@id'/></xsl:for-each>",
        "<xsl:for-each select='subsequence(//item, 0, 2)'><xsl:value-of select='@id'/></xsl:for-each>",
        "<xsl:for-each select='(//item)[position() = 3 to 2]'><xsl:value-of select='@id'/></xsl:for-each>",
        "<xsl:for-each-group select='subsequence(//item, 1, 2)' group-adjacent='name()'><xsl:value-of select='count(current-group())'/></xsl:for-each-group>",
    ] {
        assert_ne!(read_with("", content, DOC).1, Read::Each, "{content}");
    }
    // Past the range the rest is not read: a malformed part there goes unreported (chapter 2, streamed validation).
    let broken = "<doc><item id='a'/><item id='b'/><oops></doc>";
    let content = "<xsl:for-each select='head(doc/item)'><xsl:value-of select='@id'/></xsl:for-each>";
    let (streamed, _, _, eaches) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    let (whole, _, _, _) = run("", &format!("<xsl:source-document href='{D}'>{content}</xsl:source-document>"), broken);
    assert_eq!(eaches, 1);
    assert_eq!(streamed, "a");
    assert!(whole.contains("FODC0002"), "{whole}");
    // An xsl:iterate's xsl:on-completion still runs when the range ends before the document does.
    let content = "<xsl:iterate select='(doc/item)[position() le 1]'><xsl:on-completion select='\"done\"'/><xsl:value-of select='@id'/></xsl:iterate>";
    let (streamed, _, _, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    assert_eq!(streamed, "adone");
}

#[test]
fn an_item_whose_content_looks_at_its_spine_alone_is_not_cut() {
    let doc = "<doc a='0'><s n='1'><s n='2'><t/></s></s><s n='3'/></doc>";
    for (content, expected) in [
        ("<xsl:for-each select='//s'><xsl:value-of select='@n, name(..)'/>;</xsl:for-each>", "1 doc;2 s;3 doc;"),
        ("<xsl:for-each select='//*'><xsl:value-of select='name()'/>.</xsl:for-each>", "doc.s.s.t.s."),
        ("<xsl:for-each select='//s[@n != \"2\"]'><xsl:value-of select='@n'/>;</xsl:for-each>", "1;3;"),
        ("<xsl:for-each select='/doc//s[ancestor::s/@n = 1]'><xsl:value-of select='@n'/></xsl:for-each>", "2"),
        ("<xsl:iterate select='//s' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:param name='t' select='0' as='xs:integer'/><xsl:on-completion select='$t'/><xsl:next-iteration><xsl:with-param name='t' select='$t + xs:integer(@n)'/></xsl:next-iteration></xsl:iterate>", "6"),
        ("<xsl:for-each select='//s'><xsl:copy><xsl:copy-of select='@*'/></xsl:copy></xsl:for-each>", "<s n=\"1\"/><s n=\"2\"/><s n=\"3\"/>"),
    ] {
        assert_eq!(read_with("", content, doc), (expected.to_owned(), Read::Each), "{content}");
    }
    // The element is not cut, so the stream is read no further than the xsl:break: what is malformed after it inside
    // the element goes unread.
    let broken = "<doc><s n='1'><s n='2'/><oops></s></doc>";
    let content = "<xsl:iterate select='//s'><xsl:choose><xsl:when test='@n = 2'><xsl:break/></xsl:when><xsl:otherwise><xsl:value-of select='@n'/></xsl:otherwise></xsl:choose></xsl:iterate>";
    let (streamed, _, _, eaches) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    assert_eq!((streamed.as_str(), eaches), ("1", 1));
    // Content that looks below the item cuts it.
    let content = "<xsl:iterate select='//s'><xsl:choose><xsl:when test='@n = 2'><xsl:break/></xsl:when><xsl:otherwise><xsl:value-of select='count(*)'/></xsl:otherwise></xsl:choose></xsl:iterate>";
    let (streamed, _, _, _) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    assert!(streamed.contains("FODC0002"), "{streamed}");
}

#[test]
fn any_node_whose_content_looks_at_its_spine_alone_is_taken_as_its_step_is_read() {
    let doc = "<doc><?p one?><a n='1'>x<!--c1--><b>y</b> </a></doc>";
    for (declarations, content, expected) in [
        ("", "<xsl:for-each select='//node()'><xsl:value-of select='name()'/>;</xsl:for-each>", "doc;p;a;;;b;;;"),
        ("<xsl:strip-space elements='*'/>", "<xsl:for-each select='//node()'><xsl:value-of select='name()'/>;</xsl:for-each>", "doc;p;a;;;b;;"),
        ("", "<xsl:for-each select='/doc/a/node()'><xsl:value-of select='position()'/></xsl:for-each>", "1234"),
        ("", "<xsl:for-each select='/descendant::node()[count(ancestor::*) = 3]'><xsl:value-of select='name(..)'/></xsl:for-each>", "b"),
        ("", "<r><xsl:for-each select='//node()[name() = \"b\"]'><found/></xsl:for-each></r>", "<r><found/></r>"),
        ("", "<xsl:for-each select='.//node()[@n]'><xsl:copy><xsl:copy-of select='@*'/></xsl:copy></xsl:for-each>", "<a n=\"1\"/>"),
    ] {
        assert_eq!(read_with(declarations, content, doc), (expected.to_owned(), Read::Each), "{content}");
    }
    for content in [
        // Content that looks below an element, a position in the path, or grouping.
        "<xsl:for-each select='//node()'><xsl:value-of select='string()'/></xsl:for-each>",
        "<xsl:for-each select='//node()[2]'><xsl:value-of select='name()'/></xsl:for-each>",
        "<xsl:for-each-group select='//node()' group-adjacent='name()'><xsl:value-of select='current-grouping-key()'/></xsl:for-each-group>",
    ] {
        assert_ne!(read_with("", content, doc).1, Read::Each, "{content}");
    }
    // After an xsl:break the rest is not read.
    let broken = "<doc><a>x<!--c--><b/><oops></a></doc>";
    let content = "<xsl:iterate select='//node()'><xsl:choose><xsl:when test='self::b'><xsl:break/></xsl:when><xsl:otherwise><xsl:value-of select='name()'/>;</xsl:otherwise></xsl:choose></xsl:iterate>";
    let (streamed, _, _, eaches) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    assert_eq!((streamed.as_str(), eaches), ("doc;a;;;", 1));
}

#[test]
fn a_test_takes_a_node_it_gives_by_whether_it_is_there() {
    let doc = "<doc><?p one?><a n='1'>x<!--c1--><b>y</b> </a></doc>";
    for content in [
        ("<xsl:for-each select='//node()'><xsl:if test='self::comment()'>c</xsl:if></xsl:for-each>", "c"),
        ("<xsl:for-each select='//node()'><xsl:if test='parent::a'><xsl:value-of select='name()'/>;</xsl:if></xsl:for-each>", ";;b;;"),
        ("<xsl:for-each select='//node()'><xsl:choose><xsl:when test='ancestor::*[@n]'>i</xsl:when><xsl:when test='.'>o</xsl:when></xsl:choose></xsl:for-each>", "oooiiiii"),
    ] {
        assert_eq!(read_with("", content.0, doc), (content.1.to_owned(), Read::Each), "{}", content.0);
    }
    // A test that looks below the node reads it.
    let content = "<xsl:for-each select='//node()'><xsl:if test='*'>e</xsl:if></xsl:for-each>";
    assert_eq!(read_with("", content, doc), ("ee".to_owned(), Read::Whole));
}

#[test]
fn a_simple_map_going_up_reads_the_ancestors_as_their_spines_hold_them() {
    let doc = "<a x='1'><b y='2'><c/><extra z='3'><extra/></extra></b></a>";
    for (content, expected, read) in [
        ("<xsl:value-of select='outermost(//extra) ! ancestor::* ! @* ! string()'/>", "1 2", Read::Projected),
        ("<xsl:value-of select='//extra ! ancestor::* ! @*'/>", "1 2 1 2 3", Read::Projected),
        ("<xsl:value-of select='//extra ! .. ! name()'/>", "b extra", Read::Projected),
        ("<xsl:for-each select='//extra'><xsl:value-of select='ancestor::* ! @* ! (. + 1)'/>;</xsl:for-each>", "2 3;2 3 4;", Read::Each),
    ] {
        assert_eq!(read_with("", content, doc), (expected.to_owned(), read), "{content}");
    }
    // An ancestor's children, or its string value, are not on its spine.
    for content in ["<xsl:copy-of select='//extra ! ancestor::b ! c'/>", "<xsl:value-of select='//extra ! ancestor::* ! string()'/>"] {
        assert_eq!(read_with("", content, doc).1, Read::Whole, "{content}");
    }
}

#[test]
fn a_named_template_that_looks_no_further_than_its_focus_may_be_called_at_a_streamed_item() {
    let doc = "<doc><item n='1'><p>5</p></item><item n='2'><p>7</p><q/></item></doc>";
    let templates = "<xsl:template name='show'><xsl:context-item use='absent'/><xsl:param name='price'/>[<xsl:value-of select='$price'/>]</xsl:template>\
        <xsl:template name='here'><xsl:param name='k'/><xsl:value-of select='@n, p, $k, count(*), position()'/>;</xsl:template>\
        <xsl:template name='down' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:param name='d' as='xs:integer'/><xsl:if test='$d gt 0'><xsl:value-of select='$d'/><xsl:call-template name='down'><xsl:with-param name='d' select='$d - 1'/></xsl:call-template></xsl:if></xsl:template>\
        <xsl:template name='after'><xsl:value-of select='following-sibling::item/@n'/></xsl:template>\
        <xsl:template name='tunneled'><xsl:param name='t' tunnel='yes'/><xsl:value-of select='@n'/></xsl:template>\
        <xsl:template name='applying'><xsl:apply-templates select='p'/></xsl:template>";
    let declarations = format!("<xsl:mode streamable='yes'/>{templates}");
    for (content, expected) in [
        ("<xsl:for-each select='//item' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:call-template name='show'><xsl:with-param name='price' select='xs:decimal(p)'/></xsl:call-template></xsl:for-each>", "[5][7]"),
        ("<xsl:for-each select='doc/item'><xsl:call-template name='here'><xsl:with-param name='k'><xsl:value-of select='p + 1'/></xsl:with-param></xsl:call-template></xsl:for-each>", "1 5 6 1 1;2 7 8 2 2;"),
        ("<xsl:for-each select='//item' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:call-template name='down'><xsl:with-param name='d' select='xs:integer(@n)'/></xsl:call-template></xsl:for-each>", "121"),
    ] {
        assert_eq!(read_with(&declarations, content, doc), (expected.to_owned(), Read::Each), "{content}");
    }
    // A template that looks beside the item, takes a tunnel parameter or applies templates; or one called at the
    // document node.
    for content in [
        "<xsl:for-each select='//item'><xsl:call-template name='after'/></xsl:for-each>",
        "<xsl:for-each select='//item'><xsl:call-template name='tunneled'/></xsl:for-each>",
        "<xsl:for-each select='//item'><xsl:call-template name='applying'/></xsl:for-each>",
        "<xsl:call-template name='show'><xsl:with-param name='price' select='1'/></xsl:call-template>",
    ] {
        assert_eq!(read_with(&declarations, content, doc).1, Read::Whole, "{content}");
    }
}

#[test]
fn a_predicate_giving_a_string_filters_by_whether_it_is_empty() {
    let doc = "<doc><x n='a'>1</x><x n=''> </x><x>3</x></doc>";
    for (content, expected) in [
        ("<xsl:for-each select='//x[string(@n)]'><xsl:value-of select='.'/></xsl:for-each>", "1"),
        ("<xsl:for-each select='//x[normalize-space()]'><xsl:value-of select='.'/></xsl:for-each>", "13"),
        ("<xsl:for-each select='//text()[normalize-space()]'><xsl:value-of select='.'/></xsl:for-each>", "13"),
        ("<xsl:for-each select='//x[concat(@n, .) = \"a1\" or name(@n)]'><xsl:value-of select='.'/>;</xsl:for-each>", "1; ;"),
    ] {
        assert_eq!(read_with("", content, doc), (expected.to_owned(), Read::Each), "{content}");
    }
    // A number is a position.
    let content = "<xsl:for-each select='//x[string-length(@n)]'><xsl:value-of select='.'/></xsl:for-each>";
    assert_ne!(read_with("", content, doc).1, Read::Each);
}

#[test]
fn text_nodes_comments_and_processing_instructions_are_taken_as_the_stream_is_read() {
    let doc = "<doc><?p one?><a n='1'>x<!--c1--><b>y</b> </a><!--c2--><a>z</a><?q two?></doc>";
    for (declarations, content, expected) in [
        ("", "<xsl:for-each select='//text()'>[<xsl:value-of select='., name(..)'/>]</xsl:for-each>", "[x a][y b][  a][z a]"),
        ("<xsl:strip-space elements='*'/>", "<xsl:for-each select='//text()'>[<xsl:value-of select='., name(..)'/>]</xsl:for-each>", "[x a][y b][z a]"),
        ("", "<xsl:for-each select='.//comment()'><xsl:value-of select='.'/>;</xsl:for-each>", "c1;c2;"),
        ("", "<xsl:iterate select='/descendant::processing-instruction(p)'><xsl:value-of select='name(), .'/></xsl:iterate>", "p one"),
        ("", "<xsl:for-each select='//processing-instruction()'><xsl:value-of select='name()'/></xsl:for-each>", "pq"),
        // Predicates on the leaf and its ancestors; position() counts the items selected.
        ("", "<xsl:for-each select='//text()[normalize-space() != \"\"][ancestor::a/@n]'><xsl:value-of select='position(), .'/>;</xsl:for-each>", "1 x;2 y;"),
        ("", "<out><xsl:for-each select='//text()[. = \"y\"]'><e><xsl:copy-of select='.'/></e></xsl:for-each></out>", "<out><e>y</e></out>"),
        // An xsl:break stops the reading.
        ("", "<xsl:iterate select='//text()'><xsl:choose><xsl:when test='. = \"y\"'><xsl:break/></xsl:when><xsl:otherwise><xsl:value-of select='.'/></xsl:otherwise></xsl:choose></xsl:iterate>", "x"),
    ] {
        assert_eq!(read_with(declarations, content, doc), (expected.to_owned(), Read::Each), "{content}");
    }
    for content in [
        // A position in the path, or a look at the leaf's siblings or below its parent.
        "<xsl:for-each select='//text()[2]'><xsl:value-of select='.'/></xsl:for-each>",
        "<xsl:for-each select='//text()[following-sibling::*]'><xsl:value-of select='.'/></xsl:for-each>",
        "<xsl:for-each select='//text()'><xsl:value-of select='count(../node())'/></xsl:for-each>",
        "<xsl:for-each select='//text()'><xsl:value-of select='last()'/></xsl:for-each>",
    ] {
        assert_ne!(read_with("", content, doc).1, Read::Each, "{content}");
    }
    // A text node is one item, however it was written.
    let content = "<xsl:for-each select='//text()'>[<xsl:value-of select='.'/>]</xsl:for-each>";
    assert_eq!(read_with("", content, "<doc><a>p&amp;q<![CDATA[r]]>s</a>t</doc>"), ("[p&amp;qrs][t]".to_owned(), Read::Each));
    // After an xsl:break the rest is not read.
    let broken = "<doc>x<a>y</a><oops></doc>";
    let content = "<xsl:iterate select='//text()'><xsl:choose><xsl:when test='. = \"y\"'><xsl:break/></xsl:when><xsl:otherwise><xsl:value-of select='.'/></xsl:otherwise></xsl:choose></xsl:iterate>";
    let (streamed, _, _, eaches) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    assert_eq!((streamed.as_str(), eaches), ("x", 1));
}

#[test]
fn an_item_s_ancestors_may_be_gone_through_as_the_stream_is_read() {
    let doc = "<doc xmlns:q='urn:q' a='1'><z n='z1' q:m='2'><x n='1'><x n='2'/></x></z><x n='3'><b/></x></doc>";
    for (content, expected) in [
        // xslt30-test si-for-each-012, si-iterate-012.
        ("<xsl:for-each select='outermost(//x)'><xsl:for-each select='ancestor::*'><xsl:copy><xsl:copy-of select='@*'/></xsl:copy></xsl:for-each></xsl:for-each>", "<doc xmlns:q=\"urn:q\" a=\"1\"/><z xmlns:q=\"urn:q\" n=\"z1\" q:m=\"2\"/><doc xmlns:q=\"urn:q\" a=\"1\"/>"),
        ("<xsl:iterate select='//x'><xsl:for-each select='ancestor-or-self::*'><xsl:value-of select='name(), @n' separator='.'/>;</xsl:for-each>|</xsl:iterate>", "doc;z.z1;x.1;|doc;z.z1;x.1;x.2;|doc;x.3;|"),
        ("<xsl:for-each select='outermost(//x)'><xsl:iterate select='ancestor::*'><xsl:param name='p' select='0'/><xsl:value-of select='name(), $p'/>;<xsl:next-iteration><xsl:with-param name='p' select='$p + 1'/></xsl:next-iteration></xsl:iterate></xsl:for-each>", "doc 0;z 1;doc 0;"),
        ("<xsl:for-each select='//x'><xsl:for-each select='../parent::*'><xsl:value-of select='name()'/></xsl:for-each>;</xsl:for-each>", "doc;z;;"),
    ] {
        assert_eq!(read_with("", content, doc), (expected.to_owned(), Read::Each), "{content}");
    }
    for content in [
        // Looking below an ancestor, sorting the ancestors, or a predicate.
        "<xsl:for-each select='//x'><xsl:for-each select='ancestor::*'><xsl:value-of select='count(*)'/></xsl:for-each></xsl:for-each>",
        "<xsl:for-each select='//x'><xsl:for-each select='ancestor::*'><xsl:sort select='name()'/><xsl:value-of select='name()'/></xsl:for-each></xsl:for-each>",
        "<xsl:for-each select='//x'><xsl:for-each select='ancestor::*[1]'><xsl:value-of select='name()'/></xsl:for-each></xsl:for-each>",
        // position() and last() at an ancestor are not taken.
        "<xsl:for-each select='//x'><xsl:for-each select='ancestor::*'><xsl:value-of select='last()'/></xsl:for-each></xsl:for-each>",
    ] {
        assert_ne!(read_with("", content, doc).1, Read::Each, "{content}");
    }
}

#[test]
fn an_item_s_ancestors_may_be_grouped_as_the_stream_is_read() {
    let doc = "<doc xmlns:q='urn:q' a='1'><z n='z1' q:m='2'><x n='1'><x n='2'/></x></z><x n='3'><b/></x></doc>";
    for (content, expected) in [
        // xslt30-test si-group-A12, B12 and C12: in a group of streamed items, the group's item's ancestors.
        ("<xsl:for-each-group group-adjacent='position()' select='outermost(//x)'><xsl:for-each-group group-adjacent='position()' select='ancestor::*'><xsl:copy><xsl:copy-of select='current-group()/@*'/></xsl:copy></xsl:for-each-group></xsl:for-each-group>", "<doc xmlns:q=\"urn:q\" a=\"1\"/><z xmlns:q=\"urn:q\" n=\"z1\" q:m=\"2\"/><doc xmlns:q=\"urn:q\" a=\"1\"/>"),
        ("<xsl:for-each select='//x'><xsl:for-each-group group-by='name()' select='ancestor-or-self::*'><xsl:value-of select='current-grouping-key()'/>:<xsl:value-of select='count(current-group())'/>;</xsl:for-each-group>|</xsl:for-each>", "doc:1;z:1;x:1;|doc:1;z:1;x:2;|doc:1;x:1;|"),
        ("<xsl:for-each select='//x'><xsl:for-each-group group-starting-with='z' select='ancestor-or-self::*'><xsl:value-of select='count(current-group())'/>,</xsl:for-each-group>;</xsl:for-each>", "1,2,;1,3,;2,;"),
        ("<xsl:for-each select='//x'><xsl:for-each-group group-adjacent='exists(@n)' select='ancestor-or-self::*'>[<xsl:value-of select='current-group()/@n'/>]</xsl:for-each-group>;</xsl:for-each>", "[][z1 1];[][z1 1 2];[][3];"),
    ] {
        assert_eq!(read_with("", content, doc), (expected.to_owned(), Read::Each), "{content}");
    }
    for content in [
        // Looking below the ancestors grouped, sorting them, or grouping by their string values.
        "<xsl:for-each select='//x'><xsl:for-each-group group-by='name()' select='ancestor::*'><xsl:copy-of select='current-group()/*'/></xsl:for-each-group></xsl:for-each>",
        "<xsl:for-each select='//x'><xsl:for-each-group group-by='name()' select='ancestor::*'><xsl:sort select='name()'/><xsl:value-of select='name()'/></xsl:for-each-group></xsl:for-each>",
        "<xsl:for-each select='//x'><xsl:for-each-group group-by='string(.)' select='ancestor::*'><xsl:value-of select='name()'/></xsl:for-each-group></xsl:for-each>",
        "<xsl:for-each select='//x'><xsl:for-each-group group-by='name()' select='ancestor::*'><xsl:value-of select='current-group()'/></xsl:for-each-group></xsl:for-each>",
        // In a group of streamed items, going up from anything but the group's item.
        "<xsl:for-each-group group-adjacent='1' select='//x'><xsl:value-of select='../@n'/></xsl:for-each-group>",
        "<xsl:for-each-group group-adjacent='1' select='//x'><xsl:for-each select='current-group()'><xsl:for-each select='ancestor::*'><xsl:value-of select='name()'/></xsl:for-each></xsl:for-each></xsl:for-each-group>",
    ] {
        assert_ne!(read_with("", content, doc).1, Read::Each, "{content}");
    }
}

#[test]
fn the_outermost_or_innermost_of_a_path_is_taken_as_the_stream_is_read() {
    let nested = "<doc><x n='1'><x n='2'><x n='3'/></x><y/><x n='4'/></x><z><x n='5'/></z><x n='6'><b/></x></doc>";
    for (content, expected) in [
        ("<xsl:for-each select='outermost(//x)'><xsl:value-of select='@n'/></xsl:for-each>", "156"),
        ("<xsl:for-each select='fn:innermost(//x)' xmlns:fn='http://www.w3.org/2005/xpath-functions'><xsl:value-of select='@n'/></xsl:for-each>", "3456"),
        ("<xsl:iterate select='outermost(//x)'><i p='{position()}'><xsl:value-of select='count(.//x)'/></i></xsl:iterate>", "<i p=\"1\">3</i><i p=\"2\">0</i><i p=\"3\">0</i>"),
        // The parent, from the cut.
        ("<xsl:for-each select='outermost(//x)'><xsl:value-of select='name(..)'/>;</xsl:for-each>", "doc;z;doc;"),
    ] {
        assert_eq!(read_with("", content, nested), (expected.to_owned(), Read::Each), "{content}");
    }
    // Other calls are not taken so.
    assert_ne!(read_with("", "<xsl:for-each select='reverse(//x)'><xsl:value-of select='@n'/></xsl:for-each>", nested).1, Read::Each);
}

#[test]
fn positions_among_a_parent_s_children_are_counted_as_the_stream_is_read() {
    let xs = "xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='xs'";
    for (content, expected) in [
        ("<xsl:for-each select='doc/sec/item[position() lt 2]'><i p='{position()}'><xsl:value-of select='@id'/></i></xsl:for-each>".to_owned(), "<i p=\"1\">i1</i><i p=\"2\">i3</i>"),
        ("<xsl:for-each select='doc/sec/item[2]'><xsl:value-of select='@id'/></xsl:for-each>".to_owned(), "i2"),
        ("<xsl:for-each select='/doc/sec/item[position() ge 2]'><xsl:value-of select='@id'/></xsl:for-each>".to_owned(), "i2"),
        ("<xsl:for-each select='doc/sec/*[position() = 2 to 3]'><xsl:value-of select='name()'/>;</xsl:for-each>".to_owned(), "item;note;"),
        ("<xsl:for-each select='doc/sec[2]'><xsl:value-of select='@n'/></xsl:for-each>".to_owned(), "2"),
        // The parent, from the cut (xslt30-test si-iterate-008).
        ("<xsl:iterate select='doc/sec/item[position() lt 5]'><xsl:value-of select='name(..)'/></xsl:iterate>".to_owned(), "secsecsec"),
        (format!("<xsl:iterate select='doc/sec/item[1]' {xs}><xsl:param name='n' as='xs:integer' select='0'/><xsl:on-completion><total n='{{$n}}'/></xsl:on-completion><xsl:value-of select='@id'/><xsl:next-iteration><xsl:with-param name='n' select='$n + 1'/></xsl:next-iteration></xsl:iterate>"), "i1i3<total n=\"2\"/>"),
    ] {
        assert_eq!(read_with("", &content, DOC), (expected.to_owned(), Read::Each), "{content}");
    }
    // Not counted per parent: a predicate before the last step, or a step down past the element children.
    for content in ["<xsl:for-each select='doc/sec[1]/item[1]'><xsl:value-of select='@id'/></xsl:for-each>", "<xsl:for-each select='//item[1]'><xsl:value-of select='@id'/></xsl:for-each>"] {
        assert_ne!(read_with("", content, DOC).1, Read::Each, "{content}");
    }
    // Under the document element, the parent does not come again: the rest is not read once the last position is
    // taken (chapter 2, streamed validation). Read whole, the document is an error.
    let broken = "<doc><sec n='1'/><sec n='2'/><oops></doc>";
    let content = "<xsl:for-each select='doc/sec[1]'><xsl:value-of select='@n'/></xsl:for-each>";
    let (streamed, _, _, eaches) = run("", &format!("<xsl:source-document href='{D}' streamable='yes'>{content}</xsl:source-document>"), broken);
    let (whole, _, _, _) = run("", &format!("<xsl:source-document href='{D}'>{content}</xsl:source-document>"), broken);
    assert_eq!((streamed.as_str(), eaches), ("1", 1));
    assert!(whole.contains("FODC0002"), "{whole}");
}

#[test]
fn what_is_taken_from_an_ancestor_is_only_what_it_holds() {
    for (content, expected, read) in [
        ("<xsl:value-of select='insert-before(//item/b/ancestor::*/data(@*), 2, \"x\")' separator='|'/>", "1|x|1|i2", Read::Projected),
        ("<xsl:value-of select='//b/ancestor::*/string(@*[1])' separator='|'/>", "1|1|i2", Read::Projected),
        // The string of an ancestor is more than a projection or a cut holds of it.
        ("<xsl:value-of select='exists(//b/ancestor::sec/string(.)[. = \"onetwo\"])'/>", "true", Read::Whole),
        ("<xsl:value-of select='count(//b/ancestor::sec/(.)/string())'/>", "1", Read::Whole),
        ("<xsl:for-each select='//b'><xsl:value-of select='exists(ancestor::sec/string(.)[. = \"onetwo\"])'/></xsl:for-each>", "true", Read::Whole),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), read), "{content}");
    }
}

#[test]
fn streamed_and_whole_agree_on_paths_that_go_up_and_down() {
    // Every streamed shape must give what the whole document gives, whether it streams or not (read_with asserts
    // it): paths up from what is selected, then down, to attributes or into functions, used in several ways.
    let doc = "<doc a='1' t='top'>lead<sec n='1'>s1<item id='i1'>one</item><item id='i2'><b k='x'>two</b>tail</item></sec><other o='o'>oo</other><sec n='2'><item id='i3'/><note><item id='i4'>four<b k='y'>bb</b></item></note></sec>end</doc>";
    let ups = ["", "/..", "/ancestor::*", "/ancestor::sec", "/ancestor-or-self::*", "/../..", "/ancestor::*[@n]", "/ancestor::*[1]"];
    let tails = ["", "/@*", "/data(@*)", "/string()", "/string(.)", "/name()", "/(.)", "/node()", "/text()", "/(.)/string()", "/(@*, .)", "/self::sec/string()"];
    let uses = ["{X}", "count({X})", "exists(({X})[. = 's1onetwotail'])", "count({X}[. = 's1onetwotail'])", "string-join(({X}) ! string(), ',')", "head({X}) ! name()"];
    for up in ups {
        for tail in tails {
            for using in uses {
                let at_doc = using.replace("{X}", &format!("//b{up}{tail}"));
                let at_item = using.replace("{X}", &format!("b{up}{tail}"));
                for content in [
                    format!("<xsl:value-of select=\"{at_doc}\" separator='|'/>"),
                    format!("<xsl:for-each select='//item'><v><xsl:value-of select=\"{at_item}\" separator='|'/></v></xsl:for-each>"),
                ] {
                    read_with("", &content, doc);
                }
            }
        }
    }
}

#[test]
fn a_for_each_group_over_a_path_down_groups_the_items_as_they_are_read() {
    for (content, expected) in [
        (
            "<xsl:for-each-group select='//item' group-adjacent='boolean(node())'><g k='{current-grouping-key()}' n='{position()}'><xsl:value-of select='current-group()/@id'/></g></xsl:for-each-group>",
            "<g k=\"true\" n=\"1\">i1 i2</g><g k=\"false\" n=\"2\">i3</g><g k=\"true\" n=\"3\">i4</g>",
        ),
        (
            "<out><xsl:for-each-group select='doc/sec/*' group-starting-with='item[@id = \"i3\"]'><g><xsl:copy-of select='current-group()'/></g></xsl:for-each-group></out>",
            "<out><g><item id=\"i1\">one</item><item id=\"i2\"><b>two</b></item></g><g><item id=\"i3\"/><note><item id=\"i4\">four</item></note></g></out>",
        ),
        ("<xsl:for-each-group select='//item' group-ending-with='item[@id = \"i2\"]'><xsl:value-of select='count(current-group()), @id'/>;</xsl:for-each-group>", "2 i1;2 i3;"),
        ("<xsl:for-each-group select='doc/none' group-adjacent='.'><x/></xsl:for-each-group>", ""),
        ("<xsl:for-each-group select='//item' group-adjacent='(1, 2)'><x/></xsl:for-each-group>", ""),
    ] {
        let (out, read) = read_with("", content, DOC);
        assert_eq!(read, Read::Each, "{content}");
        if !expected.is_empty() {
            assert_eq!(out, expected, "{content}");
        }
    }
    assert!(read_with("", "<xsl:for-each-group select='//item' group-adjacent='(1, 2)'><x/></xsl:for-each-group>", DOC).0.contains("XTTE1100"));
    for content in [
        // Groups by key: every item is needed before the first group.
        "<xsl:for-each-group select='//item' group-by='boolean(node())'><xsl:value-of select='@id'/></xsl:for-each-group>",
        "<xsl:for-each-group select='//item' group-adjacent='1'><xsl:sort select='@id'/><xsl:value-of select='@id'/></xsl:for-each-group>",
        "<xsl:for-each-group select='//item' group-adjacent='1'><xsl:value-of select='last()'/></xsl:for-each-group>",
        // The items of a group come from several cuts, each with its own ancestors.
        "<xsl:for-each-group select='//item' group-adjacent='1'><xsl:value-of select='count(current-group()/..)'/></xsl:for-each-group>",
        // A pattern that looks under the node is not decided as it starts.
        "<xsl:for-each-group select='//item' group-starting-with='item[b]'><xsl:value-of select='@id'/></xsl:for-each-group>",
    ] {
        // Not as the items are read (a projection may hold them).
        assert!(matches!(read_with("", content, DOC).1, Read::Whole | Read::Projected), "{content}");
    }
}

#[test]
fn templates_applied_to_each_item_run_on_its_cut_when_every_rule_can() {
    let rules = "<xsl:template match='item'><i><xsl:value-of select='@id'/><xsl:apply-templates/></i></xsl:template><xsl:template match='b'>[B]</xsl:template>";
    for (content, expected) in [
        ("<xsl:for-each select='doc/sec/item'><xsl:apply-templates select='.'/></xsl:for-each>", "<i>i1one</i><i>i2[B]</i><i>i3</i>"),
        ("<out><xsl:for-each-group select='//item' group-adjacent='boolean(node())'><g><xsl:apply-templates select='current-group()'/></g></xsl:for-each-group></out>", "<out><g><i>i1one</i><i>i2[B]</i></g><g><i>i3</i></g><g><i>i4four</i></g></out>"),
        ("<xsl:for-each select='//item'><xsl:apply-templates/>;</xsl:for-each>", "one;[B];;four;"),
    ] {
        assert_eq!(read_with(rules, content, DOC), (expected.to_owned(), Read::Each), "{content}");
    }
    // Parameters whose values hold no node of the document: atomic values, copies, new trees; tunnel ones too.
    let given = "<xsl:template match='item' mode='p'><xsl:param name='n'/><xsl:param name='c'/><xsl:param name='t' tunnel='yes'/><xsl:param name='r'/>[<xsl:value-of select='$n, @id, exists($c/..), $t, name($r/*)'/>]<xsl:apply-templates mode='p'/></xsl:template><xsl:template match='b' mode='p'><xsl:param name='t' tunnel='yes'/>(<xsl:value-of select='$t'/>)</xsl:template>";
    let content = "<xsl:for-each select='//item'><xsl:apply-templates select='.' mode='p'><xsl:with-param name='n' select='position() * 10'/><xsl:with-param name='c' select='copy-of(.)'/><xsl:with-param name='t' select='string(@id)' tunnel='yes'/><xsl:with-param name='r'><x/></xsl:with-param></xsl:apply-templates></xsl:for-each>";
    assert_eq!(read_with(given, content, DOC), ("[10 i1 false i1 x]one[20 i2 false i2 x](i2)[30 i3 false i3 x][40 i4 false i4 x]four".to_owned(), Read::Each));
    // At the document node, on a projection.
    let content = "<xsl:apply-templates select='//item' mode='p'><xsl:with-param name='t' select='concat(\"t\", count(//sec))' tunnel='yes'/></xsl:apply-templates>";
    assert_eq!(read_with(given, content, DOC).1, Read::Projected);
    for (declarations, content) in [
        // A rule whose pattern looks under the node.
        (format!("{rules}<xsl:template match='item[b]' priority='9'>X</xsl:template>"), "<xsl:for-each select='//item'><xsl:apply-templates select='.'/></xsl:for-each>"),
        // A rule that looks beside the node.
        (format!("{rules}<xsl:template match='i' mode='m'><xsl:value-of select='count(preceding-sibling::*)'/></xsl:template>"), "<xsl:for-each select='//item'><xsl:apply-templates select='.'/></xsl:for-each>"),
        (rules.to_owned(), "<xsl:for-each select='//item'><xsl:apply-templates select='.' mode='#current'/></xsl:for-each>"),
        // A parameter that gives a node of the document.
        (rules.to_owned(), "<xsl:for-each select='//item'><xsl:apply-templates select='.'><xsl:with-param name='p' select='.'/></xsl:apply-templates></xsl:for-each>"),
        (rules.to_owned(), "<xsl:for-each select='//item'><xsl:apply-templates select='.'><xsl:with-param name='p' select='(1, *)'/></xsl:apply-templates></xsl:for-each>"),
        (rules.to_owned(), "<xsl:for-each select='//item'><xsl:apply-templates select='.'><xsl:with-param name='p' as='element()'><xsl:sequence select='.'/></xsl:with-param></xsl:apply-templates></xsl:for-each>"),
    ] {
        assert_eq!(read_with(&declarations, content, DOC).1, Read::Whole, "{declarations} {content}");
    }
}

#[test]
fn groups_within_a_streamed_group_and_forks_of_aggregates_are_streamed() {
    let nested = "<xsl:for-each-group select='doc/sec/*' group-starting-with='item[@id = \"i3\"]'><g><xsl:for-each-group select='current-group()' group-by='name()'><xsl:sort select='current-grouping-key()' order='descending'/><k n='{current-grouping-key()}' c='{count(current-group())}'/></xsl:for-each-group></g></xsl:for-each-group>";
    assert_eq!(read_with("", nested, DOC), ("<g><k n=\"item\" c=\"2\"/></g><g><k n=\"note\" c=\"1\"/><k n=\"item\" c=\"1\"/></g>".to_owned(), Read::Each));
    let adjacent = "<xsl:for-each-group select='//item' group-ending-with='item[@id = \"i2\"]'><xsl:for-each-group select='current-group()' group-adjacent='boolean(node())'>[<xsl:value-of select='current-group()/@id'/>]</xsl:for-each-group></xsl:for-each-group>";
    assert_eq!(read_with("", adjacent, DOC), ("[i1 i2][i3][i4]".to_owned(), Read::Each));
    // A nested group whose pattern looks under the node.
    let under = "<xsl:for-each-group select='//item' group-adjacent='1'><xsl:for-each-group select='current-group()' group-starting-with='item[b]'>.</xsl:for-each-group></xsl:for-each-group>";
    assert_eq!(read_with("", under, DOC).1, Read::Whole);
    let fork = "<xsl:fork><xsl:sequence select='count(//item)'/><xsl:sequence select='max(//sec/@n)'/></xsl:fork>";
    assert_eq!(read_with("", fork, DOC), ("4 2".to_owned(), Read::Folded));
    let projected = "<out><xsl:fork><xsl:sequence><a><xsl:value-of select='//item/@id'/></a></xsl:sequence><xsl:sequence select='count(doc/sec)'/></xsl:fork></out>";
    assert_eq!(read_with("", projected, DOC), ("<out><a>i1 i2 i3 i4</a>2</out>".to_owned(), Read::Projected));
}

#[test]
fn forks_whose_branches_group_iterate_or_fold_are_run_on_one_reading() {
    for (content, expected, read) in [
        // One grouping by key: its population held, an item's cut each, and grouped at the end.
        ("<xsl:fork><xsl:for-each-group select='//item' group-by='exists(node())'><xsl:sort select='current-grouping-key()'/><g k='{current-grouping-key()}'><xsl:value-of select='current-group()/@id'/></g></xsl:for-each-group></xsl:fork>", "<g k=\"false\">i3</g><g k=\"true\">i1 i2 i4</g>", Read::Fork),
        // Branches written in their order, the first as it is made; a folded one and one of the spine alone.
        ("<out><xsl:fork><xsl:sequence><xsl:for-each-group select='//item' group-adjacent='exists(b)'>[<xsl:value-of select='current-group()/@id'/>]</xsl:for-each-group></xsl:sequence><xsl:sequence select='count(//item)'/><xsl:sequence><xsl:for-each select='doc/sec'><s n='{@n}' c='{count(.//item)}'/></xsl:for-each></xsl:sequence><xsl:sequence select='\"end\"'/></xsl:fork></out>", "<out>[i1][i2][i3 i4]4<s n=\"1\" c=\"2\"/><s n=\"2\" c=\"2\"/>end</out>", Read::Fork),
        // A group-by branch after a for-each: held, as every branch but the first.
        ("<xsl:fork><xsl:sequence><xsl:for-each select='//sec'><xsl:value-of select='@n'/></xsl:for-each></xsl:sequence><xsl:sequence><xsl:for-each-group select='//item' group-by='string-length(@id)'><xsl:sort select='count(current-group())' order='descending'/>(<xsl:value-of select='current-grouping-key(), count(current-group())'/>)</xsl:for-each-group></xsl:sequence></xsl:fork>", "12(2 4)", Read::Fork),
        // An iterate that breaks off while another branch goes on; its on-completion is not run.
        ("<xsl:fork xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:sequence><xsl:iterate select='//item'><xsl:param name='n' select='0' as='xs:integer'/><xsl:on-completion>done</xsl:on-completion><xsl:choose><xsl:when test='$n = 2'><xsl:break select='\"stop\"'/></xsl:when><xsl:otherwise><xsl:value-of select='@id'/><xsl:next-iteration><xsl:with-param name='n' select='$n + 1'/></xsl:next-iteration></xsl:otherwise></xsl:choose></xsl:iterate></xsl:sequence><xsl:sequence><xsl:iterate select='//sec'><xsl:on-completion>done</xsl:on-completion><xsl:value-of select='@n'/></xsl:iterate></xsl:sequence><xsl:sequence select='count(//note)'/></xsl:fork>", "i1i2stop12done1", Read::Fork),
        // Groups that hold items whose nodes nest: not as they are read, from a projection.
        ("<xsl:fork><xsl:for-each-group select='//sec | //sec//item' group-by='name()'><xsl:value-of select='current-grouping-key(), count(current-group())'/>;</xsl:for-each-group></xsl:fork>", "sec 2;item 4;", Read::Projected),
        ("<xsl:fork><xsl:sequence><xsl:for-each select='//sec'><xsl:value-of select='@n'/></xsl:for-each></xsl:sequence><xsl:sequence><xsl:for-each select='//item'><xsl:value-of select='@id'/></xsl:for-each></xsl:sequence></xsl:fork>", "12i1i2i3i4", Read::Fork),
        // A group whose content goes up from its items: not as they are read, from a projection.
        ("<xsl:fork><xsl:for-each-group select='//item' group-by='@id'><xsl:value-of select='../@n'/></xsl:for-each-group></xsl:fork>", "112", Read::Projected),
        // A branch the stream cannot give: read whole.
        ("<xsl:fork><xsl:sequence select='//item[last()]/@id'/><xsl:for-each-group select='//item' group-by='1'>x</xsl:for-each-group></xsl:fork>", "XTSE0010", Read::Whole),
        ("<xsl:fork><xsl:sequence><xsl:for-each select='//item'><xsl:value-of select='@id'/></xsl:for-each></xsl:sequence><xsl:sequence select='string-join(//sec/@n, \"-\")'/></xsl:fork>", "i1i2i3i41-2", Read::Projected),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), read), "{content}");
    }
}

#[test]
fn stylesheet_functions_and_attribute_sets_that_stay_within_a_cut_are_streamed() {
    let functions = "<xsl:function name='p:label'><xsl:param name='n'/><xsl:sequence select='concat($n/@id, \":\", string($n), \"/\", $n/../@n)'/></xsl:function>\
        <xsl:function name='p:depth'><xsl:param name='n'/><xsl:sequence select='if ($n/*) then 1 + max($n/* ! p:depth(.)) else 0'/></xsl:function>\
        <xsl:function name='p:twice'><xsl:param name='n'/><xsl:sequence select='p:depth($n) * 2'/></xsl:function>\
        <xsl:attribute-set name='p:ids'><xsl:attribute name='id' select='@id'/></xsl:attribute-set>\
        <xsl:attribute-set name='p:more' use-attribute-sets='p:ids'><xsl:attribute name='d' select='p:depth(.)'/></xsl:attribute-set>";
    for (content, expected, read) in [
        // On each item's cut: a function may go up to an ancestor's attribute, and call itself.
        ("<xsl:for-each select='//item'><xsl:value-of select='p:label(.)'/>;</xsl:for-each>", "i1:one/1;i2:two/1;i3:/2;i4:four/;", Read::Each),
        ("<xsl:for-each select='doc/sec'><xsl:value-of select='p:twice(.)'/></xsl:for-each>", "44", Read::Each),
        ("<xsl:for-each select='//item'><i xsl:use-attribute-sets='p:more'/></xsl:for-each>", "<i id=\"i1\" d=\"0\"/><i id=\"i2\" d=\"1\"/><i id=\"i3\" d=\"0\"/><i id=\"i4\" d=\"0\"/>", Read::Each),
        ("<xsl:for-each select='//item'><xsl:element name='e' use-attribute-sets='p:ids'/></xsl:for-each>", "<e id=\"i1\"/><e id=\"i2\"/><e id=\"i3\"/><e id=\"i4\"/>", Read::Each),
        // A group's content may call a function that does not go up.
        ("<xsl:for-each-group select='//item' group-adjacent='boolean(node())'>[<xsl:value-of select='current-group() ! p:depth(.)'/>]</xsl:for-each-group>", "[0 1][0][0]", Read::Each),
        // On the projection: the function's argument is a path the projection keeps whole.
        ("<xsl:value-of select='p:depth(doc)'/>", "3", Read::Projected),
    ] {
        assert_eq!(read_with(functions, content, DOC), (expected.to_owned(), read), "{content}");
    }
    for (declarations, content) in [
        // A function that looks beside its argument.
        ("<xsl:function name='p:f'><xsl:param name='n'/><xsl:sequence select='count($n/following-sibling::*)'/></xsl:function>", "<xsl:for-each select='//item'><xsl:value-of select='p:f(.)'/></xsl:for-each>"),
        // One that calls a function that does.
        ("<xsl:function name='p:f'><xsl:param name='n'/><xsl:sequence select='count($n/following-sibling::*)'/></xsl:function><xsl:function name='p:g'><xsl:param name='n'/><xsl:sequence select='p:f($n)'/></xsl:function>", "<xsl:for-each select='//item'><xsl:value-of select='p:g(.)'/></xsl:for-each>"),
        // One that puts nodes together.
        ("<xsl:function name='p:f'><xsl:param name='n'/><xsl:sequence select='count($n | $n/*)'/></xsl:function>", "<xsl:for-each select='//item'><xsl:value-of select='p:f(.)'/></xsl:for-each>"),
        // An attribute set that looks beside the node, and one used at the document node.
        ("<xsl:attribute-set name='p:s'><xsl:attribute name='c' select='count(preceding-sibling::*)'/></xsl:attribute-set>", "<xsl:for-each select='//item'><i xsl:use-attribute-sets='p:s'/></xsl:for-each>"),
        (functions, "<out xsl:use-attribute-sets='p:ids'><xsl:value-of select='count(//item)'/></out>"),
        // A set asking for last(), which a streamed item cannot tell.
        ("<xsl:attribute-set name='p:s'><xsl:attribute name='n' select='last()'/></xsl:attribute-set>", "<xsl:for-each select='//item'><i xsl:use-attribute-sets='p:s'/></xsl:for-each>"),
    ] {
        assert_eq!(read_with(declarations, content, DOC).1, Read::Whole, "{declarations} {content}");
    }
    // A group's content calling one that goes up: not as the items are read (each cut has its own ancestors), from
    // a projection, which holds the ancestors.
    let content = "<xsl:for-each-group select='//item' group-adjacent='1'><xsl:value-of select='current-group() ! p:label(.)'/></xsl:for-each-group>";
    assert_eq!(read_with(functions, content, DOC).1, Read::Projected);
}

#[test]
fn a_path_up_may_end_in_the_name_of_where_it_went() {
    let label = "<xsl:function name='p:up'><xsl:param name='n'/><xsl:sequence select='concat($n/../name(), \"/\", $n/ancestor::doc/local-name())'/></xsl:function>";
    for (content, expected) in [
        ("<xsl:for-each select='//item'><xsl:value-of select='../name()'/>;</xsl:for-each>", "sec;sec;sec;note;"),
        ("<xsl:for-each select='//item'><xsl:value-of select='p:up(.)'/>;</xsl:for-each>", "sec/doc;sec/doc;sec/doc;note/doc;"),
    ] {
        assert_eq!(read_with(label, content, DOC), (expected.to_owned(), Read::Each), "{content}");
    }
    // Not a name: the parent's value, or the name of a node beside.
    for content in ["<xsl:for-each select='//item'><xsl:value-of select='../string()'/></xsl:for-each>", "<xsl:for-each select='//item'><xsl:value-of select='../preceding-sibling::*[1]/name()'/></xsl:for-each>"] {
        assert_eq!(read_with("", content, DOC).1, Read::Whole, "{content}");
    }
}

#[test]
fn unions_intersections_and_differences_of_paths_down_are_read_from_a_projection() {
    let other = "<xsl:variable name='x'><item id='z'/></xsl:variable>";
    let with_other = format!("{other}<xsl:value-of select='count(//item union $x/item)'/>");
    let without_other = format!("{other}<xsl:value-of select='count((//item union $x/item) except $x/item)'/>");
    for (content, expected) in [
        ("<xsl:value-of select='string-join((doc/sec/item union //note/item)/@id, \",\")'/>", "i1,i2,i3,i4"),
        ("<xsl:value-of select='string-join((//note/item | doc/sec/item)/@id, \",\")'/>", "i1,i2,i3,i4"),
        ("<xsl:value-of select='(//item[b] | doc/other)/name()'/>", "item other"),
        ("<xsl:value-of select='count(doc/sec | doc/other)'/>", "3"),
        ("<xsl:value-of select='count(//item except //note/item)'/>", "3"),
        ("<xsl:value-of select='(//item intersect doc/sec/item)/@id'/>", "i1 i2 i3"),
        ("<xsl:value-of select='sum((doc/sec/item union doc/sec/note/item)/string-length(.))'/>", "10"),
        (with_other.as_str(), "5"),
        (without_other.as_str(), "4"),
    ] {
        assert_eq!(both(content), (expected.to_owned(), true), "{content}");
    }
    // Comparing nodes still reads the document whole, as does a union with the document node.
    for content in ["<xsl:value-of select='//item[1] is //item[1]'/>", "<xsl:value-of select='count(/ | //item)'/>"] {
        assert!(!both(content).1, "{content}");
    }
}

#[test]
fn copies_are_built_on_the_projection() {
    let doc = "<doc xmlns:q='urn:q'><x q:a='1'>one</x><y/><x xml:space='preserve'> <z/> </x></doc>";
    for (content, expected) in [
        ("<xsl:for-each select='doc/x'><xsl:copy><xsl:value-of select='.'/></xsl:copy></xsl:for-each>", "<x xmlns:q=\"urn:q\">one</x><x xmlns:q=\"urn:q\">  </x>"),
        ("<xsl:for-each select='doc/x'><xsl:copy copy-namespaces='no'><xsl:copy-of select='@*'/></xsl:copy></xsl:for-each>", "<x xmlns:q=\"urn:q\" q:a=\"1\"/><x xml:space=\"preserve\"/>"),
        ("<e><xsl:for-each select='doc/x/@*'><xsl:copy/></xsl:for-each></e>", "<e xmlns:q=\"urn:q\" q:a=\"1\" xml:space=\"preserve\"/>"),
        ("<xsl:copy select='doc/x[1]'><n><xsl:value-of select='name(), count(*)'/></n></xsl:copy>", "<x xmlns:q=\"urn:q\"><n>x 0</n></x>"),
        ("<xsl:copy select='doc/x[2]' use-attribute-sets='s'/>", "<x xmlns:q=\"urn:q\" a=\"x\"/>"),
        // The document node copied, its content at the document node.
        ("<xsl:variable name='d'><xsl:copy><e n='{count(doc/x)}'/></xsl:copy></xsl:variable><xsl:value-of select='$d/e/@n, $d instance of document-node()'/>", "2 true"),
        // Nothing read from the document: the projection keeps no element.
        ("<out>x</out>", "<out>x</out>"),
    ] {
        assert_eq!(both_with("<xsl:attribute-set name='s'><xsl:attribute name='a' select='name()'/></xsl:attribute-set>", content, doc), (expected.to_owned(), true), "{content}");
    }
    // A copy whose content goes beyond the item it copies.
    assert!(!both_with("", "<xsl:copy select='doc/x[1]'><xsl:value-of select='count(../y)'/></xsl:copy>", doc).1);
}

#[test]
fn function_references_and_secondary_results_are_read_from_a_projection() {
    let add = "<xsl:function name='p:add'><xsl:param name='a'/><xsl:param name='b'/><xsl:sequence select='$a + $b'/></xsl:function><xsl:function name='p:up'><xsl:param name='n'/><xsl:sequence select='$n/..'/></xsl:function>";
    for (content, expected) in [
        ("<xsl:value-of select='fold-left(doc/sec/item/string-length(.), 0, p:add#2)'/>", "6"),
        ("<xsl:value-of select='string-join(for-each(//item/@id, upper-case#1), \",\")'/>", "I1,I2,I3,I4"),
        ("<xsl:value-of select='string-join(sort(//item, (), name#1)!@id, \",\")'/>", "i1,i2,i3,i4"),
        ("<xsl:for-each select='doc/sec'><xsl:value-of select='fold-left(item/@id, \"\", concat#2)'/></xsl:for-each>", "i1i2i3"),
        ("<xsl:result-document><r n='{count(//item)}'/></xsl:result-document>", "<r n=\"4\"/>"),
    ] {
        assert_eq!(both_with(add, content, DOC), (expected.to_owned(), true), "{content}");
    }
    // References that read their focus, look outside, or call a function that goes up.
    for content in [
        "<xsl:value-of select='count(for-each(//item, root#1))'/>",
        "<xsl:value-of select='for-each(//item, lang#1)'/>",
        "<xsl:value-of select='for-each(//item, p:up#1)/@n'/>",
        "<xsl:value-of select='name#0()'/>",
    ] {
        assert!(!both_with(add, content, DOC).1, "{content}");
    }
}

#[test]
fn maps_and_arrays_are_called_with_literal_keys_on_a_projection() {
    let side = "<xsl:variable name='side' select='function($n) { if ($n instance of node()) then count($n/following-sibling::*) else $n * 2 }'/>";
    for (content, expected) in [
        ("<xsl:variable name='m' select='map{\"n\": count(//item), \"ids\": //item/@id/string()}'/><xsl:value-of select='$m(\"n\"), $m(\"ids\")'/>", "4 i1 i2 i3 i4"),
        ("<xsl:for-each select='doc/sec'><xsl:variable name='m' select='map{\"n\": string(@n), \"c\": count(item)}'/><s n='{$m(\"n\")}' c='{$m(\"c\")}'/></xsl:for-each>", "<s n=\"1\" c=\"2\"/><s n=\"2\" c=\"1\"/>"),
        ("<xsl:variable name='a' select='[//item/@id/string(), doc/sec/@n/string()]'/><xsl:value-of select='$a(2), count($a(1))'/>", "1 2 4"),
        // A function from outside the content, given a literal: nothing of the document.
        ("<xsl:value-of select='$side(1)'/>", "2"),
    ] {
        assert_eq!(both_with(side, content, DOC), (expected.to_owned(), true), "{content}");
    }
    // A call given what is read from the document, or with a key that is not a literal.
    for content in [
        "<xsl:value-of select='$side(doc/sec[1])'/>",
        "<xsl:for-each select='doc/sec'><xsl:value-of select='$side(.)'/></xsl:for-each>",
        "<xsl:variable name='m' select='map{\"1\": 1}'/><xsl:value-of select='$m(string(count(doc/sec)))'/>",
        "<xsl:value-of select='doc/sec[1] => $side()'/>",
    ] {
        assert!(!both_with(side, content, DOC).1, "{content}");
    }
}

#[test]
fn groups_of_what_paths_select_are_made_on_a_projection() {
    for (content, expected, read) in [
        ("<xsl:for-each-group select='//item' group-by='../@n'><g n='{current-grouping-key()}' c='{count(current-group())}'><xsl:value-of select='current-group()/@id'/></g></xsl:for-each-group>", "<g n=\"1\" c=\"2\">i1 i2</g><g n=\"2\" c=\"1\">i3</g>", Read::Projected),
        ("<xsl:for-each-group select='doc/sec/item[position() lt 3]' group-adjacent='exists(b)'><xsl:value-of select='position(), current-group()/@id'/>;</xsl:for-each-group>", "1 i1;2 i2;3 i3;", Read::Projected),
        ("<xsl:for-each-group select='//item' group-starting-with='item[@id = \"i3\"]'><xsl:sort select='current-group()[1]/@id' order='descending'/><xsl:value-of select='current-group()/@id'/>;</xsl:for-each-group>", "i3 i4;i1 i2;", Read::Projected),
        ("<xsl:fork><xsl:for-each-group select='//item, doc/sec' group-by='name()'><xsl:value-of select='current-grouping-key(), count(current-group())'/>;</xsl:for-each-group></xsl:fork>", "item 4;sec 2;", Read::Projected),
        // "." matches every item: each group ends at its one item, as the stream is read.
        ("<xsl:for-each-group select='doc/sec' group-ending-with='.'><xsl:value-of select='@n'/></xsl:for-each-group>", "12", Read::Each),
    ] {
        assert_eq!(read_with("", content, DOC), (expected.to_owned(), read), "{content}");
    }
    // A key that is the document node (current()), or a group that looks beside its items.
    for content in [
        "<xsl:for-each-group select='//item' group-by='count(current()//sec)'><xsl:value-of select='current-grouping-key()'/></xsl:for-each-group>",
        "<xsl:for-each-group select='//item' group-by='@id'><xsl:value-of select='count(current-group()/following-sibling::*)'/></xsl:for-each-group>",
    ] {
        assert!(!both(content).1, "{content}");
    }
}

#[test]
fn templates_are_applied_to_what_paths_select_on_a_projection() {
    let rules = "<xsl:template match='item' mode='m'>[<xsl:value-of select='@id, ../@n, count(*)'/>]</xsl:template><xsl:template match='sec' mode='m'>(<xsl:apply-templates mode='m'/>)</xsl:template>";
    for (content, expected) in [
        // (A plain path of child steps is streamed as template rules are: stream_modes.)
        ("<xsl:apply-templates select='//sec' mode='m'/>", "([i1 1 0][i2 1 1])([i3 2 0][i4  0])"),
        ("<xsl:apply-templates select='if (count(//item) gt 3) then doc/sec[2] else ()' mode='m'/>", "([i3 2 0][i4  0])"),
        ("<xsl:apply-templates select='//item | doc/other' mode='m'/>", "[i1 1 0][i2 1 1][i3 2 0][i4  0]"),
        ("<xsl:for-each select='doc/sec'><xsl:sort select='@n' order='descending'/><xsl:apply-templates select='item' mode='m'/></xsl:for-each>", "[i3 2 0][i1 1 0][i2 1 1]"),
    ] {
        let (out, read) = read_with(rules, content, DOC);
        assert_eq!((out.replace(char::is_whitespace, ""), read), (expected.replace(' ', ""), Read::Projected), "{content}");
    }
    // A rule that looks beside its node (any mode), the children of the document node, or #current: read whole.
    let beside = format!("{rules}<xsl:template match='other' mode='n'><xsl:value-of select='count(preceding-sibling::*)'/></xsl:template>");
    assert!(!both_with(&beside, "<xsl:apply-templates select='//sec' mode='m'/>", DOC).1);
    assert!(!both_with(rules, "<out><xsl:apply-templates mode='m'/></out><xsl:value-of select='count(//item)'/>", DOC).1);
    assert!(!both_with(rules, "<xsl:apply-templates select='//sec' mode='#current'/>", DOC).1);
}

#[test]
fn ancestors_that_are_only_named_or_tested_are_read_from_a_projection() {
    for (content, expected) in [
        ("<xsl:value-of select='(//item[@id = \"i4\"]/ancestor::*) ! name()'/>", "doc sec note"),
        ("<xsl:value-of select='(if (exists(//b)) then doc/sec/item/b/.. else ()) ! local-name()'/>", "item"),
        ("<xsl:value-of select='if (//b/ancestor::sec) then \"yes\" else \"no\"'/>", "yes"),
        ("<xsl:for-each select='doc/sec'><xsl:value-of select='(item/.., note/..) ! name()'/>;</xsl:for-each>", "sec;sec sec;"),
    ] {
        assert_eq!(both(content), (expected.to_owned(), true), "{content}");
    }
    // Ancestors that are copied, counted after a step down, or named after another operand.
    for content in [
        "<xsl:copy-of select='//b/ancestor::sec'/>",
        "<xsl:value-of select='(//b/ancestor::sec) ! count(*)'/>",
        "<xsl:value-of select='(//b/..) ! string() ! upper-case(.)'/>",
    ] {
        assert!(!both(content).1, "{content}");
    }
}

#[test]
fn predicates_on_attributes_look_at_the_attribute_and_current_is_the_instruction_s_item() {
    for (content, expected) in [
        ("<xsl:value-of select='//item/@id[. = (\"i2\", \"i4\")]'/>", "i2 i4"),
        ("<xsl:value-of select='doc/sec/item/@id[ends-with(., \"3\")]'/>", "i3"),
        ("<xsl:value-of select='doc/sec/@n[name(..) = \"sec\"][. = 2]'/>", "2"),
        ("<xsl:value-of select='doc/sec/item/@id[../../@n = 2]'/>", "i3"),
        ("<xsl:value-of select='count(//item/@id[string-length(.) = 2])'/>", "4"),
        ("<xsl:for-each select='doc/sec'><xsl:value-of select='item/@id[current()/@n = 1]'/>;</xsl:for-each>", "i1 i2;;"),
    ] {
        assert_eq!(both(content), (expected.to_owned(), true), "{content}");
    }
    // At the document node, current() in a predicate is the document node: read whole, in every shape; and a
    // predicate that looks down from the attribute's element.
    for content in [
        "<xsl:value-of select='count(doc/sec[exists(current()//other)])'/>",
        "<xsl:value-of select='doc/sec[exists(current()//other)]/@n'/>",
        "<xsl:for-each select='doc/sec[exists(current()//other)]'><xsl:value-of select='@n'/></xsl:for-each>",
        "<xsl:iterate select='doc/sec[exists(current()//other)]'><xsl:value-of select='@n'/></xsl:iterate>",
        "<xsl:fork><xsl:sequence select='count(doc/sec[exists(current()//other)])'/><xsl:sequence select='count(//item)'/></xsl:fork>",
        "<xsl:value-of select='//item/@id[current()//other]'/>",
        "<xsl:value-of select='doc/sec/@n[../item/@id = \"i3\"]'/>",
    ] {
        let (out, read) = both(content);
        assert!(!read, "{content}");
        assert!(!out.is_empty() && out != "0", "{content}: {out}");
    }
}

#[test]
fn maps_built_from_paths_are_read_from_a_projection() {
    for (content, expected) in [
        ("<xsl:variable name='m' as='map(*)'><xsl:map><xsl:for-each select='//item'><xsl:map-entry key='string(@id)' select='string(.)'/></xsl:for-each></xsl:map></xsl:variable><xsl:value-of select='count($m?*), $m(\"i4\")'/>", "4 four"),
        ("<xsl:variable name='m' as='map(*)'><xsl:map><xsl:map-entry key='\"n\"' select='count(//sec)'/></xsl:map></xsl:variable><xsl:value-of select='$m?n'/>", "2"),
    ] {
        assert_eq!(both(content), (expected.to_owned(), true), "{content}");
    }
    // A key that looks beside its item.
    assert!(!both("<xsl:variable name='m' as='map(*)'><xsl:map><xsl:for-each select='//item'><xsl:map-entry key='count(preceding::*)' select='1'/></xsl:for-each></xsl:map></xsl:variable><xsl:value-of select='count($m?*)'/>").1);
}

#[test]
fn ancestors_that_pass_through_head_and_the_like_and_are_only_named_are_read_from_a_projection() {
    for (content, expected) in [
        ("<xsl:value-of select='head(//b/ancestor::*) ! name()'/>", "doc"),
        ("<xsl:value-of select='reverse(//item[@id = \"i4\"]/ancestor::*) ! local-name()'/>", "note sec doc"),
        ("<xsl:value-of select='insert-before(subsequence(//b/ancestor::*, 2), 1, //b/..) ! name()'/>", "item sec item"),
        ("<xsl:value-of select='count(//item/..), exists(tail(//b/..))'/>", "3 false"),
    ] {
        assert_eq!(both(content), (expected.to_owned(), true), "{content}");
    }
    // Ancestors whose strings are read after head().
    assert!(!both("<xsl:value-of select='head(//b/ancestor::sec) ! string()'/>").1);
}

#[test]
fn shapes_give_the_accumulators_their_values() {
    let accumulators = "<xsl:accumulator name='n' initial-value='0' streamable='yes'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>
        <xsl:accumulator name='d' initial-value='0' streamable='yes'><xsl:accumulator-rule match='*' select='$value + 1'/><xsl:accumulator-rule match='*' phase='end' select='$value - 1'/></xsl:accumulator>";
    let using = "use-accumulators='n d'";
    for (content, expected, read) in [
        ("<xsl:for-each select='//item'><i n='{accumulator-before(\"n\")}' d='{accumulator-before(\"d\")}' e='{accumulator-after(\"d\")}'/></xsl:for-each>", "<i n=\"1\" d=\"3\" e=\"2\"/><i n=\"2\" d=\"3\" e=\"2\"/><i n=\"3\" d=\"3\" e=\"2\"/><i n=\"4\" d=\"4\" e=\"3\"/>", Read::Each),
        ("<xsl:for-each select='//item'><xsl:value-of select='@id, accumulator-before(\"n\"), accumulator-before(\"d\")'/>;</xsl:for-each>", "i1 1 3;i2 2 3;i3 3 3;i4 4 4;", Read::Each),
        ("<xsl:for-each select='//text()'><xsl:value-of select='., accumulator-before(\"n\")'/>;</xsl:for-each>", "\n  0;one 1;two 2;\n  2;\n  2;four 4;\n 4;", Read::Each),
        // The items under a cut advance the accumulators too: a later cut has the values after them.
        ("<xsl:for-each select='doc/sec'><s n='{accumulator-before(\"n\")}' a='{accumulator-after(\"n\")}'/></xsl:for-each>", "<s n=\"0\" a=\"2\"/><s n=\"2\" a=\"4\"/>", Read::Each),
        ("<xsl:fork><xsl:sequence><xsl:for-each select='//item'><xsl:value-of select='accumulator-before(\"n\")'/></xsl:for-each></xsl:sequence><xsl:sequence select='count(//item)'/></xsl:fork>", "12344", Read::Fork),
        ("<xsl:value-of select='count(//item)'/>", "4", Read::Folded),
        // A projection reads the elements it keeps past the accumulators: the document is read whole.
        ("<xsl:value-of select='//item ! accumulator-before(\"n\")'/>", "1 2 3 4", Read::Whole),
        ("<xsl:fork><xsl:for-each-group select='//item' group-by='exists(node())'><xsl:sort select='current-grouping-key()'/><g k='{current-grouping-key()}'><xsl:value-of select='current-group() ! accumulator-before(\"n\")'/></g></xsl:for-each-group></xsl:fork>", "<g k=\"false\">3</g><g k=\"true\">1 2 4</g>", Read::Whole),
    ] {
        assert_eq!(read_using(accumulators, using, content, DOC), (expected.to_owned(), read), "{content}");
    }
}
