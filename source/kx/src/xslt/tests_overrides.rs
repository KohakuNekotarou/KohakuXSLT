//! xsl:override, xsl:original and abstract components (XSLT 3.0 sections 3.5.3.3 to 3.5.4) - M3e. The expectations
//! are the specification's and xslt30-test's (override, accept).

use super::test_helpers::{XSL, run_packages};

fn package(attributes: &str, body: &str) -> String {
    format!("<xsl:package version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs' {attributes}>{body}</xsl:package>")
}

/// A top-level package that uses urn:q with the content of its xsl:use-package, and whose initial template is body.
fn user(inside: &str, body: &str) -> String {
    package("", &format!("<xsl:use-package name='urn:q'>{inside}</xsl:use-package><xsl:template name='xsl:initial-template' visibility='public'>{body}</xsl:template>"))
}

fn overriding(q: &str, declarations: &str, body: &str) -> String {
    run_packages(&user(&format!("<xsl:override>{declarations}</xsl:override>"), body), &[&package("name='urn:q'", q)], Some("<a><b/><c/></a>"))
}

/// The package Q of the example of section 3.5.3.5.
const Q: &str = "<xsl:variable name='A' visibility='final' select='$B + 1'/><xsl:variable name='B' visibility='private' select='$C * 2'/>\
    <xsl:variable name='C' visibility='public' select='22'/>";

#[test]
fn the_example_of_the_specification() {
    assert_eq!(overriding(Q, "<xsl:variable name='C' visibility='private' select='$xsl:original + 3'/>", "<xsl:value-of select='$A'/>"), "51");
    // Without the override.
    assert_eq!(run_packages(&user("", "<xsl:value-of select='$A'/>"), &[&package("name='urn:q'", Q)], None), "45");
}

/// A library whose public template and function call a public function.
const LIB: &str = "<xsl:function name='f:price' visibility='public' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='$n * 10'/></xsl:function>\
    <xsl:function name='f:total' visibility='final' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='f:price($n) + 1'/></xsl:function>\
    <xsl:template name='t' visibility='public'><xsl:param name='p' as='xs:integer' select='1'/><t><xsl:value-of select='$p'/></t></xsl:template>\
    <xsl:template name='calls-t' visibility='final'>[<xsl:call-template name='t'><xsl:with-param name='p' select='2'/></xsl:call-template>]</xsl:template>\
    <xsl:attribute-set name='a' visibility='public'><xsl:attribute name='A' select='1'/></xsl:attribute-set>\
    <xsl:template name='uses-a' visibility='final'><e xsl:use-attribute-sets='a'/></xsl:template>";

#[test]
fn a_function_is_overridden() {
    let f = "<xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='xsl:original($n) + 5'/></xsl:function>";
    // The library's own call reaches the overriding function, which calls the overridden one.
    assert_eq!(overriding(LIB, f, "<xsl:value-of select='f:total(2), f:price(2)'/>"), "26 25");
    let plain = "<xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='$n'/></xsl:function>";
    assert_eq!(overriding(LIB, plain, "<xsl:value-of select='f:total(2)'/>"), "3");
}

#[test]
fn original_escapes_as_item() {
    // The overridden function as a function item, called where xsl:original is no name.
    let f = "<xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='f:apply(xsl:original#1, $n) + f:apply(xsl:original(?), 1)'/></xsl:function>";
    let apply = "<xsl:function name='f:apply'><xsl:param name='g'/><xsl:param name='n'/><xsl:sequence select='$g($n)'/></xsl:function>";
    let top = package("", &format!("<xsl:use-package name='urn:q'><xsl:override>{f}</xsl:override></xsl:use-package>{apply}\
        <xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select='f:total(3)'/></xsl:template>"));
    assert_eq!(run_packages(&top, &[&package("name='urn:q'", LIB)], None), "41");
    // The item has the name of the function; xsl:original is no name a lookup finds, and the function's own name
    // finds the overriding one (section 3.5.3.4).
    let names = "<xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/>\
        <xsl:sequence select=\"if ($n = 0) then 100 else string-length(string-join((local-name-from-QName(function-name(xsl:original#1)), namespace-uri-from-QName(function-name(xsl:original#1)), \
            string(empty(function-lookup(xs:QName('xsl:original'), 1))), string(function-available('xsl:original')), string(function-lookup(xs:QName('f:price'), 1)(0))), '|'))\"/></xsl:function>";
    // "price|urn:f|true|false|100"
    assert_eq!(overriding(LIB, names, "<xsl:value-of select='f:price(1)'/>"), "26");
    // Outside the overriding declaration the name is unknown.
    assert_eq!(overriding(LIB, "", "<xsl:value-of select='xsl:original(1)'/>"), "XPST0017");
}

