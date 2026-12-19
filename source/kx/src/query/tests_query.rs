//! XPath expressions and XQuery queries applied to a host's tree: what they select comes back as the host's numbers and as strings.

use std::sync::Arc;

use super::{Hit, HostTree, HostTreeBuilder, Language, Query, QueryOptions, RunOptions};
use crate::collation::uca::{UcaProvider, UcaRequest};
use crate::collation::{Collations, Collator, html_ascii_case_insensitive};

fn node(id: u64) -> Hit {
    Hit::Node(id)
}

fn value(s: &str) -> Hit {
    Hit::Value(s.to_owned())
}

/// doc(0) > book(100) > p(1, @style=H 11) "One"(2), p(3, @style=B 13) "Two"(4), p(5, @style=H 15) "Three"(6)
fn book() -> HostTree {
    let mut b = HostTreeBuilder::new(0);
    b.start_element("book", 100).unwrap();
    for (id, style, text) in [(1, "H", "One"), (3, "B", "Two"), (5, "H", "Three")] {
        b.start_element("p", id).unwrap();
        b.attribute("style", style, id + 10).unwrap();
        b.text(text, id + 1).unwrap();
        b.end_element().unwrap();
    }
    b.end_element().unwrap();
    b.finish().unwrap()
}

/// Paragraphs (id, style, text) under a story element numbered 100.
fn story(paragraphs: &[(u64, &str, &str)]) -> HostTree {
    let mut b = HostTreeBuilder::new(0);
    b.start_element("story", 100).unwrap();
    for &(id, style, text) in paragraphs {
        b.start_element("p", id).unwrap();
        b.attribute("style", style, id + 1000).unwrap();
        b.text(text, id + 2000).unwrap();
        b.end_element().unwrap();
    }
    b.end_element().unwrap();
    b.finish().unwrap()
}

fn run_with(tree: &HostTree, text: &str, query: &QueryOptions, run: &RunOptions) -> Result<Vec<Hit>, String> {
    Query::compile(text, query).and_then(|q| q.evaluate(tree, run)).map_err(|e| e.code)
}

fn hits(tree: &HostTree, text: &str) -> Vec<Hit> {
    run_with(tree, text, &QueryOptions::default(), &RunOptions::default()).unwrap_or_else(|code| panic!("{text}: {code}"))
}

fn code(tree: &HostTree, text: &str, run: &RunOptions) -> String {
    match run_with(tree, text, &QueryOptions::default(), run) {
        Ok(h) => format!("{h:?}"),
        Err(code) => code,
    }
}

#[test]
fn host_nodes_come_back_as_their_ids() {
    let tree = book();
    assert_eq!(hits(&tree, "//p[@style='H']"), [node(1), node(5)]);
    assert_eq!(hits(&tree, "//p/@style"), [node(11), node(13), node(15)]);
    assert_eq!(hits(&tree, "//p/text()"), [node(2), node(4), node(6)]);
    assert_eq!(hits(&tree, "/"), [node(0)]);
    assert_eq!(hits(&tree, "//p[1], 1, //p[1]"), [node(1), value("1"), node(1)]);
}

#[test]
fn values_come_back_as_strings() {
    let tree = book();
    assert_eq!(hits(&tree, "count(//p)"), [value("3")]);
    assert_eq!(hits(&tree, "//p ! string()"), [value("One"), value("Two"), value("Three")]);
    assert_eq!(hits(&tree, "1.5, true(), xs:date('2026-12-06')"), [value("1.5"), value("true"), value("2026-12-06")]);
    assert_eq!(hits(&tree, "parse-xml('<a>x</a>')/a"), [value("x")]);
    let map = hits(&tree, "map{1:2}");
    assert!(matches!(map.as_slice(), [Hit::Value(v)] if v.contains("map")), "{map:?}");
}

#[test]
fn the_proposals_examples() {
    let h2 = "\u{898b}\u{51fa}\u{3057}2";
    let tree = story(&[(1, h2, "a"), (2, h2, "b"), (3, "B", "c"), (4, h2, "d")]);
    assert_eq!(hits(&tree, &format!("//p[@style='{h2}'][following-sibling::p[1]/@style='{h2}']")), [node(1)]);
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    for (id, text) in [(10, "x"), (20, "y"), (30, "x")] {
        b.start_element("ruby", id).unwrap();
        b.text(text, id + 1).unwrap();
        b.end_element().unwrap();
    }
    b.end_element().unwrap();
    let ruby = b.finish().unwrap();
    assert_eq!(hits(&ruby, "//ruby[. = preceding::ruby]"), [node(30)]);
    let digits = story(&[(1, "B", "abc"), (2, "B", "x\u{ff11}y"), (3, "H", "\u{ff12}")]);
    assert_eq!(hits(&digits, "//p[@style='B'][matches(., '[\u{ff10}-\u{ff19}]')]"), [node(2)]);
}

