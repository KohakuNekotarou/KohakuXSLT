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
    assert_eq!(run("<xsl:message terminate=\"{'y' || 'es'}\" error-code='Q{{urn:e}}E1'>x</xsl:message>"), "Q{urn:e}E1");
    // Section 23.1: an error code that is no EQName is XTMM9000; select and content together make one document,
    // select's value copied first (an array flattened, adjacent atomic values parted by a space).
    assert_eq!(run("<xsl:message terminate='yes' error-code='{23}CODE'>x</xsl:message>"), "XTMM9000");
    let (_, messages) = run_xsl_messages(&initial("<xsl:message select=\"'a', ['b', 'c']\">!</xsl:message><out/>"), None);
    assert_eq!(messages, vec!["a b c!".to_owned()]);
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

#[test]
fn xslt_functions_of_instructions_to_come() {
    // Section G.2's functions are all known (function-available, xslt30-test use-when-0407a). Those whose instruction
    // or declaration is still to come find what it would make absent, as the specification says then; the others
    // are not implemented yet (KXNI0001), not unknown (XPST0017).
    assert_eq!(run("<xsl:value-of select=\"function-available('key'), function-available('document', 2), function-available('copy-of', 1), function-available('current-group')\"/>"), "true true true true");
    assert_eq!(run("<xsl:sequence select='current-group()'/>"), "XTDE1061");
    assert_eq!(run("<xsl:sequence select='current-grouping-key()'/>"), "XTDE1071");
    assert_eq!(run("<xsl:sequence select='current-merge-group()'/>"), "XTDE3480");
    assert_eq!(run("<xsl:sequence select='current-merge-key()'/>"), "XTDE3510");
    assert_eq!(run("<xsl:sequence select=\"key('k', 1)\"/>"), "XTDE1260");
    assert_eq!(run("<xsl:sequence select=\"accumulator-after('a')\"/>"), "XTDE3340");
    assert_eq!(run("<xsl:value-of select='string-length(regex-group(1))'/>"), "0");
    assert_eq!(run("<xsl:sequence select=\"document('a.xml')\"/>"), "XTDE1162");
    // With no base output URI, the current output URI is absent (section 25.3.1).
    assert_eq!(run("<xsl:value-of select='count(current-output-uri())'/>"), "0");
    assert_eq!(run("<xsl:sequence select=\"stream-available('a.xml')\"/>"), "false");
}

#[test]
fn sequence_with_a_sequence_constructor() {
    // Section 11.6 (xsl:sequence): select or the contained sequence constructor (XTSE3185 for both; xsl:fallback
    // children do not count); neither gives the empty sequence.
    assert_eq!(run("<out><xsl:sequence><xsl:value-of select='1'/><xsl:text>|</xsl:text><xsl:value-of select='2'/></xsl:sequence></out>"), "<out>1|2</out>");
    assert_eq!(run("<xsl:value-of select='count(1)'/><xsl:sequence/>"), "1");
    assert_eq!(run("<xsl:sequence select='1'><xsl:fallback>x</xsl:fallback></xsl:sequence>"), "1");
    assert_eq!(run("<xsl:sequence select='1'><a/></xsl:sequence>"), "XTSE3185");
}

#[test]
fn zero_length_text_nodes() {
    // xsl:value-of and xsl:text construct a text node even when it is zero-length (section 11.4); a raw sequence keeps
    // it, content drops it (section 5.7.1) after it has parted the atomic values on either side.
    let length_and_count = |body: &str| run(&format!("<xsl:variable name='t' as='text()'>{body}</xsl:variable><xsl:value-of select='string-length($t), count($t)'/>"));
    assert_eq!(length_and_count("<xsl:value-of select=\"''\"/>"), "0 1");
    assert_eq!(length_and_count("<xsl:text/>"), "0 1");
    assert_eq!(run("<out><xsl:sequence select=\"'a'\"/><xsl:text/><xsl:sequence select=\"'b'\"/></out>"), "<out>ab</out>");
    assert_eq!(run("<out><xsl:sequence select=\"'a'\"/><xsl:sequence select=\"'b'\"/></out>"), "<out>a b</out>");
    assert_eq!(run("<out><xsl:value-of select=\"''\"/></out>"), "<out/>");
}

