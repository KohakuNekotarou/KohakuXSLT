//! Predicates (XPath 3.1 sections 3.2.1 and 3.3.3). A predicate whose value cannot depend on its focus is asked once,
//! and a number picks its item without the other items' turns: the same items every item's turn would leave.

use std::time::{Duration, Instant};

use super::context::Limits;
use super::focus::reads_focus;
use super::parser::parse_xpath;
use super::test_helpers::{EvalSetup, run, run_on, run_with};

const ALL: &str = "integer 10, integer 20, integer 30";

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

#[test]
fn a_number_picks_its_item() {
    check(&[
        ("(10, 20, 30)[2]", "integer 20"),
        ("(10, 20, 30)[4]", "()"),
        ("(10, 20, 30)[0]", "()"),
        ("(10, 20, 30)[-1]", "()"),
        ("(10, 20, 30)[2.0]", "integer 20"),
        ("(10, 20, 30)[2.5]", "()"),
        ("(10, 20, 30)[1e0]", "integer 10"),
        ("(10, 20, 30)[xs:float(3)]", "integer 30"),
        ("(10, 20, 30)[xs:double('NaN')]", "()"),
        ("(10, 20, 30)[xs:double('INF')]", "()"),
        ("(10, 20, 30)[99999999999999999999]", "()"),
        ("(10, 20, 30)[2.00000000000000000001]", "()"),
        ("(10, 20, 30)[2.99999999999999999999]", "()"),
        ("let $i := 2 return (10, 20, 30)[$i]", "integer 20"),
        ("let $s := (10, 20, 30), $i := 3 return $s[$i]", "integer 30"),
        ("let $s := (10, 20, 30) return $s[count($s)]", "integer 30"),
        ("let $s := (10, 20, 30) return $s[count($s) + 1]", "()"),
        ("for $i in 1 to 3 return (10, 20, 30)[4 - $i]", "integer 30, integer 20, integer 10"),
        ("(10, 20, 30)[string-length('ab')]", "integer 20"),
        ("(10, 20, 30)[number('3')]", "integer 30"),
        ("let $s := (10, 20, 30) return ($s[3], $s[1])", "integer 30, integer 10"),
        ("let $s := (10, 20, 30) return $s[2][1]", "integer 20"),
        ("let $s := (10, 20, 30) return $s[2][2]", "()"),
        ("let $m := map{'i': 2} return (10, 20, 30)[$m?i]", "integer 20"),
        ("let $f := function($n) { $n + 1 } return (10, 20, 30)[$f(1)]", "integer 20"),
        ("let $s := (10, 20, 30) return (function() { $s[2] })()", "integer 20"),
        ("(4, 5, 6)[(1, 2, 3)[. = 2]]", "integer 5"),
    ]);
}

#[test]
fn another_value_keeps_all_or_none() {
    check(&[
        ("(10, 20, 30)[true()]", ALL),
        ("(10, 20, 30)[false()]", "()"),
        ("(10, 20, 30)['a']", ALL),
        ("(10, 20, 30)['']", "()"),
        ("(10, 20, 30)[()]", "()"),
        ("let $t := (1, 2) return (10, 20, 30)[exists($t)]", ALL),
        ("let $s := (10, 20, 30) return $s[true()]", ALL),
        ("let $s := (10, 20, 30) return $s[()]", "()"),
        ("(10, 20, 30)[(1, 2)]", "FORG0006"),
        ("let $s := (10, 20, 30) return $s[(1, 2)]", "FORG0006"),
        // No item asks the predicate of nothing.
        ("()[1 div 0]", "()"),
        ("let $e := () return $e[1 div 0]", "()"),
        ("(10)[1 div 0]", "FOAR0001"),
        ("let $s := (10) return $s[1 div 0]", "FOAR0001"),
    ]);
}

#[test]
fn the_focus_is_asked_where_the_predicate_reads_it() {
    check(&[
        ("(10, 20, 30)[last()]", "integer 30"),
        ("(10, 20, 30)[position() = 2]", "integer 20"),
        ("(10, 20, 30)[. = 20]", "integer 20"),
        ("(3, 2, 1)[.]", "integer 2"),
        ("count(('a', 'bb', 'ccc')[string-length()])", "integer 3"),
        ("(10, 20, 30)[function-lookup(xs:QName('fn:position'), 0)() = 2]", "integer 20"),
        ("(10, 20, 30)[position#0() = 3]", "integer 30"),
        ("(10, 20, 30)[let $p := position() return $p = 1]", "integer 10"),
        ("(10, 20, 30)[. ! (. = 30)]", "integer 30"),
        ("(10, 20, 30)[?1]", "XPTY0004"),
        ("([10], [20])[?1 = 20]?*", "integer 20"),
        // The focus where the function item was made, not the predicate's.
        ("(7, 8, 9) ! (let $f := position#0 return (10, 20, 30)[$f()])", "integer 10, integer 20, integer 30"),
    ]);
}

