//! The parser's tests (ported from the C++ tests test_decoder, test_xmlparser_core, _ns and _xml11, expectations
//! unchanged) and the receivers they record events with.

use std::sync::Arc;

use super::receiver::{ATTR_IS_ID, ATTR_IS_IDREFS, Name, NamespaceDecl, Receiver};
use super::{DecodeHook, ParseOptions, parse_xml_bytes};
use crate::core::error::XmlError;

/// Writes every event down as a short string: startdoc / enddoc, "<name" (+ " xmlns:p=uri" per declaration),
/// "@name=value" (+ "#id" / "#idrefs"), ">" (end of start tag), "</", "t:text", "c:comment", "pi:target data". A name
/// prints as local, prefix:local, and with "{uri}" in front when it has a namespace.
#[derive(Default)]
pub(crate) struct RecordingReceiver {
    pub events: Vec<String>,
}

fn shown(name: &Name<'_>) -> String {
    let mut s = String::new();
    if !name.uri.is_empty() {
        s += &format!("{{{}}}", name.uri);
    }
    if !name.prefix.is_empty() {
        s += &format!("{}:", name.prefix);
    }
    s + name.local
}

impl RecordingReceiver {
    pub fn joined(&self) -> String {
        self.events.join("|")
    }
}

impl Receiver for RecordingReceiver {
    fn start_document(&mut self, _base_uri: &str) {
        self.events.push("startdoc".into());
    }
    fn end_document(&mut self) {
        self.events.push("enddoc".into());
    }
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        let mut s = format!("<{}", shown(&name));
        for d in declared_here {
            s += &if d.prefix.is_empty() { format!(" xmlns={}", d.uri) } else { format!(" xmlns:{}={}", d.prefix, d.uri) };
        }
        self.events.push(s);
    }
    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        let mut s = format!("@{}={}", shown(&name), value);
        if flags & ATTR_IS_ID != 0 {
            s += "#id";
        }
        if flags & ATTR_IS_IDREFS != 0 {
            s += "#idrefs";
        }
        self.events.push(s);
    }
    fn end_start_tag(&mut self) {
        self.events.push(">".into());
    }
    fn end_element(&mut self) {
        self.events.push("</".into());
    }
    fn element_content_whitespace(&mut self, text: &str) {
        self.events.push(format!("s:{}", text.len()));
    }
    fn characters(&mut self, text: &str) {
        self.events.push(format!("t:{text}"));
    }
    fn comment(&mut self, text: &str) {
        self.events.push(format!("c:{text}"));
    }
    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.events.push(format!("pi:{target} {data}"));
    }
}

/// Counts events without keeping them (for very large inputs).
#[derive(Default)]
pub(crate) struct CountingReceiver {
    pub starts: usize,
    pub ends: usize,
    pub documents: usize,
}

impl Receiver for CountingReceiver {
    fn start_document(&mut self, _base_uri: &str) {
        self.documents += 1;
    }
    fn end_document(&mut self) {
        self.documents += 1;
    }
    fn start_element(&mut self, _name: Name<'_>, _declared_here: &[NamespaceDecl]) {
        self.starts += 1;
    }
    fn attribute(&mut self, _name: Name<'_>, _value: &str, _flags: u8) {}
    fn end_start_tag(&mut self) {}
    fn end_element(&mut self) {
        self.ends += 1;
    }
    fn characters(&mut self, _text: &str) {}
    fn comment(&mut self, _text: &str) {}
    fn processing_instruction(&mut self, _target: &str, _data: &str) {}
}

/// The events of parsing `bytes` with `options`, or the error.
pub(crate) fn events_with(bytes: &[u8], options: &ParseOptions) -> Result<String, XmlError> {
    let mut r = RecordingReceiver::default();
    parse_xml_bytes(bytes, options, &mut r)?;
    Ok(r.joined())
}

pub(crate) fn events(bytes: impl AsRef<[u8]>) -> String {
    events_with(bytes.as_ref(), &ParseOptions::default()).unwrap_or_else(|e| panic!("rejected: {}", e.describe()))
}

/// "code line:column" of the error, or "accepted".
pub(crate) fn error_at(bytes: impl AsRef<[u8]>) -> String {
    match events_with(bytes.as_ref(), &ParseOptions::default()) {
        Ok(_) => "accepted".into(),
        Err(e) => format!("{} {}:{}", e.code, e.line, e.column),
    }
}

pub(crate) fn code(bytes: impl AsRef<[u8]>, options: &ParseOptions) -> String {
    match events_with(bytes.as_ref(), options) {
        Ok(_) => "accepted".into(),
        Err(e) => e.code.into(),
    }
}

const NIHON: &str = "\u{65E5}\u{672C}";

fn windows() -> ParseOptions {
    let hook: DecodeHook = Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes));
    ParseOptions { decoder: Some(hook), ..ParseOptions::default() }
}

