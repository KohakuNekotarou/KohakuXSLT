//! The tests of the instructions of sequence constructors and of the result tree's rules (XSLT 3.0 sections 5.7,
//! 9, 11, 20) - M3a Task 3. The expectations are the specification's rules and examples.

use super::test_helpers::{XSL, run_xsl, run_xsl_messages};

fn initial(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='xs'><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>")
}

fn run(body: &str) -> String {
    run_xsl(&initial(body), None)
}

fn run_on(source: &str, body: &str) -> String {
    run_xsl(&initial(body), Some(source))
}

#[test]
fn conditions() {
    assert_eq!(run("<out><xsl:if test='1 = 1'>a</xsl:if><xsl:if test='1 = 2'>b</xsl:if></out>"), "<out>a</out>");
    let choose = |a: &str, b: &str| run(&format!("<xsl:choose><xsl:when test='{a}'>1</xsl:when><xsl:when test='{b}'>2</xsl:when><xsl:otherwise>3</xsl:otherwise></xsl:choose>"));
    assert_eq!(choose("false()", "true()"), "2");
    assert_eq!(choose("true()", "true()"), "1");
    assert_eq!(choose("false()", "false()"), "3");
    assert_eq!(run("<xsl:choose><xsl:otherwise>3</xsl:otherwise></xsl:choose>"), "XTSE0010");
}

#[test]
fn for_each() {
    assert_eq!(
        run("<out><xsl:for-each select=\"'a', 'b', 'c'\"><i p='{position()}' n='{last()}'><xsl:value-of select='.'/></i></xsl:for-each></out>"),
        "<out><i p=\"1\" n=\"3\">a</i><i p=\"2\" n=\"3\">b</i><i p=\"3\" n=\"3\">c</i></out>"
    );
    assert_eq!(run_on("<r><a>1</a><a>2</a></r>", "<out><xsl:for-each select='//a'><xsl:value-of select='. * 10'/>;</xsl:for-each></out>"), "<out>10;20;</out>");
}

#[test]
fn local_variables() {
    assert_eq!(run("<xsl:variable name='x' select='2'/><out><xsl:value-of select='$x * 3'/></out>"), "<out>6</out>");
    assert_eq!(run("<xsl:variable name='x' select='1'/><xsl:variable name='x' select='$x + 1'/><out><xsl:value-of select='$x'/></out>"), "<out>2</out>");
    assert_eq!(run("<xsl:variable name='t'><a/><b/></xsl:variable><out><xsl:value-of select='count($t/*)'/>|<xsl:value-of select='$t instance of document-node()'/></out>"), "<out>2|true</out>");
    assert_eq!(run("<xsl:variable name='n' as='xs:integer' select='\"3\"'/><out><xsl:value-of select='$n'/></out>"), "XTTE0570");
    assert_eq!(run("<xsl:variable name='s' as='xs:string*'><xsl:sequence select=\"'a', 'b'\"/></xsl:variable><out><xsl:value-of select='count($s)'/></out>"), "<out>2</out>");
    assert_eq!(run("<xsl:variable name='e'/><out><xsl:value-of select='$e instance of xs:string, string-length($e)'/></out>"), "<out>true 0</out>");
    assert_eq!(run("<xsl:variable name='e' as='item()*'/><out><xsl:value-of select='count($e)'/></out>"), "<out>0</out>");
    assert_eq!(run("<out><a><xsl:variable name='v' select='1'/></a><xsl:value-of select='$v'/></out>"), "XPST0008");
    assert_eq!(run("<xsl:variable name='v' select='1'>x</xsl:variable>"), "XTSE0620");
}