#[test]
fn the_last_item() {
    check(&[
        ("(10, 20, 30)[last()]", "integer 30"),
        ("()[last()]", "()"),
        ("let $s := (10, 20, 30) return $s[last()]", "integer 30"),
        ("let $e := () return $e[last()]", "()"),
        ("let $s := (10, 20, 30) return $s[last()][last()]", "integer 30"),
        ("(10, 20, 30)[fn:last()]", "integer 30"),
        ("(10, 20, 30)[last() - 1]", "integer 20"),
    ]);
    let xml = "<r><e>1</e><e>2</e><e>3</e><e>4</e></r>";
    assert_eq!(run_on(xml, "string(/r/e[last()])"), "string \"4\"");
    // A reverse axis counts from the nearest: the last is the farthest.
    assert_eq!(run_on(xml, "string(/r/e[3]/preceding-sibling::e[last()])"), "string \"1\"");
    assert_eq!(run_on(xml, "count(/r/x[last()])"), "integer 0");
}

#[test]
fn what_reads_the_focus() {
    for (expression, reads) in [
        ("$i", false),
        ("1", false),
        ("$i + 1", false),
        ("-$i", false),
        ("$i cast as xs:integer", false),
        ("count($t)", false),
        ("count($t/x)", false),
        ("$t/x[position() = 1]", false),
        ("$t ! string()", false),
        ("$s[.]", false),
        ("$m?i", false),
        ("$f(1)", false),
        ("function() { . }", false),
        ("string-length('ab')", false),
        ("string#1", false),
        ("$x => string()", false),
        ("$x => string-length()", false),
        ("for $x in $s return $x + 1", false),
        ("key('k', 1, $d)", false),
        ("id('a', $d)", false),
        ("generate-id($n)", false),
        (".", true),
        ("x", true),
        ("/x", true),
        ("//x", true),
        ("?i", true),
        ("x/$i", true),
        (". ! $i", true),
        ("$f(.)", true),
        ("map { 'a': . }", true),
        ("[1, .]", true),
        ("if ($a) then 1 else .", true),
        ("for $x in . return $x", true),
        ("some $x in $s satisfies $x = .", true),
        ("string-length()", true),
        ("position()", true),
        ("last() - 1", true),
        ("position#0", true),
        ("string#0", true),
        ("'en' => lang()", true),
        ("lang('en')", true),
        ("id('a')", true),
        ("key('k', 1)", true),
        ("generate-id()", true),
        ("current()", true),
        ("function-lookup(xs:QName('fn:position'), 0)", true),
        ("$m?(.)", true),
        ("$s[1](.)", true),
    ] {
        let ast = parse_xpath(expression).unwrap_or_else(|e| panic!("{expression}: {}", e.code));
        assert_eq!(reads_focus(&ast), reads, "{expression}");
    }
}

#[test]
fn steps_take_a_number_too() {
    let xml = "<r><e>1</e><e>2</e><e>3</e><e>4</e></r>";
    for (expression, expected) in [
        ("let $i := 2 return string(/r/e[$i])", "string \"2\""),
        ("let $i := 5 return count(/r/e[$i])", "integer 0"),
        // A reverse axis counts from the nearest.
        ("let $i := 1 return string(/r/e[4]/preceding-sibling::e[$i])", "string \"3\""),
        ("let $i := 2 return string(/r/e[4]/preceding-sibling::e[$i])", "string \"2\""),
        ("let $i := 2 return string(/r/e[position() > 1][$i])", "string \"3\""),
        ("let $t := true() return count(/r/e[$t])", "integer 4"),
        ("let $t := false() return count(/r/e[$t])", "integer 0"),
        ("count(/r/e[1 div 0])", "FOAR0001"),
        ("count(/r/x[1 div 0])", "integer 0"),
        ("let $i := 2 return string((/r/e)[$i])", "string \"2\""),
        ("let $e := /r/e return string($e[3])", "string \"3\""),
        ("let $e := /r/e return string($e[count(/r/e)])", "string \"4\""),
        ("string(/r/e[count(../e)])", "string \"4\""),
    ] {
        assert_eq!(run_on(xml, expression), expected, "{expression}");
    }
}

