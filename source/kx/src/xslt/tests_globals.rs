//! The tests of global variables and parameters, stylesheet functions, the output definition and the initial mode
//! and function (XSLT 3.0 sections 9.5, 10.3, 26, 2.3) - M3a Task 5. The expectations are the specification's rules.

use super::eval::Initial;
use super::test_helpers::{XSL, run_xsl, run_xsl_configured, serialize_xsl};
use crate::xdm::item::{Atomic, Item, QNameValue};

fn stylesheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' exclude-result-prefixes='#all'>{body}</xsl:stylesheet>")
}

fn named(body: &str) -> String {
    run_xsl(&stylesheet(body), None)
}

fn name(local: &str) -> QNameValue {
    QNameValue { prefix: String::new(), uri: String::new(), local: local.to_owned() }
}

fn f(local: &str) -> QNameValue {
    QNameValue { prefix: "f".into(), uri: "urn:f".into(), local: local.to_owned() }
}

fn integer(i: i64) -> Item {
    Item::Atomic(Atomic::integer(crate::core::integer::Integer::from(i)))
}

const MAIN: &str = "<xsl:template name='xsl:initial-template'>";

#[test]
fn global_variables() {
    // Used before they are declared; evaluated when first used, so an unused one's error is never raised.
    assert_eq!(named(&format!("{MAIN}<xsl:value-of select='$b'/></xsl:template><xsl:variable name='b' select='$a + 1'/><xsl:variable name='a' select='1'/><xsl:variable name='bad' select='1 div 0'/>")), "2");
    // Review Focus 4: a circular definition is XTDE0640.
    assert_eq!(named(&format!("{MAIN}<xsl:value-of select='$a'/></xsl:template><xsl:variable name='a' select='$b'/><xsl:variable name='b' select='$a'/>")), "XTDE0640");
    // A global variable is not in scope in its own declaration (XPST0008, xslt30-test variable-0118).
    assert_eq!(named(&format!("{MAIN}<xsl:value-of select='$g'/></xsl:template><xsl:variable name='g' select='function() {{ $g }}'/>")), "XPST0008");
    // Content without as is a temporary tree; a local variable shadows a global one; two of one name are XTSE0630.
    assert_eq!(named(&format!("{MAIN}<xsl:value-of select='$t/a'/></xsl:template><xsl:variable name='t'><a>1</a></xsl:variable>")), "1");
    assert_eq!(named(&format!("<xsl:variable name='v' select='1'/>{MAIN}<xsl:variable name='v' select='2'/><xsl:value-of select='$v'/></xsl:template>")), "2");
    assert_eq!(named(&format!("<xsl:variable name='v' select='1'/><xsl:variable name='v' select='2'/>{MAIN}</xsl:template>")), "XTSE0630");
    // The global context item is the context item of a global variable; globals are visible in patterns.
    let s = stylesheet("<xsl:variable name='v' select='string(/doc/b)'/><xsl:template match='/'><xsl:apply-templates select='//a'/></xsl:template><xsl:template match='a[. = $v]'>[<xsl:value-of select='.'/>]</xsl:template><xsl:template match='a'/>");
    assert_eq!(run_xsl(&s, Some("<doc><a>x</a><a>y</a><b>y</b></doc>")), "[y]");
    assert_eq!(named(&format!("<xsl:variable name='v' select='.'/>{MAIN}<xsl:value-of select='exists($v)'/></xsl:template>")), "XPDY0002");
}

