//! Accumulators (XSLT 3.0 section 18.2): declarations, their values before and after each node, the trees they are
//! applicable to, and the values copies keep. The expectations are counted by the specification's rules.

use super::test_helpers::{XSL, run_modules, run_xsl};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:err='http://www.w3.org/2005/xqt-errors' exclude-result-prefixes='f xs err'>{body}</xsl:stylesheet>")
}

/// Nodes in document order: the document node, doc, sec 1, item 1, item 2, sec 2, item 3.
const DOC: &str = "<doc id='d'><sec><item/><item/></sec><sec><item/></sec></doc>";

/// Counts the items: before an item, its number; after a sec, the items up to its end.
const COUNT: &str = "<xsl:accumulator name='c' initial-value='0'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";

/// The declarations, then select's value from the initial template, DOC the global context item.
fn valued(declarations: &str, select: &str) -> String {
    run_xsl(&sheet(&format!("{declarations}<xsl:template name='xsl:initial-template'><xsl:value-of select=\"{select}\"/></xsl:template>")), Some(DOC))
}

/// The declarations and the template rule for the document node (its body), templates applied to DOC in the
/// unnamed mode: DOC is the initial match selection.
fn applied(declarations: &str, body: &str) -> String {
    run_xsl(&sheet(&format!("{declarations}<xsl:template match='/'>{body}</xsl:template>")), Some(DOC))
}

#[test]
fn values_before_and_after_each_node() {
    assert_eq!(valued(COUNT, "//item ! accumulator-before('c'), '|', //sec ! accumulator-after('c'), '|', accumulator-before('c'), accumulator-after('c')"), "1 2 3 | 2 3 | 0 3");
    // phase="end" changes the value after the node's descendants.
    let ends = "<xsl:accumulator name='e' initial-value='0'><xsl:accumulator-rule match='sec' phase='end' select='$value + 10'/><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";
    assert_eq!(valued(ends, "//sec ! accumulator-before('e'), '|', //sec ! accumulator-after('e'), '|', //item ! accumulator-before('e')"), "0 12 | 12 23 | 1 2 13");
    // Of two rules that match, the last in document order.
    let last = "<xsl:accumulator name='w' initial-value=\"''\"><xsl:accumulator-rule match='*' select=\"'any'\"/><xsl:accumulator-rule match='item' select=\"'item'\"/></xsl:accumulator>";
    assert_eq!(valued(last, "(//item)[1] ! accumulator-before('w'), //sec[1] ! accumulator-before('w')"), "item any");
    let first = "<xsl:accumulator name='w' initial-value=\"''\"><xsl:accumulator-rule match='item' select=\"'item'\"/><xsl:accumulator-rule match='*' select=\"'any'\"/></xsl:accumulator>";
    assert_eq!(valued(first, "(//item)[1] ! accumulator-before('w')"), "any");
    // A sequence constructor as the rule's value; a name in a namespace.
    let body = "<xsl:accumulator name='f:n' initial-value='()' as='xs:string*'><xsl:accumulator-rule match='item'><xsl:sequence select='$value'/><xsl:sequence select='string(count(preceding::item))'/></xsl:accumulator-rule></xsl:accumulator>";
    assert_eq!(valued(body, "(//item)[3] ! accumulator-before('f:n'), '|', (//item)[2] ! accumulator-before('Q{urn:f}n')"), "0 1 2 | 0 1");
}

#[test]
fn values_are_converted_to_the_declared_type() {
    let doubles = "<xsl:accumulator name='t' as='xs:double' initial-value='0'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";
    assert_eq!(valued(doubles, "(//item)[2] ! (accumulator-before('t') instance of xs:double)"), "true");
    let strings = "<xsl:accumulator name='t' as='xs:integer' initial-value='0'><xsl:accumulator-rule match='item' select=\"'x'\"/></xsl:accumulator>";
    assert_eq!(valued(strings, "(//item)[1] ! accumulator-before('t')"), "XPTY0004");
    assert_eq!(valued("<xsl:accumulator name='t' as='xs:integer' initial-value=\"'a'\"><xsl:accumulator-rule match='item' select='1'/></xsl:accumulator>", "accumulator-before('t')"), "XPTY0004");
}

