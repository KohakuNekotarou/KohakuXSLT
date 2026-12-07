//! Package versions and version ranges (XSLT 3.0 section 3.5.1): every example of the section, the syntax errors,
//! the whitespace rules and the limits a processor has to accept.

use super::package_version::{PackageVersion, VersionRange};
use std::cmp::Ordering;

fn version(text: &str) -> PackageVersion {
    PackageVersion::parse(text).unwrap_or_else(|| panic!("{text:?} should be a version"))
}

fn range(text: &str) -> VersionRange {
    VersionRange::parse(text).unwrap_or_else(|| panic!("{text:?} should be a version range"))
}

/// The range accepts every version of yes and none of no.
fn check_range(text: &str, yes: &[&str], no: &[&str]) {
    let range = range(text);
    for accepted in yes {
        assert!(range.matches(&version(accepted)), "{text:?} should match {accepted:?}");
    }
    for refused in no {
        assert!(!range.matches(&version(refused)), "{text:?} should not match {refused:?}");
    }
}

/// The comparison both ways round, with the operators too (they have to agree with cmp).
fn check_order(a: &str, b: &str, expected: Ordering) {
    let (left, right) = (version(a), version(b));
    assert_eq!(left.cmp(&right), expected, "{a:?} against {b:?}");
    assert_eq!(right.cmp(&left), expected.reverse(), "{b:?} against {a:?}");
    assert_eq!(left.partial_cmp(&right), Some(expected), "{a:?} against {b:?}");
    assert_eq!(left == right, expected == Ordering::Equal, "{a:?} == {b:?}");
    assert_eq!(left < right, expected == Ordering::Less, "{a:?} < {b:?}");
    assert_eq!(left > right, expected == Ordering::Greater, "{a:?} > {b:?}");
}

#[test]
fn version_syntax_valid() {
    // "Examples of valid version numbers are 2.0.5 or 3.10-alpha."
    for text in ["2.0.5", "3.10-alpha", "0", "1", "1.0", "10.20.30.40.50", "1-a", "1-_", "0-rc1", "1.0.3-rc1"] {
        assert!(PackageVersion::parse(text).is_some(), "{text:?}");
    }
    // An IntegerLiteral is digits: leading zeros are allowed and do not change the value.
    check_order("01.002", "1.2", Ordering::Equal);
    check_order("000", "0", Ordering::Equal);
    // The NamePart is any NCName: dots, hyphens, digits and letters outside ASCII are name characters.
    for text in ["3.3-beta.5", "1-a.", "1-a-", "1-a..b--c", "1-to", "1-\u{e9}t\u{e9}", "1-\u{65e5}\u{672c}", "1-a\u{b7}1", "1-\u{10000}"] {
        assert!(PackageVersion::parse(text).is_some(), "{text:?}");
    }
}

#[test]
fn version_syntax_invalid() {
    let thirty_digits = "123456789012345678901234567890";
    assert_eq!(thirty_digits.len(), 30);
    for text in ["", "1.", ".1", "1..2", "a", "1-", "1- a", "1 .2", "-1", "1.2-3x", thirty_digits] {
        assert!(PackageVersion::parse(text).is_none(), "{text:?}");
    }
    for text in [
        "   ", ".", "-", "--", "1.-a", "1-.a", "1--a", "1-1", "1.a", "a.1", "alpha", "+1", "1+", "1.*", "*", "1,2", "1 2", "1. 2", "1 -a", "1-a b", "1-a:b", "1-:a", "1-a*", "1-a+", "1.2.x", "1e3",
        "0x10", "1_0", "1/2",
    ] {
        assert!(PackageVersion::parse(text).is_none(), "{text:?}");
    }
    // Digits outside ASCII are no IntegerLiteral, and U+00A0 is no XML whitespace.
    assert!(PackageVersion::parse("\u{661}").is_none());
    assert!(PackageVersion::parse("1.\u{ff12}").is_none());
    assert!(PackageVersion::parse("\u{a0}1").is_none());
    assert!(PackageVersion::parse("1\u{3000}").is_none());
    // Nor are the other characters that Unicode calls white space: only space, tab, CR and LF are trimmed.
    for text in ["\u{c}1", "1\u{b}", "\u{85}1", "1\u{2003}", "\u{feff}1"] {
        assert!(PackageVersion::parse(text).is_none(), "{text:?}");
    }
    // The limit on an integer is u64.
    assert!(PackageVersion::parse("18446744073709551615").is_some());
    assert!(PackageVersion::parse("18446744073709551616").is_none());
    assert!(PackageVersion::parse("1.18446744073709551616-a").is_none());
    // Leading zeros do not count against the limit.
    check_order("000000000000000000000000000001", "1", Ordering::Equal);
}

