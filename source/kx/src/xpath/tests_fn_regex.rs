//! The functions on regular expressions (M2b Tasks 3-5): fn:matches (F&O 3.1 section 5.6.3) with the flags (5.6.2),
//! and the limits on a search's work. The examples are the specification's and the W3C test suite's.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::compiler::{compile_xpath, evaluate};
use super::context::{DynamicContext, Limits, StaticContext};
use super::test_helpers::{EvalSetup, run, run_on, run_with};
use crate::serialize::{SerializeOptions, serialize_node};
use crate::xdm::item::Item;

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
fn regex_replace() {
    check(&[
        (r#"replace("abracadabra", "bra", "*")"#, r#"string "a*cada*""#),
        (r#"replace("abracadabra", "a.*a", "*")"#, r#"string "*""#),
        (r#"replace("abracadabra", "a.*?a", "*")"#, r#"string "*c*bra""#),
        (r#"replace("abracadabra", "a", "")"#, r#"string "brcdbr""#),
        (r#"replace("abracadabra", "a(.)", "a$1$1")"#, r#"string "abbraccaddabbra""#),
        (r#"replace("abracadabra", ".*?", "$1")"#, "FORX0003"),
        (r#"replace("AAAA", "A+", "b")"#, r#"string "b""#),
        (r#"replace("AAAA", "A+?", "b")"#, r#"string "bbbb""#),
        (r#"replace("darted", "^(.*?)d(.*)$", "$1c$2")"#, r#"string "carted""#),
        (r#"replace("abcd", "(ab)|(a)", "[1=$1][2=$2]")"#, r#"string "[1=ab][2=]cd""#),
        (r#"replace("abcde", "(a)(b)(c)(d)(e)", "$23")"#, r#"string "b3""#),
        (r#"replace("abcde", "(a)(b)(c)(d)(e)", "$7|$0|$00|$05")"#, r#"string "|abcde|abcde|e""#),
        (r#"replace("abcde", "(a)(b)(c)(d)(e)(f)?(g)?(h)?(i)?(j)?", "$10$11")"#, r#"string "a1""#),
        (r#"replace("a", "a", "\")"#, "FORX0004"),
        (r#"replace("a", "a", "$x")"#, "FORX0004"),
        (r#"replace("a", "a", "x$")"#, "FORX0004"),
        (r#"replace("a", "a", "\n")"#, "FORX0004"),
        (r#"replace("x", "a", "$")"#, "FORX0004"),
        (r#"replace("a", "a", "\$\\")"#, r#"string "$\""#),
        (r#"replace("a\b\c", "\", "\\", "q")"#, r#"string "a\\b\\c""#),
        (r#"replace("a/b/c", "/", "$", "q")"#, r#"string "a$b$c""#),
        (r#"replace("a.b.c", ".", "-", "q")"#, r#"string "a-b-c""#),
        (r#"replace((), "a", "b")"#, r#"string """#),
        (r#"replace("abc", "x", "y")"#, r#"string "abc""#),
        (r#"replace("abc", "[", "y")"#, "FORX0002"),
        (r#"replace("abc", "b", "y", "p")"#, "FORX0001"),
        (r#"replace("Kaum", "k", "K", "i")"#, r#"string "Kaum""#),
        ("replace('a\u{4E2D}b', '\u{4E2D}', '$0$0')", "string \"a\u{4E2D}\u{4E2D}b\""),
    ]);
}

#[test]
fn regex_tokenize() {
    check(&[
        (r#"tokenize(" red green blue ")"#, r#"string "red", string "green", string "blue""#),
        ("tokenize(' red&#9;green\nblue  ')", r#"string "red&#9;green", string "blue""#),
        (r#"tokenize("The cat sat on the mat", "\s+")"#, r#"string "The", string "cat", string "sat", string "on", string "the", string "mat""#),
        (r#"tokenize(" red green blue ", "\s+")"#, r#"string "", string "red", string "green", string "blue", string """#),
        (r#"tokenize("1, 15, 24, 50", ",\s*")"#, r#"string "1", string "15", string "24", string "50""#),
        (r#"tokenize("1,15,,24,50,", ",")"#, r#"string "1", string "15", string "", string "24", string "50", string """#),
        (r#"tokenize("abba", ".?")"#, "FORX0003"),
        (r#"tokenize("Some unparsed <br> HTML <BR> text", "\s*<br>\s*", "i")"#, r#"string "Some unparsed", string "HTML", string "text""#),
        (r#"tokenize("abracadabra", "(ab)|(a)")"#, r#"string "", string "r", string "c", string "d", string "r", string """#),
        (r#"tokenize("12.3.5.6", ".", "q")"#, r#"string "12", string "3", string "5", string "6""#),
        (r#"tokenize("", ",")"#, "()"),
        (r#"tokenize((), ",")"#, "()"),
        (r#"tokenize("")"#, "()"),
        (r#"tokenize("  ")"#, "()"),
        (r#"tokenize("abc", ",")"#, r#"string "abc""#),
        ("tokenize(concat('Mary', codepoints-to-string(10), 'Jones'), '^', 'm')", "FORX0003"),
        ("tokenize(concat('Mary', codepoints-to-string(10), 'Jones'), '$', 'm')", "FORX0003"),
        (r#"tokenize("a", "(")"#, "FORX0002"),
        (r#"tokenize("a", "a", "z")"#, "FORX0001"),
    ]);
    let words = EvalSetup { limits: Limits { time_limit_ms: 10_000, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("count(tokenize(string-join((1 to 200000) ! 'w', ' '), '\\s+'))", &words), "integer 200000");
    let short = EvalSetup { limits: Limits { max_sequence_length: 10, ..Limits::default() }, ..EvalSetup::default() };
    assert_eq!(run_with("tokenize('a,b,c,d,e,f,g,h,i,j,k', ',')", &short), "KXLM0001");
}

/// The element fn:analyze-string gives, serialized; or the code of the error it raised.
fn analyzed(expression: &str) -> String {
    let compiled = compile_xpath(expression, &StaticContext::default()).unwrap_or_else(|e| panic!("{expression}: {}", e.describe()));
    match evaluate(&compiled, &mut DynamicContext::default()) {
        Ok(value) => match value.as_slice() {
            [Item::Node(node)] => serialize_node(node, &SerializeOptions { omit_xml_declaration: true }),
            other => format!("not one node: {other:?}"),
        },
        Err(e) => e.code,
    }
}

/// An analyze-string-result element holding content.
fn result(content: &str) -> String {
    if content.is_empty() {
        return format!("<fn:analyze-string-result xmlns:fn=\"{FN}\"/>");
    }
    format!("<fn:analyze-string-result xmlns:fn=\"{FN}\">{content}</fn:analyze-string-result>")
}

const FN: &str = "http://www.w3.org/2005/xpath-functions";

#[test]
fn regex_analyze_string() {
    let m = |text: &str| format!("<fn:match>{text}</fn:match>");
    let n = |text: &str| format!("<fn:non-match>{text}</fn:non-match>");
    let g = |nr: u32, text: &str| if text.is_empty() { format!("<fn:group nr=\"{nr}\"/>") } else { format!("<fn:group nr=\"{nr}\">{text}</fn:group>") };
    let words = ["The", "cat", "sat", "on", "the", "mat"].map(m).join(&n(" ")) + &n(".");
    assert_eq!(analyzed(r#"analyze-string("The cat sat on the mat.", "\w+")"#), result(&words));
    let date = m(&format!("{}-{}-{}", g(1, "2008"), g(2, "12"), g(3, "03")));
    assert_eq!(analyzed(r#"analyze-string("2008-12-03", "^(\d+)\-(\d+)\-(\d+)$")"#), result(&date));
    let pairs = [("A", "1", ","), ("C", "15", ",,"), ("D", "24", ", "), ("X", "50", ",")].map(|(l, d, sep)| m(&(g(1, l) + &g(2, d))) + &n(sep)).concat();
    assert_eq!(analyzed(r#"analyze-string("A1,C15,,D24, X50,", "([A-Z])([0-9]+)")"#), result(&pairs));
    let an = m(&g(1, &format!("a{}", g(2, "n"))));
    let banana = n("b") + &an + &an + &m(&g(1, &format!("a{}", g(2, ""))));
    assert_eq!(analyzed(r#"analyze-string("banana", "(a(n?))")"#), result(&banana));
    assert_eq!(analyzed(r#"analyze-string("banana", "(b)(x?)")"#), result(&(m(&(g(1, "b") + &g(2, ""))) + &n("anana"))));
    assert_eq!(analyzed(r#"analyze-string("how now brown cow", "(.*?ow\s+)+")"#), result(&(m(&format!("how {}", g(1, "now "))) + &n("brown cow"))));
    assert_eq!(analyzed(r#"analyze-string("a", "(x?)(a)")"#), result(&m(&(g(1, "") + &g(2, "a")))));
    assert_eq!(analyzed(r#"analyze-string("a", "(()a)")"#), result(&m(&g(1, &(g(2, "") + "a")))));
    // Group 2's last capture ("a") lies outside group 1's ("b"): it is left out.
    assert_eq!(analyzed(r#"analyze-string("ab", "((a)|b)+")"#), result(&m(&format!("a{}", g(1, "b")))));
    assert_eq!(analyzed(r#"analyze-string("", "abc")"#), result(""));
    assert_eq!(analyzed(r#"analyze-string((), "abc")"#), result(""));
    assert_eq!(analyzed(r#"analyze-string("abc", "a|b|c?")"#), "FORX0003");
    assert_eq!(analyzed(r#"analyze-string("abc", "(")"#), "FORX0002");
    assert_eq!(analyzed(r#"analyze-string("abc", "abc", "w")"#), "FORX0001");
    assert_eq!(analyzed(r#"analyze-string("((banana))", "(banana)", "q")"#), result(&(n("(") + &m("(banana)") + &n(")"))));
    check(&[
        (r#"string(analyze-string("banana", "(b)(anana)"))"#, r#"string "banana""#),
        (r#"string(analyze-string("banana", "(b)(anana)")/fn:match[1])"#, r#"string "banana""#),
        (r#"analyze-string("banana", "a")/.."#, "()"),
        (r#"analyze-string("banana", "a") instance of element(fn:analyze-string-result)"#, "boolean true"),
        (r#"count(analyze-string("banana", "a")/fn:match)"#, "integer 3"),
        (r#"analyze-string("banana", "(a)")//fn:group/@nr/string()"#, r#"string "1", string "1", string "1""#),
        (r#"let $r := analyze-string("banana", "a") return root($r) is $r"#, "boolean true"),
        (r#"let $r := analyze-string("banana", "a") return $r/fn:match[1] << $r/fn:match[2]"#, "boolean true"),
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
