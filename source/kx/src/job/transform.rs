//! A transformation as one piece of work: its stylesheet and its source read, the stylesheet compiled and run, the
//! results serialized - in one execution scope, so that one deadline and one count of bytes made hold for all of it.

use std::sync::Arc;

use super::read::{self, Reading};
use super::{JobError, Serialized, SourceInput, StylesheetSource, TransformOutcome, TransformRequest};
use crate::tree::{Document, NodeRef};
use crate::xdm::item::{Item, string_value};
use crate::xpath::DynamicContext;
use crate::xpath::resources::Resources;
use crate::host::may_read_named_file;
use crate::xslt::{CompileOptions, Message, PackageSource, StreamedSource, TransformFn, Transformer, associated_module, compile_within};

/// Runs the transformation on the calling thread, which needs the stack an evaluation needs
/// (query::EVALUATION_STACK).
pub fn transform(request: &TransformRequest) -> Result<TransformOutcome, JobError> {
    JobError::timezone_checked(request.implicit_timezone)?;
    let resources = Arc::new(Resources { decoder: request.host.decoder.clone(), ..Resources::files() });
    let mut dc = DynamicContext::default();
    dc.resources = resources.clone();
    dc.limits = request.limits.clone();
    dc.implicit_timezone = request.implicit_timezone;
    dc.collations = request.collations.clone();
    dc.begin_outer()?;
    let mut work = Work { request, resources, dc: &mut dc, messages: Vec::new() };
    let outcome = work.run();
    let messages = work.messages;
    dc.end_outer();
    match outcome {
        Ok(outcome) => Ok(TransformOutcome { messages, ..outcome }),
        Err(e) => Err(JobError { messages, ..e }),
    }
}

struct Work<'a> {
    request: &'a TransformRequest,
    resources: Arc<Resources>,
    /// The scope all of it runs in.
    dc: &'a mut DynamicContext,
    /// What xsl:message wrote, each as its string value, and whether it was a terminating one: kept here so that
    /// an error after them does not lose them.
    messages: Vec<(String, bool)>,
}

fn told(messages: &[Message]) -> Vec<(String, bool)> {
    messages.iter().map(|m| (m.content.iter().map(|item| string_value(item).unwrap_or_default()).collect(), m.terminate)).collect()
}

impl Work<'_> {
    fn file(&mut self, path: &str) -> Result<(Arc<Document>, String), JobError> {
        read::file(self.dc, &self.request.host, path, Reading::Stylesheet)
    }

    fn source(&mut self, input: &SourceInput) -> Result<Arc<Document>, JobError> {
        read::source(self.dc, &self.request.host, input)
    }

    fn run(&mut self) -> Result<TransformOutcome, JobError> {
        let request = self.request;
        let mut source = None;
        let (module, base_uri) = match &request.stylesheet {
            StylesheetSource::File(path) => self.file(path)?,
            StylesheetSource::Associated => {
                let document = self.source(request.source.as_ref().ok_or_else(|| JobError::input("no document"))?)?;
                let module = associated_module(&document, &self.resources)?;
                let module = module.ok_or_else(|| JobError::input("the document names no XSLT stylesheet (an xml-stylesheet processing instruction before its outermost element)"))?;
                self.dc.charge(module.bytes())?;
                source = Some(document);
                let base_uri = module.base_uri().to_owned();
                (module, base_uri)
            }
        };
        let mut packages = Vec::new();
        for path in &request.packages {
            let (doc, base_uri) = self.file(path)?;
            packages.push(PackageSource { doc, base_uri, name: None, version: None });
        }
        let compile_options = CompileOptions {
            base_uri,
            resources: self.resources.clone(),
            static_params: request.static_params.clone(),
            packages,
            dynamic_evaluation: request.dynamic_evaluation,
            allow_transform: request.allow_transform,
            limits: request.limits.clone(),
            allow_unstreamable: request.allow_unstreamable,
        };
        let compiled = compile_within(&module, &compile_options, Some(self.dc))?;
        let mut transformer = Transformer::new(compiled);
        transformer.params = request.params.clone();
        transformer.initial = request.initial.clone();
        transformer.assertions = request.assertions;
        transformer.base_output_uri = request.base_output_uri.clone();
        transformer.sink = request.sink.clone();
        match (&request.source, source) {
            (Some(input), None) if request.stream_source && transformer.can_stream_source() => transformer.stream_source = Some(streamed(input)?),
            (Some(input), read) => {
                let document = match read {
                    Some(read) => read,
                    None => self.source(input)?,
                };
                transformer.global_context_item = Some(Item::Node(NodeRef::root(&document)));
            }
            (None, _) => {}
        }
        // fn:transform may name the packages given (package-name).
        self.dc.transform_host = Some(Arc::new(TransformFn { packages: compile_options.packages.clone(), dynamic_evaluation: request.dynamic_evaluation, allow_unstreamable: compile_options.allow_unstreamable }));
        let mut written = Vec::new();
        let ran = transformer.run_telling(self.dc, &mut written);
        self.messages = told(ran.as_ref().map_or(&written, |results| &results.messages));
        let results = ran?;
        let format = results.principal_format.clone().unwrap_or_else(|| transformer.output_format());
        let mut principal_text = Serialized { uri: request.base_output_uri.clone(), encoding: format.params.encoding.clone(), text: String::new() };
        if !results.written.contains(&request.base_output_uri) {
            principal_text.text = transformer.serialize(&results, self.dc)?;
        }
        let mut secondary = Vec::with_capacity(results.secondary.len());
        for s in &results.secondary {
            secondary.push(Serialized { uri: s.uri.clone(), encoding: s.format.params.encoding.clone(), text: transformer.serialize_secondary(s, self.dc)? });
        }
        let mut written = results.written;
        // The results kept (made in an xsl:try, or by a method that needs the items) go to the sink too.
        if let Some(sink) = &request.sink {
            let kept = (!written.contains(&principal_text.uri)).then_some((principal_text, &format.params)).into_iter();
            for (text, params) in kept.chain(secondary.drain(..).zip(results.secondary.iter().map(|s| &s.format.params))) {
                let mut to = sink.open(&text.uri, params)?;
                to.write(&text.text)?;
                to.close()?;
                written.push(text.uri);
            }
            principal_text = Serialized { uri: request.base_output_uri.clone(), encoding: format.params.encoding.clone(), text: String::new() };
        }
        Ok(TransformOutcome { principal: results.principal, principal_text, secondary, written, messages: Vec::new(), warnings: results.warnings, bytes_made: self.dc.bytes_made(), streamed: transformer.stream_source.is_some() })
    }
}

/// The source as Transformer::stream_source reads it: a file as it is read, or the bytes given.
fn streamed(input: &SourceInput) -> Result<StreamedSource, JobError> {
    Ok(match input {
        SourceInput::File(path) => {
            may_read_named_file(path).map_err(JobError::input)?;
            let path = path.clone();
            StreamedSource {
                uri: read::file_uri(&path),
                open: Arc::new(move || std::fs::File::open(&path).map(|f| Box::new(f) as Box<dyn std::io::Read + Send>).map_err(|e| format!("cannot read {path}: {e}"))),
            }
        }
        SourceInput::Bytes { bytes, base_uri } => {
            let bytes = bytes.clone();
            StreamedSource { uri: base_uri.clone(), open: Arc::new(move || Ok(Box::new(std::io::Cursor::new(bytes.clone())) as Box<dyn std::io::Read + Send>)) }
        }
    })
}