#[test]
fn version_whitespace() {
    // "Leading and trailing whitespace is ignored; no other whitespace is allowed."
    for text in [" 1.0", "1.0 ", "\t\r\n 1.0-rc1 \n\r\t", "  2.0.5  "] {
        assert!(PackageVersion::parse(text).is_some(), "{text:?}");
    }
    for text in ["1 .0", "1. 0", "1.0 -rc1", "1.0- rc1", "1.0-r c1", "1\t.0", "1\n-a"] {
        assert!(PackageVersion::parse(text).is_none(), "{text:?}");
    }
    check_order(" 1.0-rc1\n", "1.0-rc1", Ordering::Equal);
}

#[test]
fn version_display() {
    // The text as written, trimmed - not a normal form: 1 and 1.0 are equal and print differently.
    assert_eq!(version("2.0.5").to_string(), "2.0.5");
    assert_eq!(version(" \t3.10-alpha\r\n").to_string(), "3.10-alpha");
    assert_eq!(version("1.0").to_string(), "1.0");
    assert_eq!(version("01.00-a.b-c").to_string(), "01.00-a.b-c");
    assert_eq!(format!("{}", version("1-\u{e9}")), "1-\u{e9}");
    // Clone keeps both the value and the text.
    let original = version(" 1.0.0-x ");
    let copy = original.clone();
    assert_eq!(copy, original);
    assert_eq!(copy.to_string(), "1.0.0-x");
}

#[test]
fn version_second_hyphen_is_part_of_the_name() {
    // "1-alpha-2 is a valid version number, with two portions: 1 and alpha-2. The second hyphen is part of the
    // NCName, it does not act as a portion separator."
    assert_eq!(version("1-alpha-2").to_string(), "1-alpha-2");
    // The NCName is "alpha-2" as a whole: compared by codepoint with other names of the same integers...
    check_order("1-alpha-2", "1-alpha-1", Ordering::Greater);
    check_order("1-alpha-2", "1-alpha-10", Ordering::Greater);
    check_order("1-alpha-2", "1-alpha", Ordering::Greater);
    check_order("1-alpha-2", "1-alpha.2", Ordering::Less);
    // ...and the last portion: with it the version comes before 1 itself.
    check_order("1-alpha-2", "1", Ordering::Less);
    check_order("1-alpha-2", "1.0-alpha-2", Ordering::Equal);
    // A dot after the hyphen is part of the NCName too: 3.3-beta.5 is the portions 3, 3 and beta.5.
    check_order("3.3-beta.5", "3.3-beta", Ordering::Greater);
    check_order("3.3-beta.5", "3.3", Ordering::Less);
    check_order("3.3-beta.5", "3.3.5", Ordering::Less);
}

#[test]
fn version_order_examples() {
    // "For example, 1.2 is less than 1.2.5, while 2.0 is greater than 2.0-rc1."
    check_order("1.2", "1.2.5", Ordering::Less);
    check_order("2.0", "2.0-rc1", Ordering::Greater);
}

#[test]
fn version_order_chain() {
    // "0-rc1 < 0-rc2 < 0 < 1 = 1.0 < 1.0.2 < 1.0.3-rc1 < 1.0.3 < 1.0.3.2 < 1.0.10", each with its rank.
    let chain = [("0-rc1", 0), ("0-rc2", 1), ("0", 2), ("1", 3), ("1.0", 3), ("1.0.2", 4), ("1.0.3-rc1", 5), ("1.0.3", 6), ("1.0.3.2", 7), ("1.0.10", 8)];
    for (a, rank_a) in chain {
        for (b, rank_b) in chain {
            check_order(a, b, rank_a.cmp(&rank_b));
        }
    }
    // Sorting any arrangement of them gives the chain back.
    let mut shuffled: Vec<PackageVersion> = ["1.0.3", "0", "1.0.10", "1.0", "0-rc2", "1.0.3.2", "1", "1.0.2", "0-rc1", "1.0.3-rc1"].iter().map(|text| version(text)).collect();
    shuffled.sort();
    let sorted: Vec<String> = shuffled.iter().map(|sorted| sorted.to_string()).collect();
    // The sort is stable: of the equal 1.0 and 1, the one that stood first stays first.
    assert_eq!(sorted, ["0-rc1", "0-rc2", "0", "1.0", "1", "1.0.2", "1.0.3-rc1", "1.0.3", "1.0.3.2", "1.0.10"]);
    assert_eq!(shuffled.iter().max().map(|greatest| greatest.to_string()), Some("1.0.10".to_string()));
}