#[test]
fn copying() {
    let source = "<r a='1'><b>x</b></r>";
    assert_eq!(run_on(source, "<out><xsl:copy-of select='/r/b'/></out>"), "<out><b>x</b></out>");
    assert_eq!(run_on(source, "<out><xsl:copy-of select='/r/@a'/></out>"), "<out a=\"1\"/>");
    assert_eq!(run("<out><xsl:copy-of select=\"1, 'x'\"/></out>"), "<out>1 x</out>");
    assert_eq!(run_on(source, "<xsl:for-each select='/r'><xsl:copy><xsl:attribute name='z'>9</xsl:attribute></xsl:copy></xsl:for-each>"), "<r z=\"9\"/>");
    assert_eq!(run_on(source, "<out><xsl:copy select='/r/b'>y</xsl:copy></out>"), "<out><b>y</b></out>");
    assert_eq!(run_on(source, "<out><xsl:for-each select='/r/b/text()'><xsl:copy/></xsl:for-each></out>"), "<out>x</out>");
}

#[test]
fn computed_nodes() {
    assert_eq!(run("<xsl:element name=\"{'p' || 'q'}\">t</xsl:element>"), "<pq>t</pq>");
    assert_eq!(run("<xsl:element name='a' namespace='urn:x'/>"), "<a xmlns=\"urn:x\"/>");
    assert_eq!(run("<xsl:element name='p:a' namespace='urn:x'/>"), "<p:a xmlns:p=\"urn:x\"/>");
    assert_eq!(run("<xsl:element name='1a'/>"), "XTDE0820");
    assert_eq!(run("<xsl:element name='z:a'/>"), "XTDE0830");
    assert_eq!(run("<out><xsl:attribute name='a' select='1 to 3'/></out>"), "<out a=\"1 2 3\"/>");
    assert_eq!(run("<out><xsl:attribute name='a' select='1 to 3' separator=','/></out>"), "<out a=\"1,2,3\"/>");
    assert_eq!(run("<out><xsl:attribute name='b'>x<xsl:value-of select='1'/></xsl:attribute></out>"), "<out b=\"x1\"/>");
    assert_eq!(run("<out><xsl:attribute name='q:b' namespace='urn:q'/></out>"), "<out xmlns:q=\"urn:q\" q:b=\"\"/>");
    assert_eq!(run("<out><c/><xsl:attribute name='a'>1</xsl:attribute></out>"), "XTDE0410");
    assert_eq!(run("<out><xsl:attribute name='xmlns'>1</xsl:attribute></out>"), "XTDE0855");
    assert_eq!(run("<out><xsl:comment>a--b-</xsl:comment></out>"), "<out><!--a- -b- --></out>");
    assert_eq!(run("<out><xsl:comment select='1, 2'/></out>"), "<out><!--1 2--></out>");
    assert_eq!(run("<out><xsl:processing-instruction name='p'>  x?&gt;y</xsl:processing-instruction></out>"), "<out><?p x? >y?></out>");
    assert_eq!(run("<out><xsl:processing-instruction name='xml'/></out>"), "XTDE0890");
    assert_eq!(run("<out><xsl:namespace name='p' select=\"'urn:p'\"/></out>"), "<out xmlns:p=\"urn:p\"/>");
    assert_eq!(run("<xsl:variable name='d' as='document-node()'><xsl:document><a/></xsl:document></xsl:variable><out><xsl:value-of select='name($d/*)'/></out>"), "<out>a</out>");
}

#[test]
fn messages() {
    let (result, messages) = run_xsl_messages(&initial("<xsl:message>hi</xsl:message><xsl:message select='1 + 1'/><out/>"), None);
    assert_eq!(result, "<out/>");
    assert_eq!(messages, vec!["hi".to_owned(), "2".to_owned()]);
    assert_eq!(run("<xsl:message terminate='yes'>stop</xsl:message>"), "XTMM9000");
    assert_eq!(run("<xsl:message terminate=\"{'y' || 'es'}\" error-code='Q{{urn:e}}E1'>x</xsl:message>"), "E1");
}

