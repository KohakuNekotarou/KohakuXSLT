//! Unicode normalization (UAX #15): the four normalization forms and the fully-normalized form F&O 3.1 section
//! 5.4.6 defines. A string is decomposed (the tables' full mappings; Hangul syllables by arithmetic), its marks put
//! in canonical order (a stable sort of each run of characters whose combining class is not 0), and - for NFC and
//! NFKC - composed again by the canonical composition algorithm. The work is in proportion to the length of the
//! string (n log n for one long run of marks), and nothing recurses.

use std::cmp::Ordering;

use super::normalization_tables::{CANONICAL, CCC, COMPATIBILITY, COMPOSING_SECONDS, COMPOSITIONS};

/// A normalization form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Nfc,
    Nfd,
    Nfkc,
    Nfkd,
    /// NFC of the string, a space put before it when it starts with a composing character (F&O 3.1 section 5.4.6).
    FullyNormalized,
}

// The Hangul syllables' arithmetic (the Unicode Standard section 3.12).
const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

/// The character a table holds (every value in the generated tables is one).
fn char_of(cp: u32) -> char {
    char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The canonical combining class of c (0 for the characters the table does not list).
pub fn canonical_combining_class(c: char) -> u8 {
    let cp = u32::from(c);
    CCC.binary_search_by(|&(first, last, _)| {
        if last < cp {
            Ordering::Less
        } else if first > cp {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    })
    .map_or(0, |i| CCC[i].2)
}

/// The full decomposition table holds for cp.
fn mapping(table: &'static [(u32, &'static [u32])], cp: u32) -> Option<&'static [u32]> {
    table.binary_search_by_key(&cp, |&(c, _)| c).ok().map(|i| table[i].1)
}

/// Whether c is a composing character (F&O 3.1 section 5.4.6): of a combining class that is not 0, or the second
/// character of the canonical decomposition mapping of a primary composite - the tables' compositions, and the
/// vowel and trailing consonant jamo of the Hangul syllables.
pub fn is_composing(c: char) -> bool {
    let cp = u32::from(c);
    canonical_combining_class(c) != 0
        || (V_BASE..V_BASE + V_COUNT).contains(&cp)
        || (T_BASE + 1..T_BASE + T_COUNT).contains(&cp)
        || COMPOSING_SECONDS.binary_search(&cp).is_ok()
}

/// c decomposed in full (compatibility mappings too when compat), each character with its combining class.
fn decompose_into(c: char, compat: bool, out: &mut Vec<(char, u8)>) {
    let cp = u32::from(c);
    if (S_BASE..S_BASE + S_COUNT).contains(&cp) {
        let s = cp - S_BASE;
        out.push((char_of(L_BASE + s / N_COUNT), 0));
        out.push((char_of(V_BASE + s % N_COUNT / T_COUNT), 0));
        if !s.is_multiple_of(T_COUNT) {
            out.push((char_of(T_BASE + s % T_COUNT), 0));
        }
        return;
    }
    let full = if compat { mapping(COMPATIBILITY, cp).or_else(|| mapping(CANONICAL, cp)) } else { mapping(CANONICAL, cp) };
    match full {
        Some(m) => out.extend(m.iter().map(|&x| {
            let d = char_of(x);
            (d, canonical_combining_class(d))
        })),
        None => out.push((c, canonical_combining_class(c))),
    }
}

/// The canonical ordering: each run of characters whose class is not 0 sorted by class, stably.
fn reorder(chars: &mut [(char, u8)]) {
    let mut i = 0;
    while i < chars.len() {
        if chars[i].1 == 0 {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].1 != 0 {
            i += 1;
        }
        if i - start > 1 {
            chars[start..i].sort_by_key(|&(_, class)| class);
        }
    }
}

/// The primary composite of first and second, if there is one.
fn compose_pair(first: char, second: char) -> Option<char> {
    let (a, b) = (u32::from(first), u32::from(second));
    if (L_BASE..L_BASE + L_COUNT).contains(&a) && (V_BASE..V_BASE + V_COUNT).contains(&b) {
        return Some(char_of(S_BASE + ((a - L_BASE) * V_COUNT + (b - V_BASE)) * T_COUNT));
    }
    if (S_BASE..S_BASE + S_COUNT).contains(&a) && (a - S_BASE).is_multiple_of(T_COUNT) && (T_BASE + 1..T_BASE + T_COUNT).contains(&b) {
        return Some(char_of(a + (b - T_BASE)));
    }
    COMPOSITIONS.binary_search_by(|&(x, y, _)| (x, y).cmp(&(a, b))).ok().map(|i| char_of(COMPOSITIONS[i].2))
}

/// The canonical composition algorithm (UAX #15 section 3): each character joins the last starter when nothing
/// between them blocks it (a character of class 0, or of a class not less than its own).
fn compose(chars: Vec<(char, u8)>) -> Vec<(char, u8)> {
    let mut out: Vec<(char, u8)> = Vec::with_capacity(chars.len());
    let mut starter: Option<usize> = None;
    // The class of the last character put after the starter; None when nothing is between them.
    let mut between: Option<u8> = None;
    for (c, class) in chars {
        if let Some(at) = starter {
            let blocked = between.is_some_and(|b| b == 0 || b >= class);
            if !blocked && let Some(composite) = compose_pair(out[at].0, c) {
                out[at].0 = composite;
                continue;
            }
        }
        if class == 0 {
            starter = Some(out.len());
            between = None;
        } else {
            between = Some(class);
        }
        out.push((c, class));
    }
    out
}

/// s in normalization form form. A string of ASCII characters alone is in every form and comes back as it is.
pub fn normalize(s: &str, form: Form) -> String {
    if s.is_ascii() {
        return s.to_owned();
    }
    if form == Form::FullyNormalized {
        return match s.chars().next() {
            Some(first) if is_composing(first) => normalize(&format!(" {s}"), Form::Nfc),
            _ => normalize(s, Form::Nfc),
        };
    }
    let compat = matches!(form, Form::Nfkc | Form::Nfkd);
    let mut chars = Vec::with_capacity(s.len());
    for c in s.chars() {
        decompose_into(c, compat, &mut chars);
    }
    reorder(&mut chars);
    if matches!(form, Form::Nfc | Form::Nfkc) {
        chars = compose(chars);
    }
    chars.into_iter().map(|(c, _)| c).collect()
}
