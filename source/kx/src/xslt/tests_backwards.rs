//! XSLT 1.0 behavior (XSLT 3.0 section 3.9): what an element whose effective version is below 2.0 does differently.

use super::test_helpers::{XSL, run_xsl, serialize_xsl};

const SOURCE: &str = "<doc><a>1</a><a>2</a><a>x</a></doc>";

/// A stylesheet of the version whose rule for the document node holds body in an out element, after decls.
fn sheet(version: &str, decls: &str, body: &str) -> String {
    format!(
        "<xsl:stylesheet version='{version}' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' xmlns:my='urn:my' exclude-result-prefixes='#all'>{decls}<xsl:template match='/'><out>{body}</out></xsl:template></xsl:stylesheet>"
    )
}

/// The out element's content (or the error's code) for body in a stylesheet of the version.
fn run(version: &str, decls: &str, body: &str) -> String {
    let out = run_xsl(&sheet(version, decls, body), Some(SOURCE));
    if out == "<out/>" {
        return String::new();
    }
    out.strip_prefix("<out>").and_then(|o| o.strip_suffix("</out>")).map_or(out.clone(), str::to_owned)
}

/// body in a stylesheet of version 1.0, and in one of 3.0.
fn both(decls: &str, body: &str) -> (String, String) {
    (run("1.0", decls, body), run("3.0", decls, body))
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_owned(), b.to_owned())
}

#[test]
fn expressions_in_attributes_are_in_compatibility_mode() {
    // Section 3.9.1: an expression in an attribute of an element with XSLT 1.0 behavior is evaluated with XPath 1.0
    // compatibility mode.
    assert_eq!(both("", "<xsl:value-of select=\"'3' + 1\"/>"), pair("4", "XPTY0004"));
    assert_eq!(both("", "<xsl:value-of select='string-length(doc/a)'/>"), pair("1", "XPTY0004"));
    assert_eq!(both("", "<xsl:if test=\"doc/a[3] &gt; 0\">y</xsl:if>"), pair("", "FORG0001"));
    assert_eq!(both("", "<xsl:variable name='v' select=\"'a' = true()\"/><xsl:value-of select='$v'/>"), pair("true", "XPTY0004"));
    // Section 27.4: the namespace axis is there.
    assert_eq!(run("1.0", "", "<xsl:value-of select='count(doc/namespace::*)'/>"), "1");
}

#[test]
fn a_text_value_template_is_never_in_compatibility_mode() {
    // Section 3.9.1: the construct was not in XSLT 1.0. An attribute value template beside it is in the mode.
    assert_eq!(run("1.0", "", "<e xsl:expand-text='yes' a=\"{'3' + 1}\"/>"), "<e a=\"4\"/>");
    assert_eq!(run("1.0", "", "<e xsl:expand-text='yes'>{'3' + 1}</e>"), "XPTY0004");
    assert_eq!(run("1.0", "", "<e xsl:expand-text='yes'>{doc/a}</e>"), "<e>1 2 x</e>");
    assert_eq!(run("1.0", "", "<xsl:text expand-text='yes'>{doc/a}</xsl:text>"), "1 2 x");
}

#[test]
fn an_attribute_value_template_takes_the_first_item() {
    // Section 5.6.1: after atomizing, the items after the first are discarded; nothing for an empty sequence.
    assert_eq!(both("", "<e a='{doc/a}'/>"), pair("<e a=\"1\"/>", "<e a=\"1 2 x\"/>"));
    assert_eq!(both("", "<e a='[{doc/none}]{(7, 8)}'/>"), pair("<e a=\"[]7\"/>", "<e a=\"[]7 8\"/>"));
    assert_eq!(both("", "<xsl:element name='{(\"p\", \"q\")}'/>"), pair("<p/>", "XTDE0820"));
    // The first item of the atomized value: a node of a list type would give several, an empty array none.
    assert_eq!(run("1.0", "", "<e a='{([], 5, 6)}'/>"), "<e a=\"5\"/>");
}

