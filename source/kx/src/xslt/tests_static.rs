//! Static evaluation (XSLT 3.0 sections 3.5.6, 3.10, 3.13, 9.6, 9.7, 20, 24.2): static variables and parameters,
//! shadow attributes, [xsl:]use-when with the static functions, forwards compatible behavior and xsl:fallback,
//! extension instructions, xsl:global-context-item - M3b Task 2. The expectations are the specification's and
//! xslt30-test's (static, shadow, use-when, forwards, global-context-item).

use super::test_helpers::{XSL, run_modules, run_static, run_xsl, serialize_xsl};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs'>{body}</xsl:stylesheet>")
}

fn initial(declarations: &str, body: &str) -> String {
    sheet(&format!("{declarations}<xsl:template name='xsl:initial-template'>{body}</xsl:template>"))
}

#[test]
fn static_variables_in_use_when_and_shadow_attributes() {
    let xsl = initial(
        "<xsl:variable name='v' static='yes' select='2'/>",
        "<out><xsl:value-of select=\"'two'\" use-when='$v = 2'/>|<xsl:value-of select=\"'three'\" use-when='$v = 3'/>|<xsl:value-of _select='{$v * 10}'/>|<xsl:value-of select='$v'/></out>",
    );
    assert_eq!(run_xsl(&xsl, None), "<out>two||20|2</out>");
    // A literal result element's use-when is xsl:use-when; its attributes beginning with _ are ordinary ones.
    let lre = initial("<xsl:variable name='v' static='yes' select='2'/>", "<out _x='{$v + 1}'><a xsl:use-when='$v = 2'/><b xsl:use-when='$v = 3'/></out>");
    assert_eq!(run_xsl(&lre, None), "<out _x=\"3\"><a/></out>");
}

#[test]
fn static_expressions_see_only_what_is_declared_before() {
    // Review Focus 3: a static variable used before its declaration, in its own, or a non-static one: XPST0008.
    let before = initial("<xsl:variable name='a' static='yes' select='$b'/><xsl:variable name='b' static='yes' select='1'/>", "<out/>");
    assert_eq!(run_xsl(&before, None), "XPST0008");
    let use_when = initial("<xsl:variable name='g' select='1' use-when='$b'/><xsl:variable name='b' static='yes' select='true()'/>", "<out/>");
    assert_eq!(run_xsl(&use_when, None), "XPST0008");
    assert_eq!(run_xsl(&initial("<xsl:variable name='a' static='yes' select='$a'/>", "<out/>"), None), "XPST0008");
    assert_eq!(run_xsl(&initial("<xsl:variable name='n' select='1'/><xsl:variable name='a' static='yes' select='$n'/>", "<out/>"), None), "XPST0008");
    // An ordinary expression sees a static variable wherever it is declared.
    assert_eq!(run_xsl(&initial("", "<out><xsl:value-of select='$late'/></out></xsl:template><xsl:variable name='late' static='yes' select='5'/><xsl:template name='t'>"), None), "<out>5</out>");
    // A declaration use-when leaves out is not there; a use-when on a later one sees an earlier static variable.
    let out = initial("<xsl:variable name='v' static='yes' select='1' use-when='false()'/><xsl:variable name='w' static='yes' select='2'/><xsl:variable name='x' static='yes' select='$w + 1' use-when='$w = 2'/>", "<out><xsl:value-of select='$x'/></out>");
    assert_eq!(run_xsl(&out, None), "<out>3</out>");
    let gone = initial("<xsl:variable name='v' static='yes' select='1' use-when='false()'/><xsl:variable name='w' static='yes' select='$v'/>", "<out/>");
    assert_eq!(run_xsl(&gone, None), "XPST0008");
    // Static expressions have no focus and no current().
    assert_eq!(run_xsl(&initial("<xsl:variable name='a' static='yes' select='.'/>", "<out/>"), Some("<doc/>")), "XPDY0002");
    assert_eq!(run_xsl(&initial("<xsl:variable name='g' select='1' use-when='current()'/>", "<out/>"), None), "XPST0017");
}

