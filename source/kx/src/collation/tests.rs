//! The tests of the collations (F&O 3.1 section 5.3) and of substring matching under them (section 5.5) - M2g
//! Task 3. The expectations are the specification's examples; "-" and "*" ignorable is the collation the
//! examples of section 5.5 assume (here a collator of the tests' own, DashStar).

use std::cmp::Ordering;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use super::uca::{Alternate, CaseFirst, MaxVariable, ReorderCode, Strength, UcaProvider, UcaRequest, parse_uca_uri};
use super::{CODEPOINT, Collation, Collations, Collator, HTML_ASCII_CASE_INSENSITIVE, UCA, html_ascii_case_insensitive};

const BLANKED: &str = "http://www.w3.org/2013/collation/UCA?lang=en;alternate=blanked;strength=primary";

/// "-" and "*" are ignorable collation units; every other character is one unit that equals only itself.
struct DashStar;

fn kept(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '-' | '*')).collect()
}

impl Collator for DashStar {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        kept(a).cmp(&kept(b))
    }
    fn key(&self, s: &str) -> Vec<u8> {
        kept(s).into_bytes()
    }
    fn find(&self, text: &str, pattern: &str, from_end: bool) -> Option<Range<usize>> {
        let units: Vec<(usize, char)> = text.char_indices().filter(|(_, c)| !matches!(c, '-' | '*')).collect();
        let wanted: Vec<char> = kept(pattern).chars().collect();
        if wanted.is_empty() || wanted.len() > units.len() {
            return None;
        }
        let at = |s: &usize| units[*s..*s + wanted.len()].iter().map(|u| u.1).eq(wanted.iter().copied());
        let mut starts = 0..=units.len() - wanted.len();
        let s = if from_end { starts.rev().find(at) } else { starts.find(at) }?;
        let (last, c) = units[s + wanted.len() - 1];
        Some(units[s].0..last + c.len_utf8())
    }
}

/// A collator whose strings cannot be cut into collation units (as a numeric collation's cannot, for matching).
struct NoUnits;

impl Collator for NoUnits {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        a.cmp(b)
    }
    fn key(&self, s: &str) -> Vec<u8> {
        s.as_bytes().to_vec()
    }
    fn find(&self, _text: &str, _pattern: &str, _from_end: bool) -> Option<Range<usize>> {
        None
    }
    fn has_units(&self) -> bool {
        false
    }
}

#[test]
fn substring_matching_needs_collation_units() {
    let none = Collation::new("urn:no-units", Arc::new(NoUnits));
    assert_eq!(none.check_units().map_err(|e| e.code), Err("FOCH0004".to_owned()));
    assert!(dash_star().check_units().is_ok() && Collation::codepoint().check_units().is_ok());
}

fn dash_star() -> Collation {
    Collation::new(BLANKED, Arc::new(DashStar))
}

fn request(query: &str) -> Result<UcaRequest, String> {
    parse_uca_uri(&format!("{UCA}{query}")).expect("a UCA collation URI")
}

#[test]
fn uca_uri_defaults_and_keywords() {
    let defaults = UcaRequest {
        fallback: true,
        lang: None,
        version: None,
        strength: Strength::Tertiary,
        max_variable: MaxVariable::Punct,
        alternate: Alternate::NonIgnorable,
        backwards: false,
        normalization: false,
        case_level: false,
        case_first: None,
        numeric: false,
        reorder: Vec::new(),
    };
    assert_eq!(request(""), Ok(defaults.clone()));
    assert_eq!(request("?"), Ok(defaults.clone()));
    assert_eq!(UcaRequest::default(), defaults);
    let r = request("?lang=en;strength=primary").unwrap();
    assert_eq!((r.lang.as_deref(), r.strength), (Some("en"), Strength::Primary));
    for (value, strength) in [("1", Strength::Primary), ("2", Strength::Secondary), ("3", Strength::Tertiary), ("4", Strength::Quaternary), ("5", Strength::Identical), ("identical", Strength::Identical), ("quaternary", Strength::Quaternary)] {
        assert_eq!(request(&format!("?strength={value}")).unwrap().strength, strength, "{value}");
    }
    assert_eq!(request("?strength=primary;strength=secondary").unwrap().strength, Strength::Secondary); // the last wins
    assert!(request("?lang=en;").is_ok() && request("?lang=en;;strength=primary").is_ok());
    let r = request("?maxVariable=space;alternate=shifted;backwards=yes;normalization=yes;caseLevel=yes;caseFirst=lower;numeric=yes;version=16.0;fallback=no").unwrap();
    assert_eq!((r.max_variable, r.alternate, r.backwards, r.normalization, r.case_level), (MaxVariable::Space, Alternate::Shifted, true, true, true));
    assert_eq!((r.case_first, r.numeric, r.version.as_deref(), r.fallback), (Some(CaseFirst::Lower), true, Some("16.0"), false));
    assert_eq!(request("?alternate=blanked;caseFirst=upper").map(|r| (r.alternate, r.case_first)), Ok((Alternate::Blanked, Some(CaseFirst::Upper))));
    assert_eq!(request("?reorder=digit,Grek,Latn").unwrap().reorder, vec![ReorderCode::Digit, ReorderCode::Script("Grek".into()), ReorderCode::Script("Latn".into())]);
    assert_eq!(request("?reorder=space,punct,symbol,currency").unwrap().reorder, vec![ReorderCode::Space, ReorderCode::Punct, ReorderCode::Symbol, ReorderCode::Currency]);
    assert_eq!(request("?lang=en-US").unwrap().lang.as_deref(), Some("en-US"));
}