#[test]
fn a_lookup_by_name_finds_the_function_of_its_package() {
    // Section 3.5.3.6: in the used package the function it declares, though overridden (and no abstract one, and
    // none of the using package); in the using package the overriding one.
    let lib = "<xsl:function name='f:add' visibility='public'><xsl:param name='x'/><xsl:sequence select='$x + 1'/></xsl:function>\
        <xsl:function name='f:hook' visibility='abstract'><xsl:param name='x'/></xsl:function>\
        <xsl:function name='f:own' visibility='private'><xsl:param name='x'/><xsl:sequence select='$x'/></xsl:function>\
        <xsl:function name='f:looks' visibility='public'><xsl:sequence select=\"function-lookup(xs:QName('f:add'), 1)(1), f:add(1), exists(function-lookup(xs:QName('f:hook'), 1)), \
            function-available('f:hook'), function-available('f:own', 1), function-available('f:top'), f:hook(1)\"/></xsl:function>";
    let over = "<xsl:function name='f:add' visibility='public'><xsl:param name='x'/><xsl:sequence select='$x + 100'/></xsl:function>\
        <xsl:function name='f:hook' visibility='public'><xsl:param name='x'/><xsl:sequence select='$x + 7'/></xsl:function>";
    let top = package("", &format!("<xsl:use-package name='urn:q'><xsl:override>{over}</xsl:override></xsl:use-package>\
        <xsl:function name='f:top'><xsl:sequence select='0'/></xsl:function>\
        <xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select=\"f:looks(), '|', function-lookup(xs:QName('f:add'), 1)(1), function-available('f:hook')\"/></xsl:template>"));
    assert_eq!(run_packages(&top, &[&package("name='urn:q'", lib)], None), "2 101 false false true false 8 | 101 true");
    // Through a package between: each package finds the function as it has it.
    let between = package("name='urn:mid'", "<xsl:use-package name='urn:q'><xsl:accept component='function' names='*' visibility='public'/>\
            <xsl:override><xsl:function name='f:hook' visibility='public'><xsl:param name='x'/><xsl:sequence select='$x'/></xsl:function></xsl:override></xsl:use-package>\
        <xsl:function name='f:mid' visibility='public'><xsl:sequence select=\"function-lookup(xs:QName('f:add'), 1)(1)\"/></xsl:function>");
    let outer = package("", "<xsl:use-package name='urn:mid'><xsl:override><xsl:function name='f:add' visibility='public'><xsl:param name='x'/><xsl:sequence select='$x + 100'/></xsl:function></xsl:override></xsl:use-package>\
        <xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select=\"f:mid(), f:add(1), function-lookup(xs:QName('f:add'), 1)(1)\"/></xsl:template>");
    assert_eq!(run_packages(&outer, &[&between, &package("name='urn:q'", lib)], None), "2 101 101");
}

#[test]
fn apply_imports_is_not_in_a_rule_of_an_override() {
    let lib = "<xsl:mode name='m' visibility='public'/><xsl:template match='a' mode='m'>a</xsl:template>";
    let rule = |body: &str| format!("<xsl:template match='a' mode='m'>[{body}]</xsl:template>");
    assert_eq!(overriding(lib, &rule("<xsl:apply-imports/>"), "<xsl:apply-templates select='/a' mode='m'/>"), "XTSE3460");
    assert_eq!(overriding(lib, &rule("<xsl:next-match/>"), "<xsl:apply-templates select='/a' mode='m'/>"), "[a]");
    assert_eq!(overriding(LIB, "", "<xsl:call-template name='xsl:original'/>"), "XTSE0650");
}