#[test]
fn static_parameters() {
    let xsl = initial("<xsl:param name='p' static='yes' select=\"'default'\"/>", "<out xsl:use-when=\"$p = 'given'\"><xsl:value-of select='$p'/></out><none xsl:use-when=\"$p != 'given'\"><xsl:value-of select='$p'/></none>");
    assert_eq!(run_static(&xsl, &[]), "<none>default</none>");
    // Review Focus 3: a value supplied from outside wins over the default.
    assert_eq!(run_static(&xsl, &[("p", "given")]), "<out>given</out>");
    // Required, or implicitly so (as does not allow the empty sequence): XTDE0050 when no value is supplied.
    assert_eq!(run_static(&initial("<xsl:param name='p' static='yes' required='yes'/>", "<out/>"), &[]), "XTDE0050");
    assert_eq!(run_static(&initial("<xsl:param name='p' static='yes' as='xs:integer'/>", "<out/>"), &[]), "XTDE0050");
    // A supplied value is converted to as (xs:untypedAtomic to xs:integer), or XTTE0590.
    let typed = initial("<xsl:param name='p' static='yes' as='xs:integer' required='yes'/>", "<out><xsl:value-of select='$p + 1'/></out>");
    assert_eq!(run_static(&typed, &[("p", "7")]), "<out>8</out>");
    // A cast that fails is the parameter's type error too (its supplied value cannot be converted).
    assert_eq!(run_static(&typed, &[("p", "x")]), "XTTE0590");
    assert_eq!(run_static(&initial("<xsl:param name='p' static='yes' as='element()' required='yes'/>", "<out/>"), &[("p", "x")]), "XTTE0590");
    // A default that does not match as: the type error of a parameter's default.
    assert_eq!(run_static(&initial("<xsl:param name='p' static='yes' as='xs:integer' select=\"xs:date('2014-03-03')\"/>", "<out/>"), &[]), "XTTE0600");
    // A static value supplied for a parameter that is not static, or for no parameter, changes nothing.
    assert_eq!(run_static(&initial("<xsl:param name='q' select=\"'d'\"/>", "<out><xsl:value-of select='$q'/></out>"), &[("q", "s"), ("r", "s")]), "<out>d</out>");
}

#[test]
fn static_declaration_rules() {
    let one = |declarations: &str| run_xsl(&initial(declarations, "<out/>"), None);
    // static="yes": a variable needs select; neither has content (XTSE0010).
    assert_eq!(one("<xsl:variable name='v' static='yes'/>"), "XTSE0010");
    assert_eq!(one("<xsl:param name='p' static='yes'>x</xsl:param>"), "XTSE0010");
    assert_eq!(one("<xsl:param name='p' static='yes' select='1' required='yes'/>"), "XTSE0010");
    // Not a boolean; visibility other than private; a stylesheet parameter that tunnels (XTSE0020).
    assert_eq!(one("<xsl:param name='p' static='YES' select='1'/>"), "XTSE0020");
    assert_eq!(one("<xsl:variable name='v' static='yes' select='2' visibility='final'/>"), "XTSE0020");
    assert_eq!(one("<xsl:param name='p' static='yes' tunnel='yes'/>"), "XTSE0020");
    assert_eq!(one("<xsl:variable name='v' static='yes' select='2' visibility='private'/>"), "<out/>");
    // xsl:param has no visibility (XTSE0090); a local variable or parameter is not static (XTSE0020).
    assert_eq!(one("<xsl:param name='p' static='yes' select='1' visibility='private'/>"), "XTSE0090");
    assert_eq!(run_xsl(&initial("", "<xsl:variable name='v' static='yes' select='1'/><out/>"), None), "XTSE0020");
    assert_eq!(run_xsl(&sheet("<xsl:template name='xsl:initial-template'><xsl:param name='p' static='yes' select='2'/><out/></xsl:template>"), None), "XTSE0020");
}