#[test]
fn stylesheet_parameters() {
    let s = stylesheet(&format!("<xsl:param name='p' as='xs:integer' select='5'/><xsl:param name='q' required='yes'/>{MAIN}<xsl:value-of select='$p * 2, $q'/></xsl:template>"));
    let untyped = |v: &str| vec![Item::Atomic(Atomic::from_string(v, crate::xdm::types::Type::UntypedAtomic))];
    assert_eq!(run_xsl_configured(&s, None, |t| t.params = vec![(name("p"), untyped("21")), (name("q"), untyped("x"))]), "42 x");
    assert_eq!(run_xsl_configured(&s, None, |t| t.params = vec![(name("q"), untyped("x"))]), "10 x");
    assert_eq!(run_xsl_configured(&s, None, |t| t.params = vec![(name("p"), untyped("21"))]), "XTDE0050");
    // A cast that fails is the parameter's type error (XTTE0590: its supplied value cannot be converted).
    assert_eq!(run_xsl_configured(&s, None, |t| t.params = vec![(name("p"), untyped("z")), (name("q"), untyped("x"))]), "XTTE0590");
    // A required parameter needs a value when the stylesheet is primed, used or not (section 2.3.2).
    let unused = stylesheet(&format!("<xsl:param name='q' required='yes'/>{MAIN}ok</xsl:template>"));
    assert_eq!(run_xsl(&unused, None), "XTDE0050");
}

#[test]
fn stylesheet_functions() {
    let add = "<xsl:function name='f:add' as='xs:integer'><xsl:param name='a' as='xs:integer'/><xsl:param name='b' as='xs:integer'/><xsl:sequence select='$a + $b'/></xsl:function>";
    assert_eq!(named(&format!("{add}{MAIN}<xsl:value-of select='f:add(1, 2)'/></xsl:template>")), "3");
    assert_eq!(named(&format!("{MAIN}<xsl:value-of select='f:add(1, 2)'/></xsl:template>{add}")), "3");
    assert_eq!(named(&format!("{add}{MAIN}<xsl:value-of select=\"f:add#2(2, 3), function-lookup(xs:QName('f:add'), 2)(4, 5)\"/></xsl:template>")), "5 9");
    // Recursion, overloading by arity, the result converted to as (XTTE0780).
    let fact = "<xsl:function name='f:fact'><xsl:param name='n'/><xsl:sequence select='if ($n le 1) then 1 else $n * f:fact($n - 1)'/></xsl:function>";
    assert_eq!(named(&format!("{fact}{MAIN}<xsl:value-of select='f:fact(10)'/></xsl:template>")), "3628800");
    assert_eq!(named(&format!("<xsl:function name='f:g'><xsl:param name='a'/>1</xsl:function><xsl:function name='f:g'><xsl:param name='a'/><xsl:param name='b'/>2</xsl:function>{MAIN}<xsl:value-of select=\"f:g(0), f:g(0, 0)\"/></xsl:template>")), "12"); // two text nodes, merged (5.7.2)
    assert_eq!(named(&format!("<xsl:function name='f:h' as='xs:integer'><xsl:sequence select=\"'x'\"/></xsl:function>{MAIN}<xsl:value-of select='f:h()'/></xsl:template>")), "XTTE0780");
    // A function's name is in a namespace (XTSE0740); one name and arity once (XTSE0770); a parameter has no default (XTSE0760).
    assert_eq!(named(&format!("<xsl:function name='g'/>{MAIN}</xsl:template>")), "XTSE0740");
    assert_eq!(named(&format!("<xsl:function name='f:g'/><xsl:function name='f:g'/>{MAIN}</xsl:template>")), "XTSE0770");
    assert_eq!(named(&format!("<xsl:function name='f:g'><xsl:param name='a' select='1'/></xsl:function>{MAIN}</xsl:template>")), "XTSE0760");
    // The body sees the globals but no focus; nodes built in it are new.
    assert_eq!(named(&format!("<xsl:variable name='v' select='7'/><xsl:function name='f:k'><xsl:sequence select='$v'/></xsl:function>{MAIN}<xsl:value-of select='f:k()'/></xsl:template>")), "7");
    assert_eq!(named(&format!("<xsl:function name='f:k'><xsl:sequence select='.'/></xsl:function>{MAIN}<xsl:value-of select='f:k()'/></xsl:template>")), "XPDY0002");
    assert_eq!(named(&format!("<xsl:function name='f:e'><e>1</e></xsl:function>{MAIN}<xsl:copy-of select='f:e()'/><xsl:value-of select='count(f:e()/..)'/></xsl:template>")), "<e>1</e>0");
}