#[test]
fn version_trailing_zeros() {
    // "Trailing zero portions (that is, any zero-valued integer that is not followed by another integer) are
    // discarded" - all of them, so that 1 = 1.0 = 1.0.0, also before an NCName.
    check_order("1", "1.0", Ordering::Equal);
    check_order("1", "1.0.0", Ordering::Equal);
    check_order("1.0", "1.0.0.0.0", Ordering::Equal);
    check_order("0", "0.0.0", Ordering::Equal);
    check_order("1-beta", "1.0-beta", Ordering::Equal);
    check_order("1-beta", "1.0.0-beta", Ordering::Equal);
    check_order("0-rc1", "0.0-rc1", Ordering::Equal);
    // A zero that another non-zero integer follows stays.
    check_order("1.0.1", "1.1", Ordering::Less);
    check_order("1.0.1", "1", Ordering::Greater);
    check_order("0.1", "1", Ordering::Less);
    check_order("0.1", "0", Ordering::Greater);
    check_order("1.0.0.1", "1.0.0", Ordering::Greater);
    check_order("10", "1", Ordering::Greater);
    check_order("10", "1.0", Ordering::Greater);
}

#[test]
fn version_portion_comparison() {
    // Integers by value, not as text.
    check_order("1.10", "1.9", Ordering::Greater);
    check_order("1.0.10", "1.0.3.2", Ordering::Greater);
    check_order("2", "10", Ordering::Less);
    check_order("1.18446744073709551615", "1.18446744073709551614", Ordering::Greater);
    // NCNames by Unicode codepoint: upper case before lower case, no numeric reading of digits, a prefix first.
    check_order("1-Z", "1-a", Ordering::Less);
    check_order("1-rc10", "1-rc2", Ordering::Less);
    check_order("1-beta", "1-beta12", Ordering::Less);
    check_order("1-alpha", "1-beta", Ordering::Less);
    check_order("1-z", "1-\u{e9}", Ordering::Less);
    // Codepoint order, not the order of UTF-16 code units: U+FF5E is before U+10000.
    check_order("1-a\u{ff5e}", "1-a\u{10000}", Ordering::Less);
    // "If one portion is an integer and the other is an NCName, the NCName comes first."
    check_order("1-zzz", "1.0.1", Ordering::Less);
    check_order("1-zzz", "1.1", Ordering::Less);
    check_order("1.2-a", "1.2.0.1", Ordering::Less);
    check_order("1.2-a", "1.1.9", Ordering::Greater);
    // An NCName against the end of the other version: the version with the NCName is the lesser.
    check_order("1-a", "1", Ordering::Less);
    check_order("1.0.3-rc1", "1.0.3", Ordering::Less);
    check_order("1.0.3-rc1", "1.0.2", Ordering::Greater);
    // An integer against the end of the other version: the longer version is the greater.
    check_order("1.2", "1.2.5", Ordering::Less);
    check_order("1.2-rc1", "1.2.5-rc1", Ordering::Less);
    check_order("1.2.5-rc1", "1.2", Ordering::Greater);
}

#[test]
fn version_order_is_total() {
    let texts = [
        "0-rc1", "0-rc2", "0", "0.0", "0.1-a", "0.1", "1-Z", "1-a", "1.0-a", "1-a-", "1-a.", "1-b", "1", "1.0", "1.0.0", "1.0.0.1", "1.0.1-x", "1.0.1", "1.0.2", "1.0.3-rc1", "1.0.3", "1.0.3.2",
        "1.0.10", "1.1-a", "1.1", "1.2", "1.2.5", "2.0-rc1", "2.0", "2", "10.0.0-a", "10",
    ];
    let versions: Vec<PackageVersion> = texts.iter().map(|text| version(text)).collect();
    for a in &versions {
        assert_eq!(a.cmp(a), Ordering::Equal);
        for b in &versions {
            assert_eq!(a.cmp(b), b.cmp(a).reverse(), "{a} against {b}");
            for c in &versions {
                if a <= b && b <= c {
                    assert!(a <= c, "{a} <= {b} <= {c}");
                }
                if a == b {
                    assert_eq!(a.cmp(c), b.cmp(c), "{a} == {b}, against {c}");
                }
            }
        }
    }
    // The list is written in ascending order.
    for pair in versions.windows(2) {
        if let [lower, upper] = pair {
            assert!(lower <= upper, "{lower} <= {upper}");
        }
    }
}

