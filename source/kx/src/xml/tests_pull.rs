//! Reading a document one event at a time, and a piece at a time: the same events and errors as reading it whole.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::Arc;

use super::pull::XmlEvent;
use super::{EntityResolver, Fetched, ParseOptions, XmlPull, parse_xml_bytes, parse_xml_reader};

/// Gives its bytes `step` at a time.
struct Trickle {
    data: Vec<u8>,
    pos: usize,
    step: usize,
}

impl Read for Trickle {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.step.min(buf.len()).min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Adjacent characters joined: a puller gets a long run in pieces.
fn joined(events: Vec<XmlEvent>) -> Vec<XmlEvent> {
    let mut out: Vec<XmlEvent> = Vec::new();
    for e in events {
        if let (XmlEvent::Characters(more), Some(XmlEvent::Characters(text))) = (&e, out.last_mut()) {
            text.push_str(more);
            continue;
        }
        out.push(e);
    }
    out
}

/// The events of the whole document read whole, or its error described.
fn whole(bytes: &[u8], options: &ParseOptions) -> Result<Vec<XmlEvent>, String> {
    let mut queue = VecDeque::new();
    parse_xml_bytes(bytes, options, &mut queue).map_err(|e| format!("{} {}", e.code, e.describe()))?;
    Ok(joined(queue.into_iter().collect()))
}

fn pulled(mut pull: XmlPull<'_>) -> Result<Vec<XmlEvent>, String> {
    let mut events = Vec::new();
    while let Some(e) = pull.next_event().map_err(|e| format!("{} {}", e.code, e.describe()))? {
        events.push(e);
    }
    Ok(joined(events))
}

/// Reading bytes a few at a time, with a small window and small pieces of text, gives what reading them whole does.
fn same_every_way(bytes: &[u8], options: &ParseOptions) {
    let expected = whole(bytes, options);
    if let Ok(text) = std::str::from_utf8(bytes) {
        let mut queue = VecDeque::new();
        let read = super::parse_xml(text, options, &mut queue).map(|_| joined(queue.into_iter().collect())).map_err(|e| format!("{} {}", e.code, e.describe()));
        assert_eq!(pulled(XmlPull::from_str(text, options)), read, "from_str: {text}");
    }
    for (step, trim, chunk) in [(1, 1, 1), (2, 3, 2), (3, 5, 7), (7, 16, 3), (64, 64, 64), (100_000, 1 << 20, 1 << 16)] {
        let reader = Trickle { data: bytes.to_vec(), pos: 0, step };
        let got = XmlPull::reading(Box::new(reader), options, step, trim, chunk).map_err(|e| format!("{} {}", e.code, e.describe())).and_then(pulled);
        assert_eq!(got, expected, "read {step} at a time, window {trim}, pieces {chunk}: {}", String::from_utf8_lossy(bytes));
    }
    let mut queue = VecDeque::new();
    let pushed = parse_xml_reader(Trickle { data: bytes.to_vec(), pos: 0, step: 5 }, options, &mut queue).map(|_| joined(queue.into_iter().collect())).map_err(|e| format!("{} {}", e.code, e.describe()));
    assert_eq!(pushed, expected, "parse_xml_reader");
}

const DOCUMENTS: &[&str] = &[
    "<a/>",
    "<?xml version='1.0'?>\n<!-- c --><?pi data?>\n<a x='1' y=\"&lt;&#65;>\">text &amp; more<![CDATA[<x>]]>tail</a>\n<!-- after --> ",
    "<!DOCTYPE a [<!ENTITY e 'replaced <b>bold</b> text'><!ENTITY q \"it's\"><!ATTLIST a d CDATA 'dflt' id ID #IMPLIED><!-- ]> --><?p ]>?>]>\n<a id='i'>&e; &q;</a>",
    "<!DOCTYPE r [<!ELEMENT r (s*)><!ELEMENT s (#PCDATA)>]><r>\n  <s> x </s>\r\n  <s/>\n</r>",
    "<p:a xmlns:p='urn:p' xmlns='urn:d'><b p:c='1'><p:d xmlns:p='urn:q'/></b></p:a>",
    "<a>line 1\r\nline 2\rline 3\n<b\r\nattr='v\r\nw'/></a>",
    "<?xml version='1.1'?><a>x\u{85}y\u{2028}z</a>",
    "<a>]]></a>",
    "<a><b></a>",
    "<a>",
    "<a/><b/>",
    "<a/>text",
    "text<a/>",
    "<a x='1' x='2'/>",
    "<a>&undeclared;</a>",
    "<!DOCTYPE a [<!ENTITY e '<b>'>]><a>&e;</a>",
    "<a b='>' c=\"'>'\">&#x10FFFF;</a>",
    "",
    "   ",
    "<a>\u{1}</a>",
];

#[test]
fn documents_read_every_way_give_the_same_events() {
    for doc in DOCUMENTS {
        same_every_way(doc.as_bytes(), &ParseOptions::default());
        same_every_way(doc.as_bytes(), &ParseOptions { element_lines: true, keep_element_content_whitespace: true, ..ParseOptions::default() });
    }
}

#[test]
fn long_documents_read_every_way_give_the_same_events() {
    let mut doc = String::from("<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE r [<!ELEMENT r (i*)>]>\n<r>\n");
    for i in 0..300 {
        doc += &format!("  <i n='{i}' t='x&gt;y'>caf\u{e9} \u{1F600} {i}<!-- {i} --><?p {i}?></i>\r\n");
    }
    doc += "</r>\n";
    let options = ParseOptions { element_lines: true, ..ParseOptions::default() };
    same_every_way(doc.as_bytes(), &options);
    // An error far in: its line and column are the document's.
    let broken = doc.replace("n='250'", "n='250' n='0'");
    same_every_way(broken.as_bytes(), &options);
    assert!(whole(broken.as_bytes(), &options).is_err_and(|e| e.contains(" 254:14: ")), "{:?}", whole(broken.as_bytes(), &options));
}

#[test]
fn encodings_read_a_piece_at_a_time() {
    let text = "<?xml version='1.0' encoding='UTF-16'?><a b='caf\u{e9}'>\u{1F600} \u{3042}</a>";
    let le: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let be: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    for bytes in [[&[0xFF, 0xFE][..], &le].concat(), [&[0xFE, 0xFF][..], &be].concat(), le.clone(), be.clone()] {
        same_every_way(&bytes, &ParseOptions::default());
    }
    // An odd number of bytes; a lone surrogate.
    same_every_way(&[&le[..], &[0x41]].concat(), &ParseOptions::default());
    let lone: Vec<u8> = "<a>".encode_utf16().chain([0xD800u16, 0x41]).chain("</a>".encode_utf16()).flat_map(|u| u.to_le_bytes()).collect();
    same_every_way(&[&[0xFF, 0xFE][..], &lone].concat(), &ParseOptions::default());
    // UTF-8 with a byte-order mark; bytes that are not UTF-8 far in.
    same_every_way("\u{FEFF}<a>\u{e9}</a>".as_bytes(), &ParseOptions::default());
    let mut bad = b"<a>\n".to_vec();
    bad.extend(std::iter::repeat_n(b'x', 100));
    bad.extend([0xC3, 0x28]);
    bad.extend(b"</a>");
    same_every_way(&bad, &ParseOptions::default());
    // ISO-8859-1, US-ASCII (one with a byte that is not), and a mismatch between the mark and the declaration.
    same_every_way(b"<?xml version='1.0' encoding='ISO-8859-1'?><a>caf\xE9</a>", &ParseOptions::default());
    same_every_way(b"<?xml version='1.0' encoding='US-ASCII'?><a>plain</a>", &ParseOptions::default());
    same_every_way(b"<?xml version='1.0' encoding='US-ASCII'?><a>\nnot \xE9</a>", &ParseOptions::default());
    same_every_way(b"\xEF\xBB\xBF<?xml version='1.0' encoding='ISO-8859-1'?><a/>", &ParseOptions::default());
    // An encoding only a hook knows is decoded whole first.
    let hook: super::DecodeHook = Arc::new(|name: &str, bytes: &[u8]| (name == "x-upper").then(|| String::from_utf8_lossy(bytes).to_uppercase()));
    same_every_way(b"<?xml version='1.0' encoding='x-upper'?><a>b</a>", &ParseOptions { decoder: Some(hook), ..ParseOptions::default() });
    same_every_way(b"<?xml version='1.0' encoding='x-unknown'?><a>b</a>", &ParseOptions::default());
}

struct OneEntity;

impl EntityResolver for OneEntity {
    fn fetch(&self, system_id: &str, _base_uri: &str) -> Fetched {
        match system_id {
            "e.xml" => Fetched::Read { bytes: b"<b>from outside</b>".to_vec(), resolved_uri: "http://example.com/e.xml".into() },
            "s.dtd" => Fetched::Read { bytes: b"<!ENTITY f 'from the subset'>".to_vec(), resolved_uri: "http://example.com/s.dtd".into() },
            _ => Fetched::Failed("no such entity".into()),
        }
    }
}

#[test]
fn external_entities_read_a_piece_at_a_time() {
    let options = ParseOptions { resolver: Some(Arc::new(OneEntity)), base_uri: "http://example.com/d.xml".into(), ..ParseOptions::default() };
    same_every_way(b"<!DOCTYPE a SYSTEM 's.dtd' [<!ENTITY e SYSTEM 'e.xml'>]><a>&e; &f;</a>", &options);
    same_every_way(b"<!DOCTYPE a [<!ENTITY e SYSTEM 'none.xml'>]><a>&e;</a>", &options);
}

#[test]
fn a_long_run_of_character_data_comes_in_pieces() {
    let doc = format!("<a>{}</a>", "x".repeat(200_000));
    let options = ParseOptions::default();
    let mut pull = XmlPull::from_str(&doc, &options);
    let mut pieces = Vec::new();
    while let Some(e) = pull.next_event().expect("the document is well-formed") {
        if let XmlEvent::Characters(t) = e {
            pieces.push(t.len());
        }
    }
    assert!(pieces.len() >= 3 && pieces.iter().all(|&n| n <= 64 * 1024 + 4), "{pieces:?}");
    assert_eq!(pieces.iter().sum::<usize>(), 200_000);
}

#[test]
fn white_space_in_element_content_after_a_piece_of_characters_is_characters() {
    // A run that holds other characters is characters, all of it, however it is cut.
    let doc = "<!DOCTYPE r [<!ELEMENT r (s*)>]><r>xy     </r>";
    let options = ParseOptions::default();
    let got = XmlPull::reading(Box::new(Trickle { data: doc.as_bytes().to_vec(), pos: 0, step: 1 }), &options, 1, 1, 2).map(pulled).expect("read");
    assert_eq!(got, whole(doc.as_bytes(), &options));
}

#[test]
fn reading_a_piece_at_a_time_keeps_little_of_the_document_in_memory() {
    // About 4 MB of elements: the text in memory stays near the window, not the document.
    struct Generated {
        left: usize,
        pending: Vec<u8>,
        stage: u8,
    }
    impl Read for Generated {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pending.is_empty() {
                match self.stage {
                    0 => {
                        self.stage = 1;
                        self.pending = b"<r>".to_vec();
                    }
                    1 if self.left > 0 => {
                        self.left -= 1;
                        self.pending = format!("<item n='{}'>some text in it</item>\n", self.left).into_bytes();
                    }
                    1 => {
                        self.stage = 2;
                        self.pending = b"</r>".to_vec();
                    }
                    _ => return Ok(0),
                }
            }
            let n = buf.len().min(self.pending.len());
            buf[..n].copy_from_slice(&self.pending[..n]);
            self.pending.drain(..n);
            Ok(n)
        }
    }
    let options = ParseOptions::default();
    let mut pull = XmlPull::from_reader(Generated { left: 100_000, pending: Vec::new(), stage: 0 }, &options).expect("the start is read");
    let (mut items, mut most) = (0, 0);
    while let Some(e) = pull.next_event().expect("the document is well-formed") {
        if matches!(e, XmlEvent::EndElement) {
            items += 1;
        }
        most = most.max(pull.text_in_memory());
    }
    assert_eq!(items, 100_001);
    assert!(most < 1024 * 1024, "{most} bytes of text were held");
}