#[test]
fn two_users_override_differently() {
    let over = |by: i32| format!("<xsl:use-package name='urn:q'><xsl:override><xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='$n + {by}'/></xsl:function></xsl:override>\
        <xsl:accept component='function' names='f:total#1' visibility='hidden'/></xsl:use-package>");
    let one = package("name='urn:one'", &format!("{}<xsl:function name='f:one' visibility='public'><xsl:sequence select='f:price(0)'/></xsl:function>", over(100)));
    let two = package("name='urn:two'", &format!("{}<xsl:function name='f:two' visibility='public'><xsl:sequence select='f:price(0)'/></xsl:function>", over(200)));
    let top = package("", "<xsl:use-package name='urn:one'/><xsl:use-package name='urn:two'/>\
        <xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select='f:one(), f:two()'/></xsl:template>");
    assert_eq!(run_packages(&top, &[&package("name='urn:q'", LIB), &one, &two], None), "100 200");
}

#[test]
fn a_named_template_and_an_attribute_set_are_overridden() {
    let t = "<xsl:template name='t'><xsl:param name='p' as='xs:integer' select='1'/><u><xsl:call-template name='xsl:original'><xsl:with-param name='p' select='$p + 1'/></xsl:call-template></u></xsl:template>";
    assert_eq!(overriding(LIB, t, "<xsl:call-template name='calls-t'/>"), "[<u><t>3</t></u>]");
    let a = "<xsl:attribute-set name='a' use-attribute-sets='xsl:original'><xsl:attribute name='B' select='2'/></xsl:attribute-set>";
    assert_eq!(overriding(LIB, a, "<xsl:call-template name='uses-a'/>"), "<e A=\"1\" B=\"2\"/>");
    let alone = "<xsl:attribute-set name='a'><xsl:attribute name='B' select='2'/></xsl:attribute-set>";
    assert_eq!(overriding(LIB, alone, "<xsl:call-template name='uses-a'/><e xsl:use-attribute-sets='a'/>"), "<e B=\"2\"/><e B=\"2\"/>");
}

#[test]
fn an_override_reaches_through_a_package_between() {
    // R's function is public in Q, which accepts it so; P overrides it, and R's own call reaches P's.
    let r = package("name='urn:r'", LIB);
    let q = package("name='urn:q'", "<xsl:use-package name='urn:r'><xsl:accept component='function' names='*' visibility='public'/></xsl:use-package>\
        <xsl:function name='f:q' visibility='public'><xsl:sequence select='f:total(1)'/></xsl:function>");
    let p = user("<xsl:override><xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='xsl:original($n) * 2'/></xsl:function></xsl:override>", "<xsl:value-of select='f:q()'/>");
    assert_eq!(run_packages(&p, &[&q, &r], None), "21");
}

