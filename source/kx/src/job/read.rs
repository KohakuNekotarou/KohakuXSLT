//! What a job reads: a file or bytes made a document inside the job's scope, checked against what the scope may
//! still make before it is read, and counted once it is.

use std::path::Path;
use std::sync::Arc;

use super::{JobError, SourceInput};
use crate::api::{Host, options, stylesheet_options};
use crate::core::meter::bytes_limit_error;
use crate::host::{file_uri_of, may_read_named_file, read_file};
use crate::tree::{Document, parse_document, parse_document_at};
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;

/// The file: URI of path, made absolute against the current folder.
pub(super) fn file_uri(path: &str) -> String {
    let path = Path::new(path);
    file_uri_of(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// How a document read is to be parsed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    /// A stylesheet module: as it is written, white space in element content kept, with the lines of its elements.
    Stylesheet,
    /// A source: the data model's tree, with the URI it was read from as its document URI.
    Source,
    /// A source whose elements' lines are kept (a document validated: the report says where).
    SourceWithLines,
}

/// KXLM0003 when a file or a text of bytes is more than the scope may still make: it is not read then.
fn room_for(dc: &DynamicContext, bytes: u64) -> Result<(), JobError> {
    if bytes > dc.bytes_left() { Err(bytes_limit_error(dc.limits.max_bytes).into()) } else { Ok(()) }
}

/// The document bytes hold, read from uri: counted.
fn parsed(dc: &mut DynamicContext, host: &Host, bytes: &[u8], uri: &str, reading: Reading) -> Result<Arc<Document>, JobError> {
    room_for(dc, bytes.len() as u64)?;
    let base = match reading {
        Reading::Stylesheet => stylesheet_options(uri, host),
        Reading::Source => options(uri, host, false),
        Reading::SourceWithLines => ParseOptions { element_lines: true, ..options(uri, host, false) },
    };
    let options = ParseOptions { stop: dc.stop_hook(), ..base };
    let read = match reading {
        Reading::Source | Reading::SourceWithLines if !uri.is_empty() => parse_document_at(bytes, &options, uri),
        _ => parse_document(bytes, &options),
    };
    let doc = match read {
        Ok(doc) => doc,
        Err(e) => {
            // A reading that was stopped: the scope says why (cancelled, past its time limit, or holding too much).
            dc.check_stopped()?;
            return Err(e.into());
        }
    };
    dc.charge(doc.bytes())?;
    Ok(doc)
}

/// The document in the file at path, and the file's URI.
pub(super) fn file(dc: &mut DynamicContext, host: &Host, path: &str, reading: Reading) -> Result<(Arc<Document>, String), JobError> {
    // Before anything touches the path: asking a device its size opens it.
    may_read_named_file(path).map_err(JobError::input)?;
    // A file whose size cannot be asked is read, and the reading says what is wrong with it.
    if let Ok(about) = std::fs::metadata(path) {
        room_for(dc, about.len())?;
    }
    let bytes = read_file(path).map_err(JobError::input)?;
    let uri = file_uri(path);
    Ok((parsed(dc, host, &bytes, &uri, reading)?, uri))
}

/// A source document.
pub(super) fn source(dc: &mut DynamicContext, host: &Host, input: &SourceInput) -> Result<Arc<Document>, JobError> {
    source_as(dc, host, input, Reading::Source)
}

/// A source document, read as reading says.
pub(super) fn source_as(dc: &mut DynamicContext, host: &Host, input: &SourceInput, reading: Reading) -> Result<Arc<Document>, JobError> {
    match input {
        SourceInput::File(path) => Ok(file(dc, host, path, reading)?.0),
        SourceInput::Bytes { bytes, base_uri } => parsed(dc, host, bytes, base_uri, reading),
    }
}