#[test]
fn simple_content_from_select_and_value_templates() {
    // Section 5.7.2 for select and for value templates too: zero-length text nodes are discarded and adjacent text
    // nodes merged before the strings are joined (the f:wrap example of section 11.4).
    let w = "<xsl:variable name='w' as='text()*'><xsl:text>(</xsl:text><xsl:value-of select=\"'x'\"/><xsl:text>)</xsl:text></xsl:variable><xsl:variable name='t' as='text()'><xsl:text/></xsl:variable>";
    assert_eq!(run(&format!("{w}<xsl:value-of select='$w'/>")), "(x)");
    assert_eq!(run(&format!("{w}<xsl:value-of select='data($w)'/>")), "( x )");
    assert_eq!(run(&format!("{w}<xsl:value-of select=\"'a', $t, 'b'\" separator='-'/>")), "a-b");
    assert_eq!(run(&format!("{w}<out a='{{$w}}' b='{{$t, 1}}'/>")), "<out a=\"(x)\" b=\"1\"/>");
    assert_eq!(run(&format!("{w}<out xsl:expand-text='yes'>{{$w}}</out>")), "<out>(x)</out>");
}

#[test]
fn attributes_in_a_document_node() {
    // Section 5.7.1: an attribute or namespace node in a document node's content is XTDE0420; after an element's
    // children, XTDE0410.
    assert_eq!(run("<xsl:document><xsl:attribute name='a'>1</xsl:attribute></xsl:document>"), "XTDE0420");
    assert_eq!(run("<xsl:document><xsl:namespace name='p'>urn:p</xsl:namespace></xsl:document>"), "XTDE0420");
    assert_eq!(run("<xsl:variable name='v'><xsl:attribute name='a'/></xsl:variable><xsl:sequence select='$v'/>"), "XTDE0420");
    assert_eq!(run("<out><x/><xsl:attribute name='a'>1</xsl:attribute></out>"), "XTDE0410");
}

#[test]
fn function_items_in_the_final_result() {
    // Section 2.3.6: the final result tree is made by sequence normalization, where a function item at the top is
    // SENR0001 (xslt30-test output-0710); within an element, or in a temporary tree, it is XTDE0450 (section 5.7.1).
    assert_eq!(run("<xsl:sequence select='map{1:2}'/>"), "SENR0001");
    assert_eq!(run("<xsl:sequence select='1, abs#1'/>"), "SENR0001");
    assert_eq!(run("<o><xsl:sequence select='map{1:2}'/></o>"), "XTDE0450");
    assert_eq!(run("<xsl:variable name='v'><xsl:sequence select='map{1:2}'/></xsl:variable><xsl:sequence select='$v'/>"), "XTDE0450");
}