#[test]
fn value_of_takes_the_first_item() {
    // Section 11.4.3: with select and no separator, the items of the atomized value after the first are ignored.
    assert_eq!(both("", "<xsl:value-of select='doc/a'/>"), pair("1", "1 2 x"));
    assert_eq!(both("", "<xsl:value-of select='doc/none'/>"), pair("", ""));
    assert_eq!(both("", "<xsl:value-of select='doc/a' separator='-'/>"), pair("1-2-x", "1-2-x"));
    assert_eq!(both("", "<xsl:value-of><xsl:sequence select='doc/a'/></xsl:value-of>"), pair("12x", "12x"));
    // Other simple content is as ever.
    assert_eq!(both("", "<e><xsl:attribute name='a' select='doc/a'/></e>"), pair("<e a=\"1 2 x\"/>", "<e a=\"1 2 x\"/>"));
    assert_eq!(both("", "<xsl:comment select='doc/a'/>"), pair("<!--1 2 x-->", "<!--1 2 x-->"));
}

#[test]
fn number_takes_the_first_value() {
    // Section 12.2: the values after the first are discarded; none is NaN, and a value that is no integer is
    // written NaN where the number would be.
    assert_eq!(both("", "<xsl:number value='(3, 4)'/>"), pair("3", "3.4"));
    assert_eq!(both("", "<xsl:number value='()'/>"), pair("NaN", ""));
    assert_eq!(both("", "<xsl:number value=\"'x'\"/>"), pair("NaN", "XTDE0980"));
    assert_eq!(both("", "<xsl:number value=\"'x'\" format='(i)'/>"), pair("(NaN)", "XTDE0980"));
    assert_eq!(both("", "<xsl:number value=\"'7'\" format='(i)'/>"), pair("(vii)", "(vii)"));
    assert_eq!(both("", "<xsl:number value='2.5'/>"), pair("3", "3"));
    assert_eq!(both("", "<xsl:number value='1e0 div 0'/>"), pair("NaN", "XTDE0980"));
    // Below zero is the error still.
    assert_eq!(both("", "<xsl:number value='-1'/>"), pair("XTDE0980", "XTDE0980"));
}

#[test]
fn a_sort_key_takes_the_first_item() {
    // Section 13.1.2: a sort key value of more than one item is its first item, not XTTE1020.
    let source = "<doc><p><k>b</k><k>z</k></p><p><k>a</k><k>y</k></p></doc>";
    let body = "<xsl:for-each select='doc/p'><xsl:sort select='k'/><xsl:value-of select='k[1]'/></xsl:for-each>";
    assert_eq!(run_xsl(&sheet("1.0", "", body), Some(source)), "<out>ab</out>");
    assert_eq!(run_xsl(&sheet("3.0", "", body), Some(source)), "XTTE1020");
    // The xsl:sort element's own version decides.
    let own = "<xsl:for-each select='doc/p'><xsl:sort select='k' version='1.0'/><xsl:value-of select='k[1]'/></xsl:for-each>";
    assert_eq!(run_xsl(&sheet("3.0", "", own), Some(source)), "<out>ab</out>");
}

#[test]
fn a_key_in_compatibility_mode_compares_strings() {
    // Section 20.2.2: when one of the key's declarations has backwards compatible behavior and composite is no, the
    // key values and the values asked for are cast to strings.
    let key = "<xsl:key name='k' match='a[. castable as xs:integer]' use='xs:integer(.)'/>";
    assert_eq!(both(key, "<xsl:value-of select=\"count(key('k', '1'))\"/>"), pair("1", "0"));
    assert_eq!(both(key, "<xsl:value-of select=\"count(key('k', 1.0))\"/>"), pair("1", "1"));
    assert_eq!(both(key, "<xsl:value-of select=\"count(key('k', 2e0))\"/>"), pair("1", "1"));
    // One declaration of the name is enough, and the expression that calls key() need not be in the mode.
    let two = "<xsl:key name='k' match='a[. castable as xs:integer]' use='xs:integer(.)'/><xsl:key name='k' match='b' use='.' version='1.0'/>";
    assert_eq!(run("3.0", two, "<xsl:value-of select=\"count(key('k', '1'))\"/>"), "1");
    // A composite key is not in the mode.
    let composite = "<xsl:key name='k' match='a[. castable as xs:integer]' use='xs:integer(.)' composite='yes'/>";
    assert_eq!(run("1.0", composite, "<xsl:value-of select=\"count(key('k', '1'))\"/>"), "0");
}

