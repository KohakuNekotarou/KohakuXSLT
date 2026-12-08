//! An expression that takes one item of a variable takes no copy of the variable's value: a loop that picks every
//! item of a long sequence by its position takes time in proportion to the sequence, whether the variable is a
//! template's or the stylesheet's. And the variable is whole again after the expression, whatever became of it.

use super::test_helpers::{XSL, run_xsl, run_xsl_dc};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' xmlns:err='http://www.w3.org/2005/xqt-errors' exclude-result-prefixes='xs f err'>{body}</xsl:stylesheet>")
}

fn main(body: &str) -> String {
    format!("<xsl:template name='xsl:initial-template'>{body}</xsl:template>")
}

/// Ended by the time limit (KXLM0002) where a pick is a turn for every item, or a copy of them all: that is hours.
fn timed(xsl: &str) -> String {
    run_xsl_dc(xsl, None, |dc| dc.limits.time_limit_ms = 20_000)
}

/// How long the sequence is.
const N: u64 = if cfg!(debug_assertions) { 20_000 } else { 200_000 };

/// The sum of the items of $s, each picked by its position.
const PICKS: &str = "<xsl:variable name='picked' as='xs:integer*'><xsl:for-each select='1 to count($s)'><xsl:variable name='i' select='.'/><xsl:sequence select='$s[$i]'/></xsl:for-each></xsl:variable><xsl:value-of select='sum($picked)'/>";

#[test]
fn picks_from_a_local_variable() {
    let xsl = sheet(&main(&format!("<xsl:variable name='s' select='(1 to {N}) ! (. * 2)'/>{PICKS}")));
    assert_eq!(timed(&xsl), (N * (N + 1)).to_string());
}

#[test]
fn picks_from_a_global_variable() {
    let xsl = sheet(&format!("<xsl:variable name='s' select='(1 to {N}) ! (. * 2)'/>{}", main(PICKS)));
    assert_eq!(timed(&xsl), (N * (N + 1)).to_string());
}

#[test]
fn picks_from_a_parameter_of_a_function() {
    let xsl = sheet(&format!(
        "<xsl:function name='f:sum' as='xs:integer'><xsl:param name='s' as='xs:integer*'/>{PICKS}</xsl:function>{}",
        main(&format!("<xsl:value-of select='f:sum((1 to {N}) ! (. * 2))'/>"))
    ));
    assert_eq!(timed(&xsl), (N * (N + 1)).to_string());
}

#[test]
fn a_variable_is_whole_after_the_expression() {
    let run = |body: &str| run_xsl(&sheet(&main(&format!("<xsl:variable name='s' select='(10, 20, 30)'/>{body}"))), None);
    // Named twice, and once more inside.
    assert_eq!(run("<xsl:value-of select='$s[1] + $s[3], count($s), $s[count($s)]'/>"), "40 3 30");
    // After an error.
    assert_eq!(run("<xsl:try><xsl:value-of select='$s[2] div 0'/><xsl:catch errors='err:FOAR0001'><xsl:value-of select='$s'/></xsl:catch></xsl:try>"), "10 20 30");
    // Kept in a function item, which is called when the variable is lent again.
    assert_eq!(run("<xsl:variable name='f' select='function($i) { $s[$i] }'/><xsl:value-of select='$f(2), $s ! $f(position()), count($s)'/>"), "20 10 20 30 3");
    // The whole value, and the value under another name.
    assert_eq!(run("<xsl:variable name='t' select='$s'/><xsl:value-of select='$t = $s, $s, $t[2]'/>"), "true 10 20 30 20");
    // In a pattern, and through a stylesheet function that has variables of its own.
    let xsl = sheet(
        "<xsl:function name='f:second'><xsl:param name='s'/><xsl:variable name='two' select='2'/><xsl:sequence select='$s[$two]'/></xsl:function>\
         <xsl:variable name='g' select='(1, 2, 3)'/>\
         <xsl:template match='/'><xsl:variable name='s' select='(10, 20, 30)'/><xsl:apply-templates select='r/e'><xsl:with-param name='s' select='$s'/></xsl:apply-templates>|<xsl:value-of select='f:second($s) + f:second($g), count($s), count($g)'/></xsl:template>\
         <xsl:template match='e[. = $g[2]]'><xsl:param name='s'/>[<xsl:value-of select='$s[$g[xs:integer(current())]], f:second($s)'/>]</xsl:template>\
         <xsl:template match='e'/>",
    );
    assert_eq!(run_xsl(&xsl, Some("<r><e>1</e><e>2</e><e>3</e></r>")), "[20 20]|22 3 3");
}
