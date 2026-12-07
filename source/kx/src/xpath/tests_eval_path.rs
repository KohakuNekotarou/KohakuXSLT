//! The evaluator's tests of paths: the root, axis steps with their tests and predicates, the path operator, the node
//! set operators and node comparisons (M1c Task 5).

use std::time::{Duration, Instant};

use super::context::Limits;
use super::test_helpers::{EvalSetup, run, run_on, run_with};
use crate::host::run_with_stack;

const DOC: &str = r#"<r xmlns:p="urn:p"><a id="1"><b>x</b><b>y</b></a><a id="2"><c/><p:b/></a><!--k--><?pi d?></r>"#;

/// DOC as the context item, the prefix p bound to urn:p.
fn setup() -> EvalSetup {
    EvalSetup { xml: DOC.to_owned(), namespaces: vec![("p".into(), "urn:p".into())], ..EvalSetup::default() }
}

fn on_doc(expression: &str) -> String {
    run_with(expression, &setup())
}

#[test]
fn path_child_and_descendant() {
    assert_eq!(on_doc("/r/a/b"), "element b, element b");
    assert_eq!(on_doc("count(//b)"), "integer 2");
    assert_eq!(on_doc("//p:b"), "element p:b");
    assert_eq!(on_doc("count(//*:b)"), "integer 3");
    assert_eq!(on_doc("/r/a[2]/@id"), "attribute id=\"2\"");
    assert_eq!(on_doc("//a[@id = '2']/*"), "element c, element p:b");
    assert_eq!(on_doc("/r/node()"), "element a, element a, comment \"k\", processing-instruction pi");
    assert_eq!(on_doc("//processing-instruction('pi')"), "processing-instruction pi");
    assert_eq!(on_doc("/"), "document");
    assert_eq!(on_doc("r/a/b/text()"), "text \"x\", text \"y\"");
    assert_eq!(on_doc("/r/a/b/.."), "element a");
    assert_eq!(on_doc("//b/self::b"), "element b, element b");
    assert_eq!(on_doc("//text()"), "text \"x\", text \"y\"");
    assert_eq!(on_doc("//comment()"), "comment \"k\"");
    assert_eq!(on_doc("/r/a/@*"), "attribute id=\"1\", attribute id=\"2\"");
    assert_eq!(on_doc("/child::r/child::a/descendant::*"), "element b, element b, element c, element p:b");
    assert_eq!(on_doc("/r/a/following-sibling::node()"), "element a, comment \"k\", processing-instruction pi");
    assert_eq!(on_doc("//p:*"), "element p:b");
    assert_eq!(on_doc("//Q{urn:p}b"), "element p:b");
    assert_eq!(on_doc("//*[@id]/@id/string()"), "string \"1\", string \"2\"");
    assert_eq!(on_doc("count(//node())"), "integer 11");
    assert_eq!(on_doc("count(//element())"), "integer 7");
}

#[test]
fn path_reverse_axes_and_positions() {
    assert_eq!(on_doc("//c/ancestor::*[1]"), "element a");
    assert_eq!(on_doc("(//c/ancestor::*)[1]"), "element r");
    assert_eq!(on_doc("//b[2]/preceding-sibling::b/string()"), "string \"x\"");
    assert_eq!(on_doc("//c/preceding::b"), "element b, element b");
    assert_eq!(on_doc("/r/a[1]/following::*"), "element a, element c, element p:b");
    assert_eq!(on_doc("/descendant::*[last()]"), "element p:b");
    assert_eq!(on_doc("//c/preceding::*[1]/string()"), "string \"y\"");
    assert_eq!(on_doc("//c/preceding::*[last()]/@id/string()"), "string \"1\"");
    assert_eq!(on_doc("//p:b/ancestor-or-self::*[2]/@id/string()"), "string \"2\"");
    assert_eq!(on_doc("//c/parent::a/@id/string()"), "string \"2\"");
    assert_eq!(on_doc("//b[1]/following-sibling::*[1]/string()"), "string \"y\"");
    assert_eq!(on_doc("//c/ancestor::node()"), "document, element r, element a");
    assert_eq!(on_doc("(//b)[last()]/string()"), "string \"y\"");
}

