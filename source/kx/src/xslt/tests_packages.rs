//! Packages (XSLT 3.0 section 3.5) - M3e: the top-level package, the visibility of its components and xsl:expose.
//! The expectations are the specification's and xslt30-test's (package, expose, declared-modes, package-version).

use super::eval::Initial;
use super::test_helpers::{XSL, run_xsl, run_xsl_configured};
use crate::xdm::item::QNameValue;

fn package(attributes: &str, body: &str) -> String {
    format!("<xsl:package version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs' {attributes}>{body}</xsl:package>")
}

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' exclude-result-prefixes='f'>{body}</xsl:stylesheet>")
}

fn name(local: &str) -> QNameValue {
    QNameValue { prefix: String::new(), uri: String::new(), local: local.to_owned() }
}

fn f(local: &str) -> QNameValue {
    QNameValue { prefix: "f".into(), uri: "urn:f".into(), local: local.to_owned() }
}

const MAIN: &str = "<xsl:template name='xsl:initial-template' visibility='public'><ok/></xsl:template>";

/// The components the expose tests select from.
const PARTS: &str = "<xsl:variable name='v1' select='0'/><xsl:variable name='f:v2' select='0'/>\
    <xsl:template name='t1'>0</xsl:template><xsl:template name='f:t2'>0</xsl:template>\
    <xsl:function name='f:f1'><xsl:sequence select='0'/></xsl:function>\
    <xsl:function name='f:f1'><xsl:param name='x'/><xsl:sequence select='$x'/></xsl:function>\
    <xsl:attribute-set name='a1'><xsl:attribute name='A' select='0'/></xsl:attribute-set>\
    <xsl:attribute-set name='a1'><xsl:attribute name='B' select='0'/></xsl:attribute-set>\
    <xsl:mode name='m1'/><xsl:mode name='f:m2'/>";

fn exposing(exposes: &str) -> String {
    run_xsl(&package("", &format!("{PARTS}{MAIN}{exposes}")), None)
}

#[test]
fn a_package_is_run_as_a_stylesheet_is() {
    assert_eq!(run_xsl(&package("", MAIN), None), "<ok/>");
    assert_eq!(run_xsl(&package("name='urn:p' package-version='1.0.0'", MAIN), None), "<ok/>");
    // The template rules of the unnamed mode, which every package has for itself.
    let rules = "<xsl:mode/><xsl:template match='/'>[<xsl:apply-templates/>]</xsl:template><xsl:template match='b'>B</xsl:template>";
    assert_eq!(run_xsl(&package("", rules), Some("<a><b/></a>")), "[B]");
    // xsl:expose belongs to xsl:package only.
    assert_eq!(run_xsl(&sheet(&format!("{MAIN}<xsl:expose component='template' names='*' visibility='public'/>")), None), "XTSE0010");
}

#[test]
fn package_version_is_checked() {
    let run = |version: &str| run_xsl(&package(&format!("name='urn:p' package-version='{version}'"), MAIN), None);
    assert_eq!(run("1"), "<ok/>");
    assert_eq!(run(" 2.0.5-beta "), "<ok/>");
    assert_eq!(run(""), "XTSE0020");
    assert_eq!(run("1."), "XTSE0020");
    assert_eq!(run("-1"), "XTSE0020");
    assert_eq!(run("1.0-"), "XTSE0020");
    assert_eq!(run("alpha"), "XTSE0020");
    assert_eq!(run("1.0-a:b"), "XTSE0020");
}

