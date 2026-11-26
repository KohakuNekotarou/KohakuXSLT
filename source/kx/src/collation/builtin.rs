//! The HTML ASCII case-insensitive collation (F&O 3.1 section 5.3.4): code point by code point, A-Z taken as a-z;
//! each code point a collation unit. Its order (implementation-defined) is the code point order of the strings with
//! A-Z made a-z.

use std::cmp::Ordering;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use super::Collator;

struct HtmlAsciiCaseInsensitive;

fn lowered(s: &str) -> String {
    s.to_ascii_lowercase()
}

impl Collator for HtmlAsciiCaseInsensitive {
    fn compare(&self, a: &str, b: &str) -> Ordering {
        a.bytes().map(|x| x.to_ascii_lowercase()).cmp(b.bytes().map(|x| x.to_ascii_lowercase()))
    }

    fn key(&self, s: &str) -> Vec<u8> {
        lowered(s).into_bytes()
    }

    /// Making A-Z a-z keeps every byte where it is, so the range found in the lowered text is the text's.
    fn find(&self, text: &str, pattern: &str, from_end: bool) -> Option<Range<usize>> {
        let (text, pattern) = (lowered(text), lowered(pattern));
        let at = if from_end { text.rfind(&pattern) } else { text.find(&pattern) }?;
        Some(at..at + pattern.len())
    }
}

/// The HTML ASCII case-insensitive collation (one, shared).
pub fn html_ascii_case_insensitive() -> Arc<dyn Collator> {
    static COLLATOR: OnceLock<Arc<dyn Collator>> = OnceLock::new();
    COLLATOR.get_or_init(|| Arc::new(HtmlAsciiCaseInsensitive)).clone()
}
