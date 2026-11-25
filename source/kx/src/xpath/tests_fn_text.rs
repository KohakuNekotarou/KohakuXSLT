//! fn:unparsed-text, fn:unparsed-text-lines, fn:unparsed-text-available (F&O 3.1 sections 14.6.5-14.6.7) and
//! fn:json-doc (17.5.2) - M2f Task 3: files in a folder of the test's own, and text resources a host prepares.
//! JSON's backslash-u escapes are written "%u" here; j() turns them into the escape.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::compiler::{compile_xpath, evaluate};
use super::context::{DynamicContext, Limits, StaticContext};
use super::resources::{Resources, TextResource};
use super::test_helpers::{EvalSetup, run_with};
use crate::core::error::XPathError;
use crate::host::write_file;
use crate::xpath::describe::describe_sequence;

fn j(s: &str) -> String {
    s.replace("%u", "\\u")
}

/// A folder of its own for each test, with the files given written into it; the static base URI of a query in it.
fn folder(files: &[(&str, &[u8])]) -> (String, String) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("kx-text-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    // Empty: an earlier run with the same process id leaves its files behind.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.to_string_lossy().into_owned();
    for (name, content) in files {
        write_file(&format!("{dir}\\{name}"), content).unwrap();
    }
    let base = format!("file:///{}/q.xq", dir.replace('\\', "/"));
    (dir, base)
}

fn in_folder(base: &str) -> EvalSetup {
    EvalSetup { base_uri: base.to_owned(), ..EvalSetup::default() }
}

fn evaluated(expression: &str, base: &str, dc: &mut DynamicContext) -> Result<String, XPathError> {
    let sc = StaticContext { base_uri: base.to_owned(), ..StaticContext::default() };
    let compiled = compile_xpath(expression, &sc)?;
    Ok(describe_sequence(&evaluate(&compiled, dc)?))
}

fn shift_jis_decoder() -> crate::xml::DecodeHook {
    Arc::new(|name: &str, bytes: &[u8]| match (name.to_ascii_lowercase().as_str(), bytes) {
        ("shift_jis", []) => Some(String::new()),
        ("shift_jis", [0x82, 0xA0]) => Some("\u{3042}".into()),
        _ => None,
    })
}

