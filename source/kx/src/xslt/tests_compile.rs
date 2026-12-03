//! The tests of reading a stylesheet and running the simplest transformations (XSLT 3.0 sections 3, 4.3, 5.6, 11.4)
//! - M3a Task 1. The expectations are the specification's rules and examples.

use super::test_helpers::{XSL, run_xsl};

fn stylesheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>{body}</xsl:stylesheet>")
}

fn initial(body: &str) -> String {
    stylesheet(&format!("<xsl:template name='xsl:initial-template'>{body}</xsl:template>"))
}

#[test]
fn reads_the_stylesheet_element() {
    assert_eq!(run_xsl(&initial("<xsl:value-of select='1+1'/>"), None), "2");
    let transform = format!("<xsl:transform version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'>t</xsl:template></xsl:transform>");
    assert_eq!(run_xsl(&transform, None), "t");
    // A required attribute missing, an XSLT element unknown here, a top-level element in no namespace.
    assert_eq!(run_xsl(&format!("<xsl:stylesheet xmlns:xsl='{XSL}'/>"), None), "XTSE0010");
    assert_eq!(run_xsl(&format!("<xsl:stylesheets version='3.0' xmlns:xsl='{XSL}'/>"), None), "XTSE0010");
    assert_eq!(run_xsl(&stylesheet("<xsl:frobnicate/>"), None), "XTSE0010");
    assert_eq!(run_xsl(&stylesheet("<data/>"), None), "XTSE0130");
    // A user-defined data element (in a namespace) is set aside.
    let data = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:u='urn:u'><u:data>x</u:data><xsl:template name='xsl:initial-template'>ok</xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&data, None), "ok");
}

#[test]
fn simplified_stylesheets() {
    let simplified = format!("<out xsl:version='3.0' xmlns:xsl='{XSL}'><xsl:value-of select='count(//a)'/></out>");
    assert_eq!(run_xsl(&simplified, Some("<r><a/><a/></r>")), "<out>2</out>");
}

#[test]
fn whitespace_in_the_stylesheet() {
    // Whitespace text nodes are stripped, except in xsl:text and under xml:space="preserve" (section 4.3).
    assert_eq!(run_xsl(&initial("<out>\n  <a/>\n</out>"), None), "<out><a/></out>");
    assert_eq!(run_xsl(&initial("<out><xsl:text> </xsl:text></out>"), None), "<out> </out>");
    assert_eq!(run_xsl(&initial("<out xml:space='preserve'> <a/> </out>"), None), "<out xml:space=\"preserve\"> <a/> </out>");
    assert_eq!(run_xsl(&initial("<out> x </out>"), None), "<out> x </out>");
}

#[test]
fn value_of_and_literal_result_elements() {
    assert_eq!(run_xsl(&initial("<out><xsl:value-of select=\"'a', 'b'\" separator='-'/></out>"), None), "<out>a-b</out>");
    assert_eq!(run_xsl(&initial("<out><xsl:value-of select='1 to 3'/></out>"), None), "<out>1 2 3</out>");
    assert_eq!(run_xsl(&initial("<out><xsl:value-of>a<xsl:value-of select='1'/>b</xsl:value-of></out>"), None), "<out>a1b</out>");
    assert_eq!(run_xsl(&initial("<out a='{1+1}' b='{{x}}' c='p{\"q\"}r'/>"), None), "<out a=\"2\" b=\"{x}\" c=\"pqr\"/>");
    assert_eq!(run_xsl(&initial("<out a='{map{1:2}(1)}'/>"), None), "<out a=\"2\"/>");
    assert_eq!(run_xsl(&initial("<out a='{'/>"), None), "XTSE0350");
    assert_eq!(run_xsl(&initial("<out a='}'/>"), None), "XTSE0370");
    assert_eq!(run_xsl(&initial("<p:out xmlns:p='urn:p'/>"), None), "<p:out xmlns:p=\"urn:p\"/>");
    assert_eq!(run_xsl(&initial("<xsl:sequence select='1 to 3'/>"), None), "1 2 3");
}

#[test]
fn errors_name_their_codes() {
    assert_eq!(run_xsl(&initial("<xsl:value-of select='1 +'/>"), None), "XPST0003");
    assert_eq!(run_xsl(&initial("<xsl:value-of select='$nothing'/>"), None), "XPST0008");
    assert_eq!(run_xsl(&initial("<xsl:value-of select='1 div 0'/>"), None), "FOAR0001");
    assert_eq!(run_xsl(&initial("<xsl:number/>"), None), "KXNI0001");
}

#[test]
fn a_package_is_still_to_come() {
    // Section 3.5: xsl:package as the outermost element is a package, not an error (KXNI0001 until packages come);
    // it is read as a stylesheet is, so its static errors are reported.
    let package = |content: &str| super::test_helpers::run_xsl(&format!("<xsl:package version='3.0' xmlns:xsl='{}'>{content}</xsl:package>", super::test_helpers::XSL), None);
    assert_eq!(package("<xsl:template name='xsl:initial-template'>x</xsl:template>"), "KXNI0001");
    assert_eq!(package("<xsl:param name='p' visibility='private'/>"), "XTSE0090");
    // Its static parameters are known to its shadow attributes, as a stylesheet's are (xslt30-test accumulator-001).
    assert_eq!(package("<xsl:param name='s' static='yes' select=\"'no'\"/><xsl:mode _streamable='{$s}'/>"), "KXNI0001");
    assert_eq!(package("<xsl:template name='xsl:initial-template'><xsl:value-of select='$nope'/></xsl:template>"), "XPST0008");
}
