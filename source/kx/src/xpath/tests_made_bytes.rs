//! KXLM0003: the bytes an evaluation makes - its sequences, maps, arrays and strings - counted against
//! Limits::max_bytes, functions that multiply their input counted before they make it.

use super::compiler::{compile_xpath, evaluate};
use super::context::{DynamicContext, Limits, StaticContext};
use super::describe::describe_sequence;
use super::test_helpers::{EvalSetup, run, run_with};

/// The value of expression, or its error's code, under a limit of max_bytes (0: none).
fn made(expression: &str, max_bytes: u64) -> String {
    run_with(expression, &EvalSetup { limits: Limits { max_bytes, ..Limits::default() }, ..EvalSetup::default() })
}

const MIB: u64 = 1 << 20;

#[test]
fn the_default_counts_nothing() {
    assert_eq!(Limits::default().max_bytes, 0);
    assert_eq!(run("string-length(string-join((1 to 100000) ! 'abcdefghij'))"), "integer 1000000");
}

#[test]
fn doubling_stops() {
    assert_eq!(made("string-length(fold-left(1 to 64, 'x', function($a, $i) { concat($a, $a) }))", MIB), "KXLM0003");
    assert_eq!(made("string-length(fold-left(1 to 64, 'x', function($a, $i) { $a || $a }))", MIB), "KXLM0003");
    assert_eq!(made("string-length(fold-left(1 to 10, 'x', function($a, $i) { concat($a, $a) }))", MIB), "integer 1024");
}

#[test]
fn multipliers_are_counted_before_they_are_made() {
    // Each would make about a terabyte: counted after making, the allocation would end the process.
    let sep = "string-join((1 to 1000000) ! 'x')";
    assert_eq!(made(&format!("string-length(string-join((1 to 1000000) ! 'a', {sep}))"), 1 << 30), "KXLM0003");
    assert_eq!(made(&format!("string-length(replace(string-join((1 to 1000000) ! 'a'), 'a', {sep}))"), 1 << 30), "KXLM0003");
}

#[test]
fn sequences_maps_and_arrays_are_counted() {
    assert_eq!(made("count((1 to 2000000) ! 'abcdefghijklmnopqrstuvwxyz')", 64 * MIB), "KXLM0003");
    assert_eq!(made("count((1 to 2000000) ! 'abcdefghijklmnopqrstuvwxyz')", 0), "integer 2000000");
    assert_eq!(made("array:size(fold-left(1 to 20000, [], function($a, $i) { array:append($a, $i) }))", 64 * MIB), "KXLM0003");
    assert_eq!(made("map:size(fold-left(1 to 20000, map{}, function($m, $i) { map:put($m, $i, $i) }))", 64 * MIB), "KXLM0003");
    assert_eq!(made("array:size(fold-left(1 to 1000, [], function($a, $i) { array:append($a, $i) }))", 64 * MIB), "integer 1000");
}

#[test]
fn each_evaluation_counts_from_zero() {
    // About 40 MB each: two together would pass a 64 MiB limit, each alone does not.
    let compiled = compile_xpath("count((1 to 500000) ! 'abcdefghijklmnopqrstuvwxyz0123456789')", &StaticContext::default()).expect("it compiles");
    let mut dc = DynamicContext::default();
    dc.limits.max_bytes = 64 * MIB;
    for _ in 0..2 {
        let value = evaluate(&compiled, &mut dc).map(|v| describe_sequence(&v)).unwrap_or_else(|e| e.code);
        assert_eq!(value, "integer 500000");
    }
    assert!(dc.bytes_made() > 0 && dc.bytes_made() < 64 * MIB, "{}", dc.bytes_made());
}
