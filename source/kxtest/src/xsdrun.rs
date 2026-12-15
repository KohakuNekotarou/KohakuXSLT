//! "kxtest xsdrun": runs the W3C XML Schema test suite (w3c/xsdtests) and judges every case. The suite's
//! suite.xml lists test sets (<testSetRef xlink:href/>); a test set holds test groups, and a group holds at most
//! one schema test (is this schema valid?) and any number of instance tests (is this document valid against the
//! group's schema?). Each test carries <expected validity version?/> lines and a <current status/> line.
//!
//! Versions: a test set, group or test may carry version="1.0 1.1 ...": the spec versions and implementation
//! choices it applies to. A test applies when every one of those attributes names at least one of the chosen
//! tokens, and its expected result is the first <expected> whose version is absent or chosen. The chosen tokens are
//! the XSD version (1.1 unless --version 1.0) and full-xpath-in-CTA, plus any --choose token.
//!
//! The judging is behind the Validator trait, so the run can start before there is a validator: with NoValidator
//! every applicable case is "notRun" and the TSV is the starting table (M6 J1).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use kx::host::write_file;
use kx::tree::{Axis, NodeRef, iterate_axis};

use crate::suite_xml::{attribute, child_elements, field, load, local_name, print};

const XLINK: &str = "http://www.w3.org/1999/xlink";

/// What a validator says about a schema or a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Valid,
    /// Invalid, with the reason (the first error).
    Invalid(String),
    /// The validator cannot judge this yet (a construct it does not support): never counted as pass or fail.
    Unsupported(String),
}

/// The validator under test.
pub trait Validator {
    /// Is the schema made of these documents (in the order the test names them) valid?
    fn check_schema(&mut self, schema_documents: &[PathBuf]) -> Outcome;
    /// Is the instance valid against the schema made of these documents? An empty list means no schema: the
    /// instance names its own (xsi:schemaLocation), or is checked against the built-in components only.
    fn check_instance(&mut self, schema_documents: &[PathBuf], instance: &Path) -> Outcome;
}

/// The validator of the starting table: there is none yet, so every case is unsupported.
pub struct NoValidator;

impl Validator for NoValidator {
    fn check_schema(&mut self, _: &[PathBuf]) -> Outcome {
        Outcome::Unsupported("no validator yet".to_owned())
    }
    fn check_instance(&mut self, _: &[PathBuf], _: &Path) -> Outcome {
        Outcome::Unsupported("no validator yet".to_owned())
    }
}

#[derive(Clone, Debug)]
pub struct XsdRunOptions {
    /// The suite file under the root: suite.xml, or extra-suite.xml.
    pub suite: String,
    /// "1.1" or "1.0".
    pub version: String,
    /// Further implementation choices (version tokens) to count as chosen.
    pub choose: Vec<String>,
    /// Only the test set with this name (empty: all).
    pub set: String,
    /// Only the test group with this name (empty: all).
    pub group: String,
}

impl Default for XsdRunOptions {
    fn default() -> Self {
        XsdRunOptions { suite: "suite.xml".to_owned(), version: "1.1".to_owned(), choose: Vec::new(), set: String::new(), group: String::new() }
    }
}

impl XsdRunOptions {
    fn chosen(&self) -> Vec<String> {
        let mut tokens = vec![self.version.clone()];
        if self.version == "1.1" {
            tokens.push("full-xpath-in-CTA".to_owned());
        }
        tokens.extend(self.choose.iter().cloned());
        tokens
    }
}

/// One <expected/>: the validity and the version tokens it is for (empty: all).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Expected {
    pub validity: String,
    pub version: Vec<String>,
}

/// One schema test or instance test, as the suite describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XsdTest {
    pub set: String,
    pub group: String,
    pub name: String,
    /// true: an instance test; false: a schema test.
    pub instance: bool,
    /// The schema documents of the group's schema test (for an instance test too).
    pub schema_documents: Vec<PathBuf>,
    pub instance_document: Option<PathBuf>,
    pub expected: Vec<Expected>,
    /// The <current status/>: accepted, stable, queried, disputed-spec, submitted ...
    pub status: String,
    /// The version attributes in force, outermost first (test set, group, test), each a token list.
    pub versions: Vec<Vec<String>>,
}