#[test]
fn recursion_in_functions_is_a_limit() {
    // Review Focus 2: a function calling itself without end stops with KXLM0004.
    let s = stylesheet(&format!("<xsl:function name='f:r'><xsl:param name='n'/><xsl:sequence select='f:r($n + 1)'/></xsl:function>{MAIN}<xsl:value-of select='f:r(0)'/></xsl:template>"));
    let result = crate::host::run_with_stack(64 * 1024 * 1024, move || run_xsl(&s, None)).unwrap();
    assert_eq!(result, "KXLM0004");
}

#[test]
fn output_definition() {
    let s = |output: &str, body: &str| serialize_xsl(&stylesheet(&format!("{output}{MAIN}{body}</xsl:template>")), None);
    assert_eq!(s("", "<out/>"), "<?xml version=\"1.0\" encoding=\"UTF-8\"?><out/>");
    assert_eq!(s("<xsl:output omit-xml-declaration='yes' indent='yes'/>", "<a><b/></a>"), "<a>\n  <b/>\n</a>");
    assert_eq!(s("", "<html><br/></html>"), "<!DOCTYPE html><html><br></html>");
    assert_eq!(s("<xsl:output method='text'/>", "<a>x</a>"), "x");
}

#[test]
fn initial_mode_and_function() {
    let s = stylesheet("<xsl:template match='/' mode='m'>[<xsl:apply-templates mode='#current'/>]</xsl:template><xsl:template match='/'>no</xsl:template><xsl:template match='.[. instance of xs:integer]' mode='m'>i<xsl:value-of select='.'/></xsl:template><xsl:function name='f:add' visibility='public'><xsl:param name='a' as='xs:integer'/><xsl:param name='b' as='xs:integer'/><xsl:sequence select='$a + $b'/></xsl:function>");
    let doc = Some("<doc>x</doc>");
    assert_eq!(run_xsl_configured(&s, doc, |t| t.initial = Initial::Mode { unnamed: false, name: Some(name("m")), select: None }), "[x]");
    assert_eq!(run_xsl_configured(&s, doc, |t| t.initial = Initial::Mode { unnamed: false, name: Some(name("m")), select: Some(vec![integer(1), integer(2)]) }), "i1i2");
    assert_eq!(run_xsl_configured(&s, doc, |t| t.initial = Initial::Mode { unnamed: false, name: Some(name("zz")), select: None }), "XTDE0045");
    assert_eq!(run_xsl_configured(&s, None, |t| t.initial = Initial::Function { name: f("add"), args: vec![vec![integer(1)], vec![integer(2)]] }), "3");
    assert_eq!(run_xsl_configured(&s, None, |t| t.initial = Initial::Function { name: f("nothing"), args: Vec::new() }), "XTDE0041");
    // Section 2.3.5: an argument is converted by the function conversion rules, as in a function call - their type
    // error (xslt30-test initial-function-102b).
    let s12 = vec![Item::Atomic(Atomic::string("s12".to_owned()))];
    assert_eq!(run_xsl_configured(&s, None, |t| t.initial = Initial::Function { name: f("add"), args: vec![s12.clone(), vec![integer(2)]] }), "XPTY0004");
    // Without a tree, the raw result: the integer itself.
    assert_eq!(
        run_xsl_configured(&s, None, |t| {
            t.initial = Initial::Function { name: f("add"), args: vec![vec![integer(1)], vec![integer(2)]] };
            t.build_tree = false;
        }),
        "integer 3"
    );
}