/// Every .xml file under KX_XML_CORPUS read every way (cargo test -- --ignored).
#[test]
#[ignore]
fn a_corpus_read_every_way_gives_the_same_events() {
    let Ok(root) = std::env::var("KX_XML_CORPUS") else {
        return;
    };
    let mut stack = vec![std::path::PathBuf::from(root)];
    let mut count = 0;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "xml" || e == "xsl") {
                let bytes = std::fs::read(&path).unwrap_or_default();
                let options = ParseOptions { base_uri: path.display().to_string(), ..ParseOptions::default() };
                let expected = whole(&bytes, &options);
                for (step, trim, chunk) in [(1, 1, 1), (7, 16, 3), (4096, 8192, 4096)] {
                    let got = XmlPull::reading(Box::new(Trickle { data: bytes.clone(), pos: 0, step }), &options, step, trim, chunk).map_err(|e| format!("{} {}", e.code, e.describe())).and_then(pulled);
                    assert_eq!(got, expected, "{} read {step} at a time", path.display());
                }
                count += 1;
            }
        }
    }
    eprintln!("{count} documents");
}

/// Lines and columns counted over pieces are those counted a byte at a time, wherever the pieces are cut.
#[test]
fn lines_counted_a_piece_at_a_time() {
    use super::decoder::LineCounter;
    let one_by_one = |text: &[u8]| {
        let (mut line, mut column, mut cr) = (1u32, 1u32, false);
        for &c in text {
            if c == b'\n' {
                if !cr {
                    line += 1;
                    column = 1;
                }
                cr = false;
            } else if c == b'\r' {
                line += 1;
                column = 1;
                cr = true;
            } else {
                cr = false;
                if c & 0xC0 != 0x80 {
                    column += 1;
                }
            }
        }
        (line, column)
    };
    for text in ["", "a", "ab\ncd", "\n\n", "x\r\ny\rz\n", "\u{e9}\u{3042}\nq\u{1F600}", "a\r", "\r\n\r\n\n\rk"] {
        let bytes = text.as_bytes();
        let expected = one_by_one(bytes);
        for cut in 0..=bytes.len() {
            for cut2 in cut..=bytes.len() {
                let mut c = LineCounter::default();
                c.feed(&bytes[..cut]);
                c.feed(&bytes[cut..cut2]);
                c.feed(&bytes[cut2..]);
                assert_eq!((c.line, c.column), expected, "{text:?} cut at {cut} and {cut2}");
            }
        }
    }
}
