//! External DTDs and entities through the file resolver (ported from the C++ test_xmlparser_external, expectations
//! unchanged). Every test writes its files to a folder of its own: the tests run at the same time.

use std::sync::Arc;

use super::tests::{RecordingReceiver, events_with};
use super::{DecodeHook, ParseOptions, parse_xml_bytes};
use crate::host::{FileEntityResolver, may_read_entity_file, write_file};

/// The folder test `name` writes its external files to (with a sub folder), as UTF-8.
fn folder(name: &str) -> String {
    let dir = std::env::temp_dir().join("kx-test").join("ext").join(name);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    dir.to_string_lossy().into_owned()
}

fn put(dir: &str, name: &str, bytes: impl AsRef<[u8]>) {
    write_file(&format!("{dir}\\{name}"), bytes.as_ref()).unwrap();
}

fn options(dir: &str, with_resolver: bool) -> ParseOptions {
    let hook: DecodeHook = Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes));
    ParseOptions {
        base_uri: format!("{dir}\\doc.xml"),
        decoder: Some(hook),
        resolver: if with_resolver { Some(Arc::new(FileEntityResolver::default())) } else { None },
        ..ParseOptions::default()
    }
}

fn events(dir: &str, xml: &str) -> String {
    events_with(xml.as_bytes(), &options(dir, true)).unwrap_or_else(|e| panic!("rejected: {}", e.describe()))
}

/// "<code>: <message>" of the error, or "accepted".
fn rejection_with(xml: &str, options: &ParseOptions) -> String {
    match events_with(xml.as_bytes(), options) {
        Ok(_) => "accepted".into(),
        Err(e) => format!("{}: {}", e.code, e.message),
    }
}

fn rejection(dir: &str, xml: &str) -> String {
    rejection_with(xml, &options(dir, true))
}

#[test]
fn ext_dtd_declares_entities_and_defaults() {
    let d = folder("declares");
    put(&d, "x.dtd", "<!ENTITY e \"x\"><!ATTLIST a k CDATA \"1\">");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"x.dtd\"><a>&e;</a>"), "startdoc|<a|@k=1|>|t:x|</|enddoc");
}

#[test]
fn ext_internal_subset_wins() {
    let d = folder("internal-wins");
    put(&d, "x2.dtd", "<!ENTITY e \"external\">");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"x2.dtd\" [<!ENTITY e \"internal\">]><a>&e;</a>"), "startdoc|<a|>|t:internal|</|enddoc");
}

#[test]
fn ext_pe_in_internal_subset() {
    let d = folder("pe-internal");
    put(&d, "ents.ent", "<!ENTITY f \"from-pe\">");
    assert_eq!(events(&d, "<!DOCTYPE a [<!ENTITY % ents SYSTEM \"ents.ent\"> %ents;]><a>&f;</a>"), "startdoc|<a|>|t:from-pe|</|enddoc");
}

#[test]
fn ext_pe_inside_declarations() {
    let d = folder("pe-inside");
    put(&d, "y.dtd", "<!ENTITY % att \"k CDATA 'v'\">\n<!ATTLIST a %att;>\n<!ENTITY % types \"p|q\">\n<!ATTLIST a t (%types;) 'q'>");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"y.dtd\"><a/>"), "startdoc|<a|@k=v|@t=q|>|</|enddoc");
}

#[test]
fn ext_conditional_sections() {
    let d = folder("conditional");
    put(&d, "z.dtd", "<!ENTITY % draft \"INCLUDE\"><![%draft;[<!ENTITY d \"in\">]]><![ IGNORE [<!ENTITY d \"out\"> <![INCLUDE[ x ]]> ]]>");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"z.dtd\"><a>&d;</a>"), "startdoc|<a|>|t:in|</|enddoc");
    assert!(rejection(&d, "<!DOCTYPE a [<![INCLUDE[<!ENTITY d 'x'>]]>]><a/>").starts_with("XML-WF")); // not in the internal subset
}

#[test]
fn ext_entity_value_takes_pe_in_external_subset() {
    let d = folder("value-pe");
    put(&d, "w.dtd", "<!ENTITY % p \"pp\"><!ENTITY q \"a%p;b\">");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"w.dtd\"><a>&q;</a>"), "startdoc|<a|>|t:appb|</|enddoc");
}

#[test]
fn ext_general_entity_in_content() {
    let d = folder("general");
    put(&d, "chap.xml", b"<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><c>\x93\xFA</c>");
    assert_eq!(events(&d, "<!DOCTYPE a [<!ENTITY chap SYSTEM \"chap.xml\">]><a>&chap;</a>"), "startdoc|<a|>|<c|>|t:\u{65E5}|</|</|enddoc");
}

#[test]
fn ext_declarations_resolve_relative_to_their_entity() {
    let d = folder("relative");
    put(&d, "sub\\inner.dtd", "<!ENTITY in SYSTEM \"inner.xml\">");
    put(&d, "sub\\inner.xml", "<i/>");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"sub/inner.dtd\"><a>&in;</a>"), "startdoc|<a|>|<i|>|</|</|enddoc");
}

