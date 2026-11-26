//! XPath's collation functions over InDesign's ICU (kx-win) - M2g Task 5: F&O 3.1's examples of sections 5.3.6 and
//! 5.5 with the UCA collation URIs they name.

use std::sync::Arc;

use kx::collation::Collations;
use kx::xdm::item::Item;
use kx::xpath::{DynamicContext, StaticContext, compile_xpath, evaluate};

fn eval(expression: &str) -> String {
    let compiled = match compile_xpath(expression, &StaticContext::default()) {
        Ok(c) => c,
        Err(e) => return e.code,
    };
    let mut dc = DynamicContext::default();
    let uca = kx_win::icu::uca_provider().unwrap_or_else(|| panic!("InDesign's ICU was not found: {}", kx_win::icu::description()));
    dc.collations = Arc::new(Collations { uca: Some(uca), ..Collations::default() });
    match evaluate(&compiled, &mut dc) {
        Ok(items) => items.iter().map(|i| if let Item::Atomic(a) = i { a.canonical() } else { "(node)".into() }).collect::<Vec<_>>().join(" "),
        Err(e) => e.code,
    }
}

const BLANKED: &str = "http://www.w3.org/2013/collation/UCA?lang=en;alternate=blanked;strength=primary";

#[test]
fn compare_over_icu() {
    assert_eq!(eval("compare('Strasse', 'Stra\u{DF}e', 'http://www.w3.org/2013/collation/UCA?lang=de;strength=primary')"), "0");
    assert_eq!(eval("compare('database', 'DATABASE', 'http://www.w3.org/2013/collation/UCA?lang=en;strength=primary')"), "0");
    assert_eq!(eval("compare('database', 'd\u{E2}tabase', 'http://www.w3.org/2013/collation/UCA?lang=en;strength=secondary')"), "-1");
    assert_eq!(eval("compare('a123', '123', 'http://www.w3.org/2013/collation/UCA?lang=en;strength=primary;reorder=Latn,digit;fallback=no')"), "FOCH0002");
}

#[test]
fn substring_matching_examples_over_icu() {
    let cases = [
        ("contains", "abcdefghi", "-d-e-f-", "true"),
        ("contains", "a*b*c*d*e*f*g*h*i*", "d-ef-", "true"),
        ("contains", "abcd***e---f*--*ghi", "def", "true"),
        ("starts-with", "abcdefghi", "-a-b-c-", "true"),
        ("starts-with", "a*b*c*d*e*f*g*h*i*", "a-bc-", "true"),
        ("starts-with", "abcd***e---f*--*ghi", "abcdef", "true"),
        ("starts-with", "-abcdefghi", "-abc", "true"),
        ("ends-with", "abcdefghi", "-g-h-i-", "true"),
        ("ends-with", "abcd***e---f*--*ghi", "defghi", "true"),
        ("ends-with", "abcdefghi", "ghi-", "true"),
        ("substring-before", "abcdefghi", "--d-e-", "abc"),
        ("substring-before", "abc--d-e-fghi", "--d-e-", "abc--"),
        ("substring-before", "a*b*c*d*e*f*g*h*i*", "***cde", "a*b*"),
        ("substring-before", "Eureka!", "--***-*---", ""),
        ("substring-after", "abcdefghi", "--d-e-", "fghi"),
        ("substring-after", "abc--d-e-fghi", "--d-e-", "-fghi"),
        ("substring-after", "a*b*c*d*e*f*g*h*i*", "***cde***", "*f*g*h*i*"),
        ("substring-after", "Eureka!", "--***-*---", "Eureka!"),
    ];
    for (function, a, b, expected) in cases {
        assert_eq!(eval(&format!("{function}('{a}', '{b}', '{BLANKED}')")), expected, "{function}('{a}', '{b}')");
    }
    assert_eq!(eval(&format!("contains((), '--***-*---', '{BLANKED}')")), "true");
    assert_eq!(eval(&format!("starts-with((), '--***-*---', '{BLANKED}')")), "true");
    assert_eq!(eval(&format!("ends-with((), '--***-*---', '{BLANKED}')")), "true");
}