#[test]
fn picking_by_number_is_not_a_walk() {
    // Each pick is one step, not a turn for every item nor a copy of the sequence (that would be hours: the limit
    // ends it).
    let n: u64 = if cfg!(debug_assertions) { 20_000 } else { 200_000 };
    let setup = EvalSetup { limits: Limits { time_limit_ms: 20_000, ..Limits::default() }, ..EvalSetup::default() };
    let doubled = format!("let $s := (1 to {n}) ! (. * 2) return");
    let started = Instant::now();
    for (body, expected) in [
        ("sum(for $i in 1 to count($s) return $s[$i])", n * (n + 1)),
        ("sum(for $i in 1 to count($s) return ($s[1], $s[count($s)]))", 2 * n * (n + 1)),
        ("sum(for $i in 1 to count($s) return $s[last()])", 2 * n * n),
        // Nor is a look at a variable a copy of it.
        ("sum(for $i in 1 to count($s) return (count($s), head($s))[exists($s)][not(empty($s))])", n * (n + 2)),
    ] {
        assert_eq!(run_with(&format!("{doubled} {body}"), &setup), format!("integer {expected}"), "{body}");
    }
    assert_eq!(run_with(&format!("let $s := (1 to {n}) ! string() return count(for $i in 1 to count($s) return $s[$i])"), &setup), format!("integer {n}"));
    assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
}

#[test]
fn a_step_of_nodes_as_a_predicate_asks_whether_there_is_one() {
    // What the walk that stops at the first node gives is what the whole walk gives: the count of the step's nodes
    // (which walks all of them) is the oracle.
    let xml = "<r><s><a k='1'/><p>t</p><x/></s><s><a/><x id='i'/><a/></s><x/><a><x/></a><a/></r>";
    for step in [
        "following::x",
        "preceding::x",
        "following-sibling::x",
        "preceding-sibling::x",
        "ancestor::s",
        "descendant::x",
        "child::x",
        "parent::s",
        "following::*",
        "following::x[2]",
        "preceding::x[1]",
        "following::x[3]",
        "following::x[@id]",
        "following::x[last()]",
        "following::x[position() > 1]",
        "following::x/@id",
        "../x",
        "../x/following::a",
        "following::nothing",
        "@k",
        "following::x | preceding::x",
    ] {
        let by_existence = run_on(xml, &format!("for $a in //a return count($a[{step}])"));
        let by_count = run_on(xml, &format!("for $a in //a return count($a[count({step}) > 0])"));
        assert_eq!(by_existence, by_count, "{step}");
        let as_a_boolean = run_on(xml, &format!("for $a in //a return boolean($a/({step}))"));
        let by_count = run_on(xml, &format!("for $a in //a return count($a/({step})) > 0"));
        assert_eq!(as_a_boolean, by_count, "boolean of {step}");
    }
    for (expression, expected) in [
        ("count(//a[following::x])", "integer 3"),
        ("count(//a[preceding::x])", "integer 4"),
        ("count(//a[following::x[2]])", "integer 3"),
        ("count(//a[following::x/@id])", "integer 2"),
        ("if (/r/s[1]/following::x) then 'y' else 'n'", "string \"y\""),
        ("if (/r/a[last()]/following::x) then 'y' else 'n'", "string \"n\""),
        // The errors of a path are its own, whether its value or whether it has one is asked.
        ("count(//a[(1, 2)/x])", "XPTY0019"),
        ("count((1, 2)[child::x])", "XPTY0020"),
        ("count(//a[string(.)/x])", "XPTY0019"),
    ] {
        assert_eq!(run_on(xml, expression), expected, "{expression}");
    }
}