#[test]
fn unparsed_text() {
    let (_, base) = folder(&[
        ("t.txt", b"a\nb\r\nc\rd\n"),
        ("gap.txt", b"a\n\nb"),
        ("empty.txt", b""),
        ("bom8.txt", b"\xEF\xBB\xBFhi"),
        ("bom16le.txt", b"\xFF\xFEh\x00i\x00"),
        ("bom16be.txt", b"\xFE\xFF\x00h\x00i"),
        ("t16.txt", b"\x00h\x00i"),
        ("latin.txt", b"caf\xE9"),
        ("broken.txt", b"a\xFFb"),
        ("control.txt", b"a\x01b"),
        ("sjis.txt", b"\x82\xA0"),
    ]);
    let setup = in_folder(&base);
    for (expression, expected) in [
        ("string-length(unparsed-text('t.txt'))", "integer 9"),
        ("unparsed-text-lines('t.txt')", "string \"a\", string \"b\", string \"c\", string \"d\""),
        ("unparsed-text-lines('gap.txt')", "string \"a\", string \"\", string \"b\""),
        ("unparsed-text('empty.txt')", "string \"\""),
        ("unparsed-text-lines('empty.txt')", "()"),
        ("unparsed-text('bom8.txt')", "string \"hi\""),
        ("unparsed-text('bom16le.txt')", "string \"hi\""),
        ("unparsed-text('bom16be.txt')", "string \"hi\""),
        ("unparsed-text('bom8.txt', 'utf-8')", "string \"hi\""),
        ("unparsed-text('t16.txt', 'utf-16')", "string \"hi\""),
        ("unparsed-text('t16.txt', 'UTF-16BE')", "string \"hi\""),
        ("unparsed-text('latin.txt', 'iso-8859-1')", "string \"caf\u{E9}\""),
        ("unparsed-text('t.txt', 'klingon')", "FOUT1190"),
        ("unparsed-text('t.txt', 'k l')", "FOUT1190"),
        ("unparsed-text('t.txt', '123')", "FOUT1190"),
        ("unparsed-text('broken.txt')", "FOUT1200"),
        ("unparsed-text('broken.txt', 'utf-8')", "FOUT1190"),
        ("unparsed-text('control.txt')", "FOUT1190"),
        ("unparsed-text('latin.txt', 'us-ascii')", "FOUT1190"),
        ("unparsed-text('sjis.txt', 'Shift_JIS')", "FOUT1190"),
        ("unparsed-text('t.txt#x')", "FOUT1170"),
        ("unparsed-text('missing.txt')", "FOUT1170"),
        ("unparsed-text('%gg')", "FOUT1170"),
        ("unparsed-text(':/')", "FOUT1170"),
        ("unparsed-text('C:\\x.txt')", "FOUT1170"),
        ("unparsed-text('nul')", "FOUT1170"),
        ("unparsed-text(())", "()"),
        ("unparsed-text-lines(())", "()"),
        ("unparsed-text-available(())", "boolean false"),
        ("unparsed-text-available('t.txt')", "boolean true"),
        ("unparsed-text-available('t.txt', 'utf-8')", "boolean true"),
        ("unparsed-text-available('t.txt', 'klingon')", "boolean false"),
        ("unparsed-text-available('broken.txt')", "boolean false"),
        ("unparsed-text-available('control.txt')", "boolean false"),
        ("unparsed-text-available('t.txt#x')", "boolean false"),
        ("unparsed-text-available('missing.txt')", "boolean false"),
        ("unparsed-text-available('%gg')", "boolean false"),
    ] {
        assert_eq!(run_with(expression, &setup), expected, "{expression}");
    }
    assert_eq!(run_with("unparsed-text('t.txt')", &EvalSetup::default()), "FOUT1170"); // no static base URI
    let decoding = EvalSetup { resources: Some(Arc::new(Resources { decoder: Some(shift_jis_decoder()), ..Resources::files() })), ..in_folder(&base) };
    assert_eq!(run_with("unparsed-text('sjis.txt', 'shift_jis')", &decoding), "string \"\u{3042}\"");
    assert_eq!(run_with("unparsed-text('t.txt', 'klingon')", &decoding), "FOUT1190");
}

#[test]
fn unparsed_text_prepared_by_the_host() {
    // External encoding information comes first, then an XML media type's rules, then $encoding.
    let mut texts = HashMap::new();
    let mut add = |uri: &str, bytes: &[u8], encoding: Option<&str>, media_type: Option<&str>| {
        texts.insert(uri.to_owned(), TextResource { bytes: bytes.to_vec(), encoding: encoding.map(str::to_owned), media_type: media_type.map(str::to_owned) });
    };
    add("http://x/u16.txt", b"\xFF\xFEh\x00i\x00", Some("utf-16"), Some("text/plain"));
    add("http://x/latin.txt", b"caf\xE9", Some("iso-8859-1"), None);
    add("http://x/a.xml", b"<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><a>\xE9</a>", None, Some("application/xml"));
    add("http://x/b.xml", b"<?xml version=\"1.0\" encoding=\"foo\"?><a/>", None, Some("text/svg+xml"));
    let resources = Resources { texts, ..Resources::none() };
    let setup = EvalSetup { base_uri: "http://x/".into(), resources: Some(Arc::new(resources)), ..EvalSetup::default() };
    for (expression, expected) in [
        ("unparsed-text('u16.txt')", "string \"hi\""),
        ("unparsed-text('latin.txt', 'utf-8')", "string \"caf\u{E9}\""),
        ("unparsed-text('latin.txt', 'klingon')", "FOUT1190"),
        ("ends-with(unparsed-text('a.xml'), '<a>\u{E9}</a>')", "boolean true"),
        ("unparsed-text('b.xml')", "FOUT1190"),
        ("unparsed-text('http://x/other.txt')", "FOUT1170"),
    ] {
        assert_eq!(run_with(expression, &setup), expected, "{expression}");
    }
}

