//! Serialization parameters given as an output:serialization-parameters element (Serialization 3.1 section 3.1 and
//! the schema of appendix B) and the checks of their combinations - M2h Task 1. The cases follow qt3tests'
//! fn/serialize.xml.

use super::params::{ExpandedName, Method, SerializationParams};
use crate::tree::{NodeRef, parse_document};
use crate::xml::ParseOptions;

const OUTPUT: &str = "http://www.w3.org/2010/xslt-xquery-serialization";

/// The parameters of <output:serialization-parameters>inside</...>, or the error's code.
fn read(inside: &str) -> Result<SerializationParams, String> {
    read_with("", inside)
}

fn read_with(root_attributes: &str, inside: &str) -> Result<SerializationParams, String> {
    let xml = format!("<output:serialization-parameters xmlns:output=\"{OUTPUT}\" {root_attributes}>{inside}</output:serialization-parameters>");
    let doc = parse_document(xml.as_bytes(), &ParseOptions::default()).unwrap();
    SerializationParams::from_element(&NodeRef::document_element(&doc)).map_err(|e| e.code)
}

fn code(inside: &str) -> String {
    match read(inside) {
        Ok(_) => "no error".into(),
        Err(code) => code,
    }
}

fn name(uri: &str, local: &str) -> ExpandedName {
    ExpandedName { uri: uri.into(), local: local.into() }
}

#[test]
fn params_defaults() {
    let p = SerializationParams::default();
    assert_eq!(p.method, Method::Xml);
    assert!(p.omit_xml_declaration && !p.indent && p.escape_uri_attributes && p.include_content_type);
    assert_eq!((p.version.as_str(), p.encoding.as_str(), p.normalization_form.as_str()), ("1.0", "utf-8", "none"));
    assert_eq!((p.standalone, p.html_version, p.item_separator.as_deref()), (None, Some(5.0), None));
    assert_eq!(p.json_node_output_method, Method::Xml);
    let empty = read("").unwrap();
    assert_eq!(empty.method, Method::Xml);
    assert!(empty.omit_xml_declaration);
}