#[test]
fn attributes_are_checked() {
    let s = |body: &str| named(&format!("{MAIN}{body}</xsl:template>"));
    // XTSE0090 for an attribute an XSLT element does not have (section 3.5); other namespaces and the standard ones
    // are allowed; a version above 3.0 is forwards-compatible (section 3.10), where unknown attributes are ignored.
    assert_eq!(s("<xsl:value-of select='1' bogus='x'/>"), "XTSE0090");
    assert_eq!(s("<xsl:value-of select='1' f:x='y' expand-text='no'/>"), "1");
    assert_eq!(run_xsl(&format!("<xsl:stylesheet version='4.0' xmlns:xsl='{XSL}'>{MAIN}<xsl:value-of select='1' bogus='x'/></xsl:template></xsl:stylesheet>"), None), "1");
    assert_eq!(s("<out xsl:bogus='1'/>"), "XTSE0805");
    assert_eq!(s("<out xsl:expand-text='yes'>{1}</out>"), "<out>1</out>");
    assert_eq!(s("<xsl:value-of select='1' expand-text='maybe'/>"), "XTSE0020");
    // Under an outermost element that is not a stylesheet, the attributes are checked before that is reported.
    assert_eq!(run_xsl(&format!("<xsl:package version='3.0' xmlns:xsl='{XSL}'><xsl:param name='p' visibility='private'/></xsl:package>"), None), "XTSE0090");
    // A shadow attribute (M3b, tests_static) gives the attribute it shadows its value.
    assert_eq!(s("<xsl:value-of _select='1'/>"), "1");
}

#[test]
fn use_when_excludes_elements() {
    // Section 3.13.1: an element whose [xsl:]use-when is false is not there, with its content - and its errors.
    let s = |body: &str| named(&format!("{MAIN}{body}</xsl:template>"));
    assert_eq!(s("<xsl:value-of select='1' use-when='true()'/><xsl:value-of select='2' use-when='false()'/>"), "1");
    assert_eq!(s("<out><in xsl:use-when='false()'/><xsl:bogus use-when='1 = 2'/><xsl:value-of select='1(' use-when='false()'/></out>"), "<out/>");
    assert_eq!(named("<xsl:template name='xsl:initial-template' use-when='false()'>no</xsl:template><xsl:template name='xsl:initial-template'>yes</xsl:template>"), "yes");
    // The expression is evaluated statically: no focus (XPDY0002); its errors are reported.
    assert_eq!(s("<xsl:value-of select='1' use-when='.'/>"), "XPDY0002");
    assert_eq!(s("<xsl:value-of select='1' use-when='1 div 0'/>"), "FOAR0001");
}

#[test]
fn fixes_of_the_full_run() {
    let s = |body: &str| named(&format!("{MAIN}{body}</xsl:template>"));
    // The static base URI follows xml:base (section 5.4).
    assert_eq!(s("<xsl:value-of select='static-base-uri()' xml:base='http://example.com/x/'/>"), "http://example.com/x/");
    assert_eq!(s("<out xml:base='http://example.com/x/'><xsl:value-of select=\"resolve-uri('y')\" xml:base='z/'/></out>"), "<out xml:base=\"http://example.com/x/\">http://example.com/x/z/y</out>");
    // Comment, processing-instruction and namespace content: a space between the strings (section 5.7.2).
    assert_eq!(s("<xsl:comment>a<e>b</e>c</xsl:comment>"), "<!--a b c-->");
    assert_eq!(s("<xsl:comment><xsl:value-of select=\"'x'\"/><xsl:value-of select=\"'y'\"/></xsl:comment>"), "<!--xy-->");
    assert_eq!(s("<xsl:processing-instruction name='p'>a<e>b</e></xsl:processing-instruction>"), "<?p a b?>");
    // An element in no namespace has no prefix.
    assert_eq!(s("<doc xmlns:p='urn:p'><xsl:element name='p:e' namespace=''/></doc>"), "<doc xmlns:p=\"urn:p\"><e/></doc>");
    // apply-templates without select needs a node as the context item (XTTE0510).
    assert_eq!(s("<xsl:for-each select='1'><xsl:apply-templates/></xsl:for-each>"), "XTTE0510");
}

