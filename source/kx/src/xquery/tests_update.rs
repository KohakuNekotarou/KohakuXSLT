//! The XQuery Update Facility 3.0's static rules: where an updating expression may stand (XUST0001), updating and
//! simple functions, and the dynamic call of an updating function (XUDY0038).

use crate::xpath::test_helpers::{EvalSetup, run_or_message, run_with};

fn q(query: &str) -> String {
    run_with(query, &EvalSetup { xquery: true, ..EvalSetup::default() })
}

/// The pending update list query ends with, or the code of the error it raises.
fn pending(query: &str) -> String {
    let out = run_or_message(query, &EvalSetup { xquery: true, ..EvalSetup::default() });
    match out.strip_prefix("KXNI0001: updates are not applied here: ") {
        Some(list) => list.to_owned(),
        None => out.split(':').next().unwrap_or_default().to_owned(),
    }
}

/// The update an expression makes is not made yet: a query that gets as far as making one is right as far as the
/// static rules go.
const MADE: &str = "KXNI0001";

#[test]
fn updating_expressions_stand_where_the_table_lets_them() {
    for query in [
        "delete node <r><a/></r>/a",
        "(delete node <r><a/></r>/a, 1)",
        "for $x in (1, 2) return delete node <r><a/></r>/a",
        "if (true()) then delete node <r><a/></r>/a else ()",
        "switch (1) case 1 return delete node <r><a/></r>/a default return ()",
        "typeswitch (1) case xs:integer return delete node <r><a/></r>/a default return ()",
        "try { delete node <r><a/></r>/a } catch * { () }",
        "<a>{ delete node <r><b/></r>/b }</a>",
        "element a { delete node <r><b/></r>/b }",
        "count(delete node <r><a/></r>/a)",
        "insert node <b/> into <a/>",
        "replace value of node <a/> with 'x'",
        "rename node <a/> as 'b'",
    ] {
        assert_eq!(q(query), MADE, "{query}");
    }
}

#[test]
fn updating_expressions_stand_nowhere_else() {
    for query in [
        "for $x in delete node <r><a/></r>/a return 1",
        "let $x := delete node <r><a/></r>/a return 1",
        "for $x in (1, 2) where delete node <r><a/></r>/a return 1",
        "if (delete node <r><a/></r>/a) then 1 else 2",
        "switch (delete node <r><a/></r>/a) case 1 return 1 default return 2",
        "switch (1) case delete node <r><a/></r>/a return 1 default return 2",
        "typeswitch (delete node <r><a/></r>/a) case xs:integer return 1 default return 2",
        "(delete node <r><a/></r>/a) + 1",
        "(delete node <r><a/></r>/a) instance of empty-sequence()",
        "<a/>/(delete node .)",
        "<a/> ! (delete node .)",
        "some $x in (1, 2) satisfies delete node <r><a/></r>/a",
        "(delete node <r><a/></r>/a) => count()",
        "declare variable $v := delete node <r><a/></r>/a; 1",
        "declare context item := delete node <r><a/></r>/a; 1",
        "declare function local:f() { delete node <r><a/></r>/a }; 1",
        "function () { delete node <r><a/></r>/a }",
    ] {
        assert_eq!(q(query), "XUST0001", "{query}");
    }
}

#[test]
fn modify_keeps_its_updates() {
    // copy ... modify and transform with are simple: they may stand where an updating expression may not.
    assert_eq!(q("let $x := copy $c := <a><b/></a> modify delete node $c/b return $c return count($x/b)"), "integer 0");
    assert_eq!(q("let $x := <a><b/></a> transform with { delete node b } return count($x/b)"), "integer 0");
    // The copies are bound in modify and return only.
    assert_eq!(q("copy $c := <a/> modify () return $c, $c"), "XPST0008");
}

