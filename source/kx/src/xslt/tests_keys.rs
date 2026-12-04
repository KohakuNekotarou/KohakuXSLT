//! Keys and fn:document (XSLT 3.0 sections 20.1, 20.2) - M3c Task 3.

use std::sync::Arc;

use super::test_helpers::{XSL, run_xsl, run_xsl_dc};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs'>{body}</xsl:stylesheet>")
}

const DOC: &str = "<doc><p id='a' n='1'>A</p><p id='b' n='2'>B</p><p id='c' n='1'>C</p><q ref='a b'/></doc>";

const K: &str = "<xsl:key name='k' match='p' use='@n'/>";

/// The declarations, then select's value (xsl:value-of: its items separated by spaces) with DOC as the source.
fn keyed(declarations: &str, select: &str) -> String {
    run_xsl(&sheet(&format!("{declarations}<xsl:template match='/'><xsl:value-of select=\"{select}\"/></xsl:template>")), Some(DOC))
}

#[test]
fn key_lookups() {
    // Section 20.2.2: the nodes with a key value equal to one asked for, in document order, each once.
    assert_eq!(keyed(K, "key('k', '1')/@id"), "a c");
    assert_eq!(keyed(K, "key('k', ('2', '1', '1'))/@id"), "a b c");
    // xs:untypedAtomic values are strings; a number is not equal to a string (and that is no error).
    assert_eq!(keyed(K, "count(key('k', 1)), count(key('k', xs:untypedAtomic('1')))"), "0 2");
    assert_eq!(keyed(K, "count(key('k', ()))"), "0");
    // The third argument: the nodes in that subtree only.
    assert_eq!(keyed(K, "key('k', '1', /doc/p[3])/@id, '|', key('k', '1', /doc)/@id"), "c | a c");
    // A key specifier that gives several values: each is a key value of the node.
    assert_eq!(keyed("<xsl:key name='w' match='q' use='tokenize(@ref)'/>", "name(key('w', 'b'))"), "q");
    // The key specifier as a sequence constructor.
    assert_eq!(keyed("<xsl:key name='c' match='p'><xsl:sequence select=\"@id || '!'\"/></xsl:key>", "key('c', 'b!')/@id"), "b");
    // The declarations of one name make one key.
    assert_eq!(keyed("<xsl:key name='m' match='p' use='@id'/><xsl:key name='m' match='q' use='@ref'/>", "key('m', ('c', 'a b')) ! name()"), "p q");
    // composite="yes": the whole sequence is the key value, the empty sequence too.
    assert_eq!(keyed("<xsl:key name='cp' match='p' use='@n, @id' composite='yes'/>", "key('cp', ('1', 'c'))/@id, count(key('cp', '1'))"), "c 0");
    assert_eq!(keyed("<xsl:key name='e' match='p' use='@none' composite='yes'/>", "count(key('e', ()))"), "3");
    // The key's collation compares strings.
    let html = "http://www.w3.org/2005/xpath-functions/collation/html-ascii-case-insensitive";
    assert_eq!(keyed(&format!("<xsl:key name='ci' match='p' use='@id' collation='{html}'/>"), "key('ci', 'B')/@id"), "b");
    // A name in a namespace: a lexical QName or an EQName.
    assert_eq!(keyed("<xsl:key name='f:k' match='p' use='@n'/>", "key('f:k', '2')/@id, key('Q{urn:f}k', '2')/@id"), "b b");
}

#[test]
fn keys_in_patterns() {
    // Section 5.5.2: a pattern may begin with key().
    let rules = "<xsl:template match='/'><xsl:apply-templates select='//p'/></xsl:template><xsl:template match='p'/><xsl:template match=\"key('k', '2')\">[<xsl:value-of select='@id'/>]</xsl:template>";
    assert_eq!(run_xsl(&sheet(&format!("{K}{rules}")), Some(DOC)), "[b]");
    let texts = "<xsl:template match='/'><xsl:apply-templates select='//text()'/></xsl:template><xsl:template match='text()'/><xsl:template match=\"key('k', '1')//text()\"><xsl:value-of select='.'/></xsl:template>";
    assert_eq!(run_xsl(&sheet(&format!("{K}{texts}")), Some(DOC)), "AC");
}

