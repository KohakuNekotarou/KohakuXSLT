//! The errors the library reports. Nothing panics on bad input: every failure is one of these, returned.

use std::fmt;
use std::sync::Arc;

use crate::xdm::item::Item;

/// A document that is not well-formed XML, or that the parser refuses to read. `code`: "XML-WF" (well-formedness),
/// "XML-NS" (namespaces), "XML-ENC" (encoding), "XML-LIMIT" (a limit was reached), "XML-IO" (an external entity or
/// DTD could not be read), "KXLM0002" (ParseOptions::stop ended the reading). `line` and `column` are 1-based, the column counting code points; they name the first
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

/// What an error carries besides its code and message: a value (fn:error's third argument, the document of a
/// terminating xsl:message or a failed xsl:assert), whether a description was given (fn:error called with fewer
/// than two arguments has none), and the prefix its code was written with. Two errors' details are equal when they
/// are the same detail.
#[derive(Clone)]
pub struct ErrorDetail(Arc<(Vec<Item>, bool, String)>);

impl ErrorDetail {
    pub fn new(value: Vec<Item>, described: bool) -> Self {
        Self::with_prefix(value, described, String::new())
    }

    pub fn with_prefix(value: Vec<Item>, described: bool, prefix: String) -> Self {
        Self(Arc::new((value, described, prefix)))
    }

    pub fn value(&self) -> &[Item] {
        &self.0.0
    }

    pub fn described(&self) -> bool {
        self.0.1
    }

    /// The prefix of the code's QName as fn:error was given it ("" when none).
    pub fn prefix(&self) -> &str {
        &self.0.2
    }
}

impl PartialEq for ErrorDetail {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ErrorDetail {}

impl fmt::Debug for ErrorDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ErrorDetail({} items, described: {})", self.0.0.len(), self.0.1)
    }
}

/// An error in an XPath expression, found reading it or evaluating it. `code`: the error's name in the
/// specifications ("XPST0003", "FOAR0001", ...) or the library's own ("KXNI0001": not built yet; "KXLM0001" ...:
/// a limit - KXLM0003 the bytes an evaluation makes; "KXIE0001", "KXIE0002": the host's evaluation itself failed,
/// a panic or a thread it could not start); `code_namespace`: None for the standard error namespace, else the code's own ("" for no namespace:
/// fn:error, xsl:message and xsl:assert can raise such codes); `detail`: what fn:error, xsl:message or xsl:assert
/// gave besides (None for other errors); `from_global`: raised in evaluating a global variable or stylesheet
/// parameter, which no xsl:try around a reference to it catches (XSLT 3.0 section 8.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XPathError {
    pub code: String,
    pub code_namespace: Option<String>,
    pub message: String,
    pub line: u32,
    pub column: u32,
    pub detail: Option<ErrorDetail>,
    pub from_global: bool,
    /// Where in a stylesheet the error is, when it is in one and that is known. line and column are another
    /// place: where in an expression's text.
    pub source: Option<Box<SourcePlace>>,
}

/// A place in a stylesheet: the module (its URI; "" for one that has none) and the line in it (1-based) that the
/// element begins in - the instruction or declaration an error came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePlace {
    pub module: Arc<str>,
    pub line: u32,
}

impl XPathError {
    /// An error with no place yet.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::at(code, message, Place::default())
    }

    /// An error at `at`.
    pub fn at(code: impl Into<String>, message: impl Into<String>, at: Place) -> Self {
        Self { code: code.into(), code_namespace: None, message: message.into(), line: at.line, column: at.column, detail: None, from_global: false, source: None }
    }

    /// This error, given the place `at` if it has none.
    pub fn placed(mut self, at: Place) -> Self {
        if self.line == 0 {
            self.line = at.line;
            self.column = at.column;
        }
        self
    }

    /// This error, in line line of the stylesheet module module if it has no such place yet (the innermost element
    /// that gives one names it); as it is when the line is not known (0).
    pub fn in_module(mut self, module: &Arc<str>, line: u32) -> Self {
        if self.source.is_none() && line != 0 {
            self.source = Some(Box::new(SourcePlace { module: module.clone(), line }));
        }
        self
    }

    /// "<module>:<line>: <code>: <message>" with a place in a stylesheet ("line <line>: ..." for a module without a
    /// URI), "<code>: <message>" without one; either way " (<line>:<column> in the expression)" after it when the
    /// place in an expression is known. That place never comes first, where it would read as a line of a file.
    pub fn describe(&self) -> String {
        let mut text = match &self.source {
            Some(source) if source.module.is_empty() => format!("line {}: ", source.line),
            Some(source) => format!("{}:{}: ", source.module, source.line),
            None => String::new(),
        };
        text += &format!("{}: {}", self.code, self.message);
        if self.line != 0 {
            text += &format!(" ({}:{} in the expression)", self.line, self.column);
        }
        text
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
        assert_eq!(placed.describe(), "FOAR0001: division by zero (2:5 in the expression)");
        // A place, once given, stays.
        assert_eq!(placed.placed(Place { line: 9, column: 9 }).line, 2);
        assert_eq!(XPathError::at("XPST0003", "x", Place { line: 1, column: 3 }).column, 3);
    }

    #[test]
    fn a_source_place_comes_first() {
        let module: Arc<str> = Arc::from("file:///s/a.xsl");
        let e = XPathError::new("XTSE0010", "bad").in_module(&module, 12);
        assert_eq!(e.describe(), "file:///s/a.xsl:12: XTSE0010: bad");
        // The innermost place stays.
        assert_eq!(e.in_module(&Arc::from("file:///s/b.xsl"), 3).describe(), "file:///s/a.xsl:12: XTSE0010: bad");
        // The place in the expression's text comes after, and is no line of the module.
        let e = XPathError::at("XPST0003", "x", Place { line: 1, column: 3 }).in_module(&module, 12);
        assert_eq!(e.describe(), "file:///s/a.xsl:12: XPST0003: x (1:3 in the expression)");
        // A module without a name; a line that is not known.
        assert_eq!(XPathError::new("XTSE0010", "bad").in_module(&Arc::from(""), 12).describe(), "line 12: XTSE0010: bad");
        assert_eq!(XPathError::new("XTSE0010", "bad").in_module(&module, 0).source, None);
    }
}
