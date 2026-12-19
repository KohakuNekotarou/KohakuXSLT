//! An XQuery query run over a document, as one piece of work: the query read and compiled, run, and its result
//! serialized as its output declarations ask.

use std::sync::Arc;

use super::read::{self, file_uri};
use super::{JobError, Serialized, SourceInput};
use crate::api::Host;
use crate::collation::Collations;
use crate::core::xmlchars::XmlVersion;
use crate::host::{may_read_named_file, read_file};
use crate::serialize::serialize_metered;
use crate::tree::NodeRef;
use crate::xdm::item::{Item, QNameValue, Sequence};
use crate::xpath::resources::{Resources, TextResource};
use crate::xpath::text_decode::decode_text;
use crate::xpath::{DynamicContext, Limits, StaticContext, compile_xquery, evaluate};

/// Where a query's text is.
#[derive(Clone, Debug)]
pub enum QuerySource {
    /// The file at the path: the modules it imports are found against its URI.
    File(String),
    /// The text itself, with the base URI its imports are found against ("" for none).
    Text { text: String, base_uri: String },
}

/// A query to run.
#[derive(Clone)]
pub struct XQueryRequest {
    pub query: QuerySource,
    /// The document that is the context item, when there is one.
    pub source: Option<SourceInput>,
    /// The values of the query's external variables.
    pub params: Vec<(QNameValue, Sequence)>,
    /// The limits of the whole of it: reading, compiling, running and serializing.
    pub limits: Limits,
    pub host: Host,
    pub collations: Arc<Collations>,
    pub implicit_timezone: i16,
}

impl XQueryRequest {
    /// A request for the query with nothing else said.
    pub fn new(query: QuerySource) -> Self {
        Self { query, source: None, params: Vec::new(), limits: Limits::default(), host: Host::default(), collations: Arc::default(), implicit_timezone: 0 }
    }
}

/// What a query gave: its value, and the value serialized (its URI "").
pub struct XQueryOutcome {
    pub value: Sequence,
    pub text: Serialized,
    /// The bytes the whole of it counted (0 when Limits::max_bytes is 0).
    pub bytes_made: u64,
}

/// Runs the query on the calling thread, which needs the stack an evaluation needs (query::EVALUATION_STACK).
pub fn xquery(request: &XQueryRequest) -> Result<XQueryOutcome, JobError> {
    JobError::timezone_checked(request.implicit_timezone)?;
    let mut dc = DynamicContext::default();
    dc.resources = Arc::new(Resources { decoder: request.host.decoder.clone(), ..Resources::files() });
    dc.limits = request.limits.clone();
    dc.implicit_timezone = request.implicit_timezone;
    dc.collations = request.collations.clone();
    dc.begin_outer()?;
    let outcome = run(request, &mut dc);
    dc.end_outer();
    outcome
}

fn run(request: &XQueryRequest, dc: &mut DynamicContext) -> Result<XQueryOutcome, JobError> {
    let (text, base_uri) = match &request.query {
        QuerySource::File(path) => {
            may_read_named_file(path).map_err(JobError::input)?;
            let bytes = read_file(path).map_err(JobError::input)?;
            dc.charge(bytes.len() as u64)?;
            let text = decode_text(&TextResource { bytes, ..TextResource::default() }, None, request.host.decoder.as_ref(), XmlVersion::V1_0)
                .map_err(|e| JobError::input(format!("{path}: {}", e.message)))?;
            (text, file_uri(path))
        }
        QuerySource::Text { text, base_uri } => (text.clone(), base_uri.clone()),
    };
    if let Some(input) = &request.source {
        let document = read::source(dc, &request.host, input)?;
        // fn:doc of its URI gives it, not a copy read again.
        dc.adopt_document(&document);
        dc.set_context_item(Item::Node(NodeRef::root(&document)));
    }
    let mut sc = StaticContext { base_uri, collations: Some(request.collations.clone()), ..StaticContext::default() };
    for (name, value) in &request.params {
        sc.variables.push(name.clone());
        dc.variables.push(value.clone().into());
    }
    let compiled = compile_xquery(&text, &sc, &dc.resources.clone())?;
    let value = evaluate(&compiled, dc)?;
    let params = compiled.output().cloned().unwrap_or_default();
    let meter = dc.meter();
    let serialized = serialize_metered(&value, &params, &mut || dc.tick(), &meter)?;
    Ok(XQueryOutcome { value, text: Serialized { uri: String::new(), encoding: params.encoding, text: serialized }, bytes_made: dc.bytes_made() })
}
