//! The DTD's tests (ported from the C++ test_xmlparser_dtd, expectations unchanged).

use super::tests::{RecordingReceiver, events};
use super::{ParseOptions, parse_xml};

/// "<code>: <message>" of the error, or "accepted".
fn rejection(xml: &str) -> String {
    let mut r = RecordingReceiver::default();
    match parse_xml(xml, &ParseOptions::default(), &mut r) {
        Ok(_) => "accepted".into(),
        Err(e) => format!("{}: {}", e.code, e.message),
    }
}

#[test]
fn dtd_internal_entity_with_markup() {
    assert_eq!(events("<!DOCTYPE a [<!ENTITY e \"<b>x</b>\">]><a>&e;</a>"), "startdoc|<a|>|<b|>|t:x|</|</|enddoc");
}

#[test]
fn dtd_default_attribute_added() {
    assert_eq!(events("<!DOCTYPE a [<!ATTLIST a x CDATA \"1\" y CDATA #IMPLIED z CDATA #FIXED 'f'>]><a/>"), "startdoc|<a|@x=1|@z=f|>|</|enddoc");
    assert_eq!(events("<!DOCTYPE a [<!ATTLIST a x CDATA \"1\">]><a x=\"2\"/>"), "startdoc|<a|@x=2|>|</|enddoc");
}

#[test]
fn dtd_first_attribute_declaration_binds() {
    assert_eq!(events("<!DOCTYPE a [<!ATTLIST a x CDATA \"1\"><!ATTLIST a x CDATA \"2\">]><a/>"), "startdoc|<a|@x=1|>|</|enddoc");
}

#[test]
fn dtd_id_attribute_flagged() {
    assert_eq!(
        events("<!DOCTYPE a [<!ATTLIST a i ID #IMPLIED r IDREFS #IMPLIED>]><a i=\" k1 \" r=\"k1  k2\"/>"),
        "startdoc|<a|@i=k1#id|@r=k1 k2#idrefs|>|</|enddoc"
    );
}

#[test]
fn dtd_xml_id_is_always_an_id() {
    assert_eq!(events("<a xml:id=\" k \"/>"), "startdoc|<a|@{http://www.w3.org/XML/1998/namespace}xml:id=k#id|>|</|enddoc");
}

#[test]
fn dtd_nmtokens_value_normalized() {
    assert_eq!(events("<!DOCTYPE a [<!ATTLIST a t NMTOKENS #IMPLIED e (p|q) 'p'>]><a t=\" a  b \"/>"), "startdoc|<a|@t=a b|@e=p|>|</|enddoc");
}

#[test]
fn dtd_entity_in_attribute_is_normalized() {
    // The character reference in the entity value is expanded when the entity is declared, so the attribute sees
    // a literal TAB and normalizes it to a space (XML 1.0 section 3.3.3).
    assert_eq!(events("<!DOCTYPE a [<!ENTITY e \"v&#x9;w\">]><a x=\"&e;\"/>"), "startdoc|<a|@x=v w|>|</|enddoc");
    // A reference that survives into the replacement text keeps its TAB.
    assert_eq!(events("<!DOCTYPE a [<!ENTITY e \"v&#38;#x9;w\">]><a x=\"&e;\"/>"), "startdoc|<a|@x=v\tw|>|</|enddoc");
    assert!(rejection("<!DOCTYPE a [<!ENTITY e \"&#60;\">]><a x=\"&e;\"/>").starts_with("XML-WF"));
}

#[test]
fn dtd_parameter_entity_between_declarations() {
    assert_eq!(events("<!DOCTYPE a [<!ENTITY % p \"<!ENTITY e 'x'>\"> %p;]><a>&e;</a>"), "startdoc|<a|>|t:x|</|enddoc");
}

#[test]
fn dtd_comments_and_pis_in_the_subset_are_not_reported() {
    assert_eq!(events("<!DOCTYPE a [<!-- c --><?p x?><!ELEMENT a (#PCDATA)><!NOTATION n SYSTEM 'n'>]><a/>"), "startdoc|<a|>|</|enddoc");
    assert_eq!(events("<!DOCTYPE a><a/>"), "startdoc|<a|>|</|enddoc");
}

#[test]
fn dtd_info_reports_the_external_subset_and_unparsed_entities() {
    let mut r = RecordingReceiver::default();
    let dtd = parse_xml(
        "<!DOCTYPE a PUBLIC \"-//X//EN\" \"a.dtd\" [<!NOTATION gif SYSTEM 'gif'><!ENTITY pic SYSTEM 'p.gif' NDATA gif>]><a/>",
        &ParseOptions::default(),
        &mut r,
    )
    .unwrap();
    assert!(dtd.has_doctype);
    assert!(dtd.has_external_subset);
    assert_eq!(dtd.root_name, "a");
    assert_eq!(dtd.public_id, "-//X//EN");
    assert_eq!(dtd.system_id, "a.dtd");
    assert_eq!(dtd.unparsed_entities.len(), 1);
    assert_eq!(dtd.unparsed_entities[0].name, "pic");
    assert_eq!(dtd.unparsed_entities[0].system_id, "p.gif");
    assert_eq!(dtd.unparsed_entities[0].uri, "p.gif");
    assert_eq!(dtd.unparsed_entities[0].notation, "gif");
}