/// ASCII text as UTF-16 code units, little- or big-endian.
fn utf16(ascii: &str, big_endian: bool) -> Vec<u8> {
    ascii.bytes().flat_map(|c| if big_endian { [0, c] } else { [c, 0] }).collect()
}

// ---- test_decoder

#[test]
fn decode_utf8_bom() {
    assert_eq!(events(b"\xEF\xBB\xBF<a/>"), "startdoc|<a|>|</|enddoc");
}

#[test]
fn decode_utf16le_bom_japanese() {
    let mut bytes = b"\xFF\xFE".to_vec();
    bytes.extend(utf16("<a>", false));
    bytes.extend(b"\xE5\x65\x2C\x67"); // U+65E5 U+672C, little-endian
    bytes.extend(utf16("</a>", false));
    assert_eq!(events(&bytes), format!("startdoc|<a|>|t:{NIHON}|</|enddoc"));
}

#[test]
fn decode_utf16be_no_bom_with_decl() {
    let bytes = utf16("<?xml version='1.0' encoding='UTF-16'?><a>x</a>", true);
    assert_eq!(events(&bytes), "startdoc|<a|>|t:x|</|enddoc");
}

#[test]
fn decode_utf16_surrogate_pair() {
    let mut bytes = b"\xFE\xFF".to_vec();
    bytes.extend(utf16("<a>", true));
    bytes.extend(b"\xD8\x3D\xDE\x00"); // U+1F600
    bytes.extend(utf16("</a>", true));
    assert_eq!(events(&bytes), "startdoc|<a|>|t:\u{1F600}|</|enddoc");
    let mut lone = b"\xFE\xFF".to_vec();
    lone.extend(utf16("<a>", true));
    lone.extend(b"\xD8\x3D"); // a high surrogate with nothing after it
    lone.extend(utf16("</a>", true));
    assert_eq!(code(&lone, &ParseOptions::default()), "XML-ENC");
}

