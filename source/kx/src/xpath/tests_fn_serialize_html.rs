//! The HTML and XHTML output methods (Serialization 3.1 sections 6, 7) through fn:serialize - M2h Task 3. The cases
//! follow the specification's rules and qt3tests' fn/serialize.xml (serialize-html-*).

use super::test_helpers::run;

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

/// serialize(parse-xml(xml), map{'method': method, more}).
fn s(method: &str, xml: &str, more: &str) -> String {
    let more = if more.is_empty() { String::new() } else { format!(", {more}") };
    format!("serialize(parse-xml('{xml}'), map{{'method': '{method}'{more}}})")
}

fn string(text: &str) -> String {
    format!("string \"{text}\"")
}

const PAGE: &str = "<html><head/><body><p>Hello World!</p></body></html>";
const META: &str = "<meta http-equiv=\"Content-Type\" content=\"text/html; charset=UTF-8\">";
const XHTML: &str = "http://www.w3.org/1999/xhtml";

#[test]
fn html_documents() {
    let page = string(&format!("<!DOCTYPE html><html><head>{META}</head><body><p>Hello World!</p></body></html>"));
    check(&[
        (&s("html", PAGE, ""), &page),
        (&s("html", PAGE, "'html-version': 5.0"), &page),
        (&s("html", PAGE, "'html-version': 5"), &page),
        ("serialize(parse-xml('<html><head/><body><p>Hello World!</p></body></html>')//body, map{'method': 'html', 'html-version': 5, 'indent': false()})", &string("<body><p>Hello World!</p></body>")),
        (&s("html", "<body/>", ""), &string("<body></body>")),
        (&s("html", "<html><body/></html>", "'doctype-system': 'about:legacy-compat'"), &string("<!DOCTYPE html SYSTEM \"about:legacy-compat\"><html><body></body></html>")),
        (&s("html", "<html><body/></html>", "'doctype-public': '-//W3C//DTD HTML 4.01//EN'"), &string("<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\"><html><body></body></html>")),
        (
            &s("html", "<html><head><meta http-equiv=\" content-type \" content=\"x\"/><title>T</title></head></html>", ""),
            &string(&format!("<!DOCTYPE html><html><head>{META}<title>T</title></head></html>")),
        ),
        (
            &s("html", "<html><head><meta http-equiv=\" content-type \" content=\"x\"/><title>T</title></head></html>", "'include-content-type': false()"),
            &string("<!DOCTYPE html><html><head><meta http-equiv=\" content-type \" content=\"x\"><title>T</title></head></html>"),
        ),
        (&s("html", "<html><head/></html>", "'media-type': 'text/x-test', 'encoding': 'US-ASCII'"), &string("<!DOCTYPE html><html><head><meta http-equiv=\"Content-Type\" content=\"text/x-test; charset=US-ASCII\"></head></html>")),
    ]);
}