#[test]
fn updating_and_simple_functions() {
    assert_eq!(q("declare %updating function local:f() { delete node <r><a/></r>/a }; local:f()"), MADE);
    assert_eq!(q("declare updating function local:f() { delete node <r><a/></r>/a }; local:f()"), MADE);
    assert_eq!(q("declare %updating function local:f() { 1 }; local:f()"), "integer 1");
    assert_eq!(q("declare %simple function local:f() { 1 }; local:f()"), "integer 1");
    assert_eq!(q("declare %updating %simple function local:f() { 1 }; 1"), "XUST0033");
    assert_eq!(q("declare %updating %updating function local:f() { 1 }; 1"), "XUST0033");
    assert_eq!(q("declare %updating variable $v := 1; 1"), "XUST0032");
    assert_eq!(q("declare %simple variable $v := 1; 1"), "XUST0032");
    // A call of an updating function is an updating expression.
    assert_eq!(q("declare %updating function local:f() { () }; let $x := local:f() return 1"), "XUST0001");
    assert_eq!(q("declare %updating function local:f($x) { () }; 1 => local:f()"), "()");
    assert_eq!(q("declare %updating function local:f($x) { () }; (1 => local:f()) + 1"), "XUST0001");
    // An inline function says which it is.
    assert_eq!(q("%updating function () { delete node <r><a/></r>/a } ! 1"), "integer 1");
    assert_eq!(q("%updating %simple function () { 1 }"), "XUST0033");
    assert_eq!(q("() instance of %updating function(*)"), "boolean false");
    assert_eq!(q("() instance of %updating %simple function(*)"), "XUST0034");
}

#[test]
fn only_invoke_updating_calls_an_updating_function_item() {
    let f = "declare %updating function local:f($x) { $x }; ";
    assert_eq!(q(&format!("{f}local:f#1(1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}let $g := local:f#1 return $g(1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}for-each(1, local:f#1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}local:f(?)(1)")), "XUDY0038");
    assert_eq!(q(&format!("{f}invoke updating local:f#1(1)")), "integer 1");
    assert_eq!(q(&format!("{f}invoke updating local:f(?)(1)")), "integer 1");
    assert_eq!(q("invoke updating %updating function ($x) { $x } (2)"), "integer 2");
    assert_eq!(q("let $g := %updating function ($x) { $x } return $g(2)"), "XUDY0038");
    // invoke updating calls a simple function too, and is an updating expression.
    assert_eq!(q("invoke updating abs#1(-3)"), "integer 3");
    assert_eq!(q("let $x := invoke updating abs#1(-3) return $x"), "XUST0001");
}

#[test]
fn update_expressions_add_primitives_in_order() {
    let r = "let $r := <r><a x='1'/>t<!--c--><?p v?></r> return ";
    assert_eq!(pending("insert node <b/> into <a/>"), "insert Into element a [element b]");
    assert_eq!(pending("insert node <b/> as first into <a/>"), "insert First element a [element b]");
    assert_eq!(pending("insert node <b/> as last into <a/>"), "insert Last element a [element b]");
    assert_eq!(
        pending(&format!("{r}(insert nodes (attribute y {{2}}, <b/>, 'x', 1) before $r/a, insert node <c/> after $r/a)")),
        "insert Attributes element r [attribute y=\"2\"]; insert Before element a [element b, \"x 1\"]; insert After element a [element c]"
    );
    // A document node puts in its children; an empty string puts in nothing.
    assert_eq!(pending("insert node (document { <b/>, 'x' }, '') into <a/>"), "insert Into element a [element b, text \"x\"]");
    assert_eq!(pending("declare copy-namespaces no-preserve, no-inherit; insert node <b/> into <a/>"), "insert Into element a [element b] no-preserve no-inherit");
    assert_eq!(pending(&format!("{r}delete nodes $r/node()")), "delete element a; delete text \"t\"; delete comment \"c\"; delete processing-instruction p");
    assert_eq!(pending(&format!("{r}replace node $r/a with <b/>")), "replace element a [element b]");
    assert_eq!(pending(&format!("{r}replace node $r/a/@x with attribute y {{2}}")), "replace attribute x=\"1\" [attribute y=\"2\"]");
    assert_eq!(pending(&format!("{r}replace value of node $r/a/@x with ('v', 2)")), "replace value attribute x=\"1\" \"v 2\"");
    assert_eq!(pending(&format!("{r}replace value of node $r/a with 'v'")), "replace content element a \"v\"");
    assert_eq!(pending(&format!("{r}rename node $r/a as QName('http://e', 'p:q')")), "rename element a {http://e}p:q");
    assert_eq!(pending(&format!("{r}rename node $r/processing-instruction() as 'q'")), "rename processing-instruction p {}:q");
    assert_eq!(pending("put(<a/>, 'http://e/x')"), "put element a \"http://e/x\" 0");
    assert_eq!(pending("put(<a/>, 'http://e/x', map {})"), "put element a \"http://e/x\" 1");
}

