use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{JobError, SchematronOutcome, SchematronRequest, SourceInput, schematron, schematron_stylesheet};
use crate::schematron::Binding;
use crate::xdm::item::{Atomic, Item, QNameValue};
use crate::xdm::types::Type;

const SCH: &str = "http://purl.oclc.org/dsdl/schematron";

fn folder(files: &[(&str, &str)]) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("kx-sch-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, content) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    dir
}

/// A schema of the binding given (None: no queryBinding) around body.
fn schema(binding: Option<&str>, body: &str) -> String {
    let binding = binding.map(|b| format!(" queryBinding=\"{b}\"")).unwrap_or_default();
    format!("<schema xmlns=\"{SCH}\"{binding}>\n{body}\n</schema>")
}

fn request(dir: &std::path::Path) -> SchematronRequest {
    let mut request = SchematronRequest::new(dir.join("a.sch").to_string_lossy().into_owned(), SourceInput::File(dir.join("a.xml").to_string_lossy().into_owned()));
    request.limits.time_limit_ms = 30_000;
    request
}

fn run(request: SchematronRequest) -> Result<SchematronOutcome, JobError> {
    crate::host::run_with_stack(64 << 20, move || schematron(&request)).unwrap()
}

fn validate(schema: &str, xml: &str) -> Result<SchematronOutcome, JobError> {
    run(request(&folder(&[("a.sch", schema), ("a.xml", xml)])))
}