#[test]
fn static_variables_across_modules() {
    // Review Focus 3: an included module's static variable is seen after the xsl:include, not before it.
    let a = sheet("<xsl:variable name='s' static='yes' select=\"'from-a'\"/>");
    let after = initial("<xsl:include href='a.xsl'/><xsl:variable name='t' static='yes' select='$s'/>", "<out><xsl:value-of select='$t'/></out>");
    assert_eq!(run_modules(&after, &[("a.xsl", &a)], None, false), "<out>from-a</out>");
    let before = initial("<xsl:variable name='t' static='yes' select='$s'/><xsl:include href='a.xsl'/>", "<out/>");
    assert_eq!(run_modules(&before, &[("a.xsl", &a)], None, false), "XPST0008");
    // Of one name, a later declaration of higher precedence is consistent with the earlier: else XTSE3450.
    let p1 = sheet("<xsl:variable name='p' static='yes' select='1'/>");
    let p2 = sheet("<xsl:variable name='p' static='yes' select='2'/>");
    let same = initial("<xsl:import href='p1.xsl'/><xsl:variable name='v1' _select='{$p}'/><xsl:import href='p1.xsl'/><xsl:variable name='v4' _select='{$p}'/>", "<result v1='{$v1}' v4='{$v4}'/>");
    assert_eq!(run_modules(&same, &[("p1.xsl", &p1)], None, false), "<result v1=\"1\" v4=\"1\"/>");
    let differ = initial("<xsl:import href='p1.xsl'/><xsl:param name='p' static='yes' select='0'/>", "<out/>");
    assert_eq!(run_modules(&differ, &[("p1.xsl", &p1)], None, false), "XTSE3450");
    // An imported declaration later in tree order has the lower precedence: the earlier one stays in scope, and the
    // two need not be consistent (only one declared after one of lower precedence must be).
    let lower_later = initial("<xsl:variable name='p' static='yes' select='3'/><xsl:variable name='v1' _select='{$p}'/><xsl:import href='p1.xsl'/><xsl:variable name='v4' _select='{$p}'/>", "<result v1='{$v1}' v4='{$v4}'/>");
    assert_eq!(run_modules(&lower_later, &[("p1.xsl", &p1)], None, false), "<result v1=\"3\" v4=\"3\"/>");
    let two = initial("<xsl:import href='p1.xsl'/><xsl:import href='p2.xsl'/>", "<out/>");
    assert_eq!(run_modules(&two, &[("p1.xsl", &p1), ("p2.xsl", &p2)], None, false), "XTSE3450");
    // A static expression sees the imported static p; the run sees the stronger non-static p.
    let mixed = initial("<xsl:import href='p1.xsl'/><xsl:variable name='p' static='no' select='0'/><xsl:variable name='q' static='yes' select='$p + 10'/>", "<result p='{$p}' q='{$q}'/>");
    assert_eq!(run_modules(&mixed, &[("p1.xsl", &p1)], None, false), "<result p=\"0\" q=\"11\"/>");
    // A shadow href: the module a static variable names.
    let b = sheet("<xsl:variable name='s' static='yes' select=\"'from-b'\"/>");
    let which = initial("<xsl:variable name='which' static='yes' select=\"'b'\"/><xsl:include _href='{$which}.xsl'/>", "<out><xsl:value-of select='$s'/></out>");
    assert_eq!(run_modules(&which, &[("a.xsl", &a), ("b.xsl", &b)], None, false), "<out>from-b</out>");
}

#[test]
fn shadow_attributes() {
    let xsl = sheet(
        "<xsl:variable name='m' static='yes' select=\"'q'\"/>\
         <xsl:template match='doc' _mode='{$m}'>q-rule</xsl:template><xsl:template match='doc'>default-rule</xsl:template>\
         <xsl:template _name='{$m}-t'>named</xsl:template>\
         <xsl:template match='/'><xsl:apply-templates select='*' _mode='{$m}'/>|<xsl:call-template _name='{$m}-t'/></xsl:template>",
    );
    assert_eq!(run_xsl(&xsl, Some("<doc/>")), "q-rule|named");
    // The shadow attribute wins, and the attribute it shadows is not read (not even its errors).
    assert_eq!(run_xsl(&initial("", "<out><xsl:value-of select='((' _select=\"'ok'\"/></out>"), None), "<out>ok</out>");
    // _use-when is computed first, then used.
    assert_eq!(run_xsl(&initial("<xsl:variable name='v' static='yes' select='2'/>", "<out><xsl:value-of select=\"'no'\" _use-when='{$v = 3}()'/></out>"), None), "<out/>");
    // Only for an attribute the element may have (XTSE0090); its expressions are static ones (XPST0008).
    assert_eq!(run_xsl(&initial("", "<out><xsl:value-of _foo='x' select='1'/></out>"), None), "XTSE0090");
    assert_eq!(run_xsl(&initial("", "<out><xsl:value-of _select='{$nope}'/></out>"), None), "XPST0008");
    // xsl:output reads its shadow attributes too.
    let output = initial("<xsl:variable name='i' static='yes' select=\"'yes'\"/><xsl:output _indent='{$i}' omit-xml-declaration='yes'/>", "<out><b/></out>");
    assert_eq!(serialize_xsl(&output, None), "<out>\n  <b/>\n</out>");
}