#[test]
fn the_initial_template_is_public_or_final() {
    // Section 2.3.4: in a package a named template is private unless it says otherwise.
    let body = "<xsl:template name='main'><m/></xsl:template><xsl:template name='open' visibility='public'><o/></xsl:template><xsl:template name='fixed' visibility='final'><f/></xsl:template><xsl:template name='shut' visibility='private'><s/></xsl:template>";
    let call = |s: &str, t: &str| run_xsl_configured(s, None, |x| x.initial = Initial::Template(name(t)));
    let p = package("", body);
    assert_eq!(call(&p, "main"), "XTDE0040");
    assert_eq!(call(&p, "open"), "<o/>");
    assert_eq!(call(&p, "fixed"), "<f/>");
    assert_eq!(call(&p, "shut"), "XTDE0040");
    // xsl:expose makes it public.
    let exposed = package("", &format!("{body}<xsl:expose component='template' names='main' visibility='public'/>"));
    assert_eq!(call(&exposed, "main"), "<m/>");
    assert_eq!(call(&exposed, "shut"), "XTDE0040");
    // xsl:stylesheet exposes its named templates as public, but for one that is declared private.
    let s = sheet(body);
    assert_eq!(call(&s, "main"), "<m/>");
    assert_eq!(call(&s, "shut"), "XTDE0040");
    // xsl:initial-template that is not public is no initial template: with a global context item templates are
    // applied instead.
    let private = package("", "<xsl:mode/><xsl:template name='xsl:initial-template'><no/></xsl:template><xsl:template match='/'>rules</xsl:template>");
    assert_eq!(run_xsl(&private, None), "XTDE0040");
    assert_eq!(run_xsl(&private, Some("<a/>")), "rules");
    // Within the package a private template is called as ever.
    let inner = package("", "<xsl:template name='xsl:initial-template' visibility='public'><xsl:call-template name='p'/></xsl:template><xsl:template name='p' visibility='private'><p/></xsl:template>");
    assert_eq!(run_xsl(&inner, None), "<p/>");
    // A template rule alone has no visibility.
    assert_eq!(run_xsl(&package("", "<xsl:mode/><xsl:template match='/' visibility='public'/>"), Some("<a/>")), "XTSE0500");
    assert_eq!(run_xsl(&package("", "<xsl:template name='xsl:initial-template' visibility='open'/>"), None), "XTSE0020");
}

#[test]
fn the_initial_mode_is_public_or_final() {
    // Section 2.3.3: a declared mode is private in a package unless it says otherwise or xsl:expose does.
    let rules = "<xsl:template match='/' mode='shut open fixed'>r</xsl:template>";
    let initial = |s: &str, mode: &str| run_xsl_configured(s, Some("<a/>"), |x| x.initial = Initial::Mode { unnamed: false, name: Some(name(mode)), select: None });
    let p = package("", &format!("<xsl:mode name='shut'/><xsl:mode name='open' visibility='public'/><xsl:mode name='fixed' visibility='final'/>{rules}"));
    assert_eq!(initial(&p, "shut"), "XTDE0045");
    assert_eq!(initial(&p, "open"), "r");
    assert_eq!(initial(&p, "fixed"), "r");
    assert_eq!(initial(&p, "nowhere"), "XTDE0045");
    let exposed = package("", &format!("<xsl:mode name='shut'/><xsl:mode name='open'/><xsl:mode name='fixed'/><xsl:expose component='mode' names='open' visibility='public'/>{rules}"));
    assert_eq!(initial(&exposed, "open"), "r");
    assert_eq!(initial(&exposed, "shut"), "XTDE0045");
    // The default mode of the package is an initial mode though private, and is the one used when none is asked for.
    let default = package("default-mode='shut'", &format!("<xsl:mode/><xsl:mode name='shut'/><xsl:mode name='open'/><xsl:mode name='fixed'/>{rules}<xsl:template match='/' mode='#unnamed'>unnamed</xsl:template>"));
    assert_eq!(initial(&default, "shut"), "r");
    assert_eq!(run_xsl(&default, Some("<a/>")), "r");
    assert_eq!(run_xsl_configured(&default, Some("<a/>"), |x| x.initial = Initial::Mode { unnamed: false, name: None, select: None }), "r");
    // The unnamed mode is an initial mode always.
    assert_eq!(run_xsl_configured(&default, Some("<a/>"), |x| x.initial = Initial::Mode { unnamed: true, name: None, select: None }), "unnamed");
    // Where modes need no declaration, one that a template rule names is an initial mode - unless xsl:expose makes it
    // private - and one that only xsl:apply-templates names is not.
    let implicit = "<xsl:template match='/' mode='named'>n<xsl:apply-templates select='*' mode='applied'/></xsl:template>";
    let loose = package("declared-modes='no'", implicit);
    assert_eq!(initial(&loose, "named"), "n");
    assert_eq!(initial(&loose, "applied"), "XTDE0045");
    let hidden = package("declared-modes='no'", &format!("<xsl:expose component='mode' names='*' visibility='private'/>{implicit}"));
    assert_eq!(initial(&hidden, "named"), "XTDE0045");
    let shown = package("declared-modes='no'", &format!("<xsl:expose component='mode' names='*' visibility='public'/>{implicit}"));
    assert_eq!(initial(&shown, "named"), "n");
}

