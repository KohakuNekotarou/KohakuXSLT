//! Whitespace stripping, namespace aliasing and attribute sets (XSLT 3.0 sections 4.4.2, 11.1.4, 10.2, 9.11) - M3b
//! Task 4. The expectations are the specification's and xslt30-test's (strip-space, namespace-alias, attribute-set).

use super::test_helpers::{XSL, run_modules, run_xsl};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:p='urn:p' xmlns:q='urn:p' exclude-result-prefixes='p q'>{body}</xsl:stylesheet>")
}

/// The source copied by a stylesheet with these declarations.
fn copied(declarations: &str, source: &str) -> String {
    run_xsl(&sheet(&format!("{declarations}<xsl:template match='/'><xsl:copy-of select='.'/></xsl:template>")), Some(source))
}

const SPACED: &str = "<a> <b> x </b> <c>  </c></a>";

#[test]
fn stripping_whitespace_from_a_source_tree() {
    // Section 4.4.2: a whitespace text node is stripped unless its parent's name is whitespace-preserving or an
    // xml:space="preserve" is in effect.
    assert_eq!(copied("", SPACED), "<a> <b> x </b> <c>  </c></a>");
    assert_eq!(copied("<xsl:strip-space elements='*'/>", SPACED), "<a><b> x </b><c/></a>");
    assert_eq!(copied("<xsl:strip-space elements='a'/>", SPACED), "<a><b> x </b><c>  </c></a>");
    // The best match decides: a name (0) beats p:* and *:local (-0.25), which beat * (-0.5).
    assert_eq!(copied("<xsl:strip-space elements='*'/><xsl:preserve-space elements='c'/>", SPACED), "<a><b> x </b><c>  </c></a>");
    let prefixed = "<a xmlns:p='urn:p'> <p:b> </p:b><b> </b></a>";
    assert_eq!(copied("<xsl:strip-space elements='*'/><xsl:preserve-space elements='p:*'/>", prefixed), "<a xmlns:p=\"urn:p\"><p:b> </p:b><b/></a>");
    assert_eq!(copied("<xsl:preserve-space elements='*'/><xsl:strip-space elements='*:b'/>", prefixed), "<a xmlns:p=\"urn:p\"> <p:b/><b/></a>");
    // Of equal priorities the last declared.
    // (No test names a: its whitespace stays.)
    assert_eq!(copied("<xsl:strip-space elements='p:*'/><xsl:preserve-space elements='*:b'/>", prefixed), "<a xmlns:p=\"urn:p\"> <p:b> </p:b><b> </b></a>");
    assert_eq!(copied("<xsl:preserve-space elements='*:b'/><xsl:strip-space elements='p:*'/>", prefixed), "<a xmlns:p=\"urn:p\"> <p:b/><b> </b></a>");
    // xml:space.
    let spaces = "<a xml:space='preserve'> <b> </b><c xml:space='default'> <d> </d></c></a>";
    assert_eq!(copied("<xsl:strip-space elements='*'/>", spaces), "<a xml:space=\"preserve\"> <b> </b><c xml:space=\"default\"><d/></c></a>");
    // XTSE0270: one name test in both at one import precedence (p and q are one namespace).
    assert_eq!(copied("<xsl:strip-space elements='b'/><xsl:preserve-space elements='b'/>", SPACED), "XTSE0270");
    assert_eq!(copied("<xsl:strip-space elements='p:*'/><xsl:preserve-space elements='q:*'/>", SPACED), "XTSE0270");
    assert_eq!(copied("<xsl:strip-space elements='p:b'/><xsl:preserve-space elements='q:b *'/>", SPACED), "XTSE0270");
    // The importing module's declaration is the stronger.
    let imported = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:preserve-space elements='c'/></xsl:stylesheet>");
    let main = sheet("<xsl:import href='low.xsl'/><xsl:strip-space elements='c'/><xsl:template match='/'><xsl:copy-of select='.'/></xsl:template>");
    assert_eq!(run_modules(&main, &[("low.xsl", &imported)], Some(SPACED), false), "<a> <b> x </b> <c/></a>");
    let main = sheet("<xsl:import href='low.xsl'/><xsl:template match='/'><xsl:copy-of select='.'/></xsl:template>");
    let imported = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:strip-space elements='*'/></xsl:stylesheet>");
    assert_eq!(run_modules(&main, &[("low.xsl", &imported)], Some(SPACED), false), "<a><b> x </b><c/></a>");
    // An element name test only.
    assert_eq!(copied("<xsl:strip-space elements='@a'/>", SPACED), "XTSE0020");
    assert_eq!(copied("<xsl:strip-space elements='nope:a'/>", SPACED), "XTSE0280");
}