#[test]
fn the_function_errors() {
    assert_eq!(valued(COUNT, "accumulator-before('nope')"), "XTDE3340");
    assert_eq!(valued(COUNT, "accumulator-after('1x')"), "XTDE3340");
    assert_eq!(valued(COUNT, "accumulator-before('p:c')"), "XTDE3340");
    // No context item: a stylesheet function's body.
    assert_eq!(valued(&format!("{COUNT}<xsl:function name='f:f'><xsl:sequence select=\"accumulator-before('c')\"/></xsl:function>"), "f:f()"), "XTDE3350");
    // An atomic value, an attribute.
    assert_eq!(valued(COUNT, "1 ! accumulator-before('c')"), "XTTE3360");
    assert_eq!(valued(COUNT, "/doc/@id ! accumulator-after('c')"), "XTTE3360");
}

#[test]
fn the_initial_match_selection_has_the_initial_modes_accumulators() {
    let body = "<xsl:value-of select=\"accumulator-before('c'), //item ! accumulator-after('c')\"/>";
    // No xsl:mode: none is applicable (section 18.2.2).
    assert_eq!(applied(COUNT, body), "XTDE3362");
    assert_eq!(applied(&format!("{COUNT}<xsl:mode/>"), body), "XTDE3362");
    assert_eq!(applied(&format!("{COUNT}<xsl:accumulator name='other' initial-value='0'><xsl:accumulator-rule match='*' select='1'/></xsl:accumulator><xsl:mode use-accumulators='other'/>"), body), "XTDE3362");
    assert_eq!(applied(&format!("{COUNT}<xsl:mode use-accumulators='c'/>"), body), "0 1 2 3");
    assert_eq!(applied(&format!("{COUNT}<xsl:mode use-accumulators='#all'/>"), body), "0 1 2 3");
    // A temporary tree and a copy: a temporary tree has them all; a copy has those of its original.
    let temporary = "<xsl:variable name='t'><a><item/><item/></a></xsl:variable><xsl:value-of select=\"$t//item ! accumulator-before('c')\"/>";
    assert_eq!(applied(COUNT, temporary), "1 2");
    assert_eq!(applied(COUNT, "<xsl:value-of select=\"copy-of((//item)[1]) ! accumulator-before('c')\"/>"), "XTDE3362");
}

#[test]
fn use_accumulators_names_declared_accumulators() {
    let run = |mode: &str| applied(&format!("{COUNT}{mode}"), "<xsl:value-of select='1'/>");
    assert_eq!(run("<xsl:mode use-accumulators='nope'/>"), "XTSE3300");
    assert_eq!(run("<xsl:mode use-accumulators='c c'/>"), "XTSE3300");
    assert_eq!(run("<xsl:mode use-accumulators='#all c'/>"), "XTSE3300");
    assert_eq!(run("<xsl:mode use-accumulators='1x'/>"), "XTSE3300");
    assert_eq!(run("<xsl:mode use-accumulators=' '/>"), "1");
}

#[test]
fn cycles_are_xtde3400() {
    let own = "<xsl:accumulator name='s' initial-value='0'><xsl:accumulator-rule match='item' select=\"accumulator-before('s') + 1\"/></xsl:accumulator>";
    assert_eq!(valued(own, "(//item)[1] ! accumulator-before('s')"), "XTDE3400");
    // Through another accumulator.
    let pair = "<xsl:accumulator name='a' initial-value='0'><xsl:accumulator-rule match='item' select=\"accumulator-before('b')\"/></xsl:accumulator><xsl:accumulator name='b' initial-value='0'><xsl:accumulator-rule match='item' select=\"accumulator-before('a')\"/></xsl:accumulator>";
    assert_eq!(valued(pair, "(//item)[1] ! accumulator-before('a')"), "XTDE3400");
    // A value that depends on earlier nodes only is no cycle.
    let sibling = "<xsl:accumulator name='p' initial-value='0'><xsl:accumulator-rule match='item' select=\"(preceding-sibling::item[1] ! accumulator-after('p'), 0)[1] + 1\"/></xsl:accumulator>";
    assert_eq!(valued(sibling, "//item ! accumulator-before('p')"), "1 2 1");
    // Another accumulator's values further on are no cycle either.
    let ahead = "<xsl:accumulator name='q' initial-value='0'><xsl:accumulator-rule match='sec' select=\"accumulator-after('c')\"/></xsl:accumulator>";
    assert_eq!(valued(&format!("{COUNT}{ahead}"), "//sec ! accumulator-before('q')"), "2 3");
}