#[test]
fn static_functions() {
    let decls = "<xsl:function name='f:x'><xsl:param name='a'/><xsl:sequence select='$a'/></xsl:function>";
    // function-available in an ordinary expression: the stylesheet's functions, the core ones, current(), constructors.
    let calls = "function-available('f:x', 1), function-available('f:x', 2), function-available('f:x'), function-available('concat', 3), function-available('current'), function-available('xs:date', 1)";
    assert_eq!(run_xsl(&initial(decls, &format!("<out><xsl:value-of select=\"{calls}\"/></out>")), None), "<out>true false true true true true</out>");
    // In a use-when, the stylesheet's functions and current() are not there.
    let static_uses = "<a xsl:use-when=\"function-available('f:x', 1)\"/><b xsl:use-when=\"function-available('current')\"/><c xsl:use-when=\"function-available('concat', 3)\"/><d xsl:use-when=\"function-available('system-property', 1)\"/>";
    assert_eq!(run_xsl(&initial(decls, &format!("<out>{static_uses}</out>")), None), "<out><c/><d/></out>");
    // element-available: XSLT elements this processor implements; type-available: the built-in types.
    let elements = "element-available('xsl:for-each'), element-available('xsl:template'), element-available('xsl:merge'), element-available('xsl:evaluate'), element-available('xsl:array'), element-available('xsl:nope'), element-available('for-each')";
    assert_eq!(run_xsl(&initial("", &format!("<out><xsl:value-of select=\"{elements}\"/></out>")), None), "<out>true true true true false false false</out>");
    let types = "type-available('xs:date'), type-available('xs:NMTOKENS'), type-available('xs:anyType'), type-available('xs:nope'), type-available('f:x')";
    assert_eq!(run_xsl(&initial("", &format!("<out><xsl:value-of select=\"{types}\"/></out>")), None), "<out>true true true false false</out>");
    assert_eq!(run_xsl(&initial("", "<out xsl:use-when=\"element-available('xsl:for-each') and type-available('xs:date')\"/>"), None), "<out/>");
    // What is not an EQName, or a prefix not declared: XTDE1400, XTDE1440, XTDE1428.
    assert_eq!(run_xsl(&initial("", "<xsl:value-of select=\"function-available('1x')\"/>"), None), "XTDE1400");
    assert_eq!(run_xsl(&initial("", "<xsl:value-of select=\"element-available('nope:x')\"/>"), None), "XTDE1440");
    assert_eq!(run_xsl(&initial("", "<xsl:value-of select=\"type-available('::')\"/>"), None), "XTDE1428");
}

