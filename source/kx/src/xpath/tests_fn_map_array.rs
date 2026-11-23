//! The map and array functions (F&O 3.1 sections 17.1 and 17.3; M1d Task 5); the examples are the
//! specification's.

use std::time::{Duration, Instant};

use super::context::Limits;
use super::test_helpers::{EvalSetup, run, run_with};
use crate::host::run_with_stack;

#[test]
fn map_functions() {
    assert_eq!(run("map:size(map{})"), "integer 0");
    assert_eq!(run("map:size(map{\"true\":1, \"false\":0})"), "integer 2");
    assert_eq!(run("map:keys(map{1:\"yes\", 2:\"no\"})"), "integer 1, integer 2");
    assert_eq!(run("map:contains(map{\"abc\":23, \"xyz\":()}, \"xyz\")"), "boolean true");
    assert_eq!(run("map:contains(map{}, \"xyz\")"), "boolean false");
    assert_eq!(run("map:get(map{0:\"Sonntag\", 1:\"Montag\"}, 1)"), "string \"Montag\"");
    assert_eq!(run("map:get(map{0:\"Sonntag\"}, 7)"), "()");
    assert_eq!(run("map:put(map{0:\"a\", 1:\"b\"}, 1, \"c\")"), "map {integer 0: string \"a\", integer 1: string \"c\"}");
    assert_eq!(run("map:put(map{1:\"b\"}, 1.0, \"c\")"), "map {decimal 1: string \"c\"}");
    assert_eq!(run("map:entry(\"M\", \"Monday\")"), "map {string \"M\": string \"Monday\"}");
    assert_eq!(run("map:remove(map{0:\"a\", 1:\"b\", 2:\"c\"}, (0, 6 to 7))"), "map {integer 1: string \"b\", integer 2: string \"c\"}");
    assert_eq!(run("map:remove(map{0:\"a\"}, ())"), "map {integer 0: string \"a\"}");
    assert_eq!(run("map:for-each(map{1:\"yes\", 2:\"no\"}, function($k, $v){$k})"), "integer 1, integer 2");
    assert_eq!(run("map:for-each(map{1:\"yes\"}, function($k) { $k })"), "XPTY0004");
    assert_eq!(run("map:merge((map{1:'a'}, map{1:'b', 2:'c'}))"), "map {integer 1: string \"a\", integer 2: string \"c\"}");
    assert_eq!(run("map:merge(())"), "map {}");
    assert_eq!(run("map:merge((map{1:'a'}, map{1:'b'}), map{'duplicates': 'use-last'})?1"), "string \"b\"");
    assert_eq!(run("map:merge((map{1:'a'}, map{1:'b'}), map{'duplicates': 'use-any'})?1"), "string \"a\"");
    assert_eq!(run("map:merge((map{1:'a'}, map{1:'b'}), map{'duplicates': 'combine'})?1"), "string \"a\", string \"b\"");
    assert_eq!(run("map:merge((map{1:'a'}, map{1:'b'}), map{'duplicates': 'reject'})"), "FOJS0003");
    assert_eq!(run("map:merge((map{1:'a'}, map{2:'b'}), map{'duplicates': 'reject'})"), "map {integer 1: string \"a\", integer 2: string \"b\"}");
    assert_eq!(run("map:merge((), map{'duplicates': 'nonsense'})"), "FOJS0005");
    assert_eq!(run("map:merge((), map{'duplicates': 1})"), "XPTY0004");
    assert_eq!(run("map:merge((map{1:'a'}, map{1:'b'}), map{'duplicates': xs:untypedAtomic('use-last'), 'other': 1})?1"), "string \"b\"");
    // The later map's key takes the place of the earlier one (the specification's map:put), the value as chosen.
    assert_eq!(run("map:merge((map{1:'a'}, map{1.0:'b'}))"), "map {decimal 1: string \"a\"}");
    assert_eq!(
        run("map:find([map{0:'no', 1:'yes'}, map{0:'non', 1:'oui'}, map{0:'nein', 1:('ja', 'doch')}], 1)"),
        "[string \"yes\", string \"oui\", (string \"ja\", string \"doch\")]"
    );
    assert_eq!(
        run("map:find(map{\"name\":\"car\", \"parts\": [map{\"name\":\"engine\", \"parts\":[]}]}, \"parts\")"),
        "[[map {string \"name\": string \"engine\", string \"parts\": []}], []]"
    );
    assert_eq!(run("map:find((1, 'a'), 1)"), "[]");
}

