//! The tests of Unicode normalization (UAX #15) - M2g Task 1. The expectations are UAX #15's and the qt3 suite's
//! examples; build/kxtest normtest runs the whole of NormalizationTest.txt (Perl's TestNorm.pl).

use super::normalize::{Form, canonical_combining_class, is_composing, normalize};

fn n(s: &str, form: Form) -> String {
    normalize(s, form)
}

#[test]
fn decomposes_and_composes() {
    assert_eq!(n("\u{C5}", Form::Nfd), "A\u{30A}");
    assert_eq!(n("A\u{30A}", Form::Nfc), "\u{C5}");
    assert_eq!(n("\u{212B}", Form::Nfc), "\u{C5}"); // a singleton decomposition does not come back
    assert_eq!(n("\u{212B}", Form::Nfd), "A\u{30A}");
    assert_eq!(n("A\u{30A}\u{301}", Form::Nfc), "\u{1FA}");
    assert_eq!(n("\u{FB01}", Form::Nfkc), "fi");
    assert_eq!(n("\u{FB01}", Form::Nfc), "\u{FB01}");
    assert_eq!(n("\u{FB01}", Form::Nfkd), "fi");
    assert_eq!(n("a\u{323}\u{302}", Form::Nfc), "\u{1EAD}");
    assert_eq!(n("a\u{302}\u{323}", Form::Nfc), "\u{1EAD}"); // reordered first: 220 before 230
}

#[test]
fn reorders_marks_by_class() {
    assert_eq!(n("a\u{301}\u{316}", Form::Nfd), "a\u{316}\u{301}");
    assert_eq!(n("a\u{301}\u{300}", Form::Nfd), "a\u{301}\u{300}"); // equal classes keep their order
    assert_eq!(canonical_combining_class('\u{301}'), 230);
    assert_eq!(canonical_combining_class('\u{316}'), 220);
    assert_eq!(canonical_combining_class('a'), 0);
}

#[test]
fn excluded_compositions_stay_apart() {
    assert_eq!(n("\u{915}\u{93C}", Form::Nfc), "\u{915}\u{93C}"); // U+0958 is excluded
    assert_eq!(n("\u{958}", Form::Nfc), "\u{915}\u{93C}");
}

#[test]
fn hangul_is_computed() {
    assert_eq!(n("\u{AC00}", Form::Nfd), "\u{1100}\u{1161}");
    assert_eq!(n("\u{AC01}", Form::Nfd), "\u{1100}\u{1161}\u{11A8}");
    assert_eq!(n("\u{1100}\u{1161}\u{11A8}", Form::Nfc), "\u{AC01}");
    assert_eq!(n("\u{AC00}\u{11A8}", Form::Nfc), "\u{AC01}"); // LV + T
}

#[test]
fn compatibility_expands_in_full() {
    assert_eq!(n("\u{FDFA}", Form::Nfkd).chars().count(), 18);
    assert_eq!(n("\u{FDFA}", Form::Nfd), "\u{FDFA}");
}

#[test]
fn fully_normalized_starts_with_no_composing_character() {
    assert!(is_composing('\u{301}'));
    assert!(is_composing('\u{9BE}')); // the second character of U+09CB, class 0
    assert!(!is_composing('a'));
    assert!(is_composing('\u{1161}') && is_composing('\u{11A8}')); // the Hangul syllables' second halves
    assert!(!is_composing('\u{1100}') && !is_composing('\u{11A7}'));
    assert_eq!(n("\u{9BE}", Form::FullyNormalized), " \u{9BE}");
    assert_eq!(n("\u{301}a", Form::FullyNormalized), " \u{301}a");
    assert_eq!(n("e\u{301}", Form::FullyNormalized), "\u{E9}");
}

#[test]
fn ascii_comes_back_unchanged() {
    for form in [Form::Nfc, Form::Nfd, Form::Nfkc, Form::Nfkd, Form::FullyNormalized] {
        assert_eq!(n("Nothing to normalize.", form), "Nothing to normalize.");
        assert_eq!(n("", form), "");
    }
}

#[test]
fn long_runs_take_time_in_proportion() {
    // Review Focus 4: 100,000 marks after one letter, and 10,000 characters that each decompose to 18.
    let started = std::time::Instant::now();
    let marks = format!("a{}", "\u{301}".repeat(100_000));
    let nfc = n(&marks, Form::Nfc);
    assert!(nfc.starts_with('\u{E1}'));
    assert_eq!(nfc.chars().count(), 100_000);
    assert_eq!(n(&"\u{FDFA}".repeat(10_000), Form::Nfkd).chars().count(), 180_000);
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
}
