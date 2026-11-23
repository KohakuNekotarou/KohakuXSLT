//! The functions on regular expressions (M2b Tasks 3-5): fn:matches (F&O 3.1 section 5.6.3) with the flags (5.6.2),
//! and the limits on a search's work. The examples are the specification's and the W3C test suite's.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::context::Limits;
use super::test_helpers::{EvalSetup, run, run_on, run_with};

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

const POEM: &str = "<poem author=\"Wilhelm Busch\">\nKaum hat dies der Hahn gesehen,\nF\u{e4}ngt er auch schon an zu kr\u{e4}hen:\nKikeriki! Kikikerikih!!\nTak, tak, tak! - da kommen sie.\n</poem>";

#[test]
fn regex_matches_examples() {
    check(&[
        (r#"fn:matches("abracadabra", "bra")"#, "boolean true"),
        (r#"fn:matches("abracadabra", "^a.*a$")"#, "boolean true"),
        (r#"fn:matches("abracadabra", "^bra")"#, "boolean false"),
        (r#"fn:matches("helloworld", "hello world", "x")"#, "boolean true"),
        (r#"fn:matches("helloworld", "hello[ ]world", "x")"#, "boolean false"),
        (r#"fn:matches("hello world", "hello\ sworld", "x")"#, "boolean true"),
        (r#"fn:matches("hello world", "hello world", "x")"#, "boolean false"),
        (r#"fn:matches("abcd", ".*", "q")"#, "boolean false"),
        (r#"fn:matches("Mr. B. Obama", "B. OBAMA", "iq")"#, "boolean true"),
        (r##"fn:matches("#abc#1", "^(#)abc\11$")"##, "boolean true"),
        ("fn:matches('aaa', 'a{99999999999999999999999999}')", "boolean false"),
        (r#"fn:matches(" ", "[\t]")"#, "boolean false"),
        ("fn:matches('-abba-', '[-ab]+')", "boolean true"),
        (r#"fn:matches("a", "a[^b]"), fn:matches("a ", "a[^b]")"#, "boolean false, boolean true"),
        (r#"matches((), "")"#, "boolean true"),
        (r#"matches("a", "(")"#, "FORX0002"),
        (r#"matches("a", "a", "w")"#, "FORX0001"),
        (r#"matches("input", ())"#, "XPTY0004"),
        (r#"matches("input", "pattern", ())"#, "XPTY0004"),
        (r#"matches("hello world", "\p{ IsBasicLatin}+", "x")"#, "boolean true"),
        (r#"matches("hello world", "\p{ IsBasicLatin}+")"#, "FORX0002"),
    ]);
    let poem = |expression: &str| run_on(POEM, expression);
    assert_eq!(poem("fn:matches(poem, 'Kaum.*kr\u{e4}hen')"), "boolean false");
    assert_eq!(poem("fn:matches(poem, 'Kaum.*kr\u{e4}hen', 's')"), "boolean true");
    assert_eq!(poem("fn:matches(poem, '^Kaum.*gesehen,$', 'm')"), "boolean true");
    assert_eq!(poem("fn:matches(poem, '^Kaum.*gesehen,$')"), "boolean false");
    assert_eq!(poem("fn:matches(poem, 'kiki', 'i')"), "boolean true");
}

#[test]
fn regex_matches_case_insensitive() {
    check(&[
        ("matches('abc', 'ABC', 'i')", "boolean true"),
        ("matches('abZ', '[A-Z]*', 'i')", "boolean true"),
        ("matches('abZ', '^[a-z]*$', 'i')", "boolean true"),
        ("matches(codepoints-to-string(8490), '[A-Z]', 'i')", "boolean true"),
        ("matches(codepoints-to-string(8490), '[a-z]', 'i')", "boolean true"),
        ("matches(codepoints-to-string(8490), 'K', 'i')", "boolean true"),
        ("matches(codepoints-to-string(8490), 'k', 'i')", "boolean true"),
        ("matches('x', '[A-Z-[OI]]', 'i')", "boolean true"),
        ("matches('X', '[A-Z-[OI]]', 'i')", "boolean true"),
        ("matches('O', '[A-Z-[OI]]', 'i')", "boolean false"),
        ("matches('i', '[A-Z-[OI]]', 'i')", "boolean false"),
        ("matches('Q', '[^Q]', 'i')", "boolean false"),
        ("matches('q', '[^Q]', 'i')", "boolean false"),
        ("matches('m', '\\p{Lu}', 'i')", "boolean false"),
        ("matches('m', '\\P{Lu}', 'i')", "boolean true"),
        ("every $w in ('Mum', 'mom', 'Dad', 'DUD') satisfies matches($w, '^([md])[aeiou]\\1$', 'i')", "boolean true"),
        ("matches('aA', '(a)\\1', 'i')", "boolean true"),
        ("matches('aA', '(a)\\1')", "boolean false"),
    ]);
}

#[test]
fn regex_runaway_stops() {
    let runaway = "matches(string-join((1 to 40) ! 'a'), '(a|aa)*c')";
    let started = Instant::now();
    let timed = EvalSetup { limits: Limits { time_limit_ms: 200, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with(runaway, &timed), "KXLM0002");
    assert!(started.elapsed() < Duration::from_secs(5));
    let flag = Arc::new(AtomicBool::new(false));
    let setter = {
        let flag = flag.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            flag.store(true, Ordering::Relaxed);
        })
    };
    let cancelled = EvalSetup { limits: Limits { cancel: Some(flag), ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with(runaway, &cancelled), "KXLM0002");
    setter.join().unwrap();
    let states = EvalSetup { limits: Limits { max_regex_states: 1_000, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("matches(string-join((1 to 10000) ! 'ab'), '^(ab)*$')", &states), "KXLM0005");
    assert_eq!(run("matches(string-join((1 to 10000) ! 'ab'), '^(ab)*$')"), "boolean true");
}
