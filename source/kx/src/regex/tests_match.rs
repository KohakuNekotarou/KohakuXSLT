//! The matcher (M2b Task 3): the order in which it tries the ways an expression can match (F&O 3.1 section 5.6:
//! leftmost, the first alternative, greedy or reluctant, the last iteration's capture), the anchors, iterations
//! that match nothing, long inputs and the limits on its work.

use std::time::{Duration, Instant};

use super::{Budget, Match, Regex, Unlimited};
use crate::core::error::XPathError;

fn search(pattern: &str, flags: &str, text: &str) -> Option<Match> {
    let regex = Regex::new(pattern, flags).unwrap_or_else(|e| panic!("{pattern}: {}", e.message));
    regex.search(text, 0, &mut Unlimited).unwrap_or_else(|e| panic!("{pattern}: {}", e.message))
}

fn span(pattern: &str, text: &str) -> Option<(usize, usize)> {
    search(pattern, "", text).map(|m| (m.start, m.end))
}

fn found(pattern: &str, flags: &str, text: &str) -> bool {
    search(pattern, flags, text).is_some()
}

/// At most max_states states, and KXLM0002 once a deadline has passed: a search that does not stop fails the test
/// instead of hanging it.
struct Bounded {
    max_states: usize,
    deadline: Instant,
}

impl Bounded {
    fn new(max_states: usize, deadline: Duration) -> Self {
        Self { max_states, deadline: Instant::now() + deadline }
    }
}

impl Budget for Bounded {
    fn check(&mut self) -> Result<(), XPathError> {
        if Instant::now() > self.deadline { Err(XPathError::new("KXLM0002", "past the test's deadline")) } else { Ok(()) }
    }

    fn max_states(&self) -> usize {
        self.max_states
    }
}

fn bounded(pattern: &str, text: &str, budget: &mut Bounded) -> Result<bool, String> {
    let regex = Regex::new(pattern, "").map_err(|e| e.code)?;
    regex.search(text, 0, budget).map(|m| m.is_some()).map_err(|e| e.code)
}

