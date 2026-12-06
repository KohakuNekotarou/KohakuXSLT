//! xsl:character-map and use-character-maps (section 26.1): character maps applied by the serializer.

use super::test_helpers::{XSL, run_modules, run_xsl, serialize_xsl};

/// A stylesheet with the declarations top (m: a namespace for names) whose initial template makes body.
fn sheet(top: &str, body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:m='urn:m' exclude-result-prefixes='m'>{top}<xsl:template name='xsl:initial-template'>{body}</xsl:template></xsl:stylesheet>")
}

/// The example of section 26.1: two characters that stand for the delimiters of a JSP expression.
const JSP: &str = "<xsl:character-map name='jsp'><xsl:output-character character='\u{AB}' string='&lt;%'/><xsl:output-character character='\u{BB}' string='%&gt;'/></xsl:character-map>";

/// x, y and z mapped by three maps: a maps x and y, b maps y and z, c uses a and b and maps z itself.
const ABC: &str = "<xsl:character-map name='a'><xsl:output-character character='x' string='a'/><xsl:output-character character='y' string='a'/></xsl:character-map>\
                   <xsl:character-map name='b'><xsl:output-character character='y' string='b'/><xsl:output-character character='z' string='b'/></xsl:character-map>\
                   <xsl:character-map name='c' use-character-maps='a b'><xsl:output-character character='z' string='c'/></xsl:character-map>";

fn with_maps(output: &str, maps: &str, body: &str) -> String {
    serialize_xsl(&sheet(&format!("<xsl:output omit-xml-declaration='yes' {output}/>{maps}"), body), None)
}

#[test]
fn a_mapped_character_is_written_as_its_string_unescaped() {
    assert_eq!(with_maps("use-character-maps='jsp'", JSP, "<r a='\u{AB}=x\u{BB}'>\u{AB}&lt;\u{BB}</r>"), "<r a=\"<%=x%>\"><%&lt;%></r>");
    assert!(with_maps("method='html' use-character-maps='jsp'", JSP, "<p>\u{AB}</p>").ends_with("<p><%</p>"));
    assert_eq!(with_maps("method='text' use-character-maps='jsp'", JSP, "a\u{AB}b"), "a<%b");
    // Not in a CDATA section.
    assert_eq!(with_maps("use-character-maps='jsp' cdata-section-elements='c'", JSP, "<r><c>\u{AB}</c>\u{AB}</r>"), "<r><c><![CDATA[\u{AB}]]></c><%</r>");
}

#[test]
fn the_last_mapping_of_a_character_wins() {
    // Depth-first: a's mappings, then b's, then c's own.
    assert_eq!(with_maps("use-character-maps='c'", ABC, "<r>xyz</r>"), "<r>abc</r>");
    // The maps of one use-character-maps in their order.
    assert_eq!(with_maps("use-character-maps='b a'", ABC, "<r>xyz</r>"), "<r>aab</r>");
    // A map used twice is no error; its mappings count where it is named last.
    assert_eq!(with_maps("use-character-maps='a c a'", ABC, "<r>xyz</r>"), "<r>aac</r>");
    // The xsl:output declarations of one definition put their maps together in declaration order.
    let two = sheet(&format!("<xsl:output omit-xml-declaration='yes' use-character-maps='b'/><xsl:output use-character-maps='a'/>{ABC}"), "<r>xyz</r>");
    assert_eq!(serialize_xsl(&two, None), "<r>aab</r>");
}

