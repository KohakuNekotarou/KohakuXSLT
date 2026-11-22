//! UTF-8, the library's one internal encoding. A `str` is always valid UTF-8; these helpers are for bytes not yet
//! known to be, and for counting as XPath does: in code points, never in bytes.

/// The character that starts at byte offset `pos` of `bytes` and the number of bytes it takes; nothing for a
/// malformed sequence (a stray continuation byte, a truncated sequence, an overlong form, a surrogate, a value above
/// U+10FFFF - the rules of the Unicode Standard's Table 3-7, which `std::str::from_utf8` applies).
pub fn decode(bytes: &[u8], pos: usize) -> Option<(char, usize)> {
    let rest = bytes.get(pos..)?;
    let head = &rest[..rest.len().min(4)];
    let valid = match std::str::from_utf8(head) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&head[..e.valid_up_to()]).ok()?,
    };
    let c = valid.chars().next()?;
    Some((c, c.len_utf8()))
}

/// Whether the whole of `bytes` is well-formed UTF-8.
pub fn is_valid(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok()
}

/// The number of code points in `s`.
pub fn count_codepoints(s: &str) -> usize {
    s.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_roundtrips_all_planes() {
        let mut mismatches = 0;
        for cp in 0..=0x10FFFFu32 {
            let Some(c) = char::from_u32(cp) else { continue };
            let mut buffer = [0u8; 4];
            let s = c.encode_utf8(&mut buffer);
            if decode(s.as_bytes(), 0) != Some((c, s.len())) {
                mismatches += 1;
            }
        }
        assert_eq!(mismatches, 0);
    }

    #[test]
    fn utf8_rejects_overlong_and_surrogates() {
        let bad: [&[u8]; 7] = [b"\xC0\xAF", b"\xE0\x80\xAF", b"\xED\xA0\x80", b"\xF4\x90\x80\x80", b"\x80", b"\xE6\x97", b"\xFF"];
        for b in bad {
            assert_eq!(decode(b, 0), None, "{b:?}");
            assert!(!is_valid(b), "{b:?}");
        }
    }

    #[test]
    fn utf8_counts_codepoints() {
        // "a", U+65E5 (3 bytes), U+1F600 (4 bytes)
        assert_eq!(count_codepoints("a\u{65E5}\u{1F600}"), 3);
        assert_eq!(count_codepoints(""), 0);
        assert!(is_valid("a\u{65E5}\u{1F600}".as_bytes()));
    }

    #[test]
    fn utf8_decodes_after_the_start() {
        let s = "a\u{65E5}b".as_bytes();
        assert_eq!(decode(s, 1), Some(('\u{65E5}', 3)));
        assert_eq!(decode(s, 4), Some(('b', 1)));
        assert_eq!(decode(s, 2), None); // inside a sequence
        assert_eq!(decode(s, 5), None); // past the end
    }
}
