//! The EXPath Binary 1.0 functions (bin:). The expectations are the specification's examples; the EXPath
//! test sets (expath-binary, expath-binary2) run through kxtest's qt3run.

use super::context::Limits;
use super::expath::BIN_NAMESPACE;
use super::test_helpers::{EvalSetup, run_with};
use crate::core::integer::Integer;

fn bin(expression: &str) -> String {
    run_with(expression, &EvalSetup { namespaces: vec![("bin".into(), BIN_NAMESPACE.into())], ..EvalSetup::default() })
}

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(bin(expression), *expected, "{expression}");
    }
}

#[test]
fn constants_and_conversions() {
    check(&[
        ("bin:hex('11223F4E')", "base64Binary ESI/Tg=="),
        ("bin:hex('1223F4E')", "base64Binary ASI/Tg=="),
        ("bin:hex('')", "base64Binary "),
        ("bin:hex(())", "()"),
        ("bin:hex('1G')", "non-numeric-character"),
        ("bin:bin('1101000111010101')", "base64Binary 0dU="),
        ("bin:bin('1000111010101')", "base64Binary EdU="),
        ("bin:bin('2')", "non-numeric-character"),
        ("bin:octal('11223047')", "base64Binary JSYn"),
        ("bin:octal('8')", "non-numeric-character"),
        ("bin:to-octets(bin:hex('0102ff'))", "integer 1, integer 2, integer 255"),
        ("bin:from-octets((1, 2, 255))", "base64Binary AQL/"),
        ("bin:from-octets(256)", "octet-out-of-range"),
        ("bin:length(bin:hex('010203'))", "integer 3"),
    ]);
}

#[test]
fn parts_and_joins() {
    check(&[
        ("bin:part(bin:hex('0102030405'), 1, 2)", "base64Binary AgM="),
        ("bin:part(bin:hex('0102030405'), 3)", "base64Binary BAU="),
        ("bin:part(bin:hex('0102'), 3)", "index-out-of-range"),
        ("bin:part(bin:hex('0102'), 1, 5)", "index-out-of-range"),
        ("bin:part(bin:hex('0102'), 0, -1)", "negative-size"),
        ("bin:join((bin:hex('01'), bin:hex('0203')))", "base64Binary AQID"),
        ("bin:join(())", "base64Binary "),
        ("bin:insert-before(bin:hex('0104'), 1, bin:hex('0203'))", "base64Binary AQIDBA=="),
        ("bin:pad-left(bin:hex('01'), 2)", "base64Binary AAAB"),
        ("bin:pad-right(bin:hex('01'), 2, 255)", "base64Binary Af//"),
        ("bin:pad-left(bin:hex('01'), -1)", "negative-size"),
        ("bin:find(bin:hex('0102030203'), 0, bin:hex('0203'))", "integer 1"),
        ("bin:find(bin:hex('0102030203'), 2, bin:hex('0203'))", "integer 3"),
        ("bin:find(bin:hex('01'), 0, bin:hex('02'))", "()"),
    ]);
}

#[test]
fn text_decoding_and_encoding() {
    check(&[
        ("bin:decode-string(bin:hex('414243'))", "string \"ABC\""),
        ("bin:decode-string(bin:hex('414243'), 'utf-8', 1, 1)", "string \"B\""),
        ("bin:decode-string(bin:hex('C3'))", "conversion-error"),
        ("bin:decode-string(bin:hex('41'), 'no-such-encoding')", "unknown-encoding"),
        ("bin:encode-string('AB')", "base64Binary QUI="),
        ("bin:encode-string('A', 'utf-16')", "base64Binary /v8AQQ=="),
        ("bin:encode-string(codepoints-to-string(12354), 'us-ascii')", "conversion-error"),
    ]);
}

