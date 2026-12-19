//! The tests of template rules, patterns, modes and the calls of templates (XSLT 3.0 sections 5.5, 6, 10) - M3a
//! Task 4. The expectations are the specification's rules and examples.

use super::test_helpers::{XSL, run_xsl};

fn stylesheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:p='urn:p' exclude-result-prefixes='p'>{body}</xsl:stylesheet>")
}

const DOC: &str = "<doc xmlns:p='urn:p'><chapter><para>a</para><para>b</para></chapter><para x='1'>c</para><p:q>d</p:q></doc>";

fn run(body: &str) -> String {
    run_xsl(&stylesheet(body), Some(DOC))
}

#[test]
fn patterns_match() {
    let t = |pattern: &str| run(&format!("<xsl:template match='/'><out><xsl:apply-templates select='//node()'/></out></xsl:template><xsl:template match='{pattern}'>[<xsl:value-of select='name()'/>]</xsl:template><xsl:template match='node()' priority='-9'/>"));
    assert_eq!(t("para"), "<out>[para][para][para]</out>");
    assert_eq!(t("chapter/para"), "<out>[para][para]</out>");
    assert_eq!(t("//para"), "<out>[para][para][para]</out>");
    assert_eq!(t("doc/para"), "<out>[para]</out>");
    assert_eq!(t("/doc/chapter"), "<out>[chapter]</out>");
    assert_eq!(t("doc//para"), "<out>[para][para][para]</out>");
    assert_eq!(t("para[1]"), "<out>[para][para]</out>"); // the first para child of chapter, and of doc
    assert_eq!(t("para[@x = \"1\"]"), "<out>[para]</out>");
    assert_eq!(t("para[last()]"), "<out>[para][para]</out>"); // b, the last of chapter's; c, the only of doc's
    assert_eq!(t("para[. = \"b\" or position() = 1]"), "<out>[para][para][para]</out>");
    assert_eq!(t("para[2][. = \"b\"]"), "<out>[para]</out>");
    assert_eq!(t("chapter | p:q"), "<out>[chapter][p:q]</out>");
    assert_eq!(t("p:*"), "<out>[p:q]</out>");
    assert_eq!(t(".[. instance of element(chapter)]"), "<out>[chapter]</out>");
    assert_eq!(run("<xsl:template match='/'><out><xsl:apply-templates select='//@x'/></out></xsl:template><xsl:template match='@x'>@<xsl:value-of select='.'/></xsl:template>"), "<out>@1</out>");
    // A predicate on an attribute step that does not read the position: the attribute is the context of its test.
    let a = |pattern: &str| run(&format!("<xsl:template match='/'><out><xsl:apply-templates select='//@x'/></out></xsl:template><xsl:template match=\"{pattern}\">@<xsl:value-of select='.'/></xsl:template><xsl:template match='@*' priority='-9'/>"));
    assert_eq!(a("@*[true()]"), "<out>@1</out>");
    assert_eq!(a("@x[. = 1]"), "<out>@1</out>");
    assert_eq!(a("para/@*[starts-with(name(), 'x')][namespace-uri() = '']"), "<out>@1</out>");
    assert_eq!(a("@x[. = 2]"), "<out/>");
    assert_eq!(run("<xsl:template match='/'>root</xsl:template>"), "root");
    assert_eq!(run("<xsl:template match='para['>x</xsl:template>"), "XTSE0340");
}

#[test]
fn priorities_and_conflicts() {
    let rules = "<xsl:template match='/'><out><xsl:apply-templates select='//para'/></out></xsl:template>";
    // A name (0) beats * (-0.5); a predicate or a path (0.5) beats a name; of two equals the last wins.
    assert_eq!(run(&format!("{rules}<xsl:template match='para'>n</xsl:template><xsl:template match='*'>s</xsl:template>")), "<out>nnn</out>");
    assert_eq!(run(&format!("{rules}<xsl:template match='chapter/para'>c</xsl:template><xsl:template match='para'>n</xsl:template>")), "<out>ccn</out>");
    assert_eq!(run(&format!("{rules}<xsl:template match='para'>1</xsl:template><xsl:template match='para'>2</xsl:template>")), "<out>222</out>");
    assert_eq!(run(&format!("{rules}<xsl:template match='para' priority='5'>1</xsl:template><xsl:template match='chapter/para'>2</xsl:template>")), "<out>111</out>");
    assert_eq!(run(&format!("{rules}<xsl:template match='para | chapter/para'>[<xsl:value-of select='.'/>]</xsl:template><xsl:template match='para'>n</xsl:template>")), "<out>[a][b]n</out>");
    assert_eq!(run(&format!("{rules}<xsl:template match='para' priority='x'>1</xsl:template>")), "XTSE0530");
    // Q{uri}* is p:* written another way: -0.25, above * (W3C bug 30375).
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select='//p:q'/></xsl:template><xsl:template match='Q{urn:p}*'>q</xsl:template><xsl:template match='*'>s</xsl:template>"), "q");
}

