//! KXLM0003: the bytes an evaluation makes - its sequences, maps, arrays and strings - counted against
//! Limits::max_bytes, functions that multiply their input counted before they make it.

use super::compiler::{compile_xpath, evaluate};
use super::context::{DynamicContext, Limits, Meter, StaticContext};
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

#[test]
fn a_meter_counts_into_its_context() {
    let mut dc = DynamicContext::default();
    dc.limits.max_bytes = 16;
    let meter = dc.meter();
    assert!(meter.charge(10).is_ok());
    assert_eq!(dc.bytes_made(), 10);
    // Past the limit nothing is counted.
    assert_eq!(meter.charge(10).map_err(|e| e.code), Err("KXLM0003".to_owned()));
    assert_eq!(dc.bytes_made(), 10);
    assert!(dc.charge(6).is_ok());
    assert_eq!(meter.charge(1).map_err(|e| e.code), Err("KXLM0003".to_owned()));
    // Without a limit nothing is counted at all.
    let unlimited = DynamicContext::default();
    assert!(unlimited.meter().charge(u64::MAX).is_ok());
    assert_eq!(unlimited.bytes_made(), 0);
    assert!(Meter::none().charge(u64::MAX).is_ok());
}

#[test]
fn a_context_within_another_counts_into_it() {
    let mut outer = DynamicContext::default();
    outer.limits.max_bytes = 100;
    assert!(outer.charge(1).is_ok());
    let mut inner = DynamicContext::default();
    inner.within(&outer);
    assert!(inner.charge(5).is_ok());
    assert_eq!(outer.bytes_made(), 6);
    assert_eq!(inner.meter().charge(95).map_err(|e| e.code), Err("KXLM0003".to_owned()));
    assert!(outer.charge(94).is_ok());
}
