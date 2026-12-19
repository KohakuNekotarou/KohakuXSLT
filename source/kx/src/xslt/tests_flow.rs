//! The tests of results handed to the host as they are made (ResultSink, M5 H7): each result writes the same text as
//! the result kept and serialized does, a principal result that is empty gives way to xsl:result-document's, and a
//! result made in an xsl:try body is kept.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::test_helpers::XSL;
use super::{CompileOptions, ResultSink, ResultWriter, Transformer, compile};
use crate::core::error::XPathError;
use crate::serialize::SerializationParams;
use crate::tree::{NodeRef, parse_document};
use crate::xdm::item::Item;
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;

const BASE: &str = "file:///out/main.xml";

type Texts = BTreeMap<String, String>;

/// The texts written, by URI, and how many pieces each came in.
#[derive(Default)]
struct Sink(Arc<Mutex<(Texts, BTreeMap<String, usize>)>>);

struct Writer(Arc<Mutex<(Texts, BTreeMap<String, usize>)>>, String);

impl ResultSink for Sink {
    fn open(&self, uri: &str, _: &SerializationParams) -> Result<Box<dyn ResultWriter>, XPathError> {
        self.0.lock().unwrap().0.insert(uri.to_owned(), String::new());
        Ok(Box::new(Writer(self.0.clone(), uri.to_owned())))
    }
}

impl ResultWriter for Writer {
    fn write(&mut self, text: &str) -> Result<(), XPathError> {
        let mut texts = self.0.lock().unwrap();
        texts.0.get_mut(&self.1).unwrap().push_str(text);
        *texts.1.entry(self.1.clone()).or_default() += 1;
        Ok(())
    }
}

fn sheet(top: &str, body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' exclude-result-prefixes='xs f'>{top}<xsl:template match='/'>{body}</xsl:template></xsl:stylesheet>")
}

/// xsl run on <doc/>, with a sink or without: each result's text by URI (those kept serialized), or the error's code;
/// and the URIs written to the sink.
fn texts(xsl: &str, flowing: bool) -> (Result<Texts, String>, Vec<String>, Arc<Mutex<(Texts, BTreeMap<String, usize>)>>) {
    let doc = parse_document(xsl.as_bytes(), &ParseOptions::default()).expect("the stylesheet parses");
    let mut t = Transformer::new(compile(&doc, &CompileOptions::default()).expect("it compiles"));
    let source = parse_document(b"<doc/>", &ParseOptions::default()).expect("the source parses");
    t.global_context_item = Some(Item::Node(NodeRef::root(&source)));
    t.base_output_uri = BASE.to_owned();
    let sink = Sink::default();
    let written = sink.0.clone();
    if flowing {
        t.sink = Some(Arc::new(sink));
    }
    let mut dc = DynamicContext::default();
    let run = t.run(&mut dc).map_err(|e| e.code.clone());
    let uris = run.as_ref().map(|r| r.written.clone()).unwrap_or_default();
    let kept = run.and_then(|r| {
        let mut texts = written.lock().unwrap().0.clone();
        if !r.written.contains(&t.base_output_uri) {
            texts.insert(BASE.to_owned(), t.serialize(&r, &mut dc).map_err(|e| e.code.clone())?);
        }
        for s in &r.secondary {
            texts.insert(s.uri.clone(), t.serialize_secondary(s, &mut dc).map_err(|e| e.code.clone())?);
        }
        Ok(texts)
    });
    (kept, uris, written)
}

/// The results written as they are made are the results kept, serialized.
fn same(xsl: &str) -> Vec<String> {
    let (kept, none, _) = texts(xsl, false);
    let (flowed, uris, _) = texts(xsl, true);
    assert_eq!(flowed, kept, "{xsl}");
    assert!(none.is_empty());
    uris
}