#[test]
fn forwards_compatible_behavior() {
    let future = |version: &str, body: &str| format!("<xsl:stylesheet version='{version}' xmlns:xsl='{XSL}'><xsl:new-declaration/><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>");
    // Above 3.0: an unknown declaration is set aside; an unknown instruction does its xsl:fallback children, in order.
    let fallback = "<out><xsl:future><xsl:fallback>a</xsl:fallback><xsl:value-of select=\"'ignored'\"/><xsl:fallback>b</xsl:fallback></xsl:future></out>";
    assert_eq!(run_xsl(&future("4.0", fallback), None), "<out>ab</out>");
    // Without an xsl:fallback child it is a static error, as it is without forwards compatible behavior.
    assert_eq!(run_xsl(&future("4.0", "<out><xsl:future/></out>"), None), "XTSE0010");
    assert_eq!(run_xsl(&future("3.0", "<out/>"), None), "XTSE0010");
    assert_eq!(run_xsl(&sheet(&format!("<xsl:template name='xsl:initial-template'>{fallback}</xsl:template>")), None), "XTSE0010");
    // An element's own version turns it on; an XSLT element that is no declaration at the top level is set aside.
    let inner = sheet(&format!("<xsl:template name='xsl:initial-template' version='4.0'>{fallback}</xsl:template>"));
    assert_eq!(run_xsl(&inner, None), "<out>ab</out>");
    assert_eq!(run_xsl(&future("4.0", "<out/>").replace("<xsl:new-declaration/>", "<xsl:value-of select='1'/><xsl:when test='1'/>"), None), "<out/>");
}

#[test]
fn extension_instructions() {
    let ext = |body: &str| format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:ext='urn:ext' extension-element-prefixes='ext'><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>");
    // An extension instruction this processor does not have does its fallback; the extension namespace is not
    // copied to the result.
    assert_eq!(run_xsl(&ext("<out><ext:do><xsl:fallback>efb</xsl:fallback></ext:do></out>"), None), "<out>efb</out>");
    // Without xsl:fallback: XTDE1450 when it is evaluated, nothing when it is not.
    assert_eq!(run_xsl(&ext("<out><xsl:if test='false()'><ext:do/></xsl:if></out>"), None), "<out/>");
    assert_eq!(run_xsl(&ext("<out><ext:do/></out>"), None), "XTDE1450");
    // A prefix that is not declared: XTSE1430; a reserved namespace: XTSE0085.
    assert_eq!(run_xsl(&ext("<out/>").replace("extension-element-prefixes='ext'", "extension-element-prefixes='nope'"), None), "XTSE1430");
    assert_eq!(run_xsl(&ext("<out/>").replace("extension-element-prefixes='ext'", "extension-element-prefixes='xsl'"), None), "XTSE0085");
    // On a literal result element, xsl:extension-element-prefixes.
    let lre = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:ext='urn:ext'><xsl:template name='xsl:initial-template'><out xsl:extension-element-prefixes='ext'><ext:do><xsl:fallback>lfb</xsl:fallback></ext:do></out></xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&lre, None), "<out>lfb</out>");
}

#[test]
fn global_context_item() {
    let gci = |declaration: &str, body: &str| initial(declaration, body);
    // use="required" and none supplied: XTDE3086.
    assert_eq!(run_xsl(&gci("<xsl:global-context-item use='required'/>", "<out/>"), None), "XTDE3086");
    assert_eq!(run_xsl(&gci("<xsl:global-context-item use='required'/>", "<out/>"), Some("<doc/>")), "<out/>");
    // as: the item is converted to it (XTTE0590 when it does not match).
    let typed = gci("<xsl:global-context-item as='document-node(element(doc))'/><xsl:variable name='g' select='name(/*)'/>", "<out><xsl:value-of select='$g'/></out>");
    assert_eq!(run_xsl(&typed, Some("<doc/>")), "<out>doc</out>");
    assert_eq!(run_xsl(&typed, Some("<other/>")), "XTTE0590");
    // use="absent": the global variables have no focus.
    let absent = gci("<xsl:global-context-item use='absent'/><xsl:variable name='g' select='name(/*)'/>", "<out><xsl:value-of select='$g'/></out>");
    assert_eq!(run_xsl(&absent, Some("<doc/>")), "XPDY0002");
    let copy = gci("<xsl:global-context-item use='absent'/><xsl:variable name='v'><out><xsl:copy><in/></xsl:copy></out></xsl:variable>", "<xsl:copy-of select='$v'/>");
    assert_eq!(run_xsl(&copy, Some("<doc/>")), "XTTE0945");
    // as with use="absent": XTSE3089; two in a module, or inconsistent ones in two: XTSE3087.
    assert_eq!(run_xsl(&gci("<xsl:global-context-item use='absent' as='node()'/>", "<out/>"), None), "XTSE3089");
    assert_eq!(run_xsl(&gci("<xsl:global-context-item/><xsl:global-context-item/>", "<out/>"), None), "XTSE3087");
    let a = sheet("<xsl:global-context-item use='required'/>");
    assert_eq!(run_modules(&gci("<xsl:include href='a.xsl'/><xsl:global-context-item use='optional'/>", "<out/>"), &[("a.xsl", &a)], Some("<doc/>"), false), "XTSE3087");
    assert_eq!(run_modules(&gci("<xsl:include href='a.xsl'/><xsl:global-context-item use=' required '/>", "<out/>"), &[("a.xsl", &a)], Some("<doc/>"), false), "<out/>");
}

