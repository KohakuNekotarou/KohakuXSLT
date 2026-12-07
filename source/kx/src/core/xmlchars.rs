//! The character classes of XML 1.0 (Fifth Edition), XML 1.1 and Namespaces in XML.

/// Char: #x9 | #xA | #xD | [#x20-#xD7FF] | [#xE000-#xFFFD] | [#x10000-#x10FFFF] (a `char` is never a surrogate).
pub fn is_char(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// S: #x20 | #x9 | #xD | #xA
pub fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// XML 1.1 Char: [#x1-#xD7FF] | [#xE000-#xFFFD] | [#x10000-#x10FFFF].
pub fn is_char11(c: char) -> bool {
    matches!(c, '\u{1}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// The version of XML whose Char production says which characters a string may hold (XSLT 3.0 section 4.1): asked by
/// what makes a string out of code points - fn:codepoints-to-string, the JSON functions, fn:unparsed-text. A tree
/// read from an XML 1.1 document holds XML 1.1's characters whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum XmlVersion {
    #[default]
    V1_0,
    V1_1,
}

impl XmlVersion {
    /// Whether c is a character of this version of XML.
    pub fn permits(self, c: char) -> bool {
        match self {
            XmlVersion::V1_0 => is_char(c),
            XmlVersion::V1_1 => is_char11(c),
        }
    }
}

/// XML 1.1 RestrictedChar: [#x1-#x8] | [#xB-#xC] | [#xE-#x1F] | [#x7F-#x84] | [#x86-#x9F] - one may only be written as
/// a character reference.
pub fn is_restricted_char11(c: char) -> bool {
    matches!(c, '\u{1}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{7F}'..='\u{84}' | '\u{86}'..='\u{9F}')
}

/// NameStartChar (production [4]).
pub fn is_name_start_char(c: char) -> bool {
    matches!(c,
        ':' | 'A'..='Z' | '_' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}'
        | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}

/// NameChar (production [4a]).
pub fn is_name_char(c: char) -> bool {
    is_name_start_char(c) || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

fn is_name_with(s: &str, allow_colon: bool) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) if is_name_start_char(first) && (allow_colon || first != ':') => {
            chars.all(|c| is_name_char(c) && (allow_colon || c != ':'))
        }
        _ => false,
    }
}

/// Name (production [5]).
pub fn is_name(s: &str) -> bool {
    is_name_with(s, true)
}

/// NCName: a Name with no ':'.
pub fn is_ncname(s: &str) -> bool {
    is_name_with(s, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(cp: u32) -> char {
        char::from_u32(cp).unwrap()
    }

    #[test]
    fn xmlchars_name_rules() {
        assert!(!is_ncname("a:b"));
        assert!(is_name("a:b"));
        assert!(is_ncname("\u{65E5}\u{672C}"));
        assert!(is_ncname("_x-1.y"));
        assert!(!is_ncname("1x"));
        assert!(!is_ncname(""));
        assert!(!is_name_start_char('-'));
        assert!(is_name_char('-'));
        assert!(is_name_char(ch(0xB7)));
        assert!(!is_name_start_char(ch(0xB7)));
        assert!(!is_name_start_char(ch(0xD7)));
        assert!(is_name_start_char(ch(0x10000)));
    }

    #[test]
    fn xmlchars_char_and_whitespace() {
        assert!(!is_char(ch(0xFFFE)));
        assert!(!is_char(ch(0x1)));
        assert!(is_char(ch(0x9)));
        assert!(is_char(ch(0x10FFFF)));
        assert!(is_whitespace(ch(0xD)));
        assert!(!is_whitespace(ch(0xA0)));
    }

    #[test]
    fn xmlchars11_char_and_restricted() {
        assert!(is_char11(ch(0x1)));
        assert!(!is_char11(ch(0x0)));
        assert!(is_char11(ch(0x85)));
        assert!(!is_char11(ch(0xFFFE)));
        assert!(is_restricted_char11(ch(0x1)));
        assert!(!is_restricted_char11(ch(0x9)));
        assert!(!is_restricted_char11(ch(0xA)));
        assert!(is_restricted_char11(ch(0xB)));
        assert!(!is_restricted_char11(ch(0xD)));
        assert!(is_restricted_char11(ch(0x7F)));
        assert!(!is_restricted_char11(ch(0x85)));
        assert!(is_restricted_char11(ch(0x9F)));
        assert!(!is_restricted_char11(ch(0xA0)));
    }
}
