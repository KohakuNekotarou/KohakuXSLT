//! A transformation as one piece of work: its stylesheet and its source read, the stylesheet compiled and run, the
//! results serialized - in one execution scope, so that one deadline and one count of bytes made hold for all of it.

use std::path::Path;
use std::sync::Arc;

use super::{JobError, Serialized, SourceInput, StylesheetSource, TransformOutcome, TransformRequest};
use crate::api::options;
use crate::core::meter::bytes_limit_error;
use crate::host::{file_uri_of, read_file};
use crate::tree::{Document, NodeRef, parse_document, parse_document_at};
use crate::xdm::item::{Item, string_value};
use crate::xpath::DynamicContext;
use crate::xpath::resources::Resources;
use crate::xslt::{CompileOptions, PackageSource, TransformFn, Transformer, associated_module, compile_within};

/// Runs the transformation on the calling thread, which needs the stack an evaluation needs
/// (query::EVALUATION_STACK).
pub fn transform(request: &TransformRequest) -> Result<TransformOutcome, JobError> {
    let resources = Arc::new(Resources { decoder: request.host.decoder.clone(), ..Resources::files() });
    let mut dc = DynamicContext::default();
    dc.resources = resources.clone();
    dc.limits = request.limits.clone();
    dc.implicit_timezone = request.implicit_timezone;
    dc.collations = request.collations.clone();
    dc.begin_outer()?;
    let outcome = Work { request, resources, dc: &mut dc }.run();
    dc.end_outer();
    outcome
}

/// The file: URI of path, made absolute against the current folder.
fn file_uri(path: &str) -> String {
    let path = Path::new(path);
    file_uri_of(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// How a document read is to be parsed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// A stylesheet module: as it is written, white space in element content kept.
    Stylesheet,
    /// A source: the data model's tree, with the URI it was read from as its document URI.
    Source,
}

struct Work<'a> {
    request: &'a TransformRequest,
    resources: Arc<Resources>,
    /// The scope all of it runs in.
    dc: &'a mut DynamicContext,
}

impl Work<'_> {
    /// KXLM0003 when a file or a text of bytes is more than the scope may still make: it is not read then.
    fn room_for(&self, bytes: u64) -> Result<(), JobError> {
        if bytes > self.dc.bytes_left() { Err(bytes_limit_error(self.dc.limits.max_bytes).into()) } else { Ok(()) }
    }

    /// The document bytes hold, read from uri: counted.
    fn parsed(&mut self, bytes: &[u8], uri: &str, reading: Reading) -> Result<Arc<Document>, JobError> {
        self.room_for(bytes.len() as u64)?;
        let doc = match reading {
            Reading::Stylesheet => parse_document(bytes, &options(uri, &self.request.host, true))?,
            Reading::Source if uri.is_empty() => parse_document(bytes, &options(uri, &self.request.host, false))?,
            Reading::Source => parse_document_at(bytes, &options(uri, &self.request.host, false), uri)?,
        };
        self.dc.charge(doc.bytes())?;
        Ok(doc)
    }

    /// The document in the file at path, and the file's URI.
    fn file(&mut self, path: &str, reading: Reading) -> Result<(Arc<Document>, String), JobError> {
        // A file whose size cannot be asked is read, and the reading says what is wrong with it.
        if let Ok(about) = std::fs::metadata(path) {
            self.room_for(about.len())?;
        }
        let bytes = read_file(path).map_err(JobError::input)?;
        let uri = file_uri(path);
        Ok((self.parsed(&bytes, &uri, reading)?, uri))
    }

    fn source(&mut self, input: &SourceInput) -> Result<Arc<Document>, JobError> {
        match input {
            SourceInput::File(path) => Ok(self.file(path, Reading::Source)?.0),
            SourceInput::Bytes { bytes, base_uri } => self.parsed(bytes, base_uri, Reading::Source),
        }
    }

    fn run(mut self) -> Result<TransformOutcome, JobError> {
        let request = self.request;
        let mut source = None;
        let (module, base_uri) = match &request.stylesheet {
            StylesheetSource::File(path) => self.file(path, Reading::Stylesheet)?,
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
            let (doc, base_uri) = self.file(path, Reading::Stylesheet)?;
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
        };
        let compiled = compile_within(&module, &compile_options, Some(self.dc))?;
        let mut transformer = Transformer::new(compiled);
        transformer.params = request.params.clone();
        transformer.initial = request.initial.clone();
        transformer.assertions = request.assertions;
        transformer.base_output_uri = request.base_output_uri.clone();
        if let Some(input) = &request.source {
            let document = match source {
                Some(read) => read,
                None => self.source(input)?,
            };
            transformer.global_context_item = Some(Item::Node(NodeRef::root(&document)));
        }
        // fn:transform may name the packages given (package-name).
        self.dc.transform_host = Some(Arc::new(TransformFn { packages: compile_options.packages.clone(), dynamic_evaluation: request.dynamic_evaluation }));
        let results = transformer.run(self.dc)?;
        let format = results.principal_format.clone().unwrap_or_else(|| transformer.output_format());
        let principal_text = Serialized { uri: request.base_output_uri.clone(), encoding: format.params.encoding, text: transformer.serialize(&results, self.dc)? };
        let mut secondary = Vec::with_capacity(results.secondary.len());
        for s in &results.secondary {
            secondary.push(Serialized { uri: s.uri.clone(), encoding: s.format.params.encoding.clone(), text: transformer.serialize_secondary(s, self.dc)? });
        }
        let messages = results.messages.iter().map(|m| (m.content.iter().map(|item| string_value(item).unwrap_or_default()).collect(), m.terminate)).collect();
        Ok(TransformOutcome { principal: results.principal, principal_text, secondary, messages, warnings: results.warnings, bytes_made: self.dc.bytes_made() })
    }
}
