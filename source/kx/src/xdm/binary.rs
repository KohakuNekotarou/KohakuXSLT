//! xs:hexBinary and xs:base64Binary (XSD 1.1 Part 2 sections 3.3.15 and 3.3.16): their lexical forms, read from
//! text whose white space is already collapsed (both types' whiteSpace facet is collapse), and their canonical
//! forms. Reading and writing take time in proportion to the text.

const BASE64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// hexBinary: ([0-9a-fA-F]{2})*. None for any other text.
pub fn parse_hex_binary(text: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let digit = |b: u8| char::from(b).to_digit(16);
    pairs.iter().map(|&[high, low]| Some((digit(high)? << 4 | digit(low)?) as u8)).collect()
}

/// The canonical form: two upper-case hex digits an octet.
pub fn format_hex_binary(octets: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(octets.len() * 2);
    for &o in octets {
        out.push(char::from(DIGITS[usize::from(o >> 4)]));
        out.push(char::from(DIGITS[usize::from(o & 15)]));
    }
    out
}

fn base64_value(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// base64Binary, by the grammar of XSD 1.1 section 3.3.16.2: base64 characters, each followed by at most one space,
/// a multiple of four of them, '=' only in the last group of four (B16 before "=", B04 before "==", whose '=' may
/// have a space between them), no space at the end. None for any other text.
pub fn parse_base64_binary(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    // The characters other than spaces, each space allowed only after one of them and before another.
    let mut chars = Vec::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        if b == b' ' {
            let after_char = i > 0 && bytes[i - 1] != b' ';
            let before_char = bytes.get(i + 1).is_some_and(|&n| n != b' ');
            if !after_char || !before_char {
                return None;
            }
            continue;
        }
        chars.push(b);
    }
    if !chars.len().is_multiple_of(4) {
        return None;
    }
    let padding = chars.iter().rev().take_while(|&&c| c == b'=').count();
    if padding > 2 {
        return None;
    }
    let data = &chars[..chars.len() - padding];
    let mut values = Vec::with_capacity(data.len());
    for &c in data {
        values.push(base64_value(c)?); // also refuses an '=' before the end
    }
    // The last character before the padding carries no bits past the octets: B16 (its low 2 bits zero) before
    // "=", B04 (its low 4 bits zero) before "==".
    if let Some(&last) = values.last() {
        let spare = match padding {
            1 => last & 0b11,
            2 => last & 0b1111,
            _ => 0,
        };
        if spare != 0 {
            return None;
        }
    }
    let mut out = Vec::with_capacity(values.len() * 3 / 4);
    for group in values.chunks(4) {
        let v = group.iter().fold(0u32, |acc, &x| acc << 6 | u32::from(x)) << (6 * (4 - group.len()));
        let octets = [(v >> 16) as u8, (v >> 8) as u8, v as u8];
        out.extend_from_slice(&octets[..group.len() * 6 / 8]);
    }
    Some(out)
}

/// The canonical form: no white space, '=' padding the last group of four.
pub fn format_base64_binary(octets: &[u8]) -> String {
    let mut out = String::with_capacity(octets.len().div_ceil(3) * 4);
    for group in octets.chunks(3) {
        let v = group.iter().fold(0u32, |acc, &x| acc << 8 | u32::from(x)) << (8 * (3 - group.len()));
        let shown = group.len() + 1;
        for k in 0..4 {
            if k < shown {
                out.push(char::from(BASE64_ALPHABET[(v >> (18 - 6 * k) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}
