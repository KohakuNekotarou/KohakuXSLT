//! KXLM0003 in a transformation: the trees, sequences and recordings its instructions make are counted against
//! Limits::max_bytes as they are written.

use std::sync::atomic::{AtomicU32, Ordering};

use super::test_helpers::run_full_in;
use super::{CompileOptions, Transformer, compile};
use crate::tree::parse_document;
use crate::xdm::item::Item;
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;

fn stylesheet(declarations: &str, body: &str) -> String {
    format!(
        r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">{declarations}<xsl:template name="xsl:initial-template">{body}</xsl:template></xsl:stylesheet>"#
    )
}

/// The result of the stylesheet with these declarations and this body of its initial template, or its error's
/// code, under a limit of max_bytes (0: none).
fn made(declarations: &str, body: &str, max_bytes: u64) -> String {
    run_full_in(&stylesheet(declarations, body), None, &CompileOptions::default(), |_| {}, |_| {}, false, |dc| dc.limits.max_bytes = max_bytes)
}

/// What the transformation counted under a limit of max_bytes, and the bytes of the tree that is its principal
/// result.
fn counted(declarations: &str, body: &str, max_bytes: u64) -> (u64, u64) {
    let doc = parse_document(stylesheet(declarations, body).as_bytes(), &ParseOptions::default()).expect("the stylesheet parses");
    let transformer = Transformer::new(compile(&doc, &CompileOptions::default()).expect("the stylesheet compiles"));
    let mut dc = DynamicContext::default();
    dc.limits.max_bytes = max_bytes;
    let results = transformer.run(&mut dc).unwrap_or_else(|e| panic!("{}", e.describe()));
    let Some(Item::Node(root)) = results.principal.first() else { panic!("the principal result is a tree") };
    (dc.bytes_made(), root.doc.bytes())
}

/// A hundred thousand small elements.
const MANY: &str = r#"<xsl:for-each select="1 to 100000"><e a="1">text</e></xsl:for-each>"#;

