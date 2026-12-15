//! xsl:source-document (XSLT 3.0 section 18.1), and the accumulators applicable to the documents it and
//! xsl:merge-source read (section 18.2.2). This processor streams no document: streamable="yes" reads the document
//! whole, with the accumulators a streamed document has.

use std::sync::Arc;

use super::test_helpers::{XSL, run_xsl_dc};

const A: &str = "http://example.com/a.xml";
/// Nodes in document order: the document node, doc, item 1 (xml:id i1), item 2, sec, item 3.
const A_TEXT: &str = "<doc><item xml:id='i1'/><item/><sec><item/></sec></doc>";
const S: &str = "http://example.com/s.xml";
const S_TEXT: &str = "<r> <x/> </r>";

/// Counts the items.
const COUNT: &str = "<xsl:accumulator name='c' initial-value='0'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";
/// The same, declared streamable.
const STREAMED: &str = "<xsl:accumulator name='s' initial-value='0' streamable='yes'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:err='http://www.w3.org/2005/xqt-errors' exclude-result-prefixes='xs err'>{body}</xsl:stylesheet>")
}

/// The stylesheet run on source, A and S the only documents there are (each with its URI as a document read from it
/// has).
fn transform(xsl: &str, source: Option<&str>) -> String {
    run_xsl_dc(xsl, source, |dc| {
        let mut resources = crate::xpath::resources::Resources::none();
        for (uri, text) in [(A, A_TEXT), (S, S_TEXT)] {
            let options = crate::xml::ParseOptions { base_uri: uri.to_owned(), ..crate::xml::ParseOptions::default() };
            resources.documents.insert(uri.to_owned(), crate::tree::parse_document_at(text.as_bytes(), &options, uri).expect("the document parses"));
        }
        dc.resources = Arc::new(resources);
    })
}

/// The declarations, and body as the initial template's.
fn run(declarations: &str, body: &str) -> String {
    transform(&sheet(&format!("{declarations}<xsl:template name='xsl:initial-template'>{body}</xsl:template>")), None)
}

/// select's value, or the local name of the code of the error it raises.
fn caught(select: &str) -> String {
    format!("<xsl:value-of><xsl:try select=\"{select}\"><xsl:catch select='local-name-from-QName($err:code)'/></xsl:try></xsl:value-of>")
}

#[test]
fn the_document_is_the_focus() {
    let counted = "<xsl:value-of select='. instance of document-node(), position(), last(), count(//item)'/>";
    assert_eq!(run("", &format!("<xsl:source-document href='{A}'>{counted}</xsl:source-document>")), "true 1 1 3");
    // href is a value template; a relative one is resolved against the instruction's base URI.
    assert_eq!(run("<xsl:variable name='f' select=\"'a'\"/>", "<xsl:source-document href='http://example.com/{$f}.xml'><xsl:value-of select='count(//item)'/></xsl:source-document>"), "3");
    assert_eq!(run("", "<xsl:source-document href='a.xml' xml:base='http://example.com/'><xsl:value-of select='count(//item)'/></xsl:source-document>"), "3");
    // Its value is its content's: here, nodes of the document, which stay what they are outside.
    let returned = format!("<xsl:variable name='v' as='node()*'><xsl:source-document href='{A}'><xsl:sequence select='//item'/></xsl:source-document></xsl:variable><xsl:value-of select='count($v), document-uri(root($v[1]))'/>");
    assert_eq!(run("", &returned), format!("3 {A}"));
    // streamable="yes": read whole, the same answer (without last(), which a streamable body may not use: XTSE3430).
    let streamed = "<xsl:value-of select='. instance of document-node(), position(), count(//item)'/>";
    assert_eq!(run("", &format!("<xsl:source-document href='{A}' streamable='yes'>{streamed}</xsl:source-document>")), "true 1 3");
    assert_eq!(run("", &format!("<xsl:source-document href='{A}' streamable='yes'>{counted}</xsl:source-document>")), "XTSE3430");
    assert_eq!(run("", &format!("<xsl:source-document href='{A}' streamable='maybe'><x/></xsl:source-document>")), "XTSE0020");
    assert_eq!(run("", "<xsl:value-of select=\"element-available('xsl:source-document')\"/>"), "true");
}

