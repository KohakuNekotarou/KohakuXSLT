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
fn comments_in_the_stylesheet_text() {
    // Section 4.3: comments and processing instructions are removed and the text around them merged before
    // whitespace text nodes are stripped; a text value template may span a comment.
    assert_eq!(run_xsl(&initial("<out xsl:expand-text='yes'> <!--c--> {1} <?p?> </out>"), None), "<out>  1  </out>");
    assert_eq!(run_xsl(&initial("<out xsl:expand-text='yes'>{1<!--c-->+1}</out>"), None), "<out>2</out>");
    assert_eq!(run_xsl(&initial("<out> <!--c--> </out>"), None), "<out/>");
    // A comment alone is no text, even where space is preserved.
    assert_eq!(run_xsl(&initial("<xsl:variable name='v' as='item()*' xml:space='preserve'><!--c--></xsl:variable><xsl:value-of select='count($v)'/>"), None), "0");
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
    assert_eq!(run_xsl(&initial("<xsl:number/>"), None), "XTTE0990");
}

#[test]
fn a_package_is_read_as_a_stylesheet_is() {
    // Section 3.5: xsl:package as the outermost element is a package, read as a stylesheet is, so its static errors
    // are reported. Its named templates are private unless they say otherwise.
    let package = |content: &str| super::test_helpers::run_xsl(&format!("<xsl:package version='3.0' xmlns:xsl='{}'>{content}</xsl:package>", super::test_helpers::XSL), None);
    assert_eq!(package("<xsl:template name='xsl:initial-template'>x</xsl:template>"), "XTDE0040");
    assert_eq!(package("<xsl:template name='xsl:initial-template' visibility='public'>x</xsl:template>"), "x");
    assert_eq!(package("<xsl:param name='p' visibility='private'/>"), "XTSE0090");
    // Its static parameters are known to its shadow attributes, as a stylesheet's are (xslt30-test accumulator-001).
    assert_eq!(package("<xsl:param name='s' static='yes' select=\"'no'\"/><xsl:mode _streamable='{$s}'/><xsl:template name='xsl:initial-template' visibility='public'>x</xsl:template>"), "x");
    assert_eq!(package("<xsl:template name='xsl:initial-template'><xsl:value-of select='$nope'/></xsl:template>"), "XPST0008");
}

#[test]
fn content_of_xslt_elements() {
    // Section D's content models: an element that must be empty takes only comments, processing instructions and
    // whitespace that is stripped (XTSE0260); one that holds only certain elements takes no others and no text
    // (XTSE0010).
    assert_eq!(run_xsl(&stylesheet("<xsl:strip-space elements='*'>*</xsl:strip-space>"), None), "XTSE0260");
    assert_eq!(run_xsl(&stylesheet("<xsl:strip-space elements='*' xml:space='preserve'> </xsl:strip-space>"), None), "XTSE0260");
    assert_eq!(run_xsl(&stylesheet("<xsl:strip-space elements='*'> <!--c--> </xsl:strip-space><xsl:template name='xsl:initial-template'>ok</xsl:template>"), None), "ok");
    assert_eq!(run_xsl(&initial("<xsl:copy-of select='1'><in/></xsl:copy-of>"), None), "XTSE0260");
    assert_eq!(run_xsl(&stylesheet("<xsl:include href='a.xsl'>text</xsl:include>"), None), "XTSE0260");
    assert_eq!(run_xsl(&stylesheet("<xsl:template match='a'><xsl:apply-imports><xsl:fallback/></xsl:apply-imports></xsl:template>"), None), "XTSE0010");
    assert_eq!(run_xsl(&initial("<xsl:call-template name='t'>x</xsl:call-template>"), None), "XTSE0010");
    assert_eq!(run_xsl(&initial("<xsl:apply-templates select='()'> <xsl:with-param name='p' select='1'/> </xsl:apply-templates>ok"), None), "ok");
}

