//! The evaluator's tests of maps and arrays: their constructors, the lookup operator, atomization and comparison,
//! and the map and array tests of sequence types (XPath 3.1 sections 3.11, 2.5.5.8 and 2.5.5.9; M1d Task 2).

use super::test_helpers::run;

#[test]
fn maps_constructors() {
    assert_eq!(run("map { \"first\" : \"Jenna\", \"last\" : \"Scott\" }?first"), "string \"Jenna\"");
    assert_eq!(run("map {}"), "map {}");
    assert_eq!(run("map { 1: (), 2: (3, 4) }"), "map {integer 1: (), integer 2: (integer 3, integer 4)}");
    assert_eq!(run("[ (), (27, 17, 0) ]"), "[(), (integer 27, integer 17, integer 0)]");
    assert_eq!(run("array { (), (27, 17, 0) }"), "[integer 27, integer 17, integer 0]");
    assert_eq!(run("array {}"), "[]");
    assert_eq!(run("[]"), "[]");
    assert_eq!(run("[[1], [2, [3]]]"), "[[integer 1], [integer 2, [integer 3]]]");
    assert_eq!(run("count([1, 2, 3])"), "integer 1");
    assert_eq!(run("count(map { 1: 2 })"), "integer 1");
    assert_eq!(run("map { 'b': 1, 'a': 2 }"), "map {string \"b\": integer 1, string \"a\": integer 2}");
}

#[test]
fn maps_constructor_keys() {
    assert_eq!(run("map { 1: 'a', 1.0: 'b' }"), "XQDY0137");
    assert_eq!(run("map { 'a': 1, xs:untypedAtomic('a'): 2 }"), "XQDY0137");
    assert_eq!(run("map { xs:double('NaN'): 1, xs:float('NaN'): 2 }"), "XQDY0137");
    assert_eq!(run("count(map { 0.1: 1, 0.1e0: 2 }?*)"), "integer 2");
    assert_eq!(run("map { (1, 2): 3 }"), "XPTY0004");
    assert_eq!(run("map { (): 1 }"), "XPTY0004");
    assert_eq!(run("map { [1]: 2 }?1"), "integer 2");
    assert_eq!(run("map { map {}: 1 }"), "FOTY0013");
}

#[test]
fn maps_lookups() {
    assert_eq!(run("[4, 5, 6]?2"), "integer 5");
    assert_eq!(run("(map {\"first\": \"Tom\"}, map {\"first\": \"Dick\"}, map {\"first\": \"Harry\"})?first"), "string \"Tom\", string \"Dick\", string \"Harry\"");
    assert_eq!(run("([1,2,3], [4,5,6])?2"), "integer 2, integer 5");
    assert_eq!(run("[\"a\",\"b\"]?3"), "FOAY0001");
    assert_eq!(run("[1, 2, 5, 7]?*"), "integer 1, integer 2, integer 5, integer 7");
    assert_eq!(run("[[1, 2, 3], [4, 5, 6]]?*"), "[integer 1, integer 2, integer 3], [integer 4, integer 5, integer 6]");
    assert_eq!(run("[1, 2, 3, 4, 5]?(2 to 4)"), "integer 2, integer 3, integer 4");
    assert_eq!(run("[1, 2, 3]?(3.5)"), "XPTY0004");
    assert_eq!(run("[1, 2]?a"), "XPTY0004");
    assert_eq!(run("[1, 2]?(xs:untypedAtomic('2'))"), "integer 2");
    assert_eq!(run("[1, 2]?('2')"), "XPTY0004");
    assert_eq!(run("([1,2,3], [1,2,5], [1,2])[?3 = 5]"), "FOAY0001");
    assert_eq!(run("([1,2,3], [1,2,5])[?3 = 5]"), "[integer 1, integer 2, integer 5]");
    assert_eq!(run("map { 'a': 1, 'b': 2 }?*"), "integer 1, integer 2");
    assert_eq!(run("map { 1: 'x' }?1"), "string \"x\"");
    assert_eq!(run("map { '1': 'x' }?1"), "()");
    assert_eq!(run("map { 'a': 1 }?b"), "()");
    assert_eq!(run("map { 'a': 1 }?('a', 'b')"), "integer 1");
    assert_eq!(run("(1, 2)?a"), "XPTY0004");
    assert_eq!(run("?a"), "XPDY0002");
    assert_eq!(run("1 ! ?a"), "XPTY0004");
    assert_eq!(run("[[1, 2], [3]]?1?2"), "integer 2");
    assert_eq!(run("map { 'a': [1, 2] }?a?2"), "integer 2");
    assert_eq!(run("[map { 'k': 7 }] ! ?1?k"), "integer 7");
}

#[test]
fn maps_atomization_and_comparison() {
    assert_eq!(run("[1] + 1"), "integer 2");
    assert_eq!(run("[1, 2] + 1"), "XPTY0004");
    assert_eq!(run("[] = 1"), "boolean false");
    assert_eq!(run("[1, 2] = 2"), "boolean true");
    assert_eq!(run("data([[1, 2], [3]])"), "integer 1, integer 2, integer 3");
    assert_eq!(run("map {} = 1"), "FOTY0013");
    assert_eq!(run("string([1])"), "FOTY0014");
    assert_eq!(run("boolean([1])"), "FORG0006");
    assert_eq!(run("if (map {}) then 1 else 2"), "FORG0006");
    assert_eq!(run("deep-equal(map { 1: 'a', 2: 'b' }, map { 2: 'b', 1: 'a' })"), "boolean true");
    assert_eq!(run("deep-equal([1, (2, 3)], [1, 2, 3])"), "boolean false");
    assert_eq!(run("deep-equal([1, (2, 3)], [1, (2, 3)])"), "boolean true");
    assert_eq!(run("distinct-values(([1, 2], [2, 3]))"), "integer 1, integer 2, integer 3");
}

#[test]
fn maps_types() {
    let m = "map{0:\"no\", 1:\"yes\"}";
    for (ty, expected) in [
        ("map(*)", true),
        ("map(xs:integer, xs:string)", true),
        ("map(xs:decimal, xs:anyAtomicType)", true),
        ("map(xs:int, xs:string)", false),
        ("map(xs:integer, xs:token)", false),
        ("map(xs:integer, xs:string+)", true),
        ("map(xs:numeric, item())", true),
        ("array(*)", false),
        ("function(*)", true),
    ] {
        assert_eq!(run(&format!("{m} instance of {ty}")), format!("boolean {expected}"), "{m} instance of {ty}");
    }
    assert_eq!(run("[ 1, 2 ] instance of array(*)"), "boolean true");
    assert_eq!(run("[] instance of array(xs:string)"), "boolean true");
    assert_eq!(run("[ \"foo\" ] instance of array(xs:string)"), "boolean true");
    assert_eq!(run("[ \"foo\" ] instance of array(xs:integer)"), "boolean false");
    assert_eq!(run("[(1,2),(3,4)] instance of array(xs:integer)"), "boolean false");
    assert_eq!(run("[(1,2),(3,4)] instance of array(xs:integer+)"), "boolean true");
    assert_eq!(run("[[1]] instance of array(array(xs:integer))"), "boolean true");
    assert_eq!(run("[1] instance of map(*)"), "boolean false");
    assert_eq!(run("map {} instance of array(*)"), "boolean false");
    assert_eq!(run("[1] instance of function(*)"), "boolean true");
    assert_eq!(run("(map {}, [1]) instance of item()+"), "boolean true");
    assert_eq!(run("1 instance of map(*)"), "boolean false");
    assert_eq!(run("map {} instance of map(xs:foo, item())"), "XPST0051");
}