#[test]
fn step_with_a_written_position() {
    // A first predicate "[N]" ends the walk at the Nth node: the same value as the predicate asked of every node.
    for step in [
        "/r/a/b[N]",
        "/r/node()[N]",
        "/r/a[N][@id = '2']/@id/string()",
        "/r/a[N][@id = '1']/@id/string()",
        "//c/following-sibling::*[N]",
        "/r/a/following-sibling::node()[N]",
        "//p:b/preceding-sibling::*[N]",
        "/r/processing-instruction()/preceding-sibling::node()[N]",
        "/r/comment()/preceding-sibling::*[N]/@id/string()",
        "//c/ancestor::*[N]",
        "//c/ancestor-or-self::node()[N]",
        "//c/preceding::*[N]/string()",
        "/r/a[1]/following::*[N]",
        "/descendant::b[N]/string()",
        "/descendant-or-self::node()[N]",
        "/r/a/@*[N]",
        "//b/self::b[N]/string()",
        "//b/parent::*[N]/@id/string()",
        "//b/text()[N]",
    ] {
        for n in 1..=5 {
            let short = step.replace('N', &n.to_string());
            let long = step.replacen("[N]", &format!("[position() = {n}]"), 1);
            assert_eq!(on_doc(&short), on_doc(&long), "{short}");
        }
    }
    assert_eq!(on_doc("//b[1]/following-sibling::*[1]/string()"), "string \"y\"");
    assert_eq!(on_doc("/r/comment()/preceding-sibling::*[1]/@id/string()"), "string \"2\"");
    assert_eq!(on_doc("/r/comment()/preceding-sibling::*[2]/@id/string()"), "string \"1\"");
    assert_eq!(on_doc("count(/r/a[0])"), "integer 0");
    assert_eq!(on_doc("count(/r/a[3])"), "integer 0");
    // A preceding sibling with a subtree of its own is passed over whole.
    assert_eq!(run_on("<r><s><e/><e><f/></e></s><t><e/></t><u/></r>", "/r/u/preceding-sibling::*[2]/e[2]/f/name()"), "string \"f\"");
}

