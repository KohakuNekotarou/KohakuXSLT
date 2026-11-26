//! The only code of Kohaku XSLT that calls the Windows API: decoding the legacy encodings XML documents in Japan
//! often use (Shift_JIS, EUC-JP) and others through the system's code pages, the machine's timezone, and InDesign's
//! ICU for the Unicode Collation Algorithm (icu). Every unsafe block says why it is sound.

pub mod icu;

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

/// TIME_ZONE_INFORMATION as timezoneapi.h lays it out: biases in minutes, UTC = local time + bias (+ the standard or
/// daylight bias in effect). The names and dates (SYSTEMTIME, eight WORDs) are not read.
#[repr(C)]
struct TimeZoneInformation {
    bias: i32,
    _standard_name: [u16; 32],
    _standard_date: [u16; 8],
    standard_bias: i32,
    _daylight_name: [u16; 32],
    _daylight_date: [u16; 8],
    daylight_bias: i32,
}

const TIME_ZONE_ID_STANDARD: u32 = 1;
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
const TIME_ZONE_ID_INVALID: u32 = 0xFFFF_FFFF;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(code_page: u32, flags: u32, multi_byte: *const u8, multi_byte_len: i32, wide: *mut u16, wide_len: i32) -> i32;
    fn GetTimeZoneInformation(information: *mut TimeZoneInformation) -> u32;
}

/// The machine's offset from UTC now, in minutes east of it (540 in Japan), daylight saving time counted while it is
/// in effect: the implicit timezone a host gives XPath. 0 (UTC) when Windows cannot say, or says something past
/// +-14:00, which XPath has no timezone for.
pub fn local_timezone_minutes() -> i16 {
    let mut information = TimeZoneInformation {
        bias: 0,
        _standard_name: [0; 32],
        _standard_date: [0; 8],
        standard_bias: 0,
        _daylight_name: [0; 32],
        _daylight_date: [0; 8],
        daylight_bias: 0,
    };
    // SAFETY: information is a writable TIME_ZONE_INFORMATION laid out as the C declaration (repr(C), 172 bytes).
    let id = unsafe { GetTimeZoneInformation(&mut information) };
    let in_effect = match id {
        TIME_ZONE_ID_INVALID => return 0,
        TIME_ZONE_ID_STANDARD => information.standard_bias,
        TIME_ZONE_ID_DAYLIGHT => information.daylight_bias,
        // TIME_ZONE_ID_UNKNOWN: a timezone without daylight saving time, the bias alone.
        _ => 0,
    };
    let minutes = -(i64::from(information.bias) + i64::from(in_effect));
    i16::try_from(minutes).ok().filter(|m| m.abs() <= 840).unwrap_or(0)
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

    #[test]
    fn local_timezone_is_a_timezone() {
        // The size of TIME_ZONE_INFORMATION in timezoneapi.h: 4 + 64 + 16 + 4 + 64 + 16 + 4 bytes, no padding.
        assert_eq!(std::mem::size_of::<TimeZoneInformation>(), 172);
        // Every timezone in use is a whole number of quarter hours within +-14:00.
        let minutes = local_timezone_minutes();
        assert!(minutes.abs() <= 840 && minutes % 15 == 0, "{minutes}");
    }
}
