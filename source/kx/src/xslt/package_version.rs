//! Package version numbers and package version ranges (XSLT 3.0 section 3.5.1, "Versions of a Package"): the text of
//! a version or of a range parsed, the ordering of versions, and whether a range accepts a version.
//!
//! Where the section leaves a case open, the reading taken here is the one under which every example of the section
//! holds and versions that compare equal (1 and 1.0) are accepted by the same ranges. Those places are marked
//! "Reading:" below.

// The ranges wait for xsl:use-package.
#![allow(dead_code)]

use std::cmp::Ordering;
use std::fmt;

use crate::core::xmlchars::{is_ncname, is_whitespace};

/// A package version (section 3.5.1): its portions - integers, then perhaps one NCName.
#[derive(Clone, Debug)]
pub(crate) struct PackageVersion {
    /// The text as written, without the leading and trailing whitespace.
    text: String,
    /// The integer portions as written, trailing zeros too (the grammar has at least one).
    integers: Vec<u64>,
    /// The NCName portion.
    name: Option<String>,
}

impl PackageVersion {
    /// None when text (leading and trailing XML whitespace ignored) is no PackageVersion.
    ///
    /// PackageVersion ::= NumericPart ( "-" NamePart )?, NumericPart ::= IntegerLiteral ( "." IntegerLiteral )*,
    /// NamePart ::= NCName. An integer that does not fit u64 is refused too: the section allows a limit on the values
    /// (it requires 0 to 999999 at least).
    pub(crate) fn parse(text: &str) -> Option<PackageVersion> {
        let text = text.trim_matches(is_whitespace);
        // The first hyphen ends the NumericPart (an IntegerLiteral has none); a later one is part of the NCName, so
        // "1-alpha-2" is the portions 1 and alpha-2. A dot after the hyphen is part of the NCName in the same way.
        let (numeric, name) = match text.split_once('-') {
            Some((numeric, name)) => (numeric, Some(name)),
            None => (text, None),
        };
        if name.is_some_and(|name| !is_ncname(name)) {
            return None;
        }
        let mut integers = Vec::new();
        for literal in numeric.split('.') {
            integers.push(integer_literal(literal)?);
        }
        Some(PackageVersion { text: text.to_string(), integers, name: name.map(str::to_string) })
    }

    /// The integer portions that count in a comparison: "Trailing zero portions (that is, any zero-valued integer
    /// that is not followed by another integer) are discarded."
    ///
    /// Reading: the rule is applied until no trailing zero is left, so 1.0.0 is 1 as 1.0 is (read once only, the
    /// first zero of 1.0.0 is followed by another integer and would stay).
    fn significant(&self) -> &[u64] {
        let mut integers = self.integers.as_slice();
        while let [rest @ .., 0] = integers {
            integers = rest;
        }
        integers
    }
}

/// The value of an IntegerLiteral of XPath 3.0 (one or more of the digits 0 to 9); None when literal is not one or
/// its value does not fit u64.
fn integer_literal(literal: &str) -> Option<u64> {
    // str::parse alone would take a sign.
    if literal.is_empty() || !literal.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    literal.parse().ok()
}

impl Ord for PackageVersion {
    /// The ordering of section 3.5.1. After the trailing zeros are discarded the portions are compared pairwise from
    /// the left: two integers by value, two NCNames by codepoint (the order of the UTF-8 bytes, which is how str
    /// compares), and "If one portion is an integer and the other is an NCName, the NCName comes first." When the
    /// portions of one version are the leading portions of the other, the shorter version is the lesser one if the
    /// next portion of the longer is an integer and the greater one if it is an NCName (1.2 < 1.2.5, 2.0 > 2.0-rc1).
    ///
    /// Reading: the section names that next portion "the portion of V2 in position N1"; with positions counted from
    /// 1 it is position N1 + 1, the first portion V1 does not have, which is what the two examples show.
    fn cmp(&self, other: &PackageVersion) -> Ordering {
        let mine = self.significant();
        let theirs = other.significant();
        for (a, b) in mine.iter().zip(theirs) {
            match a.cmp(b) {
                Ordering::Equal => {}
                unequal => return unequal,
            }
        }
        // The integers both versions have are equal. The version with fewer of them has there its NCName (which
        // comes before the integer of the other) or nothing at all (the other is longer by an integer): the lesser
        // one either way.
        match mine.len().cmp(&theirs.len()) {
            Ordering::Equal => match (&self.name, &other.name) {
                (Some(a), Some(b)) => a.as_str().cmp(b.as_str()),
                // The longer version is longer by an NCName: the shorter one is the greater.
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            },
            unequal => unequal,
        }
    }
}