#[test]
fn stripped_documents() {
    // The global context item's document, a document doc() reads; the ids and attributes stay.
    let ids = "<a> <b xml:id='i'> </b> </a>";
    let s = sheet("<xsl:strip-space elements='*'/><xsl:template match='/'><xsl:value-of select=\"count(//text()), name(id('i')), id('i') is //b, //b/@xml:id\"/></xsl:template>");
    assert_eq!(run_xsl(&s, Some(ids)), "0 b true i");
    let dir = std::env::temp_dir().join(format!("kx-strip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("d.xml"), "<r> <x/> </r>").unwrap();
    let uri = format!("file:///{}/d.xml", dir.to_string_lossy().replace('\\', "/"));
    let s = sheet(&format!("<xsl:strip-space elements='*'/><xsl:template name='xsl:initial-template'><xsl:copy-of select=\"doc('{uri}')\"/><xsl:value-of select=\"doc('{uri}') is doc('{uri}')\"/></xsl:template>"));
    assert_eq!(run_xsl(&s, None), "<r><x/></r>true");
    // Review Focus 5: a deep document is stripped and copied without recursion.
    let depth = 100_000;
    let deep = format!("{}{}", "<a> ".repeat(depth), "</a>".repeat(depth));
    let s = sheet("<xsl:strip-space elements='*'/><xsl:template match='/'><xsl:variable name='c'><xsl:copy-of select='.'/></xsl:variable><xsl:value-of select='count(//text()), count($c//a)'/></xsl:template>");
    assert_eq!(run_xsl(&s, Some(&deep)), format!("0 {depth}"));
}

#[test]
fn collections_and_one_context_for_two_transformations() {
    // fn:collection's documents are stripped too, the same nodes each time; a dynamic context the host runs two
    // transformations in gives each its own stylesheet's documents.
    use crate::tree::{NodeRef, parse_document};
    use crate::xdm::item::{Item, string_value};
    use crate::xml::ParseOptions;
    use crate::xpath::DynamicContext;
    use crate::xpath::resources::Resources;
    use crate::xslt::{CompileOptions, Transformer, compile};
    let parsed = |text: &str, uri: &str| parse_document(text.as_bytes(), &ParseOptions { base_uri: uri.to_owned(), ..ParseOptions::default() }).expect("parses");
    let mut resources = Resources::none();
    resources.documents.insert("http://example.com/d.xml".to_owned(), parsed("<r> <x/> </r>", "http://example.com/d.xml"));
    resources.collections.insert("http://example.com/c".to_owned(), vec![Item::Node(NodeRef::root(&parsed("<r> <x/> </r>", "http://example.com/c1.xml")))]);
    let mut dc = DynamicContext::default();
    dc.resources = std::sync::Arc::new(resources);
    let mut run = |declarations: &str| -> String {
        let xsl = sheet(&format!(
            "{declarations}<xsl:template name='xsl:initial-template'><xsl:value-of select=\"count(doc('http://example.com/d.xml')//text()), count(collection('http://example.com/c')//text()), collection('http://example.com/c') is collection('http://example.com/c')\"/></xsl:template>"
        ));
        let stylesheet = compile(&parse_document(xsl.as_bytes(), &ParseOptions::default()).expect("parses"), &CompileOptions::default()).expect("compiles");
        match Transformer::new(stylesheet).run(&mut dc) {
            Ok(results) => results.principal.iter().map(|i| string_value(i).unwrap_or_default()).collect(),
            Err(e) => e.code,
        }
    };
    assert_eq!(run("<xsl:strip-space elements='*'/>"), "0 0 true");
    assert_eq!(run(""), "2 2 true");
    assert_eq!(run("<xsl:strip-space elements='*'/>"), "0 0 true");
}

#[test]
fn namespace_aliasing() {
    // Section 11.1.4: the names of literal result elements and their attributes in the literal namespace go to the
    // target namespace, with the result prefix; the literal namespace's node is not copied.
    let aliased = |declarations: &str, element: &str| {
        run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:a='urn:alias' xmlns:out='urn:out'>{declarations}<xsl:template name='xsl:initial-template'>{element}</xsl:template></xsl:stylesheet>"), None)
    };
    let alias = "<xsl:namespace-alias stylesheet-prefix='a' result-prefix='out'/>";
    assert_eq!(aliased(alias, "<a:e a:at='1'/>"), "<out:e xmlns:out=\"urn:out\" out:at=\"1\"/>");
    // Declared after the template that uses it.
    assert_eq!(
        run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:a='urn:alias' xmlns:out='urn:out'><xsl:template name='xsl:initial-template'><a:e/></xsl:template>{alias}</xsl:stylesheet>"), None),
        "<out:e xmlns:out=\"urn:out\"/>"
    );
    // #default: no default namespace stands for no namespace.
    assert_eq!(aliased("<xsl:namespace-alias stylesheet-prefix='#default' result-prefix='out'/>", "<e/>"), "<out:e xmlns:a=\"urn:alias\" xmlns:out=\"urn:out\"/>");
    assert_eq!(aliased("<xsl:namespace-alias stylesheet-prefix='a' result-prefix='#default'/>", "<a:e><a:f/></a:e>"), "<e xmlns:out=\"urn:out\"><f/></e>");
    // To the XSLT namespace, which is then copied though excluded.
    assert_eq!(aliased("<xsl:namespace-alias stylesheet-prefix='a' result-prefix='xsl'/>", "<a:template match='/'/>"), "<xsl:template xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\" xmlns:out=\"urn:out\" match=\"/\"/>");
    // The prefix xml is always bound (xslt30-test namespace-alias-1905).
    assert_eq!(aliased("<xsl:namespace-alias stylesheet-prefix='a' result-prefix='xml'/>", "<e a:space='preserve'/>"), "<e xmlns:out=\"urn:out\" xml:space=\"preserve\"/>");
    // XTSE0812: a prefix not declared; XTSE0810: two targets at one import precedence.
    assert_eq!(aliased("<xsl:namespace-alias stylesheet-prefix='nope' result-prefix='out'/>", "<e/>"), "XTSE0812");
    assert_eq!(aliased("<xsl:namespace-alias stylesheet-prefix='a' result-prefix='nope'/>", "<e/>"), "XTSE0812");
    assert_eq!(aliased("<xsl:namespace-alias stylesheet-prefix='a' result-prefix='out'/><xsl:namespace-alias stylesheet-prefix='a' result-prefix='xsl'/>", "<e/>"), "XTSE0810");
    // One target twice: the last declared result prefix; the target's namespace nodes are copied though excluded.
    assert_eq!(
        run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:a='urn:alias' xmlns:o1='urn:out' xmlns:o2='urn:out' exclude-result-prefixes='o1'><xsl:namespace-alias stylesheet-prefix='a' result-prefix='o1'/><xsl:namespace-alias stylesheet-prefix='a' result-prefix='o2'/><xsl:template name='xsl:initial-template'><a:e/></xsl:template></xsl:stylesheet>"), None),
        "<o2:e xmlns:o1=\"urn:out\" xmlns:o2=\"urn:out\"/>"
    );
}

/// The attributes of the element the stylesheet's initial template builds, as name=value pairs in alphabetical order
/// (the order of an element's attributes is the implementation's).
fn attributes_of(declarations: &str, element: &str, source: Option<&str>) -> String {
    let s = sheet(&format!("{declarations}<xsl:template match='/' name='xsl:initial-template'><xsl:variable name='e'>{element}</xsl:variable><xsl:value-of select=\"sort($e/*/@*!(name() || '=' || .))\"/></xsl:template>"));
    run_xsl(&s, source)
}

#[test]
fn attribute_sets() {
    // Section 10.2: [xsl:]use-attribute-sets on literal result elements, xsl:element and xsl:copy; the set's
    // attributes come first.
    let s = "<xsl:attribute-set name='s'><xsl:attribute name='a'>1</xsl:attribute><xsl:attribute name='b' select='name(*)'/></xsl:attribute-set>";
    assert_eq!(attributes_of(s, "<e xsl:use-attribute-sets='s' c='3'/>", Some("<doc/>")), "a=1 b=doc c=3");
    assert_eq!(attributes_of(s, "<e xsl:use-attribute-sets='s' a='9'/>", Some("<doc/>")), "a=9 b=doc");
    assert_eq!(attributes_of(s, "<xsl:element name='e' use-attribute-sets='s'><xsl:attribute name='a'>8</xsl:attribute></xsl:element>", Some("<doc/>")), "a=8 b=doc");
    // xsl:copy: its select's node is the focus.
    assert_eq!(attributes_of(s, "<xsl:copy select='*' use-attribute-sets='s'/>", Some("<doc><x/></doc>")), "a=1 b=x");
    // A set using sets; sets of one name together, the lower import precedence first, then in declaration order.
    let sets = "<xsl:attribute-set name='t'><xsl:attribute name='x'>t</xsl:attribute></xsl:attribute-set>\
        <xsl:attribute-set name='s' use-attribute-sets='t'><xsl:attribute name='a'>1</xsl:attribute><xsl:attribute name='b'>1</xsl:attribute></xsl:attribute-set>\
        <xsl:attribute-set name='s'><xsl:attribute name='a'>2</xsl:attribute></xsl:attribute-set>";
    assert_eq!(attributes_of(sets, "<e xsl:use-attribute-sets='s'/>", None), "a=2 b=1 x=t");
    assert_eq!(attributes_of(sets, "<e xsl:use-attribute-sets='t s t'/>", None), "a=2 b=1 x=t");
    // A local variable in an xsl:attribute of a set.
    let local = "<xsl:attribute-set name='s'><xsl:attribute name='v'><xsl:variable name='x' select='3'/><xsl:value-of select='$x'/></xsl:attribute></xsl:attribute-set>";
    assert_eq!(attributes_of(local, "<e xsl:use-attribute-sets='s'/>", None), "v=3");
    // The importing module's set comes last.
    let low = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:attribute-set name='s'><xsl:attribute name='a'>low</xsl:attribute><xsl:attribute name='b'>low</xsl:attribute></xsl:attribute-set></xsl:stylesheet>");
    let main = sheet("<xsl:import href='low.xsl'/><xsl:attribute-set name='s'><xsl:attribute name='a'>high</xsl:attribute></xsl:attribute-set><xsl:template name='xsl:initial-template'><xsl:variable name='e'><e xsl:use-attribute-sets='s'/></xsl:variable><xsl:value-of select=\"sort($e/*/@*!(name() || '=' || .))\"/></xsl:template>");
    assert_eq!(run_modules(&main, &[("low.xsl", &low)], None, false), "a=high b=low");
    // XTSE0710: a name no set has, or no EQName; XTSE0010: content other than xsl:attribute.
    assert_eq!(attributes_of("", "<e xsl:use-attribute-sets='s'/>", None), "XTSE0710");
    assert_eq!(attributes_of(s, "<xsl:element name='e' use-attribute-sets='s 1x'/>", None), "XTSE0710");
    assert_eq!(attributes_of("<xsl:attribute-set name='s' use-attribute-sets='t'/>", "<e/>", None), "XTSE0710");
    assert_eq!(attributes_of("<xsl:attribute-set name='s'><xsl:text>x</xsl:text></xsl:attribute-set>", "<e/>", None), "XTSE0010");
    // Section 10.2.3: a set dependent on itself through use-attribute-sets is XTSE0720, used or not.
    let cycle = "<xsl:attribute-set name='s' use-attribute-sets='t'/><xsl:attribute-set name='t' use-attribute-sets='s'/>";
    assert_eq!(attributes_of(cycle, "<e/>", None), "XTSE0720");
    assert_eq!(attributes_of("<xsl:attribute-set name='s' use-attribute-sets='s'/>", "<e/>", None), "XTSE0720");
    // Section 9.11: a set evaluated in the course of its own evaluation in another way is XTDE0640 - when it is used.
    let through_a_template = "<xsl:attribute-set name='s'><xsl:attribute name='a'><xsl:call-template name='t'/></xsl:attribute></xsl:attribute-set><xsl:template name='t'><e xsl:use-attribute-sets='s'/></xsl:template>";
    assert_eq!(attributes_of(through_a_template, "<e xsl:use-attribute-sets='s'/>", None), "XTDE0640");
}

#[test]
fn stylesheet_whitespace_stripped_regardless_of_xml_space() {
    // Section 4.3: whitespace text in xsl:attribute-set, xsl:choose ... and before xsl:param, xsl:sort,
    // xsl:context-item or xsl:on-completion goes, whatever xml:space says (xslt30-test whitespace-006).
    let run = |body: &str| run_xsl(&sheet(body), None);
    assert_eq!(run("<xsl:attribute-set name='s' xml:space='preserve'>\t &#xD; <xsl:attribute name='c'>r</xsl:attribute> </xsl:attribute-set><xsl:template name='xsl:initial-template'><i xsl:use-attribute-sets='s'/></xsl:template>"), "<i c=\"r\"/>");
    assert_eq!(run("<xsl:template name='xsl:initial-template'><o><xsl:choose xml:space='preserve'> <xsl:when test='true()'>x</xsl:when> </xsl:choose></o></xsl:template>"), "<o>x</o>");
    assert_eq!(run("<xsl:template name='xsl:initial-template' xml:space='preserve'> <xsl:param name='p' select='1'/><o><xsl:value-of select='$p'/></o></xsl:template>"), "<o>1</o>");
    assert_eq!(run("<xsl:template name='xsl:initial-template' xml:space='preserve'> <xsl:context-item use='absent'/><o/></xsl:template>"), "<o/>");
    // Elsewhere xml:space="preserve" keeps it.
    assert_eq!(run("<xsl:template name='xsl:initial-template'><o xml:space='preserve'> <xsl:if test='true()'> </xsl:if></o></xsl:template>"), "<o xml:space=\"preserve\">  </o>");
}