#[test]
fn ext_http_dtd_is_not_read() {
    let d = folder("http-dtd");
    // Refused, not fetched: the document still parses when it needs nothing from the DTD...
    assert_eq!(events(&d, "<!DOCTYPE a PUBLIC \"-//X//DTD X//EN\" \"http://example.com/x.dtd\"><a/>"), "startdoc|<a|>|</|enddoc");
    // ...and an entity it might have declared says which DTD was not read.
    let r = rejection(&d, "<!DOCTYPE a SYSTEM \"http://example.com/x.dtd\"><a>&e;</a>");
    assert!(r.starts_with("XML-WF"), "{r}");
    assert!(r.contains("http://example.com/x.dtd"), "{r}");
}

#[test]
fn ext_resolver_refuses_http_entity() {
    let d = folder("http-entity");
    assert!(rejection(&d, "<!DOCTYPE a [<!ENTITY e SYSTEM \"https://example.com/e.xml\">]><a>&e;</a>").starts_with("XML-IO"));
}

#[test]
fn ext_missing_file_errors() {
    let d = folder("missing");
    let r = rejection(&d, "<!DOCTYPE a SYSTEM \"nope.dtd\"><a/>");
    assert!(r.starts_with("XML-IO"), "{r}");
    assert!(r.contains("nope.dtd"), "{r}");
}

#[test]
fn ext_recursive_external_entity() {
    let d = folder("recursive");
    put(&d, "rec.xml", "x&rec;");
    assert!(rejection(&d, "<!DOCTYPE a [<!ENTITY rec SYSTEM \"rec.xml\">]><a>&rec;</a>").starts_with("XML-WF"));
}

#[test]
fn ext_nesting_is_limited() {
    let d = folder("nesting");
    // n0.ent refers to n1, n1 to n2, ... 70 deep: refused at the limit, not followed to the end.
    let mut decls = String::new();
    for i in 0..70 {
        decls += &format!("<!ENTITY n{i} SYSTEM \"n{i}.ent\">");
        put(&d, &format!("n{i}.ent"), if i + 1 < 70 { format!("&n{};", i + 1) } else { "end".into() });
    }
    assert!(rejection(&d, &format!("<!DOCTYPE a [{decls}]><a>&n0;</a>")).starts_with("XML-LIMIT"));
}

#[test]
fn ext_text_declaration_needs_encoding() {
    let d = folder("text-declaration");
    put(&d, "noenc.xml", "<?xml version=\"1.0\"?><c/>");
    assert!(rejection(&d, "<!DOCTYPE a [<!ENTITY e SYSTEM \"noenc.xml\">]><a>&e;</a>").starts_with("XML-WF"));
    put(&d, "enconly.xml", "<?xml encoding=\"UTF-8\"?><c/>");
    assert_eq!(events(&d, "<!DOCTYPE a [<!ENTITY e SYSTEM \"enconly.xml\">]><a>&e;</a>"), "startdoc|<a|>|<c|>|</|</|enddoc");
}

#[test]
fn ext_conditional_section_must_end_in_its_entity() {
    let d = folder("half");
    put(&d, "half.ent", "<![INCLUDE[<!ENTITY h 'x'>");
    put(&d, "half.dtd", "<!ENTITY % half SYSTEM \"half.ent\"> %half; ]]>");
    assert!(rejection(&d, "<!DOCTYPE a SYSTEM \"half.dtd\"><a/>").starts_with("XML-WF"));
}

#[test]
fn ext_load_external_dtd_off() {
    let d = folder("dtd-off");
    put(&d, "x3.dtd", "<!ENTITY e \"x\">");
    let options = ParseOptions { load_external_dtd: false, ..options(&d, true) };
    assert!(rejection_with("<!DOCTYPE a SYSTEM \"x3.dtd\"><a>&e;</a>", &options).starts_with("XML-WF"));
}

#[test]
fn ext_error_inside_external_dtd_names_it() {
    let d = folder("bad-dtd");
    put(&d, "bad.dtd", "<!ENTITY e \"x\">\n<!BOGUS>");
    let mut r = RecordingReceiver::default();
    let e = parse_xml_bytes(b"<!DOCTYPE a SYSTEM \"bad.dtd\"><a/>", &options(&d, true), &mut r).unwrap_err();
    assert!(e.uri.contains("bad.dtd"), "{}", e.uri);
    assert_eq!(e.line, 2);
}

