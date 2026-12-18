//! Reading w3c/qt3tests (the XPath and XQuery test suite) test case by test case.

use std::collections::BTreeMap;
use std::path::Path;

use kx::tree::{Axis, NodeKind, NodeRef, iterate_axis};
use kx::xpath::parser::parse_xpath;
use kx::xquery::parse_xquery;

use crate::suite_xml::{attribute, child_elements, field, has_attribute, load, local_name, print};

#[derive(Clone, Debug, Default)]
pub struct Qt3Case {
    pub set: String,
    pub name: String,
    /// The <test> element's text.
    pub expression: String,
    /// <test file="..."/>: the expression is in a file (not read here).
    pub from_file: bool,
    /// That file's path.
    pub file: String,
    /// Every <error code> in <result>, "*" for any error.
    pub expected_errors: Vec<String>,
    /// Every acceptable result is an error (an <error>, or an <any-of> of them).
    pub error_only: bool,
    /// The spec dependency that applies: the case's own, else its test set's.
    pub spec: String,
}

/// The value of the first <dependency type="spec"> among owner's children, or "".
fn spec_of(owner: &NodeRef) -> String {
    child_elements(owner)
        .iter()
        .find(|c| local_name(c) == "dependency" && attribute(c, "type") == "spec")
        .map(|c| attribute(c, "value"))
        .unwrap_or_default()
}

/// Every <error code> at or under the result element, in document order.
fn collect_errors(result: &NodeRef, out: &mut Vec<String>) {
    for n in iterate_axis(result, Axis::DescendantOrSelf) {
        if n.kind() == NodeKind::Element && local_name(&n) == "error" {
            let code = attribute(&n, "code");
            out.push(if code.is_empty() { "*".to_owned() } else { code });
        }
    }
}

/// True when every result the assertion accepts is an error: an <error>, or an <any-of> (not empty) of such.
fn only_errors(assertion: &NodeRef) -> bool {
    let mut pending = vec![assertion.clone()];
    while let Some(a) = pending.pop() {
        match local_name(&a) {
            "error" => {}
            "any-of" => {
                let alternatives = child_elements(&a);
                if alternatives.is_empty() {
                    return false;
                }
                pending.extend(alternatives);
            }
            _ => return false,
        }
    }
    true
}

/// Every test case of the suite at root (its catalog.xml), in catalog order, and the first error: a test-set
/// file that cannot be read is skipped and named.
pub fn read_qt3(root: &str) -> (Vec<Qt3Case>, Option<String>) {
    let mut cases = Vec::new();
    let folder = Path::new(root);
    let catalog = match load(&folder.join("catalog.xml").to_string_lossy()) {
        Ok(doc) => doc,
        Err(e) => return (cases, Some(e)),
    };
    let mut error = None;
    for set in child_elements(&NodeRef::document_element(&catalog)) {
        if local_name(&set) != "test-set" {
            continue;
        }
        let doc = match load(&folder.join(attribute(&set, "file")).to_string_lossy()) {
            Ok(doc) => doc,
            Err(e) => {
                error.get_or_insert(e);
                continue;
            }
        };
        let set_element = NodeRef::document_element(&doc);
        let own_name = attribute(&set_element, "name");
        let set_name = if own_name.is_empty() { attribute(&set, "name") } else { own_name };
        let set_spec = spec_of(&set_element);
        for test_case in child_elements(&set_element) {
            if local_name(&test_case) != "test-case" {
                continue;
            }
            let own_spec = spec_of(&test_case);
            let mut c = Qt3Case {
                set: set_name.clone(),
                name: attribute(&test_case, "name"),
                spec: if own_spec.is_empty() { set_spec.clone() } else { own_spec },
                ..Qt3Case::default()
            };
            for child in child_elements(&test_case) {
                match local_name(&child) {
                    "test" => {
                        c.from_file = has_attribute(&child, "file");
                        if c.from_file {
                            let set_file = folder.join(attribute(&set, "file"));
                            c.file = set_file.parent().unwrap_or(folder).join(attribute(&child, "file")).to_string_lossy().into_owned();
                        } else {
                            c.expression = child.string_value();
                        }
                    }
                    "result" => {
                        collect_errors(&child, &mut c.expected_errors);
                        let assertions = child_elements(&child);
                        c.error_only = assertions.len() == 1 && only_errors(&assertions[0]);
                    }
                    _ => {}
                }
            }
            cases.push(c);
        }
    }
    (cases, error)
}

