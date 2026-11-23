//! Sets of characters for the regular expressions: code point ranges kept sorted, disjoint and apart, and the
//! sets the escapes name (XSD 1.1 sections G.4.2.2-G.4.2.5).

use std::sync::Arc;

use super::case::variants_in;
use super::unicode_tables::{BLOCKS, CATEGORIES, Gc};

const LAST: u32 = 0x10FFFF;

/// A set of code points: ranges (first, last) in order, neither overlapping nor adjacent. Shared when cloned (a set
/// is never changed once made), so an expression that names one set many times holds it once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharSet {
    ranges: Arc<[(u32, u32)]>,
}

impl Default for CharSet {
    fn default() -> Self {
        Self { ranges: Arc::from([]) }
    }
}

impl CharSet {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn all() -> Self {
        Self { ranges: Arc::from([(0, LAST)]) }
    }

    pub fn single(c: char) -> Self {
        Self::range(c, c)
    }

    /// first..=last; empty when first comes after last.
    pub fn range(first: char, last: char) -> Self {
        Self::from_ranges(vec![(first as u32, last as u32)])
    }

    /// The union of any ranges (a range whose first comes after its last is empty).
    pub fn from_ranges(mut ranges: Vec<(u32, u32)>) -> Self {
        ranges.retain(|(first, last)| first <= last);
        ranges.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
        for (first, last) in ranges {
            match out.last_mut() {
                Some(previous) if first <= previous.1.saturating_add(1) => previous.1 = previous.1.max(last),
                _ => out.push((first, last)),
            }
        }
        Self { ranges: Arc::from(out) }
    }

