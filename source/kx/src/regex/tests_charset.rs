//! Sets of characters for the regular expressions (M2b Task 1): the operations, the General Categories and blocks
//! of the generated Unicode tables (XSD 1.1 sections G.4.2.2-G.4.2.3), the case variants the i flag adds (F&O 3.1
//! section 5.6.2) and the XML name characters of \i and \c (G.4.2.5).

use super::case::case_variants;
use super::charset::{CharSet, block, category, digit_chars, name_chars, name_start_chars, space_chars, word_chars};
use crate::core::xmlchars;

#[test]
fn charset_operations() {
    assert_eq!(CharSet::range('a', 'f').union(&CharSet::range('d', 'k')).ranges(), &[(0x61, 0x6B)]);
    assert_eq!(CharSet::range('a', 'c').union(&CharSet::range('d', 'e')).ranges(), &[(0x61, 0x65)]);
    assert_eq!(CharSet::range('z', 'a').ranges(), &[]);
    let not_a = CharSet::single('a').complement();
    assert_eq!(not_a.ranges(), &[(0, 0x60), (0x62, 0x10FFFF)]);
    assert!(not_a.contains('\u{0}') && not_a.contains('\u{10FFFF}') && !not_a.contains('a'));
    assert_eq!(CharSet::all().complement().ranges(), &[]);
    assert_eq!(CharSet::empty().complement().ranges(), &[(0, 0x10FFFF)]);
    let vowels = CharSet::single('a').union(&CharSet::single('e'));
    assert_eq!(CharSet::range('a', 'f').subtract(&vowels).ranges(), &[(0x62, 0x64), (0x66, 0x66)]);
    assert_eq!(CharSet::range('a', 'f').subtract(&CharSet::all()).ranges(), &[]);
    let set = CharSet::range('b', 'd').union(&CharSet::single('x'));
    for (c, inside) in [('a', false), ('b', true), ('c', true), ('d', true), ('e', false), ('x', true), ('y', false)] {
        assert_eq!(set.contains(c), inside, "{c}");
    }
}

#[test]
fn charset_categories() {
    let lu = category("Lu").unwrap();
    assert!(lu.contains('A') && lu.contains('\u{3A9}') && !lu.contains('a'));
    assert!(category("Nd").unwrap().contains('\u{663}'));
    assert!(category("L").unwrap().contains('\u{4E2D}') && !category("L").unwrap().contains('1'));
    let numbers = category("Nd").unwrap().union(&category("Nl").unwrap()).union(&category("No").unwrap());
    assert_eq!(category("N").unwrap(), numbers);
    let cn = category("Cn").unwrap();
    assert!(cn.contains('\u{378}') && !cn.contains('A') && !cn.contains('\u{E000}'));
    assert!(category("C").unwrap().contains('\u{378}') && category("C").unwrap().contains('\u{7}'));
    for name in ["Lx", "Cs", "Is", "", "LL", "l", "Lu "] {
        assert!(category(name).is_none(), "{name:?}");
    }
    let w = word_chars();
    assert!(!w.contains('_') && !w.contains(' ') && !w.contains('.') && w.contains('a') && w.contains('1') && w.contains('\u{4E2D}'));
    let s = space_chars();
    assert!(s.contains(' ') && s.contains('\t') && s.contains('\n') && s.contains('\r') && !s.contains('\u{A0}') && !s.contains('\u{C}'));
    assert!(digit_chars().contains('7') && digit_chars().contains('\u{663}') && !digit_chars().contains('\u{2155}'));
}

#[test]
fn charset_blocks() {
    assert_eq!(block("BasicLatin").unwrap().ranges(), &[(0, 0x7F)]);
    assert_eq!(block("Latin-1Supplement").unwrap().ranges(), &[(0x80, 0xFF)]);
    assert_eq!(block("Greek").unwrap(), block("GreekandCoptic").unwrap());
    assert_eq!(block("CombiningMarksforSymbols").unwrap(), block("CombiningDiacriticalMarksforSymbols").unwrap());
    let private = block("PrivateUse").unwrap();
    assert!(private.contains('\u{E000}') && private.contains('\u{F0000}') && private.contains('\u{100000}') && !private.contains('\u{F900}'));
    let specials = block("Specials").unwrap();
    assert!(specials.contains('\u{FFF0}') && !specials.contains('\u{FEFF}'));
    for name in ["basiclatin", "BadBlockName", "Basic Latin", "IsBasicLatin", ""] {
        assert!(block(name).is_none(), "{name:?}");
    }
}

#[test]
fn charset_case_variants() {
    assert_eq!(case_variants('k'), &['K', '\u{212A}']);
    assert_eq!(case_variants('K'), &['k', '\u{212A}']);
    assert_eq!(case_variants('S'), &['s', '\u{17F}']);
    let i = case_variants('I');
    assert!(i.contains(&'i') && i.contains(&'\u{131}') && !i.contains(&'\u{130}'));
    // Upper-cased, sharp s is "SS": a character whose upper case is "SS" too is a variant (U+1DF95, Unicode 17).
    assert!(case_variants('\u{DF}').contains(&'\u{1E9E}') && !case_variants('\u{DF}').contains(&'s'));
    assert_eq!(case_variants('1'), &[]);
    let closed = CharSet::range('A', 'Z').case_closure();
    assert!(closed.contains('a') && closed.contains('z') && closed.contains('\u{17F}') && closed.contains('\u{212A}') && !closed.contains('1'));
    assert_eq!(CharSet::range('0', '9').case_closure(), CharSet::range('0', '9'));
}

#[test]
fn charset_name_chars() {
    let (start, name) = (name_start_chars(), name_chars());
    for c in (0..=0x10FFFF_u32).filter_map(char::from_u32) {
        assert_eq!(start.contains(c), xmlchars::is_name_start_char(c), "{:04X}", c as u32);
        assert_eq!(name.contains(c), xmlchars::is_name_char(c), "{:04X}", c as u32);
    }
}