#[test]
fn the_initial_function_is_public_or_final() {
    // Section 2.3.5.
    let body = "<xsl:function name='f:plain'>p</xsl:function><xsl:function name='f:open' visibility='public'>o</xsl:function><xsl:function name='f:fixed' visibility='final'>f</xsl:function><xsl:function name='f:shut' visibility='private'>s</xsl:function>";
    let call = |s: &str, n: &str| run_xsl_configured(s, None, |x| x.initial = Initial::Function { name: f(n), args: Vec::new() });
    let p = package("", body);
    assert_eq!(call(&p, "plain"), "XTDE0041");
    assert_eq!(call(&p, "open"), "o");
    assert_eq!(call(&p, "fixed"), "f");
    assert_eq!(call(&p, "shut"), "XTDE0041");
    let exposed = package("", &format!("{body}<xsl:expose component='function' names='f:plain#0' visibility='public'/>"));
    assert_eq!(call(&exposed, "plain"), "p");
    // An xsl:stylesheet is a package that exposes its templates and modes only (section 3.5.3.1): a function is
    // public when it says so.
    assert_eq!(call(&sheet(body), "plain"), "XTDE0041");
    assert_eq!(call(&sheet(body), "open"), "o");
}

#[test]
fn modes_are_declared_where_declared_modes_says_so() {
    // Section 3.5.4.1: yes by default on xsl:package.
    let rule = "<xsl:mode/><xsl:template match='/' mode='m'>r</xsl:template>";
    assert_eq!(run_xsl(&package("", rule), Some("<a/>")), "XTSE3085");
    assert_eq!(run_xsl(&package("declared-modes='yes'", rule), Some("<a/>")), "XTSE3085");
    assert_eq!(run_xsl(&package("declared-modes='no'", rule), Some("<a/>")), "");
    assert_eq!(run_xsl(&package("", &format!("<xsl:mode name='m'/>{rule}")), Some("<a/>")), "");
    assert_eq!(run_xsl(&package("declared-modes='maybe'", rule), Some("<a/>")), "XTSE0020");
    // xsl:apply-templates and default-mode refer to a mode too.
    let applied = "<xsl:mode/><xsl:template match='/'><xsl:apply-templates select='*' mode='m'/></xsl:template>";
    assert_eq!(run_xsl(&package("", applied), Some("<a/>")), "XTSE3085");
    assert_eq!(run_xsl(&package("declared-modes='no'", applied), Some("<a/>")), "");
    assert_eq!(run_xsl(&package("default-mode='m'", "<xsl:mode/>"), Some("<a/>")), "XTSE3085");
    assert_eq!(run_xsl(&package("default-mode='m'", "<xsl:mode name='m'/>"), Some("<a>t</a>")), "t");
    // The unnamed mode is declared too where it is used: by a template rule or an xsl:apply-templates with no mode.
    assert_eq!(run_xsl(&package("", "<xsl:template match='/'>x</xsl:template>"), Some("<a/>")), "XTSE3085");
    assert_eq!(run_xsl(&package("", "<xsl:template name='xsl:initial-template' visibility='public'><xsl:apply-templates select='1'/></xsl:template>"), None), "XTSE3085");
    assert_eq!(run_xsl(&package("", "<xsl:mode name='m'/><xsl:template match='/' mode='m #unnamed'>x</xsl:template>"), Some("<a/>")), "XTSE3085");
    assert_eq!(run_xsl(&package("", MAIN), None), "<ok/>");
    // A default-mode attribute refers to its mode wherever it stands.
    assert_eq!(run_xsl(&package("", &format!("{MAIN}<xsl:variable name='v' default-mode='m' select='1'/>")), None), "XTSE3085");
    assert_eq!(run_xsl(&package("", "<xsl:template name='xsl:initial-template' visibility='public'><e xsl:default-mode='m'/></xsl:template>"), None), "XTSE3085");
    assert_eq!(run_xsl(&package("", &format!("{MAIN}<xsl:variable name='v' default-mode='m' select='1' use-when='false()'/>")), None), "<ok/>");
    // xsl:stylesheet asks for no declaration.
    assert_eq!(run_xsl(&sheet(rule), Some("<a/>")), "");
}