#[test]
fn keys_on_namespace_nodes() {
    // Section 20.2.1: a key's pattern can match namespace nodes - each element's own, inherited ones among them
    // (xslt30-test key-087); they are in document order after their element.
    let doc = "<r><a xmlns:x='urn:x'><b xmlns:y='urn:y'/></a><c/></r>";
    let run = |key: &str, select: &str| run_xsl(&sheet(&format!("{key}<xsl:template match='/'><xsl:value-of select=\"{select}\"/></xsl:template>")), Some(doc));
    assert_eq!(run("<xsl:key name='ns' match='namespace-node()' use='name()'/>", "key('ns', 'x')/name(..)"), "a b");
    assert_eq!(run("<xsl:key name='ns' match='namespace-node()' use='string()'/>", "key('ns', 'urn:y')/name(..), count(key('ns', 'urn:x'))"), "b 2");
    assert_eq!(run("<xsl:key name='ns' match='namespace::y' use='name(..)'/>", "count(key('ns', 'b')), count(key('ns', 'a'))"), "1 0");
    // A pattern that cannot match a namespace node: none in the index.
    assert_eq!(run("<xsl:key name='e' match='*' use='name()'/>", "count(key('e', 'x'))"), "0");
}

#[test]
fn circularity_in_a_key_pattern_is_reported() {
    // Section 5.5.4: an error evaluating a pattern is a non-match, but a circularity is reported (section 9.11,
    // XTDE0640; xslt30-test error-0640a, error-0640e-2).
    assert_eq!(keyed("<xsl:key name='k' match=\"key('k', '1')\" use='@n'/>", "count(key('k', '1'))"), "XTDE0640");
    assert_eq!(keyed("<xsl:key name='k' match='p[@n = $v]' use='@n'/><xsl:variable name='v' select=\"key('k', '1')/@n\"/>", "count(key('k', '1'))"), "XTDE0640");
    // Another error in a pattern is still a non-match.
    assert_eq!(keyed("<xsl:key name='k' match=\"p[@n = (1 div 0)]\" use='@n'/>", "count(key('k', '1'))"), "0");
}

#[test]
fn key_errors() {
    // Section 20.2.1: use and content, or neither (XTSE1205); a collation this processor does not know (XTSE1210);
    // the declarations of one key with different collations (XTSE1220) or composite (XTSE1222).
    assert_eq!(keyed("<xsl:key name='k' match='p' use='@n'>x</xsl:key>", "1"), "XTSE1205");
    assert_eq!(keyed("<xsl:key name='k' match='p'/>", "1"), "XTSE1205");
    assert_eq!(keyed("<xsl:key name='k' match='p' use='@n' collation='urn:none'/>", "1"), "XTSE1210");
    let html = "http://www.w3.org/2005/xpath-functions/collation/html-ascii-case-insensitive";
    assert_eq!(keyed(&format!("<xsl:key name='k' match='p' use='@n'/><xsl:key name='k' match='q' use='@n' collation='{html}'/>"), "1"), "XTSE1220");
    assert_eq!(keyed("<xsl:key name='k' match='p' use='@n'/><xsl:key name='k' match='q' use='@n' composite='yes'/>", "1"), "XTSE1222");
    // Section 20.2.2: a name no key has (XTDE1260), a prefix not declared too; a tree whose root is no document node,
    // or no context node (XTDE1270).
    assert_eq!(keyed(K, "key('nope', '1')"), "XTDE1260");
    assert_eq!(keyed(K, "key('x:k', '1')"), "XTDE1260");
    let parentless = "<xsl:template match='/'><xsl:variable name='e' as='element()'><e/></xsl:variable><xsl:value-of select=\"$e/key('k', '1')\"/></xsl:template>";
    assert_eq!(run_xsl(&sheet(&format!("{K}{parentless}")), Some(DOC)), "XTDE1270");
    let function = "<xsl:function name='f:k'><xsl:sequence select=\"key('k', '1')\"/></xsl:function><xsl:template match='/'><xsl:value-of select='f:k()'/></xsl:template>";
    assert_eq!(run_xsl(&sheet(&format!("{K}{function}")), Some(DOC)), "XTDE1270");
    // A key whose value needs itself (XTDE0640).
    assert_eq!(keyed("<xsl:key name='r' match='p' use=\"key('r', 'x')\"/>", "count(key('r', 'a'))"), "XTDE0640");
}

