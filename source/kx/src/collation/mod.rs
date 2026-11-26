//! Collations (F&O 3.1 section 5.3): the Unicode codepoint collation, the HTML ASCII case-insensitive collation and
//! the Unicode Collation Algorithm's family of URIs, which a host provides an implementation of (UcaProvider - the
//! plug-ins and tools lend InDesign's ICU). Every collation compares, makes collation keys and finds the minimal
//! match of a string in another (collation units); Collation puts section 5.5's rules for substring matching on top,
//! once. Independent of XPath: XSLT's sorting, keys and grouping use it too.

mod builtin;
mod matching;
pub mod uca;
#[cfg(test)]
mod tests;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::core::error::XPathError;
pub use builtin::html_ascii_case_insensitive;
use uca::{Strength, UcaProvider, parse_uca_uri};

pub const CODEPOINT: &str = "http://www.w3.org/2005/xpath-functions/collation/codepoint";
pub const HTML_ASCII_CASE_INSENSITIVE: &str = "http://www.w3.org/2005/xpath-functions/collation/html-ascii-case-insensitive";
pub const UCA: &str = "http://www.w3.org/2013/collation/UCA";

/// A collation other than the codepoint collation.
pub trait Collator: Send + Sync {
    fn compare(&self, a: &str, b: &str) -> Ordering;
    /// Bytes whose equality and order are compare's (fn:collation-key).
    fn key(&self, s: &str) -> Vec<u8>;
    /// The byte range of the first (from_end: the last) minimal match of pattern's collation units in text's (UTS #10
    /// DS4: no ignorable unit at either end). Called only with a text and a pattern that are not ignorable.
    fn find(&self, text: &str, pattern: &str, from_end: bool) -> Option<Range<usize>>;
    /// Whether strings can be cut into collation units for substring matching (F&O 3.1 section 5.5; a numeric
    /// collation's digits cannot be matched unit by unit).
    fn has_units(&self) -> bool {
        true
    }
}

/// A collation and its URI.
pub struct Collation {
    uri: String,
    /// None: code point order (the codepoint collation, or a fallback to its order).
    collator: Option<Arc<dyn Collator>>,
}

impl fmt::Debug for Collation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Collation({})", self.uri)
    }
}

impl Collation {
    /// The Unicode codepoint collation (one, shared).
    pub fn codepoint() -> Arc<Collation> {
        static CODEPOINT_COLLATION: OnceLock<Arc<Collation>> = OnceLock::new();
        CODEPOINT_COLLATION.get_or_init(|| Arc::new(Collation { uri: CODEPOINT.to_owned(), collator: None })).clone()
    }

    pub fn new(uri: &str, collator: Arc<dyn Collator>) -> Self {
        Self { uri: uri.to_owned(), collator: Some(collator) }
    }

    /// uri, comparing in code point order.
    fn in_codepoint_order(uri: &str) -> Self {
        Self { uri: uri.to_owned(), collator: None }
    }

    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// Whether strings compare in code point order (and match codepoint by codepoint).
    pub fn is_codepoint(&self) -> bool {
        self.collator.is_none()
    }

    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        match &self.collator {
            // UTF-8's byte order is code point order.
            None => a.cmp(b),
            Some(c) => c.compare(a, b),
        }
    }

    pub fn equal(&self, a: &str, b: &str) -> bool {
        self.compare(a, b) == Ordering::Equal
    }

    /// FOCH0004 when the collation has no collation units for fn:contains and the other substring functions.
    pub fn check_units(&self) -> Result<(), XPathError> {
        match &self.collator {
            Some(c) if !c.has_units() => Err(XPathError::new("FOCH0004", format!("the collation {} has no collation units to match substrings by", self.uri))),
            _ => Ok(()),
        }
    }

    /// The collation key of s (fn:collation-key): its UTF-8 octets in code point order.
    pub fn key(&self, s: &str) -> Vec<u8> {
        match &self.collator {
            None => s.as_bytes().to_vec(),
            Some(c) => c.key(s),
        }
    }
}

/// The collations an evaluation can name: the codepoint and HTML ASCII case-insensitive collations always, the UCA
/// family through the host's implementation (without one, fallback=yes falls back and fallback=no fails), and the
/// host's own, by URI.
#[derive(Clone, Default)]
pub struct Collations {
    pub uca: Option<Arc<dyn UcaProvider>>,
    pub named: BTreeMap<String, Arc<dyn Collator>>,
}

impl fmt::Debug for Collations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collations").field("uca", &self.uca.as_ref().map(|p| p.description())).field("named", &self.named.keys()).finish()
    }
}

fn unsupported(uri: &str, why: &str) -> XPathError {
    XPathError::new("FOCH0002", format!("the collation {uri} is not supported{why}"))
}

impl Collations {
    /// The collation absolute_uri names (F&O 3.1 section 5.3.5); FOCH0002 when there is none.
    pub fn resolve(&self, absolute_uri: &str) -> Result<Arc<Collation>, XPathError> {
        if absolute_uri == CODEPOINT {
            return Ok(Collation::codepoint());
        }
        if absolute_uri == HTML_ASCII_CASE_INSENSITIVE {
            return Ok(Arc::new(Collation::new(absolute_uri, html_ascii_case_insensitive())));
        }
        if let Some(collator) = self.named.get(absolute_uri) {
            return Ok(Arc::new(Collation::new(absolute_uri, collator.clone())));
        }
        let Some(parsed) = parse_uca_uri(absolute_uri) else {
            return Err(unsupported(absolute_uri, ""));
        };
        let request = parsed.map_err(|why| unsupported(absolute_uri, &format!(": {why}")))?;
        let opened = match &self.uca {
            Some(provider) => provider.open(&request),
            None => Err("no implementation of the Unicode Collation Algorithm is at hand".to_owned()),
        };
        match opened {
            Ok(collator) => Ok(Arc::new(Collation::new(absolute_uri, collator))),
            Err(why) if !request.fallback => Err(unsupported(absolute_uri, &format!(": {why} (fallback=no)"))),
            // F&O 3.1 section 5.3.3: with fallback, the collation closest to what is asked - case-blind at the
            // strengths that ignore case, else code point order.
            Err(_) => Ok(Arc::new(match request.strength {
                Strength::Primary | Strength::Secondary => Collation::new(absolute_uri, html_ascii_case_insensitive()),
                _ => Collation::in_codepoint_order(absolute_uri),
            })),
        }
    }
}
