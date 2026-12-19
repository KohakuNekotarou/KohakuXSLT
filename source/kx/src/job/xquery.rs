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
use crate::serialize::SerializationParams;
use crate::tree::{Document, NodeRef};
use crate::xpath::fn_serialize::parameters;
use crate::xquery::apply::{Rebuilt, apply};
use crate::xquery::update::Primitive;
use crate::core::error::XPathError;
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
    /// What the updates it ends with change (XQuery Update Facility 3.0): the documents it read that they change,
    /// in the order of their URIs, then what fn:put puts, in the order called. Nothing is written.
    pub updated: Vec<Updated>,
    /// The bytes the whole of it counted (0 when Limits::max_bytes is 0).
    pub bytes_made: u64,
}

/// A document the updates of a query changed, or one fn:put puts.
pub struct Updated {
    /// Its text serialized (the default XML, or as fn:put's parameters ask), and its URI: the document URI of a
    /// document read ("" when it has none), where fn:put puts it.
    pub text: Serialized,
    /// Put by fn:put, not a document read.
    pub put: bool,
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
    let input = match &request.source {
        Some(input) => {
            let document = read::source(dc, &request.host, input)?;
            // fn:doc of its URI gives it, not a copy read again.
            dc.adopt_document(&document);
            dc.set_context_item(Item::Node(NodeRef::root(&document)));
            Some(document)
        }
        None => None,
    };
    let mut sc = StaticContext { base_uri, collations: Some(request.collations.clone()), ..StaticContext::default() };
    for (name, value) in &request.params {
        sc.variables.push(name.clone());
        dc.variables.push(value.clone().into());
    }
    let compiled = compile_xquery(&text, &sc, &dc.resources.clone())?;
    dc.applies_updates = true;
    let value = evaluate(&compiled, dc)?;
    let updated = updated(dc, input.as_ref())?;
    let params = compiled.output().cloned().unwrap_or_default();
    let meter = dc.meter();
    let serialized = serialize_metered(&value, &params, &mut || dc.tick(), &meter)?;
    Ok(XQueryOutcome { value, text: Serialized { uri: String::new(), encoding: params.encoding, text: serialized }, updated, bytes_made: dc.bytes_made() })
}

/// The updates the query ended with applied (section 3.2.2): each tree they change is built again, a tree the query
/// made only for its errors.
fn updated(dc: &mut DynamicContext, input: Option<&Arc<Document>>) -> Result<Vec<Updated>, XPathError> {
    let updates = std::mem::take(&mut dc.updates);
    if updates.is_empty() {
        return Ok(Vec::new());
    }
    let rebuilt = apply(&updates.iter().collect::<Vec<_>>(), dc)?;
    let mut read: Vec<&Rebuilt> = rebuilt.iter().filter(|r| input.is_some_and(|i| Arc::ptr_eq(i, &r.before)) || dc.read_document(&r.before)).collect();
    let meter = dc.meter();
    let mut serialized = |node: NodeRef, uri: &str, params: &SerializationParams, put: bool| -> Result<Updated, XPathError> {
        let text = serialize_metered(&[Item::Node(node)], params, &mut || dc.tick(), &meter)?;
        Ok(Updated { text: Serialized { uri: uri.to_owned(), encoding: params.encoding.clone(), text }, put })
    };
    read.sort_by(|a, b| a.before.document_uri().cmp(&b.before.document_uri()));
    let mut updated = Vec::new();
    for r in read {
        updated.push(serialized(NodeRef::root(&r.after), r.before.document_uri().unwrap_or_default(), &SerializationParams::default(), false)?);
    }
    for p in &updates {
        if let Primitive::Put { node, uri, params } = p {
            let node = rebuilt.iter().find(|r| Arc::ptr_eq(&r.before, &node.doc)).map_or_else(|| node.clone(), |r| r.moved(node));
            updated.push(serialized(node, uri, &parameters(Some(params))?, true)?);
        }
    }
    Ok(updated)
}
