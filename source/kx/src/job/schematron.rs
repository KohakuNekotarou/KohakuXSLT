//! A validation as one piece of work: the schema and the document read, the schema made a stylesheet
//! (crate::schematron), compiled and run on the document, and the report finished and serialized - in one execution
//! scope, as a transformation is.

use std::sync::Arc;

use super::read::{self, Reading};
use super::{JobError, SourceInput};
use crate::api::Host;
use crate::collation::Collations;
use crate::core::error::XPathError;
use crate::host::file_uri_path;
use crate::schematron::{Binding, Findings, ReportLimits, SchemaOptions, Translated, finish, translate};
use crate::serialize::xml::{SerializeOptions, serialize_node};
use crate::tree::{Document, NodeRef};
use crate::xdm::item::{Item, QNameValue, Sequence, string_value};
use crate::xpath::resources::Resources;
use crate::xpath::{DynamicContext, Limits};
use crate::xslt::{CompileOptions, Transformer, compile_within};

/// A document to validate against a Schematron schema.
#[derive(Clone)]
pub struct SchematronRequest {
    /// The path of the schema's file.
    pub schema: String,
    pub source: SourceInput,
    /// The phase: None for the schema's default; "#ALL" for every pattern.
    pub phase: Option<String>,
    /// The binding a schema without queryBinding is read with.
    pub without_binding: Binding,
    /// Values for the schema's own variables (sch:let in sch:schema), by name.
    pub params: Vec<(QNameValue, Sequence)>,
    pub report: ReportLimits,
    pub limits: Limits,
    pub host: Host,
    pub collations: Arc<Collations>,
    pub implicit_timezone: i16,
}

impl SchematronRequest {
    pub fn new(schema: String, source: SourceInput) -> Self {
        Self {
            schema,
            source,
            phase: None,
            without_binding: Binding::Xslt,
            params: Vec::new(),
            report: ReportLimits::default(),
            limits: Limits::default(),
            host: Host::default(),
            collations: Arc::default(),
            implicit_timezone: 0,
        }
    }
}

/// What a validation gave.
pub struct SchematronOutcome {
    /// The SVRL report, serialized.
    pub svrl: String,
    pub findings: Findings,
    /// The phase in effect and the binding the schema was read with.
    pub phase: String,
    pub binding: Binding,
    /// What xsl:message (in the schema's XSLT) wrote.
    pub messages: Vec<(String, bool)>,
    pub warnings: Vec<String>,
    pub bytes_made: u64,
}

/// Validates on the calling thread, which needs the stack an evaluation needs (query::EVALUATION_STACK).
pub fn schematron(request: &SchematronRequest) -> Result<SchematronOutcome, JobError> {
    in_scope(request, |dc, request| {
        let (translated, base_uri) = read_schema(dc, request)?;
        let placed = |e: XPathError| JobError::from(translated.placed(e));
        let instance = read::source_as(dc, &request.host, &request.source, Reading::SourceWithLines)?;
        let compiled = compile_within(&translated.stylesheet, &compile_options(dc, request, base_uri), Some(dc)).map_err(placed)?;
        let mut transformer = Transformer::new(compiled);
        transformer.params = request.params.clone();
        transformer.global_context_item = Some(Item::Node(NodeRef::root(&instance)));
        let mut written = Vec::new();
        let ran = transformer.run_telling(dc, &mut written);
        let told = |ms: &[crate::xslt::Message]| ms.iter().map(|m| (m.content.iter().map(|item| string_value(item).unwrap_or_default()).collect(), m.terminate)).collect::<Vec<_>>();
        let messages = told(ran.as_ref().map_or(&written, |results| &results.messages));
        let mut results = ran.map_err(|e| JobError { messages: messages.clone(), ..placed(e) })?;
        let Some(Item::Node(report)) = results.principal.first() else {
            return Err(XPathError::new("KXIN0001", "the validation made no report").into());
        };
        let report = report.doc.clone();
        let (finished, findings) = finish(&report, Some(&instance), &request.report, &mut || dc.tick())?;
        results.principal = vec![Item::Node(NodeRef::root(&finished))];
        let svrl = transformer.serialize(&results, dc)?;
        let mut warnings = translated.warnings.clone();
        warnings.extend(results.warnings.iter().cloned());
        Ok(SchematronOutcome { svrl, findings, phase: translated.phase.clone(), binding: translated.binding, messages, warnings, bytes_made: dc.bytes_made() })
    })
}

/// The stylesheet the schema is made (for a person to read: what a validation compiles and runs).
pub fn schematron_stylesheet(request: &SchematronRequest) -> Result<String, JobError> {
    in_scope(request, |dc, request| {
        let (translated, _) = read_schema(dc, request)?;
        Ok(serialize_node(&NodeRef::root(&translated.stylesheet), &SerializeOptions { omit_xml_declaration: false }))
    })
}

fn in_scope<T>(request: &SchematronRequest, work: impl FnOnce(&mut DynamicContext, &SchematronRequest) -> Result<T, JobError>) -> Result<T, JobError> {
    JobError::timezone_checked(request.implicit_timezone)?;
    let mut dc = DynamicContext::default();
    dc.resources = Arc::new(Resources { decoder: request.host.decoder.clone(), ..Resources::files() });
    dc.limits = request.limits.clone();
    dc.implicit_timezone = request.implicit_timezone;
    dc.collations = request.collations.clone();
    dc.begin_outer()?;
    let outcome = work(&mut dc, request);
    dc.end_outer();
    outcome
}

fn compile_options(dc: &DynamicContext, request: &SchematronRequest, base_uri: String) -> CompileOptions {
    CompileOptions {
        base_uri,
        resources: dc.resources.clone(),
        static_params: Vec::new(),
        packages: Vec::new(),
        // A schema is a description of documents: it evaluates no XPath it makes up and runs no other stylesheet.
        dynamic_evaluation: false,
        allow_transform: false,
        limits: request.limits.clone(),
    }
}

/// The schema read and translated, and its URI; its inclusions read from files.
fn read_schema(dc: &mut DynamicContext, request: &SchematronRequest) -> Result<(Translated, String), JobError> {
    let (doc, uri) = read::file(dc, &request.host, &request.schema, Reading::Stylesheet)?;
    let options = SchemaOptions { phase: request.phase.clone(), without_binding: request.without_binding };
    let host = request.host.clone();
    let mut failed: Option<JobError> = None;
    let translated = {
        let mut load = |target: &str| -> Result<Arc<Document>, XPathError> {
            let path = file_uri_path(target).map_err(|e| XPathError::new("KXSC0004", format!("{target}: {e}")))?;
            match read::file(dc, &host, &path.to_string_lossy(), Reading::Stylesheet) {
                Ok((doc, _)) => Ok(doc),
                Err(e) => {
                    let text = e.text.clone();
                    failed = Some(e);
                    Err(XPathError::new("KXSC0004", format!("{target}: {text}")))
                }
            }
        };
        translate(&doc, &uri, &options, &mut load)
    };
    match translated {
        Ok(t) => Ok((t, uri)),
        // A limit that stopped the reading is that limit's error, not the inclusion's.
        Err(_) if failed.as_ref().is_some_and(|f| f.code.starts_with("KXLM")) => Err(failed.unwrap_or_else(|| JobError::input(""))),
        Err(e) => Err(e.into()),
    }
}