#[test]
fn backwards_compatible_behavior() {
    // Section 3.9: this processor has no XSLT 1.0 behavior, so an element whose effective version is 1.0 is XTDE0160
    // when it is evaluated; 2.0 behavior is 3.0's, and another version below 3.0 is taken as 2.0 (implementation-
    // defined; xslt30-test version-018). Static errors are reported as ever.
    let sheet = |version: &str, body: &str| format!("<xsl:stylesheet version='{version}' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&sheet("3.0", "<out><x xsl:version='1.0'/></out>"), None), "XTDE0160");
    assert_eq!(run_xsl(&sheet("3.0", "<out><xsl:value-of select='1' version='1.0'/></out>"), None), "XTDE0160");
    assert_eq!(run_xsl(&sheet("1.0", "<out/>"), None), "XTDE0160");
    assert_eq!(run_xsl(&sheet("1.0", "text"), None), "XTDE0160");
    assert_eq!(run_xsl(&sheet("1", "<out/>"), None), "XTDE0160");
    assert_eq!(run_xsl(&sheet("2.0", "<out/>"), None), "<out/>");
    assert_eq!(run_xsl(&sheet("2.5", "<out/>"), None), "<out/>");
    assert_eq!(run_xsl(&sheet("1.5", "<out/>"), None), "<out/>");
    assert_eq!(run_xsl(&sheet("1.00", "<out/>"), None), "XTDE0160");
    assert_eq!(run_xsl(&sheet("1.0", "<xsl:if/>"), None), "XTSE0010");
    // Only what is evaluated: a template of version 3.0 runs in a stylesheet of 1.0, until it uses a 1.0 global.
    let three = "<xsl:template name='xsl:initial-template' version='3.0'><out><xsl:value-of select='$v'/></out></xsl:template>";
    let module = |variable: &str| format!("<xsl:stylesheet version='1.0' xmlns:xsl='{XSL}'>{variable}{three}</xsl:stylesheet>");
    assert_eq!(run_xsl(&module("<xsl:variable name='v' select='1' version='3.0'/>"), None), "<out>1</out>");
    assert_eq!(run_xsl(&module("<xsl:variable name='v' select='1'/>"), None), "XTDE0160");
    assert_eq!(run_xsl(&module("<xsl:variable name='v'>1</xsl:variable>"), None), "XTDE0160");
}

#[test]
fn static_variable_content() {
    // Section 9.6: a static variable has empty content - what use-when leaves (xslt30-test use-when-0421); select and
    // content together are XTSE0620 (use-when-0431); a static xsl:variable without select is XTSE0010.
    let v = |attributes: &str, content: &str| run_xsl(&format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:variable name='x' static='yes' {attributes}>{content}</xsl:variable><xsl:template name='xsl:initial-template'><xsl:value-of select='$x'/></xsl:template></xsl:stylesheet>"), None);
    assert_eq!(v("select='1'", "<a xsl:use-when='false()'/>"), "1");
    // Comments and processing instructions are no content (section 4.3).
    assert_eq!(v("select='1'", " <!-- c --> <?p x?> <a xsl:use-when='false()'/>"), "1");
    assert_eq!(v("select='1'", "<a use-when='false()'/>"), "XTSE0620");
    assert_eq!(v("select='1'", "<a/>"), "XTSE0620");
    assert_eq!(v("", "<a/>"), "XTSE0010");
}