#[test]
fn an_override_is_checked() {
    let variable = |declaration: &str| overriding(Q, declaration, "<ok/>");
    assert_eq!(variable("<xsl:variable name='nothing' select='1'/>"), "XTSE3058");
    assert_eq!(variable("<xsl:variable name='B' select='1'/>"), "XTSE3060");
    assert_eq!(variable("<xsl:variable name='A' select='1'/>"), "XTSE3060");
    assert_eq!(variable("<xsl:variable name='C' select='1'/><xsl:variable name='C' select='2'/>"), "XTSE3055");
    // A parameter overrides a variable; its type is the variable's.
    assert_eq!(overriding(Q, "<xsl:param name='C' select='1'/>", "<xsl:value-of select='$A'/>"), "3");
    assert_eq!(variable("<xsl:variable name='C' select='1' as='xs:integer'/>"), "XTSE3070");
    // With another declaration of the package, and with an xsl:accept of the same xsl:use-package.
    let twice = package("", "<xsl:use-package name='urn:q'><xsl:override><xsl:variable name='C' select='1'/></xsl:override></xsl:use-package>\
        <xsl:variable name='C' select='2'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&twice, &[&package("name='urn:q'", Q)], None), "XTSE3055");
    let accepted = user("<xsl:accept component='variable' names='C' visibility='private'/><xsl:override><xsl:variable name='C' select='1'/></xsl:override>", "<ok/>");
    assert_eq!(run_packages(&accepted, &[&package("name='urn:q'", Q)], None), "XTSE3051");
    let wildcard = user("<xsl:accept component='variable' names='*' visibility='private'/><xsl:override><xsl:variable name='C' select='1'/></xsl:override>", "<xsl:value-of select='$A'/>");
    assert_eq!(run_packages(&wildcard, &[&package("name='urn:q'", Q)], None), "3");
}

#[test]
fn signatures_are_compatible() {
    let function = |declaration: &str| overriding(LIB, declaration, "<ok/>");
    assert_eq!(function("<xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:decimal'/><xsl:sequence select='1'/></xsl:function>"), "XTSE3070");
    assert_eq!(function("<xsl:function name='f:price'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='1'/></xsl:function>"), "XTSE3070");
    assert_eq!(function("<xsl:function name='f:price' as='xs:integer' new-each-time='no'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='1'/></xsl:function>"), "XTSE3070");
    // Two declarations of one function are XTSE0770 too, the code xslt30-test expects.
    assert_eq!(function("<xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='1'/></xsl:function><xsl:function name='f:price' as='xs:integer'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='2'/></xsl:function>"), "XTSE0770");
    // Another arity is another function, which the library has not.
    assert_eq!(function("<xsl:function name='f:price' as='xs:integer'><xsl:sequence select='1'/></xsl:function>"), "XTSE3058");
    let template = |declaration: &str| overriding(LIB, declaration, "<ok/>");
    assert_eq!(template("<xsl:template name='t'><t/></xsl:template>"), "XTSE3070");
    assert_eq!(template("<xsl:template name='t'><xsl:param name='p' as='xs:integer' select='1'/><xsl:param name='more' required='yes'/><t/></xsl:template>"), "XTSE3070");
    assert_eq!(template("<xsl:template name='t'><xsl:param name='p' as='xs:integer' select='1'/><xsl:param name='more'/><t/></xsl:template>"), "<ok/>");
    assert_eq!(template("<xsl:template name='t'><xsl:param name='p' as='xs:integer' required='yes'/><t/></xsl:template>"), "XTSE3070");
    assert_eq!(template("<xsl:template name='t' as='element()'><xsl:param name='p' as='xs:integer' select='1'/><t/></xsl:template>"), "XTSE3070");
    assert_eq!(template("<xsl:template name='t'><xsl:context-item use='required'/><xsl:param name='p' as='xs:integer' select='1'/><t/></xsl:template>"), "XTSE3070");
}

/// A library with an abstract component of each kind, each used by a public one.
const ABSTRACT: &str = "<xsl:function name='f:hook' visibility='abstract' as='xs:integer'/>\
    <xsl:function name='f:run' visibility='public'><xsl:sequence select='f:hook() + 1'/></xsl:function>\
    <xsl:variable name='v' visibility='abstract' as='xs:integer'/>\
    <xsl:template name='t' visibility='abstract'/>\
    <xsl:template name='calls-t' visibility='public'><xsl:call-template name='t'/></xsl:template>\
    <xsl:attribute-set name='a' visibility='abstract'/>";

#[test]
fn abstract_components() {
    // A name that only has "original" in it is the error it would be anywhere.
    assert_eq!(overriding(ABSTRACT, "<xsl:function name='f:hook' as='xs:integer'><xsl:sequence select='f:original-one()'/></xsl:function>", "<ok/>"), "XPST0017");
    let lib = package("name='urn:q'", ABSTRACT);
    // Hidden where nothing accepts them: an invocation is a dynamic error.
    assert_eq!(run_packages(&user("", "<xsl:value-of select='f:run()'/>"), &[&lib], None), "XTDE3052");
    assert_eq!(run_packages(&user("", "<xsl:call-template name='calls-t'/>"), &[&lib], None), "XTDE3052");
    // Before the parameters of the abstract template are looked at.
    let required = package("name='urn:q'", "<xsl:template name='t' visibility='abstract'><xsl:param name='p' as='xs:string'/></xsl:template>        <xsl:template name='calls-t' visibility='public'><xsl:call-template name='t'/></xsl:template>");
    assert_eq!(run_packages(&user("", "<xsl:call-template name='calls-t'/>"), &[&required], None), "XTDE3052");
    assert_eq!(run_packages(&user("", "<ok/>"), &[&lib], None), "<ok/>");
    // Accepted as abstract into the package that is to run.
    assert_eq!(run_packages(&user("<xsl:accept component='function' names='f:hook#0' visibility='abstract'/>", "<ok/>"), &[&lib], None), "XTSE3080");
    // Overridden.
    let hook = "<xsl:function name='f:hook' as='xs:integer'><xsl:sequence select='41'/></xsl:function>";
    assert_eq!(overriding(ABSTRACT, hook, "<xsl:value-of select='f:run()'/>"), "42");
    assert_eq!(overriding(ABSTRACT, "<xsl:template name='t'>T</xsl:template>", "<xsl:call-template name='calls-t'/>"), "T");
    assert_eq!(overriding(ABSTRACT, "<xsl:variable name='v' as='xs:integer' select='7'/>", "<xsl:value-of select='$v'/>"), "7");
    // xsl:original names nothing that can be invoked.
    assert_eq!(overriding(ABSTRACT, "<xsl:function name='f:hook' as='xs:integer'><xsl:sequence select='xsl:original()'/></xsl:function>", "<ok/>"), "XTSE3075");
    assert_eq!(overriding(ABSTRACT, "<xsl:variable name='v' as='xs:integer' select='$xsl:original'/>", "<ok/>"), "XTSE3075");
    assert_eq!(overriding(ABSTRACT, "<xsl:template name='t'><xsl:call-template name='xsl:original'/></xsl:template>", "<ok/>"), "XTSE3075");
    assert_eq!(overriding(ABSTRACT, "<xsl:attribute-set name='a' use-attribute-sets='xsl:original'/>", "<ok/>"), "XTSE3075");
    // An abstract component has no body.
    assert_eq!(run_packages(&user("", "<ok/>"), &[&package("name='urn:q'", "<xsl:function name='f:hook' visibility='abstract'><xsl:sequence select='1'/></xsl:function>")], None), "XTSE0010");
}

/// A library with a public mode, a final one, and a named template that is a rule too.
const MODES: &str = "<xsl:mode name='m' visibility='public'/><xsl:mode name='fin' visibility='final'/>\
    <xsl:template match='b' mode='m'>lib-b</xsl:template><xsl:template match='c' mode='m' name='c' visibility='public'>lib-c</xsl:template>\
    <xsl:template match='b' mode='fin'>fin-b</xsl:template>\
    <xsl:template name='walk' visibility='public'><xsl:param name='nodes'/><xsl:apply-templates select='$nodes' mode='m'/></xsl:template>";

#[test]
fn template_rules_join_a_mode_of_the_used_package() {
    let walk = "<xsl:call-template name='walk'><xsl:with-param name='nodes' select='/a/*'/></xsl:call-template>";
    assert_eq!(overriding(MODES, "", walk), "lib-blib-c");
    // The rule of the using package first, for the library's own xsl:apply-templates too; xsl:next-match goes on to the library's.
    assert_eq!(overriding(MODES, "<xsl:template match='b' mode='m'>top-b(<xsl:next-match/>)</xsl:template>", walk), "top-b(lib-b)lib-c");
    assert_eq!(overriding(MODES, "<xsl:template match='*' mode='m' priority='-5'>top</xsl:template>", walk), "toptop");
    // A named template overridden: the library's rule keeps the template it had.
    assert_eq!(overriding(MODES, "<xsl:template name='c'>top-c</xsl:template>", &format!("{walk}|<xsl:call-template name='c'/>")), "lib-blib-c|top-c");
    let rule = |attributes: &str| overriding(MODES, &format!("<xsl:template match='b' {attributes}>x</xsl:template>"), "<ok/>");
    assert_eq!(rule("mode='#all'"), "XTSE3440");
    assert_eq!(rule("mode='#unnamed'"), "XTSE3440");
    assert_eq!(rule(""), "XTSE3440");
    assert_eq!(rule("mode='m #default'"), "XTSE3440");
    assert_eq!(rule("mode='fin'"), "XTSE3060");
    assert_eq!(rule("mode='other'"), "XTSE3058");
    // A private mode of the library; a public one this package hides.
    let private = "<xsl:mode name='m' visibility='private'/><xsl:template match='b' mode='m'>lib-b</xsl:template>";
    assert_eq!(overriding(private, "<xsl:template match='b' mode='m'>x</xsl:template>", "<ok/>"), "XTSE3060");
    let hidden = user("<xsl:accept component='mode' names='m' visibility='hidden'/><xsl:override><xsl:template match='b' mode='m'>x</xsl:template></xsl:override>", "<ok/>");
    assert_eq!(run_packages(&hidden, &[&package("name='urn:q'", MODES)], None), "XTSE3058");
    // Outside xsl:override.
    let outside = package("", "<xsl:use-package name='urn:q'/><xsl:template match='b' mode='m'>x</xsl:template><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&outside, &[&package("name='urn:q'", MODES)], None), "XTSE3050");
}