impl XsdTest {
    /// The case's key in the TSV: group and test name, and "schema" for a schema test.
    pub fn case(&self) -> String {
        if self.instance { format!("{}/{}", self.group, self.name) } else { format!("{}/schema:{}", self.group, self.name) }
    }

    /// Why the case does not apply to the chosen version, or None when it does.
    pub fn not_applicable(&self, chosen: &[String]) -> Option<String> {
        for v in &self.versions {
            if !v.is_empty() && !v.iter().any(|t| chosen.contains(t)) {
                return Some(format!("version {}", v.join(" ")));
            }
        }
        match self.expected_validity(chosen) {
            None => Some("no expected result for the chosen version".to_owned()),
            Some(v) if v != "valid" && v != "invalid" => Some(format!("expected {v}")),
            Some(_) => None,
        }
    }

    /// The expected validity for the chosen version tokens.
    pub fn expected_validity(&self, chosen: &[String]) -> Option<&str> {
        self.expected.iter().find(|e| e.version.is_empty() || e.version.iter().any(|t| chosen.contains(t))).map(|e| e.validity.as_str())
    }
}

fn tokens(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

/// The element's xlink:href, resolved against the folder of the file it is in, with "." and ".." taken out.
fn href(element: &NodeRef, folder: &Path) -> Option<PathBuf> {
    iterate_axis(element, Axis::Attribute)
        .find(|a| a.local_name() == "href" && a.namespace_uri() == XLINK)
        .map(|a| clean(&folder.join(a.string_value())))
}

/// path with its "." steps dropped and each ".." taking out the step before it (by the text alone).
fn clean(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if matches!(out.components().next_back(), Some(Component::Normal(_))) => {
                out.pop();
            }
            _ => out.push(c),
        }
    }
    out
}

/// The test's <expected/> lines and <current status/>.
fn expectations(test: &NodeRef) -> (Vec<Expected>, String) {
    let mut expected = Vec::new();
    let mut status = String::new();
    for c in child_elements(test) {
        match local_name(&c) {
            "expected" => expected.push(Expected { validity: attribute(&c, "validity"), version: tokens(&attribute(&c, "version")) }),
            "current" if status.is_empty() => status = attribute(&c, "status"),
            _ => {}
        }
    }
    (expected, status)
}

/// The tests of one test-set file, in document order. Errors (a file that cannot be read) are returned.
pub fn read_test_set(path: &Path) -> Result<(String, Vec<XsdTest>), String> {
    let doc = load(&path.to_string_lossy())?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let root = NodeRef::document_element(&doc);
    let set = attribute(&root, "name");
    let set_version = tokens(&attribute(&root, "version"));
    let mut tests = Vec::new();
    for group in child_elements(&root).into_iter().filter(|g| local_name(g) == "testGroup") {
        let group_name = attribute(&group, "name");
        let group_version = tokens(&attribute(&group, "version"));
        let mut schema_documents = Vec::new();
        for test in child_elements(&group) {
            let instance = match local_name(&test) {
                "schemaTest" => false,
                "instanceTest" => true,
                _ => continue,
            };
            let (expected, status) = expectations(&test);
            let mut t = XsdTest {
                set: set.clone(),
                group: group_name.clone(),
                name: attribute(&test, "name"),
                instance,
                expected,
                status,
                versions: vec![set_version.clone(), group_version.clone(), tokens(&attribute(&test, "version"))],
                ..XsdTest::default()
            };
            if instance {
                t.instance_document = child_elements(&test).iter().find(|c| local_name(c) == "instanceDocument").and_then(|c| href(c, folder));
                t.schema_documents = schema_documents.clone();
            } else {
                schema_documents =
                    child_elements(&test).iter().filter(|c| local_name(c) == "schemaDocument").filter_map(|c| href(c, folder)).collect();
                t.schema_documents = schema_documents.clone();
            }
            tests.push(t);
        }
    }
    Ok((set, tests))
}

