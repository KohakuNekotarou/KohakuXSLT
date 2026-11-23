//! The case variants the i flag adds (F&O 3.1 section 5.6.2): C2 is a case variant of C1 when
//! lower-case(C1) eq lower-case(C2) or upper-case(C1) eq upper-case(C2), under Rust's full case mappings (the
//! ones fn:lower-case and fn:upper-case use). Worked out once, on first use, from every code point.

use std::collections::HashMap;
use std::sync::OnceLock;

/// A case mapping's result (Unicode's full mappings give at most three characters), padded with u32::MAX.
type Mapped = [u32; 3];

fn mapped(chars: impl Iterator<Item = char>) -> Mapped {
    let mut out = [u32::MAX; 3];
    for (slot, c) in out.iter_mut().zip(chars) {
        *slot = c as u32;
    }
    out
}

fn itself(c: char) -> Mapped {
    [c as u32, u32::MAX, u32::MAX]
}

/// Each character with case variants, in code point order, and its variants (itself left out, in order).
fn table() -> &'static [(char, Box<[char]>)] {
    static TABLE: OnceLock<Vec<(char, Box<[char]>)>> = OnceLock::new();
    TABLE.get_or_init(build)
}

fn build() -> Vec<(char, Box<[char]>)> {
    // The characters grouped by their lower-case and by their upper-case mapping: the members of a group are one
    // another's case variants.
    let mut by_lower: HashMap<Mapped, Vec<char>> = HashMap::new();
    let mut by_upper: HashMap<Mapped, Vec<char>> = HashMap::new();
    for c in (0..=0x10FFFF_u32).filter_map(char::from_u32) {
        let (lower, upper) = (mapped(c.to_lowercase()), mapped(c.to_uppercase()));
        if lower != itself(c) {
            by_lower.entry(lower).or_default().push(c);
        }
        if upper != itself(c) {
            by_upper.entry(upper).or_default().push(c);
        }
    }
    // A character that maps to itself belongs to the group its mapping names, when another character maps to it.
    add_fixed_points(&mut by_lower, |c| mapped(c.to_lowercase()));
    add_fixed_points(&mut by_upper, |c| mapped(c.to_uppercase()));
    let mut variants: HashMap<char, Vec<char>> = HashMap::new();
    for group in by_lower.values().chain(by_upper.values()) {
        for &a in group {
            for &b in group {
                if a != b {
                    variants.entry(a).or_default().push(b);
                }
            }
        }
    }
    let mut table: Vec<(char, Box<[char]>)> = variants
        .into_iter()
        .map(|(c, mut v)| {
            v.sort_unstable();
            v.dedup();
            (c, v.into_boxed_slice())
        })
        .collect();
    table.sort_unstable_by_key(|entry| entry.0);
    table
}

fn add_fixed_points(groups: &mut HashMap<Mapped, Vec<char>>, map: impl Fn(char) -> Mapped) {
    for (key, group) in groups.iter_mut() {
        if key[1] != u32::MAX {
            continue;
        }
        if let Some(c) = char::from_u32(key[0]).filter(|&c| map(c) == itself(c) && !group.contains(&c)) {
            group.push(c);
        }
    }
}

/// The case variants of c: the other characters the i flag lets it match.
pub fn case_variants(c: char) -> &'static [char] {
    let table = table();
    match table.binary_search_by_key(&c, |entry| entry.0) {
        Ok(i) => &table[i].1,
        Err(_) => &[],
    }
}

/// The case variants of the characters first..=last that have any.
pub fn variants_in(first: u32, last: u32) -> impl Iterator<Item = &'static [char]> {
    let table = table();
    let start = table.partition_point(|entry| (entry.0 as u32) < first);
    table[start..].iter().take_while(move |entry| entry.0 as u32 <= last).map(|entry| &*entry.1)
}
