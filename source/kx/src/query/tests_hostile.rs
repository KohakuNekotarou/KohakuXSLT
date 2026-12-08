//! Expressions written to break things, trees large and odd, and the time large trees take: whatever the expression,
//! the evaluation ends - with its value or an error - and the process goes on.

use std::time::{Duration, Instant};

use super::{Hit, HostTree, HostTreeBuilder, Query, QueryOptions, RunOptions};

/// The outcome of text over tree, ended within 30 seconds in a release build: several times what the slowest takes
/// on a quiet machine, so that a busy one does not fail it, and far less than an evaluation that does not end.
fn outcome(tree: &HostTree, text: &str, run: &RunOptions) -> Result<Vec<Hit>, String> {
    let started = Instant::now();
    let result = Query::compile(text, &QueryOptions::default()).and_then(|q| q.evaluate(tree, run)).map_err(|e| e.code);
    println!("{:?}: {text}", started.elapsed());
    if !cfg!(debug_assertions) {
        assert!(started.elapsed() < Duration::from_secs(30), "{text}: {:?}", started.elapsed());
    }
    result
}

/// The error's code, or how many hits there were.
fn code(tree: &HostTree, text: &str) -> String {
    code_with(tree, text, &RunOptions::default())
}

/// What an expression that only stops at the limit of bytes runs with: the hosts' default in a release build; in a
/// debug build less, room for its input but not for what it multiplies (the same stop, sooner).
fn stopping() -> RunOptions {
    if cfg!(debug_assertions) { RunOptions { max_bytes: 256 << 20, ..RunOptions::default() } } else { RunOptions::default() }
}

fn code_with(tree: &HostTree, text: &str, run: &RunOptions) -> String {
    match outcome(tree, text, run) {
        Ok(hits) => format!("{} hits", hits.len()),
        Err(code) => code,
    }
}

fn values(tree: &HostTree, text: &str) -> Vec<Hit> {
    outcome(tree, text, &RunOptions::default()).unwrap_or_else(|code| panic!("{text}: {code}"))
}

fn value(s: &str) -> Hit {
    Hit::Value(s.to_owned())
}

fn empty() -> HostTree {
    HostTreeBuilder::new(0).finish().unwrap()
}

#[test]
fn huge_ranges() {
    let tree = empty();
    assert_eq!(code(&tree, "sum(1 to 1000000000000)"), "KXLM0001");
    assert_eq!(code(&tree, "reverse(1 to 1000000000000)"), "KXLM0001");
    assert_eq!(code(&tree, "for $i in 1 to 1000000000000 return $i"), "KXLM0001");
}

#[test]
fn endless_recursion() {
    assert_eq!(code(&empty(), "let $f := function($f) { $f($f) } return $f($f)"), "KXLM0004");
}

#[test]
fn huge_strings() {
    let tree = empty();
    let run = stopping();
    assert_eq!(code_with(&tree, "string-length(fold-left(1 to 64, 'x', function($a, $i) { concat($a, $a) }))", &run), "KXLM0003");
    assert_eq!(code_with(&tree, "string-length(fold-left(1 to 64, 'x', function($a, $i) { $a || $a }))", &run), "KXLM0003");
    let mb = "string-join((1 to 1000000) ! 'x')";
    assert_eq!(code_with(&tree, &format!("string-length(string-join((1 to 1000000) ! 'a', {mb}))"), &run), "KXLM0003");
    assert_eq!(code_with(&tree, &format!("string-length(replace(string-join((1 to 1000000) ! 'a'), 'a', {mb}))"), &run), "KXLM0003");
    assert_eq!(values(&tree, "string-length(codepoints-to-string((1 to 2000000) ! 65))"), [value("2000000")]);
}

#[test]
fn huge_maps_and_arrays() {
    let tree = empty();
    let run = stopping();
    let hundred = "string-join((1 to 100) ! 'x')";
    assert_eq!(code_with(&tree, &format!("array:size(fold-left(1 to 100000, [], function($a, $i) {{ array:append($a, {hundred}) }}))"), &run), "KXLM0003");
    assert_eq!(code_with(&tree, "serialize((1 to 2000000) ! map{'k': string-join((1 to 1000) ! 'x')})", &run), "KXLM0003");
}

#[test]
fn runaway_regex() {
    let started = Instant::now();
    let run = RunOptions { time_limit_ms: 2000, ..RunOptions::default() };
    let _ = outcome(&empty(), "matches(string-join((1 to 30) ! 'a'), '(a*)*b')", &run);
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
}

#[test]
fn deep_expressions() {
    let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert_eq!(Query::compile(&deep, &QueryOptions::default()).err().map(|e| e.code), Some("XPST0003".into()));
}

#[test]
fn empty_deep_and_wide_trees() {
    let tree = empty();
    assert_eq!(values(&tree, "//p"), []);
    assert_eq!(values(&tree, "string(.)"), [value("")]);
    let mut b = HostTreeBuilder::new(0);
    for i in 0..100_000 {
        b.start_element("e", i + 1).unwrap();
    }
    for _ in 0..100_000 {
        b.end_element().unwrap();
    }
    assert_eq!(values(&b.finish().unwrap(), "count(//e)"), [value("100000")]);
    let wide: u64 = if cfg!(debug_assertions) { 100_000 } else { 1_000_000 };
    let mut b = HostTreeBuilder::new(0);
    b.start_element("story", 1).unwrap();
    for i in 0..wide {
        b.start_element("p", 10 + 2 * i).unwrap();
        b.attribute("style", if i % 2 == 0 { "x" } else { "y" }, 11 + 2 * i).unwrap();
        b.end_element().unwrap();
    }
    b.end_element().unwrap();
    assert_eq!(values(&b.finish().unwrap(), "count(//p[@style='x'])"), [value(&(wide / 2).to_string())]);
}

