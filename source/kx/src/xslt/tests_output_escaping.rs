//! disable-output-escaping (XSLT 3.0 section 26.2): characters of a final result tree that the serializer writes
//! without escaping them. The expectations are the specification's rules.

use super::test_helpers::{XSL, serialize_xsl};
use super::{CompileOptions, Transformer, compile};
use crate::tree::parse_document;
use crate::xdm::item::Item;
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;

fn sheet(top: &str, body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>{top}<xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>")
}

/// The principal result of the initial template body, serialized with the output declaration's attributes output
/// (and no XML declaration).
fn serialized(output: &str, top: &str, body: &str) -> String {
    serialize_xsl(&sheet(&format!("<xsl:output omit-xml-declaration='yes' {output}/>{top}"), body), None)
}

/// A less-than sign, marked.
const LT: &str = "<xsl:text disable-output-escaping='yes'>&lt;</xsl:text>";

#[test]
fn marked_characters_are_written_unescaped() {
    assert_eq!(serialized("", "", &format!("<r>{LT}</r>")), "<r><</r>");
    assert_eq!(serialized("", "", "<r><xsl:text disable-output-escaping='yes'>&amp;lt;</xsl:text></r>"), "<r>&lt;</r>");
    assert_eq!(serialized("", "", "<r><xsl:value-of select=\"'&lt;b/&gt;'\" disable-output-escaping='yes'/></r>"), "<r><b/></r>");
    assert_eq!(serialized("", "", "<r><xsl:text expand-text='yes' disable-output-escaping='yes'>{'&lt;'}</xsl:text></r>"), "<r><</r>");
    // At the top, outside any element.
    assert_eq!(serialized("", "", LT), "<");
    assert_eq!(serialized("", "", "<r><xsl:text disable-output-escaping='no'>&lt;</xsl:text></r>"), "<r>&lt;</r>");
    assert!(serialized("method='html'", "", "<p><xsl:text disable-output-escaping='yes'>&amp;nbsp;&lt;br&gt;</xsl:text></p>").ends_with("<p>&nbsp;<br></p>"));
}

#[test]
fn marked_and_unmarked_characters_share_a_text_node() {
    assert_eq!(serialized("", "", "<r>a&lt;<xsl:text disable-output-escaping='yes'>&lt;b&gt;</xsl:text>&amp;</r>"), "<r>a&lt;<b>&amp;</r>");
}

#[test]
fn recorded_content_keeps_the_mark() {
    assert_eq!(serialized("", "", &format!("<r><xsl:where-populated><w>{LT}</w></xsl:where-populated></r>")), "<r><w><</w></r>");
    assert_eq!(serialized("", "", &format!("<r><xsl:try>{LT}<xsl:catch/></xsl:try></r>")), "<r><</r>");
}

#[test]
fn temporary_trees_and_simple_content_drop_the_mark() {
    assert_eq!(serialized("", "", &format!("<xsl:variable name='v'><v>{LT}</v></xsl:variable><r><xsl:copy-of select='$v'/></r>")), "<r><v>&lt;</v></r>");
    assert_eq!(serialized("", "", &format!("<r><xsl:attribute name='a'>{LT}</xsl:attribute><xsl:comment>{LT}</xsl:comment></r>")), "<r a=\"&lt;\"><!--<--></r>");
}

#[test]
fn a_marked_character_leaves_the_cdata_section() {
    assert_eq!(
        serialized("cdata-section-elements='title'", "", "<title>This is not <xsl:text disable-output-escaping='yes'>&lt;hr/&gt;</xsl:text> good coding practice</title>"),
        "<title><![CDATA[This is not ]]><hr/><![CDATA[ good coding practice]]></title>"
    );
}