#[test]
fn there_is_no_current_template_rule_inside() {
    // Section 6.8: an instruction that changes the focus clears it.
    let xsl = sheet(&format!("<xsl:template match='/'><xsl:source-document href='{A}'><xsl:next-match/></xsl:source-document></xsl:template>"));
    assert_eq!(transform(&xsl, Some("<r/>")), "XTDE0560");
}

#[test]
fn documents_that_cannot_be_read() {
    assert_eq!(run("", "<xsl:source-document href='http://example.com/none.xml'><x/></xsl:source-document>"), "FODC0002");
    // try-033: caught by xsl:try.
    let tried = "<xsl:try><xsl:source-document href='http://example.com/none.xml'><xsl:value-of select='count(//*)'/></xsl:source-document><xsl:catch errors='*'><xsl:value-of select='$err:code'/></xsl:catch></xsl:try>";
    assert_eq!(run("", tried), "err:FODC0002");
    assert_eq!(run("", "<xsl:source-document><x/></xsl:source-document>"), "XTSE0010");
}

#[test]
fn whitespace_is_stripped_as_from_other_documents() {
    let counted = format!("<xsl:source-document href='{S}'><xsl:value-of select='count(r/node())'/></xsl:source-document>");
    assert_eq!(run("<xsl:strip-space elements='r'/>", &counted), "1");
    assert_eq!(run("", &counted), "3");
}

#[test]
fn a_fragment_identifier_selects_the_element_with_that_id() {
    // docbook-004: the element whose ID it is becomes the context item.
    assert_eq!(run("", &format!("<xsl:source-document href='{A}#i1'><xsl:value-of select='name(.), position(), last()'/></xsl:source-document>")), "item 1 1");
    assert_eq!(run(COUNT, &format!("<xsl:source-document href='{A}#i1' use-accumulators='c'><xsl:value-of select=\"accumulator-before('c')\"/></xsl:source-document>")), "1");
    assert_eq!(run("", &format!("<xsl:source-document href='{A}#nope'><x/></xsl:source-document>")), "FODC0002");
}

#[test]
fn the_accumulators_are_those_use_accumulators_names() {
    let values = |attributes: &str, declarations: &str, name: &str| {
        run(declarations, &format!("<xsl:source-document href='{A}' {attributes}><xsl:value-of select=\"//item ! accumulator-before('{name}')\"/></xsl:source-document>"))
    };
    // None without use-accumulators (error-3362a); the ones it names; all with #all.
    assert_eq!(values("", COUNT, "c"), "XTDE3362");
    assert_eq!(values("use-accumulators=''", COUNT, "c"), "XTDE3362");
    assert_eq!(values("use-accumulators='c'", COUNT, "c"), "1 2 3");
    assert_eq!(values("use-accumulators='#all'", COUNT, "c"), "1 2 3");
    let both = format!("{COUNT}{STREAMED}");
    assert_eq!(values("use-accumulators='s'", &both, "c"), "XTDE3362");
    assert_eq!(values("use-accumulators='s'", &both, "s"), "1 2 3");
    assert_eq!(values("use-accumulators='nope'", COUNT, "c"), "XTSE3300");
    // streamable="yes": of those, only the streamable ones, as on a streamed document.
    assert_eq!(values("streamable='yes' use-accumulators='#all'", &both, "s"), "1 2 3");
    assert_eq!(values("streamable='yes' use-accumulators='#all'", &both, "c"), "XTDE3362");
    assert_eq!(values("streamable='true' use-accumulators='c s'", &both, "c"), "XTDE3362");
}

