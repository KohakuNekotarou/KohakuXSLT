//! fn:resolve-uri, fn:encode-for-uri, fn:iri-to-uri, fn:escape-html-uri (F&O 3.1 sections 6.1-6.4) - M2f Task 1.
//! The expectations are the specification's examples and qt3tests' (fn/resolve-uri.xml, encode-for-uri.xml,
//! iri-to-uri.xml, escape-html-uri.xml).

use std::time::{Duration, Instant};

use super::test_helpers::{EvalSetup, run, run_with};

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

#[test]
fn resolve_uri() {
    check(&[
        (r#"string(resolve-uri("examples","http://www.examples.com/"))"#, r#"string "http://www.examples.com/examples""#),
        (r#"string(resolve-uri("http://www.examples.com",""))"#, r#"string "http://www.examples.com""#),
        (r#"resolve-uri("a.html","b.html")"#, "FORG0002"),
        (r#"string(resolve-uri("http://www.example.com/a.html","b.html"))"#, r#"string "http://www.example.com/a.html""#),
        (r#"resolve-uri("b.html", "http://www.example.com/a.html#fragment")"#, "FORG0002"),
        (r#"string(resolve-uri("b.html", "http://www.example.com/a.html?foo=bar"))"#, r#"string "http://www.example.com/b.html""#),
        (r#"string(resolve-uri("urn:isbn:01234567890X", "http://www.example.com/"))"#, r#"string "urn:isbn:01234567890X""#),
        (r#"resolve-uri("%C3%A0.html", "http://www.example.com/%C3%A7.html") = "http://www.example.com/%C3%A0.html""#, "boolean true"),
        (r#"resolve-uri(":","http://www.example.com/")"#, "FORG0002"),
        (r#"resolve-uri("a:b/c:d","http://www.example.com/") instance of xs:anyURI"#, "boolean true"),
        (r#"resolve-uri("1a:b","http://www.example.com/")"#, "FORG0002"),
        (r#"resolve-uri("a%zz","http://www.example.com/")"#, "FORG0002"),
        (r#"resolve-uri("examples","http:%%")"#, "FORG0002"),
        (r#"resolve-uri("", "http://www.example.com/") eq xs:anyURI("http://www.example.com/")"#, "boolean true"),
        (r#"resolve-uri("relative/uri.ext", "http://www.example.com/") eq xs:anyURI("http://www.example.com/relative/uri.ext")"#, "boolean true"),
        (r#"count(resolve-uri((),"BaseValue"))"#, "integer 0"),
        (r#"resolve-uri("this doc.html", "http://www.example.com/that doc.html")"#, r#"anyURI "http://www.example.com/this doc.html""#),
        ("resolve-uri(\"\u{E7}.html\", \"http://www.example.com/\u{E0}.html\")", "anyURI \"http://www.example.com/\u{E7}.html\""),
        (r#"boolean(resolve-uri(string-join(for $x in 1 to 10 return "blah","z"),"http://localhost/"))"#, "boolean true"),
        // RFC 3986 section 3.5: a fragment has no '#' (xslt30-test resolve-uri-018).
        (r###"resolve-uri("##some.uri", "http://localhost/base/")"###, "FORG0002"),
        (r##"string(resolve-uri("a#b", "http://localhost/base/"))"##, r##"string "http://localhost/base/a#b""##),
        (r#"resolve-uri("x")"#, "FONS0005"),
        (r#"resolve-uri()"#, "XPST0017"),
    ]);
    let based = EvalSetup { base_uri: "http://www.example.com/dir/q.xq".into(), ..EvalSetup::default() };
    assert_eq!(run_with(r#"string(resolve-uri("x"))"#, &based), r#"string "http://www.example.com/dir/x""#);
    assert_eq!(run_with(r#"string(resolve-uri("../y"))"#, &based), r#"string "http://www.example.com/y""#);
}

#[test]
fn encode_for_uri() {
    check(&[
        (
            r#"encode-for-uri("http://www.example.com/00/Weather/CA/Los%20Angeles#ocean")"#,
            r#"string "http%3A%2F%2Fwww.example.com%2F00%2FWeather%2FCA%2FLos%2520Angeles%23ocean""#,
        ),
        ("concat(\"http://www.example.com/\", encode-for-uri(\"~b\u{E9}b\u{E9}\"))", r#"string "http://www.example.com/~b%C3%A9b%C3%A9""#),
        (r#"encode-for-uri("100% organic")"#, r#"string "100%25%20organic""#),
        (r#"encode-for-uri(())"#, r#"string """#),
        ("encode-for-uri(\"\u{1F600}\")", r#"string "%F0%9F%98%80""#),
        (r#"encode-for-uri("AZaz09-_.~!*'()")"#, r#"string "AZaz09-_.~%21%2A%27%28%29""#),
    ]);
}

#[test]
fn iri_to_uri() {
    check(&[
        (r#"iri-to-uri("http://www.example.com/00/Weather/CA/Los%20Angeles#ocean")"#, r#"string "http://www.example.com/00/Weather/CA/Los%20Angeles#ocean""#),
        ("iri-to-uri(\"http://www.example.com/~b\u{E9}b\u{E9}\")", r#"string "http://www.example.com/~b%C3%A9b%C3%A9""#),
        (r#"iri-to-uri("My Documents")"#, r#"string "My%20Documents""#),
        ("iri-to-uri('<>\"{}|\\^`')", r#"string "%3C%3E%22%7B%7D%7C%5C%5E%60""#),
        (r#"iri-to-uri("100%")"#, r#"string "100%""#),
        (r#"iri-to-uri(())"#, r#"string """#),
    ]);
}

#[test]
fn escape_html_uri() {
    check(&[
        (r#"escape-html-uri("http://www.example.com/00/Weather/CA/Los Angeles#ocean")"#, r#"string "http://www.example.com/00/Weather/CA/Los Angeles#ocean""#),
        (
            "escape-html-uri(\"javascript:if (navigator.browserLanguage == 'fr') window.open('http://www.example.com/~b\u{E9}b\u{E9}');\")",
            r#"string "javascript:if (navigator.browserLanguage == 'fr') window.open('http://www.example.com/~b%C3%A9b%C3%A9');""#,
        ),
        (r#"escape-html-uri(())"#, r#"string """#),
        ("escape-html-uri(codepoints-to-string((9, 127, 160)))", r#"string "%09%7F%C2%A0""#),
    ]);
}

#[test]
fn uri_review_focus() {
    let started = Instant::now();
    check(&[
        ("string-length(encode-for-uri(string-join((1 to 1000000) ! ' ')))", "integer 3000000"),
        ("string-length(iri-to-uri(string-join((1 to 1000000) ! 'a')))", "integer 1000000"),
        ("string-length(escape-html-uri(string-join((1 to 1000000) ! 'a')))", "integer 1000000"),
    ]);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
