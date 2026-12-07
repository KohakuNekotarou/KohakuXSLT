//! The JSON reader and the decoding of JSON strings (RFC 7159; F&O 3.1 sections 17.5.1 and 17.5.3). JSON's
//! backslash-u escapes are written "%u" here and turned into them by j() before use.

use super::{Escaping, Event, RawString, Reader, is_xml_char};

/// s with each "%u" made a JSON backslash-u escape.
fn j(s: &str) -> String {
    s.replace("%u", "\\u")
}

/// The events of text, one word each, or the byte offset of the error.
fn events(text: &str) -> Result<Vec<String>, usize> {
    let text = j(text);
    let mut reader = Reader::new(&text);
    let mut out = Vec::new();
    loop {
        match reader.next_event() {
            Ok(None) => return Ok(out),
            Ok(Some(e)) => out.push(match e {
                Event::StartObject => "{".to_owned(),
                Event::EndObject => "}".to_owned(),
                Event::StartArray => "[".to_owned(),
                Event::EndArray => "]".to_owned(),
                Event::Key(k) => format!("key:{}", k.0),
                Event::String(s) => format!("str:{}", s.0),
                Event::Number(n) => format!("num:{n}"),
                Event::Boolean(b) => format!("bool:{b}"),
                Event::Null => "null".to_owned(),
            }),
            Err(e) => return Err(e.offset),
        }
    }
}

#[test]
fn json_reader_events() {
    assert_eq!(events(r#"{"a":[1,true,null,"x"]}"#).unwrap(), ["{", "key:a", "[", "num:1", "bool:true", "null", "str:x", "]", "}"]);
    assert_eq!(events(" \t\n\r[ 1 , -2.5e+3 ]\r\n ").unwrap(), ["[", "num:1", "num:-2.5e+3", "]"]);
    assert_eq!(events("\u{FEFF}[1]").unwrap(), ["[", "num:1", "]"]);
    assert_eq!(events(r#""a\"b""#).unwrap(), [r#"str:a\"b"#]);
    assert_eq!(events(r#""%u0041%uD834""#).unwrap(), [j("str:%u0041%uD834")]);
    assert_eq!(events("false").unwrap(), ["bool:false"]);
    assert_eq!(events("0").unwrap(), ["num:0"]);
    assert_eq!(events("-0.0E-0").unwrap(), ["num:-0.0E-0"]);
    assert_eq!(events(r#"{"":{},"b":[[]]}"#).unwrap(), ["{", "key:", "{", "}", "key:b", "[", "[", "]", "]", "}"]);
    assert_eq!(events("\"\u{1D11E}\"").unwrap(), ["str:\u{1D11E}"]);
}

#[test]
fn json_reader_errors() {
    for bad in [
        "",
        "   ",
        "{error}",
        "{}extra token",
        "{1:1}",
        "{true:1}",
        r#"{"key" 1}"#,
        r#"{"key" :1 2}"#,
        "[+1]",
        "[01]",
        "[1234A]",
        r#"["123\"]"#,
        r#"["123%u234"]"#,
        r#"{"key":123,}"#,
        r#"["key":123,]"#,
        "[1,]",
        "[.3]",
        "[1.]",
        "[1e]",
        "[-]",
        r#"["a\x20"]"#,
        r#"["\s"]"#,
        r#"["\1"]"#,
        "['x']",
        "[FALSE]",
        "[nul]",
        "[\"a\nb\"]",
        "[\"a\u{1}b\"]",
        "[",
        "]",
        r#"{"a"}"#,
        r#"{"a":}"#,
        "[1]\u{FEFF}",
        "\u{FEFF}\u{FEFF}[1]",
        r#"{"a":1}}"#,
        "[1 2]",
        r#""%u12G4""#,
        r#""abc"#,
    ] {
        assert!(events(bad).is_err(), "{bad:?} was accepted");
    }
}

/// The decoded string, with each fallback call shown as <the escape>.
fn decode(raw: &str, escaping: Escaping) -> (String, Vec<String>) {
    let raw = j(raw);
    let mut calls = Vec::new();
    let out = RawString(&raw)
        .decode::<()>(escaping, crate::core::xmlchars::XmlVersion::V1_0, &mut |escape| {
            calls.push(escape.to_owned());
            Ok(format!("<{escape}>"))
        })
        .unwrap();
    (out, calls)
}

#[test]
fn json_string_decoding() {
    use Escaping::{Escaped, Unescaped};
    // (as written, decoded unescaped, decoded escaped), each through j().
    let cases: &[(&str, &str, &str)] = &[
        (r#"a\"b"#, "a\"b", "a\"b"),
        (r"\\", "\\", r"\\"),
        (r"\/", "/", "/"),
        (r"\r\t", "\r\t", r"\r\t"),
        (r"\n\f", "\n<\\f>", r"\n\f"),
        ("%u0041", "A", "A"),
        ("%u0000", "<%u0000>", "%u0000"),
        ("%uD834%uDD1E", "\u{1D11E}", "\u{1D11E}"),
        ("%uD834", "<%uD834>", "%uD834"),
        ("%uDD1E%uD834", "<%uDD1E><%uD834>", "%uDD1E%uD834"),
        ("%udead", "<%udead>", "%uDEAD"),
        ("%uFFFF", "<%uFFFF>", "%uFFFF"),
        ("%uFFFE", "<%uFFFE>", "%uFFFE"),
        (r"\b", r"<\b>", r"\b"),
        ("\u{7F}", "\u{7F}", "%u007F"),
        ("%u0085", "\u{85}", "%u0085"),
        ("%u00e9", "\u{E9}", "\u{E9}"),
        ("%u001f", "<%u001f>", "%u001F"),
        ("x\u{1D11E}y", "x\u{1D11E}y", "x\u{1D11E}y"),
        ("%uD834x", "<%uD834>x", "%uD834x"),
        ("%uD834%u0041", "<%uD834>A", "%uD834A"),
        ("%u005C", "\\", r"\\"),
        ("\u{FFFE}", "<%uFFFE>", "%uFFFE"),
    ];
    for (raw, unescaped, escaped) in cases {
        assert_eq!(decode(raw, Unescaped).0, j(unescaped), "unescaped {raw}");
        assert_eq!(decode(raw, Escaped).0, j(escaped), "escaped {raw}");
        assert!(decode(raw, Escaped).1.is_empty(), "escaped mode calls no fallback: {raw}");
    }
    assert_eq!(decode("%uDD1E%uD834", Unescaped).1, [j("%uDD1E"), j("%uD834")]);
}

#[test]
fn json_xml_chars() {
    for c in [0x9, 0xA, 0xD, 0x20, 0x7F, 0x85, 0xD7FF, 0xE000, 0xFFFD, 0x10000, 0x10FFFF] {
        assert!(is_xml_char(c), "{c:X}");
    }
    for c in [0x0, 0x8, 0xB, 0x1F, 0xD800, 0xDFFF, 0xFFFE, 0xFFFF, 0x110000] {
        assert!(!is_xml_char(c), "{c:X}");
    }
}
