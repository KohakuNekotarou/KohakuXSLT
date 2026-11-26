//! Collations through XPath (F&O 3.1 sections 5.3 and 5.5) - M2g Task 5: collation arguments, the static context's
//! default collation, the HTML ASCII case-insensitive collation and a UCA provider of the tests' own (InDesign's ICU,
//! the real one, is kxtest's to test).

use std::sync::Arc;

use super::test_helpers::{EvalSetup, run, run_with};
use crate::collation::uca::{UcaProvider, UcaRequest};
use crate::collation::{Collations, Collator, HTML_ASCII_CASE_INSENSITIVE, html_ascii_case_insensitive};

const HTML: &str = HTML_ASCII_CASE_INSENSITIVE;
const UCA: &str = "http://www.w3.org/2013/collation/UCA";

fn with_default(uri: &str, expression: &str) -> String {
    run_with(expression, &EvalSetup { default_collation: uri.to_owned(), ..EvalSetup::default() })
}

#[test]
fn collation_arguments() {
    assert_eq!(run(&format!("compare('a', 'A', '{HTML}')")), "integer 0");
    assert_eq!(run(&format!("compare('a', 'B', '{HTML}')")), "integer -1");
    assert_eq!(run(&format!("compare('b', 'A', '{HTML}')")), "integer 1");
    assert_eq!(run(&format!("compare((), 'A', '{HTML}')")), "()");
    assert_eq!(run(&format!("contains('ABC', 'b', '{HTML}')")), "boolean true");
    assert_eq!(run(&format!("starts-with('ABC', 'ab', '{HTML}')")), "boolean true");
    assert_eq!(run(&format!("ends-with('ABC', 'bc', '{HTML}')")), "boolean true");
    assert_eq!(run(&format!("substring-before('aXbXc', 'xb', '{HTML}')")), "string \"a\"");
    assert_eq!(run(&format!("substring-after('aXbXc', 'xb', '{HTML}')")), "string \"Xc\"");
    // F&O 3.1 section 5.3.9's example.
    assert_eq!(run(&format!("contains-token('red green blue', 'RED', '{HTML}')")), "boolean true");
    assert_eq!(run("contains-token('red green blue', 'RED')"), "boolean false");
    assert_eq!(run("compare('a', 'b', 'http://example.com/c')"), "FOCH0002");
    let base = EvalSetup { base_uri: "http://www.w3.org/2005/xpath-functions/".into(), ..EvalSetup::default() };
    assert_eq!(run_with("compare('a', 'A', 'collation/html-ascii-case-insensitive')", &base), "integer 0");
}

#[test]
fn the_default_collation() {
    assert_eq!(with_default(HTML, "'a' eq 'A'"), "boolean true");
    assert_eq!(with_default(HTML, "'a' ne 'A'"), "boolean false");
    assert_eq!(with_default(HTML, "'a' = ('B', 'A')"), "boolean true");
    assert_eq!(with_default(HTML, "'a' lt 'B'"), "boolean true");
    assert_eq!(with_default(HTML, "xs:untypedAtomic('a') = 'A'"), "boolean true");
    assert_eq!(with_default(HTML, "compare('a', 'A')"), "integer 0");
    assert_eq!(with_default(HTML, "contains('ABC', 'b')"), "boolean true");
    assert_eq!(with_default(HTML, "contains-token('red green', 'GREEN')"), "boolean true");
    assert_eq!(with_default(HTML, "default-collation()"), format!("string \"{HTML}\""));
    assert_eq!(with_default(HTML, "1 eq 1.0"), "boolean true");
    // An unsupported default is an error where a comparison uses it - not where none does (F&O 3.1 section 5.3.5).
    assert_eq!(with_default("http://example.com/c", "'a' eq 'b'"), "FOCH0002");
    assert_eq!(with_default("http://example.com/c", "'a' = ('b', 'c')"), "FOCH0002");
    assert_eq!(with_default("http://example.com/c", "1 eq 1"), "boolean true");
    assert_eq!(with_default("http://example.com/c", "1 = (2, 1)"), "boolean true");
    assert_eq!(run("'a' eq 'A'"), "boolean false");
    assert_eq!(run("default-collation()"), "string \"http://www.w3.org/2005/xpath-functions/collation/codepoint\"");
}

/// The HTML ASCII collation for every UCA request.
struct HtmlForUca;

impl UcaProvider for HtmlForUca {
    fn open(&self, _request: &UcaRequest) -> Result<Arc<dyn Collator>, String> {
        Ok(html_ascii_case_insensitive())
    }
    fn description(&self) -> String {
        "HTML ASCII for every UCA URI".into()
    }
}

#[test]
fn uca_uris_without_and_with_a_provider() {
    assert_eq!(run(&format!("compare('abc', 'ABC', '{UCA}?fallback=no')")), "FOCH0002");
    assert_eq!(run(&format!("compare('abc', 'ABC', '{UCA}?strength=secondary')")), "integer 0");
    assert_eq!(run(&format!("compare('abc', 'ABC', '{UCA}?lang=en')")), "integer 1");
    assert_eq!(run(&format!("compare('abc', 'ABC', '{UCA}?fallback=no;keyword=x')")), "FOCH0002");
    let setup = EvalSetup { collations: Some(Arc::new(Collations { uca: Some(Arc::new(HtmlForUca)), ..Collations::default() })), ..EvalSetup::default() };
    assert_eq!(run_with(&format!("compare('abc', 'ABC', '{UCA}?fallback=no')"), &setup), "integer 0");
    assert_eq!(run_with(&format!("compare('abc', 'ABC', '{UCA}?fallback=no;keyword=x')"), &setup), "FOCH0002");
}

