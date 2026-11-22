//! The errors the library reports. Nothing panics on bad input: every failure is one of these, returned.

use std::fmt;

/// A document that is not well-formed XML, or that the parser refuses to read. `code`: "XML-WF" (well-formedness),
/// "XML-NS" (namespaces), "XML-ENC" (encoding), "XML-LIMIT" (a limit was reached), "XML-IO" (an external entity or
/// DTD could not be read). `line` and `column` are 1-based, the column counting code points; they name the first
/// character of what is wrong, in the document or the external entity `uri` names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XmlError {
    pub code: &'static str,
    pub message: String,
    pub uri: String,
    pub line: u32,
    pub column: u32,
}

impl XmlError {
    pub fn new(code: &'static str, message: impl Into<String>, uri: impl Into<String>, line: u32, column: u32) -> Self {
        Self { code, message: message.into(), uri: uri.into(), line, column }
    }

    /// "<uri>:<line>:<column>: <message>" (the uri part left out when there is none).
    pub fn describe(&self) -> String {
        let place = format!("{}:{}: {}", self.line, self.column, self.message);
        if self.uri.is_empty() { place } else { format!("{}:{}", self.uri, place) }
    }
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.describe())
    }
}

impl std::error::Error for XmlError {}

/// Where an expression is in its text (1-based; the column counts code points); 0 when there is no place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub line: u32,
    pub column: u32,
}

/// An error in an XPath expression, found reading it or evaluating it. `code`: the error's name in the
/// specifications ("XPST0003", "FOAR0001", ...) or the library's own ("KXNI0001": not built yet; "KXLM0001" ...:
/// a limit); `code_namespace`: "" for the standard error namespace (fn:error can raise others).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XPathError {
    pub code: String,
    pub code_namespace: String,
    pub message: String,
    pub line: u32,
    pub column: u32,
}

impl XPathError {
    /// An error with no place yet.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::at(code, message, Place::default())
    }

    /// An error at `at`.
    pub fn at(code: impl Into<String>, message: impl Into<String>, at: Place) -> Self {
        Self { code: code.into(), code_namespace: String::new(), message: message.into(), line: at.line, column: at.column }
    }

    /// This error, given the place `at` if it has none.
    pub fn placed(mut self, at: Place) -> Self {
        if self.line == 0 {
            self.line = at.line;
            self.column = at.column;
        }
        self
    }

    /// "<line>:<column>: <code>: <message>" (the place left out when there is none).
    pub fn describe(&self) -> String {
        if self.line == 0 {
            format!("{}: {}", self.code, self.message)
        } else {
            format!("{}:{}: {}: {}", self.line, self.column, self.code, self.message)
        }
    }
}

impl fmt::Display for XPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.describe())
    }
}

impl std::error::Error for XPathError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_describe_their_place() {
        assert_eq!(XmlError::new("XML-WF", "bad", "a.xml", 2, 5).describe(), "a.xml:2:5: bad");
        assert_eq!(XmlError::new("XML-WF", "bad", "", 1, 1).describe(), "1:1: bad");
        assert_eq!(XPathError::new("FOAR0001", "division by zero").describe(), "FOAR0001: division by zero");
        let placed = XPathError::new("FOAR0001", "division by zero").placed(Place { line: 2, column: 5 });
        assert_eq!(placed.describe(), "2:5: FOAR0001: division by zero");
        // A place, once given, stays.
        assert_eq!(placed.placed(Place { line: 9, column: 9 }).line, 2);
        assert_eq!(XPathError::at("XPST0003", "x", Place { line: 1, column: 3 }).column, 3);
    }
}