#[test]
fn a_document_read_with_other_accumulators_is_another_tree() {
    // fn:doc gives all accumulators; xsl:source-document, here, none: what is applicable to one does not change for
    // the other, before or after.
    let doc = format!("(doc('{A}')//item)[1] ! accumulator-before('c')");
    let inside = format!("{}|{}|{}", caught(&format!("(//item)[1] is (doc('{A}')//item)[1]")), caught(&doc), caught("(//item)[1] ! accumulator-before('c')"));
    let body = format!("{}|<xsl:source-document href='{A}'>{inside}</xsl:source-document>|{}", caught(&doc), caught(&doc));
    assert_eq!(run(COUNT, &body), "1|false|1|XTDE3362|1");
    // The tree read for other accumulators keeps the document's URIs and IDs.
    let uris = format!("<xsl:source-document href='{A}' use-accumulators='c'><xsl:value-of select=\"document-uri(.), base-uri(.), name(id('i1'))\"/></xsl:source-document>");
    assert_eq!(run(COUNT, &uris), format!("{A} {A} item"));
}

#[test]
fn reading_again_gives_the_same_tree() {
    // The same URI and accumulators: one tree, not one each time (an xsl:for-each reading it a thousand times).
    let read = format!("<xsl:variable name='v' as='node()*'><xsl:for-each select='1 to 1000'><xsl:source-document href='{A}' use-accumulators='c'><xsl:sequence select='.'/></xsl:source-document></xsl:for-each></xsl:variable><xsl:value-of select='count($v), count($v/.)'/>");
    assert_eq!(run(COUNT, &read), "1000 1");
}

#[test]
fn merge_sources_have_the_accumulators_they_name() {
    let merged = |attributes: &str| {
        let source = format!("<xsl:merge-source for-each-source=\"'{A}'\" select='//item' {attributes}><xsl:merge-key select='1'/></xsl:merge-source>");
        run(COUNT, &format!("<xsl:merge>{source}<xsl:merge-action><xsl:value-of select=\"current-merge-group() ! accumulator-before('c')\"/></xsl:merge-action></xsl:merge>"))
    };
    assert_eq!(merged("use-accumulators='c'"), "1 2 3");
    assert_eq!(merged(""), "XTDE3362");
    // A streamable merge source selects with a striding expression (//item is crawling: XTSE3430).
    assert_eq!(merged("use-accumulators='#all' streamable='yes'"), "XTSE3430");
    let striding = run(COUNT, &format!("<xsl:merge><xsl:merge-source for-each-source=\"'{A}'\" select='doc/item' use-accumulators='#all' streamable='yes'><xsl:merge-key select='1'/></xsl:merge-source><xsl:merge-action><xsl:value-of select=\"current-merge-group() ! accumulator-before('c')\"/></xsl:merge-action></xsl:merge>"));
    assert_eq!(striding, "XTDE3362");
}

#[test]
fn stream_available_is_whether_the_document_can_be_read() {
    // Section 18.1.3: xsl:source-document streamable="yes" reads the document whole, so whenever fn:doc would.
    assert_eq!(run("", &format!("<xsl:value-of select=\"stream-available('{A}'), stream-available('http://example.com/none.xml'), stream-available(())\"/>")), "true false false");
    assert_eq!(run("", "<xsl:value-of select=\"stream-available('a.xml')\" xml:base='http://example.com/'/>"), "true");
}

#[test]
fn validation_needs_a_schema_aware_processor() {
    assert_eq!(run("", &format!("<xsl:source-document href='{A}' validation='strict'><x/></xsl:source-document>")), "XTSE1660");
    assert_eq!(run("", &format!("<xsl:source-document href='{A}' type='xs:integer'><x/></xsl:source-document>")), "XTSE1660");
    assert_eq!(run("", &format!("<xsl:source-document href='{A}' validation='strip'><xsl:value-of select='count(//item)'/></xsl:source-document>")), "3");
}