#[test]
fn errors_are_reported_where_values_depend_on_them() {
    // Section 18.2.5: sec sets 100 (without $value), item adds 1, the second item fails.
    let failing = "<xsl:accumulator name='x' initial-value='0'><xsl:accumulator-rule match='sec' select='100'/><xsl:accumulator-rule match='item' select='if (count(preceding::item) = 1) then 1 idiv 0 else $value + 1'/></xsl:accumulator>";
    assert_eq!(valued(failing, "(//item)[1] ! accumulator-before('x')"), "101");
    assert_eq!(valued(failing, "(//item)[2] ! accumulator-before('x')"), "FOAR0001");
    assert_eq!(valued(failing, "/doc/sec[1] ! accumulator-after('x')"), "FOAR0001");
    // A rule that does not use $value starts again.
    assert_eq!(valued(failing, "(//item)[3] ! accumulator-before('x'), /doc/sec[2] ! accumulator-before('x')"), "101 100");
    let caught = format!("{failing}<xsl:template name='xsl:initial-template'><xsl:try select=\"(//item)[2] ! accumulator-before('x')\"><xsl:catch errors='err:FOAR0001' select=\"'caught'\"/></xsl:try></xsl:template>");
    assert_eq!(run_xsl(&sheet(&caught), Some(DOC)), "caught");
    // An error in a pattern is no match (section 5.5.4).
    assert_eq!(valued("<xsl:accumulator name='pe' initial-value='0'><xsl:accumulator-rule match='item[error()]' select='$value + 1'/></xsl:accumulator>", "//item ! accumulator-before('pe')"), "0 0 0");
}

#[test]
fn declarations() {
    // Section 18.2.8: of one name, the highest import precedence; two at that precedence are XTSE3350.
    assert_eq!(valued(&format!("{COUNT}{COUNT}"), "1"), "XTSE3350");
    let module = sheet("<xsl:accumulator name='c' initial-value='5'><xsl:accumulator-rule match='item' select='$value'/></xsl:accumulator>");
    let main = sheet(&format!("<xsl:import href='m.xsl'/>{COUNT}<xsl:template name='xsl:initial-template'><xsl:value-of select=\"accumulator-before('c')\"/></xsl:template>"));
    assert_eq!(run_modules(&main, &[("m.xsl", &module)], Some(DOC), false), "0");
    // Two at the module's precedence are no error with one of the name at a higher one (accumulator-027).
    let twice = sheet("<xsl:accumulator name='c' initial-value='5'><xsl:accumulator-rule match='item' select='$value'/></xsl:accumulator><xsl:accumulator name='c' initial-value='6'><xsl:accumulator-rule match='item' select='$value'/></xsl:accumulator>");
    assert_eq!(run_modules(&main, &[("m.xsl", &twice)], Some(DOC), false), "0");
    // What a declaration has (section 18.2.1).
    let rule = "<xsl:accumulator-rule match='item' select='1'/>";
    assert_eq!(valued("<xsl:accumulator name='n' initial-value='0'/>", "1"), "XTSE0010");
    assert_eq!(valued(&format!("<xsl:accumulator name='n'>{rule}</xsl:accumulator>"), "1"), "XTSE0010");
    assert_eq!(valued("<xsl:accumulator name='n' initial-value='0'><xsl:accumulator-rule match='item' select='1'>2</xsl:accumulator-rule></xsl:accumulator>", "1"), "XTSE0010");
    assert_eq!(valued(&format!("<xsl:accumulator name='n' initial-value='0'>{rule}<xsl:variable name='v'/></xsl:accumulator>"), "1"), "XTSE0010");
    assert_eq!(valued("<xsl:accumulator name='n' initial-value='0'><xsl:accumulator-rule match='item' phase='middle' select='1'/></xsl:accumulator>", "1"), "XTSE0020");
    assert_eq!(valued(&format!("<xsl:accumulator name='n' initial-value='0' streamable='maybe'>{rule}</xsl:accumulator>"), "1"), "XTSE0020");
    // $value is in scope in a rule's value only.
    assert_eq!(valued("<xsl:accumulator name='n' initial-value='0'><xsl:accumulator-rule match='item[$value]' select='1'/></xsl:accumulator>", "1"), "XPST0008");
    assert_eq!(valued(&format!("<xsl:accumulator name='n' initial-value='$value'>{rule}</xsl:accumulator>"), "1"), "XPST0008");
    assert_eq!(valued(COUNT, "element-available('xsl:accumulator')"), "true");
}

