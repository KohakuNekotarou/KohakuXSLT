//! The XML output method (Serialization 3.1 section 5) through fn:serialize - M2h Task 2: escaping, encodings,
//! CDATA sections, the document type declaration, indentation and character maps. The cases follow the
//! specification's rules and qt3tests' fn/serialize.xml.

use std::time::{Duration, Instant};

use super::test_helpers::run;

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

/// serialize(parse-xml(xml), params) as an expression; xml is written in an XPath string between apostrophes.
fn s(xml: &str, params: &str) -> String {
    format!("serialize(parse-xml('{xml}'), {params})")
}

fn string(text: &str) -> String {
    format!("string \"{text}\"")
}

#[test]
fn xml_normalization_form() {
    // Serialization 3.1 sections 4 (character maps, then normalization, then escaping) and 5.1.9 - M2g Task 2.
    let form = |f: &str| format!("map{{'normalization-form': '{f}'}}");
    check(&[
        (&s("<a>e&#x301;</a>", &form("NFC")), &string("<a>\u{E9}</a>")),
        (&s("<a>&#xE9;</a>", &form("NFD")), &string("<a>e\u{301}</a>")),
        (&s("<a x=\"e&#x301;\"/>", &form("NFC")), &string("<a x=\"\u{E9}\"/>")),
        (&s("<a>&#xFB01;</a>", &form("NFKC")), &string("<a>fi</a>")),
        (&s("<a>&#xFB01;</a>", &form("NFKD")), &string("<a>fi</a>")),
        (&s("<a>e&#x301;</a>", &form("none")), &string("<a>e\u{301}</a>")),
        (&s("<a>e&#x301;</a>", &form("nfc")), "SESU0011"),
        (&s("<a>e&#x301;</a>", &form("NFX")), "SESU0011"),
        // A character the character map replaced is not normalized; the others are.
        (&s("<a>&#xE9;x&#xC5;</a>", "map{'normalization-form': 'NFD', 'use-character-maps': map{'\u{E9}': 'E'}}"), &string("<a>ExA\u{30A}</a>")),
        (&s("<a>e&#x301;</a>", "map{'normalization-form': 'NFC', 'cdata-section-elements': QName('', 'a')}"), &string("<a><![CDATA[\u{E9}]]></a>")),
        // fully-normalized: NFC, and no text or attribute value may start with a composing character.
        (&s("<a>e&#x301;</a>", &form("fully-normalized")), &string("<a>\u{E9}</a>")),
        (&s("<a>x&#x301;</a>", &form("fully-normalized")), &string("<a>x\u{301}</a>")),
        (&s("<a>&#x301;x</a>", &form("fully-normalized")), "SERE0012"),
        (&s("<a x=\"&#x301;\"/>", &form("fully-normalized")), "SERE0012"),
        (&s("<a><b/>&#x301;x</a>", &form("fully-normalized")), "SERE0012"),
    ]);
}

#[test]
fn xml_escapes() {
    check(&[
        ("serialize(codepoints-to-string((97, 13, 98, 133, 8232, 127, 9, 10)))", &string("a&#xD;b&#x85;&#x2028;&#x7F;\t\n")),
        (&s("<a x=\"&#9;&#10;&#13;&#x85;&#x2028;&#x80;&gt;\"/>", "()"), &string("<a x=\"&#x9;&#xA;&#xD;&#x85;&#x2028;&#x80;&gt;\"/>")),
        (&s("<a>&gt;&lt;&amp;\"</a>", "()"), &string("<a>&gt;&lt;&amp;\"</a>")),
    ]);
}

#[test]
fn xml_encodings() {
    check(&[
        (&s("<a x=\"&#xE9;\">&#xE9;&#x1F600;</a>", "map{'encoding': 'US-ASCII'}"), &string("<a x=\"&#xE9;\">&#xE9;&#x1F600;</a>")),
        (&s("<a>&#xE9;&#x153;</a>", "map{'encoding': 'ISO-8859-1'}"), &string("<a>\u{E9}&#x153;</a>")),
        ("serialize(parse-xml(concat('<a><!--', codepoints-to-string(233), '--></a>')), map{'encoding': 'US-ASCII'})", "SERE0008"),
        ("serialize(parse-xml(concat('<a><?p ', codepoints-to-string(233), '?></a>')), map{'encoding': 'US-ASCII'})", "SERE0008"),
        ("serialize(parse-xml(concat('<', codepoints-to-string(233), '/>')), map{'encoding': 'US-ASCII'})", "SERE0008"),
        ("serialize(parse-xml(concat('<a ', codepoints-to-string(233), '=\"1\"/>')), map{'encoding': 'US-ASCII'})", "SERE0008"),
        (&s("<a/>", "map{'encoding': 'US-ASCII', 'omit-xml-declaration': false()}"), &string("<?xml version=\"1.0\" encoding=\"US-ASCII\"?><a/>")),
    ]);
}

#[test]
fn xml_cdata_sections() {
    let cdata = "map{'cdata-section-elements': (QName('', 'b'), QName('urn:p', 'b'))}";
    check(&[
        (&s("<a xmlns:p=\"urn:p\"><b>bold</b><p:b>BOLD</p:b><c>x</c></a>", cdata), &string("<a xmlns:p=\"urn:p\"><b><![CDATA[bold]]></b><p:b><![CDATA[BOLD]]></p:b><c>x</c></a>")),
        (&s("<a><b>a]]&gt;b</b></a>", cdata), &string("<a><b><![CDATA[a]]]]><![CDATA[>b]]></b></a>")),
        (&s("<a><b>a&#xE9;b</b></a>", "map{'cdata-section-elements': QName('', 'b'), 'encoding': 'US-ASCII'}"), &string("<a><b><![CDATA[a]]>&#xE9;<![CDATA[b]]></b></a>")),
        (&s("<a><b/></a>", cdata), &string("<a><b/></a>")),
        (&s("<a><b>x</b></a>", "map{'cdata-section-elements': [QName('', 'b')]}"), &string("<a><b><![CDATA[x]]></b></a>")),
    ]);
}