#[test]
fn inherit_namespaces() {
    // Sections 11.1.2, 11.2, 11.9.1: inherit-namespaces="no" keeps an element's namespace nodes from its children; a
    // default namespace is undeclared for them, a prefix too (XML 1.0 serialization cannot write that).
    assert_eq!(
        run("<xsl:element name='d' namespace='urn:x' inherit-namespaces='no'><x:s xmlns:x='urn:x'><e/></x:s></xsl:element>"),
        "<d xmlns=\"urn:x\"><x:s xmlns=\"\" xmlns:x=\"urn:x\"><e/></x:s></d>"
    );
    let prefixes = |path: &str, tree: &str| run(&format!("<xsl:variable name='t'>{tree}</xsl:variable><xsl:value-of select='sort(in-scope-prefixes($t/{path}))'/>"));
    // A literal result element child has the stylesheet's namespace nodes of its own; xsl:element's has none.
    assert_eq!(prefixes("d/e", "<d xmlns:p='urn:p' xsl:inherit-namespaces='no'><xsl:element name='e'/></d>"), "xml");
    assert_eq!(prefixes("d/e", "<d xmlns:p='urn:p'><xsl:element name='e'/></d>"), "p xml");
    assert_eq!(prefixes("d/e", "<d xmlns:p='urn:p' xsl:inherit-namespaces='no'><e/></d>"), "p xml");
    assert_eq!(prefixes("d/e/f", "<d xmlns:p='urn:p' xsl:inherit-namespaces='no'><xsl:element name='e'><xsl:element name='f'/></xsl:element></d>"), "xml");
    assert_eq!(prefixes("d/*", "<d xmlns:p='urn:p' xsl:inherit-namespaces='no'><xsl:element name='p:e'/></d>"), "p xml");
    // Only the namespace nodes made for that element stay with it; an outer element's pass on (xslt30-test
    // element-0306): its own binding of a prefix gives way to the outer one.
    assert_eq!(prefixes("o/*/e", "<o xmlns:q='urn:q'><xsl:element name='d' namespace='urn:x' inherit-namespaces='no'><xsl:element name='e'/></xsl:element></o>"), "q xml");
    assert_eq!(prefixes("o/d/e", "<o xmlns:q='urn:q'><d xmlns:q='urn:q2' xsl:inherit-namespaces='no'><xsl:element name='e'/></d></o>"), "q xml");
    assert_eq!(run("<o xmlns:q='urn:q'><d xmlns:q='urn:q2' xsl:inherit-namespaces='no'><xsl:element name='e'/></d></o>"), "<o xmlns:q=\"urn:q\"><d xmlns:q=\"urn:q2\"><e xmlns:q=\"urn:q\"/></d></o>");
    // Nor does an element that does not pass its own on pass on what it was given: below a run of such elements, a
    // child has what the nearest element that passes its own on has (xslt30-test copy-0613).
    assert_eq!(prefixes("o/*/*/f", "<o xmlns:q='urn:q'><xsl:element name='p:d' namespace='urn:d' inherit-namespaces='no'><xsl:element name='p:e' namespace='urn:d' inherit-namespaces='no'><xsl:element name='f'/></xsl:element></xsl:element></o>"), "q xml");
    assert_eq!(prefixes("*/*/f", "<xsl:element name='p:d' namespace='urn:d' inherit-namespaces='no'><xsl:element name='p:e' namespace='urn:d' inherit-namespaces='no'><xsl:element name='f'/></xsl:element></xsl:element>"), "xml");
    let copy = "<xsl:variable name='s'><a xmlns:p='urn:p'/></xsl:variable><xsl:for-each select='$s/a'><xsl:copy inherit-namespaces='no'><c/></xsl:copy></xsl:for-each>";
    assert_eq!(prefixes("a/c", copy), "xml");
    assert_eq!(run("<d xmlns:p='urn:p' xsl:inherit-namespaces='no'><xsl:element name='e'/></d>"), "<d xmlns:p=\"urn:p\"><e/></d>");
    // Section 11.9.2: copy-namespaces="no" holds for the descendants copied too - each has only the namespace nodes
    // its names need, not its copied parent's; an outer element's still pass on (xslt30-test copy-1221).
    let deep = "<xsl:variable name='s'><w xmlns:w='urn:w'><a xmlns:a='urn:a' a:t='1'><b xmlns='urn:b'/></a></w></xsl:variable><xsl:variable name='r'><o xmlns:q='urn:q'><xsl:copy-of select='$s/w/a' copy-namespaces='no'/></o></xsl:variable>";
    assert_eq!(run(&format!("{deep}<xsl:value-of select='sort(in-scope-prefixes($r/o/a))'/>")), "a q xml");
    assert_eq!(run(&format!("{deep}<xsl:value-of select='sort(in-scope-prefixes($r/o/a/*))'/>")), " q xml");
    assert_eq!(run(&format!("{deep}<xsl:value-of select='sort(in-scope-prefixes($r/o/a/*))'/>").replace("copy-namespaces='no'", "")), " a q w xml");
}

#[test]
fn xml_id_attributes() {
    // Sections 11.1.2, 11.3: a constructed xml:id attribute - of a literal result element or by xsl:attribute - has
    // its value space-normalized and is an ID (xslt30-test key-077).
    let t = "<xsl:variable name='t'><a xml:id=' x '/><b><xsl:attribute name='xml:id'> z  </xsl:attribute></b><c id='n'/></xsl:variable>";
    assert_eq!(run(&format!("{t}<xsl:value-of select=\"name(id('x', $t)), name(id('z', $t)), count(id('n', $t)), '[' || $t/a/@xml:id || ']'\"/>")), "a b 0 [x]");
    // A copy of one is too.
    assert_eq!(run(&format!("{t}<xsl:variable name='u'><xsl:copy-of select='$t/b'/></xsl:variable><xsl:value-of select=\"name(id('z', $u))\"/>")), "b");
}