#[test]
fn results_written_as_made_are_the_results_kept() {
    for (top, body) in [
        ("", "<out a='1' xmlns:p='urn:p'><p:x/>text &amp; more<!--c--><?pi d?></out>"),
        ("<xsl:output method='html'/>", "<html><head/><body><br/><p>a</p></body></html>"),
        // No method given: html for an html element, after a comment and white space.
        ("", "<xsl:comment>c</xsl:comment><xsl:text> </xsl:text><html><body/></html>"),
        ("", "<html xmlns='http://www.w3.org/1999/xhtml'><body/></html>"),
        ("", "text first<html/>"),
        ("<xsl:output method='text'/>", "<a>one</a><xsl:value-of select='1 to 3'/><!--c-->"),
        ("<xsl:output indent='yes'/>", "<a><b><c/></b></a>"),
        ("<xsl:output encoding='UTF-16' byte-order-mark='yes'/>", "<a/>"),
        ("<xsl:output use-character-maps='m'/><xsl:character-map name='m'><xsl:output-character character='x' string='Y'/></xsl:character-map>", "<a>x</a>"),
        ("", "<a><xsl:value-of select='\"&lt;b/&gt;\"' disable-output-escaping='yes'/></a>"),
        ("", "<xsl:namespace name='q' select=\"'urn:q'\"/>"),
        ("", "<a xmlns='urn:d'><b xmlns=''/></a>"),
        ("", "<out xmlns:b='urn:b' xmlns:a='urn:a' xmlns='urn:d' a:x='1' b:y='2'><b:in xmlns:c='urn:c'/></out>"),
        ("", ""),
        ("", "<a/><b/>"),
        ("<xsl:output doctype-system='a.dtd'/>", "<a/>"),
        ("<xsl:output doctype-system='a.dtd'/>", "<a/><b/>"),
        ("<xsl:output method='json'/>", "<xsl:sequence select='map{1:2}'/>"),
        ("<xsl:output item-separator='|'/>", "<xsl:sequence select='1 to 3'/>"),
    ] {
        same(&sheet(top, body));
    }
}

#[test]
fn secondary_results_are_written_as_made() {
    let rd = "<xsl:result-document href='a.xml'><x/></xsl:result-document><xsl:result-document href='b.html' method='html'><p>b</p></xsl:result-document>";
    let uris = same(&sheet("", &format!("<out>{rd}</out>")));
    assert_eq!(uris, ["file:///out/a.xml", "file:///out/b.html", BASE]);
    // An empty principal result gives way to the result document at its URI, written alone.
    let uris = same(&sheet("", "<xsl:result-document href='' method='text'>t</xsl:result-document>"));
    assert_eq!(uris, [BASE]);
    // Both written there: XTDE1490, as kept.
    assert_eq!(same(&sheet("", "<p/><xsl:result-document href=''>t</xsl:result-document>")), Vec::<String>::new());
    assert_eq!(texts(&sheet("", "<xsl:result-document href=''>t</xsl:result-document><p/>"), true).0, Err("XTDE1490".to_owned()));
}

#[test]
fn a_result_made_in_an_xsl_try_is_kept() {
    let xsl = sheet("", "<xsl:try><xsl:result-document href='t.xml'><t/></xsl:result-document><xsl:catch/></xsl:try><xsl:try><xsl:result-document href='u.xml'><u/></xsl:result-document><xsl:sequence select=\"error(xs:QName('f:e'))\"/><xsl:catch><c/></xsl:catch></xsl:try>");
    assert_eq!(same(&xsl), [BASE]);
}

#[test]
fn a_large_result_comes_in_pieces() {
    let xsl = sheet("", "<out><xsl:for-each select='1 to 30000'><item n='{.}'>some text</item></xsl:for-each></out>");
    same(&xsl);
    let (_, _, written) = texts(&xsl, true);
    assert!(written.lock().unwrap().1[BASE] > 5, "handed over a piece at a time");
}

#[test]
fn an_error_after_some_of_it_is_written_is_the_transformation_s() {
    let xsl = sheet("", "<out><xsl:for-each select='1 to 30000'><item>some text</item></xsl:for-each><xsl:sequence select=\"error(xs:QName('f:e'))\"/></out>");
    let (run, _, written) = texts(&xsl, true);
    assert_eq!(run, Err("e".to_owned()));
    assert!(!written.lock().unwrap().0[BASE].is_empty(), "the host decides what becomes of what was written");
}