#[test]
fn xml_document_type_declaration() {
    check(&[
        (&s("<r/>", "map{'doctype-system': 'a.dtd'}"), &string("<!DOCTYPE r SYSTEM \"a.dtd\"><r/>")),
        (&s("<r/>", "map{'doctype-system': 'a.dtd', 'doctype-public': '-//X//EN'}"), &string("<!DOCTYPE r PUBLIC \"-//X//EN\" \"a.dtd\"><r/>")),
        (&s("<r/>", "map{'doctype-public': '-//X//EN'}"), &string("<r/>")),
        (&s("<r/>", "map{'doctype-system': 'a\"b.dtd'}"), &string("<!DOCTYPE r SYSTEM 'a\"b.dtd'><r/>")),
        (
            &s("<!--c--><r/>", "map{'omit-xml-declaration': false(), 'doctype-system': 'a.dtd'}"),
            &string("<?xml version=\"1.0\" encoding=\"UTF-8\"?><!--c--><!DOCTYPE r SYSTEM \"a.dtd\"><r/>"),
        ),
        ("serialize((parse-xml('<a/>'), parse-xml('<b/>')), map{'doctype-system': 'x'})", "SEPM0004"),
        ("serialize(('t', parse-xml('<a/>')), map{'doctype-system': 'x'})", "SEPM0004"),
        ("serialize((parse-xml('<a/>'), parse-xml('<b/>')), map{'omit-xml-declaration': false(), 'standalone': true()})", "SEPM0004"),
        (&s("<a/>", "map{'omit-xml-declaration': false(), 'version': '1.1', 'undeclare-prefixes': true()}"), &string("<?xml version=\"1.1\" encoding=\"UTF-8\"?><a/>")),
    ]);
}

#[test]
fn xml_indentation() {
    let indent = "map{'indent': true()}";
    check(&[
        (&s("<doc><title>T</title><p>Some <code>c</code> text</p></doc>", indent), &string("<doc>\n  <title>T</title>\n  <p>Some <code>c</code> text</p>\n</doc>")),
        (&s("<doc><p><b>x</b><i>y</i></p></doc>", indent), &string("<doc>\n  <p>\n    <b>x</b>\n    <i>y</i>\n  </p>\n</doc>")),
        (&s("<doc><p><b>x</b><i>y</i></p></doc>", "map{'indent': true(), 'suppress-indentation': QName('', 'p')}"), &string("<doc>\n  <p><b>x</b><i>y</i></p>\n</doc>")),
        (
            &s("<doc><p xml:space=\"preserve\"><b>x</b> <i>y</i></p></doc>", indent),
            &string("<doc>\n  <p xml:space=\"preserve\"><b>x</b> <i>y</i></p>\n</doc>"),
        ),
        (&s("<a> </a>", indent), &string("<a> </a>")),
        (&s("<a>\n     <b/>\n</a>", indent), &string("<a>\n  <b/>\n</a>")),
        (&s("<a><b/><!--c--><?p x?></a>", indent), &string("<a>\n  <b/>\n  <!--c-->\n  <?p x?>\n</a>")),
        (&s("<a><!--c--></a>", indent), &string("<a><!--c--></a>")),
        (&s("<a>x<b/>y</a>", indent), &string("<a>x<b/>y</a>")),
        (&s("<doc><p><b>x</b><i>y</i></p></doc>", "map{'indent': false()}"), &string("<doc><p><b>x</b><i>y</i></p></doc>")),
    ]);
}

#[test]
fn xml_character_maps() {
    check(&[
        (&s("<a x=\"$\">x$y</a>", "map{'use-character-maps': map{'$': '\u{A3}'}}"), &string("<a x=\"\u{A3}\">x\u{A3}y</a>")),
        (&s("<a>a&lt;c</a>", "map{'use-character-maps': map{'<': '<b>'}}"), &string("<a>a<b>c</a>")),
        (&s("<a><b>$</b></a>", "map{'use-character-maps': map{'$': '\u{A3}'}, 'cdata-section-elements': QName('', 'b')}"), &string("<a><b><![CDATA[$]]></b></a>")),
        (&s("<a>$</a>", "map{'use-character-maps': map{'$': '\u{A3}'}, 'encoding': 'US-ASCII'}"), "SERE0008"),
        (&s("<a>]]&gt;</a>", "()"), &string("<a>]]&gt;</a>")),
        (&s("<a>$</a>", "map{'use-character-maps': map{'$': '&amp;'}}"), &string("<a>&amp;</a>")),
    ]);
}

#[test]
fn xml_review_focus() {
    // Deep nesting with indentation: bounded indentation, output proportional to the input, no recursion.
    let started = Instant::now();
    check(&[(
        "let $x := string-join((1 to 100000) ! '<a>') || 'x' || string-join((1 to 100000) ! '</a>') return string-length(serialize(parse-xml($x), map{'indent': true()})) lt 40 * string-length($x)",
        "boolean true",
    )]);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