#[test]
fn deeply_nested_stylesheets_are_a_limit() {
    // Review Focus 2: elements nested past the limit stop with KXLM0004 when the stylesheet is read, not with the
    // stack; within it they run.
    let nested = |n: usize| stylesheet(&format!("{MAIN}{}{}</xsl:template>", "<a>".repeat(n), "</a>".repeat(n)));
    let (deep, within) = (nested(100_000), nested(500));
    let results = crate::host::run_with_stack(16 * 1024 * 1024, move || (run_xsl(&deep, None), run_xsl(&within, None).len())).unwrap();
    assert_eq!(results, ("KXLM0004".to_owned(), 499 * "<a></a>".len() + "<a/>".len()));
}

#[test]
fn system_properties() {
    // Section 20.4.4: the properties in the XSLT namespace; others are "".
    let s = |expr: &str| named(&format!("{MAIN}<xsl:value-of select=\"{expr}\"/></xsl:template>"));
    assert_eq!(s("system-property('xsl:version'), system-property('Q{http://www.w3.org/1999/XSL/Transform}xpath-version')"), "3.0 3.1");
    assert_eq!(s("system-property('xsl:is-schema-aware'), system-property('xsl:supports-higher-order-functions')"), "no yes");
    assert_eq!(s("string-length(system-property('xsl:nothing')), string-length(system-property('nothing'))"), "0 0");
    assert_eq!(s("system-property('zz:version')"), "XTDE1390");
    assert_eq!(s("count(available-system-properties()) ge 13, available-system-properties() = QName('http://www.w3.org/1999/XSL/Transform', 'version')"), "true true");
    // And so in use-when.
    assert_eq!(named(&format!("{MAIN}<xsl:value-of select='1' use-when=\"system-property('xsl:version') = '3.0'\"/></xsl:template>")), "1");
}

#[test]
fn result_tree_construction() {
    // Section 2.3.6.1: the raw result is made a tree as the unnamed output definition's build-tree says (yes by
    // default, no for the json and adaptive methods; XTSE0020 for another value), by sequence normalization with its
    // item-separator.
    let s = |output: &str, body: &str| serialize_xsl(&stylesheet(&format!("{output}{MAIN}{body}</xsl:template>")), None);
    assert_eq!(s("<xsl:output method='text' item-separator='~'/>", "<xsl:sequence select='1 to 3'/>"), "1~2~3");
    assert_eq!(s("<xsl:output method='text'/>", "<xsl:sequence select='1 to 3'/>"), "1 2 3");
    assert_eq!(s("<xsl:output method='json'/>", "<xsl:sequence select=\"map{'a': 1}\"/>"), "{\"a\":1}");
    assert_eq!(s("<xsl:output method='json' build-tree='yes'/>", "<xsl:sequence select=\"map{'a': 1}\"/>"), "SENR0001");
    assert_eq!(s("<xsl:output build-tree='maybe'/>", "<out/>"), "XTSE0020");
}

#[test]
fn byte_order_mark() {
    // Serialization 3.1 section 3: byte-order-mark="yes" puts a byte order mark before the octets; the principal
    // result's serialization starts with U+FEFF, which a Unicode encoding writes as one. Another encoding has none.
    let s = |output: &str| serialize_xsl(&stylesheet(&format!("{output}{MAIN}<out/></xsl:template>")), None);
    assert_eq!(s("<xsl:output byte-order-mark='yes' omit-xml-declaration='yes'/>"), "\u{feff}<out/>");
    assert_eq!(s("<xsl:output byte-order-mark='yes' method='text' encoding='utf-16'/>"), "\u{feff}");
    assert_eq!(s("<xsl:output byte-order-mark='yes' omit-xml-declaration='yes' encoding='iso-8859-1'/>"), "<out/>");
    assert_eq!(s("<xsl:output omit-xml-declaration='yes'/>"), "<out/>");
}

