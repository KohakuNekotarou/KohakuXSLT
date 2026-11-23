//! The tests of the functions on nodes (F&O 3.1 sections 2.1, 2.2, 13.1-13.3, 13.5, 13.7-13.9; M1c Task 5).

use super::test_helpers::{EvalSetup, run, run_on, run_with};

const DOC: &str = r#"<r xmlns:p="urn:p"><a id="1"><b>x</b><b>y</b></a><a id="2"><c/><p:b/></a><!--k--><?pi d?></r>"#;

fn on_doc(expression: &str) -> String {
    run_with(expression, &EvalSetup { xml: DOC.to_owned(), namespaces: vec![("p".into(), "urn:p".into())], ..EvalSetup::default() })
}

#[test]
fn fn_node_names() {
    assert_eq!(on_doc("name(//p:b)"), "string \"p:b\"");
    assert_eq!(on_doc("local-name(//p:b)"), "string \"b\"");
    assert_eq!(on_doc("namespace-uri(//p:b)"), "anyURI \"urn:p\"");
    assert_eq!(on_doc("node-name(//a[1])"), "QName {}a");
    assert_eq!(on_doc("node-name(//p:b)"), "QName {urn:p}p:b");
    assert_eq!(on_doc("name(())"), "string \"\"");
    assert_eq!(on_doc("local-name(())"), "string \"\"");
    assert_eq!(on_doc("namespace-uri(())"), "anyURI \"\"");
    assert_eq!(on_doc("node-name(())"), "()");
    assert_eq!(on_doc("name(1)"), "XPTY0004");
    assert_eq!(run("name()"), "XPDY0002");
    assert_eq!(run("1 ! name()"), "XPTY0004");
    assert_eq!(run("1 ! local-name()"), "XPTY0004");
    assert_eq!(run("1 ! namespace-uri()"), "XPTY0004");
    assert_eq!(run("1 ! node-name()"), "XPTY0004");
    // Nodes without a name, and the names of the other kinds.
    assert_eq!(on_doc("name(/)"), "string \"\"");
    assert_eq!(on_doc("name(//comment())"), "string \"\"");
    assert_eq!(on_doc("node-name((//text())[1])"), "()");
    assert_eq!(on_doc("node-name(//text()[1])"), "XPTY0004"); // the first text child of each parent: two nodes
    assert_eq!(on_doc("name(//processing-instruction())"), "string \"pi\"");
    assert_eq!(on_doc("node-name(//processing-instruction())"), "QName {}pi");
    assert_eq!(on_doc("name(/r/namespace::p)"), "string \"p\"");
    assert_eq!(on_doc("local-name(/r/namespace::p)"), "string \"p\"");
    assert_eq!(on_doc("node-name(/r/namespace::p)"), "QName {}p");
    assert_eq!(on_doc("namespace-uri(/r/namespace::p)"), "anyURI \"\"");
    assert_eq!(on_doc("namespace-uri(//a[1])"), "anyURI \"\"");
    assert_eq!(on_doc("name((//@id)[1])"), "string \"id\"");
    // The default namespace's node has no name.
    assert_eq!(run_on("<x xmlns='urn:d'/>", "node-name(/*/namespace::*[. = 'urn:d'])"), "()");
    assert_eq!(run_on("<x xmlns='urn:d'/>", "name(/*/namespace::*[. = 'urn:d'])"), "string \"\"");
    // The context item as the argument.
    assert_eq!(on_doc("//p:b/name()"), "string \"p:b\"");
    assert_eq!(on_doc("/r/a/local-name()"), "string \"a\", string \"a\"");
}

#[test]
fn fn_node_tree() {
    assert_eq!(on_doc("root(//c) is /"), "boolean true");
    assert_eq!(on_doc("root((//@id)[1]) is /"), "boolean true");
    assert_eq!(on_doc("//c/root() is /"), "boolean true");
    assert_eq!(on_doc("root(())"), "()");
    assert_eq!(run("root()"), "XPDY0002");
    assert_eq!(run("1 ! root()"), "XPTY0004");
    assert_eq!(on_doc("has-children(//c)"), "boolean false");
    assert_eq!(on_doc("has-children(/r)"), "boolean true");
    assert_eq!(on_doc("has-children(())"), "boolean false");
    assert_eq!(on_doc("has-children((//@id)[1])"), "boolean false");
    assert_eq!(on_doc("//b[1]/has-children()"), "boolean true");
    assert_eq!(on_doc("has-children(1)"), "XPTY0004");
    assert_eq!(on_doc("nilled(//a[1])"), "boolean false");
    assert_eq!(on_doc("nilled((//@id)[1])"), "()");
    assert_eq!(on_doc("nilled(/)"), "()");
    assert_eq!(on_doc("nilled(())"), "()");
    assert_eq!(run("1 ! nilled()"), "XPTY0004");
}

#[test]
fn fn_innermost_outermost() {
    assert_eq!(on_doc("innermost(//a | //b)"), "element b, element b, element a");
    assert_eq!(on_doc("outermost(//a | //b)"), "element a, element a");
    assert_eq!(on_doc("innermost(())"), "()");
    assert_eq!(on_doc("outermost(())"), "()");
    // In document order, without duplicates, whatever order they come in.
    assert_eq!(on_doc("innermost((//b, //b, /r))"), "element b, element b");
    assert_eq!(on_doc("outermost((//b, //b, //a[2]))"), "element b, element b, element a");
    // An element is an ancestor of its attributes.
    assert_eq!(on_doc("innermost((//a[1], //a[1]/@id))"), "attribute id=\"1\"");
    assert_eq!(on_doc("outermost((//a[1], //a[1]/@id))"), "element a");
    assert_eq!(on_doc("innermost(//node())/string()"), "string \"x\", string \"y\", string \"\", string \"\", string \"k\", string \"d\"");
    assert_eq!(on_doc("innermost(1)"), "XPTY0004");
}
