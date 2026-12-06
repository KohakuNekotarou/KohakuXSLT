//! The tests of stylesheet modules (XSLT 3.0 sections 3.11, 6.8): xsl:include, xsl:import, import precedence and
//! xsl:apply-imports - M3b Task 1. The modules are prepared documents (test_helpers::module_options).

use super::test_helpers::{XSL, run_modules};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' exclude-result-prefixes='f'>{body}</xsl:stylesheet>")
}

const MAIN: &str = "<xsl:template name='xsl:initial-template'>";

#[test]
fn include_is_the_same_level() {
    let a = sheet("<xsl:variable name='g' select='1'/><xsl:template name='t'>t</xsl:template>");
    assert_eq!(run_modules(&sheet(&format!("<xsl:include href='a.xsl'/>{MAIN}<xsl:value-of select='$g'/><xsl:call-template name='t'/></xsl:template>")), &[("a.xsl", &a)], None, false), "1t");
    // An included module's declarations have the importing module's precedence: two templates of one name clash.
    assert_eq!(run_modules(&sheet(&format!("<xsl:include href='a.xsl'/>{MAIN}</xsl:template><xsl:template name='t'>u</xsl:template>")), &[("a.xsl", &a)], None, false), "XTSE0660");
    // Modules are found relative to the including module (b.xsl under sub/).
    let sub_a = sheet("<xsl:include href='b.xsl'/>");
    let sub_b = sheet("<xsl:template name='t'>deep</xsl:template>");
    assert_eq!(run_modules(&sheet(&format!("<xsl:include href='sub/a.xsl'/>{MAIN}<xsl:call-template name='t'/></xsl:template>")), &[("sub/a.xsl", &sub_a), ("sub/b.xsl", &sub_b)], None, false), "deep");
}

#[test]
fn import_precedence() {
    // The importing module's declarations win over the imported ones, whatever the priority.
    let a = sheet("<xsl:variable name='g' select=\"'a'\"/><xsl:template name='t'>a</xsl:template><xsl:template match='doc' priority='5'>a</xsl:template><xsl:function name='f:f'>a</xsl:function>");
    let main = sheet(&format!("<xsl:import href='a.xsl'/><xsl:variable name='g' select=\"'m'\"/><xsl:template name='t'>m</xsl:template><xsl:template match='doc'>m</xsl:template><xsl:function name='f:f'>m</xsl:function>{MAIN}<xsl:value-of select='$g, f:f()'/><xsl:call-template name='t'/><xsl:apply-templates select='/'/></xsl:template>"));
    assert_eq!(run_modules(&main, &[("a.xsl", &a)], Some("<doc/>"), false), "m mmm");
    // D, B, E, C, A: of B (imports D) and C (imports E), imported in that order by A, C is stronger than B.
    let b = sheet("<xsl:import href='d.xsl'/><xsl:template name='t'>b</xsl:template>");
    let c = sheet("<xsl:import href='e.xsl'/><xsl:template name='t'>c</xsl:template>");
    let d = sheet("<xsl:template name='t'>d</xsl:template>");
    let e = sheet("<xsl:template name='t'>e</xsl:template>");
    let a2 = sheet(&format!("<xsl:import href='b.xsl'/><xsl:import href='c.xsl'/>{MAIN}<xsl:call-template name='t'/></xsl:template>"));
    assert_eq!(run_modules(&a2, &[("b.xsl", &b), ("c.xsl", &c), ("d.xsl", &d), ("e.xsl", &e)], None, false), "c");
    // The initial template too is the one of the highest precedence (xslt30-test higher-order-functions-003).
    let a3 = sheet("<xsl:template name='xsl:initial-template'>a</xsl:template>");
    assert_eq!(run_modules(&sheet(&format!("<xsl:import href='a.xsl'/>{MAIN}m</xsl:template>")), &[("a.xsl", &a3)], None, false), "m");
}