#[test]
fn modes_and_builtin_rules() {
    // The built-in rule for elements applies templates to the children; text is copied.
    assert_eq!(run("<xsl:template match='chapter'/>"), "cd");
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select='//chapter' mode='m'/></xsl:template><xsl:template match='para' mode='m'>[<xsl:value-of select='.'/>]</xsl:template><xsl:template match='para'>no</xsl:template>"), "[a][b]");
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select='//chapter' mode='m'/></xsl:template><xsl:template match='chapter' mode='m'><xsl:apply-templates mode='#current'/></xsl:template><xsl:template match='para' mode='#all'>*</xsl:template>"), "**");
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select=\"1, 'x'\"/></xsl:template>"), "1x");
}

#[test]
fn calling_templates() {
    let s = |body: &str| run_xsl(&stylesheet(body), None);
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='t'><xsl:with-param name='a' select='2'/></xsl:call-template></xsl:template><xsl:template name='t'><xsl:param name='a' select='1'/><xsl:param name='b' select='$a * 10'/><xsl:value-of select='$a, $b'/></xsl:template>"), "2 20");
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='nothing'/></xsl:template>"), "XTSE0650");
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='t'><xsl:with-param name='z' select='1'/></xsl:call-template></xsl:template><xsl:template name='t'/>"), "XTSE0680");
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='t'/></xsl:template><xsl:template name='t'><xsl:param name='r' required='yes'/></xsl:template>"), "XTSE0690");
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='t'><xsl:with-param name='n' select=\"'x'\"/></xsl:call-template></xsl:template><xsl:template name='t'><xsl:param name='n' as='xs:integer' xmlns:xs='http://www.w3.org/2001/XMLSchema'/></xsl:template>"), "XTTE0590");
    // A tunnel parameter passes through a template that does not declare it.
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='a'><xsl:with-param name='t' select='7' tunnel='yes'/></xsl:call-template></xsl:template><xsl:template name='a'><xsl:call-template name='b'/></xsl:template><xsl:template name='b'><xsl:param name='t' tunnel='yes'/><xsl:value-of select='$t'/></xsl:template>"), "7");
    // Template rules receive parameters too; a required one missing is XTDE0700.
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select='//chapter'><xsl:with-param name='v' select='3'/></xsl:apply-templates></xsl:template><xsl:template match='chapter'><xsl:param name='v'/><xsl:value-of select='$v'/></xsl:template>"), "3");
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select='//chapter'/></xsl:template><xsl:template match='chapter'><xsl:param name='v' required='yes'/></xsl:template>"), "XTDE0700");
}

#[test]
fn next_match_and_current() {
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select='//p:q'/></xsl:template><xsl:template match='p:q'>[<xsl:next-match/>]</xsl:template><xsl:template match='*'>(<xsl:next-match/>)</xsl:template>"), "[(d)]");
    assert_eq!(run("<xsl:template match='/'><xsl:for-each select='//para'><xsl:value-of select=\"//para[. = current()]/@x\"/></xsl:for-each></xsl:template>"), "1");
    assert_eq!(run("<xsl:template match='/'><xsl:for-each select='//chapter'><xsl:next-match/></xsl:for-each></xsl:template>"), "XTDE0560");
}

#[test]
fn deep_recursion_is_a_limit() {
    // Review Focus 2: a named template calling itself without end stops with KXLM0004, not with the stack.
    let s = stylesheet("<xsl:template name='xsl:initial-template'><xsl:call-template name='r'/></xsl:template><xsl:template name='r'><xsl:call-template name='r'/></xsl:template>");
    let result = crate::host::run_with_stack(64 * 1024 * 1024, move || run_xsl(&s, None)).unwrap();
    assert_eq!(result, "KXLM0004");
}

#[test]
fn variables_and_parameters_in_scope() {
    // Review Focus 3: an inner variable of the same name shadows the outer one to the end of its parent.
    let s = |body: &str| run_xsl(&stylesheet(&format!("<xsl:template name='xsl:initial-template'>{body}</xsl:template>")), None);
    assert_eq!(s("<xsl:variable name='v' select='1'/><xsl:for-each select='1'><xsl:variable name='v' select='2'/><xsl:value-of select='$v'/></xsl:for-each><xsl:value-of select='$v'/>"), "21");
    // A parameter apply-templates passes that the rule does not declare is ignored; a default sees the parameters before it.
    assert_eq!(run("<xsl:template match='/'><xsl:apply-templates select='//chapter'><xsl:with-param name='zz' select='1'/></xsl:apply-templates></xsl:template><xsl:template match='chapter'>c</xsl:template>"), "c");
    // A tunnel parameter is not an ordinary one: a template that declares it without tunnel gets its default.
    assert_eq!(run_xsl(&stylesheet("<xsl:template name='xsl:initial-template'><xsl:call-template name='a'><xsl:with-param name='t' select='7' tunnel='yes'/></xsl:call-template></xsl:template><xsl:template name='a'><xsl:param name='t' select='0'/><xsl:value-of select='$t'/></xsl:template>"), None), "0");
    assert_eq!(run_xsl(&stylesheet("<xsl:template name='xsl:initial-template'><xsl:call-template name='a'><xsl:with-param name='t' select='7' tunnel='yes'/></xsl:call-template></xsl:template><xsl:template name='a'><xsl:call-template name='b'/></xsl:template><xsl:template name='b'><xsl:param name='t' select='0'/><xsl:value-of select='$t'/></xsl:template>"), None), "0");
}

