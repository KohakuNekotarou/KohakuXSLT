//! xs:hexBinary and xs:base64Binary from XPath (M2d): constructor functions and casts (F&O 3.1 section 19.1.6),
//! comparison (section 11.1), map keys (section 17.1.1) and the functions on sequences. The expectations are the
//! specifications' and qt3tests' (xs/base64Binary.xml, op/hexBinary-*.xml, op/base64Binary-*.xml).

use std::time::{Duration, Instant};

use super::test_helpers::run;

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(run(expression), *expected, "{expression}");
    }
}

const OCTETS_47_HEX: &str = "0102030405060708090A0B0C0D0E0F10111213131415161718191A1B1C1D1F202122232425262728292A2B2C2D2E2F";
const OCTETS_47_BASE64: &str = "AQIDBAUGBwgJCgsMDQ4PEBESExMUFRYXGBkaGxwdHyAhIiMkJSYnKCkqKywtLi8=";

#[test]
fn binary_casts() {
    let to_base64 = format!("string(xs:base64Binary(xs:hexBinary('{OCTETS_47_HEX}')))");
    let to_hex = format!("string(xs:hexBinary(xs:base64Binary('{OCTETS_47_BASE64}')))");
    let expected_base64 = format!("string \"{OCTETS_47_BASE64}\"");
    let expected_hex = format!("string \"{OCTETS_47_HEX}\"");
    let spaced = "string(xs:hexBinary(xs:base64Binary(' AQIDBAUG BwgJCgsM DQ4PEBES ExMUFRYX \n GBkaGxwdH yAhIiMkJ SYnKCkqK y w t L i 8 = ')))";
    check(&[
        (r#"string(xs:base64Binary(xs:hexBinary("")))"#, r#"string """#),
        (r#"string(xs:base64Binary(xs:hexBinary("00")))"#, r#"string "AA==""#),
        (r#"string(xs:base64Binary(xs:hexBinary("ff")))"#, r#"string "/w==""#),
        (r#"string(xs:base64Binary(xs:hexBinary("80c0")))"#, r#"string "gMA=""#),
        (r#"string(xs:base64Binary(xs:hexBinary("01020304050607")))"#, r#"string "AQIDBAUGBw==""#),
        (to_base64.as_str(), expected_base64.as_str()),
        (r#"string(xs:hexBinary(xs:base64Binary("/w==")))"#, r#"string "FF""#),
        (r#"string(xs:hexBinary(xs:base64Binary("gMA=")))"#, r#"string "80C0""#),
        (r#"string(xs:hexBinary(xs:base64Binary("qrvM")))"#, r#"string "AABBCC""#),
        (to_hex.as_str(), expected_hex.as_str()),
        // qt3 base64-115: white space collapsed first.
        (spaced, expected_hex.as_str()),
        ("xs:base64Binary('AQ&#xa;ID')", "FORG0001"),
        (r#"xs:base64Binary("AQI")"#, "FORG0001"),
        (r#"xs:base64Binary("AQ=I")"#, "FORG0001"),
        (r#"xs:base64Binary("=AQI")"#, "FORG0001"),
        (r#"xs:base64Binary("qrvM====")"#, "FORG0001"),
        (r#"xs:base64Binary("gMA-")"#, "FORG0001"),
        (r#"xs:base64Binary("AP9=")"#, "FORG0001"),
        (r#"xs:base64Binary("Ay==")"#, "FORG0001"),
        ("xs:base64Binary(codepoints-to-string((119070, 119070, 119070, 119070)))", "FORG0001"),
        ("codepoints-to-string((119070, 119070, 119070, 119070)) castable as xs:base64Binary", "boolean false"),
        ("count(xs:base64Binary(()))", "integer 0"),
        (r#"xs:hexBinary(" 0fb7 ")"#, "hexBinary 0FB7"),
        (r#"xs:hexBinary(xs:untypedAtomic("0a"))"#, "hexBinary 0A"),
        ("xs:hexBinary(1)", "XPTY0004"),
        (r#"xs:integer(xs:hexBinary("01"))"#, "XPTY0004"),
        (r#"xs:hexBinary("01") cast as xs:untypedAtomic"#, r#"untypedAtomic "01""#),
        (r#"xs:hexBinary("01") instance of xs:anyAtomicType"#, "boolean true"),
        (r#"xs:hexBinary("01") instance of xs:base64Binary"#, "boolean false"),
        (r#"xs:hexBinary(xs:token("0A"))"#, "hexBinary 0A"),
        (r#"xs:base64Binary("AQID")"#, "base64Binary AQID"),
        (r#"xs:hexBinary("0FB7") cast as xs:base64Binary"#, "base64Binary D7c="),
        (r#"xs:hexBinary("0FB7") castable as xs:base64Binary"#, "boolean true"),
        ("1 castable as xs:hexBinary", "boolean false"),
    ]);
}

#[test]
fn binary_compare() {
    check(&[
        (r#"xs:hexBinary("0a") eq xs:hexBinary("0A")"#, "boolean true"),
        (r#"xs:hexBinary("00") lt xs:hexBinary("0000")"#, "boolean true"),
        (r#"xs:hexBinary("") lt xs:hexBinary("00")"#, "boolean true"),
        (r#"xs:hexBinary("FF") gt xs:hexBinary("00FF")"#, "boolean true"),
        (r#"xs:hexBinary("0102") le xs:hexBinary("0102")"#, "boolean true"),
        (r#"xs:hexBinary("0102") ne xs:hexBinary("0102")"#, "boolean false"),
        (r#"xs:hexBinary("0102") ge xs:hexBinary("0103")"#, "boolean false"),
        (r#"xs:base64Binary("AQ==") lt xs:base64Binary("Ag==")"#, "boolean true"),
        (r#"xs:hexBinary("01") eq xs:base64Binary("AQ==")"#, "XPTY0004"),
        (r#"xs:hexBinary("01") lt 1"#, "XPTY0004"),
        (r#"xs:hexBinary("01") = xs:untypedAtomic("01")"#, "boolean true"),
        (r#"xs:base64Binary("AQ==") = xs:untypedAtomic(" AQ== ")"#, "boolean true"),
        (r#"boolean(xs:hexBinary("01"))"#, "FORG0006"),
    ]);
}

#[test]
fn binary_keys_and_collections() {
    check(&[
        (r#"map:size(map{xs:hexBinary("01"): 1, xs:base64Binary("AQ=="): 2})"#, "integer 2"),
        (r#"map{xs:hexBinary("0a"): 1, xs:hexBinary("0A"): 2}"#, "XQDY0137"),
        (r#"map:get(map{xs:hexBinary("01"): "x"}, xs:hexBinary("01"))"#, r#"string "x""#),
        (r#"deep-equal(xs:hexBinary("01"), xs:base64Binary("AQ=="))"#, "boolean false"),
        (r#"deep-equal(xs:hexBinary("01"), xs:hexBinary("01"))"#, "boolean true"),
        (r#"count(distinct-values((xs:hexBinary("01"), xs:base64Binary("AQ=="), xs:hexBinary("01"))))"#, "integer 2"),
        (r#"index-of((xs:hexBinary("01"), xs:hexBinary("02")), xs:hexBinary("02"))"#, "integer 2"),
        (r#"max((xs:hexBinary("01"), xs:hexBinary("0A")))"#, "hexBinary 0A"),
        (r#"min((xs:hexBinary("01"), xs:hexBinary("0A")))"#, "hexBinary 01"),
        (r#"max((xs:hexBinary("01"), xs:base64Binary("AQ==")))"#, "FORG0006"),
    ]);
}

#[test]
fn binary_long_inputs() {
    let started = Instant::now();
    check(&[
        ("string-length(string(xs:hexBinary(string-join((1 to 500000) ! 'ab'))))", "integer 1000000"),
        ("string-length(string(xs:base64Binary(xs:hexBinary(string-join((1 to 300000) ! 'ab')))))", "integer 400000"),
        ("string-length(string(xs:base64Binary(string-join((1 to 100000) ! 'A Q I D', ' '))))", "integer 400000"),
        ("xs:hexBinary(string-join((1 to 500000) ! 'ab') || 'a')", "FORG0001"),
    ]);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