#[test]
fn a_name_is_declared_once_at_the_highest_import_precedence() {
    let twice = "<xsl:character-map name='m'><xsl:output-character character='x' string='1'/></xsl:character-map><xsl:character-map name='m'><xsl:output-character character='x' string='2'/></xsl:character-map>";
    assert_eq!(with_maps("use-character-maps='m'", twice, "<r>x</r>"), "XTSE1580");
    // Names are expanded names: m:m is another map.
    let other = "<xsl:character-map name='m'><xsl:output-character character='x' string='1'/></xsl:character-map><xsl:character-map name='m:m'><xsl:output-character character='x' string='2'/></xsl:character-map>";
    assert_eq!(with_maps("use-character-maps='m:m'", other, "<r>x</r>"), "<r>2</r>");
    let module = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>{twice}</xsl:stylesheet>");
    let main = |own: &str| format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:import href='a.xsl'/><xsl:output omit-xml-declaration='yes' use-character-maps='m'/>{own}<xsl:template name='xsl:initial-template'><r>x</r></xsl:template></xsl:stylesheet>");
    // The importing module's map is used; the two it overrides are no error.
    assert_eq!(run_modules(&main("<xsl:character-map name='m'><xsl:output-character character='x' string='main'/></xsl:character-map>"), &[("a.xsl", &module)], None, true), "<r>main</r>");
    assert_eq!(run_modules(&main(""), &[("a.xsl", &module)], None, true), "XTSE1580");
}

#[test]
fn names_are_checked() {
    assert_eq!(with_maps("use-character-maps='nope'", ABC, "<r/>"), "XTSE1590");
    // In a map no output definition uses too.
    assert_eq!(with_maps("", "<xsl:character-map name='d' use-character-maps='nope'/>", "<r/>"), "XTSE1590");
    assert_eq!(with_maps("", "<xsl:character-map name='d' use-character-maps='d'/>", "<r/>"), "XTSE1600");
    assert_eq!(with_maps("", "<xsl:character-map name='d' use-character-maps='e'/><xsl:character-map name='e' use-character-maps='d'/>", "<r/>"), "XTSE1600");
    assert_eq!(with_maps("", "<xsl:character-map use-character-maps='a'/>", "<r/>"), "XTSE0010");
}

#[test]
fn an_output_character_maps_one_character() {
    for character in ["ab", ""] {
        assert_eq!(with_maps("", &format!("<xsl:character-map name='d'><xsl:output-character character='{character}' string='s'/></xsl:character-map>"), "<r/>"), "XTSE0020", "{character}");
    }
    assert_eq!(with_maps("", "<xsl:character-map name='d'><xsl:output-character string='s'/></xsl:character-map>", "<r/>"), "XTSE0010");
    assert_eq!(with_maps("", "<xsl:character-map name='d'><xsl:output-character character='x'/></xsl:character-map>", "<r/>"), "XTSE0010");
    assert_eq!(with_maps("", "<xsl:character-map name='d'><xsl:text>x</xsl:text></xsl:character-map>", "<r/>"), "XTSE0010");
}

#[test]
fn a_result_document_adds_its_maps_after_the_output_definitions() {
    let maps = format!("{JSP}<xsl:character-map name='other'><xsl:output-character character='\u{AB}' string='['/></xsl:character-map>");
    assert_eq!(with_maps("use-character-maps='jsp'", &maps, "<xsl:result-document use-character-maps='other'><r>\u{AB}\u{BB}</r></xsl:result-document>"), "<r>[%></r>");
    assert_eq!(with_maps("", &maps, "<xsl:if test='false()'><xsl:result-document use-character-maps='nope'/></xsl:if>"), "XTSE1590");
}

#[test]
fn character_maps_are_available() {
    assert_eq!(run_xsl(&sheet("", "<xsl:value-of select=\"element-available('xsl:character-map')\"/>"), None), "true");
}

#[test]
fn the_added_meta_element_is_mapped_too() {
    // include-content-type adds the meta element before character expansion (Serialization 3.1 section 4).
    let map = "<xsl:character-map name='m'><xsl:output-character character='c' string='[C]'/><xsl:output-character character='x' string='[X]'/></xsl:character-map>";
    let mapped = "content=\"te[X]t/html; [C]harset=UTF-8\"";
    assert!(with_maps("method='html' use-character-maps='m'", map, "<html><head/></html>").contains(mapped));
    assert!(with_maps("method='xhtml' use-character-maps='m'", map, "<html xmlns='http://www.w3.org/1999/xhtml'><head/></html>").contains(mapped));
}