#[test]
fn match_priority() {
    let m = search("(ab)|(a)", "", "abcd").unwrap();
    assert_eq!((m.start, m.end, m.group(1), m.group(2)), (0, 2, Some((0, 2)), None));
    assert_eq!(span("jump|jumps", "jumps"), Some((0, 4)));
    assert_eq!(span("a.*a", "abracadabra"), Some((0, 11)));
    assert_eq!(span("a.*?a", "abracadabra"), Some((0, 4)));
    assert_eq!(span("bra", "abracadabra"), Some((1, 4)));
    assert_eq!(span("x", "abc"), None);
    assert_eq!(span("", "abc"), Some((0, 0)));
    assert_eq!(span("c$", "abc"), Some((2, 3)));
    assert_eq!(search("(a*)+", "", "aaaa").unwrap().group(1), Some((0, 4)));
    let m = search(r"(.*?ow\s+)+", "", "how now brown cow").unwrap();
    assert_eq!((m.start, m.end, m.group(1)), (0, 8, Some((4, 8))));
    assert_eq!(search("(a)*", "", "aa").unwrap().group(1), Some((1, 2)));
    assert_eq!(search("(?:(a)|b)*", "", "ab").unwrap().group(1), Some((0, 1)));
    assert_eq!(span("a{2,4}?", "aaaaa"), Some((0, 2)));
    assert_eq!(span("a{2,4}", "aaaaa"), Some((0, 4)));
    assert_eq!(span("(?:ab){2,}", "abababx"), Some((0, 6)));
    assert_eq!(span("(?:ab){2,}?", "abababx"), Some((0, 4)));
    assert_eq!(span("(?:ab){2,3}", "ababababx"), Some((0, 6)));
    assert_eq!(span("a{0}b", "ab"), Some((1, 2)));
    assert_eq!(span(r#"('|").*\1"#, r#"say "hi" 'x'"#), Some((4, 8)));
    assert_eq!(span(r"(a)|b\1", "b"), Some((0, 1)));
    assert_eq!(search(r"(a)?b", "", "b").unwrap().group(1), None);
    assert_eq!(span("\u{4E2D}+", "a\u{4E2D}\u{4E2D}b"), Some((1, 7)));
}

#[test]
fn match_anchors() {
    assert!(!found("^$", "m", "abcd\ndefg\n"));
    assert!(found("^$", "m", "\nabcd\ndefg\n"));
    assert!(found("^$", "m", "abcd\n\ndefg\n"));
    assert_eq!(search("$", "", "a\n").map(|m| m.start), Some(2));
    assert_eq!(search("$", "m", "a\n").map(|m| m.start), Some(1));
    assert!(found("^b", "m", "a\nb") && !found("^b", "", "a\nb"));
    assert!(found("a$", "m", "a\nb") && !found("a$", "", "a\nb"));
    assert!(!found("\n^", "m", "a\n"));
    assert!(found("^", "", "") && found("$", "m", ""));
    let caret = Regex::new("^a", "").unwrap();
    assert!(caret.search("aa", 1, &mut Unlimited).unwrap().is_none());
    let line = Regex::new("^a", "m").unwrap();
    assert_eq!(line.search("a\na", 1, &mut Unlimited).unwrap().map(|m| m.start), Some(2));
}

#[test]
fn match_case_insensitive() {
    assert!(found("^([md])[aeiou]\\1$", "i", "Mum") && found("^([md])[aeiou]\\1$", "i", "DUD"));
    assert!(found("^(a)\\1$", "i", "aA") && !found("^(a)\\1$", "", "aA"));
    assert!(found("^(k)\\1$", "i", "k\u{212A}"));
    assert!(found("^Z$", "i", "z") && found("^[A-Z]$", "i", "\u{212A}") && !found("^\\p{Lu}$", "i", "m"));
}

#[test]
fn match_empty_loops() {
    let mut budget = Bounded::new(usize::MAX, Duration::from_secs(10));
    for (pattern, text, expected) in [
        ("(a*)*b", "aaac", false),
        ("(a*)*c", "aaac", true),
        ("((a*)*)*c", "aaa", false),
        ("^(a?)+$", "", true),
        ("^(|a)+$", "aaa", true),
        ("^*a", "a", true),
        ("^(a?){99999999999999999999999999}$", "", true),
        ("^(a?){3}$", "a", true),
        ("^(?:a|()){2,5}$", "a", true),
        ("^(?:a?){0,99999999999999999999999999}$", "aaa", true),
    ] {
        assert_eq!(bounded(pattern, text, &mut budget), Ok(expected), "{pattern}");
    }
}

#[test]
fn match_long_inputs() {
    let long = "x".repeat(1_000_000);
    let few = || Bounded::new(16, Duration::from_secs(10));
    assert_eq!(bounded("^.*$", &long, &mut few()), Ok(true));
    assert_eq!(bounded("^.*?$", &long, &mut few()), Ok(true));
    assert_eq!(bounded("^[^,]*,", &format!("{long},y"), &mut few()), Ok(true));
    assert_eq!(bounded("^x{1000000}$", &long, &mut few()), Ok(true));
    let abab = "ab".repeat(100_000);
    assert_eq!(bounded("^(ab)*$", &abab, &mut Bounded::new(2_000_000, Duration::from_secs(10))), Ok(true));
    assert_eq!(bounded("^(ab)*$", &abab, &mut Bounded::new(1_000, Duration::from_secs(10))), Err("KXLM0005".into()));
}

/// Counts how often the matcher asks whether to go on.
struct Counting {
    checks: usize,
}

impl Budget for Counting {
    fn check(&mut self) -> Result<(), XPathError> {
        self.checks += 1;
        Ok(())
    }

    fn max_states(&self) -> usize {
        usize::MAX
    }
}

#[test]
fn match_back_reference_work_is_counted() {
    // Comparing a back-reference's 400,000 characters is work like taking them: the budget hears of it.
    let half = "a".repeat(400_000);
    let text = format!("{half}b{half}");
    let mut budget = Counting { checks: 0 };
    assert!(Regex::new(r"^(a*)b\1$", "").unwrap().search(&text, 0, &mut budget).unwrap().is_some());
    assert!(budget.checks >= 800_000 / 4096 - 1, "{} checks", budget.checks);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn match_nesting_on_a_small_stack() {
    // 256 groups, each repeated, one inside another: read, compiled and run on 512KB.
    let mut pattern = "a".to_owned();
    for _ in 0..256 {
        pattern = format!("({pattern})*");
    }
    let run = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || Regex::new(&pattern, "").map(|regex| regex.search("aaa", 0, &mut Unlimited).map(|m| m.map(|m| (m.start, m.end)))))
        .unwrap();
    assert_eq!(run.join().unwrap().map_err(|e| e.code).and_then(|r| r.map_err(|e| e.code)), Ok(Some((0, 3))));
}

#[test]
fn match_runaway() {
    // A backtracking matcher tries every way these could match: the time limit stops it.
    for (pattern, text) in [("(a|aa)*c", "a".repeat(40)), ("(a+)+b", "a".repeat(30)), ("((a*)*)*c", "a".repeat(1000))] {
        let started = Instant::now();
        let mut budget = Bounded::new(usize::MAX, Duration::from_millis(200));
        assert_eq!(bounded(pattern, &text, &mut budget), Err("KXLM0002".into()), "{pattern}");
        assert!(started.elapsed() < Duration::from_secs(5), "{pattern}");
    }
}
