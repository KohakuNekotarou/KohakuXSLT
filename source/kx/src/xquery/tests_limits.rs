//! XQuery against what is built to break it: long FLWORs, long chains of global variables, elements with many
//! namespaces and attributes, and the limits that stop them.

use crate::xpath::Limits;
use crate::xpath::test_helpers::{EvalSetup, run_with};

fn q(query: &str) -> String {
    run_with(query, &EvalSetup { xquery: true, ..EvalSetup::default() })
}

fn q_limited(query: &str, limits: Limits) -> String {
    run_with(query, &EvalSetup { xquery: true, limits, ..EvalSetup::default() })
}

#[test]
fn a_flwor_too_long_is_a_syntax_error() {
    let lets = |n: usize| format!("{} return $v{}", (0..n).map(|i| format!("let $v{i} := {i}")).collect::<Vec<_>>().join(" "), n - 1);
    assert_eq!(q(&lets(100)), "integer 99");
    assert_eq!(q(&lets(1000)), "XPST0003");
    let bindings = format!("for {} return 1", (0..1000).map(|i| format!("$v{i} in 1")).collect::<Vec<_>>().join(", "));
    assert_eq!(q(&bindings), "XPST0003");
}

#[test]
fn a_chain_of_global_variables_stops_at_the_depth_limit() {
    let chain = |n: usize| {
        let declarations: String = (1..n).map(|i| format!("declare variable $v{i} := $v{} + 1; ", i - 1)).collect();
        format!("declare variable $v0 := 0; {declarations}$v{}", n - 1)
    };
    let limits = || Limits { max_call_depth: 50, ..Limits::default() };
    assert_eq!(q_limited(&chain(40), limits()), "integer 39");
    assert_eq!(q_limited(&chain(200), limits()), "KXLM0004");
}

#[test]
fn many_namespaces_and_attributes() {
    let namespaces: String = (0..2000).map(|i| format!(" xmlns:p{i}='urn:{i}'")).collect();
    let children = "<a/>".repeat(200);
    assert_eq!(q(&format!("count(<r{namespaces}>{children}</r>/a)")), "integer 200");
    assert_eq!(q(&format!("count(in-scope-prefixes(<r{namespaces}><a/></r>/a))")), "integer 2001");
    let attributes: String = (0..5000).map(|i| format!(" a{i}='{i}'")).collect();
    assert_eq!(q(&format!("count(<r{attributes}/>/@*)")), "integer 5000");
    let computed: String = (0..5000).map(|i| format!("attribute a{i} {{{i}}}")).collect::<Vec<_>>().join(", ");
    assert_eq!(q(&format!("count(element r {{ {computed} }}/@*)")), "integer 5000");
    assert_eq!(q(&format!("element r {{ {computed}, attribute a4999 {{0}} }}")), "XQDY0025");
    let spaces: String = (0..5000).map(|i| format!("namespace p{i} {{'urn:{i}'}}")).collect::<Vec<_>>().join(", ");
    assert_eq!(q(&format!("count(in-scope-prefixes(element r {{ {spaces} }}))")), "integer 5001");
    assert_eq!(q(&format!("element r {{ {spaces}, namespace p0 {{'urn:x'}} }}")), "XQDY0102");
    // Building them looks at the clock.
    let limits = Limits { time_limit_ms: 1, ..Limits::default() };
    let many = "<a/>".repeat(5000);
    assert_eq!(q_limited(&format!("count(<r{namespaces}>{many}</r>/a)"), limits), "KXLM0002");
}
