//! fn:generate-id, fn:path, fn:lang (F&O 3.1 sections 14.5.4, 13.6, 13.4) and fn:id, fn:element-with-id,
//! fn:idref (sections 14.5.1-14.5.3) - M2d Task 4. The expectations are the specification's examples and rules.

use std::time::{Duration, Instant};

use super::context::Limits;
use super::test_helpers::{EvalSetup, run, run_on, run_with};

fn on(xml: &str, cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run_on(xml, expression), *expected, "{expression} on {xml}");
    }
}

fn within_ten_seconds(started: Instant) {
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

#[test]
fn generate_id() {
    let doc = r#"<r xmlns:p="u" a="1" b="2"><c/></r>"#;
    on(
        doc,
        &[
            ("generate-id(())", "string \"\""),
            ("matches(generate-id(/*), '^[A-Za-z][A-Za-z0-9]*$')", "boolean true"),
            ("every $n in (/, //*, //@*, /*/namespace::*) satisfies matches(generate-id($n), '^[A-Za-z][A-Za-z0-9]*$')", "boolean true"),
            ("generate-id(/*) eq generate-id(/*)", "boolean true"),
            ("count(/*/namespace::*)", "integer 2"),
            ("count(distinct-values((/, /*, /*/@a, /*/@b, /*/namespace::*, /*/*) ! generate-id(.)))", "integer 7"),
        ],
    );
    assert_eq!(run_on(doc, "/* ! generate-id() eq generate-id(/*)"), "boolean true");
    assert_eq!(run("generate-id(analyze-string('a', 'a')) ne generate-id(analyze-string('a', 'a'))"), "boolean true");
    assert_eq!(run("generate-id()"), "XPDY0002");
    assert_eq!(run("1 ! generate-id()"), "XPTY0004");
}

#[test]
fn path_spec_examples() {
    let schiller = "<p xmlns=\"http://example.com/one\" xml:lang=\"de\" author=\"Friedrich von Schiller\"> Freude, sch\u{f6}ner G\u{f6}tterfunken,<br/> Tochter aus Elysium,<br/> Wir betreten feuertrunken,<br/> Himmlische, dein Heiligtum.</p>";
    on(
        schiller,
        &[
            ("path(/)", "string \"/\""),
            ("path(/*:p)", "string \"/Q{http://example.com/one}p[1]\""),
            ("path(/*:p/@xml:lang)", "string \"/Q{http://example.com/one}p[1]/@Q{http://www.w3.org/XML/1998/namespace}lang\""),
            ("path(/*:p/@author)", "string \"/Q{http://example.com/one}p[1]/@author\""),
            ("path(/*:p/*:br[2])", "string \"/Q{http://example.com/one}p[1]/Q{http://example.com/one}br[2]\""),
            ("path(//text()[starts-with(normalize-space(), 'Tochter')])", "string \"/Q{http://example.com/one}p[1]/text()[2]\""),
            ("path(())", "()"),
            ("/*:p/*:br[3] ! path()", "string \"/Q{http://example.com/one}p[1]/Q{http://example.com/one}br[3]\""),
        ],
    );
    on(
        "<r><!--a--><?t x?><?u y?><?t z?><!--b--><s/><q/><s/></r>",
        &[
            ("path(//comment()[2])", "string \"/Q{}r[1]/comment()[2]\""),
            ("path(//processing-instruction('t')[2])", "string \"/Q{}r[1]/processing-instruction(t)[2]\""),
            ("path(//processing-instruction('u'))", "string \"/Q{}r[1]/processing-instruction(u)[1]\""),
            ("path(//s[2])", "string \"/Q{}r[1]/Q{}s[2]\""),
            ("path(//q)", "string \"/Q{}r[1]/Q{}q[1]\""),
        ],
    );
    on(
        r#"<r xmlns="d" xmlns:p="u"/>"#,
        &[
            ("path(/*/namespace::p)", "string \"/Q{d}r[1]/namespace::p\""),
            ("path(/*/namespace::*[name() = ''])", "string \"/Q{d}r[1]/namespace::*[Q{http://www.w3.org/2005/xpath-functions}local-name()=\"\"]\""),
        ],
    );
    assert_eq!(run("path(analyze-string('a', 'a'))"), "string \"Q{http://www.w3.org/2005/xpath-functions}root()\"");
    assert_eq!(
        run("path(analyze-string('a', 'a')/*:match)"),
        "string \"Q{http://www.w3.org/2005/xpath-functions}root()/Q{http://www.w3.org/2005/xpath-functions}match[1]\""
    );
    assert_eq!(run("path()"), "XPDY0002");
    assert_eq!(run("1 ! path()"), "XPTY0004");
    let many = format!("<r>{}</r>", "<e/>".repeat(100_000));
    let started = Instant::now();
    assert_eq!(run_on(&many, "path((//e)[last()])"), "string \"/Q{}r[1]/Q{}e[100000]\"");
    within_ten_seconds(started);
}

#[test]
fn path_time_limit() {
    // Each call counts its siblings as work: the time limit is seen inside the counting.
    let xml = format!("<r>{}</r>", "<e/>".repeat(200_000));
    let timed = EvalSetup { xml, limits: Limits { time_limit_ms: 50, ..Limits::default() }, ..EvalSetup::default() };
    let started = Instant::now();
    assert_eq!(run_with("count(//e ! path(.))", &timed), "KXLM0002");
    if !cfg!(debug_assertions) {
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }
}

#[test]
fn lang_spec_examples() {
    for xml in [r#"<para xml:lang="en"/>"#, r#"<div xml:lang="en"><para/></div>"#, r#"<para xml:lang="EN"/>"#, r#"<para xml:lang="en-us"/>"#] {
        assert_eq!(run_on(xml, "lang('en', (//para)[1])"), "boolean true", "{xml}");
        assert_eq!(run_on(xml, "(//para)[1] ! lang('en')"), "boolean true", "{xml}");
    }
    on(
        r#"<para xml:lang="en"/>"#,
        &[
            ("lang('fr', /para)", "boolean false"),
            ("lang('en-us', /para)", "boolean false"),
            ("lang((), /para)", "boolean false"),
            ("lang('en', /)", "boolean false"),
            ("lang('en', /para/@xml:lang)", "boolean true"),
        ],
    );
    on(r#"<para xml:lang="en-us"/>"#, &[("lang('EN-US', /para)", "boolean true"), ("lang('us', /para)", "boolean false")]);
    on(r#"<para xml:lang="en-US-x-y"/>"#, &[("lang('en-us', /para)", "boolean true"), ("lang('en-us-x', /para)", "boolean true")]);
    on(r#"<para xml:lang="-x"/>"#, &[("lang('', /para)", "boolean true")]);
    on(r#"<para/>"#, &[("lang('', /para)", "boolean false")]);
    on(r#"<a xml:lang="en"><b xml:lang="de"/><c>t</c></a>"#, &[("lang('en', //b)", "boolean false"), ("lang('en', //c/text())", "boolean true")]);
    // The caseless match is upper-casing then lower-casing (a Ruling): dotless i upper-cases to I.
    on(r#"<p xml:lang="I"/>"#, &[("lang('\u{131}', /p)", "boolean true")]);
    assert_eq!(run("lang('en')"), "XPDY0002");
    assert_eq!(run("1 ! lang('en')"), "XPTY0004");
}

const IDS: &str = r#"<!DOCTYPE r [<!ATTLIST e i ID #IMPLIED r IDREFS #IMPLIED s IDREF #IMPLIED>]><r><e i="a" r="b c"/><e i="b" s="a"/><e i="c"/><f xml:id=" d "/></r>"#;

#[test]
fn id_and_idref() {
    on(
        IDS,
        &[
            ("id('a')/@i", "attribute i=\"a\""),
            ("id(('c a', 'zz', '1x'))/@i ! string()", "string \"a\", string \"c\""),
            ("id('d')", "element f"),
            ("id('a b') ! name()", "string \"e\", string \"e\""),
            ("id(' a\tb\n') ! string(@i)", "string \"a\", string \"b\""),
            ("element-with-id(('c a'))/@i ! string()", "string \"a\", string \"c\""),
            ("idref('b')", "attribute r=\"b c\""),
            ("idref('a') ! name()", "string \"s\""),
            ("count(idref((' a ', 'b')))", "integer 2"),
            ("idref('1x')", "()"),
            ("idref(('b', 'c')) ! name()", "string \"r\""),
            ("/r/e[1] ! id('c') ! string(@i)", "string \"c\""),
            ("/r/e[1] ! idref('c') ! name()", "string \"r\""),
            ("id('a', /r/e[2]/@s)/@i ! string()", "string \"a\""),
        ],
    );
    on(r#"<!DOCTYPE r [<!ATTLIST e i ID #IMPLIED>]><r><e i="x" n="1"/><e i="x" n="2"/></r>"#, &[("id('x')/@n", "attribute n=\"1\"")]);
    on(r#"<!DOCTYPE r [<!ATTLIST e i ID #IMPLIED>]><r><e i="a" xml:id="z"/></r>"#, &[("count(id('a z'))", "integer 1")]);
    assert_eq!(run("id('a', analyze-string('a', 'a'))"), "FODC0001");
    assert_eq!(run("idref('a', analyze-string('a', 'a'))"), "FODC0001");
    assert_eq!(run("element-with-id('a', analyze-string('a', 'a'))"), "FODC0001");
    assert_eq!(run("id('a')"), "XPDY0002");
    assert_eq!(run("1 ! id('a')"), "XPTY0004");
    assert_eq!(run("1 ! idref('a')"), "XPTY0004");
}

#[test]
fn ids_are_held_to_the_sequence_limit() {
    let xml = format!("<!DOCTYPE r [<!ATTLIST e i ID #IMPLIED r IDREF #IMPLIED>]><r>{}</r>", (1..=20).map(|n| format!("<e i=\"i{n}\" r=\"x\"/>")).collect::<String>());
    let short = EvalSetup { xml, limits: Limits { max_sequence_length: 10, ..Limits::default() }, ..EvalSetup::default() };
    let tokens = |n: usize| (1..=n).map(|i| format!("i{i}")).collect::<Vec<_>>().join(" ");
    assert_eq!(run_with(&format!("count(id('{}'))", tokens(20)), &short), "KXLM0001");
    assert_eq!(run_with(&format!("count(id('{}'))", tokens(10)), &short), "integer 10");
    assert_eq!(run_with("count(idref('x'))", &short), "KXLM0001");
}

#[test]
fn id_review_focus() {
    // 50,000 elements: linear work is a second or two in a debug build; walking the document per call would be
    // 2.5e9 steps.
    let ids = format!("<!DOCTYPE r [<!ATTLIST e i ID #IMPLIED r IDREFS #IMPLIED>]><r>{}</r>", (1..=50_000).map(|n| format!("<e i=\"i{n}\" r=\"i{n} i5\"/>")).collect::<String>());
    let started = Instant::now();
    assert_eq!(run_on(&ids, "count(id(string-join((1 to 50000) ! ('i' || .), ' ')))"), "integer 50000");
    assert_eq!(run_on(&ids, "count(idref('i5'))"), "integer 50000");
    // An id() per element: each call looks its tokens up, so the whole is linear, not 50,000 walks of the document.
    assert_eq!(run_on(&ids, "count(//e[exists(id(@r))])"), "integer 50000");
    assert_eq!(run_on(&ids, "count(//e[idref(@i)])"), "integer 50000");
    within_ten_seconds(started);
}
