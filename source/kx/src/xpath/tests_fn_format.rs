//! The formatting functions called from XPath (M2c): their arguments' conversion, empty values, the default
//! language and the static context. What they write is tested in format/ against the module itself.

use super::test_helpers::run;

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

#[test]
fn format_integer_calls() {
    check(&[
        ("format-integer((), 'Ww')", "string \"\""),
        ("format-integer(a, 'w')", "XPDY0002"),
        ("format-integer(1, 'b;o') instance of xs:string", "boolean true"),
        ("format-integer(17, \"Ww\") eq format-integer(17, \"Ww\", default-language())", "boolean true"),
        ("exists(format-integer#2)", "boolean true"),
        ("format-integer(123, '0000')", "string \"0123\""),
        ("format-integer('1', '0')", "XPTY0004"),
        ("format-integer(1, '0,')", "FODF1310"),
        ("format-integer(11, 'Ww', '@*!+%')", "string \"Eleven\""),
        ("format-integer(21, '1;o', 'en')", "string \"21st\""),
    ]);
}
