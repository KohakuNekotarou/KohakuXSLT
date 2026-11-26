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
    assert_eq!(run_xsl_configured(&s, None, |t| t.params = vec![(name("p"), untyped("z")), (name("q"), untyped("x"))]), "FORG0001");
    // A parameter that is not used needs no value.
    let unused = stylesheet(&format!("<xsl:param name='q' required='yes'/>{MAIN}ok</xsl:template>"));
    assert_eq!(run_xsl(&unused, None), "ok");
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
    assert_eq!(named(&format!("<xsl:function name='f:g'><xsl:param name='a'/>1</xsl:function><xsl:function name='f:g'><xsl:param name='a'/><xsl:param name='b'/>2</xsl:function>{MAIN}<xsl:value-of select=\"f:g(0), f:g(0, 0)\"/></xsl:template>")), "1 2");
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
    let s = stylesheet("<xsl:template match='/' mode='m'>[<xsl:apply-templates mode='#current'/>]</xsl:template><xsl:template match='/'>no</xsl:template><xsl:template match='.[. instance of xs:integer]' mode='m'>i<xsl:value-of select='.'/></xsl:template><xsl:function name='f:add'><xsl:param name='a' as='xs:integer'/><xsl:param name='b' as='xs:integer'/><xsl:sequence select='$a + $b'/></xsl:function>");
    let doc = Some("<doc>x</doc>");
    assert_eq!(run_xsl_configured(&s, doc, |t| t.initial = Initial::Mode { name: Some(name("m")), select: None }), "[x]");
    assert_eq!(run_xsl_configured(&s, doc, |t| t.initial = Initial::Mode { name: Some(name("m")), select: Some(vec![integer(1), integer(2)]) }), "i1i2");
    assert_eq!(run_xsl_configured(&s, doc, |t| t.initial = Initial::Mode { name: Some(name("zz")), select: None }), "XTDE0045");
    assert_eq!(run_xsl_configured(&s, None, |t| t.initial = Initial::Function { name: f("add"), args: vec![vec![integer(1)], vec![integer(2)]] }), "3");
    assert_eq!(run_xsl_configured(&s, None, |t| t.initial = Initial::Function { name: f("nothing"), args: Vec::new() }), "XTDE0041");
    // Without a tree, the raw result: the integer itself.
    assert_eq!(
        run_xsl_configured(&s, None, |t| {
            t.initial = Initial::Function { name: f("add"), args: vec![vec![integer(1)], vec![integer(2)]] };
            t.build_tree = false;
        }),
        "integer 3"
    );
}