#[test]
fn packing_and_unpacking_numbers() {
    check(&[
        ("bin:pack-integer(1, 2)", "base64Binary AAE="),
        ("bin:pack-integer(1, 2, 'little-endian')", "base64Binary AQA="),
        ("bin:pack-integer(-2, 2)", "base64Binary //4="),
        ("bin:pack-integer(256, 1)", "base64Binary AA=="),
        ("bin:unpack-integer(bin:hex('fffe'), 0, 2)", "integer -2"),
        ("bin:unpack-unsigned-integer(bin:hex('fffe'), 0, 2)", "integer 65534"),
        ("bin:unpack-unsigned-integer(bin:hex('fffe'), 0, 2, 'LE')", "integer 65279"),
        (
            "bin:unpack-unsigned-integer(bin:hex('ffffffffffffffffff'), 0, 9)",
            "integer 4722366482869645213695",
        ),
        ("bin:pack-double(1)", "base64Binary P/AAAAAAAAA="),
        ("bin:unpack-double(bin:pack-double(1.5), 0)", "double 1.5"),
        ("bin:unpack-float(bin:pack-float(xs:float(0.5), 'LE'), 0, 'least-significant-first')", "float 0.5"),
        ("bin:pack-integer(1, 2, 'middle-endian')", "unknown-significance-order"),
    ]);
}

#[test]
fn bitwise_operations() {
    check(&[
        ("bin:or(bin:hex('0f'), bin:hex('f0'))", "base64Binary /w=="),
        ("bin:xor(bin:hex('ff'), bin:hex('0f'))", "base64Binary 8A=="),
        ("bin:and(bin:hex('ff'), bin:hex('0f'))", "base64Binary Dw=="),
        ("bin:and(bin:hex('ff'), bin:hex('0f0f'))", "differing-length-arguments"),
        ("bin:not(bin:hex('0f'))", "base64Binary 8A=="),
        ("bin:shift(bin:hex('000001'), 9)", "base64Binary AAIA"),
        ("bin:shift(bin:hex('800000'), -9)", "base64Binary AEAA"),
        ("bin:shift(bin:hex('01'), 8)", "base64Binary AA=="),
    ]);
}

#[test]
fn errors_carry_the_binary_namespace() {
    // run_with reports the local code only; the namespace is checked through xsl:try's tests and qt3run.
    let sc = {
        let mut sc = super::context::StaticContext::default();
        sc.namespaces.insert("bin".into(), BIN_NAMESPACE.into());
        sc
    };
    let compiled = super::compiler::compile_xpath("bin:part(bin:hex('01'), 5)", &sc).expect("compiles");
    let mut dc = super::context::DynamicContext::default();
    let e = super::compiler::evaluate(&compiled, &mut dc).expect_err("raises");
    assert_eq!(e.code, "index-out-of-range");
    assert_eq!(e.code_namespace.as_deref(), Some(BIN_NAMESPACE));
}

#[test]
fn results_count_against_the_byte_limit() {
    let setup = EvalSetup {
        namespaces: vec![("bin".into(), BIN_NAMESPACE.into())],
        limits: Limits { max_bytes: 4096, ..Limits::default() },
        ..EvalSetup::default()
    };
    assert_eq!(run_with("bin:pad-left(bin:hex('01'), 100000)", &setup), "KXLM0003");
    assert_eq!(run_with("bin:length(bin:pad-left(bin:hex('01'), 100))", &setup), "integer 101");
}

#[test]
fn integer_bytes_round_trip() {
    for value in ["0", "1", "-1", "255", "-256", "4294967296", "-4294967297", "18446744073709551615"] {
        let n = Integer::parse(value).expect("integer");
        let bytes = n.to_twos_complement_le(12);
        assert_eq!(Integer::from_signed_le_bytes(&bytes).to_string(), value, "{value}");
    }
    assert_eq!(Integer::from_unsigned_le_bytes(&[0xff, 0xff]).to_string(), "65535");
    assert_eq!(Integer::from_signed_le_bytes(&[0xff, 0xff]).to_string(), "-1");
    assert_eq!(Integer::from_unsigned_le_bytes(&[]).to_string(), "0");
    // Too few bytes keep the low ones.
    let n = Integer::parse("256").expect("integer");
    assert_eq!(n.to_twos_complement_le(1), vec![0]);
}