#[test]
fn default_output_method() {
    // Section 26.1: without a method, html in the XHTML namespace as the first element gives xhtml (xml when the
    // principal module's version is 1.0), html in no namespace gives html, and text other than whitespace before
    // the first element gives xml.
    let x = |version: &str, body: &str| {
        // The template of version 3.0: a stylesheet of version 1.0 is not run (no backwards compatible behavior).
        serialize_xsl(&format!("<xsl:stylesheet version='{version}' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template' version='3.0'>{body}</xsl:template></xsl:stylesheet>"), None)
    };
    let xhtml = "<html xmlns='http://www.w3.org/1999/xhtml'><head/></html>";
    assert!(x("3.0", xhtml).contains("http-equiv"), "{}", x("3.0", xhtml));
    assert!(x("2.0", xhtml).contains("http-equiv"));
    assert!(!x("1.0", xhtml).contains("http-equiv"));
    assert_eq!(x("3.0", "<HTML><br/></HTML>"), "<!DOCTYPE html><HTML><br></HTML>");
    // The document type declaration goes immediately before the first element (Serialization 3.1 section 7.4.6).
    assert_eq!(x("3.0", "<xsl:text> </xsl:text><html><br/></html>"), " <!DOCTYPE html><html><br></html>");
    assert_eq!(x("3.0", "<xsl:text>x</xsl:text><html><br/></html>"), "<?xml version=\"1.0\" encoding=\"UTF-8\"?>x<html><br/></html>");
}

#[test]
fn output_attributes_left_absent() {
    // Section 26: doctype-system and doctype-public of zero length leave the parameter absent, also over an imported
    // module's value; without html-version, the html method takes its HTML version from version (SESU0013 for one
    // the serializer does not have).
    let s = |output: &str, body: &str| serialize_xsl(&stylesheet(&format!("{output}{MAIN}{body}</xsl:template>")), None);
    assert_eq!(s("<xsl:output omit-xml-declaration='yes' doctype-system='' doctype-public=''/>", "<a/>"), "<a/>");
    assert_eq!(s("<xsl:output omit-xml-declaration='yes' doctype-system='d.dtd'/>", "<a/>"), "<!DOCTYPE a SYSTEM \"d.dtd\"><a/>");
    assert_eq!(s("<xsl:output method='html' version='0.0'/>", "<a/>"), "SESU0013");
    assert_eq!(s("<xsl:output method='html' version='4.01'/>", "<html><br/></html>"), "<html><br></html>");
    assert_eq!(s("<xsl:output method='html' version='4.01' html-version='5'/>", "<html><br/></html>"), "<!DOCTYPE html><html><br></html>");
    assert_eq!(s("<xsl:output method='html'/>", "<html><br/></html>"), "<!DOCTYPE html><html><br></html>");
}

#[test]
fn names_that_begin_with_a_colon() {
    // ':local' is no lexical QName (its prefix is no NCName), not an unprefixed name.
    let s = |expr: &str| named(&format!("{MAIN}<xsl:value-of select=\"{expr}\"/></xsl:template>"));
    assert_eq!(s("system-property(':version')"), "XTDE1390");
    assert_eq!(s("function-available(':true')"), "XTDE1400");
    assert_eq!(named(&format!("{MAIN}x</xsl:template><xsl:template name=':t'/>")), "XTSE0020");
    assert_eq!(named(&format!("<xsl:output cdata-section-elements=':a'/>{MAIN}x</xsl:template>")), "XTSE0020");
}

#[test]
fn current_by_a_dynamic_call() {
    // Section 20.4.1: current called by a dynamic function call is evaluated as if the context item were absent.
    assert_eq!(named(&format!("<xsl:variable name='f' select='current#0'/>{MAIN}<xsl:for-each select='1 to 2'><xsl:sequence select='$f()'/></xsl:for-each></xsl:template>")), "XTDE1360");
    assert_eq!(named(&format!("{MAIN}<xsl:for-each select='1'><xsl:sequence select='current#0()'/></xsl:for-each></xsl:template>")), "XTDE1360");
    assert_eq!(named(&format!("{MAIN}<xsl:for-each select='1'><xsl:sequence select=\"function-lookup(QName('http://www.w3.org/2005/xpath-functions', 'current'), 0)()\"/></xsl:for-each></xsl:template>")), "XTDE1360");
    assert_eq!(named(&format!("{MAIN}<xsl:for-each select='1 to 2'><xsl:sequence select='current()'/></xsl:for-each></xsl:template>")), "1 2");
}