#[test]
fn character_maps_skip_marked_characters() {
    let map = "<xsl:character-map name='m'><xsl:output-character character='x' string='[x]'/></xsl:character-map>";
    assert_eq!(serialized("use-character-maps='m'", map, "<r>x<xsl:text disable-output-escaping='yes'>x</xsl:text></r>"), "<r>[x]x</r>");
    // The text method ignores the mark.
    assert_eq!(serialized("method='text' use-character-maps='m'", map, "x<xsl:text disable-output-escaping='yes'>x&lt;</xsl:text>"), "[x][x]<");
}

#[test]
fn a_character_the_encoding_cannot_hold_is_escaped() {
    assert_eq!(serialized("encoding='iso-8859-1'", "", "<r><xsl:text disable-output-escaping='yes'>&lt;\u{3042}</xsl:text></r>"), "<r><&#x3042;</r>");
    assert!(serialized("method='html' encoding='iso-8859-1'", "", "<p><xsl:text disable-output-escaping='yes'>&lt;br&gt;\u{3042}</xsl:text></p>").ends_with("<p><br>&#12354;</p>"));
}

#[test]
fn a_secondary_result_keeps_the_mark() {
    let xsl = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:output omit-xml-declaration='yes'/><xsl:template match='/'><xsl:result-document href='t.xml'><t>{LT}</t></xsl:result-document></xsl:template></xsl:stylesheet>");
    assert!(super::tests_result_document::serialized(&xsl).ends_with("[file:///out/t.xml] <t><</t>"));
}

#[test]
fn the_attribute_is_yes_or_no() {
    assert_eq!(serialized("", "", "<r><xsl:text disable-output-escaping='maybe'>x</xsl:text></r>"), "XTSE0020");
    assert_eq!(serialized("", "", "<r><xsl:value-of select='1' disable-output-escaping='{1}'/></r>"), "XTSE0020");
}

#[test]
fn the_tree_holds_plain_characters() {
    let xsl = sheet("", "<r>a<xsl:text disable-output-escaping='yes'>&lt;</xsl:text></r>");
    let doc = parse_document(xsl.as_bytes(), &ParseOptions::default()).expect("the stylesheet parses");
    let t = Transformer::new(compile(&doc, &CompileOptions::default()).expect("it compiles"));
    let results = t.run(&mut DynamicContext::default()).expect("it runs");
    let [Item::Node(n)] = results.principal.as_slice() else { panic!("one document node") };
    assert_eq!(n.string_value(), "a<");
    // The mark is on the "<" alone.
    let marked = n.doc.unescaped_within(0, u32::MAX);
    assert_eq!(marked.len(), 1);
    assert_eq!(&n.doc.text[marked[0].0 as usize..marked[0].1 as usize], "<");
}

#[test]
fn a_typed_template_keeps_the_mark() {
    // A template's as attribute leaves its body in its caller's output state (section 25.2).
    let text = format!("<xsl:template name='t' as='text()'>{LT}</xsl:template>");
    assert_eq!(serialized("", &text, "<r><xsl:call-template name='t'/></r>"), "<r><</r>");
    assert_eq!(serialized("", &text, "<xsl:call-template name='t'/>"), "<");
    let element = format!("<xsl:template name='t' as='element()'><e>{LT}</e></xsl:template>");
    assert_eq!(serialized("", &element, "<r><xsl:call-template name='t'/></r>"), "<r><e><</e></r>");
    // Called while a variable is evaluated, it is in temporary output state.
    assert_eq!(serialized("", &text, "<xsl:variable name='v'><v><xsl:call-template name='t'/></v></xsl:variable><r><xsl:copy-of select='$v'/></r>"), "<r><v>&lt;</v></r>");
}

#[test]
fn sorted_items_keep_the_mark() {
    assert_eq!(serialized("", "", &format!("<r><xsl:perform-sort><xsl:sort select='.'/>{LT}</xsl:perform-sort></r>")), "<r><</r>");
}