#[test]
fn unparsed_text_answers_stay_the_same() {
    let (dir, base) = folder(&[("t.txt", b"one")]);
    let mut dc = DynamicContext::default();
    assert_eq!(evaluated("unparsed-text('t.txt')", &base, &mut dc).unwrap(), "string \"one\"");
    write_file(&format!("{dir}\\t.txt"), b"two").unwrap();
    assert_eq!(evaluated("unparsed-text('t.txt'), unparsed-text-lines('t.txt')", &base, &mut dc).unwrap(), "string \"one\", string \"one\"");
    assert_eq!(evaluated("unparsed-text-available('later.txt')", &base, &mut dc).unwrap(), "boolean false");
    write_file(&format!("{dir}\\later.txt"), b"x").unwrap();
    assert_eq!(evaluated("unparsed-text-available('later.txt')", &base, &mut dc).unwrap(), "boolean false");
    assert_eq!(evaluated("unparsed-text('t.txt')", &base, &mut DynamicContext::default()).unwrap(), "string \"two\"");
}

#[test]
fn unparsed_text_review_focus() {
    let (_, base) = folder(&[("many.txt", "x\n".repeat(100_000).as_bytes()), ("eleven.txt", "x\n".repeat(11).as_bytes())]);
    let started = Instant::now();
    assert_eq!(run_with("count(unparsed-text-lines('many.txt'))", &in_folder(&base)), "integer 100000");
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    let limited = EvalSetup { limits: Limits { max_sequence_length: 10, ..Limits::default() }, ..in_folder(&base) };
    assert_eq!(run_with("count(unparsed-text-lines('eleven.txt'))", &limited), "KXLM0001");
}

#[test]
fn json_doc() {
    let mut u32le = Vec::new();
    for c in "[1]".chars() {
        u32le.extend_from_slice(&(c as u32).to_le_bytes());
    }
    let (_, base) = folder(&[
        ("j.json", br#"{"a":1}"#),
        ("dup.json", br#"{"a":1,"a":2}"#),
        ("control.json", b"{\"k\":\"x\x01y\"}"),
        ("u16.json", b"\xFF\xFE[\x001\x00]\x00"),
        ("u16be.json", b"\x00[\x001\x00]"),
        ("u32.json", &u32le),
        ("bad.json", b"{\"a\":\xFF}"),
        ("syntax.json", b"{\"a\":}"),
    ]);
    let setup = in_folder(&base);
    for (expression, expected) in [
        ("json-doc('j.json')?a", "double 1"),
        ("json-doc('dup.json', map{'duplicates':'reject'})", "FOJS0003"),
        ("json-doc('dup.json')?a", "double 1"),
        ("json-doc(())", "()"),
        ("json-doc('missing.json')", "FOUT1170"),
        ("json-doc('j.json#a')", "FOUT1170"),
        ("json-doc('control.json', map{'fallback':function($s){'[' || $s || ']'}})?k", "string \"x[%u0001]y\""),
        ("string-to-codepoints(json-doc('control.json')?k)", "integer 120, integer 65533, integer 121"),
        ("json-doc('u16.json')?1", "double 1"),
        ("json-doc('u16be.json')?1", "double 1"),
        ("json-doc('u32.json')?1", "double 1"),
        ("json-doc('bad.json')", "FOUT1200"),
        ("json-doc('syntax.json')", "FOJS0001"),
    ] {
        assert_eq!(run_with(&j(expression), &setup), j(expected), "{expression}");
    }
}