#[test]
fn output_is_counted() {
    let body = format!("<r>{MANY}</r>");
    assert_eq!(made("", &body, MIB), "KXLM0003");
    assert!(made("", &body, 0).starts_with(r#"<r><e a="1">text</e><e a="1">text</e>"#));
}

#[test]
fn variable_trees_are_counted() {
    let body = format!(r#"<xsl:variable name="v">{MANY}</xsl:variable><r><xsl:value-of select="count($v/e)"/></r>"#);
    assert_eq!(made("", &body, MIB), "KXLM0003");
    assert_eq!(made("", &body, 0), "<r>100000</r>");
}

#[test]
fn documents_are_counted() {
    let body = r#"<xsl:variable name="v" as="document-node()*"><xsl:for-each select="1 to 20000"><xsl:document><e/></xsl:document></xsl:for-each></xsl:variable><r><xsl:value-of select="count($v)"/></r>"#;
    assert_eq!(made("", body, MIB), "KXLM0003");
    assert_eq!(made("", body, 0), "<r>20000</r>");
}

#[test]
fn messages_are_counted() {
    let body = r#"<xsl:for-each select="1 to 100000"><xsl:message>message message message</xsl:message></xsl:for-each><r/>"#;
    assert_eq!(made("", body, MIB), "KXLM0003");
    assert_eq!(made("", body, 0), "<r/>");
}

#[test]
fn result_documents_are_counted() {
    let body = r#"<xsl:for-each select="1 to 20000"><xsl:result-document href="out/{.}.xml"><a>text</a></xsl:result-document></xsl:for-each><r/>"#;
    assert_eq!(made("", body, MIB), "KXLM0003");
    assert_eq!(made("", body, 0), "<r/>");
}

#[test]
fn copies_are_counted() {
    // The tree copied is about a tenth of the limit; a hundred copies of it are not.
    let tree = r#"<xsl:variable name="t"><xsl:for-each select="1 to 1000"><e a="1">text</e></xsl:for-each></xsl:variable>"#;
    let count = r#"<r><xsl:value-of select="count($c/e)"/></r>"#;
    let copy_of = format!(r#"{tree}<xsl:variable name="c"><xsl:for-each select="1 to 100"><xsl:copy-of select="$t"/></xsl:for-each></xsl:variable>{count}"#);
    assert_eq!(made("", &copy_of, MIB), "KXLM0003");
    assert_eq!(made("", &copy_of, 0), "<r>100000</r>");
    let copy = format!(
        r#"{tree}<xsl:variable name="c"><xsl:for-each select="1 to 100"><xsl:for-each select="$t/e"><xsl:copy><xsl:copy-of select="@*"/><xsl:sequence select="node()"/></xsl:copy></xsl:for-each></xsl:for-each></xsl:variable>{count}"#
    );
    assert_eq!(made("", &copy, MIB), "KXLM0003");
    assert_eq!(made("", &copy, 0), "<r>100000</r>");
}

#[test]
fn recordings_are_counted() {
    // What xsl:try holds back is dropped when its body fails: nothing of it reaches a tree.
    let failing = format!(r#"<r><xsl:try>{MANY}<xsl:sequence select="error()"/><xsl:catch><c/></xsl:catch></xsl:try></r>"#);
    assert_eq!(made("", &failing, MIB), "KXLM0003");
    assert_eq!(made("", &failing, 0), "<r><c/></r>");
    let populated = format!(r#"<xsl:variable name="v"><xsl:where-populated>{MANY}</xsl:where-populated></xsl:variable><r><xsl:value-of select="count($v/e)"/></r>"#);
    assert_eq!(made("", &populated, MIB), "KXLM0003");
    assert_eq!(made("", &populated, 0), "<r>100000</r>");
    let on_empty = format!(r#"<xsl:variable name="v">{MANY}<xsl:on-empty><none/></xsl:on-empty></xsl:variable><r><xsl:value-of select="count($v/e)"/></r>"#);
    assert_eq!(made("", &on_empty, MIB), "KXLM0003");
    assert_eq!(made("", &on_empty, 0), "<r>100000</r>");
}

#[test]
fn parentless_nodes_are_counted() {
    let body = r#"<xsl:variable name="v" as="item()*"><xsl:for-each select="1 to 20000"><xsl:attribute name="a" select="."/><xsl:text>t</xsl:text><xsl:namespace name="p{.}" select="'u'"/><xsl:comment>c</xsl:comment></xsl:for-each></xsl:variable><r><xsl:value-of select="count($v)"/></r>"#;
    assert_eq!(made("", body, MIB), "KXLM0003");
    assert_eq!(made("", body, 0), "<r>80000</r>");
}

#[test]
fn many_names_are_counted() {
    // Each element has a name of its own: the tree's table of names grows with them.
    let body = r#"<xsl:variable name="v"><xsl:for-each select="1 to 20000"><xsl:element name="a-long-element-name-of-its-own-{.}"/></xsl:for-each></xsl:variable><r><xsl:value-of select="count($v/*)"/></r>"#;
    assert_eq!(made("", body, MIB), "KXLM0003");
    assert_eq!(made("", body, 0), "<r>20000</r>");
}

#[test]
fn the_count_is_near_the_tree() {
    let body = r#"<r><xsl:for-each select="1 to 10000"><e a="{.}" b="x"><f>text <xsl:value-of select="."/></f><xsl:comment>c</xsl:comment></e></xsl:for-each></r>"#;
    let (made, tree) = counted("", body, 1 << 30);
    assert!(tree > MIB, "{tree}");
    assert!(made >= tree && made <= 4 * tree, "made {made}, the tree {tree}");
    // Text written a character at a time is one text node.
    let pieces = r#"<r><xsl:for-each select="1 to 100000"><xsl:text>a</xsl:text></xsl:for-each></r>"#;
    let (made, _) = counted("", pieces, 1 << 30);
    assert!(made < 6 * MIB, "{made}");
}

#[test]
fn three_passes_count_less_than_ten_times_the_tree() {
    let declarations = r#"<xsl:mode name="copy" on-no-match="shallow-copy"/>"#;
    let body = r#"<xsl:variable name="one"><r><xsl:for-each select="1 to 10000"><e a="{.}"><f>text</f></e></xsl:for-each></r></xsl:variable>
        <xsl:variable name="two"><xsl:apply-templates select="$one" mode="copy"/></xsl:variable>
        <xsl:variable name="three"><xsl:apply-templates select="$two" mode="copy"/></xsl:variable>
        <xsl:apply-templates select="$three" mode="copy"/>"#;
    let (made, tree) = counted(declarations, body, 1 << 30);
    assert!(tree > MIB / 2, "{tree}");
    assert!(made >= 4 * tree && made <= 10 * tree, "made {made}, the tree {tree}");
}

#[test]
fn nothing_is_counted_without_a_limit() {
    let (made, tree) = counted("", &format!("<r>{MANY}</r>"), 0);
    assert_eq!(made, 0);
    assert!(tree > MIB);
}

/// made, with source the global context item and the initial match selection.
fn made_on(declarations: &str, body: &str, source: &str, max_bytes: u64) -> String {
    run_full_in(&stylesheet(declarations, body), Some(source), &CompileOptions::default(), |_| {}, |_| {}, false, |dc| dc.limits.max_bytes = max_bytes)
}

/// What the transformation counts when the limit is a gibibyte.
fn total(declarations: &str, body: &str) -> u64 {
    counted(declarations, body, 1 << 30).0
}

/// A folder of its own with the files given written into it: its file: URI, ending in a slash.
fn folder(files: &[(&str, &str)]) -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("kx-made-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder is made");
    for (name, content) in files {
        std::fs::write(dir.join(name), content).expect("the file is written");
    }
    format!("file:///{}/", dir.to_string_lossy().replace('\\', "/"))
}

/// Ten thousand small elements in a document: about a megabyte as a tree.
fn big_document() -> String {
    format!("<d>{}</d>", "<e>text</e>".repeat(10_000))
}

#[test]
fn documents_read_are_counted() {
    let uri = folder(&[("big.xml", &big_document())]);
    let body = format!(r#"<r><xsl:value-of select="count(doc('{uri}big.xml')/d)"/></r>"#);
    assert_eq!(made("", &body, 100 * KIB), "KXLM0003");
    assert_eq!(made("", &body, 0), "<r>1</r>");
    // A document that is not looked into is counted all the same.
    let available = format!(r#"<r><xsl:value-of select="doc-available('{uri}big.xml')"/></r>"#);
    assert_eq!(made("", &available, 100 * KIB), "KXLM0003");
}

#[test]
fn the_same_document_is_counted_once() {
    let uri = folder(&[("big.xml", &big_document())]);
    let body = format!(r#"<r><xsl:value-of select="sum((1 to 1000) ! count(doc('{uri}big.xml')/d))"/></r>"#);
    assert_eq!(made("", &body, 4 * MIB), "<r>1000</r>");
}

#[test]
fn texts_read_are_counted() {
    let uri = folder(&[("big.txt", &"text ".repeat(40_000))]);
    let body = format!(r#"<r><xsl:value-of select="unparsed-text-available('{uri}big.txt')"/></r>"#);
    assert_eq!(made("", &body, 100 * KIB), "KXLM0003");
    assert_eq!(made("", &body, 0), "<r>true</r>");
}

#[test]
fn a_stripped_copy_is_counted() {
    let source = format!("<d>{}</d>", "<e> </e>".repeat(10_000));
    let declarations = r#"<xsl:strip-space elements="*"/>"#;
    let body = r#"<r><xsl:value-of select="count(/d/e[1]/text())"/></r>"#;
    assert_eq!(made_on(declarations, body, &source, 100 * KIB), "KXLM0003");
    assert_eq!(made_on(declarations, body, &source, 0), "<r>0</r>");
    // The document handed over is not what the transformation made.
    assert_eq!(made_on("", body, &source, 100 * KIB), "<r>1</r>");
}

/// Twenty thousand elements, each with an attribute of its own value, in the variable d.
const ELEMENTS: &str = r#"<xsl:variable name="d"><xsl:for-each select="1 to 20000"><e a="{.}"/></xsl:for-each></xsl:variable>"#;

#[test]
fn key_tables_are_counted() {
    let declarations = r#"<xsl:key name="k" match="e" use="@a"/>"#;
    let with = total(declarations, &format!(r#"{ELEMENTS}<r><xsl:value-of select="count(key('k', '7', $d))"/></r>"#));
    let without = total(declarations, &format!(r#"{ELEMENTS}<r><xsl:value-of select="count($d/e[@a = '7'])"/></r>"#));
    assert!(with >= without + 20_000 * 100, "with the key {with}, without {without}");
}

#[test]
fn groups_are_counted() {
    let with = total("", &format!(r#"{ELEMENTS}<r><xsl:for-each-group select="$d/e" group-by="@a"><xsl:if test="position() = last()"><g/></xsl:if></xsl:for-each-group></r>"#));
    let without = total("", &format!(r#"{ELEMENTS}<r><xsl:for-each select="$d/e"><xsl:if test="position() = last()"><g/></xsl:if></xsl:for-each></r>"#));
    assert!(with >= without + 20_000 * 100, "grouped {with}, not grouped {without}");
}

#[test]
fn sort_keys_are_counted() {
    let with = total("", &format!(r#"{ELEMENTS}<r><xsl:for-each select="$d/e"><xsl:sort select="@a"/><xsl:if test="position() = last()"><g/></xsl:if></xsl:for-each></r>"#));
    let without = total("", &format!(r#"{ELEMENTS}<r><xsl:for-each select="$d/e"><xsl:if test="position() = last()"><g/></xsl:if></xsl:for-each></r>"#));
    assert!(with >= without + 20_000 * 50, "sorted {with}, not sorted {without}");
}

#[test]
fn separators_are_counted_before_the_string_is_made() {
    // A megabyte between each two of a million strings: made first and counted after, it would end the process.
    let body = r#"<xsl:variable name="s" select="string-join((1 to 100000) ! 'xxxxxxxxxx')"/><r><xsl:value-of select="1 to 1000000" separator="{$s}"/></r>"#;
    assert_eq!(made("", body, 64 * MIB), "KXLM0003");
    let small = r#"<r a="{(1 to 3) ! 'ab'}"><xsl:value-of select="1 to 3" separator="{'--'}"/></r>"#;
    assert_eq!(made("", small, MIB), r#"<r a="ab ab ab">1--2--3</r>"#);
}

#[test]
fn what_simple_content_throws_away_is_not_added() {
    // The text node a sequence constructor makes for a comment's content is gone when the comment is written.
    let body = r#"<r><xsl:for-each select="1 to 100000"><xsl:comment>c</xsl:comment></xsl:for-each></r>"#;
    let (count, tree) = counted("", body, 1 << 30);
    assert!(count <= 4 * tree, "made {count}, the tree {tree}");
    // While it is made, it may not pass the limit.
    let kept = r#"<r><xsl:value-of><xsl:for-each select="1 to 100000"><xsl:text>a</xsl:text><e/></xsl:for-each></xsl:value-of></r>"#;
    assert_eq!(made("", kept, 16 * MIB), "KXLM0003");
}