#[test]
fn array_functions() {
    assert_eq!(run("array:size([\"a\", [\"b\", \"c\"]])"), "integer 2");
    assert_eq!(run("array:size([[ ]])"), "integer 1");
    assert_eq!(run("[\"a\", \"b\", \"c\"] => array:get(2)"), "string \"b\"");
    assert_eq!(run("array:get([1], 0)"), "FOAY0001");
    assert_eq!(run("array:put([\"a\", \"b\", \"c\"], 2, (\"d\", \"e\"))"), "[string \"a\", (string \"d\", string \"e\"), string \"c\"]");
    assert_eq!(run("array:put([], 1, 'a')"), "FOAY0001");
    assert_eq!(run("array:append([\"a\", \"b\", \"c\"], [\"d\", \"e\"])"), "[string \"a\", string \"b\", string \"c\", [string \"d\", string \"e\"]]");
    assert_eq!(run("array:subarray([\"a\", \"b\", \"c\", \"d\"], 2)"), "[string \"b\", string \"c\", string \"d\"]");
    assert_eq!(run("array:subarray([\"a\", \"b\", \"c\", \"d\"], 5)"), "[]");
    assert_eq!(run("array:subarray([\"a\", \"b\", \"c\", \"d\"], 2, 0)"), "[]");
    assert_eq!(run("array:subarray([\"a\", \"b\", \"c\", \"d\"], 2, 2)"), "[string \"b\", string \"c\"]");
    assert_eq!(run("array:subarray([\"a\", \"b\"], 2, -1)"), "FOAY0002");
    assert_eq!(run("array:subarray([\"a\", \"b\"], 2, 2)"), "FOAY0001");
    assert_eq!(run("array:subarray([\"a\", \"b\"], 0)"), "FOAY0001");
    assert_eq!(run("array:subarray([\"a\", \"b\"], 4)"), "FOAY0001");
    assert_eq!(run("array:remove([\"a\", \"b\", \"c\", \"d\"], (1, 1, 3))"), "[string \"b\", string \"d\"]");
    assert_eq!(run("array:remove([], 1)"), "FOAY0001");
    assert_eq!(run("array:remove([], ())"), "[]");
    assert_eq!(run("array:insert-before([\"a\", \"b\"], 3, \"z\")"), "[string \"a\", string \"b\", string \"z\"]");
    assert_eq!(run("array:insert-before([\"a\", \"b\"], 1, (\"x\", \"y\"))"), "[(string \"x\", string \"y\"), string \"a\", string \"b\"]");
    assert_eq!(run("array:insert-before([\"a\"], 3, \"z\")"), "FOAY0001");
    assert_eq!(run("array:head([(\"a\", \"b\"), (\"c\", \"d\")])"), "string \"a\", string \"b\"");
    assert_eq!(run("array:tail([5])"), "[]");
    assert_eq!(run("array:head([])"), "FOAY0001");
    assert_eq!(run("array:tail([])"), "FOAY0001");
    assert_eq!(run("array:reverse([(\"a\", \"b\"), (\"c\", \"d\")])"), "[(string \"c\", string \"d\"), (string \"a\", string \"b\")]");
    assert_eq!(
        run("array:join(([\"a\", \"b\"], [\"c\", \"d\"], [[\"e\", \"f\"]]))"),
        "[string \"a\", string \"b\", string \"c\", string \"d\", [string \"e\", string \"f\"]]"
    );
    assert_eq!(run("array:join(())"), "[]");
    assert_eq!(
        run("array:for-each([\"A\", \"B\", 1, 2], function($z) {$z instance of xs:integer})"),
        "[boolean false, boolean false, boolean true, boolean true]"
    );
    assert_eq!(run("array:filter([\"A\", \"B\", 1, 2], function($x) {$x instance of xs:integer})"), "[integer 1, integer 2]");
    assert_eq!(run("array:filter([1], function($x) { 1 })"), "XPTY0004");
    assert_eq!(run("array:fold-left([true(), true(), false()], true(), function($x, $y){$x and $y})"), "boolean false");
    assert_eq!(run("array:fold-right([1, 2, 3], (), function($x, $y){($y, $x)})"), "integer 3, integer 2, integer 1");
    assert_eq!(
        run("array:for-each-pair([\"A\", \"B\", \"C\"], [1, 2, 3], function($x, $y) { array {$x, $y}})"),
        "[[string \"A\", integer 1], [string \"B\", integer 2], [string \"C\", integer 3]]"
    );
    assert_eq!(
        run("let $A := [\"A\", \"B\", \"C\", \"D\"] return array:for-each-pair($A, array:tail($A), concat#2)"),
        "[string \"AB\", string \"BC\", string \"CD\"]"
    );
    assert_eq!(run("array:sort([1, 4, 6, 5, 3])"), "[integer 1, integer 3, integer 4, integer 5, integer 6]");
    assert_eq!(run("array:sort([(3, 1), 2], (), function($m) { count($m) })"), "[integer 2, (integer 3, integer 1)]");
    assert_eq!(run("array:sort([[2, 1], [1]])"), "[[integer 1], [integer 2, integer 1]]");
    assert_eq!(run("array:sort([1, 'a'])"), "XPTY0004");
    assert_eq!(run("array:sort(['b', 'a'], 'http://example.com/c')"), "FOCH0002");
    assert_eq!(
        run("array:flatten(([1, 2, 5], [[10, 11], 12], [], 13))"),
        "integer 1, integer 2, integer 5, integer 10, integer 11, integer 12, integer 13"
    );
    assert_eq!(run("array:flatten((1, [(2, [3]), ()], 4))"), "integer 1, integer 2, integer 3, integer 4");
}