/// True when a spec dependency's value includes XPath 3.1 - one of its words is XP31, XP31+, XP30+, XP20+ or
/// XP10+ - or there is none (no restriction).
pub fn applies_to_xpath31(spec: &str) -> bool {
    applies(spec, &["XP31", "XP31+", "XP30+", "XP20+", "XP10+"])
}

/// True when a spec dependency's value includes XQuery 3.1 - one of its words is XQ31, XQ31+, XQ30+ or XQ10+ - or
/// there is none.
pub fn applies_to_xquery31(spec: &str) -> bool {
    applies(spec, &["XQ31", "XQ31+", "XQ30+", "XQ10+"])
}

fn applies(spec: &str, words: &[&str]) -> bool {
    // No spec dependency is no restriction: the suite documents every dependency in its metadata (guide/running.html).
    let mut given = spec.split([' ', '\t', '\n', '\x0B', '\x0C', '\r']).filter(|w| !w.is_empty()).peekable();
    given.peek().is_none() || given.any(|w| words.contains(&w))
}

/// "kxtest qt3parse <qt3tests root> <out.tsv>": parses every XPath 3.1 expression of the suite, writes one line per
/// case (class, set, case, expected errors, the parser's message, the expression) and prints the counts. Exit code 0.
pub fn run_qt3_parse(root: &str, out_tsv: &str, xquery: bool) -> u8 {
    let (cases, error) = read_qt3(root);
    if let Some(e) = error {
        print(&format!("catalog error\t{e}"));
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut not_xpath, mut no_spec, mut from_file) = (0, 0, 0);
    let mut tsv = String::from("class\tset\tcase\texpected\tmessage\texpression\n");
    for c in &cases {
        if c.spec.is_empty() {
            no_spec += 1;
        }
        if !(if xquery { applies_to_xquery31(&c.spec) } else { applies_to_xpath31(&c.spec) }) {
            not_xpath += 1;
            continue;
        }
        let mut expression = c.expression.clone();
        if c.from_file {
            from_file += 1;
            if !xquery {
                continue;
            }
            match kx::host::read_file(&c.file) {
                Ok(bytes) => expression = String::from_utf8_lossy(&bytes).into_owned(),
                Err(e) => {
                    print(&format!("query file not read\t{}\t{e}", c.file));
                    continue;
                }
            }
        }
        let parsed = if xquery { parse_xquery(&expression).map(drop) } else { parse_xpath(&expression).map(drop) };
        let (code, message) = match parsed {
            Ok(_) => (String::new(), String::new()),
            Err(e) => {
                let message = e.describe();
                (e.code, message)
            }
        };
        let outcome = classify_parse(c, &code);
        *counts.entry(outcome).or_default() += 1;
        tsv += &format!("{outcome}\t{}\t{}\t{}\t{}\t{}\n", c.set, c.name, c.expected_errors.join(" "), field(&message), field(&expression));
    }
    print(&format!("test cases\t{}", cases.len()));
    print(&format!("{}\t{not_xpath}\t(of which without a spec dependency: {no_spec})", if xquery { "not XQuery 3.1" } else { "not XPath 3.1" }));
    print(&format!("expression in a file\t{from_file}"));
    for outcome in ["parsed", "rejected", "should-parse", "should-reject"] {
        print(&format!("{outcome}\t{}", counts.get(outcome).copied().unwrap_or(0)));
    }
    if let Err(e) = kx::host::write_file(out_tsv, tsv.as_bytes()) {
        print(&format!("cannot write\t{e}"));
    }
    0
}