#[test]
fn text_value_templates() {
    let tvt = format!("<xsl:stylesheet version='3.0' expand-text='yes' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'><out>a{{1+1}}b{{{{c}}}}<xsl:text>{{2}}</xsl:text></out><xsl:text expand-text='no'>{{3}}</xsl:text></xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&tvt, None), "<out>a2b{c}2</out>{3}");
    assert_eq!(run("<out xsl:expand-text='yes'>{1 to 3}</out>"), "<out>1 2 3</out>");
}

#[test]
fn constructing_complex_content() {
    // Review Focus 1 (section 5.7.1).
    assert_eq!(run("<a><xsl:sequence select='1, 2'/>x<xsl:sequence select='3'/></a>"), "<a>1 2x3</a>");
    assert_eq!(run("<a><xsl:sequence select=\"'', ''\"/></a>"), "<a> </a>");
    assert_eq!(run("<xsl:variable name='t'><b/></xsl:variable><a><xsl:sequence select='$t'/></a>"), "<a><b/></a>");
    assert_eq!(run("<a><xsl:sequence select='true#0'/></a>"), "XTDE0450");
    // An array stands for its members, flattened (section 5.7.1); a map is XTDE0450.
    assert_eq!(run("<a><xsl:sequence select=\"[1, [2, 'x'], []], 3\"/></a>"), "<a>1 2 x 3</a>");
    assert_eq!(run("<xsl:variable name='t'><b/></xsl:variable><a><xsl:sequence select='[[$t/b]]'/></a>"), "<a><b/></a>");
    assert_eq!(run("<a><xsl:sequence select='map {}'/></a>"), "XTDE0450");
    assert_eq!(run("<a><xsl:attribute name='x'>1</xsl:attribute><xsl:attribute name='x'>2</xsl:attribute></a>"), "<a x=\"2\"/>");
}

#[test]
fn a_namespace_node_and_the_prefix_of_the_element_name() {
    // Section 5.7.1: XTDE0430 is for two namespace nodes of the content; one that takes the prefix of the element's
    // name from it has namespace fixup give the element another prefix (xslt30-test namespace-2614, -alias-1903).
    let probe = "<xsl:variable name='e' as='element()'>{}</xsl:variable><xsl:value-of select=\"namespace-uri($e), $e/namespace::ns, prefix-from-QName(node-name($e)) = 'ns'\"/>";
    let element = "<xsl:element name='ns:e' xmlns:ns='urn:one'><xsl:namespace name='ns'>urn:two</xsl:namespace></xsl:element>";
    assert_eq!(run(&probe.replace("{}", element)), "urn:one urn:two false");
    let excluded = "<ns:e xmlns:ns='urn:one' xsl:exclude-result-prefixes='ns'><xsl:namespace name='ns'>urn:two</xsl:namespace></ns:e>";
    assert_eq!(run(&probe.replace("{}", excluded)), "urn:one urn:two false");
    // A namespace node the literal result element copies is one of the content (namespace-2618).
    assert_eq!(run("<ns:e xmlns:ns='urn:one'><xsl:namespace name='ns'>urn:two</xsl:namespace></ns:e>"), "XTDE0430");
}

#[test]
fn copy_without_select_keeps_the_focus() {
    // Section 11.9.1: without select, xsl:copy's sequence constructor and its attribute sets see the focus as it is;
    // with select, the item selected at position 1 of 1 (xslt30-test attribute-set-0107).
    let body = "<xsl:for-each select='*/*'><xsl:copy><xsl:value-of select='position(), last()'/></xsl:copy></xsl:for-each>";
    assert_eq!(run_on("<r><a/><b/></r>", body), "<a>1 2</a><b>2 2</b>");
    let body = "<xsl:for-each select='*/*'><xsl:copy select='.'><xsl:value-of select='position(), last()'/></xsl:copy></xsl:for-each>";
    assert_eq!(run_on("<r><a/><b/></r>", body), "<a>1 1</a><b>1 1</b>");
}
