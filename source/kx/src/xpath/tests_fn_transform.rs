//! fn:transform's seat in XPath (F&O 3.1 section 16.3.2): a host runs the transformation, and without one the
//! function is disabled.

use super::test_helpers::run;

#[test]
fn transform_without_a_host_is_foxt0004() {
    assert_eq!(run("transform(map{'stylesheet-text': '<a/>'})"), "FOXT0004");
    assert_eq!(run("transform(map{})"), "FOXT0004");
}

#[test]
fn transform_is_a_function_of_one_map() {
    assert_eq!(run("function-arity(transform#1)"), "integer 1");
    assert_eq!(run("transform('x')"), "XPTY0004");
    assert_eq!(run("transform()"), "XPST0017");
}
