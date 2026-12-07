//! Modes, built-in template rules and patterns (XSLT 3.0 sections 5.5, 6.4, 6.5, 6.6, 6.7) - M3b Task 3. The
//! expectations are the specification's and xslt30-test's (mode, match, built-in-templates, error).

use super::eval::Initial;
use super::test_helpers::{XSL, run_modules, run_options, run_xsl, run_xsl_configured, run_xsl_messages};
use crate::xdm::item::QNameValue;

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs'>{body}</xsl:stylesheet>")
}

fn name(local: &str) -> QNameValue {
    QNameValue { prefix: String::new(), uri: String::new(), local: local.to_owned() }
}

const SOURCE: &str = "<doc a='1'><p>t<b>u</b></p></doc>";
const RULES: &str = "<xsl:template match='b'><B/></xsl:template><xsl:template match='@a'><A v='{.}'/></xsl:template>";

#[test]
fn the_six_built_in_rule_sets() {
    // Section 6.7: the same document and rules, each on-no-match of the unnamed mode.
    let run = |on: &str| run_xsl(&sheet(&format!("<xsl:mode on-no-match='{on}'/>{RULES}")), Some(SOURCE));
    assert_eq!(run("text-only-copy"), "t<B/>");
    assert_eq!(run(" text-only-copy "), "t<B/>");
    // shallow-copy passes the attributes through the rules too, then the children.
    assert_eq!(run("shallow-copy"), "<doc><A v=\"1\"/><p>t<B/></p></doc>");
    // deep-copy copies a subtree without looking at the rules inside it.
    assert_eq!(run("deep-copy"), "<doc a=\"1\"><p>t<b>u</b></p></doc>");
    assert_eq!(run("shallow-skip"), "<A v=\"1\"/><B/>");
    assert_eq!(run("deep-skip"), "");
    assert_eq!(run("fail"), "XTDE0555");
    assert_eq!(run("copy"), "XTSE0020");
    // Items that are not nodes: shallow-copy and deep-copy give them back, the skips drop them, arrays' members are
    // processed by shallow-skip (section 6.7.5).
    let items = |on: &str| {
        let body = "<xsl:variable name='r' as='item()*'><xsl:apply-templates select=\"1, 'a', [2, 3]\"/></xsl:variable><xsl:value-of select=\"$r ! (if (. instance of array(*)) then 'A' else string(.))\"/>";
        run_xsl(&sheet(&format!("<xsl:mode on-no-match='{on}'/><xsl:template name='xsl:initial-template'>{body}</xsl:template>")), None)
    };
    assert_eq!(items("shallow-copy"), "1 a A");
    assert_eq!(items("deep-copy"), "1 a A");
    assert_eq!(items("deep-skip"), "");
    assert_eq!(items("shallow-skip"), "");
    assert_eq!(items("text-only-copy"), "1 a 2 3");
    assert_eq!(items("fail"), "XTDE0555");
    // next-match falls back to the built-in rule of the mode.
    let next = sheet("<xsl:mode on-no-match='fail'/><xsl:template match='b'><xsl:next-match/></xsl:template>");
    assert_eq!(run_xsl(&next, Some("<b/>")), "XTDE0555");
}

