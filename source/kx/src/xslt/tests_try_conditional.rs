//! xsl:try, xsl:assert, conditional content construction and the map instructions (XSLT 3.0 sections 8.3, 23.2,
//! 8.4, 21.3) - M3c Task 6.

use super::test_helpers::{MAIN_URI, XSL, run_modules, run_xsl, run_xsl_configured};

fn sheet(body: &str) -> String {
    format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:err='http://www.w3.org/2005/xqt-errors' xmlns:map='http://www.w3.org/2005/xpath-functions/map' exclude-result-prefixes='f xs err map'>{body}</xsl:stylesheet>"
    )
}

/// The result of body as the template for the root of source.
fn on(source: &str, body: &str) -> String {
    run_xsl(&sheet(&format!("<xsl:template match='/'>{body}</xsl:template>")), Some(source))
}

fn run(body: &str) -> String {
    on("<r/>", body)
}

/// run, with assertions enabled.
fn asserted(body: &str) -> String {
    run_xsl_configured(&sheet(&format!("<xsl:template match='/'>{body}</xsl:template>")), Some("<r/>"), |t| t.assertions = true)
}

#[test]
fn try_gives_its_value_or_the_catch() {
    // Section 8.3: select's value, or the sequence constructor's; the first applicable xsl:catch's when it fails.
    assert_eq!(run("<xsl:try select=\"'ok'\"><xsl:catch>caught</xsl:catch></xsl:try>"), "ok");
    assert_eq!(run("<xsl:try select='1 div 0'><xsl:catch>caught</xsl:catch></xsl:try>"), "caught");
    assert_eq!(run("<xsl:try>body<xsl:catch>caught</xsl:catch></xsl:try>"), "body");
    assert_eq!(run("<xsl:try><a/><xsl:sequence select='1 div 0'/><xsl:catch><b/></xsl:catch></xsl:try>"), "<b/>");
    // Neither select nor content: the empty sequence; a catch's select or content, neither: the empty sequence.
    assert_eq!(run("<out><xsl:try><xsl:catch>c</xsl:catch></xsl:try></out>"), "<out/>");
    assert_eq!(run("<out><xsl:try select='1 div 0'><xsl:catch/></xsl:try></out>"), "<out/>");
    assert_eq!(run("<xsl:try select='1 div 0'><xsl:catch select=\"'s'\"/></xsl:try>"), "s");
    // xsl:fallback may stand anywhere and is ignored; rollback-output is yes or no.
    assert_eq!(run("<xsl:try rollback-output='no'><xsl:fallback/>x<xsl:catch/><xsl:fallback/></xsl:try>"), "x");
    assert_eq!(run("<xsl:try rollback-output='maybe'>x<xsl:catch/></xsl:try>"), "XTSE0020");
    // The variables of the body are not in scope in xsl:catch.
    assert_eq!(run("<xsl:try><xsl:variable name='v' select='1'/><xsl:sequence select='$v div 0'/><xsl:catch><xsl:value-of select='$v'/></xsl:catch></xsl:try>"), "XPST0008");
}

#[test]
fn try_static_errors() {
    assert_eq!(run("<xsl:try select='1'>x<xsl:catch/></xsl:try>"), "XTSE3140");
    assert_eq!(run("<xsl:try select='1'><xsl:fallback/><xsl:catch/></xsl:try>"), "1");
    assert_eq!(run("<xsl:try select='1 div 0'><xsl:catch select='2'>x</xsl:catch></xsl:try>"), "XTSE3150");
    // At least one xsl:catch, after the sequence constructor.
    assert_eq!(run("<xsl:try>x</xsl:try>"), "XTSE0010");
    assert_eq!(run("<xsl:try><xsl:catch/>x</xsl:try>"), "XTSE0010");
    assert_eq!(run("<xsl:try><xsl:catch/><e/></xsl:try>"), "XTSE0010");
    assert_eq!(run("<e><xsl:catch/></e>"), "XTSE0010");
    // errors holds NameTests.
    assert_eq!(run("<xsl:try select='1'><xsl:catch errors='1bad'/></xsl:try>"), "XTSE0020");
    assert_eq!(run("<xsl:try select='1'><xsl:catch errors='q:x'/></xsl:try>"), "XTSE0280");
}

