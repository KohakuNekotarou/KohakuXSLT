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