#[test]
fn a_basic_processor_has_no_types_or_validation() {
    // Section 27.2 (XTSE1660): a processor that is not schema-aware rejects [xsl:]type, and [xsl:]validation and
    // default-validation other than strip, preserve or lax; those three change nothing here.
    let xs = |body: &str| run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>"), None);
    assert_eq!(xs("<xsl:element name='e' type='xs:untyped'/>"), "XTSE1660");
    assert_eq!(xs("<xsl:element name='e' validation='strict'/>"), "XTSE1660");
    assert_eq!(xs("<xsl:element name='e' validation='lax'/>"), "<e/>");
    assert_eq!(xs("<xsl:element name='e' validation='bogus'/>"), "XTSE0020");
    assert_eq!(xs("<out xsl:type='xs:untyped'/>"), "XTSE1660");
    assert_eq!(xs("<out xsl:validation='preserve'/>"), "<out xmlns:xs=\"http://www.w3.org/2001/XMLSchema\"/>");
    assert_eq!(run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' default-validation='strict'><xsl:template name='xsl:initial-template'>ok</xsl:template></xsl:stylesheet>"), None), "XTSE1660");
}

#[test]
fn names_in_reserved_namespaces() {
    // XTSE0080 (section 3.7.1): a named template, mode, attribute set, variable or parameter, or named output
    // definition in a reserved namespace; the template name xsl:initial-template is allowed.
    assert_eq!(run_xsl(&stylesheet("<xsl:template name='xsl:main'/>"), None), "XTSE0080");
    assert_eq!(run_xsl(&stylesheet("<xsl:variable name='xsl:v' select='1'/>"), None), "XTSE0080");
    assert_eq!(run_xsl(&initial("<xsl:variable name='fn:v' select='1' xmlns:fn='http://www.w3.org/2005/xpath-functions'/>"), None), "XTSE0080");
    assert_eq!(run_xsl(&stylesheet("<xsl:mode name='xsl:m'/>"), None), "XTSE0080");
    assert_eq!(run_xsl(&stylesheet("<xsl:attribute-set name='xsl:s'/>"), None), "XTSE0080");
    assert_eq!(run_xsl(&stylesheet("<xsl:output name='xsl:o'/>"), None), "XTSE0080");
}

#[test]
fn function_parameters_and_attributes() {
    // A function parameter is required and no tunnel parameter (section 9.2: XTSE0020 for another value);
    // override-extension-function and override are yes or no.
    let f = |attrs: &str, param: &str| {
        run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f'><xsl:function name='f:f' {attrs}><xsl:param name='p' {param}/><xsl:sequence select='$p'/></xsl:function><xsl:template name='xsl:initial-template'><xsl:value-of select='f:f(1)'/></xsl:template></xsl:stylesheet>"), None)
    };
    assert_eq!(f("", ""), "1");
    assert_eq!(f("override-extension-function='no'", "required='yes' tunnel='no'"), "1");
    assert_eq!(f("", "tunnel='yes'"), "XTSE0020");
    assert_eq!(f("", "required='no'"), "XTSE0020");
    assert_eq!(f("override-extension-function=' '", ""), "XTSE0020");
    assert_eq!(f("override='c'", ""), "XTSE0020");
    // Section 10.3.1: both present, they must have the same value (xslt30-test function-0117).
    assert_eq!(f("override-extension-function='1' override='no'", ""), "XTSE0020");
    assert_eq!(f("override-extension-function='yes' override='true'", ""), "1");
    // A comment is no default value (section 4.3).
    let commented = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f'><xsl:function name='f:f'><xsl:param name='p'> <!-- c --> </xsl:param><xsl:sequence select='$p'/></xsl:function><xsl:template name='xsl:initial-template'><xsl:value-of select='f:f(1)'/></xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&commented, None), "1");
    // new-each-time is yes, no or maybe (as booleans are written: true, 1 ...), cache a boolean (function-0118).
    assert_eq!(f("new-each-time='Yes'", ""), "XTSE0020");
    assert_eq!(f("new-each-time='maybe'", ""), "1");
    assert_eq!(f("new-each-time=' no '", ""), "1");
    assert_eq!(f("cache='often'", ""), "XTSE0020");
    assert_eq!(f("cache='false'", ""), "1");
}

#[test]
fn context_item_takes_an_item_type() {
    // Section 10.1.3: xsl:context-item's as is an ItemType - no occurrence indicator (xslt30-test context-item-901).
    let t = |as_type: &str| run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema'><xsl:template name='t'><xsl:context-item as=\"{as_type}\"/><xsl:sequence select='.'/></xsl:template><xsl:template name='xsl:initial-template'><xsl:for-each select='1 to 2'><xsl:call-template name='t'/></xsl:for-each></xsl:template></xsl:stylesheet>"), None);
    assert_eq!(t("xs:integer?"), "XTSE0020");
    assert_eq!(t("item()*"), "XTSE0020");
    assert_eq!(t("xs:integer"), "1 2");
    assert_eq!(t("function() as xs:integer?"), "XTTE0590");
}

#[test]
fn a_pattern_that_does_not_parse() {
    // XTSE0340, not XPST0003: a pattern is not an expression.
    assert_eq!(run_xsl(&stylesheet("<xsl:template match='processing-instruction(p:x)' xmlns:p='urn:p'/>"), None), "XTSE0340");
    assert_eq!(run_xsl(&stylesheet("<xsl:template match='a['/>"), None), "XTSE0340");
}

#[test]
fn not_schema_aware() {
    // Section 27.2: a processor that is not schema-aware rejects xsl:import-schema (XTSE1650), before what refers to
    // a schema's types (XTSE1660).
    let schema = "<xsl:import-schema namespace='urn:s'/>";
    assert_eq!(run_xsl(&stylesheet(&format!("{schema}<xsl:template name='xsl:initial-template'>x</xsl:template>")), None), "XTSE1650");
    assert_eq!(run_xsl(&stylesheet(&format!("{schema}<xsl:template name='xsl:initial-template'><xsl:copy select='1' type='Q{{urn:s}}t'/></xsl:template>")), None), "XTSE1650");
    assert_eq!(run_xsl(&stylesheet("<xsl:template name='xsl:initial-template'><xsl:copy select='1' type='xs:integer'/></xsl:template>"), None), "XTSE1660");
}

#[test]
fn grouping_and_merging_functions_in_a_pattern() {
    // Sections 19.2.1, 19.2.2, 15.5.1, 15.5.2: current-group, current-grouping-key, current-merge-group and
    // current-merge-key are static errors within a pattern.
    let t = |pattern: &str| run_xsl(&stylesheet(&format!("<xsl:template name='xsl:initial-template'>x</xsl:template><xsl:template match=\"{pattern}\"/>")), None);
    assert_eq!(t("x[. = current-group()]"), "XTSE1060");
    assert_eq!(t("x[current-grouping-key()]"), "XTSE1070");
    assert_eq!(t("x[. = current-merge-group('a')] | y"), "XTSE3470");
    assert_eq!(t("x[. = fn:current-merge-key()]"), "XTSE3500");
    assert_eq!(t("x[current-group#0]"), "XTSE1060");
    assert_eq!(t("x[current()]"), "x");
}