impl PartialOrd for PackageVersion {
    fn partial_cmp(&self, other: &PackageVersion) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for PackageVersion {
    /// Equal as versions: 1, 1.0 and 1.0.0 are equal though written differently.
    fn eq(&self, other: &PackageVersion) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for PackageVersion {}

impl fmt::Display for PackageVersion {
    /// The text as written, without the leading and trailing whitespace.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// A package version range (section 3.5.1).
#[derive(Clone, Debug)]
pub(crate) struct VersionRange {
    /// None for AnyVersion ("*"); otherwise the constituent ranges, of which one has to match.
    alternatives: Option<Vec<Alternative>>,
}

/// One VersionRange of the grammar (the struct of that name is the grammar's PackageVersionRange).
#[derive(Clone, Debug)]
enum Alternative {
    /// PackageVersion or VersionPrefix.
    Only(Bound),
    /// VersionFrom: PackageVersion "+".
    From(PackageVersion),
    /// VersionTo: "to" S (PackageVersion | VersionPrefix).
    To(Bound),
    /// VersionFromTo: PackageVersion S "to" S (PackageVersion | VersionPrefix).
    FromTo(PackageVersion, Bound),
}

/// PackageVersion | VersionPrefix: the set of versions that a range is, or that ends one.
#[derive(Clone, Debug)]
enum Bound {
    Version(PackageVersion),
    /// VersionPrefix: the PackageVersion before the ".*".
    Prefix(PackageVersion),
}

impl VersionRange {
    /// None when text is no PackageVersionRange.
    ///
    /// PackageVersionRange ::= "*" | VersionRange (S? "," S? VersionRange)*. Whitespace is taken where the grammar
    /// has S and nowhere else ("1 +" and "1to 2" are no ranges).
    ///
    /// Reading: leading and trailing whitespace is ignored for the whole range as it is for a version (a range's
    /// first and last tokens are versions for the most part, and " * " should not differ from " 1 ").
    pub(crate) fn parse(text: &str) -> Option<VersionRange> {
        let text = text.trim_matches(is_whitespace);
        if text == "*" {
            return Some(VersionRange { alternatives: None });
        }
        // No token of a VersionRange holds a comma (it is no NCName character), so every comma is a separator.
        let mut alternatives = Vec::new();
        for part in text.split(',') {
            alternatives.push(Alternative::parse(part)?);
        }
        Some(VersionRange { alternatives: Some(alternatives) })
    }

    /// Whether the range accepts the version: "The range VersionRanges matches a version if any constituent
    /// VersionRange matches that version."
    pub(crate) fn matches(&self, version: &PackageVersion) -> bool {
        match &self.alternatives {
            None => true,
            Some(alternatives) => alternatives.iter().any(|alternative| alternative.matches(version)),
        }
    }
}

impl Alternative {
    /// One VersionRange, with the optional whitespace next to a comma still around it.
    fn parse(part: &str) -> Option<Alternative> {
        // No token holds whitespace, and the grammar has whitespace only between tokens (one or more characters, S):
        // the tokens are the runs of other characters. A VersionRange has one to three of them. "to" is no
        // PackageVersion (that begins with a digit), so the keyword cannot be taken for a version or a version
        // for the keyword.
        let mut tokens = part.split(is_whitespace).filter(|token| !token.is_empty());
        match (tokens.next(), tokens.next(), tokens.next(), tokens.next()) {
            // '+' is neither a digit nor an NCName character, so no PackageVersion ends in it: one at the end of the
            // token is the "+" of VersionFrom ("1.0-a+" is from 1.0-a).
            (Some(only), None, _, _) => match only.strip_suffix('+') {
                Some(from) => Some(Alternative::From(PackageVersion::parse(from)?)),
                None => Some(Alternative::Only(Bound::parse(only)?)),
            },
            (Some("to"), Some(to), None, _) => Some(Alternative::To(Bound::parse(to)?)),
            (Some(from), Some("to"), Some(to), None) => Some(Alternative::FromTo(PackageVersion::parse(from)?, Bound::parse(to)?)),
            _ => None,
        }
    }

    fn matches(&self, version: &PackageVersion) -> bool {
        match self {
            Alternative::Only(bound) => bound.position(version) == Ordering::Equal,
            Alternative::From(from) => version >= from,
            Alternative::To(to) => to.position(version) != Ordering::Greater,
            Alternative::FromTo(from, to) => version >= from && to.position(version) != Ordering::Greater,
        }
    }
}

impl Bound {
    /// PackageVersion | VersionPrefix, from a token (text with no whitespace in it).
    fn parse(token: &str) -> Option<Bound> {
        // '*' is neither a digit nor an NCName character, so no PackageVersion ends in ".*": a token that does is a
        // VersionPrefix, and all that stands before the ".*" is its PackageVersion. An NCName may hold dots and end
        // in one, but the grammar has no "*" alone after a version, so "1.0-beta.*" is the prefix 1.0-beta and never
        // a version named "beta." with a "*" after it; the prefix of that version is written "1.0-beta..*".
        match token.strip_suffix(".*") {
            Some(prefix) => Some(Bound::Prefix(PackageVersion::parse(prefix)?)),
            None => Some(Bound::Version(PackageVersion::parse(token)?)),
        }
    }

    /// Where the version stands to the versions this matches: Equal when it is one of them, Less when it is less
    /// than every one of them, Greater when it is greater than every one of them (there is no fourth case: see
    /// below). So "less than or equal to some version that matches" is "not Greater".
    fn position(&self, version: &PackageVersion) -> Ordering {
        match self {
            Bound::Version(only) => version.cmp(only),
            // "using .* after a version number that includes an NCName portion is pointless, because an NCName
            // portion can never be followed by further portions": such a prefix matches that one version only
            // (3.3-beta.* matches neither 3.3-beta12 nor 3.3-beta.5).
            Bound::Prefix(prefix) if prefix.name.is_some() => version.cmp(prefix),
            // "The range VersionPrefix matches any version whose leading portions are the same as the portions in
            // the PackageVersion part of the VersionPrefix."
            //
            // Reading: the portions of the prefix are taken as written, its trailing zeros too - discarding them
            // would make 1.0.* the same as 1.*, which matches 1.1. The version is taken as any of the equal ways of
            // writing it, that is, with as many zeros after its integers as the prefix needs: 1.0.* matches 1 and
            // 1-beta because it matches 1.0 and 1.0-beta, which are equal to them (the section's own example, 1.3.*
            // matches 1.3 and 1.3-beta but neither 1 nor 1.4, holds either way).
            //
            // The first integer that differs settles the order against every version the prefix matches: all of
            // them have the integers of the prefix up to there, and where this version has run out of integers (a
            // zero here, against a greater integer of the prefix) it has an NCName or its end at that place, both of
            // which come before an integer.
            Bound::Prefix(prefix) => {
                for (at, wanted) in prefix.integers.iter().enumerate() {
                    let found = version.integers.get(at).copied().unwrap_or(0);
                    match found.cmp(wanted) {
                        Ordering::Equal => {}
                        unequal => return unequal,
                    }
                }
                Ordering::Equal
            }
        }
    }
}