#[test]
fn a_result_made_from_its_items_keeps_the_mark() {
    // By sequence normalization with an item separator, and serialized without a tree (section 2.3.6).
    assert_eq!(serialized("item-separator='|'", "", &format!("<xsl:sequence select='1'/>{LT}")), "1|<");
    assert_eq!(serialized("build-tree='no'", "", LT), "<");
}

#[test]
fn a_document_node_made_in_final_output_state_keeps_the_mark() {
    // Neither xsl:document nor xsl:copy switches to temporary output state (section 25.2): their content reaches the
    // final result tree through the new document node.
    assert_eq!(serialized("", "", &format!("<r><xsl:document>{LT}</xsl:document></r>")), "<r><</r>");
    assert_eq!(serialized("", "", &format!("<xsl:for-each select=\"parse-xml('&lt;a/&gt;')\"><xsl:copy><r>{LT}</r></xsl:copy></xsl:for-each>")), "<r><</r>");
    let document = format!("<xsl:template name='t' as='document-node()'><xsl:document><d>{LT}</d></xsl:document></xsl:template>");
    assert_eq!(serialized("", &document, "<xsl:call-template name='t'/>"), "<d><</d>");
    // Made while a variable is evaluated, it is in temporary output state.
    assert_eq!(serialized("", "", &format!("<xsl:variable name='v' as='node()'><xsl:document>{LT}</xsl:document></xsl:variable><r><xsl:copy-of select='$v'/></r>")), "<r>&lt;</r>");
}

#[test]
fn a_typed_template_in_recorded_content_keeps_the_mark() {
    // xsl:try, xsl:where-populated and the siblings of xsl:on-empty hold their content back in their caller's output
    // state.
    let text = format!("<xsl:template name='t' as='text()'>{LT}</xsl:template>");
    assert_eq!(serialized("", &text, "<r><xsl:try><xsl:call-template name='t'/><xsl:catch/></xsl:try></r>"), "<r><</r>");
    assert_eq!(serialized("", &text, "<r><xsl:where-populated><w><xsl:call-template name='t'/></w></xsl:where-populated></r>"), "<r><w><</w></r>");
    assert_eq!(serialized("", &text, "<r><xsl:call-template name='t'/><xsl:on-empty>e</xsl:on-empty></r>"), "<r><</r>");
}

/// Serialization 3.1 section 5.1.1: what the output's XML version has not is a serialization error (SERE0006). The
/// characters come from a source that is XML 1.1.
#[test]
fn the_output_writes_only_the_characters_of_its_xml_version() {
    let source = "<?xml version='1.1'?><a>&#1;</a>";
    let sheet = |output: &str, body: &str| format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:output omit-xml-declaration='yes' {output}/><xsl:template match='/'>{body}</xsl:template></xsl:stylesheet>");
    let copy = "<xsl:copy-of select='a'/>";
    assert_eq!(serialize_xsl(&sheet("", copy), Some(source)), "SERE0006");
    assert_eq!(serialize_xsl(&sheet("version='1.1'", copy), Some(source)), "<a>&#x1;</a>");
    assert_eq!(serialize_xsl(&sheet("version='1.1'", "<r a='{a}'/>"), Some(source)), "<r a=\"&#x1;\"/>");
    // XML 1.1 takes its control characters only as character references, which a comment and a processing
    // instruction cannot hold.
    assert_eq!(serialize_xsl(&sheet("version='1.1'", "<r><xsl:comment select='a'/></r>"), Some(source)), "SERE0006");
    assert_eq!(serialize_xsl(&sheet("version='1.1'", "<r><xsl:processing-instruction name='p' select='a'/></r>"), Some(source)), "SERE0006");
    assert_eq!(serialize_xsl(&sheet("version='1.1' method='xhtml'", "<r><xsl:comment select='a'/></r>"), Some(source)), "SERE0006");
    // The html and text methods have no XML version.
    assert_eq!(serialize_xsl(&sheet("method='text'", "<xsl:value-of select='string-length(a)'/>"), Some(source)), "1");
}