#[test]
fn uca_uri_unknowns() {
    // fallback=no: an unknown keyword or value is an error (FOCH0002 when resolved); otherwise it is ignored.
    for query in ["?fallback=no;keyword=unknown", "?fallback=no;strength=unknown", "?fallback=no;alternate=unknown", "?fallback=no;backwards=unknown", "?fallback=no;normalization=unknown", "?fallback=no;caseLevel=unknown", "?fallback=no;caseFirst=unknown", "?fallback=no;numeric=unknown", "?fallback=no;maxVariable=unknown", "?fallback=no;reorder=Z,digit", "?fallback=no;lang=e_n", "?fallback=no;hiraganaQuaternary=unknown", "?fallback=no;novalue", "?keyword=x;fallback=no"] {
        assert!(request(query).is_err(), "{query}");
    }
    assert_eq!(request("?keyword=unknown"), Ok(UcaRequest::default()));
    assert_eq!(request("?strength=unknown").unwrap().strength, Strength::Tertiary);
    assert_eq!(request("?strength=primary;strength=unknown").unwrap().strength, Strength::Primary);
    assert_eq!(request("?reorder=Z,digit").unwrap().reorder, Vec::new());
    assert!(request("?fallback=unknown").unwrap().fallback); // read as yes
    assert_eq!(parse_uca_uri("http://www.w3.org/2013/collation/UCAX"), None);
    assert_eq!(parse_uca_uri("http://www.w3.org/2013/collation/UCA#x"), None);
    assert_eq!(parse_uca_uri(CODEPOINT), None);
}

/// A provider that keeps what it was asked for and gives the HTML ASCII collation; version "bad" it cannot do.
#[derive(Default)]
struct Recorder(Mutex<Vec<UcaRequest>>);

impl UcaProvider for Recorder {
    fn open(&self, request: &UcaRequest) -> Result<Arc<dyn Collator>, String> {
        self.0.lock().unwrap().push(request.clone());
        if request.version.as_deref() == Some("bad") {
            return Err("no such version".into());
        }
        Ok(html_ascii_case_insensitive())
    }
    fn description(&self) -> String {
        "recorder".into()
    }
}

fn code(r: Result<Arc<Collation>, crate::core::error::XPathError>) -> String {
    match r {
        Ok(c) => format!("ok {}", c.uri()),
        Err(e) => e.code,
    }
}

#[test]
fn resolving_collation_uris() {
    let none = Collations::default();
    assert!(none.resolve(CODEPOINT).unwrap().is_codepoint());
    let html = none.resolve(HTML_ASCII_CASE_INSENSITIVE).unwrap();
    assert_eq!((html.uri(), html.compare("abc", "ABC")), (HTML_ASCII_CASE_INSENSITIVE, Ordering::Equal));
    assert_eq!(code(none.resolve("http://example.com/c")), "FOCH0002");
    // No UCA implementation: fallback=yes falls back (case-blind at primary and secondary), fallback=no fails.
    let secondary = none.resolve(&format!("{UCA}?strength=secondary")).unwrap();
    assert_eq!(secondary.compare("abc", "ABC"), Ordering::Equal);
    let tertiary = none.resolve(&format!("{UCA}?lang=en")).unwrap();
    assert_eq!((tertiary.compare("abc", "ABC"), tertiary.compare("a", "b")), (Ordering::Greater, Ordering::Less));
    assert_eq!(code(none.resolve(&format!("{UCA}?fallback=no"))), "FOCH0002");
    assert_eq!(code(none.resolve(&format!("{UCA}?fallback=no;keyword=x"))), "FOCH0002");
    // A provider is asked, with the whole request; what it cannot do fails only when fallback=no.
    let recorder = Arc::new(Recorder::default());
    let with = Collations { uca: Some(recorder.clone()), ..Collations::default() };
    let uri = format!("{UCA}?lang=de;strength=primary");
    assert_eq!(code(with.resolve(&uri)), format!("ok {uri}"));
    assert_eq!(recorder.0.lock().unwrap().last().map(|r| (r.lang.clone(), r.strength)), Some((Some("de".into()), Strength::Primary)));
    assert_eq!(code(with.resolve(&format!("{UCA}?version=bad;fallback=no"))), "FOCH0002");
    assert!(with.resolve(&format!("{UCA}?version=bad")).is_ok());
    // A collation the host names.
    let mut named = Collations::default();
    named.named.insert("urn:caseblind".into(), html_ascii_case_insensitive());
    assert_eq!(named.resolve("urn:caseblind").unwrap().compare("a", "A"), Ordering::Equal);
}