#[test]
fn copies_keep_their_originals_values() {
    // Section 18.2.10: not computed again on the copy.
    assert_eq!(valued(COUNT, "snapshot((//item)[3]) ! accumulator-before('c'), snapshot((//item)[3]) ! ../accumulator-after('c')"), "3 3");
    assert_eq!(valued(COUNT, "copy-of(/doc/sec[2]) ! (accumulator-before('c'), item ! accumulator-before('c'))"), "2 3");
    assert_eq!(valued(COUNT, "copy-of(copy-of((//item)[2])) ! accumulator-after('c')"), "2");
    // xsl:copy-of copy-accumulators="yes": a tree of its own keeps them; copied into another tree, that tree's.
    let copied = |attribute: &str| format!("<xsl:variable name='v' as='element()'><xsl:copy-of select='(//item)[3]' {attribute}/></xsl:variable><xsl:value-of select=\"$v ! accumulator-before('c')\"/>");
    let run = |body: String| run_xsl(&sheet(&format!("{COUNT}<xsl:template name='xsl:initial-template'>{body}</xsl:template>")), Some(DOC));
    assert_eq!(run(copied("copy-accumulators='yes'")), "3");
    assert_eq!(run(copied("")), "1");
    assert_eq!(run(copied("copy-accumulators='maybe'")), "XTSE0020");
    assert_eq!(run("<xsl:variable name='w'><wrap><xsl:copy-of select='(//item)[3]' copy-accumulators='yes'/></wrap></xsl:variable><xsl:value-of select=\"$w//item ! accumulator-before('c')\"/>".to_owned()), "1");
}

/// Seconds a release build may take for each of the two documents below: about 1.2 alone, a walk that is quadratic in
/// the nodes takes minutes; the margin is for the other tests running beside it.
const LINEAR: f64 = 10.0;

#[test]
fn large_documents_are_linear() {
    // Review Focus 2: each node's two values, the tree walked once (and without recursion when it is deep).
    let n: u64 = if cfg!(debug_assertions) { 20_000 } else { 100_000 };
    let wide = format!("<r>{}</r>", "<i/>".repeat(n as usize));
    let rules = "<xsl:accumulator name='a' initial-value='0'><xsl:accumulator-rule match='r' select='0'/><xsl:accumulator-rule match='i' select='$value + 1'/><xsl:accumulator-rule match='i' phase='end' select='$value + 1'/></xsl:accumulator>";
    let started = std::time::Instant::now();
    let out = run_xsl(&sheet(&format!("{rules}<xsl:template name='xsl:initial-template'><xsl:value-of select=\"sum(//i ! (accumulator-before('a') + accumulator-after('a')))\"/></xsl:template>")), Some(&wide));
    assert_eq!(out, (2 * n * n + n).to_string());
    if !cfg!(debug_assertions) {
        assert!(started.elapsed().as_secs_f64() < LINEAR, "{:?}", started.elapsed());
    }
    let deep = format!("{}{}", "<e>".repeat(n as usize), "</e>".repeat(n as usize));
    let depth = "<xsl:accumulator name='d' initial-value='0'><xsl:accumulator-rule match='/' select='0'/><xsl:accumulator-rule match='e' select='$value + 1'/><xsl:accumulator-rule match='e' phase='end' select='$value - 1'/></xsl:accumulator>";
    let started = std::time::Instant::now();
    let out = run_xsl(&sheet(&format!("{depth}<xsl:template name='xsl:initial-template'><xsl:value-of select=\"sum(//e ! accumulator-before('d')), sum(//e ! accumulator-after('d'))\"/></xsl:template>")), Some(&deep));
    assert_eq!(out, format!("{} {}", n * (n + 1) / 2, n * (n - 1) / 2));
    if !cfg!(debug_assertions) {
        assert!(started.elapsed().as_secs_f64() < LINEAR, "{:?}", started.elapsed());
    }
}