#[test]
fn named_modes_and_their_declarations() {
    // A named mode's on-no-match; #all reaches the modes xsl:mode declares.
    let named = sheet(&format!("<xsl:mode name='m' on-no-match='shallow-copy'/>{RULES}<xsl:template match='/'><xsl:apply-templates mode='m'/></xsl:template><xsl:template match='p' mode='#all'><P/></xsl:template>"));
    assert_eq!(run_xsl(&named, Some(SOURCE)), "<doc a=\"1\"><P/></doc>");
    // Several declarations of one mode combine (section 6.6.1); one attribute given two values at the same import
    // precedence is XTSE0545, unless a declaration of higher precedence gives it.
    let both = sheet(&format!("<xsl:mode on-no-match='deep-skip'/><xsl:mode on-multiple-match='fail'/><xsl:mode on-no-match='deep-skip'/>{RULES}"));
    assert_eq!(run_xsl(&both, Some(SOURCE)), "");
    assert_eq!(run_xsl(&sheet("<xsl:mode on-no-match='deep-skip'/><xsl:mode on-no-match='shallow-copy'/>"), Some(SOURCE)), "XTSE0545");
    assert_eq!(run_xsl(&sheet("<xsl:mode name='m' on-multiple-match='fail'/><xsl:mode name='m' on-multiple-match='use-last'/>"), Some(SOURCE)), "XTSE0545");
    let low = sheet("<xsl:mode on-no-match='deep-skip'/><xsl:mode on-no-match='shallow-skip'/>");
    let high = sheet(&format!("<xsl:import href='low.xsl'/><xsl:mode on-no-match='deep-copy'/>{RULES}"));
    assert_eq!(run_modules(&high, &[("low.xsl", &low)], Some(SOURCE), false), "<doc a=\"1\"><p>t<b>u</b></p></doc>");
    // The attributes' values (XTSE0020); the unnamed mode is private; xsl:mode is empty.
    for bad in ["on-multiple-match='first'", "typed='maybe'", "streamable='perhaps'", "warning-on-no-match='often'", "visibility='public'", "visibility='abstract'"] {
        assert_eq!(run_xsl(&sheet(&format!("<xsl:mode {bad}/>")), Some(SOURCE)), "XTSE0020", "{bad}");
    }
    assert_eq!(run_xsl(&sheet("<xsl:mode name='m' visibility='final'/>"), Some(SOURCE)), "tu");
    assert_eq!(run_xsl(&sheet("<xsl:mode><xsl:fallback/></xsl:mode>"), Some(SOURCE)), "XTSE0260");
    // Streaming is asked for and not done (section 27.5); the warnings are the processor's to give or not.
    assert_eq!(run_xsl(&sheet(&format!("<xsl:mode streamable='yes' warning-on-no-match='yes' warning-on-multiple-match='no'/>{RULES}")), Some(SOURCE)), "t<B/>");
    // use-accumulators names declared accumulators (XTSE3300); #all and none are always right.
    assert_eq!(run_xsl(&sheet(&format!("<xsl:mode use-accumulators='#all'/>{RULES}")), Some(SOURCE)), "t<B/>");
    assert_eq!(run_xsl(&sheet(&format!("<xsl:mode use-accumulators=''/>{RULES}")), Some(SOURCE)), "t<B/>");
    assert_eq!(run_xsl(&sheet("<xsl:mode use-accumulators='a'/>"), Some(SOURCE)), "XTSE3300");
    assert_eq!(run_xsl(&sheet("<xsl:mode use-accumulators='#all a'/>"), Some(SOURCE)), "XTSE3300");
}

#[test]
fn several_rules_matching() {
    // Section 6.4: on-multiple-match="fail" is XTDE0540 when two rules of the same import precedence and priority
    // match; not when their priorities differ, and not for two alternatives of one rule.
    let rules = |mode: &str, first: &str, second: &str| {
        run_xsl(&sheet(&format!("{mode}<xsl:template match='{first}'>1</xsl:template><xsl:template match='{second}'>2</xsl:template>")), Some("<p><b/></p>"))
    };
    assert_eq!(rules("<xsl:mode on-multiple-match='fail'/>", "b[1]", "p/b"), "XTDE0540");
    assert_eq!(rules("", "b[1]", "p/b"), "2");
    assert_eq!(rules("<xsl:mode on-multiple-match='use-last'/>", "b[1]", "p/b"), "2");
    assert_eq!(rules("<xsl:mode on-multiple-match='fail'/>", "b", "p/b"), "2");
    assert_eq!(rules("<xsl:mode on-multiple-match='fail'/>", "b[1] | p/b", "x"), "1");
    // Section 6.5: the outer parentheses are stripped, and the alternatives are rules of their own.
    assert_eq!(rules("<xsl:mode on-multiple-match='fail'/>", "b", "(b|c)"), "XTDE0540");
}

#[test]
fn typed_modes() {
    // Section 6.6.3: this processor's nodes are all untyped. typed="no" asks for that; yes, strict and lax are
    // XTTE3100 when an element or attribute is selected; strict, XTSE3105 for a rule whose first step names an element.
    let typed = |value: &str, rules: &str| run_xsl(&sheet(&format!("<xsl:mode typed='{value}'/>{rules}")), Some(SOURCE));
    assert_eq!(typed("no", RULES), "t<B/>");
    assert_eq!(typed(" false ", RULES), "t<B/>");
    assert_eq!(typed("unspecified", RULES), "t<B/>");
    assert_eq!(typed("yes", ""), "XTTE3100");
    assert_eq!(typed("lax", RULES), "XTTE3100");
    assert_eq!(typed("strict", RULES), "XTSE3105");
    assert_eq!(typed("strict", "<xsl:template match='/'>d</xsl:template>"), "d");
}

