//! Reading the W3C test suites' catalogs: w3c/qt3tests (XPath and XQuery) and w3c/xslt30-test. Both list their
//! test sets in catalog.xml (<test-set name file/>); a test set lists its test cases. Dependencies come in two
//! forms: <dependency type value satisfied?/> (qt3tests) and <dependencies><spec value/><feature value/>...
//! </dependencies> (xslt30-test). A test set's own dependencies apply to every case in it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::ReadDir;
use std::path::{Path, PathBuf};

use kx::tree::NodeRef;

use crate::suite_xml::{attribute, child_elements, host, load, local_name, print};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dependency {
    /// The dependency's type: spec, feature, ...
    pub kind: String,
    pub value: String,
    /// false: the case applies when the dependency is NOT met.
    pub satisfied: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TestCase {
    pub set: String,
    pub name: String,
    /// The set's first, then the case's.
    pub dependencies: Vec<Dependency>,
}

fn collect_dependencies(owner: &NodeRef, out: &mut Vec<Dependency>) {
    let dependency = |kind: String, d: &NodeRef| Dependency { kind, value: attribute(d, "value"), satisfied: attribute(d, "satisfied") != "false" };
    for child in child_elements(owner) {
        match local_name(&child) {
            "dependency" => out.push(dependency(attribute(&child, "type"), &child)),
            "dependencies" => {
                for d in child_elements(&child) {
                    out.push(dependency(local_name(&d).to_owned(), &d));
                }
            }
            _ => {}
        }
    }
}

/// Every test case of the suite whose catalog is at catalog_path, in catalog order, and the first error: a
/// test-set file that cannot be read is skipped and named, the rest are still read.
pub fn read_catalog(catalog_path: &str) -> (Vec<TestCase>, Option<String>) {
    let mut tests = Vec::new();
    let catalog = match load(catalog_path) {
        Ok(doc) => doc,
        Err(e) => return (tests, Some(e)),
    };
    let folder = Path::new(catalog_path).parent().unwrap_or(Path::new(""));
    let mut error = None;
    for set in child_elements(&NodeRef::document_element(&catalog)) {
        if local_name(&set) != "test-set" {
            continue;
        }
        let set_name = attribute(&set, "name");
        let doc = match load(&folder.join(attribute(&set, "file")).to_string_lossy()) {
            Ok(doc) => doc,
            Err(e) => {
                error.get_or_insert(e);
                continue;
            }
        };
        let set_element = NodeRef::document_element(&doc);
        let mut set_dependencies = Vec::new();
        collect_dependencies(&set_element, &mut set_dependencies);
        for test_case in child_elements(&set_element) {
            if local_name(&test_case) != "test-case" {
                continue;
            }
            let mut t = TestCase { set: set_name.clone(), name: attribute(&test_case, "name"), dependencies: set_dependencies.clone() };
            collect_dependencies(&test_case, &mut t.dependencies);
            tests.push(t);
        }
    }
    (tests, error)
}

/// Every regular file under root, in the order a recursive directory walk meets them: a folder's entries in the
/// order Windows lists them, each subfolder walked where it is met (not followed through a link).
fn suite_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut open: Vec<ReadDir> = std::fs::read_dir(root).into_iter().collect();
    while let Some(entries) = open.last_mut() {
        let Some(Ok(entry)) = entries.next() else {
            open.pop(); // the folder's end, or a folder that cannot be listed further
            continue;
        };
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            open.extend(std::fs::read_dir(&path));
        } else if path.is_file() {
            files.push(path);
        }
    }
    files
}

/// "kxtest census <suite root>": the number of test cases per dependency, as TSV, and every .xml .xsl .xslt
/// .xsd file under the root that the parser rejects. Exit code 0.
pub fn run_census(suite_root: &str) -> u8 {
    let (tests, error) = read_catalog(&format!("{suite_root}\\catalog.xml"));
    if let Some(e) = error {
        print(&format!("catalog error\t{e}"));
    }
    let mut sets = BTreeSet::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new(); // "type\tvalue\tsatisfied" -> test cases
    for t in &tests {
        sets.insert(t.set.as_str());
        let seen: BTreeSet<String> = t.dependencies.iter().map(|d| format!("{}\t{}\t{}", d.kind, d.value, d.satisfied)).collect();
        for key in seen {
            *counts.entry(key).or_default() += 1;
        }
    }
    print(&format!("test cases\t{}", tests.len()));
    print(&format!("test sets\t{}", sets.len()));
    let mut rows: Vec<(String, usize)> = counts.into_iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.1)); // stable: equal counts stay in key order
    print("count\ttype\tvalue\tsatisfied");
    for (key, count) in &rows {
        print(&format!("{count}\t{key}"));
    }
    let host = host();
    let mut files = 0;
    let mut rejected = 0;
    for path in suite_files(Path::new(suite_root)) {
        let extension = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if !matches!(extension.as_str(), "xml" | "xsl" | "xslt" | "xsd") {
            continue;
        }
        files += 1;
        if let Err(problem) = kx::api::check_xml_file(&path.to_string_lossy(), &host) {
            rejected += 1;
            print(&format!("rejected\t{problem}"));
        }
    }
    print(&format!("files checked\t{files}\trejected\t{rejected}"));
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suite_xml::testing::{scratch, write};

    fn sample_catalog() -> String {
        let root = scratch("catalog");
        write(
            &format!("{root}\\catalog.xml"),
            "<catalog xmlns='http://www.w3.org/2010/09/qt-fots-catalog'>\
             <environment name='empty'/>\
             <test-set name='A' file='a.xml'/>\
             <test-set name='B' file='sub/b.xml'/>\
             </catalog>",
        );
        // The QT3 form: dependency elements, on the test set and on a test case.
        write(
            &format!("{root}\\a.xml"),
            "<test-set xmlns='http://www.w3.org/2010/09/qt-fots-catalog' name='A'>\
             <dependency type='spec' value='XP31+'/>\
             <test-case name='a1'><test>1</test></test-case>\
             <test-case name='a2'><dependency type='feature' value='higherOrderFunctions' satisfied='false'/><test>2</test></test-case>\
             </test-set>",
        );
        // The xslt30-test form: a dependencies element whose children are named by type.
        write(
            &format!("{root}\\sub\\b.xml"),
            "<test-set xmlns='http://www.w3.org/2012/10/xslt-test-catalog' name='B'>\
             <test-case name='b1'><dependencies><spec value='XSLT30+'/><feature value='streaming'/></dependencies></test-case>\
             </test-set>",
        );
        format!("{root}\\catalog.xml")
    }

    fn describe(t: &TestCase) -> String {
        let mut s = format!("{}/{}:", t.set, t.name);
        for d in &t.dependencies {
            s += &format!(" {}={}{}", d.kind, d.value, if d.satisfied { "" } else { "!" });
        }
        s
    }

    #[test]
    fn catalog_reads_sets_and_inherits_dependencies() {
        let (tests, error) = read_catalog(&sample_catalog());
        assert_eq!(error, None);
        assert_eq!(tests.len(), 3);
        assert_eq!(describe(&tests[0]), "A/a1: spec=XP31+");
        assert_eq!(describe(&tests[1]), "A/a2: spec=XP31+ feature=higherOrderFunctions!");
        assert_eq!(describe(&tests[2]), "B/b1: spec=XSLT30+ feature=streaming");
    }

    #[test]
    fn catalog_reports_a_missing_file() {
        let (tests, error) = read_catalog("C:\\no\\such\\catalog.xml");
        assert!(tests.is_empty());
        assert!(!error.unwrap_or_default().is_empty());
    }
}
