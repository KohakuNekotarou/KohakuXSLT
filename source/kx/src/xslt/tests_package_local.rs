//! What is local to a package (XSLT 3.0 sections 3.5.3.6 and 3.5.5) - M3e: keys, accumulators, output definitions,
//! namespace aliases, decimal formats, and the whitespace stripping of the documents a package reads. The
//! expectations are the specification's and xslt30-test's (use-package-102 to 108, override-misc-004 and 005).

use super::test_helpers::{XSL, module_options, package_options, run_options, run_packages};

fn package(attributes: &str, body: &str) -> String {
    format!("<xsl:package version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs' {attributes}>{body}</xsl:package>")
}

/// A top-level package that uses urn:lib, with declarations of its own, and whose initial template is body.
fn user(declarations: &str, body: &str) -> String {
    package("", &format!("<xsl:use-package name='urn:lib'/>{declarations}<xsl:template name='xsl:initial-template' visibility='public'>{body}</xsl:template>"))
}

fn lib(body: &str) -> String {
    package("name='urn:lib'", body)
}

const DATA: &str = "<xsl:variable name='data'><row id='a' n='1'/><row id='b' n='2'/></xsl:variable>";

#[test]
fn keys_are_local() {
    // The same name in both packages: each call finds the key of its own package.
    let library = lib("<xsl:key name='k' match='row' use='@id'/>\
        <xsl:function name='f:find' visibility='public'><xsl:param name='doc'/><xsl:param name='v'/><xsl:sequence select='string(key(\"k\", $v, $doc)/@n)'/></xsl:function>\
        <xsl:variable name='finder' visibility='public' select='key(\"k\", ?, ?)'/>");
    let top = user(&format!("{DATA}<xsl:key name='k' match='row' use='@n'/>"), "<xsl:value-of select='f:find($data, \"b\"), string(key(\"k\", \"1\", $data)/@id), count(key(\"k\", \"b\", $data))'/>");
    assert_eq!(run_packages(&top, &[&library], None), "2 a 0");
    // A key of the library is no key of the using package; a function item keeps the package it was made in.
    assert_eq!(run_packages(&user(DATA, "<xsl:value-of select='count(key(\"k\", \"b\", $data))'/>"), &[&library], None), "XTDE1260");
    assert_eq!(run_packages(&user(DATA, "<xsl:value-of select='string($finder(\"b\", $data)/@n)'/>"), &[&library], None), "2");
    // And a key of the using package is none of the library's.
    let asks = lib("<xsl:function name='f:find' visibility='public'><xsl:param name='doc'/><xsl:sequence select='count(key(\"mine\", \"1\", $doc))'/></xsl:function>");
    assert_eq!(run_packages(&user(&format!("{DATA}<xsl:key name='mine' match='row' use='@n'/>"), "<xsl:value-of select='f:find($data)'/>"), &[&asks], None), "XTDE1260");
}

#[test]
fn accumulators_are_local() {
    let rules = |by: i32| format!("<xsl:accumulator name='count' initial-value='0'><xsl:accumulator-rule match='row' select='$value + {by}'/></xsl:accumulator>");
    let library = lib(&format!("{}<xsl:mode name='m' visibility='public' use-accumulators='#all'/>\
        <xsl:template match='/' mode='m'><xsl:value-of select='accumulator-after(\"count\")'/></xsl:template>\
        <xsl:template name='after' visibility='public'><xsl:value-of select='accumulator-after(\"count\")'/></xsl:template>", rules(10)));
    // The same name in both packages, on a tree every accumulator is applicable to.
    let top = user(&format!("{}{DATA}", rules(1)), "<xsl:for-each select='$data'><xsl:value-of select='accumulator-after(\"count\")'/>,<xsl:call-template name='after'/></xsl:for-each>");
    assert_eq!(run_packages(&top, &[&library], None), "2,20");
    // use-accumulators names the accumulators of its own package: the library's is not applicable to the document
    // the initial mode, a mode of the top-level package, is applied to.
    let modes = |then: &str| package("", &format!("<xsl:use-package name='urn:lib'/>{}<xsl:mode use-accumulators='count'/>\
        <xsl:template match='/'><xsl:value-of select='accumulator-after(\"count\")'/>{then}</xsl:template>", rules(1)));
    assert_eq!(run_packages(&modes(""), &[&library], Some("<t><row/><row/></t>")), "2");
    assert_eq!(run_packages(&modes("<xsl:apply-templates select='.' mode='m'/>"), &[&library], Some("<t><row/><row/></t>")), "XTDE3362");
    // The accumulator of the library is none of the using package's.
    let none = package("", "<xsl:use-package name='urn:lib'/><xsl:mode/><xsl:template match='/'><xsl:value-of select='accumulator-after(\"count\")'/></xsl:template>");
    assert_eq!(run_packages(&none, &[&library], Some("<t><row/></t>")), "XTDE3340");
}