#[test]
fn deep_trees_and_long_loops_end() {
    // Review Focus 2: recursion within the limit runs; built-in rules down a tree deeper than the limit stop with
    // KXLM0004; a long xsl:for-each runs to its end.
    let recursion = stylesheet("<xsl:template name='xsl:initial-template'><xsl:call-template name='r'><xsl:with-param name='n' select='900'/></xsl:call-template></xsl:template><xsl:template name='r'><xsl:param name='n'/><xsl:if test='$n gt 0'><xsl:call-template name='r'><xsl:with-param name='n' select='$n - 1'/></xsl:call-template></xsl:if><xsl:if test='$n eq 0'>done</xsl:if></xsl:template>");
    let deep = format!("{}{}", "<a>".repeat(5000), "</a>".repeat(5000));
    let tree = stylesheet("<xsl:template match='text()'/>");
    // A million items (a tenth of that in a debug build, which is many times slower).
    let n = if cfg!(debug_assertions) { 100_000 } else { 1_000_000 };
    let long = stylesheet(&format!("<xsl:template name='xsl:initial-template'><xsl:variable name='n' select='count(1 to {n})'/><xsl:for-each select='1 to {n}'><xsl:if test='. eq $n'><xsl:value-of select='.'/></xsl:if></xsl:for-each></xsl:template>"));
    let results = crate::host::run_with_stack(64 * 1024 * 1024, move || (run_xsl(&recursion, None), run_xsl(&tree, Some(&deep)), run_xsl(&long, None))).unwrap();
    assert_eq!(results, ("done".to_owned(), "KXLM0004".to_owned(), n.to_string()));
}

#[test]
fn misplaced_elements_and_the_context_item() {
    let s = |body: &str| run_xsl(&stylesheet(body), None);
    // xsl:sort belongs to apply-templates and the start of for-each; elsewhere it is XTSE0010 (section 13.1).
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='t'><xsl:sort select='.'/></xsl:call-template></xsl:template><xsl:template name='t'/>"), "XTSE0010");
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:sort select='.'/></xsl:template>"), "XTSE0010");
    // An unknown declaration is reported before the bodies are read.
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:value-of select='p:nothing()'/></xsl:template><xsl:garbage/>"), "XTSE0010");
    // xsl:context-item comes first (section 10.1.4); required with no context item is XTTE3090; absent hides the focus.
    assert_eq!(s("<xsl:template name='t'><xsl:param name='x'/><xsl:context-item use='required'/></xsl:template><xsl:template name='xsl:initial-template'/>"), "XTSE0010");
    assert_eq!(s("<xsl:template name='xsl:initial-template'><xsl:call-template name='t'/></xsl:template><xsl:template name='t'><xsl:context-item use='required'/>x</xsl:template>"), "XTTE3090");
    assert_eq!(run("<xsl:template match='/'><xsl:call-template name='t'/></xsl:template><xsl:template name='t'><xsl:context-item use='absent'/><xsl:value-of select='exists(.)'/></xsl:template>"), "XPDY0002");
    assert_eq!(run("<xsl:template match='/'><xsl:for-each select='//para'><xsl:call-template name='t'/></xsl:for-each></xsl:template><xsl:template name='t'><xsl:context-item as='element(para)' use='required'/><xsl:value-of select='.'/></xsl:template>"), "abc");
    assert_eq!(run("<xsl:template match='/'><xsl:call-template name='t'/></xsl:template><xsl:template name='t'><xsl:context-item as='element()'/>x</xsl:template>"), "XTTE0590");
    assert_eq!(s("<xsl:template name='t'><xsl:context-item use='absent' as='item()'/></xsl:template><xsl:template name='xsl:initial-template'/>"), "XTSE3088");
}

#[test]
fn current_in_a_pattern_is_the_item_matched() {
    // Section 5.5.3 (xslt30-test conflict-resolution-0503, -1501): current() in a predicate of a pattern is the item
    // being matched, not the node the predicate filters.
    let t = |pattern: &str, source: &str| {
        run_xsl(&stylesheet(&format!("<xsl:template match='*'><xsl:copy><xsl:apply-templates/></xsl:copy></xsl:template><xsl:template match=\"{pattern}\"><xsl:copy><xsl:attribute name='r'>y</xsl:attribute><xsl:apply-templates/></xsl:copy></xsl:template>")), Some(source))
    };
    assert_eq!(t("*[name()=name(current())]/*", "<doc><a><a/></a><a><b/></a></doc>"), "<doc><a><a r=\"y\"/></a><a><b/></a></doc>");
    assert_eq!(t("*[name()=name(current())][2]/*", "<doc><a><a/></a><a><a/></a><a><b/></a></doc>"), "<doc><a><a/></a><a><a r=\"y\"/></a><a><b/></a></doc>");
    assert_eq!(t("a[current()/self::b]", "<doc><a/></doc>"), "<doc><a/></doc>");
}
