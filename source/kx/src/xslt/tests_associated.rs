//! The stylesheet a source document names with an xml-stylesheet processing instruction (associated.rs). The
//! expectations are the Recommendation's ("Associating Style Sheets with XML documents 1.0 (Second Edition)").

use std::sync::Arc;

use super::test_helpers::XSL;
use super::{CompileOptions, Transformer, associated_module, associated_stylesheet, compile};
use crate::tree::{Document, parse_document};
use crate::xdm::item::Item;
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;
use crate::xpath::resources::Resources;

const SOURCE_URI: &str = "http://example.com/s/doc.xml";

fn parsed(xml: &str, uri: &str) -> Arc<Document> {
    parse_document(xml.as_bytes(), &ParseOptions { base_uri: uri.to_owned(), ..ParseOptions::default() }).expect("the document parses")
}

/// What the document xml, at SOURCE_URI, names; "" when nothing.
fn named(xml: &str) -> String {
    associated_stylesheet(&parsed(xml, SOURCE_URI)).unwrap_or_default()
}

#[test]
fn the_first_processing_instruction_for_xslt_names_the_stylesheet() {
    // The href is resolved against the document's base URI; a fragment identifier alone names the document itself.
    assert_eq!(named("<?xml-stylesheet type='text/xsl' href='a.xsl'?><doc/>"), "http://example.com/s/a.xsl");
    assert_eq!(named("<?xml-stylesheet href=\"../b.xsl\" type=\"application/xslt+xml\"?><doc/>"), "http://example.com/b.xsl");
    assert_eq!(named("<?xml-stylesheet type='text/xsl' href='#s1'?><doc/>"), "http://example.com/s/doc.xml#s1");
    assert_eq!(named("<?xml-stylesheet type='text/xsl' href='file:///c:/x/a.xsl'?><doc/>"), "file:///c:/x/a.xsl");
    assert_eq!(associated_stylesheet(&parsed("<?xml-stylesheet type='text/xsl' href='a.xsl'?><doc/>", "")), Some("a.xsl".to_owned()));
    // The media type: whatever its case, parameters after it; XML's own is taken too.
    assert_eq!(named("<?xml-stylesheet type='Text/XSL; charset=utf-8' href='a.xsl'?><doc/>"), "http://example.com/s/a.xsl");
    assert_eq!(named("<?xml-stylesheet type='text/xml' href='a.xsl'?><doc/>"), "http://example.com/s/a.xsl");
    // Not XSLT, an alternate, without a type or without an href: the next one.
    let others = "<?xml-stylesheet type='text/css' href='a.css'?><?xml-stylesheet type='text/xsl' alternate='yes' title='t' href='alt.xsl'?><?xml-stylesheet href='untyped.xsl'?><?xml-stylesheet type='text/xsl'?>";
    assert_eq!(named(&format!("{others}<doc/>")), "");
    assert_eq!(named(&format!("{others}<!-- c --><?other x?><?xml-stylesheet type='text/xsl' alternate='no' href='a.xsl'?><?xml-stylesheet type='text/xsl' href='b.xsl'?><doc/>")), "http://example.com/s/a.xsl");
    // Only before the document element.
    assert_eq!(named("<doc><?xml-stylesheet type='text/xsl' href='a.xsl'?></doc><?xml-stylesheet type='text/xsl' href='b.xsl'?>"), "");
    assert_eq!(named("<doc/>"), "");
}