    pub fn ranges(&self) -> &[(u32, u32)] {
        &self.ranges
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn union(&self, other: &CharSet) -> CharSet {
        if other.is_empty() {
            return self.clone();
        }
        let mut ranges = self.ranges.to_vec();
        ranges.extend_from_slice(&other.ranges);
        Self::from_ranges(ranges)
    }

    pub fn complement(&self) -> CharSet {
        let mut out = Vec::with_capacity(self.ranges.len() + 1);
        let mut next = 0;
        for &(first, last) in self.ranges.iter() {
            if first > next {
                out.push((next, first - 1));
            }
            next = last + 1;
        }
        if next <= LAST {
            out.push((next, LAST));
        }
        Self { ranges: Arc::from(out) }
    }

    pub fn intersect(&self, other: &CharSet) -> CharSet {
        let (a, b) = (&self.ranges, &other.ranges);
        let (mut i, mut j, mut out) = (0, 0, Vec::new());
        while i < a.len() && j < b.len() {
            let (first, last) = (a[i].0.max(b[j].0), a[i].1.min(b[j].1));
            if first <= last {
                out.push((first, last));
            }
            if a[i].1 < b[j].1 {
                i += 1;
            } else {
                j += 1;
            }
        }
        // Each piece lies in one range of each set, and the ranges of a set are apart: so are the pieces.
        Self { ranges: Arc::from(out) }
    }

    pub fn subtract(&self, other: &CharSet) -> CharSet {
        self.intersect(&other.complement())
    }

    pub fn contains(&self, c: char) -> bool {
        let c = c as u32;
        let i = self.ranges.partition_point(|&(_, last)| last < c);
        i < self.ranges.len() && self.ranges[i].0 <= c
    }

    /// The set with the case variants of its characters added (what the i flag makes of a range).
    pub fn case_closure(&self) -> CharSet {
        let mut extra: Vec<(u32, u32)> = Vec::new();
        for &(first, last) in self.ranges.iter() {
            for variants in variants_in(first, last) {
                extra.extend(variants.iter().map(|&v| (v as u32, v as u32)));
            }
        }
        if extra.is_empty() {
            return self.clone();
        }
        extra.extend_from_slice(&self.ranges);
        Self::from_ranges(extra)
    }
}

fn of_categories(categories: &[Gc]) -> CharSet {
    CharSet::from_ranges(CATEGORIES.iter().filter(|entry| categories.contains(&entry.2)).map(|entry| (entry.0, entry.1)).collect())
}

fn unassigned() -> CharSet {
    CharSet::from_ranges(CATEGORIES.iter().map(|entry| (entry.0, entry.1)).collect()).complement()
}

/// The set a category escape names: one of the names IsCategory allows (XSD 1.1 section G.4.2.2). A one-letter
/// name is the union of the two-letter ones under it; C is Cc, Cf, Co and Cn (XSD leaves Cs out).
pub fn category(name: &str) -> Option<CharSet> {
    use Gc::*;
    let (categories, with_unassigned): (&[Gc], bool) = match name {
        "L" => (&[Lu, Ll, Lt, Lm, Lo], false),
        "Lu" => (&[Lu], false),
        "Ll" => (&[Ll], false),
        "Lt" => (&[Lt], false),
        "Lm" => (&[Lm], false),
        "Lo" => (&[Lo], false),
        "M" => (&[Mn, Mc, Me], false),
        "Mn" => (&[Mn], false),
        "Mc" => (&[Mc], false),
        "Me" => (&[Me], false),
        "N" => (&[Nd, Nl, No], false),
        "Nd" => (&[Nd], false),
        "Nl" => (&[Nl], false),
        "No" => (&[No], false),
        "P" => (&[Pc, Pd, Ps, Pe, Pi, Pf, Po], false),
        "Pc" => (&[Pc], false),
        "Pd" => (&[Pd], false),
        "Ps" => (&[Ps], false),
        "Pe" => (&[Pe], false),
        "Pi" => (&[Pi], false),
        "Pf" => (&[Pf], false),
        "Po" => (&[Po], false),
        "Z" => (&[Zs, Zl, Zp], false),
        "Zs" => (&[Zs], false),
        "Zl" => (&[Zl], false),
        "Zp" => (&[Zp], false),
        "S" => (&[Sm, Sc, Sk, So], false),
        "Sm" => (&[Sm], false),
        "Sc" => (&[Sc], false),
        "Sk" => (&[Sk], false),
        "So" => (&[So], false),
        "C" => (&[Cc, Cf, Co], true),
        "Cc" => (&[Cc], false),
        "Cf" => (&[Cf], false),
        "Co" => (&[Co], false),
        "Cn" => (&[], true),
        _ => return None,
    };
    let set = of_categories(categories);
    Some(if with_unassigned { set.union(&unassigned()) } else { set })
}

/// The set the block escape \p{IsX} names: X a block's normalized name (XSD 1.1 section G.4.2.3), or one of the
/// names XSD 1.0 gave blocks Unicode has since renamed.
pub fn block(name: &str) -> Option<CharSet> {
    let renamed: &[&str] = match name {
        "Greek" => &["GreekandCoptic"],
        "CombiningMarksforSymbols" => &["CombiningDiacriticalMarksforSymbols"],
        "PrivateUse" => &["PrivateUseArea", "SupplementaryPrivateUseArea-A", "SupplementaryPrivateUseArea-B"],
        _ => &[],
    };
    let names = if renamed.is_empty() { std::slice::from_ref(&name) } else { renamed };
    let ranges: Vec<(u32, u32)> = BLOCKS.iter().filter(|entry| names.contains(&entry.0)).map(|entry| (entry.1, entry.2)).collect();
    (!ranges.is_empty()).then(|| CharSet::from_ranges(ranges))
}

/// NameStartChar of XML 1.0 (Fifth Edition) production [4]: what \i matches.
const NAME_START: [(u32, u32); 16] = [
    (0x3A, 0x3A),
    (0x41, 0x5A),
    (0x5F, 0x5F),
    (0x61, 0x7A),
    (0xC0, 0xD6),
    (0xD8, 0xF6),
    (0xF8, 0x2FF),
    (0x370, 0x37D),
    (0x37F, 0x1FFF),
    (0x200C, 0x200D),
    (0x2070, 0x218F),
    (0x2C00, 0x2FEF),
    (0x3001, 0xD7FF),
    (0xF900, 0xFDCF),
    (0xFDF0, 0xFFFD),
    (0x10000, 0xEFFFF),
];

/// What NameChar (production [4a]) adds to NameStartChar.
const NAME_MORE: [(u32, u32); 5] = [(0x2D, 0x2E), (0x30, 0x39), (0xB7, 0xB7), (0x300, 0x36F), (0x203F, 0x2040)];

/// \i: the characters a name may start with.
pub fn name_start_chars() -> CharSet {
    CharSet::from_ranges(NAME_START.to_vec())
}

/// \c: the characters a name may hold.
pub fn name_chars() -> CharSet {
    CharSet::from_ranges(NAME_START.iter().chain(NAME_MORE.iter()).copied().collect())
}

/// \w: every character but punctuation, separators and others ([#x0000-#x10FFFF]-[\p{P}\p{Z}\p{C}]).
pub fn word_chars() -> CharSet {
    let excluded = ["P", "Z", "C"].iter().filter_map(|name| category(name)).fold(CharSet::empty(), |all, set| all.union(&set));
    excluded.complement()
}

/// \s: space, tab, newline and carriage return.
pub fn space_chars() -> CharSet {
    CharSet::from_ranges(vec![(0x20, 0x20), (0x9, 0x9), (0xA, 0xA), (0xD, 0xD)])
}

/// \d: the decimal digits (\p{Nd}).
pub fn digit_chars() -> CharSet {
    of_categories(&[Gc::Nd])
}

/// The entry of CATEGORIES that holds c, if any.
fn category_entry(c: char) -> Option<&'static (u32, u32, Gc)> {
    let cp = c as u32;
    let i = CATEGORIES.partition_point(|entry| entry.1 < cp);
    CATEGORIES.get(i).filter(|entry| entry.0 <= cp)
}

/// The General Category of c; None when c is unassigned (Cn).
pub fn general_category(c: char) -> Option<Gc> {
    category_entry(c).map(|entry| entry.2)
}

/// The zero of c's family when c is a decimal digit (Nd); None for any other character. Unicode encodes each
/// family's ten digits in a row from 0 to 9, so a run of Nd in the table is whole families from a zero.
pub fn digit_zero(c: char) -> Option<char> {
    let entry = category_entry(c).filter(|entry| entry.2 == Gc::Nd)?;
    let cp = c as u32;
    char::from_u32(cp - (cp - entry.0) % 10)
}