#[test]
fn output_definitions_are_local() {
    let library = lib("<xsl:output name='o' method='text'/><xsl:output indent='yes'/>\
        <xsl:template name='write' visibility='public'><xsl:result-document href='named.out' format='o'>n</xsl:result-document><xsl:result-document href='unnamed.out'><u/></xsl:result-document></xsl:template>");
    let top = user("<xsl:output name='o' method='html'/>", "<xsl:call-template name='write'/><xsl:result-document href='top.out' format='o'><t/></xsl:result-document><xsl:result-document href='plain.out'><p/></xsl:result-document>");
    let mut seen = Vec::new();
    run_options(&top, None, &package_options(&[&library]), |results| {
        seen = results.secondary.iter().map(|s| format!("{} {:?} {}", s.uri, s.format.params.method, s.format.params.indent)).collect();
    });
    assert_eq!(seen, ["named.out Text false", "unnamed.out Xml true", "top.out Html false", "plain.out Xml false"]);
    // A name only the using package declares is not known in the library.
    let asks = lib("<xsl:template name='write' visibility='public'><xsl:result-document href='x.out' format='mine'/></xsl:template>");
    assert_eq!(run_packages(&user("<xsl:output name='mine'/>", "<xsl:call-template name='write'/>"), &[&asks], None), "XTDE1460");
}

#[test]
fn namespace_aliases_and_decimal_formats_are_local() {
    let library = lib("<xsl:namespace-alias stylesheet-prefix='f' result-prefix='xs'/><xsl:decimal-format decimal-separator=',' grouping-separator='.'/>\
        <xsl:template name='t' visibility='public'><f:e><xsl:value-of select='format-number(1.5, \"0,0\")'/></f:e></xsl:template>");
    let top = user("", "<xsl:call-template name='t'/><f:e><xsl:value-of select='format-number(1.5, \"0.0\")'/></f:e>");
    assert_eq!(run_packages(&top, &[&library], None), "<xs:e xmlns:xs=\"http://www.w3.org/2001/XMLSchema\">1,5</xs:e><f:e xmlns:f=\"urn:f\">1.5</f:e>");
}

#[test]
fn whitespace_stripping_is_local() {
    let count = "<xsl:function name='f:count' visibility='public'><xsl:sequence select='count(doc(\"http://example.com/m/data.xml\")/a/text())'/></xsl:function>";
    let run = |library: &str, declarations: &str| {
        let top = user(declarations, "<xsl:value-of select='f:count(), count(doc(\"http://example.com/m/data.xml\")/a/text()), count(/a/text())'/>");
        let mut options = module_options(&[("data.xml", "<a> <b/> </a>")]);
        options.packages = package_options(&[library]).packages;
        run_options(&top, Some("<a> <b/> </a>"), &options, |_| {})
    };
    assert_eq!(run(&lib(count), ""), "2 2 2");
    // The library's declaration: for the documents its own calls read.
    assert_eq!(run(&lib(&format!("<xsl:strip-space elements='*'/>{count}")), ""), "0 2 2");
    // The top-level package's: for its own calls, and for the document of the global context item.
    assert_eq!(run(&lib(count), "<xsl:strip-space elements='*'/>"), "2 0 0");
    assert_eq!(run(&lib(&format!("<xsl:strip-space elements='*'/>{count}")), "<xsl:strip-space elements='*'/>"), "0 0 0");
    // xsl:source-document and fn:collection read as the package they stand in does.
    let reads = "<xsl:function name='f:count' visibility='public'><xsl:source-document href='http://example.com/m/data.xml'><xsl:sequence select='count(a/text())'/></xsl:source-document></xsl:function>";
    assert_eq!(run(&lib(&format!("<xsl:strip-space elements='*'/>{reads}")), ""), "0 2 2");
    assert_eq!(run(&lib(reads), "<xsl:strip-space elements='*'/>"), "2 0 0");
}