#[test]
fn big_texts_are_not_counted_as_made() {
    let size: usize = if cfg!(debug_assertions) { 5_000_000 } else { 50_000_000 };
    let mut b = HostTreeBuilder::new(0);
    b.start_element("p", 1).unwrap();
    b.text(&"x".repeat(size), 2).unwrap();
    b.end_element().unwrap();
    let tree = b.finish().unwrap();
    assert_eq!(values(&tree, "string-length(//p)"), [value(&size.to_string())]);
    assert_eq!(values(&tree, "//*[contains(., 'zz')]"), []);
}

#[test]
fn trees_made_by_functions_are_counted() {
    // The same string made into a tree again and again: each tree is new, and counted (KXLM0003).
    let tree = empty();
    let run = RunOptions { max_bytes: if cfg!(debug_assertions) { 16 << 20 } else { 64 << 20 }, ..RunOptions::default() };
    let fragment = "let $s := string-join((1 to 10000) ! 'x') return count((1 to 20000) ! parse-xml-fragment($s))";
    assert_eq!(code_with(&tree, fragment, &run), "KXLM0003");
    let document = "let $s := '<a>' || string-join((1 to 10000) ! 'x') || '</a>' return count((1 to 20000) ! parse-xml($s))";
    assert_eq!(code_with(&tree, document, &run), "KXLM0003");
    let json = "let $j := '[' || string-join((1 to 1000) ! '\"xxxxxxxxxx\"', ',') || ']' return count((1 to 2000) ! json-to-xml($j))";
    assert_eq!(code_with(&tree, json, &run), "KXLM0003");
    let analyzed = "let $s := string-join((1 to 10000) ! 'a') return count((1 to 300) ! analyze-string($s, 'a'))";
    assert_eq!(code_with(&tree, analyzed, &run), "KXLM0003");
    assert_eq!(values(&tree, "let $s := string-join((1 to 10000) ! 'x') return count((1 to 10) ! parse-xml-fragment($s))"), [value("10")]);
}

/// A story of n paragraphs, each a p with a style, a text and a ruby with its text: five nodes (one an attribute).
/// Two in four are styled H2, one B; one in ten holds a full-width digit; the rubies' texts repeat every 1,000.
fn paragraphs(n: u64, h2: &str) -> HostTree {
    let mut b = HostTreeBuilder::new(0);
    b.start_element("story", 1).unwrap();
    let mut id = 10;
    for i in 0..n {
        let style = match i % 4 {
            0 | 1 => h2,
            2 => "B",
            _ => "Body",
        };
        b.start_element("p", id).unwrap();
        b.attribute("style", style, id + 1).unwrap();
        let digit = if i % 10 == 2 { "\u{ff11}" } else { "1" };
        b.text(&format!("paragraph {i} with a few words {digit} "), id + 2).unwrap();
        b.start_element("ruby", id + 3).unwrap();
        b.text(&format!("r{}", i % 1000), id + 4).unwrap();
        b.end_element().unwrap();
        b.end_element().unwrap();
        id += 5;
    }
    b.end_element().unwrap();
    b.finish().unwrap()
}

/// The times of building trees of 10,000 to a million nodes and of the proposal's three expressions over them (60
/// seconds at most each): run with --ignored --nocapture in a release build.
#[test]
#[ignore]
fn host_tree_timings() {
    let h2 = "\u{898b}\u{51fa}\u{3057}2";
    for n in [2_000, 20_000, 200_000] {
        let started = Instant::now();
        let tree = paragraphs(n, h2);
        let document = tree.document();
        println!("{n} paragraphs built in {:?}: {} nodes, {} attributes, {} bytes of text", started.elapsed(), document.node_count(), document.attributes.len(), document.text.len());
        for text in [
            format!("//p[@style='{h2}'][following-sibling::p[1]/@style='{h2}']"),
            "//ruby[. = preceding::ruby]".to_owned(),
            "//p[@style='B'][matches(., '[\u{ff10}-\u{ff19}]')]".to_owned(),
        ] {
            let started = Instant::now();
            let query = Query::compile(&text, &QueryOptions::default()).unwrap();
            let compiled = started.elapsed();
            let result = query.evaluate(&tree, &RunOptions { time_limit_ms: 60_000, ..RunOptions::default() });
            let described = match &result {
                Ok(hits) => format!("{} hits", hits.len()),
                Err(e) => e.code.clone(),
            };
            println!("  {text}: compiled in {compiled:?}, evaluated in {:?}: {described}", started.elapsed() - compiled);
        }
    }
}

#[test]
fn what_an_expression_holds_is_counted_when_the_program_counts_it() {
    // A copy of 20,000 integers in each of 300 function items: little is made, much is held.
    let closures = "let $s := 1 to 20000 return count(for $i in 1 to 300 return function() { $s })";
    let run = RunOptions { max_bytes: 4 << 20, held: Some(kx_alloc::held), ..RunOptions::default() };
    assert_eq!(code_with(&empty(), closures, &run), "KXLM0003");
    assert_eq!(code_with(&empty(), closures, &RunOptions { held: None, ..run }), "1 hits");
}