#[test]
fn a_document_that_meets_the_schema_is_valid() {
    let s = schema(Some("xslt3"), r#"<pattern><rule context="item"><assert test="@id">An item has an id.</assert></rule></pattern>"#);
    let outcome = validate(&s, r#"<list><item id="1"/><item id="2"/></list>"#).unwrap();
    assert!(outcome.findings.valid(), "{}", outcome.svrl);
    assert!(!outcome.svrl.contains("failed-assert") && !outcome.svrl.contains("fired-rule"), "{}", outcome.svrl);
    assert!(outcome.svrl.contains(r#"kx:failed="0""#), "{}", outcome.svrl);
    assert_eq!((outcome.phase.as_str(), outcome.binding), ("#ALL", Binding::Xslt3));
}

#[test]
fn a_failed_assertion_says_where_the_node_is() {
    let s = schema(Some("xslt3"), r#"<pattern id="p"><rule context="item"><assert test="@id" id="has-id">Item <value-of select="@n"/> has no id.</assert></rule></pattern>"#);
    let outcome = validate(&s, "<list>\n  <item id=\"1\"/>\n  <item\n    n=\"x\"/>\n</list>").unwrap();
    let f = &outcome.findings;
    assert_eq!((f.failed, f.reported, f.errors, f.warnings, f.omitted), (1, 0, 1, 0, 0), "{}", outcome.svrl);
    assert!(outcome.svrl.contains(r#"id="has-id""#) && outcome.svrl.contains(r#"kx:line="3""#) && outcome.svrl.contains("Item x has no id."), "{}", outcome.svrl);
    // A finding about an attribute is on its element's line; a role of warning makes it a warning.
    let s = schema(Some("xslt3"), r#"<pattern><rule context="@n"><report test=". = 'x'" role="warning">An n of x.</report></rule></pattern>"#);
    let outcome = validate(&s, "<list>\n  <item\n    n=\"x\"/>\n</list>").unwrap();
    assert_eq!((outcome.findings.reported, outcome.findings.warnings), (1, 1), "{}", outcome.svrl);
    assert!(outcome.svrl.contains(r#"kx:line="2""#) && outcome.svrl.contains("/@n"), "{}", outcome.svrl);
    assert!(!outcome.svrl.contains("urn:x-kohaku-xslt"), "{}", outcome.svrl);
}

#[test]
fn findings_past_the_limits_are_counted_not_kept() {
    let s = schema(Some("xslt3"), r#"<pattern><rule context="item"><assert test="@id">No id.</assert></rule></pattern>"#);
    let dir = folder(&[("a.sch", &s), ("a.xml", "<list><item/><item/><item/><item/><item/></list>")]);
    let mut r = request(&dir);
    r.report.per_check = 2;
    let outcome = run(r).unwrap();
    assert_eq!((outcome.findings.failed, outcome.findings.omitted), (5, 3));
    assert_eq!(outcome.svrl.matches("<svrl:failed-assert").count(), 2);
    assert!(outcome.svrl.contains(r#"kx:omitted="3""#));
    // The rules that fired with nothing to say, kept when asked.
    let mut r = request(&dir);
    r.report.quiet_rules = true;
    r.report.total = 1;
    let outcome = run(r).unwrap();
    assert_eq!((outcome.findings.failed, outcome.findings.omitted), (5, 4));
    assert_eq!(outcome.svrl.matches("<svrl:fired-rule").count(), 5);
}

#[test]
fn phases_choose_the_patterns() {
    let s = schema(
        Some("xslt3"),
        r#"<phase id="ids"><active pattern="ids"/></phase>
<phase id="names"><active pattern="names"/></phase>
<pattern id="ids"><rule context="item"><assert test="@id">No id.</assert></rule></pattern>
<pattern id="names"><rule context="item"><assert test="@name">No name.</assert></rule></pattern>"#,
    );
    let dir = folder(&[("a.sch", &s), ("a.xml", r#"<list><item name="a"/></list>"#)]);
    let all = run(request(&dir)).unwrap();
    assert_eq!(all.findings.failed, 1);
    let mut r = request(&dir);
    r.phase = Some("names".into());
    let names = run(r).unwrap();
    assert!(names.findings.valid() && names.phase == "names", "{}", names.svrl);
    let mut r = request(&dir);
    r.phase = Some("none".into());
    assert_eq!(run(r).err().unwrap().code, "KXSC0003");
}

#[test]
fn the_xslt_binding_compares_as_xpath_1_does() {
    // XPath 1.0 compares two attributes as numbers; 2.0 and later as strings ("10" < "9").
    let body = r#"<pattern><rule context="r"><assert test="@a &gt; @b">a is not more than b.</assert></rule></pattern>"#;
    let xml = r#"<r a="10" b="9"/>"#;
    let without = validate(&schema(None, body), xml).unwrap();
    assert!(without.findings.valid() && without.binding == Binding::Xslt, "{}", without.svrl);
    assert!(without.warnings.iter().any(|w| w.contains("queryBinding")), "{:?}", without.warnings);
    assert!(validate(&schema(Some("xslt"), body), xml).unwrap().findings.valid());
    assert!(!validate(&schema(Some("xslt2"), body), xml).unwrap().findings.valid());
    assert_eq!(validate(&schema(Some("xpath31"), body), xml).err().unwrap().code, "KXSC0002");
}

#[test]
fn abstract_patterns_and_rules_are_expanded() {
    let s = schema(
        Some("xslt3"),
        r#"<pattern abstract="true" id="required"><rule context="$element"><assert test="$attribute">The <name/> has no <value-of select="'$attribute'"/>.</assert></rule></pattern>
<pattern is-a="required" id="item-id"><param name="element" value="item"/><param name="attribute" value="@id"/></pattern>
<pattern><rule abstract="true" id="named"><assert test="@name">No name.</assert></rule><rule context="list"><extends rule="named"/></rule></pattern>"#,
    );
    let outcome = validate(&s, r#"<list><item/></list>"#).unwrap();
    assert_eq!(outcome.findings.failed, 2, "{}", outcome.svrl);
    assert!(outcome.svrl.contains("The item has no @id.") && outcome.svrl.contains(r#"id="item-id""#), "{}", outcome.svrl);
}

#[test]
fn an_error_is_placed_in_the_file_it_is_in() {
    let s = schema(Some("xslt3"), r#"<pattern><include href="sub/rule.sch"/></pattern>"#);
    let dir = folder(&[("a.sch", &s), ("a.xml", "<r/>"), ("sub/rule.sch", &format!("<rule xmlns=\"{SCH}\" context=\"r\">\n\n  <assert test=\"@a +\">Broken.</assert>\n</rule>"))]);
    let e = run(request(&dir)).err().unwrap();
    assert!(e.code.starts_with("XPST"), "{e:?}");
    assert!(e.file.ends_with("sub/rule.sch") && e.line == 3, "{e:?}");
    // An inclusion that comes back to itself.
    let dir = folder(&[("a.sch", &schema(Some("xslt3"), r#"<include href="b.sch"/>"#)), ("a.xml", "<r/>"), ("b.sch", r#"<include xmlns="http://purl.oclc.org/dsdl/schematron" href="b.sch"/>"#)]);
    assert_eq!(run(request(&dir)).err().unwrap().code, "KXSC0004");
}

#[test]
fn the_schemas_xslt_and_variables_are_there() {
    let s = schema(
        Some("xslt3"),
        r#"<ns prefix="f" uri="urn:f"/>
<let name="limit" value="3"/>
<xsl:function xmlns:xsl="http://www.w3.org/1999/XSL/Transform" name="f:twice" as="xs:integer" xmlns:xs="http://www.w3.org/2001/XMLSchema"><xsl:param name="n"/><xsl:sequence select="2 * xs:integer($n)"/></xsl:function>
<pattern><rule context="n"><let name="v" value="f:twice(.)"/><assert test="$v &lt;= $limit">Too big: <value-of select="$v"/>.</assert></rule></pattern>"#,
    );
    let dir = folder(&[("a.sch", &s), ("a.xml", "<r><n>1</n><n>2</n></r>")]);
    let outcome = run(request(&dir)).unwrap();
    assert_eq!(outcome.findings.failed, 1);
    assert!(outcome.svrl.contains("Too big: 4."), "{}", outcome.svrl);
    let mut r = request(&dir);
    r.params = vec![(QNameValue { prefix: String::new(), uri: String::new(), local: "limit".into() }, vec![Item::Atomic(Atomic::from_string("10", Type::UntypedAtomic))])];
    assert!(run(r).unwrap().findings.valid());
}

#[test]
fn a_schema_evaluates_no_xpath_it_makes_up() {
    let s = schema(Some("xslt3"), r#"<pattern><rule context="r"><assert test="false()"><xsl:evaluate xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xpath="'x'"/></assert></rule></pattern>"#);
    assert!(validate(&s, "<r/>").is_err());
}

#[test]
fn the_stylesheet_can_be_read() {
    let s = schema(Some("xslt3"), r#"<pattern><rule context="r"><assert test="@a">No a.</assert></rule></pattern>"#);
    let dir = folder(&[("a.sch", &s)]);
    let r = request(&dir);
    let text = crate::host::run_with_stack(64 << 20, move || schematron_stylesheet(&r)).unwrap().unwrap();
    assert!(text.contains("<xsl:stylesheet") && text.contains(r#"match="r""#), "{text}");
}