#[test]
fn ext_resolver_refuses_other_machines_and_devices() {
    let d = folder("machines");
    // An external DTD on another machine or naming a device is not read: nothing is fetched, nothing is opened...
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"\\\\kx.invalid\\share\\x.dtd\"><a/>"), "startdoc|<a|>|</|enddoc");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"//kx.invalid/share/x.dtd\"><a/>"), "startdoc|<a|>|</|enddoc");
    assert_eq!(events(&d, "<!DOCTYPE a SYSTEM \"file://kx.invalid/share/x.dtd\"><a/>"), "startdoc|<a|>|</|enddoc");
    // ...and an entity referenced in content is an error that says it was not read (not that it failed).
    let pipe = rejection(&d, "<!DOCTYPE a [<!ENTITY e SYSTEM \"\\\\.\\pipe\\kx\">]><a>&e;</a>");
    assert!(pipe.starts_with("XML-IO") && pipe.contains("is not read"), "{pipe}");
    let nul = rejection(&d, "<!DOCTYPE a [<!ENTITY e SYSTEM \"NUL\">]><a>&e;</a>");
    assert!(nul.starts_with("XML-IO") && nul.contains("is not read"), "{nul}");
    assert!(rejection(&d, "<!DOCTYPE a [<!ENTITY e SYSTEM \"Nul.txt\">]><a>&e;</a>").starts_with("XML-IO"));
    assert!(rejection(&d, "<!DOCTYPE a [<!ENTITY e SYSTEM \"sub\">]><a>&e;</a>").starts_with("XML-IO")); // a folder
}

#[test]
fn ext_may_read_entity_file() {
    assert!(may_read_entity_file("C:\\dir\\x.dtd", "C:\\dir\\doc.xml").is_ok());
    assert!(may_read_entity_file("C:\\dir\\console.xml", "C:\\dir\\doc.xml").is_ok());
    assert!(may_read_entity_file("C:\\dir\\com10.xml", "C:\\dir\\doc.xml").is_ok());
    // A share is read when the document itself came from that server.
    assert!(may_read_entity_file("\\\\nas\\books\\b.dtd", "\\\\NAS\\books\\b.xml").is_ok());
    assert!(may_read_entity_file("//nas/books/b.dtd", "\\\\nas\\other\\b.xml").is_ok());
    assert!(may_read_entity_file("\\\\evil\\x\\b.dtd", "\\\\nas\\books\\b.xml").is_err());
    let why = may_read_entity_file("\\\\nas\\books\\b.dtd", "C:\\dir\\doc.xml").unwrap_err();
    assert!(why.contains("nas"), "{why}");
    assert!(may_read_entity_file("\\\\?\\C:\\dir\\x.dtd", "C:\\dir\\doc.xml").is_err());
    assert!(may_read_entity_file("\\\\.\\pipe\\x", "C:\\dir\\doc.xml").is_err());
    assert!(may_read_entity_file("C:\\dir\\NUL", "C:\\dir\\doc.xml").is_err());
    assert!(may_read_entity_file("C:\\dir\\nul.txt", "C:\\dir\\doc.xml").is_err());
    assert!(may_read_entity_file("C:\\dir\\com1.xml", "C:\\dir\\doc.xml").is_err());
    assert!(may_read_entity_file("C:\\dir\\LPT9", "C:\\dir\\doc.xml").is_err());
    assert!(may_read_entity_file("C:\\dir\\conout$", "C:\\dir\\doc.xml").is_err());
}

#[test]
fn ext_resolver_size_limit() {
    let d = folder("size");
    put(&d, "big.ent", "x".repeat(300));
    let options = ParseOptions { resolver: Some(Arc::new(FileEntityResolver { max_bytes: 200 })), ..options(&d, true) };
    let message = rejection_with("<!DOCTYPE a [<!ENTITY e SYSTEM \"big.ent\">]><a>&e;</a>", &options);
    assert!(message.starts_with("XML-IO") && message.contains("larger"), "{message}");
}

#[test]
fn ext_external_subset_counts_toward_the_expansion_limit() {
    let d = folder("expansion");
    put(&d, "x4.dtd", format!("<!-- {} -->", "x".repeat(200)));
    let options = ParseOptions { max_entity_expansion: 100, ..options(&d, true) };
    assert!(rejection_with("<!DOCTYPE a SYSTEM \"x4.dtd\"><a/>", &options).starts_with("XML-LIMIT"));
}

#[test]
fn ext_without_resolver_keeps_m0_behaviour() {
    let d = folder("no-resolver");
    put(&d, "x.dtd", "<!ENTITY e \"x\">");
    let r = rejection_with("<!DOCTYPE a SYSTEM \"x.dtd\"><a>&e;</a>", &options(&d, false));
    assert!(r.starts_with("XML-WF") && r.contains("external"), "{r}");
}

#[test]
fn ext_utf8_bytes_in_an_entity_are_checked_where_reading_meets_them() {
    let d = folder("utf8-reading-order");
    put(&d, "bad.ent", b"x\x01\xFF");
    let error = events_with(b"<!DOCTYPE a [<!ENTITY e SYSTEM 'bad.ent'>]><a>&e;</a>", &options(&d, true)).unwrap_err();
    assert_eq!((error.code, error.line, error.column), ("XML-WF", 1, 2), "{}", error.describe());
    assert!(error.uri.ends_with("bad.ent"), "{}", error.uri);
    put(&d, "bad2.ent", b"xy\xFF");
    let error = events_with(b"<!DOCTYPE a [<!ENTITY e SYSTEM 'bad2.ent'>]><a>&e;</a>", &options(&d, true)).unwrap_err();
    assert_eq!((error.code, error.line, error.column), ("XML-ENC", 1, 3), "{}", error.describe());
    assert!(error.uri.ends_with("bad2.ent"), "{}", error.uri);
}