#[test]
fn expose_selects_components_by_name() {
    assert_eq!(exposing(""), "<ok/>");
    assert_eq!(exposing("<xsl:expose component='template' names='t1 f:t2' visibility='public'/>"), "<ok/>");
    assert_eq!(exposing("<xsl:expose component='variable' names='v1 Q{urn:f}v2' visibility='final'/>"), "<ok/>");
    assert_eq!(exposing("<xsl:expose component='function' names='f:f1#0 f:f1#1' visibility='public'/>"), "<ok/>");
    assert_eq!(exposing("<xsl:expose component='attribute-set' names='a1' visibility='public'/>"), "<ok/>");
    assert_eq!(exposing("<xsl:expose component='mode' names='m1 f:m2' visibility='final'/>"), "<ok/>");
    assert_eq!(exposing("<xsl:expose component='*' names='*' visibility='public'/>"), "<ok/>");
    assert_eq!(exposing("<xsl:expose component='variable' names='f:* *:v1 Q{}*' visibility='public'/>"), "<ok/>");
    // XTSE3020: a name that is no component of the package - a wildcard may match nothing.
    assert_eq!(exposing("<xsl:expose component='template' names='t3' visibility='public'/>"), "XTSE3020");
    assert_eq!(exposing("<xsl:expose component='variable' names='t1' visibility='public'/>"), "XTSE3020");
    assert_eq!(exposing("<xsl:expose component='function' names='f:f1#2' visibility='public'/>"), "XTSE3020");
    assert_eq!(exposing("<xsl:expose component='variable' names='Q{urn:none}*' visibility='public'/>"), "<ok/>");
    // A function is named with its arity, and nothing else is.
    assert_eq!(exposing("<xsl:expose component='function' names='f:f1' visibility='public'/>"), "XTSE3020");
    assert_eq!(exposing("<xsl:expose component='template' names='t1#0' visibility='public'/>"), "XTSE3020");
    // XTSE3022: all the kinds are selected by wildcards only.
    assert_eq!(exposing("<xsl:expose component='*' names='f:f1#1 t1' visibility='public'/>"), "XTSE3022");
    assert_eq!(exposing("<xsl:expose component='*' names='* t1' visibility='public'/>"), "XTSE3022");
    assert_eq!(exposing("<xsl:expose component='*' names='*:t1 f:* Q{}*' visibility='public'/>"), "<ok/>");
    // XTSE0020: no name test, a prefix that is not declared, a component or visibility that is none.
    assert_eq!(exposing("<xsl:expose component='variable' names='v1#x' visibility='public'/>"), "XTSE0020");
    assert_eq!(exposing("<xsl:expose component='variable' names='none:*' visibility='public'/>"), "XTSE0020");
    assert_eq!(exposing("<xsl:expose component='variable' names='none:v' visibility='public'/>"), "XTSE0020");
    assert_eq!(exposing("<xsl:expose component='key' names='*' visibility='public'/>"), "XTSE0020");
    assert_eq!(exposing("<xsl:expose component='variable' names='*' visibility='hidden'/>"), "XTSE0020");
    assert_eq!(exposing("<xsl:expose component='variable' names='*'/>"), "XTSE0010");
}