#[test]
fn version_minimum_limits() {
    // "As a minimum, a processor must accept version numbers including: A numeric part containing four integers;
    // Each integer being in the range 0 to 999999; An NCName of up to 100 characters".
    let name = "n".repeat(100);
    let text = format!("999999.999999.999999.999999-{name}");
    let largest = version(&text);
    assert_eq!(largest.to_string(), text);
    check_order(&text, "999999.999999.999999.999999", Ordering::Less);
    check_order(&text, "999999.999999.999999.999998", Ordering::Greater);
    check_order("0.0.0.0", "0", Ordering::Equal);
    check_order("999999.0.999999.0", "999999.0.999999", Ordering::Equal);
    // A name of 100 characters outside ASCII (300 bytes).
    let wide = "\u{65e5}".repeat(100);
    assert!(PackageVersion::parse(&format!("0.0.0.0-{wide}")).is_some());
    // The same limits in a range.
    check_range(&format!("{text}, 999999.999999.999999.*"), &[&text, "999999.999999.999999", "999999.999999.999999.5"], &["999999.999999.999998", "999999.999999"]);
    check_range(&format!("0.0.0.0-{name} to {text}"), &["0", "1.2.3.4", &text], &["999999.999999.999999.999999", "0.0.0.0-a"]);
}

#[test]
fn range_any_version() {
    // "The range AnyVersion matches any version."
    check_range("*", &["0", "0-rc1", "1", "1.0", "2.0.5", "3.10-alpha", "999999.999999.999999.999999-zzz"], &[]);
    check_range(" *\t", &["1", "7.5-x"], &[]);
}

#[test]
fn range_list() {
    // "9.5.0.8, 9.6.1.2 matches those specific versions only, while 9.5.0.8, 9.6+ matches either version 9.5.0.8
    // or any version from 9.6 onwards."
    check_range("9.5.0.8, 9.6.1.2", &["9.5.0.8", "9.6.1.2", "9.5.0.8.0"], &["9.5.0.7", "9.5.0.9", "9.5.0", "9.5.0.8.1", "9.5.0.8-beta", "9.6.1", "9.6.1.3", "9.6", "9.5", "9", "10"]);
    check_range("9.5.0.8, 9.6+", &["9.5.0.8", "9.6", "9.6.0", "9.6.1.2", "9.7", "10", "100.1-beta"], &["9.5.0.7", "9.5.0.9", "9.5.9", "9.6-beta", "9.5", "9", "1"]);
    // The comma with and without whitespace next to it, and a list of every form.
    for text in ["1,2", "1 ,2", "1, 2", "1 , 2", "1\t,\r\n2", " 1,2 "] {
        check_range(text, &["1", "2", "1.0", "2.0.0"], &["0", "1.5", "3", "1-a"]);
    }
    check_range(
        "1.0, 2.*, to 0.5, 7 to 8.*,10+",
        &["1", "2", "2.9.9", "2-rc1", "0.5", "0.1", "0", "7", "7.5", "8.99", "10", "11.2"],
        &["1.1", "0.5.1", "0.6", "3", "6.9", "7-rc1", "9", "9.9", "10-rc1"],
    );
}

#[test]
fn range_single_version() {
    // "A range that is a PackageVersion matches that version only" - however that version is written.
    check_range("1.3", &["1.3", "1.3.0", "01.03"], &["1.3.1", "1.3-beta", "1.2", "1.4", "1", "13"]);
    check_range("1.0", &["1", "1.0", "1.0.0"], &["1.0.1", "1-a", "0", "2"]);
    check_range("2.0-rc1", &["2.0-rc1", "2-rc1", "2.0.0-rc1"], &["2.0", "2.0-rc2", "2.0-rc", "2.0-rc10", "2.0-RC1", "2.1-rc1"]);
}