#[test]
fn nothing_to_update_is_no_update() {
    // A node with no parent is not deleted (section 5.2); a query whose list ends empty is a plain query.
    assert_eq!(pending("delete node <a/>"), "()");
    assert_eq!(pending("(delete nodes (<a/>, <b/>), 1)"), "integer 1");
    assert_eq!(pending("delete nodes ()"), "()");
}

#[test]
fn update_expressions_check_their_operands() {
    let r = "let $r := <r><a x='1'/>t<!--c--><?p v?></r> return ";
    let cases = [
        ("insert node (<b/>, attribute y {1}) into <a/>", "XUTY0004"),
        ("insert node <b/> into (<a/>, <c/>)", "XUTY0005"),
        ("insert node <b/> into text { 't' }", "XUTY0005"),
        ("insert node <b/> into ()", "XUDY0027"),
        ("insert node <b/> before document { <a/> }", "XUTY0006"),
        ("insert node <b/> before <a/>", "XUDY0029"),
        ("insert node attribute y {1} into document { <a/> }", "XUTY0022"),
        ("insert node attribute y {1} before document { <a/> }/a", "XUDY0030"),
        ("insert node attribute {QName('http://e', 'p:y')} {1} into <a xmlns:p='http://f'/>", "XUDY0023"),
        ("insert node (attribute {QName('http://e', 'p:y')} {1}, attribute {QName('http://f', 'p:z')} {1}) into <a/>", "XUDY0024"),
        ("insert node abs#1 into <a/>", "XQTY0105"),
        ("delete node 1", "XUTY0007"),
        ("replace node (<a/>, <b/>) with <c/>", "XUTY0008"),
        ("replace node () with <c/>", "XUDY0027"),
        ("replace node <a/> with <c/>", "XUDY0009"),
        (&format!("{r}replace node $r/a with attribute y {{1}}"), "XUTY0010"),
        (&format!("{r}replace node $r/a/@x with <b/>"), "XUTY0011"),
        ("replace value of node document { <a/> } with 'v'", "XUTY0008"),
        ("replace value of node comment { 'c' } with 'a--b'", "XQDY0072"),
        ("replace value of node processing-instruction p { 'v' } with 'a?>b'", "XQDY0026"),
        ("rename node text { 't' } as 'b'", "XUTY0012"),
        ("rename node <a/> as ()", "XPTY0004"),
        ("rename node <a xmlns:p='http://f'/> as QName('http://e', 'p:q')", "XUDY0023"),
        ("rename node <a/> as 'not a name'", "XQDY0074"),
        ("put(text { 't' }, 'x')", "FOUP0001"),
        ("put(<a/>, ':')", "FOUP0002"),
    ];
    for (query, code) in cases {
        assert_eq!(pending(query), code, "{query}");
    }
    // fn:put is an updating function, so XQuery only.
    assert_eq!(run_with("put((), 'x')", &EvalSetup::default()), "XPST0017");
}

#[test]
fn updates_the_list_cannot_hold_together_are_errors() {
    let r = "let $r := <r><a x='1' y='2'/>t</r> return ";
    let cases = [
        (format!("{r}(rename node $r/a as 'b', rename node $r/a as 'c')"), "XUDY0015"),
        (format!("{r}(replace node $r/a with <b/>, replace node $r/a with <c/>)"), "XUDY0016"),
        (format!("{r}(replace value of node $r/a with 'v', replace value of node $r/a with 'w')"), "XUDY0017"),
        ("(put(<a/>, 'http://e/x'), put(<b/>, 'http://e/x'))".to_owned(), "XUDY0031"),
        (format!("{r}(rename node $r/a/@x as QName('http://e', 'p:x'), rename node $r/a/@y as QName('http://f', 'p:y'))"), "XUDY0024"),
    ];
    for (query, code) in cases {
        assert_eq!(pending(&query), code, "{query}");
    }
    // A delete and a replace of the same node hold together.
    assert_eq!(pending(&format!("{r}(delete node $r/a, replace node $r/a with <b/>)")), "delete element a; replace element a [element b]");
}