#[test]
fn catch_chooses_by_the_error_code() {
    let caught = |errors: &str, select: &str| run(&format!("<xsl:try select=\"{select}\"><xsl:catch errors='{errors}'>caught</xsl:catch></xsl:try>"));
    assert_eq!(caught("*", "1 div 0"), "caught");
    assert_eq!(caught("err:FOAR0001", "1 div 0"), "caught");
    assert_eq!(caught("err:XPTY0004", "1 div 0"), "FOAR0001");
    assert_eq!(caught("err:XPTY0004 err:FOAR0001", "1 div 0"), "caught");
    assert_eq!(caught("Q{http://www.w3.org/2005/xqt-errors}FOAR0001", "1 div 0"), "caught");
    assert_eq!(caught("err:*", "1 div 0"), "caught");
    assert_eq!(caught("*:FOAR0001", "1 div 0"), "caught");
    assert_eq!(caught("Q{urn:x}*", "1 div 0"), "FOAR0001");
    assert_eq!(caught("Q{urn:x}*", "error(QName('urn:x', 'e'))"), "caught");
    assert_eq!(caught("f:*", "error(QName('urn:f', 'e'))"), "caught");
    assert_eq!(caught("f:e", "error(QName('urn:f', 'e'))"), "caught");
    assert_eq!(caught("f:other", "error(QName('urn:f', 'e'))"), "Q{urn:f}e");
    // The first xsl:catch that applies, in document order.
    assert_eq!(
        run("<xsl:try select='1 div 0'><xsl:catch errors='err:XPTY0004'>a</xsl:catch><xsl:catch errors='err:FOAR0001'>b</xsl:catch><xsl:catch>c</xsl:catch></xsl:try>"),
        "b"
    );
}

#[test]
fn error_variables() {
    // err:code, err:description and err:value (fn:error's three arguments).
    assert_eq!(
        run("<xsl:try select=\"error(QName('urn:f', 'e'), 'd', 42)\"><xsl:catch select='namespace-uri-from-QName($err:code), local-name-from-QName($err:code), $err:description, $err:value'/></xsl:try>"),
        "urn:f e d 42"
    );
    // No description given: the empty sequence; no value: the empty sequence.
    assert_eq!(run("<xsl:try select=\"error(QName('urn:f', 'e'))\"><xsl:catch select='count($err:description), count($err:value)'/></xsl:try>"), "0 0");
    // An error of the specifications: its code in the standard error namespace, a description.
    assert_eq!(
        run("<xsl:try select='1 div 0'><xsl:catch select='local-name-from-QName($err:code), namespace-uri-from-QName($err:code), exists($err:description)'/></xsl:try>"),
        "FOAR0001 http://www.w3.org/2005/xqt-errors true"
    );
    // The module of the xsl:try; no line and column numbers.
    assert_eq!(
        run_modules(
            &sheet("<xsl:template match='/'><xsl:try select='1 div 0'><xsl:catch select='$err:module, count(($err:line-number, $err:column-number))'/></xsl:try></xsl:template>"),
            &[],
            Some("<r/>"),
            false
        ),
        format!("{MAIN_URI} 0")
    );
    // xsl:message terminate="yes": its document is err:value, XTMM9000 or its error-code the code.
    assert_eq!(
        run("<xsl:try><xsl:message terminate='yes'><m>x</m></xsl:message><xsl:catch select='$err:value/m/string(), $err:value instance of document-node(), local-name-from-QName($err:code)'/></xsl:try>"),
        "x true XTMM9000"
    );
    assert_eq!(run("<xsl:try><xsl:message terminate='yes' error-code='f:oops'/><xsl:catch errors='f:oops' select=\"'got'\"/></xsl:try>"), "got");
}

#[test]
fn nested_tries_and_errors_in_a_catch() {
    assert_eq!(run("<xsl:try><xsl:try select='1 div 0'><xsl:catch errors='err:FOAR0001'>inner</xsl:catch></xsl:try><xsl:catch>outer</xsl:catch></xsl:try>"), "inner");
    assert_eq!(run("<xsl:try><xsl:try select='1 div 0'><xsl:catch errors='err:XPTY0004'>inner</xsl:catch></xsl:try><xsl:catch>outer</xsl:catch></xsl:try>"), "outer");
    // An error in an xsl:catch is not caught by its siblings, but by an outer xsl:try.
    assert_eq!(
        run("<xsl:try><xsl:try select='1 div 0'><xsl:catch errors='err:FOAR0001' select=\"error(QName('urn:f', 'again'))\"/><xsl:catch>sibling</xsl:catch></xsl:try><xsl:catch select='local-name-from-QName($err:code)'/></xsl:try>"),
        "again"
    );
    // Re-thrown with fn:error.
    assert_eq!(
        run("<xsl:try><xsl:try select='1 div 0'><xsl:catch select='error($err:code, $err:description, $err:value)'/></xsl:try><xsl:catch select='local-name-from-QName($err:code)'/></xsl:try>"),
        "FOAR0001"
    );
    assert_eq!(run("<xsl:try select=\"error(QName('urn:f', 'e'), 'd', 42)\"><xsl:catch select='error($err:code, $err:description, $err:value)'/></xsl:try>"), "Q{urn:f}e");
}