#[test]
fn range_prefix() {
    // "1.3.* matches 1.3, 1.3.5, 1.3.10.2, and 1.3-beta (but not 1 or 1.4)."
    check_range("1.3.*", &["1.3", "1.3.5", "1.3.10.2", "1.3-beta"], &["1", "1.4"]);
    // "1.3.* does not match 1.35, and 3.3-beta.* does not match 3.3-beta12. Also, 3.3-beta.* does not match
    // 3.3-beta.5: this is because the last dot is not a portion separator, but is part of the final NCName."
    check_range("1.3.*", &[], &["1.35", "13", "1.30", "1.2", "1.2.3", "2.3", "0.1.3", "1-beta", "1.4-beta"]);
    check_range("3.3-beta.*", &["3.3-beta"], &["3.3-beta12", "3.3-beta.5", "3.3", "3.3.1", "3.3-alpha", "3.3-gamma", "3.3.1-beta"]);
    // More of the same range: any further portions, an NCName among them.
    check_range("1.3.*", &["1.3.0", "1.3.0.0.1", "1.3.5-rc1", "1.3.999999.999999-x"], &[]);
    check_range("1.*", &["1", "1.0", "1.3", "1.35", "1-beta", "1.999999.4-rc"], &["0", "0.1", "2", "2-beta", "10", "11.1"]);
}

#[test]
fn range_prefix_zeros() {
    // The prefix's own trailing zeros are portions the version has to have: 1.0.* is not 1.* (it does not match
    // 1.1). A version is matched as any of its equal ways of writing, so 1 (= 1.0) and 1-beta (= 1.0-beta) match.
    check_range("1.0.*", &["1", "1.0", "1.0.0", "1.0.5", "1.0.0.7", "1.0-beta", "1-beta", "1.0.5-beta"], &["1.1", "1.1-beta", "1.5.0", "2", "0", "0.1", "2.0"]);
    check_range("1.3.0.*", &["1.3", "1.3.0", "1.3.0.5", "1.3-beta", "1.3.0-beta"], &["1.3.5", "1.3.1", "1.3.1-beta", "1.4", "1"]);
    check_range("0.*", &["0", "0.5", "0-rc1", "0.0.1"], &["1", "1.0", "1-rc1", "10"]);
    check_range("0.0.*", &["0", "0-rc1", "0.0.1"], &["0.5", "0.1-rc1", "1"]);
    // A prefix with an NCName is that one version, however it is written.
    check_range("3.3-beta.*", &["3.3.0-beta", "03.3-beta"], &[]);
    check_range("3.0-beta.*", &["3-beta", "3.0-beta", "3.0.0-beta"], &["3", "3.0", "3.0-beta.1"]);
}

#[test]
fn range_prefix_and_plus_against_the_name() {
    // An NCName may hold dots and end in one, and it never holds '*' or '+': the last ".*" or "+" of a token is
    // the suffix of the range, all before it is the version.
    check_range("1.0-beta.*", &["1.0-beta"], &["1.0-beta.", "1.0-beta.1", "1.0"]);
    check_range("1.0-beta..*", &["1.0-beta."], &["1.0-beta", "1.0-beta..", "1.0"]);
    check_range("1.0-a+", &["1.0-a", "1.0-b", "1.0", "2"], &["1.0-A", "0.9"]);
    check_range("1.0-a.+", &["1.0-a.", "1.0-a.b", "1.0-b"], &["1.0-a", "1.0-a-"]);
    check_range("to 1.0-beta.*", &["1.0-beta", "1.0-alpha", "0.9"], &["1.0-beta.", "1.0-beta.1", "1.0-gamma", "1.0"]);
    // "to" as an NCName is not the keyword.
    check_range("1-to to 2-to", &["1-to", "1", "1.5", "2-to", "2-a"], &["1-a", "2", "2-tp"]);
    check_range("to 1-to", &["1-to", "0", "1-a"], &["1", "1-tp"]);
}

#[test]
fn range_from() {
    // "1.3+ matches 1.3, 1.3.2, 1.4, and 2.1 (but not 1.3-beta or 1.2)."
    check_range("1.3+", &["1.3", "1.3.2", "1.4", "2.1"], &["1.3-beta", "1.2"]);
    // "1.3-beta+ matches 1.3-beta, 1.3-gamma, 1.3.0, 1.4, and 8.0, but not 1.3-alpha or 1.2."
    check_range("1.3-beta+", &["1.3-beta", "1.3-gamma", "1.3.0", "1.4", "8.0"], &["1.3-alpha", "1.2"]);
    check_range("1.3+", &["1.3.0", "1.3.0.1", "1.4-beta", "999999"], &["1.2.999999", "1", "0", "1.3-zzz"]);
    check_range("0+", &["0", "0.0.1", "1", "5-rc"], &["0-rc1"]);
    check_range("0-a+", &["0-a", "0-rc1", "0", "1"], &["0-A", "0-_"]);
}