#[test]
fn try_keeps_the_updates_only_of_a_body_that_succeeds() {
    let r = "let $r := <r><a/></r> return ";
    // The updates the body made before its error are dropped, and the catch clause's kept.
    assert_eq!(pending(&format!("{r}try {{ delete node $r/a, error() }} catch * {{ rename node $r/a as 'b' }}")), "rename element a {}:b");
    // A body whose updates do not hold together raises the error try catches.
    assert_eq!(
        pending(&format!("{r}try {{ rename node $r/a as 'b', rename node $r/a as 'c' }} catch err:XUDY0015 {{ delete node $r/a }}")),
        "delete element a"
    );
    // The updates made before try stay.
    assert_eq!(pending(&format!("{r}(delete node $r/a, try {{ error() }} catch * {{ () }})")), "delete element a");
}

/// The XML copy ... modify gives (U5), or the code of the error it raises.
fn copied(copy: &str, modify: &str) -> String {
    let out = q(&format!("serialize(copy $c := {copy} modify ({modify}) return $c)"));
    out.strip_prefix("string \"").and_then(|s| s.strip_suffix('"')).map_or(out.clone(), str::to_owned)
}

#[test]
fn copy_modify_applies_each_kind_of_update() {
    let r = "<r><a x='1'/>t<!--c--><?p v?></r>";
    let cases = [
        ("insert node <b/> into $c/a", "<r><a x=\"1\"><b/></a>t<!--c--><?p v?></r>"),
        ("insert node <b/> as first into $c", "<r><b/><a x=\"1\"/>t<!--c--><?p v?></r>"),
        ("insert node <b/> as last into $c", "<r><a x=\"1\"/>t<!--c--><?p v?><b/></r>"),
        ("insert node <b/> before $c/a, insert node 'u' after $c/a", "<r><b/><a x=\"1\"/>ut<!--c--><?p v?></r>"),
        ("insert node attribute y {2} into $c/a", "<r><a x=\"1\" y=\"2\"/>t<!--c--><?p v?></r>"),
        ("delete node $c/a, delete node $c/comment()", "<r>t<?p v?></r>"),
        ("delete node $c/a/@x", "<r><a/>t<!--c--><?p v?></r>"),
        ("replace node $c/a with (<b/>, <d/>)", "<r><b/><d/>t<!--c--><?p v?></r>"),
        ("replace node $c/a/@x with attribute z {3}", "<r><a z=\"3\"/>t<!--c--><?p v?></r>"),
        ("replace value of node $c/a/@x with 'v'", "<r><a x=\"v\"/>t<!--c--><?p v?></r>"),
        ("replace value of node $c/text() with 'u'", "<r><a x=\"1\"/>u<!--c--><?p v?></r>"),
        ("replace value of node $c/comment() with 'd'", "<r><a x=\"1\"/>t<!--d--><?p v?></r>"),
        ("replace value of node $c/processing-instruction() with 'w'", "<r><a x=\"1\"/>t<!--c--><?p w?></r>"),
        ("replace value of node $c with 'e'", "<r>e</r>"),
        ("rename node $c/a as 'b', rename node $c/a/@x as 'y'", "<r><b y=\"1\"/>t<!--c--><?p v?></r>"),
        ("rename node $c/processing-instruction() as 'q'", "<r><a x=\"1\"/>t<!--c--><?q v?></r>"),
        ("rename node $c as QName('http://e', 'p:s')", "<p:s xmlns:p=\"http://e\"><a x=\"1\"/>t<!--c--><?p v?></p:s>"),
        ("()", "<r><a x=\"1\"/>t<!--c--><?p v?></r>"),
    ];
    for (modify, xml) in cases {
        assert_eq!(copied(r, modify), xml, "{modify}");
    }
}

#[test]
fn the_steps_come_in_their_order() {
    // Into after the children, before as last; a deleted or replaced node takes what is made inside it away.
    assert_eq!(copied("<r><a/></r>", "insert node <l/> as last into $c, insert node <i/> into $c, insert node <f/> as first into $c"), "<r><f/><a/><i/><l/></r>");
    assert_eq!(copied("<r><a/></r>", "insert node <b/> into $c/a, delete node $c/a"), "<r/>");
    assert_eq!(copied("<r><a/></r>", "rename node $c/a as 'z', replace node $c/a with <b/>"), "<r><b/></r>");
    // replace element content takes the place of every other change of the children; before and after stay.
    assert_eq!(copied("<r><a><b/></a></r>", "insert node <i/> into $c/a, replace value of node $c/a with 'v', insert node <x/> after $c/a"), "<r><a>v</a><x/></r>");
    // Text made adjacent is one text node; empty text is none.
    assert_eq!(q("count((copy $c := <r>a<b/>c</r> modify delete node $c/b return $c)/node())"), "integer 1");
    assert_eq!(copied("<r>a<b/></r>", "replace value of node $c/text() with ''"), "<r><b/></r>");
}