#[test]
fn a_failed_body_leaves_no_output() {
    assert_eq!(
        run("<out><xsl:try><e a='1'><f/><xsl:attribute name='b' select='1 div 0'/></e><g/><xsl:sequence select='1 div 0'/><xsl:catch><caught/></xsl:catch></xsl:try></out>"),
        "<out><caught/></out>"
    );
    // An attribute the body wrote for the element around the xsl:try is not kept either.
    assert_eq!(
        run("<out><xsl:try><xsl:attribute name='a'>1</xsl:attribute><xsl:sequence select='1 div 0'/><xsl:catch><xsl:attribute name='b'>2</xsl:attribute></xsl:catch></xsl:try></out>"),
        "<out b=\"2\"/>"
    );
    // An error in building an element in the body is caught.
    assert_eq!(run("<out><xsl:try><e><f/><xsl:attribute name='a'>1</xsl:attribute></e><xsl:catch select='local-name-from-QName($err:code)'/></xsl:try></out>"), "<out>XTDE0410</out>");
    // The xsl:try's value is fine; the element around it, built with it, is what fails (section 8.3: an error in
    // the construct that places the requirement).
    assert_eq!(run("<out><x/><xsl:try><xsl:attribute name='a'>1</xsl:attribute><xsl:catch>caught</xsl:catch></xsl:try></out>"), "XTDE0410");
}

#[test]
fn limits_are_not_caught() {
    // Run as the recursion test of tests_globals is: with the stack the host gives a transformation.
    let s = sheet("<xsl:template match='/'><xsl:try><xsl:call-template name='t'/><xsl:catch>caught</xsl:catch></xsl:try></xsl:template><xsl:template name='t'><xsl:call-template name='t'/></xsl:template>");
    let r = crate::host::run_with_stack(64 * 1024 * 1024, move || run_xsl(&s, Some("<r/>"))).unwrap();
    assert!(r.starts_with("KXLM"), "{r}");
}

#[test]
fn the_state_after_a_caught_error_is_as_before_the_try() {
    // Review Focus 4: the current group, the captured substrings, current() and the focus are the ones the xsl:try
    // began with.
    assert_eq!(
        run("<xsl:for-each-group select='1 to 4' group-by='. mod 2'><xsl:try><xsl:for-each-group select='current-group()' group-by='.'><xsl:sequence select='1 div 0'/></xsl:for-each-group><xsl:catch/></xsl:try>[<xsl:value-of select='current-group()'/>]</xsl:for-each-group>"),
        "[1 3][2 4]"
    );
    assert_eq!(
        run("<xsl:analyze-string select=\"'a1'\" regex='([a-z])([0-9])'><xsl:matching-substring><xsl:try><xsl:analyze-string select=\"'zz'\" regex='(z)'><xsl:matching-substring><xsl:sequence select='1 div 0'/></xsl:matching-substring></xsl:analyze-string><xsl:catch/></xsl:try><xsl:value-of select='regex-group(2), .'/></xsl:matching-substring></xsl:analyze-string>"),
        "1 a1"
    );
    let xsl = sheet(
        "<xsl:template match='/'><xsl:for-each select='r/c'><xsl:try><xsl:apply-templates select='.' mode='m'/><xsl:catch/></xsl:try><xsl:value-of select='current()/@n, position()'/>;</xsl:for-each></xsl:template><xsl:template match='c' mode='m'><x/><xsl:sequence select='1 div 0'/></xsl:template>",
    );
    assert_eq!(run_xsl(&xsl, Some("<r><c n='a'/><c n='b'/></r>")), "a 1;b 2;");
    let xsl = sheet("<xsl:function name='f:g'><xsl:param name='x'/><e><xsl:sequence select='$x div 0'/></e></xsl:function><xsl:template match='/'><xsl:try select='f:g(1)'><xsl:catch select=\"'c'\"/></xsl:try></xsl:template>");
    assert_eq!(run_xsl(&xsl, Some("<r/>")), "c");
    // Inside xsl:iterate: the iteration goes on after the caught error.
    assert_eq!(run("<xsl:iterate select='1 to 3'><xsl:param name='s' select='0'/><xsl:on-completion select='$s'/><xsl:try select='1 div (. - 2)'><xsl:catch/></xsl:try><xsl:next-iteration><xsl:with-param name='s' select='$s + .'/></xsl:next-iteration></xsl:iterate>"), "-1 1 6");
}