#[test]
fn equality_and_order_under_a_collation() {
    // M2g Task 6: distinct-values, index-of, deep-equal (F&O 3.1 section 14.2.1: the collation at every level, not
    // for names, map keys or namespace nodes), min, max, sort, array:sort.
    assert_eq!(run(&format!("distinct-values(('a', 'A', 'b'), '{HTML}')")), "string \"a\", string \"b\"");
    assert_eq!(run("distinct-values(('a', 'A', 'b'))"), "string \"a\", string \"A\", string \"b\"");
    assert_eq!(run(&format!("distinct-values(('a', xs:untypedAtomic('A'), xs:anyURI('a'), 1), '{HTML}')")), "string \"a\", integer 1");
    assert_eq!(run(&format!("index-of(('a', 'A', 'b'), 'a', '{HTML}')")), "integer 1, integer 2");
    assert_eq!(run("index-of(('a', 'A', 'b'), 'a')"), "integer 1");
    let deep = |a: &str, b: &str, collation: &str| run(&format!("deep-equal({a}, {b}{collation})"));
    let html = format!(", '{HTML}'");
    assert_eq!(deep("parse-xml('<a x=\"A\">B</a>')", "parse-xml('<a x=\"a\">b</a>')", &html), "boolean true");
    assert_eq!(deep("parse-xml('<a x=\"A\">B</a>')", "parse-xml('<a x=\"a\">b</a>')", ""), "boolean false");
    assert_eq!(deep("parse-xml('<A/>')", "parse-xml('<a/>')", &html), "boolean false"); // names are not collated
    assert_eq!(deep("parse-xml('<a><!--X--></a>')//comment()", "parse-xml('<a><!--x--></a>')//comment()", &html), "boolean true");
    assert_eq!(deep("parse-xml('<?p X?><a/>')/processing-instruction()", "parse-xml('<?p x?><a/>')/processing-instruction()", &html), "boolean true");
    assert_eq!(deep("parse-xml('<a xmlns:p=\"U\"/>')/*/namespace::p", "parse-xml('<a xmlns:p=\"u\"/>')/*/namespace::p", &html), "boolean false");
    assert_eq!(deep("map{1: 'A'}", "map{1: 'a'}", &html), "boolean true");
    assert_eq!(deep("map{'A': 1}", "map{'a': 1}", &html), "boolean false"); // keys are not collated
    assert_eq!(deep("['A', ['B']]", "['a', ['b']]", &html), "boolean true");
    assert_eq!(run(&format!("max(('a', 'B'), '{HTML}')")), "string \"B\"");
    assert_eq!(run("max(('a', 'B'))"), "string \"a\"");
    assert_eq!(run(&format!("min(('b', 'A'), '{HTML}')")), "string \"A\"");
    assert_eq!(run(&format!("sort(('b', 'A', 'a', 'B'), '{HTML}')")), "string \"A\", string \"a\", string \"b\", string \"B\"");
    assert_eq!(run(&format!("string-join(array:flatten(array:sort(['b', 'A', 'a'], '{HTML}')), ',')")), "string \"A,a,b\"");
    assert_eq!(run("sort(('b', 'A', 'a'), 'http://example.com/c')"), "FOCH0002");
    // The default collation, for the forms without a collation argument.
    assert_eq!(with_default(HTML, "sort(('b', 'A', 'a'))"), "string \"A\", string \"a\", string \"b\"");
    assert_eq!(with_default(HTML, "string-join(array:flatten(array:sort(['b', 'A', 'a'])), ',')"), "string \"A,a,b\"");
    assert_eq!(with_default(HTML, "distinct-values(('a', 'A'))"), "string \"a\"");
    assert_eq!(with_default(HTML, "max(('a', 'B'))"), "string \"B\"");
    assert_eq!(with_default(HTML, "deep-equal('a', 'A')"), "boolean true");
    assert_eq!(with_default(HTML, "index-of(('a', 'A'), 'A')"), "integer 1, integer 2");
}

#[test]
fn collation_keys() {
    // F&O 3.1 section 5.3.8.
    assert_eq!(run("collation-key('abc') eq collation-key('abc')"), "boolean true");
    assert_eq!(run("collation-key('abc') eq collation-key('ABC')"), "boolean false");
    assert_eq!(run("collation-key('abc') instance of xs:base64Binary"), "boolean true");
    assert_eq!(run("collation-key(codepoints-to-string((37, 65500, 37))) lt collation-key(codepoints-to-string((37, 100000, 37)))"), "boolean true");
    assert_eq!(run("collation-key('http://www.w3.org/') eq collation-key(xs:anyURI('http://www.w3.org/'))"), "boolean true");
    assert_eq!(run(&format!("collation-key('abc', '{HTML}') eq collation-key('ABC', '{HTML}')")), "boolean true");
    assert_eq!(run(&format!("collation-key('abc', '{HTML}') lt collation-key('ABD', '{HTML}')")), "boolean true");
    assert_eq!(run(&format!("let $C := '{HTML}' return map:merge((map{{collation-key('A', $C): 1}}, map{{collation-key('a', $C): 2}}), map{{'duplicates': 'use-last'}})(collation-key('A', $C))")), "integer 2");
    assert_eq!(run(&format!("let $C := '{HTML}' return let $M := map{{collation-key('A', $C): 1, collation-key('B', $C): 2}} return $M(collation-key('a', $C))")), "integer 1");
    assert_eq!(run("collation-key(123)"), "XPTY0004");
    assert_eq!(run("collation-key('x', 'http://example.com/c')"), "FOCH0002");
    assert_eq!(with_default(HTML, "collation-key('abc') eq collation-key('ABC')"), "boolean true");
}