/// The test-set files suite_path lists, in order.
pub fn read_suite(suite_path: &Path) -> Result<Vec<PathBuf>, String> {
    let doc = load(&suite_path.to_string_lossy())?;
    let folder = suite_path.parent().unwrap_or(Path::new(""));
    Ok(child_elements(&NodeRef::document_element(&doc))
        .iter()
        .filter(|c| local_name(c) == "testSetRef")
        .filter_map(|c| href(c, folder))
        .collect())
}

/// The verdict on one case: pass, fail, notRun (unsupported) or n/a; and the detail.
pub fn judge(test: &XsdTest, chosen: &[String], validator: &mut dyn Validator) -> (&'static str, String) {
    if let Some(why) = test.not_applicable(chosen) {
        return ("n/a", why);
    }
    let expected = test.expected_validity(chosen).unwrap_or_default();
    let outcome = if test.instance {
        match &test.instance_document {
            Some(doc) => validator.check_instance(&test.schema_documents, doc),
            None => return ("n/a", "no instance document".to_owned()),
        }
    } else {
        validator.check_schema(&test.schema_documents)
    };
    match (outcome, expected) {
        (Outcome::Unsupported(why), _) => ("notRun", why),
        (Outcome::Valid, "valid") => ("pass", String::new()),
        (Outcome::Invalid(why), "invalid") => ("pass", why),
        (Outcome::Valid, _) => ("fail", "said valid; expected invalid".to_owned()),
        (Outcome::Invalid(why), _) => ("fail", format!("said invalid ({why}); expected valid")),
    }
}

#[derive(Default)]
struct Counts {
    pass: usize,
    fail: usize,
    not_run: usize,
    not_applicable: usize,
}

impl Counts {
    fn add(&mut self, verdict: &str) {
        match verdict {
            "pass" => self.pass += 1,
            "fail" => self.fail += 1,
            "notRun" => self.not_run += 1,
            _ => self.not_applicable += 1,
        }
    }
    fn line(&self) -> String {
        format!("pass {}\tfail {}\tnotRun {}\tn/a {}", self.pass, self.fail, self.not_run, self.not_applicable)
    }
}