#[test]
fn decode_latin1_declared() {
    assert_eq!(events(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>\xE9</a>"), "startdoc|<a|>|t:\u{E9}|</|enddoc");
}

#[test]
fn decode_shift_jis_via_host() {
    let bytes = b"<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><a>\x93\xFA\x96\x7B</a>";
    assert_eq!(events_with(bytes, &windows()).unwrap(), format!("startdoc|<a|>|t:{NIHON}|</|enddoc"));
    assert_eq!(code(bytes, &ParseOptions::default()), "XML-ENC"); // with no host decoder it is refused, not misread
}

#[test]
fn decode_euc_jp_via_host() {
    let bytes = b"<?xml version=\"1.0\" encoding=\"EUC-JP\"?><a>\xC6\xFC\xCB\xDC</a>";
    assert_eq!(events_with(bytes, &windows()).unwrap(), format!("startdoc|<a|>|t:{NIHON}|</|enddoc"));
}

#[test]
fn decode_unknown_encoding_errors() {
    assert_eq!(code(b"<?xml version=\"1.0\" encoding=\"x-unknown\"?><a/>", &ParseOptions::default()), "XML-ENC");
    assert_eq!(code(b"<?xml version=\"1.0\" encoding=\"x-unknown\"?><a/>", &windows()), "XML-ENC");
}

#[test]
fn decode_declared_utf8_but_bytes_are_bad() {
    assert_eq!(code(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\xE9</a>", &ParseOptions::default()), "XML-ENC");
    assert_eq!(code(b"<?xml version=\"1.0\" encoding=\"US-ASCII\"?><a>\xE9</a>", &ParseOptions::default()), "XML-ENC");
}

#[test]
fn decode_bom_and_declaration_must_agree() {
    assert_eq!(code(b"\xEF\xBB\xBF<?xml version='1.0' encoding='ISO-8859-1'?><a/>", &ParseOptions::default()), "XML-ENC");
    let mut bytes = b"\xFF\xFE".to_vec();
    bytes.extend(utf16("<?xml version='1.0' encoding='UTF-8'?><a/>", false));
    assert_eq!(code(&bytes, &ParseOptions::default()), "XML-ENC");
}

// ---- test_xmlparser_core

#[test]
fn parse_records_events_in_order() {
    assert_eq!(
        events("<a x=\"1\"><!--c--><?p d?>t<![CDATA[<z>]]>&amp;&#x65E5;</a>"),
        "startdoc|<a|@x=1|>|c:c|pi:p d|t:t|t:<z>|t:&\u{65E5}|</|enddoc"
    );
}

#[test]
fn parse_prolog_and_epilog_misc() {
    assert_eq!(
        events("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<!--c-->\n<a/>\n<?p?>\n"),
        "startdoc|c:c|<a|>|</|pi:p |enddoc"
    );
}

#[test]
fn parse_qualified_names_resolve() {
    assert_eq!(events("<p:a xmlns:p='u' xmlns:q='v' q:x='1'/>"), "startdoc|<{u}p:a xmlns:p=u xmlns:q=v|@{v}q:x=1|>|</|enddoc");
}

#[test]
fn parse_normalizes_newlines() {
    assert_eq!(events("<a>x\r\ny\rz</a>"), "startdoc|<a|>|t:x\ny\nz|</|enddoc");
}

#[test]
fn parse_attribute_value_normalization() {
    assert_eq!(events("<a x=\"a&#x9;b\nc\" y='p\r\nq' z=\"&lt;&#60;\"/>"), "startdoc|<a|@x=a\tb c|@y=p q|@z=<<|>|</|enddoc");
}

#[test]
fn parse_rejects_wf_errors() {
    assert_eq!(error_at("<a>"), "XML-WF 1:4"); // not closed
    assert_eq!(error_at("<a/><b/>"), "XML-WF 1:5"); // a second root
    assert_eq!(error_at("<a b=\"<\"/>"), "XML-WF 1:7"); // '<' in an attribute value
    assert_eq!(error_at("<a>]]></a>"), "XML-WF 1:4"); // ']]>' in content
    assert_eq!(error_at("<a><!-- x -- y --></a>"), "XML-WF 1:11"); // '--' in a comment
    assert_eq!(error_at("<a x=\"1\" x=\"2\"/>"), "XML-WF 1:10"); // the same attribute twice
    assert_eq!(error_at("<a/><?xml version='1.0'?>"), "XML-WF 1:5"); // XML declaration not at the start
    assert_eq!(error_at("<a></b>"), "XML-WF 1:4"); // end tag of another element
    assert_eq!(error_at("<a>&nope;</a>"), "XML-WF 1:4"); // undeclared entity
    assert_eq!(error_at("<a>\x01</a>"), "XML-WF 1:4"); // not a Char
    assert_eq!(error_at("<a>\n  <b>\n</a>"), "XML-WF 3:1"); // </a> while <b> is open
    assert_eq!(error_at("<a><?xml x?></a>"), "XML-WF 1:4"); // PI target 'xml'
    assert_eq!(error_at("<?xml encoding='UTF-8'?><a/>"), "XML-WF 1:7"); // no version
    assert_eq!(error_at(""), "XML-WF 1:1"); // no root element
    assert_eq!(error_at(b"<a>\xE6\x97</a>"), "XML-ENC 1:4"); // a broken UTF-8 sequence
    assert_eq!(error_at("<a>&#xD800;</a>"), "XML-WF 1:4"); // a reference to a surrogate
}

#[test]
fn utf8_bytes_are_checked_where_reading_meets_them() {
    // The first problem in reading order is the one reported, as when the text is decoded as it is read (the C++
    // parser's way): a character that is not allowed before bytes that are not UTF-8 is the error.
    assert_eq!(error_at(b"<a>\x01\xE6\x97</a>"), "XML-WF 1:4");
    assert_eq!(error_at(b"\xEF\xBB\xBF<a>\x01\xFF</a>"), "XML-WF 1:4"); // after a byte-order mark too
    assert_eq!(error_at(b"<a>ok\xFF<</a>"), "XML-ENC 1:6"); // the bytes come before the '<'
    assert_eq!(error_at(b"<a\xFF/>"), "XML-ENC 1:3"); // in a name
    assert_eq!(error_at(b"<a x='\xFF'/>"), "XML-ENC 1:7"); // in an attribute value
    assert_eq!(error_at(b"<a/><!--\xFF-->"), "XML-ENC 1:9"); // in a comment after the root element
    assert_eq!(error_at(b"<a/>\xFF"), "XML-ENC 1:5"); // after the root element
    assert_eq!(error_at(b"<a>\n<b>\xFF"), "XML-ENC 2:4"); // not "not closed": the bytes are what stops it
}

#[test]
fn parse_truncated_inputs_never_crash() {
    let doc = "<?xml version=\"1.0\"?><!--c--><r a=\"1\" b='&amp;'><x>t&#x65E5;\u{672C}</x><![CDATA[q]]><?p d?><y/></r>".as_bytes();
    let accepted = (0..doc.len()).filter(|&n| events_with(&doc[..n], &ParseOptions::default()).is_ok()).count();
    assert_eq!(accepted, 0);
    assert!(!events(doc).is_empty()); // the whole document parses
}

#[test]
fn parse_100k_deep_nesting() {
    let depth = 100_000;
    let doc = "<a>".repeat(depth) + &"</a>".repeat(depth);
    let mut r = CountingReceiver::default();
    parse_xml_bytes(doc.as_bytes(), &ParseOptions::default(), &mut r).unwrap();
    assert_eq!(r.starts + r.ends + r.documents, 2 * depth + 2);
}

// ---- test_xmlparser_ns

#[test]
fn ns_default_and_prefixed() {
    assert_eq!(
        events("<a xmlns=\"u1\" xmlns:p=\"u2\"><p:b c=\"1\" p:d=\"2\"/></a>"),
        "startdoc|<{u1}a xmlns=u1 xmlns:p=u2|>|<{u2}p:b|@c=1|@{u2}p:d=2|>|</|</|enddoc"
    );
}

#[test]
fn ns_default_undeclaration() {
    assert_eq!(events("<a xmlns=\"u\"><b xmlns=\"\"/></a>"), "startdoc|<{u}a xmlns=u|>|<b xmlns=|>|</|</|enddoc");
}

#[test]
fn ns_undeclared_prefix_errors() {
    assert_eq!(error_at("<p:a/>"), "XML-NS 1:2");
    assert_eq!(error_at("<a q:x=\"1\"/>"), "XML-NS 1:4");
}

#[test]
fn ns_scope_ends_with_its_element() {
    assert_eq!(error_at("<r><a xmlns:p=\"u\"/><p:b/></r>"), "XML-NS 1:21");
}

#[test]
fn ns_duplicate_expanded_attribute_errors() {
    assert_eq!(error_at("<a xmlns:p=\"u\" xmlns:q=\"u\" p:x=\"1\" q:x=\"2\"/>"), "XML-NS 1:36");
}

#[test]
fn many_attributes_find_the_one_given_twice() {
    let many: String = (0..40).map(|i| format!(" a{i}=\"1\"")).collect();
    assert_eq!(error_at(&format!("<a{many} a7=\"2\"/>")), format!("XML-WF 1:{}", many.len() + 4));
    assert_eq!(events(&format!("<a{many}/>")).matches("|@a").count(), 40);
    let prefixed = format!("<a xmlns:p=\"u\" xmlns:q=\"u\"{many} p:x=\"1\" q:x=\"2\"/>");
    assert_eq!(error_at(&prefixed), format!("XML-NS 1:{}", prefixed.rfind("q:x").unwrap() + 1));
}

#[test]
fn ns_xml_prefix_is_predeclared() {
    assert_eq!(events("<a xml:lang=\"en\"/>"), "startdoc|<a|@{http://www.w3.org/XML/1998/namespace}xml:lang=en|>|</|enddoc");
    assert_eq!(events("<a xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"/>"), "startdoc|<a|>|</|enddoc");
}

#[test]
fn ns_bad_declarations_and_names() {
    assert_eq!(error_at("<a xmlns:p=\"\"/>"), "XML-NS 1:4");
    assert_eq!(error_at("<a xmlns:xml=\"x\"/>"), "XML-NS 1:4");
    assert_eq!(error_at("<a xmlns:xmlns=\"x\"/>"), "XML-NS 1:4");
    assert_eq!(error_at("<a xmlns:p=\"http://www.w3.org/2000/xmlns/\"/>"), "XML-NS 1:4");
    assert_eq!(error_at("<a xmlns=\"http://www.w3.org/XML/1998/namespace\"/>"), "XML-NS 1:4");
    assert_eq!(error_at("<a:b:c xmlns:a=\"u\"/>"), "XML-NS 1:2");
    assert_eq!(error_at("<a :x=\"1\"/>"), "XML-NS 1:4");
}

#[test]
fn ns_default_does_not_apply_to_attributes() {
    assert_eq!(events("<a xmlns=\"u\" x=\"1\"/>"), "startdoc|<{u}a xmlns=u|@x=1|>|</|enddoc");
}

// ---- test_xmlparser_xml11

const XML11: &str = "<?xml version='1.1'?>";

fn code11(xml: &str) -> String {
    code(xml, &ParseOptions::default())
}

#[test]
fn xml11_char_reference_to_control() {
    assert_eq!(events(format!("{XML11}<a>&#x1;&#x1F;</a>")), "startdoc|<a|>|t:\u{1}\u{1F}|</|enddoc");
    assert_eq!(events(format!("{XML11}<a x='&#x7;'/>")), "startdoc|<a|@x=\u{7}|>|</|enddoc");
}

#[test]
fn xml10_still_rejects_control_reference() {
    assert_eq!(code11("<?xml version='1.0'?><a>&#x1;</a>"), "XML-WF");
    assert_eq!(code11("<a>&#x1;</a>"), "XML-WF");
}

#[test]
fn xml11_raw_restricted_char_rejected() {
    assert_eq!(code11(&format!("{XML11}<a>\u{80}</a>")), "XML-WF"); // U+0080
    assert_eq!(code11(&format!("{XML11}<a>\u{7F}</a>")), "XML-WF"); // U+007F
    assert_eq!(code11("<a>\u{80}\u{7F}</a>"), "accepted"); // allowed in 1.0
    assert_eq!(events(format!("{XML11}<a>&#x80;</a>")), "startdoc|<a|>|t:\u{80}|</|enddoc"); // by reference it is fine
}

#[test]
fn xml11_nel_and_lsep_are_line_ends() {
    assert_eq!(events(format!("{XML11}<a>x\u{85}y\u{2028}z\r\u{85}w</a>")), "startdoc|<a|>|t:x\ny\nz\nw|</|enddoc");
    assert_eq!(events(format!("{XML11}<a k='x\u{85}y'/>")), "startdoc|<a|@k=x y|>|</|enddoc");
    // In 1.0 they are ordinary characters.
    assert_eq!(events("<a>x\u{85}y</a>"), "startdoc|<a|>|t:x\u{85}y|</|enddoc");
}

#[test]
fn xml11_prefix_undeclaration() {
    assert_eq!(code11(&format!("{XML11}<a xmlns:p='u'><b xmlns:p=''><p:c/></b></a>")), "XML-NS");
    assert_eq!(
        events(format!("{XML11}<a xmlns:p='u'><b xmlns:p=''/><p:c/></a>")),
        "startdoc|<a xmlns:p=u|>|<b xmlns:p=|>|</|<{u}p:c|>|</|</|enddoc"
    );
    assert_eq!(code11("<a xmlns:p='u'><b xmlns:p=''/></a>"), "XML-NS"); // still an error in 1.0
}

#[test]
fn parsing_stops_when_it_is_told_to() {
    use std::sync::atomic::{AtomicU32, Ordering};
    // Asked now and then: not for every element, and soon enough.
    let many: String = std::iter::once("<r>".to_owned()).chain((0..100_000).map(|i| format!("<e a=\"{i}\"/>"))).chain(std::iter::once("</r>".to_owned())).collect();
    let asked = Arc::new(AtomicU32::new(0));
    let counter = asked.clone();
    let never = ParseOptions { stop: Some(Arc::new(move || counter.fetch_add(1, Ordering::Relaxed) == u32::MAX)), ..ParseOptions::default() };
    let mut all = RecordingReceiver::default();
    parse_xml_bytes(many.as_bytes(), &never, &mut all).expect("nothing stops it");
    let times = asked.load(Ordering::Relaxed);
    assert!((10..=100).contains(&times), "asked {times} times for 100,000 elements");
    let stopping = ParseOptions { stop: Some(Arc::new(|| true)), base_uri: "many.xml".to_owned(), ..ParseOptions::default() };
    let mut some = RecordingReceiver::default();
    let stopped = parse_xml_bytes(many.as_bytes(), &stopping, &mut some).expect_err("it is stopped");
    assert_eq!((stopped.code, stopped.uri.as_str()), ("KXLM0002", "many.xml"));
    assert!(some.events.len() < all.events.len() / 10, "{} of {} events", some.events.len(), all.events.len());
    // A document that is one long text is asked about too.
    let long = format!("<r>{}</r>", "text ".repeat(200_000));
    assert_eq!(parse_xml_bytes(long.as_bytes(), &stopping, &mut RecordingReceiver::default()).expect_err("it is stopped").code, "KXLM0002");
    // A small document is read whatever the answer would be: nobody asks.
    assert!(parse_xml_bytes(b"<r><e/></r>", &stopping, &mut RecordingReceiver::default()).is_ok());
}

#[test]
fn parsing_stops_among_what_is_no_element() {
    use std::sync::atomic::{AtomicU32, Ordering};
    // Comments, processing instructions, CDATA sections and the declarations of a DTD are steps of the reading too.
    let within = |piece: &str| format!("<r>{}</r>", piece.repeat(100_000));
    let declared: String = std::iter::once("<!DOCTYPE r [".to_owned()).chain((0..100_000).map(|i| format!("<!ELEMENT e{i} EMPTY>"))).chain(std::iter::once("]><r/>".to_owned())).collect();
    let before = format!("{}<r/>", "<!--c-->".repeat(100_000));
    for document in [within("<!--c-->"), within("<?p d?>"), within("<![CDATA[c]]>"), declared, before] {
        let asked = Arc::new(AtomicU32::new(0));
        let counter = asked.clone();
        let options = ParseOptions { stop: Some(Arc::new(move || counter.fetch_add(1, Ordering::Relaxed) >= 3)), ..ParseOptions::default() };
        let read = parse_xml_bytes(document.as_bytes(), &options, &mut RecordingReceiver::default());
        assert_eq!(read.map(|_| ()).map_err(|e| e.code), Err("KXLM0002"), "{}", &document[..40]);
    }
}
