//! Substring matching under a collation (F&O 3.1 section 5.5): an argument that is empty or holds only ignorable
//! collation units is the zero-length string; otherwise the collator's minimal match decides - for fn:starts-with,
//! the first match with nothing but ignorable units before it, for fn:ends-with, the last with nothing but ignorable
//! units after it. Under the codepoint collation, the string's own operations.

use std::cmp::Ordering;
use std::ops::Range;

use super::Collation;

impl Collation {
    /// Whether s is the zero-length string or holds only ignorable collation units.
    fn ignorable(&self, s: &str) -> bool {
        s.is_empty() || (!self.is_codepoint() && self.compare(s, "") == Ordering::Equal)
    }

    /// The first (from_end: the last) minimal match of pattern in text; both not ignorable.
    fn find_match(&self, text: &str, pattern: &str, from_end: bool) -> Option<Range<usize>> {
        match &self.collator {
            None => {
                let at = if from_end { text.rfind(pattern) } else { text.find(pattern) }?;
                Some(at..at + pattern.len())
            }
            Some(c) => c.find(text, pattern, from_end),
        }
    }

    /// fn:contains.
    pub fn contains(&self, text: &str, pattern: &str) -> bool {
        if self.ignorable(pattern) {
            return true;
        }
        !self.ignorable(text) && self.find_match(text, pattern, false).is_some()
    }

    /// fn:starts-with.
    pub fn starts_with(&self, text: &str, pattern: &str) -> bool {
        if self.ignorable(pattern) {
            return true;
        }
        if self.ignorable(text) {
            return false;
        }
        self.find_match(text, pattern, false).is_some_and(|m| self.ignorable(&text[..m.start]))
    }

    /// fn:ends-with.
    pub fn ends_with(&self, text: &str, pattern: &str) -> bool {
        if self.ignorable(pattern) {
            return true;
        }
        if self.ignorable(text) {
            return false;
        }
        self.find_match(text, pattern, true).is_some_and(|m| self.ignorable(&text[m.end..]))
    }

    /// fn:substring-before: what precedes the first match ("" when there is none).
    pub fn substring_before<'a>(&self, text: &'a str, pattern: &str) -> &'a str {
        if self.ignorable(pattern) || self.ignorable(text) {
            return "";
        }
        self.find_match(text, pattern, false).map_or("", |m| &text[..m.start])
    }

    /// fn:substring-after: what follows the first match ("" when there is none; all of text for a zero-length
    /// pattern).
    pub fn substring_after<'a>(&self, text: &'a str, pattern: &str) -> &'a str {
        if self.ignorable(text) {
            return "";
        }
        if self.ignorable(pattern) {
            return text;
        }
        self.find_match(text, pattern, false).map_or("", |m| &text[m.end..])
    }
}