/// The documents at http://example.com/ that the tests of fn:document read.
const DOCUMENTS: [(&str, &str); 4] = [
    ("http://example.com/a.xml", "<a href='b.xml'><x xml:base='sub/' href='b.xml'/></a>"),
    ("http://example.com/b.xml", "<b v='1'><i xml:id='i2' v='2'/></b>"),
    ("http://example.com/sub/b.xml", "<b v='sub'/>"),
    ("http://example.com/w.xml", "<w> <e/> </w>"),
];

/// declarations, then an initial template (with attributes) writing select's value, with DOCUMENTS to read.
fn documents(declarations: &str, attributes: &str, select: &str) -> String {
    let xsl = sheet(&format!("{declarations}<xsl:template name='xsl:initial-template' {attributes}><xsl:value-of select=\"{select}\"/></xsl:template>"));
    run_xsl_dc(&xsl, None, |dc| {
        let mut resources = crate::xpath::resources::Resources::none();
        for (uri, text) in DOCUMENTS {
            let options = crate::xml::ParseOptions { base_uri: uri.to_owned(), ..crate::xml::ParseOptions::default() };
            resources.documents.insert(uri.to_owned(), crate::tree::parse_document(text.as_bytes(), &options).expect("the document parses"));
        }
        dc.resources = Arc::new(resources);
    })
}

#[test]
fn document_function() {
    // Section 20.1: a string resolved against the static base URI, a node's value against the node's base URI, either
    // against the second argument's base URI when it is given.
    assert_eq!(documents("", "", "document('http://example.com/b.xml')/b/@v"), "1");
    assert_eq!(documents("", "xml:base='http://example.com/'", "document('b.xml')/b/@v"), "1");
    assert_eq!(documents("", "", "document(document('http://example.com/a.xml')/a/@href)/b/@v"), "1");
    assert_eq!(documents("", "", "document(document('http://example.com/a.xml')/a/x/@href)/b/@v"), "sub");
    assert_eq!(documents("", "", "document('b.xml', document('http://example.com/a.xml')/a)/b/@v"), "1");
    assert_eq!(documents("", "", "document('b.xml', document('http://example.com/a.xml')/a/x)/b/@v"), "sub");
    // A fragment identifier names an element by its ID; another kind is XTDE1160.
    assert_eq!(documents("", "", "document('http://example.com/b.xml#i2')/@v"), "2");
    assert_eq!(documents("", "", "document('http://example.com/b.xml#xpointer(/)')"), "XTDE1160");
    // A relative URI with no base URI to resolve it against (XTDE1162); an item that is no string (XPTY0004).
    assert_eq!(documents("", "", "document('b.xml')"), "XTDE1162");
    assert_eq!(documents("", "", "document(1)"), "XPTY0004");
    // The nodes in document order, without duplicates.
    assert_eq!(documents("", "", "count(document(('http://example.com/b.xml', 'http://example.com/a.xml', 'http://example.com/b.xml')))"), "2");
    // The documents are stripped as the stylesheet says (section 4.4).
    assert_eq!(documents("", "", "count(document('http://example.com/w.xml')/w/node())"), "3");
    assert_eq!(documents("<xsl:strip-space elements='w'/>", "", "count(document('http://example.com/w.xml')/w/node())"), "1");
    // Review Focus 3: one key, two documents, two answers.
    let v = "<xsl:key name='v' match='*' use='@v'/>";
    let select = "key('v', '1', document('http://example.com/b.xml'))/name(), key('v', 'sub', document('http://example.com/sub/b.xml'))/name(), count(key('v', '1', document('http://example.com/sub/b.xml')))";
    assert_eq!(documents(v, "", select), "b b 0");
}

#[test]
fn many_key_calls_build_one_index() {
    // Review Focus 3: each of n nodes calls key(); the index is built once for the tree.
    let n = if cfg!(debug_assertions) { 2_000 } else { 10_000 };
    let source = format!("<r>{}</r>", (0..n).map(|i| format!("<e n='{}'/>", i % 100)).collect::<String>());
    let xsl = sheet("<xsl:key name='k' match='e' use='@n'/><xsl:template match='/'><xsl:value-of select=\"sum(r/e ! count(key('k', @n)))\"/></xsl:template>");
    let started = std::time::Instant::now();
    assert_eq!(run_xsl(&xsl, Some(&source)), (n * (n / 100)).to_string());
    if !cfg!(debug_assertions) {
        assert!(started.elapsed().as_secs_f64() < 2.0, "{:?}", started.elapsed());
    }
}