#[test]
fn required_parameters_when_primed() {
    // Section 2.3.2 (XTDE0050): a stylesheet parameter that is required, explicitly or implicitly, and has no value
    // supplied is an error when the stylesheet is primed, whether it is used or not.
    assert_eq!(named(&format!("<xsl:param name='p' required='yes'/>{MAIN}x</xsl:template>")), "XTDE0050");
    assert_eq!(named(&format!("<xsl:param name='p' as='xs:integer'/>{MAIN}x</xsl:template>")), "XTDE0050");
    assert_eq!(named(&format!("<xsl:param name='p' as='xs:integer?'/>{MAIN}x</xsl:template>")), "x");
    assert_eq!(named(&format!("<xsl:param name='p' required='no'/>{MAIN}x</xsl:template>")), "x");
}

#[test]
fn conversion_failures_are_type_errors() {
    // Sections 9.4, 9.9, 10.3, 6.?: a value that cannot be converted to the required type - a cast of an
    // xs:untypedAtomic that fails included - is the declaration's type error (xslt30-test variable-0115, as-1602).
    assert_eq!(named(&format!("{MAIN}<xsl:variable name='v' as='xs:integer'><a/></xsl:variable><xsl:value-of select='$v'/></xsl:template>")), "XTTE0570");
    assert_eq!(named(&format!("{MAIN}<xsl:call-template name='t'/></xsl:template><xsl:template name='t' as='xs:double'>hello</xsl:template>")), "XTTE0505");
    assert_eq!(named(&format!("{MAIN}<xsl:value-of select='f:g()'/></xsl:template><xsl:function name='f:g' as='xs:double'>hello</xsl:function>")), "XTTE0780");
    assert_eq!(named(&format!("{MAIN}<xsl:variable name='v' as='xs:integer'>12</xsl:variable><xsl:value-of select='$v'/></xsl:template>")), "12");
}

#[test]
fn empty_expressions_in_value_templates() {
    // Section 5.6.1: an expression in curly brackets may be empty or only comments - its value is then the empty
    // sequence (xslt30-test avt-2102, cvt-033).
    assert_eq!(named(&format!("{MAIN}<out a='x{{}}y{{}}z' b='{{ }}' c='x{{(:c:)}}y{{ (:c(:d:):) }}z' e='{{ (:}}}}:) }}'/></xsl:template>")), "<out a=\"xyz\" b=\"\" c=\"xyz\" e=\"\"/>");
    assert_eq!(named("<xsl:template name='xsl:initial-template' expand-text='yes'><out><a>{}</a><d>x{ (: c :) }y{}z</d></out></xsl:template>"), "<out><a/><d>xyz</d></out>");
    assert_eq!(named(&format!("{MAIN}<out a='{{(:c}}'/></xsl:template>")), "XTSE0350");
}

#[test]
fn deterministic_functions() {
    // Section 10.3.4: new-each-time="no" - a call with the same arguments returns the same nodes (xslt30-test
    // function-1025); "yes" makes them anew, and so does this processor for "maybe" (elidable: either is right).
    let t = |net: &str| named(&format!("<xsl:function name='f:e' as='element()' new-each-time='{net}'><xsl:param name='n'/><e><xsl:value-of select='$n'/></e></xsl:function>{MAIN}<xsl:variable name='es' select='(1, 2, 1, 2, 3, 1.0) ! f:e(.)'/><xsl:value-of select='count($es | ())'/></xsl:template>"));
    assert_eq!(t("no"), "4");
    assert_eq!(t("yes"), "6");
    assert_eq!(t("maybe"), "6");
    // Nodes by identity: two equal elements are two arguments.
    assert_eq!(named(&format!("<xsl:function name='f:e' new-each-time='no'><xsl:param name='n'/><e/></xsl:function>{MAIN}<xsl:variable name='a'><a/></xsl:variable><xsl:variable name='b'><a/></xsl:variable><xsl:value-of select='count((f:e($a), f:e($b), f:e($a)) | ())'/></xsl:template>")), "2");
    // QNames by their namespace too: one prefix bound to two URIs is two arguments.
    assert_eq!(named(&format!("<xsl:function name='f:e' new-each-time='no'><xsl:param name='n'/><e/></xsl:function>{MAIN}<xsl:value-of select=\"count((f:e(QName('urn:a', 'p:x')), f:e(QName('urn:b', 'p:x'))) | ())\"/></xsl:template>")), "2");
    // An argument with a function item is not kept.
    assert_eq!(named(&format!("<xsl:function name='f:e' new-each-time='no'><xsl:param name='n'/><e/></xsl:function>{MAIN}<xsl:value-of select='count((f:e(true#0), f:e(true#0)) | ())'/></xsl:template>")), "2");
}