#[test]
fn map_array_built_up_incrementally() {
    let start = Instant::now();
    assert_eq!(run("map:size(fold-left(1 to 5000, map{}, function($m, $i) { map:put($m, $i, $i) }))"), "integer 5000");
    assert_eq!(run("array:size(fold-left(1 to 5000, [], function($a, $i) { array:append($a, $i) }))"), "integer 5000");
    // About 1.5 s on this machine, up to 2.4 s while it is busy with other work; copying each value at every step
    // took 13 s (the bound catches that, not the machine's load).
    if !cfg!(debug_assertions) {
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    }
    let length = EvalSetup { limits: Limits { max_sequence_length: 1000, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("fold-left(1 to 2000, [], function($a, $i) { array:append($a, $i) })", &length), "KXLM0001");
    assert_eq!(run_with("fold-left(1 to 2000, map{}, function($m, $i) { map:put($m, $i, $i) })", &length), "KXLM0001");
    assert_eq!(run_with("array:join(for $i in 1 to 2 return array { 1 to 600 })", &length), "KXLM0001");
    assert_eq!(run_with("count(array:flatten(array { 1 to 600 } ! [., .]))", &length), "KXLM0001");
}

#[test]
fn map_remove_many_keys_in_one_pass() {
    assert_eq!(run("map:remove(map{1:'a', 2:'b', 3:'c'}, (3, 1, 3, 9))"), "map {integer 2: string \"b\"}");
    assert_eq!(run("map:keys(map:remove(map{1:'a', 2:'b', 3:'c', 4:'d'}, 2))"), "integer 1, integer 3, integer 4");
    // Every key of 40,000 entries removed at once: one pass over the map, not one per key (one pass per key took 8 s;
    // the bound leaves room for a busy machine).
    let start = Instant::now();
    assert_eq!(run("map:size(map:remove(map:merge((1 to 40000) ! map:entry(., .)), 1 to 40000))"), "integer 0");
    if !cfg!(debug_assertions) {
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    }
}

#[test]
fn map_array_deep_nesting_on_half_a_megabyte() {
    let forms = [
        ("count(array:flatten(fold-left(1 to 100000, [], function($a, $i) { [$a, $i] })))", "integer 100000"),
        ("array:flatten(fold-left(1 to 100000, [], function($a, $i) { [$a, $i] }))[last()]", "integer 100000"),
        ("array:size(map:find(fold-left(1 to 100000, map{}, function($m, $i) { map { 'k': $i, 'm': $m } }), 'k'))", "integer 100000"),
        ("map:find(fold-left(1 to 100000, map{}, function($m, $i) { map { 'k': $i, 'm': $m } }), 'k')(1)", "integer 100000"),
        ("array:size(map:find(fold-left(1 to 100000, [], function($a, $i) { [$a] }), 'k'))", "integer 0"),
    ];
    for (form, expected) in forms {
        let result = run_with_stack(512 * 1024, || run(form));
        assert_eq!(result.as_deref(), Ok(expected), "{form}");
    }
}