#[test]
fn html_ascii_case_insensitive_collation() {
    let html = Collation::new(HTML_ASCII_CASE_INSENSITIVE, html_ascii_case_insensitive());
    assert_eq!(html.compare("a", "A"), Ordering::Equal);
    assert_eq!(html.compare("a", "B"), Ordering::Less);
    assert_eq!(html.compare("[", "a"), Ordering::Less); // 0x5B before 0x61: A-Z became a-z first
    assert_eq!(html.compare("\u{130}", "i"), Ordering::Greater); // only ASCII letters fold
    assert_eq!(html.key("abc"), html.key("ABC"));
    assert_ne!(html.key("abc"), html.key("abd"));
    assert!(html.contains("ABC", "b"));
    assert_eq!(html.substring_after("aXbXc", "xb"), "Xc");
    assert_eq!(html.substring_before("aXbXc", "xb"), "a");
    assert!(html.starts_with("Abc", "aB"));
    assert!(html.ends_with("abC", "Bc"));
    assert!(!html.contains("abc", "d"));
}

#[test]
fn codepoint_collation() {
    let cp = Collation::codepoint();
    assert_eq!((cp.uri(), cp.is_codepoint()), (CODEPOINT, true));
    assert_eq!(cp.compare("a", "B"), Ordering::Greater);
    assert!(cp.key("\u{FFDC}") < cp.key("\u{186A0}")); // UTF-8's order is code point order
    // Section 5.5's codepoint examples.
    assert!(cp.contains("tattoo", "t") && !cp.contains("tattoo", "ttt") && cp.contains("", ""));
    assert!(cp.starts_with("tattoo", "tat") && !cp.starts_with("tattoo", "att") && cp.starts_with("", ""));
    assert!(cp.ends_with("tattoo", "tattoo") && !cp.ends_with("tattoo", "atto") && cp.ends_with("", ""));
    assert_eq!((cp.substring_before("tattoo", "attoo"), cp.substring_before("tattoo", "tatto"), cp.substring_before("", "")), ("t", "", ""));
    assert_eq!((cp.substring_after("tattoo", "tat"), cp.substring_after("tattoo", "tattoo"), cp.substring_after("", "")), ("too", "", ""));
}

#[test]
fn matching_with_ignorable_units() {
    // Review Focus 2: section 5.5's examples, "-" and "*" ignorable.
    let c = dash_star();
    assert!(c.contains("abcdefghi", "-d-e-f-"));
    assert!(c.contains("a*b*c*d*e*f*g*h*i*", "d-ef-"));
    assert!(c.contains("abcd***e---f*--*ghi", "def"));
    assert!(c.contains("", "--***-*---"));
    assert!(c.starts_with("abcdefghi", "-a-b-c-"));
    assert!(c.starts_with("a*b*c*d*e*f*g*h*i*", "a-bc-"));
    assert!(c.starts_with("abcd***e---f*--*ghi", "abcdef"));
    assert!(c.starts_with("", "--***-*---"));
    assert!(c.starts_with("-abcdefghi", "-abc"));
    assert!(c.ends_with("abcdefghi", "-g-h-i-"));
    assert!(c.ends_with("abcd***e---f*--*ghi", "defghi"));
    assert!(c.ends_with("", "--***-*---"));
    assert!(c.ends_with("abcdefghi", "ghi-"));
    assert!(!c.starts_with("xabc", "abc") && !c.ends_with("abcx", "abc"));
    assert_eq!(c.substring_before("abcdefghi", "--d-e-"), "abc");
    assert_eq!(c.substring_before("abc--d-e-fghi", "--d-e-"), "abc--");
    assert_eq!(c.substring_before("a*b*c*d*e*f*g*h*i*", "***cde"), "a*b*");
    assert_eq!(c.substring_before("Eureka!", "--***-*---"), "");
    assert_eq!(c.substring_after("abcdefghi", "--d-e-"), "fghi");
    assert_eq!(c.substring_after("abc--d-e-fghi", "--d-e-"), "-fghi");
    assert_eq!(c.substring_after("a*b*c*d*e*f*g*h*i*", "***cde***"), "*f*g*h*i*");
    assert_eq!(c.substring_after("Eureka!", "--***-*---"), "Eureka!");
    assert!(!c.contains("---", "a"));
    assert_eq!(c.substring_after("---", "a"), "");
}