#[test]
fn copy_modify_checks_what_it_is_given() {
    assert_eq!(copied("(<a/>, <b/>)", "()"), "XUTY0013");
    assert_eq!(copied("1", "()"), "XUTY0013");
    assert_eq!(q("let $n := <a><b/></a> return copy $c := $n modify delete node $n/b return $c"), "XUDY0014");
    assert_eq!(q("copy $c := <a/> modify put($c, 'http://e/x') return $c"), "XUDY0037");
    assert_eq!(copied("<r><a/></r>", "rename node $c/a as 'b', rename node $c/a as 'c'"), "XUDY0015");
    assert_eq!(copied("<r a='1'/>", "insert node attribute a {2} into $c"), "XUDY0021");
    assert_eq!(copied("<r a='1' b='2'/>", "rename node $c/@a as 'b'"), "XUDY0021");
    // The root cannot go: delete adds nothing, replace and insert beside it have no parent.
    assert_eq!(copied("<r/>", "delete node $c"), "<r/>");
    assert_eq!(copied("<r/>", "replace node $c with <s/>"), "XUDY0009");
}

#[test]
fn copies_are_new_and_the_original_stays() {
    assert_eq!(q("let $n := <a><b/></a> return (copy $c := $n modify delete node $c/b return ($c is $n, count($n/b), count($c/b)))"), "boolean false, integer 1, integer 0");
    // Two copies at once, and a copy of a document node.
    assert_eq!(q("serialize(copy $x := <a/>, $y := <b/> modify (rename node $x as 'c', insert node $x into $y) return ($x, $y))"), "string \"<c/><b><a/></b>\"");
    assert_eq!(q("serialize(copy $d := document { <a/> } modify insert node <b/> into $d/a return $d)"), "string \"<a><b/></a>\"");
    // A parentless attribute is renamed and given a new value.
    assert_eq!(q("copy $a := attribute x {1} modify (rename node $a as 'y', replace value of node $a with 2) return ($a, name($a))"), "attribute y=\"2\", string \"y\"");
    // The return clause may update what is outside.
    assert_eq!(pending("let $r := <r><a/></r> return copy $c := <x/> modify () return delete node $r/a"), "delete element a");
}

#[test]
fn nested_copies_apply_their_own_updates() {
    let query = "copy $o := <o><i/></o> modify (insert node (copy $n := <n/> modify insert node <m/> into $n return $n) into $o/i) return $o";
    assert_eq!(q(&format!("serialize({query})")), "string \"<o><i><n><m/></n></i></o>\"");
}

#[test]
fn transform_with_is_a_copy_of_one_node_modified() {
    assert_eq!(q("serialize(<r><a/></r> transform with { delete node a })"), "string \"<r/>\"");
    assert_eq!(q("serialize(<r x='1'/> transform with { replace value of node @x with 2 })"), "string \"<r x=\"2\"/>\"");
    assert_eq!(q("serialize(<r/> transform with {})"), "string \"<r/>\"");
    assert_eq!(q("(<a/>, <b/>) transform with { () }"), "XUTY0013");
    assert_eq!(q("let $n := <r><a/></r> return $n transform with { delete node $n/a }"), "XUDY0014");
}

#[test]
fn hostile_updates_end() {
    // A node inserted into itself is a copy of it, made before the update.
    assert_eq!(copied("<r><a/></r>", "insert node $c/a into $c/a"), "<r><a><a/></a></r>");
    // Names that cannot be.
    assert!(copied("<r a='1'/>", "rename node $c/@a as 'xmlns'").starts_with("XQDY0044"));
    assert!(copied("<r/>", "rename node $c as '1x'").starts_with("XQDY0074"));
    // A change deep down: the tree is built again without a deep stack.
    let deep = "parse-xml(string-join(((1 to 200000) ! '<a>', (1 to 200000) ! '</a>')))";
    assert_eq!(q(&format!("copy $c := {deep} modify delete node ($c//a)[last()] return count($c//a)")), "integer 199999");
}