#[test]
fn errors_have_their_code_and_place() {
    let options = QueryOptions::default();
    let e = Query::compile("//p[", &options).err().expect("an error");
    assert_eq!((e.code.as_str(), e.line), ("XPST0003", 1));
    let wide = Query::compile("'\u{898b}\u{51fa}\u{3057}' +", &options).err().expect("an error");
    let narrow = Query::compile("'abc' +", &options).err().expect("an error");
    assert_eq!(wide.column, narrow.column);
    let tree = book();
    assert_eq!(code(&tree, "1 div 0", &RunOptions::default()), "FOAR0001");
    assert_eq!(code(&tree, "error()", &RunOptions::default()), "FOER0000");
}

#[test]
fn nothing_is_read_from_outside() {
    let tree = book();
    let run = RunOptions::default();
    assert_eq!(code(&tree, "doc('file:///C:/Windows/win.ini')", &run), "FODC0002");
    let text = code(&tree, "unparsed-text('file:///C:/Windows/win.ini')", &run);
    assert!(text.starts_with("FOUT"), "{text}");
    assert_eq!(code(&tree, "collection()", &run), "FODC0002");
    assert_eq!(hits(&tree, "environment-variable('PATH')"), []);
    assert_eq!(code(&tree, "doc('http://example.com/')", &run), "FODC0002");
}

#[test]
fn query_has_no_transform() {
    // A query has no XSLT processor to call: fn:transform is disabled.
    let tree = book();
    let stylesheet = "<xsl:stylesheet version=\"3.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\"><xsl:template name=\"xsl:initial-template\"><a/></xsl:template></xsl:stylesheet>";
    assert_eq!(code(&tree, &format!("transform(map{{'stylesheet-text': '{stylesheet}'}})?output"), &RunOptions::default()), "FOXT0004");
}

/// A host's UCA of the tests' own: the HTML ASCII collation for every request (InDesign's ICU is kxtest's to test).
struct HostUca;

impl UcaProvider for HostUca {
    fn open(&self, _request: &UcaRequest) -> Result<Arc<dyn Collator>, String> {
        Ok(html_ascii_case_insensitive())
    }
    fn description(&self) -> String {
        "HTML ASCII for every UCA URI".into()
    }
}

#[test]
fn the_hosts_collations_are_used() {
    // fallback=no: only a host's UCA can answer.
    let query = QueryOptions { default_collation: Some("http://www.w3.org/2013/collation/UCA?strength=primary;fallback=no".into()), ..QueryOptions::default() };
    assert_eq!(run_with(&book(), "'a' = 'A'", &query, &RunOptions::default()), Err("FOCH0002".into()));
    let run = RunOptions { collations: Arc::new(Collations { uca: Some(Arc::new(HostUca)), ..Collations::default() }), ..RunOptions::default() };
    assert_eq!(run_with(&book(), "'a' = 'A'", &query, &run), Ok(vec![value("true")]));
}

#[test]
fn the_limits_of_the_options_hold() {
    let tree = book();
    assert_eq!(code(&tree, "1 to 20", &RunOptions { max_sequence_length: 10, ..RunOptions::default() }), "KXLM0001");
    let deep = "let $f := function($f, $n) { if ($n = 0) then 0 else $f($f, $n - 1) } return $f($f, 20)";
    assert_eq!(code(&tree, deep, &RunOptions { max_call_depth: 10, ..RunOptions::default() }), "KXLM0004");
    let doubling = "string-length(fold-left(1 to 64, 'x', function($a, $i) { concat($a, $a) }))";
    assert_eq!(code(&tree, doubling, &RunOptions { max_bytes: 1 << 20, ..RunOptions::default() }), "KXLM0003");
    let defaults = RunOptions::default();
    assert_eq!((defaults.time_limit_ms, defaults.max_sequence_length, defaults.max_call_depth, defaults.max_bytes), (0, 2_000_000, 1_000, 1 << 30));
}

#[test]
fn the_strings_results_become_are_counted() {
    // A thousand references to one node of 100,000 characters: 100 MB once each is made a string.
    let tree = book();
    let text = "let $d := parse-xml('<a>' || string-join((1 to 100000) ! 'x') || '</a>') return (1 to 1000) ! $d";
    let limited = run_with(&tree, text, &QueryOptions::default(), &RunOptions { max_bytes: 64 << 20, ..RunOptions::default() });
    assert_eq!(limited.map(|h| h.len()), Err("KXLM0003".to_owned()));
    assert_eq!(hits(&tree, text).len(), 1000);
}