#[test]
fn expose_agrees_with_the_declaration() {
    // Section 3.5.3.1: XTSE3010 where an explicit name is given a visibility the declaration's does not allow; a
    // wildcard that would do so is not applied.
    let run = |decl: &str, expose: &str| run_xsl(&package("", &format!("{decl}{MAIN}{expose}")), None);
    let t = |visibility: &str| format!("<xsl:template name='t' visibility='{visibility}'/>");
    let e = |names: &str, visibility: &str| format!("<xsl:expose component='template' names='{names}' visibility='{visibility}'/>");
    assert_eq!(run(&t("private"), &e("t", "public")), "XTSE3010");
    assert_eq!(run(&t("private"), &e("t", "final")), "XTSE3010");
    assert_eq!(run(&t("private"), &e("t", "private")), "<ok/>");
    assert_eq!(run(&t("final"), &e("t", "public")), "XTSE3010");
    assert_eq!(run(&t("final"), &e("t", "private")), "<ok/>");
    assert_eq!(run(&t("public"), &e("t", "final")), "<ok/>");
    assert_eq!(run(&t("public"), &e("t", "private")), "<ok/>");
    assert_eq!(run(&t("private"), &e("*", "public")), "<ok/>");
    assert_eq!(run(&t("final"), &e("*:t", "public")), "<ok/>");
    // XTSE3025: only what is declared abstract becomes abstract. A wildcard does not reach a declaration that has a
    // visibility; one that has none it would make abstract.
    assert_eq!(run(&t("public"), &e("*", "abstract")), "<ok/>");
    assert_eq!(run(&t("public"), &e("*:t", "abstract")), "<ok/>");
    assert_eq!(run(&t("public"), &e("t", "abstract")), "XTSE3010");
    assert_eq!(run("<xsl:template name='t'/>", &e("t", "abstract")), "XTSE3025");
    assert_eq!(run("<xsl:template name='t'/>", &e("*", "abstract")), "XTSE3025");
    assert_eq!(run("<xsl:template name='t'/>", &e("*:t", "abstract")), "XTSE3025");
    assert_eq!(run("<xsl:mode name='m'/>", "<xsl:expose component='mode' names='m' visibility='abstract'/>"), "XTSE3025");
    // An xsl:param is public, and no xsl:expose matches it: a name is an error, a wildcard nothing.
    assert_eq!(run("<xsl:param name='p' select='1'/>", "<xsl:expose component='variable' names='p' visibility='private'/>"), "XTSE3020");
    assert_eq!(run("<xsl:param name='p' select='1'/>", "<xsl:expose component='variable' names='*' visibility='private'/>"), "<ok/>");
    // The component's own error comes before a name that matches nothing.
    assert_eq!(run(&t("private"), &format!("{}{}", e("none", "public"), e("t", "public"))), "XTSE3010");
}

