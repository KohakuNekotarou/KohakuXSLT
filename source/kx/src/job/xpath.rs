//! An XPath expression evaluated over a document, as one piece of work.

use std::sync::Arc;

use super::{JobError, SourceInput, read};
use crate::api::Host;
use crate::collation::Collations;
use crate::tree::NodeRef;
use crate::xdm::item::{Item, Sequence};
use crate::xpath::describe::describe_sequence_within;
use crate::xpath::resources::Resources;
use crate::xpath::{DynamicContext, Limits, StaticContext, compile_xpath, evaluate};

/// An expression to evaluate.
#[derive(Clone)]
pub struct XPathRequest {
    pub expression: String,
    /// The document that is the context item, when there is one; relative URIs are resolved against its URI.
    pub source: Option<SourceInput>,
    /// The limits of the whole of it: reading the document and evaluating.
    pub limits: Limits,
    pub host: Host,
    pub collations: Arc<Collations>,
    pub implicit_timezone: i16,
}

impl XPathRequest {
    /// A request for the expression with nothing else said.
    pub fn new(expression: impl Into<String>) -> Self {
        Self { expression: expression.into(), source: None, limits: Limits::default(), host: Host::default(), collations: Arc::default(), implicit_timezone: 0 }
    }
}

/// What an expression gave: its value, and the value as a line for a person (cut past a mebibyte).
pub struct XPathOutcome {
    pub value: Sequence,
    pub text: String,
}

/// The most bytes of XPathOutcome::text.
const TEXT_BYTES: usize = 1 << 20;

/// Evaluates the expression on the calling thread, which needs the stack an evaluation needs
/// (query::EVALUATION_STACK): the document read and the expression evaluated in one execution scope.
pub fn xpath(request: &XPathRequest) -> Result<XPathOutcome, JobError> {
    JobError::timezone_checked(request.implicit_timezone)?;
    let mut dc = DynamicContext::default();
    dc.resources = Arc::new(Resources { decoder: request.host.decoder.clone(), ..Resources::files() });
    dc.limits = request.limits.clone();
    dc.implicit_timezone = request.implicit_timezone;
    dc.collations = request.collations.clone();
    dc.begin_outer()?;
    let outcome = evaluated(request, &mut dc);
    dc.end_outer();
    outcome
}

fn evaluated(request: &XPathRequest, dc: &mut DynamicContext) -> Result<XPathOutcome, JobError> {
    let mut base_uri = String::new();
    if let Some(input) = &request.source {
        let document = read::source(dc, &request.host, input)?;
        base_uri = document.base_uri().to_owned();
        // fn:doc of its URI gives it, not a copy read again.
        dc.adopt_document(&document);
        dc.set_context_item(Item::Node(NodeRef::root(&document)));
    }
    let compiled = compile_xpath(&request.expression, &StaticContext { base_uri, ..StaticContext::default() })?;
    let value = evaluate(&compiled, dc)?;
    let text = describe_sequence_within(&value, TEXT_BYTES);
    Ok(XPathOutcome { value, text })
}