#[test]
fn html_elements_and_attributes() {
    check(&[
        (&s("html", "<p><br/><BR/><img src=\"x\"/><hr></hr></p>", ""), &string("<p><br><BR><img src=\"x\"><hr></p>")),
        (&s("html", "<div><p/></div>", ""), &string("<div><p></p></div>")),
        (&s("html", "<script>if (a &lt; b &amp;&amp; c) x()</script>", ""), &string("<script>if (a < b && c) x()</script>")),
        (&s("html", "<style>p &gt; a {}</style>", ""), &string("<style>p > a {}</style>")),
        (&s("html", "<select><option selected=\"SELECTED\"/></select>", ""), &string("<select><option selected></option></select>")),
        (&s("html", "<OPTION SELECTED=\"selected\">x</OPTION>", ""), &string("<OPTION SELECTED>x</OPTION>")),
        (&s("html", "<input disabled=\"no\"/>", ""), &string("<input disabled=\"no\">")),
        (&s("html", "<a title=\"&lt;x &amp; y &quot;\"/>", ""), &string("<a title=\"<x &amp; y &#34;\"></a>")),
        (&s("html", "<body bgcolor=\"&amp;{x};\"/>", ""), &string("<body bgcolor=\"&{x};\"></body>")),
        (&s("html", "<p><?pi a?></p>", ""), &string("<p><?pi a></p>")),
        (&s("html", "<p><?pi a>b?></p>", ""), "SERE0015"),
        (&s("html", "<p><?pi a&gt;b?></p>", ""), &string("<p><?pi a&gt;b></p>")),
        ("serialize(parse-xml(concat('<p>', codepoints-to-string(128), '</p>')), map{'method': 'html', 'html-version': 4.01})", "SERE0014"),
        ("serialize(parse-xml(concat('<p>', codepoints-to-string(128), '</p>')), map{'method': 'html'})", &string("<p>&#128;</p>")),
        (&s("html", "<p>&#xE9;</p>", "'encoding': 'US-ASCII'"), &string("<p>&#233;</p>")),
        (&s("html", "<a href=\"a b&#xE9;.html\">x</a>", ""), &string("<a href=\"a b%C3%A9.html\">x</a>")),
        (&s("html", "<a href=\"a b&#xE9;.html\">x</a>", "'escape-uri-attributes': false()"), &string("<a href=\"a b\u{E9}.html\">x</a>")),
        // input's value is no URI: HTML 4.01 declares it CDATA, and appendix D is of the attributes declared %URI.
        (&s("html", "<input type=\"text\" value=\"a b&#xE9;\"/>", ""), &string("<input type=\"text\" value=\"a b\u{E9}\">")),
        // URI escaping normalizes to NFC first (Serialization 3.1 section 4, rule a) - M2g Task 2.
        (&s("html", "<a href=\"e&#x301;.html\">x</a>", ""), &string("<a href=\"%C3%A9.html\">x</a>")),
        (&s("html", "<p><x:a xmlns:x=\"urn:x\">1 &lt; 2</x:a><x:b xmlns:x=\"urn:x\"/></p>", ""), &string("<p><x:a xmlns:x=\"urn:x\">1 &lt; 2</x:a><x:b xmlns:x=\"urn:x\"/></p>")),
        (&s("html", "<p><svg:rect xmlns:svg=\"http://www.w3.org/2000/svg\"/></p>", ""), &string("<p><rect xmlns=\"http://www.w3.org/2000/svg\"/></p>")),
        (&s("html", "<p>$</p>", "'use-character-maps': map{'$': '<b>'}"), &string("<p><b></p>")),
    ]);
}

#[test]
fn html_indentation() {
    check(&[
        (&s("html", "<div><p>a</p><p>b <b>c</b></p></div>", "'indent': true()"), &string("<div>\n  <p>a</p>\n  <p>b <b>c</b></p>\n</div>")),
        (&s("html", "<div><pre><b>x</b> <i>y</i></pre></div>", "'indent': true()"), &string("<div>\n  <pre><b>x</b> <i>y</i></pre>\n</div>")),
        (&s("html", "<div><b>x</b><i>y</i></div>", "'indent': true()"), &string("<div><b>x</b><i>y</i></div>")),
        // textarea is inline (HTML5 phrasing, HTML 4.01 %inline): nothing is added next to it.
        (&s("html", "<div><textarea><p>x</p></textarea></div>", "'indent': true()"), &string("<div><textarea><p>x</p></textarea></div>")),
        (&s("html", "<div><title><b>x</b></title></div>", "'indent': true()"), &string("<div>\n  <title><b>x</b></title>\n</div>")),
    ]);
}

#[test]
fn xhtml() {
    let page = format!("<html xmlns=\"{XHTML}\"><head/><body><br/><p/></body></html>");
    let written = format!("<!DOCTYPE html><html xmlns=\"{XHTML}\"><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=UTF-8\" /></head><body><br /><p></p></body></html>");
    check(&[
        (&s("xhtml", &page, ""), &string(&written)),
        (&s("xhtml", &page, "'omit-xml-declaration': false()"), &string(&format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{written}"))),
        (&s("xhtml", "<div><br/><foo/></div>", ""), &string("<div><br /><foo></foo></div>")),
        (
            &s("xhtml", &format!("<h:html xmlns:h=\"{XHTML}\"><h:body/></h:html>"), ""),
            &string(&format!("<!DOCTYPE html><html xmlns=\"{XHTML}\"><body></body></html>")),
        ),
        (&s("xhtml", &format!("<a xmlns=\"{XHTML}\" href=\"&#xE9;\">x</a>"), ""), &string(&format!("<a xmlns=\"{XHTML}\" href=\"%C3%A9\">x</a>"))),
        (
            &s("xhtml", &format!("<html xmlns=\"{XHTML}\"><body><br/></body></html>"), "'html-version': 4.0"),
            &string(&format!("<html xmlns=\"{XHTML}\"><body><br /></body></html>")),
        ),
        (&s("xhtml", &format!("<div xmlns=\"{XHTML}\"><p>a</p><p>b</p></div>"), "'indent': true()"), &string(&format!("<div xmlns=\"{XHTML}\">\n  <p>a</p>\n  <p>b</p>\n</div>"))),
    ]);
}