#[test]
fn an_unknown_function_fails_only_when_called() {
    // Sections 3.9.1, 24.1.2: a call of a function that is not there (outside the fn namespace) is XTDE1425 when it
    // is evaluated; function-available says false of it (section 24.1.1).
    let guarded = "<xsl:choose><xsl:when test=\"function-available('my:f')\"><xsl:value-of select='my:f()'/></xsl:when><xsl:otherwise>none</xsl:otherwise></xsl:choose>";
    assert_eq!(both("", guarded), pair("none", "XPST0017"));
    assert_eq!(both("", "<xsl:value-of select='my:f(1)'/>"), pair("XTDE1425", "XPST0017"));
    assert_eq!(both("", "<xsl:value-of select='1 =&gt; my:f()'/>"), pair("XTDE1425", "XPST0017"));
    assert_eq!(both("", "<xsl:value-of select='nosuch()'/>"), pair("XPST0017", "XPST0017"));
    // A stylesheet function called with a number of arguments it does not take is such a function.
    let f = "<xsl:function name='f:one'><xsl:param name='x'/><xsl:sequence select='$x'/></xsl:function>";
    assert_eq!(both(f, "<xsl:if test='false()'><xsl:value-of select='f:one(1, 2)'/></xsl:if>ok"), pair("ok", "XPST0017"));
    // A prefix that is not declared is the static error still.
    assert_eq!(run("1.0", "", "<xsl:if test='false()'><xsl:value-of select='nope:f()'/></xsl:if>"), "XPST0081");
}

#[test]
fn call_template_may_pass_a_parameter_the_template_lacks() {
    // Section 10.1.2: XTSE0680 is no error for an xsl:call-template with XSLT 1.0 behavior; the parameter is not used.
    let t = "<xsl:template name='t'><xsl:param name='p' select='0'/>p=<xsl:value-of select='$p'/></xsl:template>";
    let call = "<xsl:call-template name='t'><xsl:with-param name='x' select='1'/><xsl:with-param name='p' select='2'/></xsl:call-template>";
    assert_eq!(both(t, call), pair("p=2", "XTSE0680"));
    // A required parameter that is not passed is XTSE0690 in both.
    let required = "<xsl:template name='t'><xsl:param name='p' required='yes'/></xsl:template>";
    assert_eq!(both(required, "<xsl:call-template name='t'/>"), pair("XTSE0690", "XTSE0690"));
}

#[test]
fn values_are_converted_to_declared_types_without_the_mode() {
    // Sections 5.2, 10.3.2: the function conversion rules XSLT applies - to a variable's or parameter's as, to the
    // arguments of a stylesheet function - are those without XPath 1.0 compatibility mode.
    let f = "<xsl:function name='f:length' as='xs:integer'><xsl:param name='s' as='xs:string'/><xsl:sequence select='string-length($s)'/></xsl:function>";
    assert_eq!(both(f, "<xsl:value-of select='f:length(doc/a)'/>"), pair("XPTY0004", "XPTY0004"));
    assert_eq!(both(f, "<xsl:value-of select='f:length(doc/a[1])'/>"), pair("1", "1"));
    assert_eq!(both(f, "<xsl:value-of select='f:length(17)'/>"), pair("XPTY0004", "XPTY0004"));
    assert_eq!(both("", "<xsl:variable name='v' as='xs:string' select='doc/a'/><xsl:value-of select='$v'/>"), pair("XTTE0570", "XTTE0570"));
}

#[test]
fn a_pattern_is_in_compatibility_mode() {
    // Section 5.5.3: the pattern's predicates are evaluated in the mode. Without it the predicate is a type error,
    // and the pattern does not match.
    let rule = "<xsl:template match='a[string-length(../a) = 1]'>hit</xsl:template>";
    assert_eq!(both(rule, "<xsl:apply-templates select='doc/a[1]'/>"), pair("hit", "1"));
    // The xsl:template's version, not that of the instruction that applies it.
    let own = "<xsl:template match='a[string-length(../a) = 1]' version='1.0'>hit</xsl:template>";
    assert_eq!(run("3.0", own, "<xsl:apply-templates select='doc/a[1]'/>"), "hit");
}

#[test]
fn version_below_2_is_1_0_behavior() {
    // Section 3.9: 1.0 is XSLT 1.0 behavior; what another version below 3.0 does is implementation-defined - one
    // below 2.0 is taken as 1.0, as XSLT 2.0 had it (xslt30-test backwards-005).
    for version in ["1.0", "1", "1.00", "-29", "0.1", "1.5", "1.99"] {
        assert_eq!(run(version, "", "<xsl:value-of select='doc/a'/>"), "1", "version {version}");
    }
}