#[test]
fn step_with_a_written_position_stops_the_walk() {
    // The next sibling, and the one before, of each of 100,000 siblings: asked of every sibling on the axis this is
    // their square - minutes; the time limit would end it.
    let mut xml = String::from("<r>");
    for _ in 0..100_000 {
        xml.push_str("<e/>");
    }
    xml.push_str("</r>");
    let timed = EvalSetup { xml, limits: Limits { time_limit_ms: 20_000, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("count(/r/e/following-sibling::e[1])", &timed), "integer 99999");
    assert_eq!(run_with("count(/r/e/preceding-sibling::e[1])", &timed), "integer 99999");
    assert_eq!(run_with("count(/r/e[following-sibling::*[1][self::e]])", &timed), "integer 99999");
}

#[test]
fn path_operator_rules() {
    assert_eq!(on_doc("(/r/a/b, /r/a/b)/."), "element b, element b");
    assert_eq!(on_doc("/r/a/(@id, b)"), "attribute id=\"1\", element b, element b, attribute id=\"2\"");
    assert_eq!(on_doc("/r/(1, 2)"), "integer 1, integer 2");
    assert_eq!(on_doc("/r/a/(1, .)"), "XPTY0018");
    assert_eq!(on_doc("(1, 2)/a"), "XPTY0019");
    assert_eq!(on_doc("1 ! a"), "XPTY0020");
    assert_eq!(on_doc("1 ! /"), "XPTY0020");
    assert_eq!(on_doc("/r/a/position()"), "integer 1, integer 2");
    assert_eq!(on_doc("/r/a/last()"), "integer 2, integer 2");
    assert_eq!(on_doc("/r/a/(if (@id = '1') then 1 else .)"), "XPTY0018");
    assert_eq!(on_doc("/r/(1, 2)/a"), "XPTY0019");
    assert_eq!(run("a"), "XPDY0002");
    assert_eq!(run("/"), "XPDY0002");
    assert_eq!(run("@id"), "XPDY0002");
}

#[test]
fn path_empty_operands_and_unbound_prefixes() {
    assert_eq!(on_doc("()/a"), "()");
    assert_eq!(on_doc("() | ()"), "()");
    assert_eq!(on_doc("() except //a"), "()");
    assert_eq!(on_doc("() is ()"), "()");
    assert_eq!(on_doc("//a[()]"), "()");
    assert_eq!(on_doc("//zz:b"), "XPST0081");
    assert_eq!(on_doc("@zz:id"), "XPST0081");
    assert_eq!(on_doc("namespace::zz:p"), "XPST0081");
    assert_eq!(super::test_helpers::error_at("//a/zz:b"), "XPST0081 at 1:5");
}

#[test]
fn path_sets_and_node_compare() {
    assert_eq!(on_doc("//b | //c"), "element b, element b, element c");
    assert_eq!(on_doc("//b union //c"), "element b, element b, element c");
    assert_eq!(on_doc("//* except //b"), "element r, element a, element a, element c, element p:b");
    assert_eq!(on_doc("//a intersect //*[@id]"), "element a, element a");
    assert_eq!(on_doc("1 | //b"), "XPTY0004");
    assert_eq!(on_doc("//b intersect 1"), "XPTY0004");
    assert_eq!(on_doc("(//a, //a) | ()"), "element a, element a");
    assert_eq!(on_doc("() intersect //c"), "()");
    assert_eq!(on_doc("(//* intersect //a except //a[1])/@id/string()"), "string \"2\"");
    assert_eq!(on_doc("//b[1] is //b[1]"), "boolean true");
    assert_eq!(on_doc("//b[1] is //b[2]"), "boolean false");
    assert_eq!(on_doc("//a[1] << //a[2]"), "boolean true");
    assert_eq!(on_doc("//a[2] >> //a[1]"), "boolean true");
    assert_eq!(on_doc("//a[1] >> //a[2]"), "boolean false");
    assert_eq!(on_doc("//a is //a"), "XPTY0004");
    assert_eq!(on_doc("() is //a[1]"), "()");
    assert_eq!(on_doc("//a[1] is ()"), "()");
    assert_eq!(on_doc("//b[1] is 1"), "XPTY0004");
    assert_eq!(on_doc("/r/a[1]/@id << /r/a[1]/b[1]"), "boolean true");
}

#[test]
fn path_namespaces() {
    assert_eq!(on_doc("count(/r/namespace::*)"), "integer 2");
    assert_eq!(on_doc("/r/namespace::p/string()"), "string \"urn:p\"");
    assert_eq!(on_doc("/r/namespace::xml/string()"), "string \"http://www.w3.org/XML/1998/namespace\"");
    assert_eq!(on_doc("count(//p:b/namespace::*)"), "integer 2");
    let default_p = EvalSetup { default_element_namespace: "urn:p".into(), ..setup() };
    assert_eq!(run_with("count(//b)", &default_p), "integer 1");
    // Attribute names do not take the default element namespace.
    assert_eq!(run_with("count(//@id)", &default_p), "integer 2");
    assert_eq!(run_with("count(//*:a/@id)", &default_p), "integer 2");
    // A name matches by its namespace URI, whatever prefix the document gave it.
    let other_prefix = EvalSetup { xml: "<r xmlns:q='urn:p'><q:b q:at='1'/><b/></r>".into(), ..setup() };
    assert_eq!(run_with("count(//p:b)", &other_prefix), "integer 1");
    assert_eq!(run_with("//p:b/@p:at/string()", &other_prefix), "string \"1\"");
    assert_eq!(run_with("name(//p:b)", &other_prefix), "string \"q:b\"");
}

#[test]
fn path_node_types() {
    assert_eq!(on_doc("//a[1] instance of element(a)"), "boolean true");
    assert_eq!(on_doc("(//@id)[1] instance of attribute(id, xs:untypedAtomic)"), "boolean true");
    assert_eq!(on_doc("//a[1] instance of element(a, xs:untyped)"), "boolean true");
    // "/ instance of ..." is a syntax error (A.1.2, leading-lone-slash: "instance" would start a relative path).
    assert_eq!(on_doc("/ instance of document-node(element(r))"), "XPST0003");
    assert_eq!(on_doc("(/) instance of document-node(element(r))"), "boolean true");
    assert_eq!(on_doc("(/) instance of document-node(element(a))"), "boolean false");
    assert_eq!(on_doc("//a instance of element(*)+"), "boolean true");
    assert_eq!(on_doc("//a[1] instance of element(a, xs:string)"), "boolean false");
    assert_eq!(on_doc("//comment() instance of comment()"), "boolean true");
    assert_eq!(on_doc("//text() instance of text()+"), "boolean true");
    assert_eq!(on_doc("/r/namespace::p instance of namespace-node()"), "boolean true");
    assert_eq!(on_doc("//processing-instruction() instance of processing-instruction(pi)"), "boolean true");
}

#[test]
fn path_schema_tests_resolve_their_names_first() {
    // An unbound prefix (XPST0081) is found before the missing schema declaration (XPST0008): qt3 K2-NameTest-35 and
    // -36, K2-NodeTest-25 to -27.
    assert_eq!(on_doc("schema-element(notBound:ncname)"), "XPST0081");
    assert_eq!(on_doc("schema-attribute(notBound:ncname)"), "XPST0081");
    assert_eq!(on_doc("document-node(schema-element(notBound:ncname))"), "XPST0081");
    assert_eq!(on_doc("1 instance of schema-element(notBound:x)"), "XPST0081");
    assert_eq!(on_doc("schema-element(p:x)"), "XPST0008");
    assert_eq!(on_doc("1 instance of schema-attribute(x)"), "XPST0008");
}

#[test]
fn path_large_document() {
    let xml = format!("<r>{}</r>", "<e/>".repeat(200_000));
    let start = Instant::now();
    assert_eq!(run_on(&xml, "count(//e)"), "integer 200000");
    if !cfg!(debug_assertions) {
        assert!(start.elapsed() < Duration::from_secs(2), "count(//e) took {:?}", start.elapsed());
    }
}

#[test]
fn path_long_axis_walks_look_at_the_clock() {
    // Each predicate walks the following axis of a large document: the time limit is seen during the walks, not
    // only between them.
    let xml = format!("<r>{}</r>", "<e/>".repeat(200_000));
    let timed = EvalSetup { xml, limits: Limits { time_limit_ms: 50, ..Limits::default() }, ..EvalSetup::default() };
    let start = Instant::now();
    assert_eq!(run_with("count(//e[count(following::e) ge 0])", &timed), "KXLM0002");
    if !cfg!(debug_assertions) {
        assert!(start.elapsed() < Duration::from_millis(500), "stopped after {:?}", start.elapsed());
    }
}

#[test]
fn path_descendant_shortcut_holds_no_inner_sequence() {
    // "//e" is descendant-or-self::node()/child::e; evaluated as descendant::e it never holds every node at once.
    let xml = format!("<r>{}</r>", "<e>t</e>".repeat(600));
    let short = EvalSetup { xml, limits: Limits { max_sequence_length: 1000, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("count(//e)", &short), "integer 600");
    // With a predicate the steps stay as they are: the first e child of each parent.
    assert_eq!(run_on("<r><s><e/><e/></s><s><e/></s></r>", "count(//e[1])"), "integer 2");
    assert_eq!(run_on("<r><s><e/><e/></s><s><e/></s></r>", "count(//e)"), "integer 3");
}

#[test]
fn path_long_chains_iterate() {
    // Paths, unions and intersections are one node however long: evaluated in loops on half a megabyte of stack.
    let n = 100_000;
    let path = format!("count({}.)", "self::node()/".repeat(n));
    let union = format!("count({}(/))", "(/) | ".repeat(n - 1));
    let intersect = format!("count({}(/))", "(/) intersect ".repeat(n - 1));
    for form in [path, union, intersect] {
        let result = run_with_stack(512 * 1024, || run_on("<r/>", &form));
        assert_eq!(result.as_deref(), Ok("integer 1"));
    }
}