#[test]
fn apply_imports_and_next_match() {
    let a = sheet("<xsl:template match='doc'>a</xsl:template>");
    let main = |body: &str| sheet(&format!("<xsl:import href='a.xsl'/><xsl:template match='doc'>[{body}]</xsl:template>"));
    assert_eq!(run_modules(&main("<xsl:apply-imports/>"), &[("a.xsl", &a)], Some("<doc>x</doc>"), false), "[a]");
    assert_eq!(run_modules(&main("<xsl:next-match/>"), &[("a.xsl", &a)], Some("<doc>x</doc>"), false), "[a]");
    // Review Focus 2: apply-imports looks only into the level the current rule is in: b's rule (stronger than a's)
    // finds nothing it imports, so the built-in rule copies the text.
    let b = sheet("<xsl:template match='doc'><b><xsl:apply-imports/></b></xsl:template>");
    let two = sheet("<xsl:import href='a.xsl'/><xsl:import href='b.xsl'/>");
    assert_eq!(run_modules(&two, &[("a.xsl", &a), ("b.xsl", &b)], Some("<doc>x</doc>"), false), "<b>x</b>");
    // A rule of an included module is in the including level: its apply-imports reaches what that level imports.
    let inc = sheet("<xsl:template match='doc'>(<xsl:apply-imports/>)</xsl:template>");
    let level = sheet("<xsl:import href='a.xsl'/><xsl:include href='inc.xsl'/>");
    assert_eq!(run_modules(&level, &[("a.xsl", &a), ("inc.xsl", &inc)], Some("<doc>x</doc>"), false), "(a)");
    assert_eq!(run_modules(&sheet("<xsl:template match='/'><xsl:for-each select='*'><xsl:apply-imports/></xsl:for-each></xsl:template>"), &[], Some("<doc/>"), false), "XTDE0560");
}

#[test]
fn simplified_modules() {
    // A simplified stylesheet module included or imported is a template rule match="/" (section 3.8).
    let lre = format!("<out xsl:version='3.0' xmlns:xsl='{XSL}'><xsl:value-of select='.'/></out>");
    assert_eq!(run_modules(&sheet("<xsl:include href='s.xsl'/>"), &[("s.xsl", &lre)], Some("<doc>x</doc>"), false), "<out>x</out>");
    assert_eq!(run_modules(&sheet("<xsl:import href='s.xsl'/><xsl:template match='/'>[<xsl:apply-imports/>]</xsl:template>"), &[("s.xsl", &lre)], Some("<doc>x</doc>"), false), "[<out>x</out>]");
}

#[test]
fn output_definitions_merge() {
    let a = sheet("<xsl:output indent='yes' omit-xml-declaration='no'/>");
    let main = sheet(&format!("<xsl:import href='a.xsl'/><xsl:output omit-xml-declaration='yes'/>{MAIN}<out><b/></out></xsl:template>"));
    assert_eq!(run_modules(&main, &[("a.xsl", &a)], None, true), "<out>\n  <b/>\n</out>");
}

#[test]
fn module_errors() {
    // Review Focus 1: an include or import not at the top level; a module that includes or imports itself; one that
    // cannot be read or is not a stylesheet.
    let m = |body: &str, modules: &[(&str, &str)]| run_modules(&sheet(body), modules, None, false);
    assert_eq!(m(&format!("{MAIN}<xsl:include href='a.xsl'/></xsl:template>"), &[]), "XTSE0170");
    assert_eq!(m(&format!("{MAIN}<xsl:import href='a.xsl'/></xsl:template>"), &[]), "XTSE0190");
    let self_include = sheet("<xsl:include href='a.xsl'/>");
    assert_eq!(m(&format!("<xsl:include href='a.xsl'/>{MAIN}</xsl:template>"), &[("a.xsl", &self_include)]), "XTSE0180");
    let back = sheet("<xsl:import href='main.xsl'/>");
    assert_eq!(m(&format!("<xsl:import href='a.xsl'/>{MAIN}</xsl:template>"), &[("a.xsl", &back)]), "XTSE0210");
    assert_eq!(m(&format!("<xsl:include href='none.xsl'/>{MAIN}</xsl:template>"), &[]), "XTSE0165");
    assert_eq!(m(&format!("<xsl:include href='data.xml'/>{MAIN}</xsl:template>"), &[("data.xml", "<doc/>")]), "XTSE0165");
}

#[test]
fn output_definitions_conflict() {
    // XTSE1560: two xsl:output of one output definition at the same import precedence give an attribute different
    // values, unless one of higher precedence gives it too; a named definition is not the unnamed one; XTSE1570 for
    // a method that is not an EQName or no method of this processor.
    let run = |body: &str, modules: &[(&str, &str)]| run_modules(&sheet(&format!("{body}{MAIN}<out><b/></out></xsl:template>")), modules, None, true);
    assert_eq!(run("<xsl:output indent='no'/><xsl:output indent='yes'/>", &[]), "XTSE1560");
    assert_eq!(run("<xsl:output indent='yes' omit-xml-declaration='yes'/><xsl:output indent='true'/>", &[]), "<out>\n  <b/>\n</out>");
    let b = sheet("<xsl:output indent='yes'/>");
    assert_eq!(run("<xsl:output indent='no'/><xsl:include href='b.xsl'/>", &[("b.xsl", &b)]), "XTSE1560");
    let clash = sheet("<xsl:output indent='yes'/><xsl:output indent='no'/>");
    assert_eq!(run("<xsl:import href='a.xsl'/><xsl:output indent='yes' omit-xml-declaration='yes'/>", &[("a.xsl", &clash)]), "<out>\n  <b/>\n</out>");
    assert_eq!(run("<xsl:output name='o' method='text'/><xsl:output omit-xml-declaration='yes'/>", &[]), "<out><b/></out>");
    assert_eq!(run("<xsl:output name='o' indent='no'/><xsl:output name='o' indent='yes'/>", &[]), "XTSE1560");
    assert_eq!(run("<xsl:output method='your::xml'/>", &[]), "XTSE1570");
    assert_eq!(run("<xsl:output method='bogus'/>", &[]), "XTSE1570");
}

