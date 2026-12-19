//! One piece of work for a host, start to end in one execution scope: a transformation that reads its stylesheet
//! and its source, compiles, runs and serializes under one deadline and one count of bytes made; an XPath
//! expression or an XQuery query the same way.

mod events;
mod read;
mod running;
mod transform;
mod version;
mod xpath;
mod xquery;

pub use events::{Shape, emit, shape};
pub use running::{Finished, JOB_STACK, Job};
pub use transform::transform;
pub use version::stylesheet_version;
pub use xpath::{XPathOutcome, XPathRequest, xpath};
pub use xquery::{QuerySource, Updated, XQueryOutcome, XQueryRequest, xquery};

use std::sync::Arc;

use crate::api::Host;
use crate::collation::Collations;
use crate::core::error::{XPathError, XmlError};
use crate::xdm::item::{QNameValue, Sequence};
use crate::xpath::Limits;
use crate::xslt::Initial;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_events;

/// Where a transformation's stylesheet is.
#[derive(Clone, Debug)]
pub enum StylesheetSource {
    /// The file at the path.
    File(String),
    /// The one the source document names for itself (an xml-stylesheet processing instruction).
    Associated,
}

/// A transformation's source document.
#[derive(Clone, Debug)]
pub enum SourceInput {
    /// The file at the path.
    File(String),
    /// A document in memory (any encoding the parser knows): base_uri is its base URI and its document URI.
    Bytes { bytes: Arc<[u8]>, base_uri: String },
}

/// A transformation to run.
#[derive(Clone)]
pub struct TransformRequest {
    pub stylesheet: StylesheetSource,
    /// The global context item and the initial match selection, when there is one.
    pub source: Option<SourceInput>,
    /// The stylesheet parameters' values, and the static ones'.
    pub params: Vec<(QNameValue, Sequence)>,
    pub static_params: Vec<(QNameValue, Sequence)>,
    pub initial: Initial,
    /// The files of the packages xsl:use-package may name.
    pub packages: Vec<String>,
    /// Whether xsl:assert is evaluated.
    pub assertions: bool,
    /// The principal result's URI, which xsl:result-document's href is resolved against; "" for none.
    pub base_output_uri: String,
    /// Whether xsl:evaluate and fn:transform are there.
    pub dynamic_evaluation: bool,
    pub allow_transform: bool,
    /// Whether a construct declared streamable that the rules of XSLT 3.0 chapter 19 do not find streamable is run
    /// by reading its document whole, rather than refused with XTSE3430 (CompileOptions::allow_unstreamable).
    pub allow_unstreamable: bool,
    /// The limits of the whole of it: reading, compiling, running and serializing.
    pub limits: Limits,
    pub host: Host,
    pub collations: Arc<Collations>,
    pub implicit_timezone: i16,
    /// Where the results are written as they are made (crate::xslt::ResultSink); every result goes there then, and
    /// none is kept in the outcome. None: they are kept.
    pub sink: Option<Arc<dyn crate::xslt::ResultSink>>,
    /// Read the source as a stream when the stylesheet lets it give what the tree would (Transformer::can_stream_source);
    /// else it is built as a tree.
    pub stream_source: bool,
}

impl TransformRequest {
    /// A request for the stylesheet with nothing else said: no source, no parameters, no limits but the defaults.
    pub fn new(stylesheet: StylesheetSource) -> Self {
        Self {
            stylesheet,
            source: None,
            params: Vec::new(),
            static_params: Vec::new(),
            initial: Initial::Default,
            packages: Vec::new(),
            assertions: false,
            base_output_uri: String::new(),
            dynamic_evaluation: true,
            allow_transform: true,
            allow_unstreamable: false,
            limits: Limits::default(),
            host: Host::default(),
            collations: Arc::default(),
            implicit_timezone: 0,
            sink: None,
            stream_source: false,
        }
    }
}

/// A result serialized: its URI, the encoding its output definition names, and its text before that encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Serialized {
    pub uri: String,
    pub encoding: String,
    pub text: String,
}

/// What a transformation gave.
pub struct TransformOutcome {
    /// The principal result as the transformation made it.
    pub principal: Sequence,
    pub principal_text: Serialized,
    /// The secondary results, in the order they were made.
    pub secondary: Vec<Serialized>,
    /// With TransformRequest::sink, the URIs of the results written to it, in the order they were begun (principal_text
    /// and secondary are empty then).
    pub written: Vec<String>,
    /// The messages xsl:message wrote, each as its string value, and whether it was a terminating one.
    pub messages: Vec<(String, bool)>,
    pub warnings: Vec<String>,
    /// The bytes the whole of it counted (0 when Limits::max_bytes is 0).
    pub bytes_made: u64,
    /// The source was read as a stream (TransformRequest::stream_source).
    pub streamed: bool,
}

/// Why a piece of work failed. code: the error's name ("XTSE0010", "KXLM0003", "XML-WF" ...; "KXIO0001" when a
/// file could not be read, "KXIO0002" for a request that cannot be honoured). text: the error as a line for a person - "<uri>:<line>:<column>: <message>" for a
/// document that is not well-formed; "<module>:<line>: <code>: <message>" for an error with a place in the
/// stylesheet (XPathError::describe); "<code>: <message>" for one with none; either way " (<line>:<column> in the
/// expression)" after it when the error has a place in an expression's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobError {
    pub code: String,
    pub text: String,
    /// Where the error is, when that is known: the URI of the stylesheet module, or of the document that is not
    /// well-formed, and the line in it (1-based); "" and 0 otherwise.
    pub file: String,
    pub line: u32,
    /// The messages xsl:message wrote before a transformation failed (TransformOutcome::messages for one that did
    /// not), the terminating one among them.
    pub messages: Vec<(String, bool)>,
}

impl JobError {
    /// A file that could not be read, or an input that is not there.
    pub(crate) fn input(text: impl Into<String>) -> Self {
        Self { code: "KXIO0001".to_owned(), text: text.into(), file: String::new(), line: 0, messages: Vec::new() }
    }

    /// A request that says something no job can do.
    pub fn request(message: &str) -> Self {
        Self { code: "KXIO0002".to_owned(), text: format!("KXIO0002: {message}"), file: String::new(), line: 0, messages: Vec::new() }
    }

    /// KXIO0002 for an implicit timezone that is none (XPath 3.1 allows -14:00 to +14:00).
    pub(crate) fn timezone_checked(minutes: i16) -> Result<(), Self> {
        if (-840..=840).contains(&minutes) { Ok(()) } else { Err(Self::request(&format!("the implicit timezone is {minutes} minutes from UTC: it is at most 840 either way"))) }
    }
}

impl From<XPathError> for JobError {
    fn from(e: XPathError) -> Self {
        let (file, line) = e.source.as_deref().map(|s| (s.module.to_string(), s.line)).unwrap_or_default();
        Self { text: e.describe(), code: e.code, file, line, messages: Vec::new() }
    }
}

impl From<XmlError> for JobError {
    fn from(e: XmlError) -> Self {
        Self { text: e.describe(), code: e.code.to_owned(), file: e.uri.clone(), line: e.line, messages: Vec::new() }
    }
}