#[test]
fn range_to() {
    // "to 4.0 matches 1.5, 2.3, 3.8, 4.0, and 4.0-beta (but not 4.0.1)"
    check_range("to 4.0", &["1.5", "2.3", "3.8", "4.0", "4.0-beta"], &["4.0.1"]);
    // "to 3.3.* matches 1.5 or 2.0.6 or 3.3.4621, but not 3.4.0 or 3.4.0-beta."
    check_range("to 3.3.*", &["1.5", "2.0.6", "3.3.4621"], &["3.4.0", "3.4.0-beta"]);
    check_range("to 4.0", &["0", "0-rc1", "4", "4-beta", "3.999999.999999"], &["4.0.0.1", "4.1", "5", "4.1-beta", "40"]);
    check_range("to 3.3.*", &["3.3", "3.3-beta", "3.3.4621.7-x", "3.2.9", "3", "3-beta", "0"], &["3.4", "3.4-beta", "3.10", "4", "33"]);
    // The end as a prefix with an NCName is the end as that version.
    check_range("to 3.3-beta.*", &["3.3-beta", "3.3-alpha", "3.2"], &["3.3-beta.5", "3.3-gamma", "3.3"]);
    check_range("to 3.3-beta", &["3.3-beta", "3.3-alpha", "3.2"], &["3.3-beta.5", "3.3-gamma", "3.3"]);
    // A prefix with trailing zeros as the end.
    check_range("to 1.0.*", &["1", "1.0.5", "1-beta", "0.9"], &["1.1", "1.1-beta", "2"]);
}

#[test]
fn range_from_to() {
    // "1 to 5 matches 1.1, 2.1, 3.1, or 5.0 (but not 5.1)"
    check_range("1 to 5", &["1.1", "2.1", "3.1", "5.0"], &["5.1"]);
    // "while 1 to 5.* matches all of these, plus versions such as 5.7.2 (but not 6.0 or 6.0-beta)."
    check_range("1 to 5.*", &["1.1", "2.1", "3.1", "5.0", "5.7.2"], &["6.0", "6.0-beta"]);
    // "1.0-beta to 1.0 matches 1.0-beta, 1.0-beta.2, 1.0-gamma, and 1.0, but not 1.0-alpha or 1.0.1."
    check_range("1.0-beta to 1.0", &["1.0-beta", "1.0-beta.2", "1.0-gamma", "1.0"], &["1.0-alpha", "1.0.1"]);
    // Both ends are in the range; what is below the start or above the end is not.
    check_range("1 to 5", &["1", "1.0", "5", "5-beta", "4.999999"], &["1-beta", "0.9", "0", "5.0.1", "6", "10"]);
    check_range("1 to 5.*", &["1", "5.1", "5-beta", "5.999999.1-x"], &["1-beta", "0.9", "6", "6-beta", "50"]);
    check_range("1.0-beta to 1.0", &["1-beta", "1", "1-zeta"], &["1-Beta", "0.9", "1.1", "2"]);
    // An empty range is no error: it matches nothing.
    check_range("5 to 1", &[], &["0", "1", "3", "5", "6"]);
    check_range("2 to 2", &["2", "2.0"], &["2-rc1", "2.0.1"]);
}

#[test]
fn range_syntax_invalid() {
    for text in ["", "1.*.*", "to", "1 to", "1to 2", "1,,2", "* , 1"] {
        assert!(VersionRange::parse(text).is_none(), "{text:?}");
    }
    for text in [
        "   ", ",", "1,", ",1", "1, ", " ,1", "1, *", "*,*", "**", "* *", "*.*", "*+", "+", ".*", "1 2", "1 to2", "1to2", "to2", "to 1+", "to 1 2", "to to 2", "1 to to 2", "1 to 2 to 3", "1 to 2 3",
        "1+ to 2", "1.* to 2", "1 to 2+", "1 to *", "* to 2", "to *", "1 +", "1 .*", "1. *", "1.* +", "1.*+", "1+.*", "1++", "1+ +", "1*", "1.+", "TO 2", "1 TO 2", "1 To 2", "1 - 2", "1..*", "a",
        "a.*", "a+", "1-.*", "1-+", "1.2-3x+", "1;2", "1 to\u{a0}2", "to", "to ", " to", "to,1", "1 to,2",
    ] {
        assert!(VersionRange::parse(text).is_none(), "{text:?}");
    }
    // A part of a list that is no range makes the whole list none, wherever it stands.
    for text in ["x, 1, 2", "1, x, 2", "1, 2, x", "1, 2, 123456789012345678901234567890"] {
        assert!(VersionRange::parse(text).is_none(), "{text:?}");
    }
}

