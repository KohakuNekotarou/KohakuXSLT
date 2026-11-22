//! The only code of Kohaku XSLT that calls the Windows API: decoding the legacy encodings XML documents in Japan
//! often use (Shift_JIS, EUC-JP) and others through the system's code pages. Every unsafe block says why it is sound.

/// The code pages of the encoding names this decodes (names in lower case).
const CODE_PAGES: [(&str, u32); 34] = [
    ("shift_jis", 932),
    ("shift-jis", 932),
    ("sjis", 932),
    ("windows-31j", 932),
    ("cp932", 932),
    ("ms932", 932),
    ("x-sjis", 932),
    ("euc-jp", 20932),
    ("x-euc-jp", 20932),
    ("iso-2022-jp", 50220),
    ("windows-1250", 1250),
    ("windows-1251", 1251),
    ("windows-1252", 1252),
    ("windows-1253", 1253),
    ("windows-1254", 1254),
    ("windows-1255", 1255),
    ("windows-1256", 1256),
    ("windows-1257", 1257),
    ("windows-1258", 1258),
    ("iso-8859-2", 28592),
    ("iso-8859-3", 28593),
    ("iso-8859-4", 28594),
    ("iso-8859-5", 28595),
    ("iso-8859-6", 28596),
    ("iso-8859-7", 28597),
    ("iso-8859-8", 28598),
    ("iso-8859-9", 28599),
    ("iso-8859-15", 28605),
    ("gbk", 936),
    ("gb2312", 936),
    ("big5", 950),
    ("euc-kr", 949),
    ("koi8-r", 20866),
    ("koi8-u", 21866),
];

const MB_ERR_INVALID_CHARS: u32 = 0x0000_0008;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(code_page: u32, flags: u32, multi_byte: *const u8, multi_byte_len: i32, wide: *mut u16, wide_len: i32) -> i32;
}

/// MultiByteToWideChar refuses MB_ERR_INVALID_CHARS for these code pages (its documentation lists them).
fn takes_no_flags(code_page: u32) -> bool {
    code_page == 42 || (50220..=50229).contains(&code_page) || code_page == 52936 || code_page == 54936 || (57002..=57011).contains(&code_page) || code_page == 65000
}

/// `bytes` in the encoding `encoding_name` names, as UTF-8; nothing when the name is not one of the code pages
/// above or the bytes are not valid in it.
pub fn decode_code_page(encoding_name: &str, bytes: &[u8]) -> Option<String> {
    let name = encoding_name.to_ascii_lowercase();
    let code_page = CODE_PAGES.iter().find(|(n, _)| *n == name)?.1;
    if bytes.is_empty() {
        return Some(String::new());
    }
    let length = i32::try_from(bytes.len()).ok()?;
    let flags = if takes_no_flags(code_page) { 0 } else { MB_ERR_INVALID_CHARS };
    // SAFETY: bytes points to length readable bytes; a null output with length 0 asks only for the size.
    let units = unsafe { MultiByteToWideChar(code_page, flags, bytes.as_ptr(), length, std::ptr::null_mut(), 0) };
    if units <= 0 {
        return None;
    }
    let mut wide = vec![0u16; usize::try_from(units).ok()?];
    // SAFETY: wide holds units writable u16s, the size the first call reported for the same input.
    let written = unsafe { MultiByteToWideChar(code_page, flags, bytes.as_ptr(), length, wide.as_mut_ptr(), units) };
    if written != units {
        return None;
    }
    String::from_utf16(&wide).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIHON: &str = "\u{65E5}\u{672C}";

    #[test]
    fn decodes_shift_jis_and_euc_jp() {
        assert_eq!(decode_code_page("Shift_JIS", b"\x93\xFA\x96\x7B").as_deref(), Some(NIHON));
        assert_eq!(decode_code_page("EUC-JP", b"\xC6\xFC\xCB\xDC").as_deref(), Some(NIHON));
        assert_eq!(decode_code_page("x-unknown", b"abc"), None);
        assert_eq!(decode_code_page("shift_jis", b"\x93"), None); // a lead byte with nothing after it
        assert_eq!(decode_code_page("shift_jis", b"").as_deref(), Some(""));
    }
}