#[test]
fn assertions() {
    // Disabled by default: nothing is evaluated.
    assert_eq!(run("<xsl:assert test='false()'/>ok"), "ok");
    assert_eq!(run("<xsl:assert test='1 div 0'/>ok"), "ok");
    assert_eq!(asserted("<xsl:assert test='true()'/>ok"), "ok");
    assert_eq!(asserted("<xsl:assert test='false()'/>ok"), "XTMM9001");
    // An error in test is a failed assertion.
    assert_eq!(asserted("<xsl:assert test='1 div 0'/>ok"), "XTMM9001");
    assert_eq!(asserted("<xsl:assert test='false()' error-code='f:bad'/>"), "Q{urn:f}bad");
    // Caught: err:value is the document the content makes (select's value copied first).
    assert_eq!(asserted("<xsl:try><xsl:assert test='false()'><m>why</m></xsl:assert><xsl:catch select='local-name-from-QName($err:code), $err:value/m/string()'/></xsl:try>"), "XTMM9001 why");
    assert_eq!(asserted("<xsl:try><xsl:assert test='false()' select=\"'s'\"/><xsl:catch select='string($err:value)'/></xsl:try>"), "s");
    assert_eq!(run("<xsl:assert/>"), "XTSE0010");
}

#[test]
fn on_empty_and_on_non_empty() {
    // Section 8.4.2: xsl:on-empty when everything else gives vacuous items only.
    assert_eq!(run("<out><xsl:sequence select=\"''\"/><xsl:on-empty>none</xsl:on-empty></out>"), "<out>none</out>");
    assert_eq!(run("<out><xsl:value-of select='1'/><xsl:on-empty>none</xsl:on-empty></out>"), "<out>1</out>");
    assert_eq!(run("<out><xsl:document/><xsl:value-of select='()'/><xsl:on-empty>none</xsl:on-empty></out>"), "<out>none</out>");
    // An attribute, an element - empty or not - are not vacuous.
    assert_eq!(run("<out><xsl:attribute name='a'>1</xsl:attribute><xsl:on-empty>none</xsl:on-empty></out>"), "<out a=\"1\"/>");
    assert_eq!(run("<out><e/><xsl:on-empty>none</xsl:on-empty></out>"), "<out><e/></out>");
    // Alone, it is always evaluated; select or content (XTSE3185).
    assert_eq!(run("<out><xsl:on-empty select=\"'n'\"/></out>"), "<out>n</out>");
    assert_eq!(run("<out><xsl:on-empty select=\"'n'\">x</xsl:on-empty></out>"), "XTSE3185");
    // Its value replaces the vacuous items (a sequence, not only content).
    assert_eq!(run("<xsl:variable name='v' as='item()*'><xsl:sequence select=\"'', ''\"/><xsl:on-empty select='0'/></xsl:variable><xsl:value-of select='count($v), $v'/>"), "1 0");
    // Section 8.4.3: xsl:on-non-empty in its place, only when something else gives a non-vacuous item.
    let list = "<out><xsl:on-non-empty>[</xsl:on-non-empty><xsl:value-of select='r/c'/><xsl:on-non-empty>]</xsl:on-non-empty></out>";
    assert_eq!(on("<r><c>x</c></r>", list), "<out>[x]</out>");
    assert_eq!(on("<r/>", list), "<out/>");
    let both = "<out><xsl:on-non-empty>h;</xsl:on-non-empty><xsl:for-each select='r/c'><xsl:value-of select='.'/>;</xsl:for-each><xsl:on-empty>none</xsl:on-empty></out>";
    assert_eq!(on("<r><c>x</c><c>y</c></r>", both), "<out>h;x;y;</out>");
    assert_eq!(on("<r/>", both), "<out>none</out>");
    // In a function's body.
    let xsl = sheet("<xsl:function name='f:g'><xsl:param name='s'/><xsl:sequence select='$s[. ne 0]'/><xsl:on-empty select=\"'nothing'\"/></xsl:function><xsl:template match='/'><xsl:value-of select='f:g((0, 0)), f:g((0, 3))'/></xsl:template>");
    assert_eq!(run_xsl(&xsl, Some("<r/>")), "nothing 3");
}