#[test]
fn namespace_errors() {
    // Section 5.7.1: XTDE0440 for a default namespace node on an element in no namespace; sections 11.2, 11.3, 11.7:
    // the xmlns namespace is no element's, attribute's or namespace node's (XTDE0835, XTDE0865, XTDE0905); a name
    // that starts with a colon is no QName (XTDE0820, XTDE0850).
    assert_eq!(run("<out><xsl:namespace name=''>urn:d</xsl:namespace></out>"), "XTDE0440");
    assert_eq!(run("<x:out xmlns:x='urn:x'><xsl:namespace name=''>urn:d</xsl:namespace></x:out>"), "<x:out xmlns:x=\"urn:x\" xmlns=\"urn:d\"/>");
    assert_eq!(run("<out><xsl:namespace name='p'>http://www.w3.org/2000/xmlns/</xsl:namespace></out>"), "XTDE0905");
    assert_eq!(run("<xsl:element name='e' namespace='http://www.w3.org/2000/xmlns/'/>"), "XTDE0835");
    assert_eq!(run("<out><xsl:attribute name='a:b' namespace='http://www.w3.org/2000/xmlns/'/></out>"), "XTDE0865");
    assert_eq!(run("<xsl:element name=':foo'/>"), "XTDE0820");
    assert_eq!(run("<out><xsl:attribute name=':a'/></out>"), "XTDE0850");
}

#[test]
fn message_content_errors() {
    // Section 23.1: a dynamic error in evaluating xsl:message's select or content does not fail the transformation;
    // the message then is one that tells of the error. terminate still stops it, and its own value is no content.
    for content in ["<xsl:attribute name='a'/>", "<xsl:value-of select='1 div 0'/>", "<xsl:sequence select='map{}'/>", "<xsl:sequence select='true#0'/>"] {
        let (result, messages) = run_xsl_messages(&initial(&format!("<xsl:message>{content}</xsl:message><out/>")), None);
        assert_eq!((result.as_str(), messages.len()), ("<out/>", 1), "{content}");
    }
    let (_, messages) = run_xsl_messages(&initial("<xsl:message select='1 div 0'/><out/>"), None);
    assert!(messages[0].contains("FOAR0001"), "{messages:?}");
    assert_eq!(run("<xsl:message terminate='yes' select='1 div 0'/>"), "XTMM9000");
    // A value that is no boolean: static when it is written as it is (section 2.9), dynamic from an expression.
    assert_eq!(run("<xsl:message terminate='maybe'>x</xsl:message>"), "XTSE0020");
    assert_eq!(run("<xsl:message terminate=\"{'maybe'}\">x</xsl:message>"), "XTDE0030");
}

#[test]
fn a_prefix_bound_to_another_namespace_gets_a_number() {
    // Section 5.7.3 (namespace fixup): the prefix chosen keeps the one written as its stem, numbered from 0 for the
    // element and from its place for an attribute (the choice is the processor's; xslt30-test expects this one).
    assert_eq!(run("<p:out xmlns:p='urn:a'><xsl:element name='p:in' namespace='urn:b'><xsl:namespace name='p' select=\"'urn:c'\"/></xsl:element></p:out>"), "<p:out xmlns:p=\"urn:a\"><p_0:in xmlns:p=\"urn:c\" xmlns:p_0=\"urn:b\"/></p:out>");
    assert_eq!(
        run("<out xmlns:p='urn:a'><xsl:attribute name='n'>1</xsl:attribute><xsl:attribute name='p:x' namespace='urn:b'>v</xsl:attribute></out>"),
        "<out xmlns:p=\"urn:a\" xmlns:p_2=\"urn:b\" n=\"1\" p_2:x=\"v\"/>"
    );
    assert_eq!(
        run("<out xmlns:p='urn:a'><xsl:attribute name='p:x' namespace='urn:b'>v</xsl:attribute></out>"),
        "<out xmlns:p=\"urn:a\" xmlns:p_1=\"urn:b\" p_1:x=\"v\"/>"
    );
    assert_eq!(
        run("<out xmlns:p='urn:a' xmlns:p_1='urn:c'><xsl:attribute name='p:x' namespace='urn:b'>v</xsl:attribute></out>"),
        "<out xmlns:p=\"urn:a\" xmlns:p_1=\"urn:c\" xmlns:p_2=\"urn:b\" p_2:x=\"v\"/>"
    );
    // No prefix written: ns and a number.
    assert_eq!(run("<out><xsl:attribute name='x' namespace='urn:b'>v</xsl:attribute></out>"), "<out xmlns:ns0=\"urn:b\" ns0:x=\"v\"/>");
}