/// Runs the suite at root with the validator and writes one line per case to out_tsv: verdict, test set, case,
/// detail, then the kind, expected validity, status and the test's first document. Prints the counts by
/// contributor folder, by expected validity and by status. Exit code 0 (1 when the suite cannot be read).
pub fn run_xsd(root: &str, out_tsv: &str, options: &XsdRunOptions, validator: &mut dyn Validator) -> u8 {
    let started = Instant::now();
    let root = Path::new(root);
    let sets = match read_suite(&root.join(&options.suite)) {
        Ok(sets) => sets,
        Err(e) => {
            print(&format!("suite not read\t{e}"));
            return 1;
        }
    };
    let chosen = options.chosen();
    let mut tsv = String::from("verdict\tset\tcase\tdetail\tkind\texpected\tstatus\tdocument\n");
    let mut total = Counts::default();
    let mut by_folder: BTreeMap<String, Counts> = BTreeMap::new();
    let mut by_expected: BTreeMap<String, Counts> = BTreeMap::new();
    let mut by_status: BTreeMap<String, Counts> = BTreeMap::new();
    let mut not_applicable: BTreeMap<String, usize> = BTreeMap::new();
    for set_path in &sets {
        let folder = set_path.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let (set, tests) = match read_test_set(set_path) {
            Ok(read) => read,
            Err(e) => {
                print(&format!("test set not read\t{}\t{e}", set_path.display()));
                continue;
            }
        };
        if !options.set.is_empty() && set != options.set {
            continue;
        }
        for test in tests.iter().filter(|t| options.group.is_empty() || t.group == options.group) {
            let (verdict, detail) = judge(test, &chosen, validator);
            let kind = if test.instance { "instance" } else { "schema" };
            let expected = test.expected_validity(&chosen).unwrap_or("-");
            total.add(verdict);
            by_folder.entry(folder.clone()).or_default().add(verdict);
            by_expected.entry(format!("{kind} {expected}")).or_default().add(verdict);
            by_status.entry(test.status.clone()).or_default().add(verdict);
            if verdict == "n/a" {
                *not_applicable.entry(detail.clone()).or_default() += 1;
            }
            let document = if test.instance { test.instance_document.as_ref() } else { test.schema_documents.first() };
            let document = document.map(|d| d.strip_prefix(root).unwrap_or(d).to_string_lossy().replace('\\', "/")).unwrap_or_default();
            tsv += &format!("{verdict}\t{set}\t{}\t{}\t{kind}\t{expected}\t{}\t{}\n", field(&test.case()), field(&detail), test.status, field(&document));
        }
    }
    if let Err(e) = write_file(out_tsv, tsv.as_bytes()) {
        print(&format!("cannot write\t{e}"));
    }
    print(&format!("XSD version\t{}\tchosen {}", options.version, chosen.join(" ")));
    print(&format!("test sets\t{}", sets.len()));
    print(&format!("cases\t{}\t{}", total.pass + total.fail + total.not_run + total.not_applicable, total.line()));
    for (title, map) in [("folder", &by_folder), ("expected", &by_expected), ("status", &by_status)] {
        for (k, c) in map {
            print(&format!("{title}\t{k}\t{}", c.line()));
        }
    }
    for (why, n) in &not_applicable {
        print(&format!("n/a\t{why}\t{n}"));
    }
    print(&format!("seconds\t{}", started.elapsed().as_secs()));
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suite_xml::testing::{scratch, write};

    const SUITE: &str = r#"<testSuite xmlns="http://www.w3.org/XML/2004/xml-schema-test-suite/" xmlns:xlink="http://www.w3.org/1999/xlink">
  <testSetRef xlink:href="aMeta/a.testSet"/>
</testSuite>"#;

    const SET: &str = r#"<testSet xmlns="http://www.w3.org/XML/2004/xml-schema-test-suite/" xmlns:xlink="http://www.w3.org/1999/xlink" name="A">
  <testGroup name="g1">
    <schemaTest name="g1s">
      <schemaDocument xlink:href="../aData/g1.xsd"/>
      <expected validity="valid"/>
      <current status="accepted"/>
    </schemaTest>
    <instanceTest name="g1i1">
      <instanceDocument xlink:href="../aData/g1.xml"/>
      <expected validity="invalid"/>
      <current status="queried"/>
    </instanceTest>
  </testGroup>
  <testGroup name="g2" version="1.0">
    <schemaTest name="g2s">
      <schemaDocument xlink:href="../aData/g2.xsd"/>
      <expected validity="invalid"/>
      <current status="accepted"/>
    </schemaTest>
  </testGroup>
  <testGroup name="g3">
    <schemaTest name="g3s">
      <schemaDocument xlink:href="../aData/g3a.xsd"/>
      <schemaDocument xlink:href="../aData/g3b.xsd"/>
      <expected validity="invalid" version="1.0"/>
      <expected validity="valid" version="1.1"/>
      <current status="accepted"/>
    </schemaTest>
    <instanceTest name="g3i" version="Unicode_4.0.0">
      <instanceDocument xlink:href="../aData/g3.xml"/>
      <expected validity="valid"/>
      <current status="accepted"/>
    </instanceTest>
    <instanceTest name="g3j">
      <instanceDocument xlink:href="../aData/g3.xml"/>
      <expected validity="indeterminate"/>
      <current status="accepted"/>
    </instanceTest>
  </testGroup>
</testSet>"#;

    /// The small suite in a scratch folder of the test's own (the tests run at the same time).
    fn suite(name: &str) -> String {
        let root = scratch(name);
        write(&format!("{root}/suite.xml"), SUITE);
        write(&format!("{root}/aMeta/a.testSet"), SET);
        root
    }

    /// Says a schema is valid when its first document's name has no "2", and an instance invalid.
    struct Fake;
    impl Validator for Fake {
        fn check_schema(&mut self, docs: &[PathBuf]) -> Outcome {
            if docs[0].to_string_lossy().contains("g2") { Outcome::Invalid("bad".to_owned()) } else { Outcome::Valid }
        }
        fn check_instance(&mut self, _: &[PathBuf], _: &Path) -> Outcome {
            Outcome::Invalid("no".to_owned())
        }
    }

    #[test]
    fn reads_the_sets_groups_and_versions() {
        let root = suite("xsdrun-read");
        let sets = read_suite(&Path::new(&root).join("suite.xml")).unwrap();
        assert_eq!(sets.len(), 1);
        let (name, tests) = read_test_set(&sets[0]).unwrap();
        assert_eq!(name, "A");
        let cases: Vec<String> = tests.iter().map(XsdTest::case).collect();
        assert_eq!(cases, ["g1/schema:g1s", "g1/g1i1", "g2/schema:g2s", "g3/schema:g3s", "g3/g3i", "g3/g3j"]);
        // The instance test carries its group's schema documents.
        assert!(tests[1].schema_documents[0].ends_with("xsdrun-read/aData/g1.xsd"));
        assert_eq!(tests[3].schema_documents.len(), 2);
        assert_eq!(tests[1].status, "queried");
        let v11 = XsdRunOptions::default().chosen();
        let v10 = XsdRunOptions { version: "1.0".to_owned(), ..XsdRunOptions::default() }.chosen();
        assert_eq!(tests[2].not_applicable(&v11).as_deref(), Some("version 1.0"));
        assert_eq!(tests[2].not_applicable(&v10), None);
        assert_eq!(tests[3].expected_validity(&v11), Some("valid"));
        assert_eq!(tests[3].expected_validity(&v10), Some("invalid"));
        assert_eq!(tests[4].not_applicable(&v11).as_deref(), Some("version Unicode_4.0.0"));
        assert_eq!(tests[5].not_applicable(&v11).as_deref(), Some("expected indeterminate"));
    }

    #[test]
    fn judges_with_a_validator_and_without() {
        let root = suite("xsdrun-judge");
        let (_, tests) = read_test_set(&Path::new(&root).join("aMeta/a.testSet")).unwrap();
        let chosen = XsdRunOptions::default().chosen();
        let verdicts: Vec<&str> = tests.iter().map(|t| judge(t, &chosen, &mut Fake).0).collect();
        assert_eq!(verdicts, ["pass", "pass", "n/a", "pass", "n/a", "n/a"]);
        let verdicts: Vec<&str> = tests.iter().map(|t| judge(t, &chosen, &mut NoValidator).0).collect();
        assert_eq!(verdicts, ["notRun", "notRun", "n/a", "notRun", "n/a", "n/a"]);
        let chosen = XsdRunOptions { version: "1.0".to_owned(), ..XsdRunOptions::default() }.chosen();
        let (verdict, detail) = judge(&tests[3], &chosen, &mut Fake);
        assert_eq!((verdict, detail.as_str()), ("fail", "said valid; expected invalid"));
    }

    #[test]
    fn writes_the_table() {
        let root = suite("xsdrun-table");
        let out = format!("{root}/out.tsv");
        assert_eq!(run_xsd(&root, &out, &XsdRunOptions::default(), &mut NoValidator), 0);
        let tsv = String::from_utf8(kx::host::read_file(&out).unwrap()).unwrap();
        let lines: Vec<&str> = tsv.lines().collect();
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[1], "notRun\tA\tg1/schema:g1s\tno validator yet\tschema\tvalid\taccepted\taData/g1.xsd");
        assert!(lines[3].starts_with("n/a\tA\tg2/schema:g2s\tversion 1.0\tschema\tinvalid\t"));
        assert_eq!(run_xsd(&format!("{root}/missing"), &out, &XsdRunOptions::default(), &mut NoValidator), 1);
    }
}
