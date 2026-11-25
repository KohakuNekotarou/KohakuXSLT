//! The built-in list types xs:NMTOKENS, xs:IDREFS and xs:ENTITIES (F&O 3.1 sections 18.3 and 19.3.6): their
//! constructor functions and casts to them; and fn:load-xquery-module, which has no XQuery processor to load with
//! (section 16.3.1). The expectations are the specification's and qt3tests' (fn-function-lookup-523 to 528).

use std::time::{Duration, Instant};

use super::test_helpers::run;

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

#[test]
fn list_types() {
    check(&[
        ("'A B C D' cast as xs:NMTOKENS", "NMTOKEN \"A\", NMTOKEN \"B\", NMTOKEN \"C\", NMTOKEN \"D\""),
        ("xs:NMTOKENS('  a  b ')", "NMTOKEN \"a\", NMTOKEN \"b\""),
        ("xs:IDREFS('ID1 ID2 ID3')", "IDREF \"ID1\", IDREF \"ID2\", IDREF \"ID3\""),
        ("xs:ENTITIES(xs:untypedAtomic('e1 e2'))", "ENTITY \"e1\", ENTITY \"e2\""),
        ("xs:NMTOKENS(12)", "NMTOKEN \"12\""),
        ("xs:NMTOKENS(())", "()"),
        ("xs:NMTOKENS('')", "FORG0001"),
        ("xs:NMTOKENS('   ')", "FORG0001"),
        ("xs:IDREFS('1a')", "FORG0001"),
        ("'1 ; 2' cast as xs:NMTOKENS", "FORG0001"),
        ("1 cast as xs:NMTOKENS", "XPTY0004"),
        ("xs:anyURI('a b') cast as xs:NMTOKENS", "XPTY0004"),
        ("xs:token('a b') cast as xs:NMTOKENS", "NMTOKEN \"a\", NMTOKEN \"b\""),
        ("() cast as xs:NMTOKENS?", "()"),
        ("() cast as xs:NMTOKENS", "XPTY0004"),
        ("('a', 'b') cast as xs:NMTOKENS", "XPTY0004"),
        ("'a b c' castable as xs:ENTITIES", "boolean true"),
        ("'' castable as xs:ENTITIES", "boolean false"),
        ("'1 2 3' castable as xs:ENTITIES", "boolean false"),
        ("1 castable as xs:ENTITIES", "boolean false"),
        ("() castable as xs:ENTITIES?", "boolean true"),
        ("count(function-lookup(xs:QName('xs:IDREFS'), 1)('ID1 ID2 ID3'))", "integer 3"),
        ("function-lookup(xs:QName('xs:NMTOKENS'), 1)('NMTOKEN1 NMTOKEN2') ! string()", "string \"NMTOKEN1\", string \"NMTOKEN2\""),
        ("exists(xs:NMTOKENS#1)", "boolean true"),
        ("xs:NMTOKENS('a b') instance of xs:NMTOKEN+", "boolean true"),
        ("1 instance of xs:NMTOKENS", "XPST0051"),
    ]);
    let started = Instant::now();
    check(&[("string-join(xs:NMTOKENS(string-join((1 to 200000) ! 'n', ' ')), '') => string-length()", "integer 200000")]);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

#[test]
fn load_xquery_module() {
    check(&[
        ("load-xquery-module('')", "FOQM0006"),
        ("load-xquery-module('urn:x', map{})", "FOQM0006"),
        ("exists(load-xquery-module#1)", "boolean true"),
        ("function-lookup(xs:QName('fn:load-xquery-module'), 2)('urn:x', map{})", "FOQM0006"),
    ]);
}