#[test]
fn the_last_and_most_exact_expose_wins() {
    // Section 3.5.3.1: a name before a partial wildcard before "*", and among equals the last.
    let body = "<xsl:template name='t'><t/></xsl:template>";
    let call = |exposes: &str| run_xsl_configured(&package("", &format!("{body}{exposes}")), None, |x| x.initial = Initial::Template(name("t")));
    let e = |names: &str, visibility: &str| format!("<xsl:expose component='template' names='{names}' visibility='{visibility}'/>");
    assert_eq!(call(&e("*", "public")), "<t/>");
    assert_eq!(call(&format!("{}{}", e("t", "public"), e("*", "private"))), "<t/>");
    assert_eq!(call(&format!("{}{}", e("*:t", "public"), e("*", "private"))), "<t/>");
    assert_eq!(call(&format!("{}{}", e("t", "private"), e("*:t", "public"))), "XTDE0040");
    assert_eq!(call(&format!("{}{}", e("*", "public"), e("*", "private"))), "XTDE0040");
    assert_eq!(call(&format!("{}{}", e("*", "private"), e("*", "public"))), "<t/>");
    // component='*' and a kind weigh the same.
    assert_eq!(call(&format!("{}<xsl:expose component='*' names='*' visibility='public'/>", e("*", "private"))), "<t/>");
    assert_eq!(call(&format!("<xsl:expose component='*' names='*:t' visibility='public'/>{}", e("*", "private"))), "<t/>");
    // The declaration's own visibility stands against a wildcard.
    let private = "<xsl:template name='t' visibility='private'><t/></xsl:template>";
    assert_eq!(run_xsl_configured(&package("", &format!("{private}{}", e("*", "public"))), None, |x| x.initial = Initial::Template(name("t"))), "XTDE0040");
}

#[test]
fn an_abstract_component_has_no_body_and_no_place_at_the_top() {
    // Section 3.5.3.3: the package the transformation runs has no abstract component.
    let run = |decl: &str| run_xsl(&package("", &format!("{decl}{MAIN}")), None);
    assert_eq!(run("<xsl:template name='t' visibility='abstract'/>"), "XTSE3080");
    assert_eq!(run("<xsl:template name='t' visibility='abstract'><xsl:param name='p'/></xsl:template>"), "XTSE3080");
    assert_eq!(run("<xsl:function name='f:a' visibility='abstract'><xsl:param name='p'/></xsl:function>"), "XTSE3080");
    assert_eq!(run("<xsl:variable name='v' visibility='abstract'/>"), "XTSE3080");
    assert_eq!(run("<xsl:attribute-set name='s' visibility='abstract'/>"), "XTSE3080");
    assert_eq!(run_xsl(&sheet("<xsl:template name='t' visibility='abstract'/>"), Some("<a/>")), "XTSE3080");
    // Sections 9.1, 10.1, 10.2.2 and 10.3.4.
    assert_eq!(run("<xsl:template name='t' visibility='abstract'><x/></xsl:template>"), "XTSE0010");
    assert_eq!(run("<xsl:mode/><xsl:template name='t' match='a' visibility='abstract'/>"), "XTSE0010");
    assert_eq!(run("<xsl:function name='f:a' visibility='abstract'><x/></xsl:function>"), "XTSE0010");
    assert_eq!(run("<xsl:variable name='v' visibility='abstract' select='1'/>"), "XTSE0010");
    assert_eq!(run("<xsl:variable name='v' visibility='abstract'>1</xsl:variable>"), "XTSE0010");
    assert_eq!(run("<xsl:attribute-set name='s' visibility='abstract'><xsl:attribute name='a'/></xsl:attribute-set>"), "XTSE0010");
    assert_eq!(run("<xsl:attribute-set name='s'/><xsl:attribute-set name='s' visibility='abstract' use-attribute-sets='s'/>"), "XTSE0010");
    assert_eq!(run("<xsl:mode name='m' visibility='abstract'/>"), "XTSE0020");
}

#[test]
fn an_attribute_set_has_one_visibility() {
    // Section 10.2.2: on every declaration of the set, with the same value, or on none.
    let run = |a: &str, b: &str| run_xsl(&package("", &format!("<xsl:attribute-set name='s' {a}/><xsl:attribute-set name='s' {b}/>{MAIN}")), None);
    assert_eq!(run("", ""), "<ok/>");
    assert_eq!(run("visibility='public'", "visibility='public'"), "<ok/>");
    assert_eq!(run("visibility='public'", ""), "XTSE0010");
    assert_eq!(run("visibility='public'", "visibility='final'"), "XTSE0010");
    assert_eq!(run("visibility='none'", "visibility='none'"), "XTSE0020");
}