#[test]
fn the_pseudo_attributes_are_parsed_as_the_recommendation_says() {
    let with = |content: &str| named(&format!("<?xml-stylesheet {content}?><?xml-stylesheet type='text/xsl' href='next.xsl'?><doc/>"));
    const NEXT: &str = "http://example.com/s/next.xsl";
    // Whitespace around "=", either quote, the other quote inside; character and predefined entity references.
    assert_eq!(with("type = \"text/xsl\"   href\t=\n'a\"b.xsl'  "), "http://example.com/s/a%22b.xsl".replace("%22", "\""));
    assert_eq!(with("type='text/xsl' href='&#x61;&#98;.xsl'"), "http://example.com/s/ab.xsl");
    assert_eq!(with("type='text/xsl' href='a.xsl?x=1&amp;y=&lt;&gt;&quot;&apos;'"), "http://example.com/s/a.xsl?x=1&y=<>\"'");
    // What is not PseudoAtts makes the processing instruction no xml-stylesheet processing instruction.
    for broken in [
        "type='text/xsl' href=a.xsl",
        "type='text/xsl' href='a.xsl",
        "type='text/xsl'href='a.xsl'",
        "type='text/xsl' href='a.xsl' href='b.xsl'",
        "type='text/xsl' href='a<b.xsl'",
        "type='text/xsl' href='a&b.xsl'",
        "type='text/xsl' href='a&nbsp;b.xsl'",
        "type='text/xsl' href='a&#0;b.xsl'",
        "type='text/xsl' href='a&#xD800;b.xsl'",
        "type='text/xsl' href='a&#x;b.xsl'",
        "type='text/xsl' href='a&#+1;b.xsl'",
        "type='text/xsl' href='a&#99999999999;b.xsl'",
        "type='text/xsl' 1href='a.xsl'",
        "type='text/xsl' href",
        "type='text/xsl' = 'a.xsl'",
        "type='text/xsl' href='a.xsl' junk",
    ] {
        assert_eq!(with(broken), NEXT, "{broken}");
    }
}

#[test]
fn the_module_is_taken_from_the_source_or_read() {
    // Embedded in the source: nothing is read, and the stylesheet runs on the document that holds it.
    let embedded = format!(
        "<?xml-stylesheet type='text/xsl' href='#s1'?><doc><xsl:stylesheet xml:id='s1' version='3.0' xmlns:xsl='{XSL}'><xsl:template match='/'><out><xsl:value-of select='doc/p'/></out></xsl:template></xsl:stylesheet><p>v</p></doc>"
    );
    let source = parsed(&embedded, SOURCE_URI);
    let module = associated_module(&source, &Resources::none()).expect("it is there").expect("one is named");
    assert_eq!(module.base_uri(), SOURCE_URI);
    let mut t = Transformer::new(compile(&module, &CompileOptions::default()).expect("it compiles"));
    t.global_context_item = Some(Item::Node(crate::tree::NodeRef::root(&source)));
    t.initial = super::Initial::Mode { unnamed: false, name: None, select: None };
    let results = t.run(&mut DynamicContext::default()).expect("it runs");
    let [Item::Node(n)] = results.principal.as_slice() else { panic!("one document node") };
    assert_eq!(n.string_value(), "v");
    // Another document: read through the resources, its base URI its own.
    let mut resources = Resources::none();
    let sheet = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'/>");
    resources.documents.insert("http://example.com/s/a.xsl".to_owned(), parsed(&sheet, "http://example.com/s/a.xsl"));
    resources.documents.insert("http://example.com/s/other.xml".to_owned(), parsed(&format!("<doc><xsl:stylesheet xml:id='s2' version='3.0' xmlns:xsl='{XSL}'/></doc>"), "http://example.com/s/other.xml"));
    let module_of = |pi: &str| associated_module(&parsed(&format!("{pi}<doc/>"), SOURCE_URI), &resources);
    assert_eq!(module_of("<?xml-stylesheet type='text/xsl' href='a.xsl'?>").expect("it is there").expect("one is named").base_uri(), "http://example.com/s/a.xsl");
    assert_eq!(module_of("<?xml-stylesheet type='text/xsl' href='other.xml#s2'?>").expect("it is there").expect("one is named").base_uri(), "http://example.com/s/other.xml");
    // None named; one named that is not there.
    assert!(module_of("").expect("no error").is_none());
    assert_eq!(module_of("<?xml-stylesheet type='text/xsl' href='nope.xsl'?>").expect_err("nothing there").code, "XTSE0165");
    assert_eq!(module_of("<?xml-stylesheet type='text/xsl' href='#nope'?>").expect_err("nothing there").code, "XTSE0165");
    assert_eq!(module_of("<?xml-stylesheet type='text/xsl' href='other.xml#nope'?>").expect_err("nothing there").code, "XTSE0165");
}