/// How a parse came out against what the case expects. error_code: the parser's error, "" when it parsed.
/// "parsed" (read, and that is right), "rejected" (refused, and a syntax error is acceptable), "should-parse"
/// (refused, but no syntax error is acceptable), "should-reject" (read, but only a syntax error is).
pub fn classify_parse(c: &Qt3Case, error_code: &str) -> &'static str {
    let expects = |code: &str| c.expected_errors.iter().any(|e| e == code);
    if !error_code.is_empty() {
        return if expects(error_code) || expects("*") { "rejected" } else { "should-parse" };
    }
    if !c.error_only {
        return "parsed";
    }
    // Only errors are acceptable: reading it is right if any of them is not a syntax error (a later stage raises it).
    if c.expected_errors.iter().any(|e| e != "XPST0003") { "parsed" } else { "should-reject" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suite_xml::testing::{scratch, write};

    /// A small suite in the shape of w3c/qt3tests, written to a temporary folder; returns its root (UTF-8).
    fn sample_suite() -> String {
        let root = scratch("qt3");
        write(
            &format!("{root}\\catalog.xml"),
            "<catalog xmlns='http://www.w3.org/2010/09/qt-fots-catalog' test-suite='QT3' version='x'>\
             <test-set name='set-a' file='a/set-a.xml'/></catalog>",
        );
        write(
            &format!("{root}\\a\\set-a.xml"),
            "<test-set xmlns='http://www.w3.org/2010/09/qt-fots-catalog' name='set-a'>\
             <description>sample</description>\
             <dependency type='spec' value='XP20+ XQ10+'/>\
             <test-case name='ok-1'><description>d</description><test>1 + 1</test>\
             <result><assert-eq>2</assert-eq></result></test-case>\
             <test-case name='syntax-1'><test>1 +</test><result><error code='XPST0003'/></result></test-case>\
             <test-case name='either-1'><test>a</test>\
             <result><any-of><assert-empty/><error code='XPDY0002'/></any-of></result></test-case>\
             <test-case name='xq-only'><dependency type='spec' value='XQ30+'/><test>1</test>\
             <result><error code='XQST0031'/></result></test-case>\
             <test-case name='file-1'><test file='x.xq'/><result><assert-true/></result></test-case>\
             <test-case name='errors-only'><test><![CDATA[1 <]]></test>\
             <result><any-of><error code='XPST0003'/><error code='XPTY0004'/></any-of></result></test-case>\
             </test-set>",
        );
        root
    }

    #[test]
    fn qt3_reads_cases_and_expected_errors() {
        let (cases, error) = read_qt3(&sample_suite());
        assert_eq!(error, None);
        assert_eq!(cases.len(), 6);
        assert_eq!(cases[0].set, "set-a");
        assert_eq!(cases[0].name, "ok-1");
        assert_eq!(cases[0].expression, "1 + 1");
        assert!(!cases[0].from_file);
        assert!(cases[0].expected_errors.is_empty());
        assert!(!cases[0].error_only);
        assert_eq!(cases[0].spec, "XP20+ XQ10+");
        assert_eq!(cases[1].expected_errors.len(), 1);
        assert!(cases[1].error_only);
        assert_eq!(cases[2].expected_errors.len(), 1);
        assert!(!cases[2].error_only);
        assert_eq!(cases[3].spec, "XQ30+"); // the case's own spec wins
        assert!(cases[4].from_file);
        assert_eq!(cases[5].expression, "1 <");
        assert_eq!(cases[5].expected_errors.len(), 2);
        assert!(cases[5].error_only);
    }

    #[test]
    fn qt3_applies_to_xpath31() {
        assert!(applies_to_xpath31("XP20+ XQ10+"));
        assert!(applies_to_xpath31("XP31"));
        assert!(applies_to_xpath31("XP30+ XQ30+"));
        assert!(applies_to_xpath31("XP10+"));
        assert!(!applies_to_xpath31("XQ10+"));
        assert!(!applies_to_xpath31("XP30"));
        assert!(!applies_to_xpath31("XP20 XQ10"));
        // No spec dependency: no restriction (qt3tests guide/running.html - every dependency is in the metadata).
        assert!(applies_to_xpath31(""));
    }

    #[test]
    fn qt3_applies_to_xquery31() {
        assert!(applies_to_xquery31("XP20+ XQ10+"));
        assert!(applies_to_xquery31("XQ31"));
        assert!(applies_to_xquery31("XQ30+"));
        assert!(!applies_to_xquery31("XP31+"));
        assert!(!applies_to_xquery31("XQ10 XQ30"));
        assert!(applies_to_xquery31(""));
    }

    fn case(expected_errors: &[&str], error_only: bool) -> Qt3Case {
        Qt3Case { expected_errors: expected_errors.iter().map(|e| (*e).to_owned()).collect(), error_only, ..Qt3Case::default() }
    }

    #[test]
    fn qt3_classifies_parse_outcomes() {
        let value = Qt3Case::default();
        assert_eq!(classify_parse(&value, ""), "parsed");
        assert_eq!(classify_parse(&value, "XPST0003"), "should-parse");
        let syntax = case(&["XPST0003"], true);
        assert_eq!(classify_parse(&syntax, "XPST0003"), "rejected");
        assert_eq!(classify_parse(&syntax, ""), "should-reject");
        // Either a syntax error or a type error: a parser that reads it is right too (static analysis may raise XPTY0004).
        let either = case(&["XPST0003", "XPTY0004"], true);
        assert_eq!(classify_parse(&either, ""), "parsed");
        assert_eq!(classify_parse(&either, "XPST0003"), "rejected");
        let any_error = case(&["*"], true);
        assert_eq!(classify_parse(&any_error, "XPST0003"), "rejected");
    }
}