#[test]
fn initial_modes() {
    // Sections 2.3.3 and 3.5: xsl:stylesheet is a package that exposes its modes as public, so a named mode is an
    // initial mode unless it is declared private; one with no xsl:mode when a template rule names it.
    let s = sheet("<xsl:mode name='open' visibility='public' on-no-match='deep-copy'/><xsl:mode name='declared' on-no-match='deep-copy'/><xsl:mode name='closed' visibility='private'/><xsl:template match='b' mode='used closed'>u</xsl:template><xsl:template match='/'><xsl:apply-templates mode='applied'/></xsl:template>");
    let doc = Some("<b/>");
    let initial = |mode: &str| run_xsl_configured(&s, doc, |t| t.initial = Initial::Mode { unnamed: false, name: Some(name(mode)), select: None });
    assert_eq!(initial("open"), "<b/>");
    assert_eq!(initial("declared"), "<b/>");
    assert_eq!(initial("used"), "u");
    assert_eq!(initial("closed"), "XTDE0045");
    assert_eq!(initial("applied"), "XTDE0045");
    assert_eq!(initial("nowhere"), "XTDE0045");
}

#[test]
fn patterns_through_their_equivalent_expression() {
    // Section 5.5.3: a selection pattern matches the nodes root(.)//(EE) selects.
    let one = |declarations: &str, pattern: &str, source: &str| {
        run_xsl(&sheet(&format!("{declarations}<xsl:template match=\"{pattern}\"><M n='{{name()}}'/></xsl:template>")), Some(source))
    };
    let two_b = "<doc><b/><c><b/></c></doc>";
    assert_eq!(one("<xsl:variable name='v' select='//b'/>", "$v", two_b), "<M n=\"b\"/><M n=\"b\"/>");
    assert_eq!(one("<xsl:variable name='v' select='/doc/c'/>", "$v//b", two_b), "<M n=\"b\"/>");
    assert_eq!(one("<xsl:variable name='v' select='/doc/c'/>", "$v[1]/b", two_b), "<M n=\"b\"/>");
    assert_eq!(one("", "id('i')", "<doc><b xml:id='h'/><c xml:id='i'/></doc>"), "<M n=\"c\"/>");
    assert_eq!(one("", "element-with-id('i')", "<doc><b xml:id='h'/><c xml:id='i'/></doc>"), "<M n=\"c\"/>");
    assert_eq!(one("", "root()", two_b), "<M n=\"\"/>");
    assert_eq!(one("", "(b|c)[1]", "<doc><c/><b/><c/></doc>"), "<M n=\"c\"/>");
    assert_eq!(one("", "* except doc", "<doc><b/><c/></doc>"), "<M n=\"b\"/><M n=\"c\"/>");
    // (Each node of the tree in turn the context of EE: both operands select the node from one context.)
    assert_eq!(one("", "c/* intersect */b", two_b), "<M n=\"b\"/>");
    assert_eq!(one("", "b intersect c/*", two_b), "");
    assert_eq!(one("", "self::b", two_b), "<M n=\"b\"/><M n=\"b\"/>");
    assert_eq!(one("", "c//self::b", two_b), "<M n=\"b\"/>");
    assert_eq!(one("", "c/descendant-or-self::b", two_b), "<M n=\"b\"/>");
    assert_eq!(one("", "doc/descendant::b[1]", two_b), "<M n=\"b\"/>");
    assert_eq!(one("", "doc/(c|x)/b", two_b), "<M n=\"b\"/>");
    // current() in a pattern is the item being matched.
    assert_eq!(one("<xsl:variable name='v' select='/doc/c'/>", "$v//b[. is current()]", two_b), "<M n=\"b\"/>");
    // A parentless element: the first step of a relative path is child-or-top.
    let parentless = sheet("<xsl:variable name='e' as='element()'><b/></xsl:variable><xsl:template name='xsl:initial-template'><xsl:apply-templates select='$e'/></xsl:template><xsl:template match='(b)[1]'>m</xsl:template>");
    assert_eq!(run_xsl(&parentless, None), "m");
    // Its children are matched too, counted among their parent's children - as the path patterns match them.
    let children = |pattern: &str| {
        let e = "<xsl:variable name='e' as='element()'><b n='1'><b n='2'/><b n='3'/></b></xsl:variable>";
        let apply = "<xsl:template name='xsl:initial-template'><xsl:apply-templates select='$e, $e/b'/></xsl:template>";
        run_xsl(&sheet(&format!("{e}{apply}<xsl:template match=\"{pattern}\"><xsl:value-of select='@n'/></xsl:template>")), None)
    };
    assert_eq!(children("b[1]"), "12");
    assert_eq!(children("b[1] except c"), "12");
    assert_eq!(children("b except c"), "123");
    // (A predicate outside the parentheses counts the parentless element and its children together, as the
    // definition does.)
    assert_eq!(children("(b)[1]"), "1");
    // A document doc() reads.
    let dir = std::env::temp_dir().join(format!("kx-modes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("d.xml"), "<r><x/></r>").unwrap();
    let uri = format!("file:///{}/d.xml", dir.to_string_lossy().replace('\\', "/"));
    let docs = sheet(&format!("<xsl:template name='xsl:initial-template'><xsl:apply-templates select=\"doc('{uri}')\"/></xsl:template><xsl:template match=\"doc('{uri}')//x\">X</xsl:template>"));
    assert_eq!(run_xsl(&docs, None), "X");
    // Section 6.5: default priorities - a step on any forward axis has its test's priority, the first operand of
    // except gives its priority, the rest is 0.5.
    let pick = |first: &str, second: &str| run_xsl(&sheet(&format!("<xsl:template match=\"{first}\">1</xsl:template><xsl:template match=\"{second}\">2</xsl:template>")), Some("<b/>"));
    assert_eq!(pick("b", "self::b"), "2");
    assert_eq!(pick("self::b", "*"), "1");
    assert_eq!(pick("b except c", "*"), "1");
    assert_eq!(pick("* except c", "b"), "2");
    assert_eq!(pick("$x", "b"), "XPST0008");
    assert_eq!(pick("b", "(b)[1]"), "2");
    assert_eq!(one("", " (: (: x :) :) .[self::b]", "<doc><b/></doc>"), "<M n=\"b\"/>");
    // document-node() with no axis is a self step; on an explicit child axis it matches nothing.
    assert_eq!(one("", "document-node()", "<doc/>"), "<M n=\"\"/>");
    assert_eq!(one("", "(document-node())[1]", "<doc/>"), "<M n=\"\"/>");
    assert_eq!(one("", "child::document-node()", "<doc/>"), "");
    assert_eq!(one("", "(child::document-node())[1]", "<doc/>"), "");
    // Not patterns (XTSE0340).
    // A predicate pattern is a whole pattern, not an alternative of a union nor in parentheses.
    for bad in ["count(b)", "b/..", "following-sibling::b", "root(.)", "doc(concat('a', 'b'))", "f:g()", "'b'", "b/.", "b | .[true()]", ".[true()] | .", "(.[true()])"] {
        assert_eq!(one("", bad, two_b), "XTSE0340", "{bad}");
    }
    // A call or a variable begins a path; later in one it is a pattern only in parentheses (section 5.5.2).
    let keyed = |pattern: &str| one("<xsl:key name='k' match='*' use='1'/>", pattern, two_b);
    for bad in ["/key('k', 1)//b", "doc/key('k', 1)", "doc//id('x')", "b/$v", "/id('x')"] {
        assert_eq!(keyed(bad), "XTSE0340", "{bad}");
    }
    for good in ["key('k', 1)//b", "key('k', 1)[1]/b", "doc/(key('k', 1))", "/(key('k', 1))//b", "(key('k', 1))/b | b"] {
        assert_ne!(keyed(good), "XTSE0340", "{good}");
    }
    // key() naming no key: its error (XTDE1260) makes the pattern match nothing.
    assert_eq!(one("", "key('k', 'v')", two_b), "");
}

#[test]
fn a_pattern_is_evaluated_once_per_document() {
    // Review Focus 4: 10,000 elements matched by $v//x - the equivalent expression evaluated once for the document,
    // not once for each element (the message comes once).
    let source = format!("<r>{}</r>", "<x/>".repeat(10_000));
    let xsl = sheet("<xsl:variable name='v' select='/r'/><xsl:function name='f:seen' as='xs:boolean'><xsl:message>seen</xsl:message><xsl:sequence select='true()'/></xsl:function><xsl:template match='/'><out><xsl:value-of select='count(r/x)'/>:<xsl:apply-templates select='r/x'/></out></xsl:template><xsl:template match='$v[f:seen()]//x'>.</xsl:template>");
    let (result, messages) = run_xsl_messages(&xsl, Some(&source));
    assert!(result.starts_with("<out>10000:") && result.matches('.').count() == 10_000, "{}", &result[..result.len().min(80)]);
    assert_eq!(messages, vec!["seen".to_owned()]);
}

#[test]
fn template_mode_tokens() {
    // Section 6.6.1 (XTSE0550): an invalid token in a template's mode list; a prefix not declared is XTSE0280.
    let t = |modes: &str| run_xsl(&sheet(&format!("<xsl:template name='xsl:initial-template'>x</xsl:template><xsl:template match='p' mode='{modes}'/>")), None);
    assert_eq!(t("name!1223"), "XTSE0550");
    assert_eq!(t("a b c# a"), "XTSE0550");
    assert_eq!(t("a b a"), "XTSE0550");
    assert_eq!(t("u:a"), "XTSE0280");
    assert_eq!(t("a f:b Q{urn:q}c"), "x");
}

/// The warnings of a transformation (Results::warnings).
fn warnings_of(xsl: &str, source: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    run_options(xsl, Some(source), &super::CompileOptions::default(), |results| warnings = results.warnings.clone());
    warnings
}

#[test]
fn a_mode_warns_when_no_rule_matches() {
    // Section 6.6.1, warning-on-no-match="yes": a warning when templates are applied to an item no template rule
    // matches. One for the mode, however many items there are; none by default, and none with "no".
    let xsl = |mode: &str| format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>{mode}<xsl:template match='/'><out><xsl:apply-templates/></out></xsl:template></xsl:stylesheet>");
    let source = "<a><b/><b/><b/></a>";
    let warned = warnings_of(&xsl("<xsl:mode warning-on-no-match='yes'/>"), source);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("no template rule of the unnamed mode"), "{warned:?}");
    assert!(warnings_of(&xsl(""), source).is_empty());
    assert!(warnings_of(&xsl("<xsl:mode warning-on-no-match='no'/>"), source).is_empty());
    // A named mode is named, and each mode warns for itself.
    let two = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:mode warning-on-no-match='yes'/><xsl:mode name='m' warning-on-no-match='yes'/><xsl:mode name='quiet'/><xsl:template match='/'><out><xsl:apply-templates/><xsl:apply-templates mode='m'/><xsl:apply-templates mode='quiet'/></out></xsl:template></xsl:stylesheet>");
    let warned = warnings_of(&two, source);
    assert_eq!(warned.len(), 2, "{warned:?}");
    assert!(warned[1].contains("the mode m"), "{warned:?}");
    // xsl:next-match that finds no other rule is no xsl:apply-templates.
    let next = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:mode warning-on-no-match='yes'/><xsl:template match='/'><out><xsl:apply-templates/></out></xsl:template><xsl:template match='a'><xsl:next-match/></xsl:template></xsl:stylesheet>");
    assert!(warnings_of(&next, "<a/>").is_empty());
}

#[test]
fn a_mode_warns_when_two_rules_match() {
    // Section 6.6.1, warning-on-multiple-match="yes": a warning when rules of two templates with the same import
    // precedence and priority match an item; the last one is used (section 6.4). One for a rule, not one an item.
    let xsl = |mode: &str, priority: &str| format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>{mode}<xsl:template match='/'><out><xsl:apply-templates select='a/b'/></out></xsl:template><xsl:template match='b'>1</xsl:template><xsl:template match='b'{priority}>2</xsl:template></xsl:stylesheet>");
    let source = "<a><b/><b/><b/></a>";
    let mut out = String::new();
    let mut warned = Vec::new();
    out.push_str(&run_options(&xsl("<xsl:mode warning-on-multiple-match='yes'/>", ""), Some(source), &super::CompileOptions::default(), |results| warned = results.warnings.clone()));
    assert_eq!(out, "<out>222</out>");
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("more than one template rule of the unnamed mode"), "{warned:?}");
    assert!(warnings_of(&xsl("", ""), source).is_empty());
    assert!(warnings_of(&xsl("<xsl:mode warning-on-multiple-match='no'/>", ""), source).is_empty());
    // A higher priority decides: nothing to warn of.
    assert!(warnings_of(&xsl("<xsl:mode warning-on-multiple-match='yes'/>", " priority='2'"), source).is_empty());
    // on-multiple-match="fail" is the error, with or without the warning asked for.
    let failing = xsl("<xsl:mode on-multiple-match='fail' warning-on-multiple-match='yes'/>", "");
    assert_eq!(run_xsl(&failing, Some(source)), "XTDE0540");
}
