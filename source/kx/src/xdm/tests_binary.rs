//! The lexical and canonical forms of xs:hexBinary and xs:base64Binary (XSD 1.1 Part 2 sections 3.3.15 and
//! 3.3.16), on already collapsed text.

use super::binary::{format_base64_binary, format_hex_binary, parse_base64_binary, parse_hex_binary};

#[test]
fn binary_lexical_hex() {
    assert_eq!(parse_hex_binary("0FB7"), Some(vec![0x0F, 0xB7]));
    assert_eq!(parse_hex_binary("0fb7"), Some(vec![0x0F, 0xB7]));
    assert_eq!(parse_hex_binary(""), Some(vec![]));
    for bad in ["0FB", "0F B7", "0G", " 0F", "\u{FF10}\u{FF10}"] {
        assert_eq!(parse_hex_binary(bad), None, "{bad:?}");
    }
    assert_eq!(format_hex_binary(&[0x0F, 0xB7]), "0FB7");
    assert_eq!(format_hex_binary(&[]), "");
    assert_eq!(format_hex_binary(&[0, 0xAB, 0xFF]), "00ABFF");
}

#[test]
fn binary_lexical_base64() {
    assert_eq!(parse_base64_binary("AQID"), Some(vec![1, 2, 3]));
    assert_eq!(parse_base64_binary("AQ=="), Some(vec![1]));
    assert_eq!(parse_base64_binary("AP8="), Some(vec![0, 0xFF]));
    assert_eq!(parse_base64_binary(""), Some(vec![]));
    assert_eq!(parse_base64_binary("A Q I D"), Some(vec![1, 2, 3]));
    assert_eq!(parse_base64_binary("AQ = ="), Some(vec![1]));
    assert_eq!(parse_base64_binary("AP 8 ="), Some(vec![0, 0xFF]));
    // qt3 base64-115, collapsed: 47 octets, 01 to 2F (with 13 twice and no 1E).
    let expected: Vec<u8> = (1..=0x13).chain(0x13..=0x1D).chain(0x1F..=0x2F).collect();
    assert_eq!(expected.len(), 47);
    assert_eq!(
        parse_base64_binary("AQIDBAUG BwgJCgsM DQ4PEBES ExMUFRYX GBkaGxwdH yAhIiMkJ SYnKCkqK y w t L i 8 ="),
        Some(expected.clone())
    );
    assert_eq!(parse_base64_binary("AQIDBAUGBwgJCgsMDQ4PEBESExMUFRYXGBkaGxwdHyAhIiMkJSYnKCkqKywtLi8="), Some(expected));
    for bad in [
        "AQI",
        "AQ=I",
        "=AQI",
        "qrvM====",
        "gMA-",
        "AP9=",
        "Ay==",
        "\u{1D11E}\u{1D11E}\u{1D11E}\u{1D11E}",
        "AQ  ID",
        " AQID",
        "AQID ",
        "A===",
        "AQ=",
        "AQ=A",
        "AQ==AQID",
        "AQ== ",
    ] {
        assert_eq!(parse_base64_binary(bad), None, "{bad:?}");
    }
    assert_eq!(format_base64_binary(&[]), "");
    assert_eq!(format_base64_binary(&[0]), "AA==");
    assert_eq!(format_base64_binary(&[0, 0]), "AAA=");
    assert_eq!(format_base64_binary(&[0xAA, 0xBB, 0xCC]), "qrvM");
    assert_eq!(format_base64_binary(&[0xFF]), "/w==");
    assert_eq!(format_base64_binary(&[0x80, 0xC0]), "gMA=");
    assert_eq!(format_base64_binary(&[0xFB, 0xFF]), "+/8=");
}

#[test]
fn binary_round_trips() {
    let all: Vec<u8> = (0..=255).collect();
    for len in 0..=all.len() {
        let octets = &all[..len];
        assert_eq!(parse_base64_binary(&format_base64_binary(octets)).as_deref(), Some(octets));
        assert_eq!(parse_hex_binary(&format_hex_binary(octets)).as_deref(), Some(octets));
    }
}
