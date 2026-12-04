//! The tests of attribute and namespace nodes without a parent (XSLT 3.0 sections 11.3, 11.7, 11.9, 5.5.3; XDM 3.1
//! base-uri; F&O 3.1 fn:path) - M3d Task 1. The expectations are the specifications' rules.

use super::test_helpers::{XSL, run_xsl};

const ATTR: &str = "<xsl:variable name='a' as='attribute()'><xsl:attribute name='x' select='1'/></xsl:variable>\
                    <xsl:variable name='b' as='attribute()'><xsl:attribute name='y' select='2'/></xsl:variable>";
const NS: &str = "<xsl:variable name='n' as='namespace-node()'><xsl:namespace name='p' select=\"'u'\"/></xsl:variable>";
const ROOT_PATH: &str = "Q{http://www.w3.org/2005/xpath-functions}root()";

fn initial(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='xs'><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>")
}

fn run(body: &str) -> String {
    run_xsl(&initial(body), None)
}

/// The string value of expr, with the variables decls declares in scope.
fn value(decls: &str, expr: &str) -> String {
    run(&format!("{decls}<xsl:value-of select=\"{expr}\"/>"))
}

#[test]
fn a_parentless_attribute() {
    assert_eq!(value(ATTR, "name($a), string($a), empty($a/..), root($a) is $a"), "x 1 true true");
    assert_eq!(value(ATTR, "count($a/ancestor-or-self::node()), empty($a/following::node()), empty(base-uri($a))"), "1 true true");
    assert_eq!(value(ATTR, "path($a)"), ROOT_PATH);
    assert_eq!(value(ATTR, "local-name($a), namespace-uri($a) = '', has-children($a), data($a) instance of xs:untypedAtomic"), "x true false true");
    assert_eq!(value(ATTR, "generate-id($a) ne '', generate-id($a) ne generate-id($b)"), "true true");
    assert_eq!(run(&format!("{ATTR}<xsl:value-of select='$a/(/)'/>")), "XPDY0050");
}

#[test]
fn parentless_attributes_in_order() {
    assert_eq!(value(ATTR, "count(($a, $a) | $a), count(($a, $b) | ($b, $a))"), "1 2");
    assert_eq!(value(ATTR, "($a &lt;&lt; $b) ne ($b &lt;&lt; $a), ($a &lt;&lt; $b) = ($a &lt;&lt; $b)"), "true true");
}

#[test]
fn every_axis_of_a_parentless_node() {
    let axes = |v: &str| {
        [
            "child", "descendant", "attribute", "self", "descendant-or-self", "following-sibling", "following", "namespace", "parent", "ancestor", "preceding-sibling", "preceding", "ancestor-or-self",
        ]
        .iter()
        .map(|axis| format!("count(${v}/{axis}::node())"))
        .collect::<Vec<_>>()
        .join(", ")
    };
    assert_eq!(value(ATTR, &axes("a")), "0 0 0 1 1 0 0 0 0 0 0 0 1");
    assert_eq!(value(NS, &axes("n")), "0 0 0 1 1 0 0 0 0 0 0 0 1");
}

#[test]
fn a_parentless_namespace_node() {
    assert_eq!(value(NS, "name($n), string($n), empty($n/..), root($n) is $n, exists($n/self::namespace-node())"), "p u true true true");
    assert_eq!(value(NS, "path($n)"), ROOT_PATH);
    assert_eq!(run(&format!("{NS}<e><xsl:copy-of select='$n'/></e>")), "<e xmlns:p=\"u\"/>");
}

#[test]
fn parentless_nodes_go_into_an_element() {
    assert_eq!(run(&format!("{ATTR}<e><xsl:copy-of select='$a'/></e>")), "<e x=\"1\"/>");
    assert_eq!(run(&format!("{ATTR}<e><xsl:sequence select='$a, $b'/></e>")), "<e x=\"1\" y=\"2\"/>");
}

#[test]
fn copies_of_attributes_at_the_top() {
    let source = "<r a='1' b='2'/>";
    let body = "<xsl:variable name='c' as='attribute()*'><xsl:copy-of select='/r/@*'/></xsl:variable>\
                <xsl:variable name='d' as='attribute()'><xsl:for-each select='/r/@a'><xsl:copy/></xsl:for-each></xsl:variable>\
                <xsl:value-of select=\"count($c), not($c[1] is /r/@a), empty($c[1]/..), string-join($c, ','), name($d), empty($d/..)\"/>";
    assert_eq!(run_xsl(&initial(body), Some(source)), "2 true true 1,2 a true");
}

#[test]
fn attribute_patterns_match_a_parentless_attribute() {
    let xsl = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>\
         <xsl:template name='xsl:initial-template'>{ATTR}<out><xsl:apply-templates select='$a'/>;<xsl:apply-templates select='$a' mode='m'/></out></xsl:template>\
         <xsl:template match='@x'>X</xsl:template>\
         <xsl:template match='e/@x' priority='5'>E</xsl:template>\
         <xsl:template match='attribute()' mode='m'>A</xsl:template>\
         </xsl:stylesheet>"
    );
    assert_eq!(run_xsl(&xsl, None), "<out>X;A</out>");
}

#[test]
fn a_parentless_attribute_at_the_top_of_the_result() {
    assert_eq!(run("<xsl:attribute name='x' select='1'/>"), "XTDE0420");
    assert_eq!(value(ATTR, "serialize($a)"), "SENR0001");
}