#[test]
fn input_type_annotations_agree() {
    // XTSE0265: one module says strip and another preserve.
    let root = |value: &str, body: &str| format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' input-type-annotations='{value}'>{body}</xsl:stylesheet>");
    let main = root("strip", &format!("<xsl:include href='a.xsl'/>{MAIN}ok</xsl:template>"));
    assert_eq!(run_modules(&main, &[("a.xsl", &root("preserve", ""))], None, false), "XTSE0265");
    assert_eq!(run_modules(&main, &[("a.xsl", &root("unspecified", ""))], None, false), "ok");
}

#[test]
fn output_parameter_document() {
    // Section 26: parameter-document names an output:serialization-parameters document, read with the stylesheet
    // (relative to the xsl:output's base URI); its parameters take precedence over the declaration's attributes,
    // cdata-section-elements joining. A document that cannot be found is ignored; one that is not a parameter
    // document is a serialization error (SEPM0017).
    const OUT: &str = "http://www.w3.org/2010/xslt-xquery-serialization";
    let params = format!("<output:serialization-parameters xmlns:output='{OUT}'><output:use-character-maps><output:character-map character='a' map-string='AAA'/></output:use-character-maps><output:omit-xml-declaration value='yes'/><output:cdata-section-elements value='c'/></output:serialization-parameters>");
    let run = |output: &str, body: &str| run_modules(&sheet(&format!("{output}{MAIN}{body}</xsl:template>")), &[("p/params.xml", &params), ("wrong.xml", "<serialization-parameters/>")], None, true);
    assert_eq!(run("<xsl:output parameter-document='p/params.xml' omit-xml-declaration='no'/>", "<test>a</test>"), "<test>AAA</test>");
    assert_eq!(run("<xsl:output parameter-document='p/params.xml' cdata-section-elements='b'/>", "<t><b>x</b><c>y</c></t>"), "<t><b><![CDATA[x]]></b><c><![CDATA[y]]></c></t>");
    assert_eq!(run("<xsl:output parameter-document='none.xml' omit-xml-declaration='yes'/>", "<test>a</test>"), "<test>a</test>");
    assert_eq!(run("<xsl:output parameter-document='wrong.xml'/>", "<test>a</test>"), "SEPM0017");
}

#[test]
fn a_higher_precedence_settles_two_of_one_name() {
    // Two of one name at one import precedence are no error when another of that name has a higher one (XTSE0630,
    // XTSE0660, XTSE0770).
    let g = sheet("<xsl:variable name='g' select='1'/><xsl:variable name='g' select='2'/>");
    let t = sheet("<xsl:template name='t'>1</xsl:template><xsl:template name='t'>2</xsl:template>");
    let f = sheet("<xsl:function name='f:f'>1</xsl:function><xsl:function name='f:f'>2</xsl:function>");
    let main = sheet(&format!("<xsl:import href='g.xsl'/><xsl:import href='t.xsl'/><xsl:import href='f.xsl'/><xsl:variable name='g' select=\"'m'\"/><xsl:template name='t'>m</xsl:template><xsl:function name='f:f'>m</xsl:function>{MAIN}<xsl:value-of select='$g, f:f()'/><xsl:call-template name='t'/></xsl:template>"));
    assert_eq!(run_modules(&main, &[("g.xsl", &g), ("t.xsl", &t), ("f.xsl", &f)], None, false), "m mm");
    // Without it they are.
    for (module, code) in [(&g, "XTSE0630"), (&t, "XTSE0660"), (&f, "XTSE0770")] {
        assert_eq!(run_modules(&sheet(&format!("<xsl:import href='m.xsl'/>{MAIN}</xsl:template>")), &[("m.xsl", module.as_str())], None, false), code);
    }
}