#[test]
fn xquery_over_the_tree() {
    let tree = book();
    let xquery = QueryOptions { language: Language::XQuery, ..QueryOptions::default() };
    let q = |text: &str| run_with(&tree, text, &xquery, &RunOptions::default());
    // The host's nodes are its numbers still; a node the query made is XML; a value is a string.
    let made = q("declare function local:h($p) { $p/@style = 'H' }; for $p in //p[local:h(.)] return ($p, <h n='{$p}'>{$p/text()}</h>), 'x' || 1");
    assert_eq!(made, Ok(vec![node(1), Hit::Xml("<h n=\"One\">One</h>".to_owned()), node(5), Hit::Xml("<h n=\"Three\">Three</h>".to_owned()), value("x1")]));
    // The same text in XPath is no expression; XQuery reads nothing from outside.
    assert_eq!(run_with(&tree, "<h/>", &QueryOptions::default(), &RunOptions::default()), Err("XPST0003".to_owned()));
    assert_eq!(q("import module namespace m = 'urn:m' at 'file:///m.xq'; 1"), Err("XQST0059".to_owned()));
    // A node of another tree in XPath is still its string value.
    assert_eq!(hits(&tree, "parse-xml('<a>b</a>')"), vec![value("b")]);
}

/// What the updating query gave over book(): its updates, or its error's code.
fn updates(text: &str) -> Result<Vec<super::Update>, String> {
    let xquery = QueryOptions { language: Language::XQuery, ..QueryOptions::default() };
    let outcome = Query::compile(text, &xquery).and_then(|q| q.evaluate_updating(&book(), &RunOptions::default())).map_err(|e| e.code)?;
    assert!(outcome.hits.is_empty(), "{:?}", outcome.hits);
    Ok(outcome.updates)
}

#[test]
fn an_updating_query_lists_its_updates_of_the_host_tree_in_the_order_they_are_applied() {
    use super::{InsertPlace, Piece, Update};
    let text = |s: &str| Piece::Text(s.to_owned());
    let list = updates(
        "delete node /book/p[3], insert node <q/> before /book/p[1], rename node /book/p[2] as 'h', \
         replace value of node /book/p[1]/@style with 'X', insert node attribute n {1} into /book/p[2], \
         insert node /book/p[3] as first into /book, replace node /book/p[2]/text() with 'T', replace value of node /book/p[1] with 'C'",
    );
    assert_eq!(list, Ok(vec![
        Update::Rename { target: 3, name: "h".to_owned() },
        Update::ReplaceValue { target: 11, value: "X".to_owned() },
        Update::InsertAttributes { target: 3, attributes: vec![("n".to_owned(), "1".to_owned())] },
        Update::Insert { place: InsertPlace::Before, target: 1, content: vec![Piece::Xml { xml: "<q/>".to_owned(), origin: None }] },
        Update::Insert { place: InsertPlace::First, target: 100, content: vec![Piece::Xml { xml: r#"<p style="H">Three</p>"#.to_owned(), origin: Some(5) }] },
        Update::ReplaceNode { target: 4, content: vec![text("T")] },
        Update::ReplaceContent { target: 1, text: "C".to_owned() },
        Update::Delete { target: 5 },
    ]));
    assert_eq!(updates("replace node /book/p[1]/@style with attribute class {'c'}"), Ok(vec![Update::ReplaceAttribute { target: 11, attributes: vec![("class".to_owned(), "c".to_owned())] }]));
    // fn:put puts a node of the tree as the updates change it.
    assert_eq!(updates("put(/book/p[1], 'file:///p.xml'), replace value of node /book/p[1]/@style with 'X'"), Ok(vec![
        Update::ReplaceValue { target: 11, value: "X".to_owned() },
        Update::Put { uri: "file:///p.xml".to_owned(), text: r#"<p style="X">One</p>"#.to_owned() },
    ]));
    // Checked first: an error gives no list. A tree the query made is changed for its errors only.
    assert_eq!(updates("insert node attribute style {'Y'} into /book/p[1]"), Err("XUDY0021".to_owned()));
    assert_eq!(updates("replace node /book/p[1] with 1, replace node /book/p[1] with 2"), Err("XUDY0016".to_owned()));
    assert_eq!(updates("delete node <r><a/></r>/a"), Ok(Vec::new()));
    assert_eq!(updates("let $r := <r/> return (insert node attribute a {1} into $r, insert node attribute a {2} into $r)"), Err("XUDY0021".to_owned()));
    // The query says whether it updates; evaluate refuses one that does.
    let xquery = QueryOptions { language: Language::XQuery, ..QueryOptions::default() };
    let updating = Query::compile("delete node //p", &xquery).unwrap();
    assert!(updating.is_updating() && !Query::compile("//p", &xquery).unwrap().is_updating());
    assert_eq!(updating.evaluate(&book(), &RunOptions::default()).map_err(|e| e.code), Err("KXNI0001".to_owned()));
}