#[test]
fn on_empty_stands_last_and_alone() {
    assert_eq!(run("<out><xsl:on-empty>a</xsl:on-empty><xsl:value-of select='1'/></out>"), "XTSE0010");
    assert_eq!(run("<out><xsl:on-empty>a</xsl:on-empty><e/></out>"), "XTSE0010");
    assert_eq!(run("<out><xsl:on-empty>a</xsl:on-empty>text</out>"), "XTSE0010");
    assert_eq!(run("<out><xsl:on-empty>a</xsl:on-empty><xsl:on-empty>b</xsl:on-empty></out>"), "XTSE0010");
    assert_eq!(run("<out><xsl:on-empty>a</xsl:on-empty> <xsl:fallback/><!-- c --></out>"), "<out>a</out>");
    // xsl:on-non-empty may stand anywhere, more than once.
    assert_eq!(run("<out><xsl:value-of select='1'/><xsl:on-non-empty>a</xsl:on-non-empty><xsl:on-non-empty>b</xsl:on-non-empty></out>"), "<out>1ab</out>");
}

#[test]
fn where_populated() {
    // Section 8.4.1: an element with no children is dropped - its attributes do not count.
    let list = "<xsl:where-populated><ul class='c'><xsl:for-each select='r/i'><li/></xsl:for-each></ul></xsl:where-populated>";
    assert_eq!(on("<r/>", &format!("<out>{list}</out>")), "<out/>");
    assert_eq!(on("<r><i/></r>", &format!("<out>{list}</out>")), "<out><ul class=\"c\"><li/></ul></out>");
    // A whitespace text child, an empty child element: not deemed empty.
    assert_eq!(run("<xsl:where-populated><e><xsl:text> </xsl:text></e></xsl:where-populated>"), "<e> </e>");
    assert_eq!(run("<xsl:where-populated><e><f/></e></xsl:where-populated>"), "<e><f/></e>");
    // Atomic values whose string is empty, an empty map, an array of such: dropped.
    assert_eq!(run("<xsl:variable name='v' as='item()*'><xsl:where-populated><xsl:sequence select=\"'', 'a', map{}, [], ['', ()], map{1: 2}\"/></xsl:where-populated></xsl:variable><xsl:value-of select='count($v)'/>"), "2");
    // A document node without children is dropped, an attribute with an empty value too.
    assert_eq!(run("<xsl:variable name='v' as='item()*'><xsl:where-populated><xsl:document/><xsl:document>x</xsl:document></xsl:where-populated></xsl:variable><xsl:value-of select='count($v)'/>"), "1");
    assert_eq!(run("<out><xsl:where-populated><xsl:attribute name='a'/><xsl:attribute name='b'>1</xsl:attribute></xsl:where-populated></out>"), "<out b=\"1\"/>");
}

#[test]
fn map_instructions() {
    // Section 21.3: the maps of the content merged.
    assert_eq!(
        run("<xsl:variable name='m' as='map(*)'><xsl:map><xsl:map-entry key=\"'a'\" select='1'/><xsl:map-entry key=\"'b'\">2</xsl:map-entry></xsl:map></xsl:variable><xsl:value-of select='map:size($m), $m?a, $m?b'/>"),
        "2 1 2"
    );
    assert_eq!(run("<xsl:variable name='m' as='map(*)'><xsl:map><xsl:for-each select='1 to 3'><xsl:map-entry key='.' select='. * 10'/></xsl:for-each></xsl:map></xsl:variable><xsl:value-of select='$m(2)'/>"), "20");
    assert_eq!(run("<xsl:variable name='m' as='map(*)'><xsl:map/></xsl:variable><xsl:value-of select='map:size($m)'/>"), "0");
    // An xs:untypedAtomic key becomes an xs:string.
    assert_eq!(on("<r k='x'/>", "<xsl:variable name='m' as='map(*)'><xsl:map><xsl:map-entry key='r/@k' select='1'/></xsl:map></xsl:variable><xsl:value-of select='$m?x, map:keys($m) instance of xs:string'/>"), "1 true");
    // Neither select nor content: the empty sequence.
    assert_eq!(run("<xsl:variable name='m' as='map(*)'><xsl:map-entry key=\"'a'\"/></xsl:variable><xsl:value-of select=\"map:contains($m, 'a'), count($m?a)\"/>"), "true 0");
    // Errors.
    assert_eq!(run("<xsl:variable name='m' as='map(*)'><xsl:map><xsl:map-entry key=\"'a'\" select='1'/><xsl:map-entry key=\"'a'\" select='2'/></xsl:map></xsl:variable><xsl:value-of select='$m?a'/>"), "XTDE3365");
    assert_eq!(run("<xsl:variable name='m' as='map(*)'><xsl:map><xsl:sequence select='1'/></xsl:map></xsl:variable><xsl:value-of select='$m?a'/>"), "XTTE3375");
    assert_eq!(run("<xsl:map-entry key=\"'a'\" select='1'>x</xsl:map-entry>"), "XTSE3280");
    assert_eq!(run("<xsl:variable name='m' as='map(*)'><xsl:map-entry key=\"'a'\" select='1'><xsl:fallback/></xsl:map-entry></xsl:variable><xsl:value-of select='$m?a'/>"), "1");
    assert_eq!(run("<xsl:variable name='m' as='map(*)'><xsl:map-entry key='1, 2' select='1'/></xsl:variable><xsl:value-of select='map:size($m)'/>"), "XPTY0004");
    assert_eq!(run("<xsl:map-entry select='1'/>"), "XTSE0010");
}