#[test]
fn version_2_0_is_3_0() {
    // Section 3.9.2: no differences are defined for XSLT 2.0 behavior.
    for version in ["2.0", "2", "2.5", "3.0"] {
        assert_eq!(run(version, "", "<xsl:value-of select='doc/a'/>"), "1 2 x", "version {version}");
    }
}

#[test]
fn a_3_0_element_inside_a_1_0_stylesheet() {
    // Section 3.9: the effective version is that of the innermost element with an [xsl:]version attribute.
    assert_eq!(run("1.0", "", "<xsl:value-of select='doc/a' version='3.0'/>"), "1 2 x");
    assert_eq!(run("1.0", "", "<e xsl:version='3.0' a='{doc/a}'><xsl:value-of select='doc/a'/></e>"), "<e a=\"1 2 x\">1 2 x</e>");
    assert_eq!(run("1.0", "", "<e xsl:version='3.0'><xsl:value-of select='doc/a' version='1.0'/></e>"), "<e>1</e>");
}

#[test]
fn a_1_0_element_inside_a_3_0_stylesheet() {
    assert_eq!(run("3.0", "", "<xsl:value-of select='doc/a' version='1.0'/>"), "1");
    assert_eq!(run("3.0", "", "<e xsl:version='1.0' a='{doc/a}'><xsl:value-of select=\"'3' + 1\"/></e>"), "<e a=\"1\">4</e>");
    // xsl:output's version is the output method's.
    assert_eq!(run("3.0", "<xsl:output version='1.0'/>", "<xsl:value-of select='doc/a'/>"), "1 2 x");
}

#[test]
fn the_default_output_method_of_a_1_0_stylesheet() {
    // Section 26.1: html in the XHTML namespace makes the default method xhtml - not for a result made implicitly
    // by a stylesheet whose version is 1.0, which is xml; one an xsl:result-document made is xhtml.
    let html = "<html xmlns='http://www.w3.org/1999/xhtml'><head><title>t</title></head><body><br/></body></html>";
    let sheet = |version: &str, body: &str| format!("<xsl:stylesheet version='{version}' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>");
    let xhtml = |out: String| out.contains("<meta");
    assert!(!xhtml(serialize_xsl(&sheet("1.0", html), None)));
    assert!(xhtml(serialize_xsl(&sheet("3.0", html), None)));
    assert!(xhtml(serialize_xsl(&sheet("1.0", &format!("<xsl:result-document>{html}</xsl:result-document>")), None)));
}

#[test]
fn the_parts_that_are_never_in_the_mode() {
    // Section 9.7: a static expression; section 10.4.1: the target expression of xsl:evaluate.
    assert_eq!(run("1.0", "", "<xsl:value-of select='1' use-when=\"'3' + 1 = 4\"/>"), "XPTY0004");
    assert_eq!(run("1.0", "", "<xsl:evaluate xpath=\"concat('''3''', ' + 1')\"/>"), "XPTY0004");
    // The xpath attribute is an attribute like another; its value becomes the string by the rules without the mode.
    assert_eq!(both("", "<xsl:evaluate xpath=\"concat(doc/a, ' + 1')\"/>"), pair("2", "XPTY0004"));
    assert_eq!(run("1.0", "", "<xsl:evaluate xpath=\"('1 + 1', 'never')\"/>"), "XPTY0004");
}

#[test]
fn the_processor_says_it_has_the_feature() {
    // Section 20.4.4; and no element is XTDE0160 (section 3.9: the error of a processor without the behavior).
    assert_eq!(run("3.0", "", "<xsl:value-of select=\"system-property('xsl:supports-backwards-compatibility')\"/>"), "yes");
    assert_eq!(run("1.0", "", "<x/>text"), "<x/>text");
    // A static error of a 1.0 stylesheet is reported as ever.
    assert_eq!(run("1.0", "", "<xsl:if/>"), "XTSE0010");
}

#[test]
fn exsl_node_set_gives_its_argument() {
    // EXSLT common: what a 1.0 stylesheet turns a result tree fragment into a node-set with.
    let decls = "<xsl:variable name='t'><a/><a/></xsl:variable>";
    let body = "<xsl:value-of xmlns:exsl='http://exslt.org/common' select=\"concat(count(exsl:node-set($t)/a), ' ', function-available('exsl:node-set'))\"/>";
    assert_eq!(both(decls, body), pair("2 true", "2 true"));
    assert_eq!(run("1.0", "", "<xsl:value-of xmlns:exsl='http://exslt.org/common' select=\"function-available('exsl:object-type')\"/>"), "false");
}