#[test]
fn params_from_element() {
    let p = read(r#"<output:method value="xml"/><output:indent value=" yes "/><output:standalone value=" no "/><output:omit-xml-declaration value="0"/>"#).unwrap();
    assert!(p.indent && !p.omit_xml_declaration);
    assert_eq!(p.standalone, Some(false));
    assert_eq!(read(r#"<output:standalone value="omit"/>"#).unwrap().standalone, None);
    assert_eq!(read(r#"<output:method value="json"/>"#).unwrap().method, Method::Json);
    assert_eq!(read(r#"<output:method value=" Q{}html "/>"#).unwrap().method, Method::Html);
    let lists = read_with(
        r#"xmlns:p="urn:p" xmlns="urn:d""#,
        r#"<output:cdata-section-elements value="p:a p:b c Q{u}d"/><output:suppress-indentation value=""/>"#,
    )
    .unwrap();
    assert_eq!(lists.cdata_section_elements, vec![name("urn:p", "a"), name("urn:p", "b"), name("urn:d", "c"), name("u", "d")]);
    assert!(lists.suppress_indentation.is_empty());
    let maps = read(r#"<output:use-character-maps><output:character-map character="$" map-string="&#xA3;"/><output:character-map character="%" map-string=""/></output:use-character-maps>"#).unwrap();
    assert_eq!(maps.use_character_maps, vec![('$', "\u{A3}".to_owned()), ('%', String::new())]);
    let more = read(r#"<output:item-separator value=" | "/><output:html-version value="4.01"/><output:encoding value="US-ASCII"/><output:doctype-system value="a.dtd"/><output:doctype-public value="-//X//EN"/>"#).unwrap();
    assert_eq!(more.item_separator.as_deref(), Some(" | "));
    assert_eq!(more.html_version, Some(4.01));
    assert_eq!((more.encoding.as_str(), more.doctype_system.as_deref(), more.doctype_public.as_deref()), ("US-ASCII", Some("a.dtd"), Some("-//X//EN")));
    // Elements and attributes of other namespaces are read past.
    let vendor = read(r#"<output:indent value="yes"/><vendor:xindent xmlns:vendor="http://vendor.example.com/" value="yes"/>"#).unwrap();
    assert!(vendor.indent);
    assert!(read_with(r#"xmlns:v="urn:v" v:x="1""#, r#"<output:indent v:y="2" value="yes"/>"#).unwrap().indent);
}

#[test]
fn params_element_errors() {
    for (inside, expected) in [
        (r#"<output:indent value="maybe"/>"#, "SEPM0017"),
        (r#"<output:xindent value="yes"/>"#, "SEPM0017"),
        (r#"<indent value="yes"/>"#, "SEPM0017"),
        (r#"<output:indent value="yes" value2="no"/>"#, "SEPM0017"),
        (r#"<output:indent/>"#, "SEPM0017"),
        (r#"<output:indent value="yes"><x/></output:indent>"#, "SEPM0017"),
        (r#"<output:indent value="yes">x</output:indent>"#, "SEPM0017"),
        (r#"<output:method value="nonsense"/>"#, "SEPM0017"),
        (r#"<output:cdata-section-elements value="undeclared:a"/>"#, "SEPM0017"),
        (r#"<output:html-version value="five"/>"#, "SEPM0017"),
        (r#"<output:encoding value="1utf"/>"#, "SEPM0017"),
        (r#"<output:doctype-system value="a'b&quot;c"/>"#, "SEPM0017"),
        (r#"<output:doctype-public value="caf&#xE9;"/>"#, "SEPM0017"),
        (r#"<output:indent value="yes"/><output:indent value="yes"/>"#, "SEPM0019"),
        (r#"<v:indent-spaces xmlns:v="urn:v" value="3"/><v:indent-spaces xmlns:v="urn:v" value="2"/>"#, "SEPM0019"),
        (r#"<output:use-character-maps><output:character-map character="$$" map-string="x"/></output:use-character-maps>"#, "SEPM0017"),
        (r#"<output:use-character-maps><output:character-map character="$" map-string="a" exchange-rate="1.80"/></output:use-character-maps>"#, "SEPM0017"),
        (r#"<output:use-character-maps><output:character-mapping character="%" map-string="x"/></output:use-character-maps>"#, "SEPM0017"),
        (r#"<output:use-character-maps><output:character-map character="$" map-string="a"/><output:character-map character="$" map-string="b"/></output:use-character-maps>"#, "SEPM0018"),
        (r#"<output:indent value="yes"/> "#, "no error"),
    ] {
        assert_eq!(code(inside), expected, "{inside}");
    }
    assert_eq!(read_with(r#"value2="no""#, "").map(|_| ()), Err("SEPM0017".to_owned()));
}

#[test]
fn params_checks() {
    let checked = |change: fn(&mut SerializationParams)| {
        let mut p = SerializationParams::default();
        change(&mut p);
        p.check().map_err(|e| e.code)
    };
    assert_eq!(checked(|_| {}), Ok(()));
    assert_eq!(checked(|p| p.standalone = Some(true)), Err("SEPM0009".into()));
    assert_eq!(
        checked(|p| {
            p.version = "1.1".into();
            p.doctype_system = Some("a.dtd".into());
        }),
        Err("SEPM0009".into())
    );
    assert_eq!(
        checked(|p| {
            p.omit_xml_declaration = false;
            p.standalone = Some(true);
        }),
        Ok(())
    );
    assert_eq!(checked(|p| p.undeclare_prefixes = true), Err("SEPM0010".into()));
    assert_eq!(checked(|p| p.encoding = "klingon".into()), Err("SESU0007".into()));
    assert_eq!(checked(|p| p.encoding = "ISO-8859-1".into()), Ok(()));
    assert_eq!(checked(|p| p.version = "1.2".into()), Err("SESU0013".into()));
    assert_eq!(checked(|p| p.normalization_form = "NFC".into()), Ok(()));
    assert_eq!(checked(|p| p.normalization_form = "fully-normalized".into()), Ok(()));
    assert_eq!(checked(|p| p.normalization_form = "NFX".into()), Err("SESU0011".into()));
    assert_eq!(
        checked(|p| {
            p.method = Method::Html;
            p.html_version = Some(6.0);
        }),
        Err("SESU0013".into())
    );
    assert_eq!(
        checked(|p| {
            p.method = Method::Html;
            p.html_version = Some(4.01);
        }),
        Ok(())
    );
}