#[test]
fn dtd_undeclared_entity_with_external_subset_mentions_it() {
    let r = rejection("<!DOCTYPE a SYSTEM \"a.dtd\"><a>&e;</a>");
    assert!(r.starts_with("XML-WF"), "{r}");
    assert!(r.contains("external"), "{r}");
}

#[test]
fn dtd_billion_laughs_hits_limit() {
    let mut doc = String::from("<!DOCTYPE a [<!ENTITY l0 \"lol\">");
    for i in 1..=9 {
        doc += &format!("<!ENTITY l{i} \"");
        for _ in 0..10 {
            doc += &format!("&l{};", i - 1);
        }
        doc += "\">";
    }
    doc += "]><a>&l9;</a>";
    assert!(rejection(&doc).starts_with("XML-LIMIT"));
    // The same expansion in an attribute value.
    let attr = format!("{}<a x=\"&l9;\"/>", &doc[..doc.len() - "<a>&l9;</a>".len()]);
    assert!(rejection(&attr).starts_with("XML-LIMIT"));
}

#[test]
fn dtd_recursive_entity_rejected() {
    assert!(rejection("<!DOCTYPE a [<!ENTITY a1 \"&a2;\"><!ENTITY a2 \"&a1;\">]><a>&a1;</a>").starts_with("XML-WF"));
    assert!(rejection("<!DOCTYPE a [<!ENTITY a1 \"&a1;\">]><a x='&a1;'/>").starts_with("XML-WF"));
}

#[test]
fn dtd_unbalanced_entity_rejected() {
    assert!(rejection("<!DOCTYPE a [<!ENTITY e \"<b>\">]><a>&e;</b></a>").starts_with("XML-WF"));
    assert!(rejection("<!DOCTYPE a [<!ENTITY e \"</a>\">]><a>&e;</a>").starts_with("XML-WF"));
}

#[test]
fn dtd_parameter_entity_inside_a_declaration_rejected() {
    // WFC "PEs in Internal Subset": not inside a markup declaration in the internal subset.
    assert!(rejection("<!DOCTYPE a [<!ENTITY % p \"x\"><!ENTITY e \"%p;\">]><a/>").starts_with("XML-WF"));
}

#[test]
fn dtd_white_space_in_element_content_is_told_apart() {
    // XML 1.0 section 2.10: white space in the content of an element declared to hold elements only.
    let dtd = "<!DOCTYPE r [<!ELEMENT r (a | m | e | y)*><!ELEMENT a (r?)><!ELEMENT m (#PCDATA | a)*><!ELEMENT e EMPTY><!ELEMENT y ANY>]>";
    let content = |xml: &str| events(format!("{dtd}{xml}")).replace("startdoc|", "").replace("|enddoc", "");
    assert_eq!(content("<r>\n <a> </a>\t<a/>\n</r>"), "<r|>|s:2|<a|>|s:1|</|s:1|<a|>|</|s:1|</");
    // Mixed content, ANY, an element not declared: characters.
    assert_eq!(content("<r><m> <a/> </m><y> </y><u> </u></r>"), "<r|>|<m|>|t: |<a|>|</|t: |</|<y|>|t: |</|<u|>|t: |</|</");
    // Around a comment and a processing instruction: each run by itself.
    assert_eq!(content("<r> <!--c--> <?p?> </r>"), "<r|>|s:1|c:c|s:1|pi:p |s:1|</");
    // A character reference is no white space of the grammar, nor is other text: characters, the whole run.
    assert_eq!(content("<r> &#x20; <a/></r>"), "<r|>|t:   |<a|>|</|</");
    assert_eq!(content("<r> x <a/></r>"), "<r|>|t: x |<a|>|</|</");
    // An entity's replacement text is content like any other.
    assert_eq!(events("<!DOCTYPE r [<!ELEMENT r (a*)><!ENTITY s ' '>]><r>&s;<a/></r>"), "startdoc|<r|>|s:1|<a|>|</|</|enddoc");
    // The first declaration of an element binds.
    assert_eq!(events("<!DOCTYPE r [<!ELEMENT r (a*)><!ELEMENT r (#PCDATA)>]><r> </r>"), "startdoc|<r|>|s:1|</|enddoc");
    assert_eq!(events("<!DOCTYPE r [<!ELEMENT r (#PCDATA)><!ELEMENT r (a*)>]><r> </r>"), "startdoc|<r|>|t: |</|enddoc");
    // White space inside the declaration, a prefixed name.
    assert_eq!(events("<!DOCTYPE p:r [<!ELEMENT p:r\n(\n a , b )\n>]><p:r xmlns:p='u'> </p:r>"), "startdoc|<{u}p:r xmlns:p=u|>|s:1|</|enddoc");
    // Kept as characters when asked.
    let mut r = RecordingReceiver::default();
    parse_xml("<!DOCTYPE r [<!ELEMENT r (a*)>]><r> </r>", &ParseOptions { keep_element_content_whitespace: true, ..ParseOptions::default() }, &mut r).expect("parses");
    assert_eq!(r.joined(), "startdoc|<r|>|t: |</|enddoc");
    // A declaration that is not one.
    assert!(rejection("<!DOCTYPE r [<!ELEMENT >]><r/>").starts_with("XML-WF"));
    assert!(rejection("<!DOCTYPE r [<!ELEMENT r (a*)]><r/>").starts_with("XML-WF"));
}