#[test]
fn range_whitespace() {
    // Leading and trailing whitespace is ignored; "to" needs whitespace on both sides (S), any amount of it.
    for text in ["1 to 2", " 1 to 2 ", "1\tto\n2", "1  to \r\n 2", "\n1 to 2\n"] {
        check_range(text, &["1", "1.5", "2"], &["0.9", "2.1"]);
    }
    for text in ["to 2", "  to 2", "to\t2 ", "to   2"] {
        check_range(text, &["0", "2"], &["2.1"]);
    }
    for text in [" 1.3.* ", "\t1.3.*\n"] {
        check_range(text, &["1.3.5"], &["1.4"]);
    }
    check_range(" 1.3+ ", &["1.4"], &["1.2"]);
    // Whitespace is the four characters of XML: no other space is trimmed or separates tokens.
    for text in ["\u{a0}1", "1\u{3000}", "\u{a0}*", "\u{2003}*\u{2003}", "\u{c}1", "*\u{b}", "\u{85}to 2", "1\u{c}to\u{c}2", "1\u{a0}to\u{a0}2", "to\u{2003}2", "1,\u{a0}2"] {
        assert!(VersionRange::parse(text).is_none(), "{text:?}");
    }
    for text in ["1to 2", "1 to2", "1to2", "to2", "1 + ", "1 .*", "1. *", "1 . *", "1 .3.*", "1. 3+"] {
        assert!(VersionRange::parse(text).is_none(), "{text:?}");
    }
}

#[test]
fn range_clone_matches_the_same() {
    let original = range("1.0, 2.*, to 0.5, 7 to 8.*, 10+");
    let copy = original.clone();
    for text in ["0", "0.5", "0.6", "1", "1.1", "2.3", "7.5", "9", "10", "10-rc1"] {
        let version = version(text);
        assert_eq!(copy.matches(&version), original.matches(&version), "{text:?}");
    }
    assert!(!format!("{original:?}").is_empty());
}

#[test]
fn long_input() {
    // Many portions, a long name, many alternatives: no recursion, one pass.
    let many = vec!["1"; 100_000].join(".");
    let longer = format!("{many}.1");
    check_order(&many, &longer, Ordering::Less);
    check_order(&many, &many, Ordering::Equal);
    let zeros = format!("1{}", ".0".repeat(100_000));
    check_order(&zeros, "1", Ordering::Equal);
    check_order(&format!("{zeros}-a"), "1-a", Ordering::Equal);
    let named = format!("1-{}", "a-.".repeat(100_000));
    assert_eq!(version(&named).to_string(), named);
    check_range(&format!("{many}.*"), &[&many, &longer], &["1", "1.1", "1.1.2"]);
    check_range(&format!("to {many}.*"), &[&many, &longer, "1", "1.0.5"], &["1.2", "2"]);
    check_range(&format!("{zeros}.*"), &["1", "1-a", &zeros, &format!("{zeros}.5")], &["1.1", "1.0.0.5"]);
    let list = (0..50_000).map(|number| format!("{number}.5")).collect::<Vec<String>>().join(" ,\t");
    check_range(&list, &["0.5", "49999.5", "25000.5.0"], &["50000.5", "25000", "25000.5.1"]);
    // Hostile shapes: none is a version or a range, and none takes long to refuse.
    for text in [".".repeat(100_000), "-".repeat(100_000), "9".repeat(100_000), ",".repeat(100_000), " ".repeat(100_000), "1 to ".repeat(50_000), "1.*".repeat(50_000), "+".repeat(100_000)] {
        assert!(PackageVersion::parse(&text).is_none());
        assert!(VersionRange::parse(&text).is_none());
    }
    // Digits without end that are all zeros are a version all the same.
    check_order(&"0".repeat(100_000), "0", Ordering::Equal);
}