#[test]
fn errors_of_global_variables_are_not_caught() {
    // Section 8.3: errors in evaluating a variable declared and initialized outside the xsl:try are not caught
    // (try-028); a global's own initialization may catch its errors.
    let xsl = sheet("<xsl:param name='p' select='0'/><xsl:variable name='q' select='22 div $p'/><xsl:template match='/'><out><xsl:try><v><xsl:value-of select='$q'/></v><xsl:catch><caught/></xsl:catch></xsl:try></out></xsl:template>");
    assert_eq!(run_xsl(&xsl, Some("<r/>")), "FOAR0001");
    let xsl = sheet("<xsl:variable name='q' select='1 div 0'/><xsl:function name='f:g'><xsl:try select='$q'><xsl:catch select=\"'caught'\"/></xsl:try></xsl:function><xsl:template match='/'><xsl:value-of select='f:g()'/></xsl:template>");
    assert_eq!(run_xsl(&xsl, Some("<r/>")), "FOAR0001");
    let xsl = sheet("<xsl:variable name='g'><xsl:try select='1 div 0'><xsl:catch select=\"'in'\"/></xsl:try></xsl:variable><xsl:template match='/'><xsl:value-of select='$g'/></xsl:template>");
    assert_eq!(run_xsl(&xsl, Some("<r/>")), "in");
}

#[test]
fn error_codes_in_no_namespace() {
    // An error code in no namespace is not one in the standard error namespace (try-032, try-037).
    assert_eq!(run("<xsl:try select=\"error(QName('', 'too-late'))\"><xsl:catch errors='too-late' select=\"'Caught'\"/><xsl:catch errors='*' select=\"'Fail'\"/></xsl:try>"), "Caught");
    assert_eq!(run("<xsl:try select=\"error(QName('', 'e'))\"><xsl:catch errors='err:e' select=\"'wrong'\"/><xsl:catch select=\"namespace-uri-from-QName($err:code) = '' and local-name-from-QName($err:code) = 'e'\"/></xsl:try>"), "true");
    assert_eq!(run("<xsl:variable as='xs:QName' name='my-err' select=\"xs:QName('my-err-local')\"/><xsl:try select='error($my-err)'><xsl:catch><xsl:value-of select=\"'test:', 'Bang!'[$err:code eq $my-err]\"/></xsl:catch></xsl:try>"), "test: Bang!");
    assert_eq!(run("<xsl:sequence select=\"error(QName('', 'e'))\"/>"), "Q{}e");
    // An unprefixed error-code of xsl:message is an EQName in no namespace.
    assert_eq!(run("<xsl:try><xsl:message terminate='yes' error-code='abc'/><xsl:catch errors='abc' select=\"'c'\"/></xsl:try>"), "c");
    assert_eq!(run("<xsl:message terminate='yes' error-code='abc'/>"), "Q{}abc");
    // The standard namespace, named, is the standard namespace.
    assert_eq!(run("<xsl:try select=\"error(QName('http://www.w3.org/2005/xqt-errors', 'FOAR0001'))\"><xsl:catch errors='err:FOAR0001' select=\"'std'\"/></xsl:try>"), "std");
}