#[test]
fn following_and_preceding_asked_again_and_again_answer_as_their_walks_do() {
    // Asked from many origins, a plain step on following or preceding finds its nodes in one pass and answers from
    // their bounds. From every kind of origin, before and after it has done so (the second round asks it again),
    // its answers are the counts' (which walk the whole axis).
    let xml = "<r xmlns:p='urn:p'><?pi x?><s k='1'><a/>t<x id='1'><y/></x><!--c--></s><x><z/></x><s><a j='2'><x/></a>\
               <b>u<x id='2'/></b></s><x><y><z/></y></x><a/>v<?pi y?></r>";
    for step in [
        "following::x",
        "preceding::x",
        "following::*",
        "preceding::*",
        "following::node()",
        "preceding::node()",
        "following::text()",
        "preceding::comment()",
        "following::processing-instruction()",
        "preceding::processing-instruction('pi')",
        "following::nothing",
        "following::x/@id",
        "preceding::x/@id",
        "following::x/y",
        "preceding::x/descendant::z",
        "following::x/following::y",
        "preceding::*/@*",
        "following::x[1]/@id",
        "preceding::x[2]/y",
        "following::s/a/x",
        "following::x/..",
    ] {
        let origins = "(//node() | //@* | //*/namespace::*)";
        let by_existence = run_on(xml, &format!("for $round in 1 to 2, $n in {origins} return exists($n[{step}])"));
        let by_count = run_on(xml, &format!("for $round in 1 to 2, $n in {origins} return exists($n[count({step}) > 0])"));
        assert_eq!(by_existence, by_count, "{step}");
        let as_a_boolean = run_on(xml, &format!("for $round in 1 to 2, $n in {origins} return boolean($n/({step}))"));
        assert_eq!(as_a_boolean, by_count, "boolean of {step}");
    }
    // What a step learned of one document says nothing of another.
    let documents = "(parse-xml('<r><a/><a/><a/><x/></r>'), parse-xml('<r><x/><a/><a/><a/></r>'))";
    assert_eq!(
        run_on("<r/>", &format!("for $d in ({documents}, reverse({documents})), $i in 1 to 3 return count($d//a[following::x])")),
        "integer 3, integer 3, integer 3, integer 0, integer 0, integer 0, \
         integer 0, integer 0, integer 0, integer 3, integer 3, integer 3"
    );
}

#[test]
fn a_step_whose_nodes_are_far_or_none_is_asked_in_one_pass() {
    // The nodes a step is after are far from every origin, or there are none: each walk would cross the document,
    // the square of its size in all.
    let n = if cfg!(debug_assertions) { 5_000 } else { 100_000 };
    let started = Instant::now();
    let mut last = String::from("<r>");
    for _ in 0..n - 1 {
        last.push_str("<a/>");
    }
    last.push_str("<x/></r>");
    let mut pairs = String::from("<r>");
    for _ in 0..n / 2 {
        pairs.push_str("<a/><x/>");
    }
    pairs.push_str("</r>");
    for (xml, expression, expected) in [
        (&last, "count(//a[following::x])", n - 1),
        (&last, "count(//a[following::x/@id])", 0),
        (&last, "count(//a[preceding::x])", 0),
        (&last, "count(//x[preceding::a])", 1),
        (&last, "count(//a[preceding::a/@id])", 0),
        (&pairs, "count(//a[following::x/@id])", 0),
        (&pairs, "count(//x[preceding::a/self::a])", n / 2),
    ] {
        let setup = EvalSetup { xml: xml.clone(), limits: Limits { time_limit_ms: 60_000, ..Limits::default() }, ..EvalSetup::default() };
        assert_eq!(run_with(expression, &setup), format!("integer {expected}"), "{expression}");
    }
    assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
}

#[test]
fn a_step_asked_whether_it_has_a_node_walks_no_further_than_the_first() {
    // Every element has following elements: walking to the end of the document for each would take time with the
    // square of its size (hours here; the time limit ends it).
    let n = if cfg!(debug_assertions) { 5_000 } else { 100_000 };
    let mut xml = String::from("<r>");
    for _ in 0..n / 2 {
        xml.push_str("<a/><x/>");
    }
    xml.push_str("</r>");
    let setup = EvalSetup { xml, limits: Limits { time_limit_ms: 60_000, ..Limits::default() }, ..EvalSetup::default() };
    let started = Instant::now();
    for (expression, expected) in [
        ("count(//*[following::*])", n - 1),
        ("count(//a[following::x])", n / 2),
        ("count(//x[preceding::a])", n / 2),
        ("count(//a[following-sibling::*[2]])", n / 2 - 1),
        ("count(//a[../x])", n / 2),
    ] {
        assert_eq!(run_with(expression, &setup), format!("integer {expected}"), "{expression}");
    }
    assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
}