#[test]
fn initial_template_and_mode_parameters() {
    // Sections 2.3.3, 2.3.4: the initial template, or the template rules of the initial mode, are called with the
    // parameters supplied - non-tunnel and tunnel (xslt30-test initial-template-002, initial-mode-004).
    let s = stylesheet("<xsl:template name='t'><xsl:param name='a'/><xsl:param name='f:b' tunnel='yes'/><xsl:value-of select='$a, $f:b'/><xsl:call-template name='u'/></xsl:template><xsl:template name='u'><xsl:param name='f:b' tunnel='yes'/>-<xsl:value-of select='$f:b'/></xsl:template><xsl:template match='.'><xsl:param name='a'/><xsl:value-of select='. + $a'/></xsl:template><xsl:template name='r'><xsl:param name='a' required='yes'/></xsl:template>");
    let supplied = |t: &mut super::eval::Transformer| {
        t.initial_params = vec![(name("a"), vec![integer(1)])];
        t.initial_tunnel_params = vec![(f("b"), vec![integer(2)])];
    };
    assert_eq!(run_xsl_configured(&s, None, |t| { t.initial = Initial::Template(name("t")); supplied(t) }), "1 2-2");
    assert_eq!(run_xsl_configured(&s, None, |t| { t.initial = Initial::Mode { unnamed: false, name: None, select: Some(vec![integer(5)]) }; supplied(t) }), "6");
    assert_eq!(run_xsl_configured(&s, None, |t| t.initial = Initial::Template(name("r"))), "XTDE0700");
}

#[test]
fn variables_not_referenced_are_not_evaluated() {
    // Section 9.11 (implementation-dependent there): a local variable no expression refers to is not evaluated - its value
    // would only raise an error (xslt30-test param-0301: a function's unused variable that refers to the global
    // variable the function is computing).
    assert_eq!(named(&format!("<xsl:variable name='x' select='f:f(1)'/><xsl:function name='f:f'><xsl:param name='a'/><xsl:variable name='b' select='$x'/><xsl:sequence select='$a + 2'/></xsl:function>{MAIN}<xsl:value-of select='$x'/></xsl:template>")), "3");
    assert_eq!(named(&format!("{MAIN}<xsl:variable name='e' select='error()'/>ok</xsl:template>")), "ok");
    assert_eq!(named(&format!("{MAIN}<xsl:variable name='e' select='error()'/><xsl:value-of select='$e'/></xsl:template>")), "FOER0000");
    // Referred to from a nested sequence constructor, or by another variable that is: evaluated.
    assert_eq!(named(&format!("{MAIN}<xsl:variable name='a' select='1'/><xsl:variable name='b' select='$a + 1'/><xsl:if test='true()'><xsl:value-of select='$b'/></xsl:if></xsl:template>")), "2");
    // A shadowed variable that is not referenced; the one that shadows it is.
    assert_eq!(named(&format!("{MAIN}<xsl:variable name='a' select='error()'/><xsl:for-each select='1'><xsl:variable name='a' select='5'/><xsl:value-of select='$a'/></xsl:for-each></xsl:template>")), "5");
}
