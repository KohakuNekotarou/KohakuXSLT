//! The jobs of the C entry points (kx_c.h): a transformation, an XPath expression or an XQuery query on a thread of
//! the library's own, started from a request the caller fills in and read once it has ended. What the caller reads - the error,
//! the result's bytes, the messages - is made ready when a wait first sees the job ended, and lasts as long as the
//! job does.

use std::borrow::Cow;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulonglong, c_void};
use std::mem::MaybeUninit;
use std::sync::Arc;
use std::time::Duration;

use kx::collation::Collations;
use kx::core::error::XPathError;
use kx::core::xmlchars::is_ncname;
use kx::job::{Finished, Job, JobError, QuerySource, Serialized, Shape, SourceInput, StylesheetSource, TransformOutcome, TransformRequest, XPathRequest, XQueryRequest, emit, shape, stylesheet_version};
use kx::serialize::SerializationParams;
use kx::serialize::encoding::encoded;
use kx::xdm::item::{Atomic, Item, QNameValue, Sequence};
use kx::xdm::types::Type;
use kx::xml::{Name, NamespaceDecl, Receiver};
use kx::xpath::{HELD_TIMES, Limits};
use kx::xslt::Initial;

use crate::{give, guarded, host, reported, text_arg};

/// What a request that says 0 for a limit gets.
const DEFAULT_TIME_MS: u32 = 120_000;
/// The bytes a job may make when its request names none. Sized for a machine with 8 GB that runs InDesign beside the
/// job, which at its most may hold about three times as many; 1 GiB (1 << 30) suits a machine with more memory.
const DEFAULT_BYTES: u64 = 512 << 20;

const EMPTY: &CStr = c"";

/// kx_param.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KxParam {
    name: *const c_char,
    value: *const c_char,
}

/// kx_transform_request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KxTransformRequest {
    size: usize,
    stylesheet_path: *const c_char,
    source_path: *const c_char,
    source_bytes: *const c_char,
    source_length: usize,
    source_base_uri: *const c_char,
    params: *const KxParam,
    param_count: usize,
    initial_template: *const c_char,
    initial_mode: *const c_char,
    time_limit_ms: c_uint,
    max_bytes: c_ulonglong,
    forbid_evaluate: c_int,
    forbid_transform: c_int,
    base_output_uri: *const c_char,
    stream_source: c_int,
    output_sink: *const KxOutputSink,
    output_context: *mut c_void,
    allow_unstreamable: c_int,
}

/// kx_xpath_request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KxXPathRequest {
    size: usize,
    expression: *const c_char,
    source_path: *const c_char,
    source_bytes: *const c_char,
    source_length: usize,
    source_base_uri: *const c_char,
    time_limit_ms: c_uint,
    max_bytes: c_ulonglong,
}

/// kx_xquery_request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KxXQueryRequest {
    size: usize,
    query_path: *const c_char,
    query_text: *const c_char,
    query_base_uri: *const c_char,
    source_path: *const c_char,
    source_bytes: *const c_char,
    source_length: usize,
    source_base_uri: *const c_char,
    params: *const KxParam,
    param_count: usize,
    time_limit_ms: c_uint,
    max_bytes: c_ulonglong,
}

/// kx_result_events.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KxResultEvents {
    size: usize,
    start_element: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *const c_char)>,
    namespace_declaration: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char)>,
    attribute: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *const c_char, *const c_char, usize)>,
    characters: Option<unsafe extern "C" fn(*mut c_void, *const c_char, usize)>,
    comment: Option<unsafe extern "C" fn(*mut c_void, *const c_char, usize)>,
    processing_instruction: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, usize)>,
    end_element: Option<unsafe extern "C" fn(*mut c_void)>,
}

/// kx_output_sink.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KxOutputSink {
    size: usize,
    open: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> *mut c_void>,
    write: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char, usize) -> c_int>,
    close: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, c_int)>,
}

/// The caller's output sink and its context, which the job's thread calls.
#[derive(Clone, Copy)]
struct Sink {
    table: KxOutputSink,
    context: *mut c_void,
}

// SAFETY: kx_c.h asks the caller for a sink and a context that may be called from the job's thread while the job runs.
unsafe impl Send for Sink {}
// SAFETY: as above; the job calls the sink from its one thread.
unsafe impl Sync for Sink {}

/// A result the caller's sink takes: closed once, whether or not it was all written.
struct SinkResult {
    sink: Sink,
    handle: *mut c_void,
    encoding: String,
    complete: bool,
}

fn not_taken(message: &str) -> XPathError {
    XPathError::new("KXIO0004", message.to_owned())
}

impl kx::xslt::ResultSink for Sink {
    fn open(&self, uri: &str, params: &SerializationParams) -> Result<Box<dyn kx::xslt::ResultWriter>, XPathError> {
        let (uri, encoding) = (c_text(uri), c_text(&params.encoding.to_ascii_uppercase()));
        let open = self.table.open.ok_or_else(|| not_taken("the output sink has no open"))?;
        // SAFETY: the caller's open, as kx_c.h describes it.
        let handle = unsafe { open(self.context, uri.as_ptr(), encoding.as_ptr()) };
        if handle.is_null() {
            return Err(not_taken(&format!("the output sink did not take the result {}", uri.to_string_lossy())));
        }
        Ok(Box::new(SinkResult { sink: *self, handle, encoding: params.encoding.clone(), complete: false }))
    }
}

impl kx::xslt::ResultWriter for SinkResult {
    fn write(&mut self, text: &str) -> Result<(), XPathError> {
        let bytes = encoded(&self.encoding, text)?;
        let write = self.sink.table.write.ok_or_else(|| not_taken("the output sink has no write"))?;
        // SAFETY: the caller's write, as kx_c.h describes it; bytes outlive the call.
        match unsafe { write(self.sink.context, self.handle, bytes.as_ptr().cast(), bytes.len()) } {
            0 => Err(not_taken("the output sink did not take what was written")),
            _ => Ok(()),
        }
    }

    fn close(mut self: Box<Self>) -> Result<(), XPathError> {
        self.complete = true;
        Ok(())
    }
}

impl Drop for SinkResult {
    fn drop(&mut self) {
        if let Some(close) = self.sink.table.close {
            // SAFETY: the caller's close, as kx_c.h describes it, once for the handle its open gave.
            unsafe { close(self.sink.context, self.handle, c_int::from(self.complete)) };
        }
    }
}

/// The caller's request or table at p, read as far as the size it begins with says: what is past that is zero. A
/// size that ends inside a field (not a multiple of T's alignment) is taken down to one, so that no pointer is read
/// in part. None for NULL, and for a size that does not cover the size itself.
///
/// # Safety
/// p must be null or point to as many readable bytes as the usize it begins with says. T must be a repr(C) struct
/// that begins with that usize and is valid with every byte zero.
unsafe fn sized<T: Copy>(p: *const T) -> Option<T> {
    if p.is_null() {
        return None;
    }
    // SAFETY: p is not null and, by the contract above, begins with a readable usize.
    let size = unsafe { p.cast::<usize>().read_unaligned() };
    if size < size_of::<usize>() {
        return None;
    }
    let whole = size.min(size_of::<T>());
    let whole = whole - whole % align_of::<T>();
    let mut value = MaybeUninit::<T>::zeroed();
    // SAFETY: at most size bytes are read at p; no more than T holds are written; T is valid with the rest zero.
    unsafe {
        std::ptr::copy_nonoverlapping(p.cast::<u8>(), value.as_mut_ptr().cast::<u8>(), whole);
        Some(value.assume_init())
    }
}

/// A caller's string that may be left out (NULL).
///
/// # Safety
/// p must be null or point to a NUL-terminated string that stays valid during the call.
unsafe fn optional<'a>(p: *const c_char, what: &str) -> Result<Option<&'a str>, String> {
    if p.is_null() {
        return Ok(None);
    }
    // SAFETY: passed on from the caller's contract.
    unsafe { text_arg(p, what) }.map(Some)
}

/// A name as a request writes it: a local name, or Q{namespace-uri}local.
fn name(written: &str, what: &str) -> Result<QNameValue, String> {
    let (uri, local) = match written.strip_prefix("Q{").and_then(|rest| rest.split_once('}')) {
        Some((uri, local)) => (uri.trim(), local),
        None => ("", written),
    };
    if is_ncname(local) && !uri.contains('{') { Ok(QNameValue { prefix: String::new(), uri: uri.to_owned(), local: local.to_owned() }) } else { Err(format!("{what} {written:?} is no name")) }
}

/// Why a request is no job.
enum Refused {
    /// It is no request, with what is wrong with it: KXIO0002.
    Request(String),
    /// Its source in memory is length bytes, more than a job with the limit of max_bytes may hold: KXLM0003.
    Source { length: usize, max_bytes: u64 },
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Refused::Request(why)
    }
}

/// The source document a request names: a file, or bytes in memory (copied), which a job with the limit of max_bytes
/// may hold - more are refused before they are copied, as the job would be stopped for reading as many from a file.
///
/// # Safety
/// path and base_uri must be null or NUL-terminated; bytes must be null or point to length readable bytes.
unsafe fn source(path: *const c_char, bytes: *const c_char, length: usize, base_uri: *const c_char, max_bytes: u64) -> Result<Option<SourceInput>, Refused> {
    // SAFETY: passed on from the caller's contract.
    let path = unsafe { optional(path, "the source path") }?;
    match (path, bytes.is_null()) {
        (Some(_), false) => Err("the source is given both as a path and as bytes".to_owned().into()),
        (Some(path), true) => Ok(Some(SourceInput::File(path.to_owned()))),
        (None, true) => Ok(None),
        (None, false) => {
            if isize::try_from(length).is_err() {
                return Err("the source's length is more than memory holds".to_owned().into());
            }
            if u64::try_from(length).unwrap_or(u64::MAX) > max_bytes.saturating_mul(HELD_TIMES) {
                return Err(Refused::Source { length, max_bytes });
            }
            // SAFETY: passed on from the caller's contract.
            let base_uri = unsafe { optional(base_uri, "the source's base URI") }?.unwrap_or_default().to_owned();
            // SAFETY: bytes is not null and points to length readable bytes, by the contract above.
            let bytes = unsafe { std::slice::from_raw_parts(bytes.cast::<u8>(), length) };
            Ok(Some(SourceInput::Bytes { bytes: Arc::from(bytes), base_uri }))
        }
    }
}

/// The limits of a job: what the thread it runs on holds is counted by the library's allocator (kx-alloc).
fn limits(time_limit_ms: c_uint, max_bytes: c_ulonglong) -> Limits {
    Limits {
        time_limit_ms: if time_limit_ms == 0 { DEFAULT_TIME_MS } else { time_limit_ms },
        max_bytes: if max_bytes == 0 { DEFAULT_BYTES } else { max_bytes },
        held: Some(kx_alloc::held),
        ..Limits::default()
    }
}

/// The collations of a job: the Unicode Collation Algorithm from InDesign's ICU, when it is there.
fn collations() -> Arc<Collations> {
    Arc::new(Collations { uca: kx_win::icu::uca_provider(), ..Collations::default() })
}

/// The count parameters at p, each value an xs:untypedAtomic.
///
/// # Safety
/// p must be null or point to count parameters whose strings are NUL-terminated.
unsafe fn params(p: *const KxParam, count: usize) -> Result<Vec<(QNameValue, Sequence)>, Refused> {
    if p.is_null() && count != 0 {
        return Err("parameters are counted but not given".to_owned().into());
    }
    let mut given = Vec::with_capacity(count);
    for i in 0..count {
        // SAFETY: p points to count parameters, by the contract above, and their strings are NUL-terminated.
        let param = unsafe { p.add(i).read_unaligned() };
        let named = name(unsafe { text_arg(param.name, "a parameter's name") }?, "the parameter name")?;
        let value = unsafe { text_arg(param.value, "a parameter's value") }?;
        given.push((named, vec![Item::Atomic(Atomic::from_string(value, Type::UntypedAtomic))]));
    }
    Ok(given)
}

/// The transformation r asks for, everything it points to copied.
///
/// # Safety
/// Every pointer of r must be null or point to what kx_c.h says it points to.
unsafe fn transform_request(r: &KxTransformRequest) -> Result<TransformRequest, Refused> {
    // SAFETY: passed on from the caller's contract, here and below.
    let stylesheet = unsafe { optional(r.stylesheet_path, "the stylesheet path") }?;
    let mut request = TransformRequest::new(stylesheet.map_or(StylesheetSource::Associated, |path| StylesheetSource::File(path.to_owned())));
    request.limits = limits(r.time_limit_ms, r.max_bytes);
    request.source = unsafe { source(r.source_path, r.source_bytes, r.source_length, r.source_base_uri, request.limits.max_bytes) }?;
    request.params = unsafe { params(r.params, r.param_count) }?;
    let template = unsafe { optional(r.initial_template, "the initial template") }?;
    let mode = unsafe { optional(r.initial_mode, "the initial mode") }?;
    request.initial = match (template, mode) {
        (Some(_), Some(_)) => return Err("an initial template and an initial mode are both given".to_owned().into()),
        (Some(template), None) => Initial::Template(name(template, "the initial template")?),
        (None, Some("#unnamed")) => Initial::Mode { unnamed: true, name: None, select: None },
        (None, Some("#default")) => Initial::Mode { unnamed: false, name: None, select: None },
        (None, Some(mode)) => Initial::Mode { unnamed: false, name: Some(name(mode, "the initial mode")?), select: None },
        (None, None) => Initial::Default,
    };
    request.base_output_uri = unsafe { optional(r.base_output_uri, "the base output URI") }?.unwrap_or_default().to_owned();
    request.dynamic_evaluation = r.forbid_evaluate == 0;
    request.allow_transform = r.forbid_transform == 0;
    request.stream_source = r.stream_source != 0;
    // SAFETY: passed on from the caller's contract.
    if let Some(table) = unsafe { sized(r.output_sink) } {
        if table.open.is_none() || table.write.is_none() {
            return Err("the output sink has no open or no write".to_owned().into());
        }
        request.sink = Some(Arc::new(Sink { table, context: r.output_context }));
    }
    request.allow_unstreamable = r.allow_unstreamable != 0;
    request.host = host();
    request.collations = collations();
    request.implicit_timezone = kx_win::local_timezone_minutes();
    Ok(request)
}

/// The evaluation r asks for, everything it points to copied.
///
/// # Safety
/// Every pointer of r must be null or point to what kx_c.h says it points to.
unsafe fn xpath_request(r: &KxXPathRequest) -> Result<XPathRequest, Refused> {
    // SAFETY: passed on from the caller's contract, here and below.
    let mut request = XPathRequest::new(unsafe { text_arg(r.expression, "the expression") }?);
    request.limits = limits(r.time_limit_ms, r.max_bytes);
    request.source = unsafe { source(r.source_path, r.source_bytes, r.source_length, r.source_base_uri, request.limits.max_bytes) }?;
    request.host = host();
    request.collations = collations();
    request.implicit_timezone = kx_win::local_timezone_minutes();
    Ok(request)
}

/// The query r asks for, everything it points to copied.
///
/// # Safety
/// Every pointer of r must be null or point to what kx_c.h says it points to.
unsafe fn xquery_request(r: &KxXQueryRequest) -> Result<XQueryRequest, Refused> {
    // SAFETY: passed on from the caller's contract, here and below.
    let path = unsafe { optional(r.query_path, "the query path") }?;
    let text = unsafe { optional(r.query_text, "the query") }?;
    let query = match (path, text) {
        (Some(path), None) => QuerySource::File(path.to_owned()),
        (None, Some(text)) => QuerySource::Text { text: text.to_owned(), base_uri: unsafe { optional(r.query_base_uri, "the query's base URI") }?.unwrap_or_default().to_owned() },
        (Some(_), Some(_)) => return Err("the query is given both as a path and as text".to_owned().into()),
        (None, None) => return Err("there is no query".to_owned().into()),
    };
    let mut request = XQueryRequest::new(query);
    request.limits = limits(r.time_limit_ms, r.max_bytes);
    request.source = unsafe { source(r.source_path, r.source_bytes, r.source_length, r.source_base_uri, request.limits.max_bytes) }?;
    request.params = unsafe { params(r.params, r.param_count) }?;
    request.host = host();
    request.collations = collations();
    request.implicit_timezone = kx_win::local_timezone_minutes();
    Ok(request)
}

/// text for a caller to read as a C string; an interior NUL ends it.
fn c_text(text: &str) -> CString {
    let end = text.find('\0').unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

/// A secondary result as the caller reads it. bytes: None where they are the text's own (UTF-8).
struct Secondary {
    uri: CString,
    encoding: CString,
    bytes: Option<Vec<u8>>,
}

/// How a job ended, as the caller reads it.
struct Report {
    succeeded: bool,
    error: CString,
    error_code: CString,
    error_file: CString,
    error_line: u32,
    /// The principal result's bytes; None where they are its text's own (UTF-8, and an XPath job's line).
    result: Option<Vec<u8>>,
    encoding: CString,
    /// kx_job_result_shape's number.
    shape: c_int,
    secondary: Vec<Secondary>,
    messages: Vec<(CString, bool)>,
    warnings: Vec<CString>,
}

fn shape_number(principal: &[Item]) -> c_int {
    match shape(principal) {
        Shape::Empty => 0,
        Shape::OneElement => 1,
        Shape::TextAtTop => 2,
        Shape::ManyElements => 3,
        Shape::NotATree => 4,
    }
}

fn told(messages: &[(String, bool)]) -> Vec<(CString, bool)> {
    messages.iter().map(|(text, terminated)| (c_text(text), *terminated)).collect()
}

/// text in its encoding, where that is not the text itself.
fn bytes_of(serialized: &Serialized) -> Result<Option<Vec<u8>>, XPathError> {
    Ok(match encoded(&serialized.encoding, &serialized.text)? {
        Cow::Borrowed(_) => None,
        Cow::Owned(bytes) => Some(bytes),
    })
}

impl Report {
    fn failed(e: &JobError) -> Self {
        Report {
            succeeded: false,
            error: c_text(&e.text),
            error_code: c_text(&e.code),
            error_file: c_text(&e.file),
            error_line: e.line,
            result: None,
            encoding: CString::default(),
            shape: -1,
            secondary: Vec::new(),
            messages: told(&e.messages),
            warnings: Vec::new(),
        }
    }

    fn internal(message: &str) -> Self {
        Self::failed(&JobError { code: "KXIE0001".to_owned(), text: format!("KXIE0001: {message}"), file: String::new(), line: 0, messages: Vec::new() })
    }

    fn succeeded(result: Option<Vec<u8>>, encoding: &str, principal: &[Item]) -> Self {
        Report { succeeded: true, result, encoding: c_text(&encoding.to_ascii_uppercase()), shape: shape_number(principal), ..Self::failed(&JobError::request("")) }.without_error()
    }

    fn without_error(mut self) -> Self {
        (self.error, self.error_code) = (CString::default(), CString::default());
        self
    }

    /// A transformation that gave its results: they are put in their encodings, which may still fail it.
    fn transformed(outcome: &TransformOutcome) -> Result<Self, XPathError> {
        let mut report = Self::succeeded(bytes_of(&outcome.principal_text)?, &outcome.principal_text.encoding, &outcome.principal);
        for s in &outcome.secondary {
            report.secondary.push(Secondary { uri: c_text(&s.uri), encoding: c_text(&s.encoding.to_ascii_uppercase()), bytes: bytes_of(s)? });
        }
        report.messages = told(&outcome.messages);
        report.warnings = outcome.warnings.iter().map(|w| c_text(w)).collect();
        Ok(report)
    }

    fn of(finished: &Finished) -> Self {
        match finished {
            Finished::Transform(Ok(outcome)) => Self::transformed(outcome).unwrap_or_else(|e| Self::failed(&JobError { messages: outcome.messages.clone(), ..JobError::from(e) })),
            Finished::XPath(Ok(outcome)) => Self::succeeded(None, "UTF-8", &outcome.value),
            Finished::XQuery(Ok(outcome)) => match bytes_of(&outcome.text) {
                Ok(bytes) => Self::succeeded(bytes, &outcome.text.encoding, &outcome.value),
                Err(e) => Self::failed(&JobError::from(e)),
            },
            Finished::Transform(Err(e)) | Finished::XPath(Err(e)) | Finished::XQuery(Err(e)) => Self::failed(e),
        }
    }
}

/// kx_job: the job (None: its request was none, and report says why) and, once a wait has seen it end, how it
/// ended.
pub struct KxJob {
    job: Option<Job>,
    report: Option<Report>,
}

impl KxJob {
    fn refused(why: &Refused) -> Self {
        let error = match why {
            Refused::Request(why) => JobError::request(why),
            Refused::Source { length, max_bytes } => JobError {
                code: "KXLM0003".to_owned(),
                text: format!("KXLM0003: the source document is {length} bytes, more than {HELD_TIMES} times the limit of {max_bytes} bytes"),
                file: String::new(),
                line: 0,
                messages: Vec::new(),
            },
        };
        KxJob { job: None, report: Some(Report::failed(&error)) }
    }

    /// What the job gave, once it has ended and its results could be put in their encodings.
    fn finished(&self) -> Option<&Finished> {
        self.report.as_ref().filter(|report| report.succeeded)?;
        self.job.as_ref()?.ended()
    }

    fn principal(&self) -> Option<&[Item]> {
        match self.finished()? {
            Finished::Transform(Ok(outcome)) => Some(&outcome.principal),
            Finished::XPath(Ok(outcome)) => Some(&outcome.value),
            Finished::XQuery(Ok(outcome)) => Some(&outcome.value),
            _ => None,
        }
    }

    fn result(&self) -> &[u8] {
        match (self.report.as_ref().and_then(|report| report.result.as_deref()), self.finished()) {
            (Some(bytes), Some(_)) => bytes,
            (None, Some(Finished::Transform(Ok(outcome)))) => outcome.principal_text.text.as_bytes(),
            (None, Some(Finished::XPath(Ok(outcome)))) => outcome.text.as_bytes(),
            (None, Some(Finished::XQuery(Ok(outcome)))) => outcome.text.text.as_bytes(),
            _ => &[],
        }
    }

    fn secondary(&self, index: usize) -> &[u8] {
        match (self.report.as_ref().and_then(|report| report.secondary.get(index)), self.finished()) {
            (Some(Secondary { bytes: Some(bytes), .. }), Some(_)) => bytes,
            (Some(_), Some(Finished::Transform(Ok(outcome)))) => outcome.secondary.get(index).map_or(&[], |s| s.text.as_bytes()),
            _ => &[],
        }
    }
}

fn started(job: KxJob) -> *mut KxJob {
    Box::into_raw(Box::new(job))
}

/// Starts a transformation; a request that is none is a job that has ended with KXIO0002.
///
/// # Safety
/// request must be null or point to a kx_transform_request as kx_c.h describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_transform_start(request: *const KxTransformRequest) -> *mut KxJob {
    let job = guarded(None, || {
        // SAFETY: passed on from the caller's contract.
        let asked = unsafe { sized(request) }.ok_or_else(|| Refused::Request("there is no request, or it says no size".to_owned())).and_then(|r| unsafe { transform_request(&r) });
        Some(match asked {
            Ok(request) => KxJob { job: Some(Job::start_transform(request)), report: None },
            Err(why) => KxJob::refused(&why),
        })
    });
    started(job.unwrap_or_else(|| KxJob { job: None, report: Some(Report::internal("the job could not be started")) }))
}

/// Starts the evaluation of an XPath expression; a request that is none is a job that has ended with KXIO0002.
///
/// # Safety
/// request must be null or point to a kx_xpath_request as kx_c.h describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_xpath_start(request: *const KxXPathRequest) -> *mut KxJob {
    let job = guarded(None, || {
        // SAFETY: passed on from the caller's contract.
        let asked = unsafe { sized(request) }.ok_or_else(|| Refused::Request("there is no request, or it says no size".to_owned())).and_then(|r| unsafe { xpath_request(&r) });
        Some(match asked {
            Ok(request) => KxJob { job: Some(Job::start_xpath(request)), report: None },
            Err(why) => KxJob::refused(&why),
        })
    });
    started(job.unwrap_or_else(|| KxJob { job: None, report: Some(Report::internal("the job could not be started")) }))
}

/// Starts an XQuery query; a request that is none is a job that has ended with KXIO0002.
///
/// # Safety
/// request must be null or point to a kx_xquery_request as kx_c.h describes it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_xquery_start(request: *const KxXQueryRequest) -> *mut KxJob {
    let job = guarded(None, || {
        // SAFETY: passed on from the caller's contract.
        let asked = unsafe { sized(request) }.ok_or_else(|| Refused::Request("there is no request, or it says no size".to_owned())).and_then(|r| unsafe { xquery_request(&r) });
        Some(match asked {
            Ok(request) => KxJob { job: Some(Job::start_xquery(request)), report: None },
            Err(why) => KxJob::refused(&why),
        })
    });
    started(job.unwrap_or_else(|| KxJob { job: None, report: Some(Report::internal("the job could not be started")) }))
}

/// Waits at most ms milliseconds for the job to end: 1 once it has (and for no job), 0 while it runs on.
///
/// # Safety
/// job must be null or a job this library started and has not freed, used by no other thread during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_wait(job: *mut KxJob, ms: c_uint) -> c_int {
    // SAFETY: by the contract above.
    let Some(job) = (unsafe { job.as_mut() }) else {
        return 1;
    };
    let looked = guarded(None, || {
        if job.report.is_some() {
            return Some(1);
        }
        let Some(running) = job.job.as_mut() else {
            job.report = Some(Report::internal("the job was never started"));
            return Some(1);
        };
        Some(match running.wait(Duration::from_millis(u64::from(ms))) {
            Some(finished) => {
                job.report = Some(Report::of(finished));
                1
            }
            None => 0,
        })
    });
    looked.unwrap_or_else(|| {
        job.report = Some(Report::internal("reading how the job ended failed"));
        1
    })
}

/// Asks the job to stop.
///
/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_cancel(job: *mut KxJob) {
    guarded((), || {
        // SAFETY: by the contract above.
        if let Some(running) = unsafe { job.as_ref() }.and_then(|job| job.job.as_ref()) {
            running.cancel();
        }
    });
}

/// Frees the job; one still running is stopped and waited for.
///
/// # Safety
/// job must be null or a job this library started and has not freed; nothing it gave is used after.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_free(job: *mut KxJob) {
    if !job.is_null() {
        // SAFETY: by the contract above, job came from Box::into_raw in started and is freed once.
        guarded((), || drop(unsafe { Box::from_raw(job) }));
    }
}

/// What read gives of a job that has ended; nothing for no job, for one that has not ended, and for a panic.
///
/// # Safety
/// job must be null or a job this library started and has not freed.
unsafe fn ended<T: Copy>(job: *const KxJob, nothing: T, read: impl FnOnce(&KxJob, &Report) -> T) -> T {
    guarded(nothing, || {
        // SAFETY: by the contract above.
        match unsafe { job.as_ref() } {
            Some(job) => job.report.as_ref().map_or(nothing, |report| read(job, report)),
            None => nothing,
        }
    })
}

/// bytes for the caller: their length in *length (when it is given), and where they are (never NULL).
///
/// # Safety
/// length must be null or point to a writable size_t.
unsafe fn give_bytes(bytes: &[u8], length: *mut usize) -> *const c_char {
    if !length.is_null() {
        // SAFETY: by the contract above.
        unsafe { *length = bytes.len() };
    }
    if bytes.is_empty() { EMPTY.as_ptr() } else { bytes.as_ptr().cast() }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_succeeded(job: *const KxJob) -> c_int {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, 0, |_, report| c_int::from(report.succeeded)) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_error(job: *const KxJob) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, EMPTY.as_ptr(), |_, report| report.error.as_ptr()) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_error_code(job: *const KxJob) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, EMPTY.as_ptr(), |_, report| report.error_code.as_ptr()) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_error_file(job: *const KxJob) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, EMPTY.as_ptr(), |_, report| report.error_file.as_ptr()) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_error_line(job: *const KxJob) -> c_uint {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, 0, |_, report| report.error_line) }
}

/// # Safety
/// job must be null or a job this library started and has not freed; length must be null or point to a writable
/// size_t.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_result(job: *const KxJob, length: *mut usize) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe {
        let bytes: &[u8] = guarded(&[], || job.as_ref().map_or(&[], KxJob::result));
        give_bytes(bytes, length)
    }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_result_encoding(job: *const KxJob) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, EMPTY.as_ptr(), |_, report| report.encoding.as_ptr()) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_result_shape(job: *const KxJob) -> c_int {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, -1, |_, report| report.shape) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_streamed(job: *const KxJob) -> c_int {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, 0, |job, _| c_int::from(matches!(job.finished(), Some(Finished::Transform(Ok(outcome))) if outcome.streamed))) }
}

/// A result's events to the caller's functions. Names go as NUL-terminated copies in buffers kept between events.
struct ToCaller {
    table: KxResultEvents,
    context: *mut c_void,
    buffers: [Vec<u8>; 3],
}

/// text NUL-terminated in buffer.
fn terminated(buffer: &mut Vec<u8>, text: &str) -> *const c_char {
    buffer.clear();
    buffer.extend_from_slice(text.as_bytes());
    buffer.push(0);
    buffer.as_ptr().cast()
}

// SAFETY, for every call below: the function is the caller's own, given its own context and strings that last
// through the call - what kx_job_result_events promises it.
impl Receiver for ToCaller {
    fn start_document(&mut self, _base_uri: &str) {}

    fn end_document(&mut self) {}

    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        let [a, b, c] = &mut self.buffers;
        if let Some(call) = self.table.start_element {
            unsafe { call(self.context, terminated(a, name.uri), terminated(b, name.prefix), terminated(c, name.local)) };
        }
        if let Some(call) = self.table.namespace_declaration {
            for declared in declared_here {
                unsafe { call(self.context, terminated(a, &declared.prefix), terminated(b, &declared.uri)) };
            }
        }
    }

    fn attribute(&mut self, name: Name<'_>, value: &str, _flags: u8) {
        let [a, b, c] = &mut self.buffers;
        if let Some(call) = self.table.attribute {
            unsafe { call(self.context, terminated(a, name.uri), terminated(b, name.prefix), terminated(c, name.local), value.as_ptr().cast(), value.len()) };
        }
    }

    fn end_start_tag(&mut self) {}

    fn end_element(&mut self) {
        if let Some(call) = self.table.end_element {
            unsafe { call(self.context) };
        }
    }

    fn characters(&mut self, text: &str) {
        if let Some(call) = self.table.characters {
            unsafe { call(self.context, text.as_ptr().cast(), text.len()) };
        }
    }

    fn comment(&mut self, text: &str) {
        if let Some(call) = self.table.comment {
            unsafe { call(self.context, text.as_ptr().cast(), text.len()) };
        }
    }

    fn processing_instruction(&mut self, target: &str, data: &str) {
        if let Some(call) = self.table.processing_instruction {
            unsafe { call(self.context, terminated(&mut self.buffers[0], target), data.as_ptr().cast(), data.len()) };
        }
    }
}

/// The principal result's nodes to the caller's functions, in document order: 1 when all were given.
///
/// # Safety
/// job must be null or a job this library started and has not freed; events must be null or point to a
/// kx_result_events as kx_c.h describes it, whose functions may be called with context.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_result_events(job: *const KxJob, events: *const KxResultEvents, context: *mut c_void) -> c_int {
    guarded(0, || {
        // SAFETY: by the contract above.
        let (Some(job), Some(table)) = (unsafe { job.as_ref() }, unsafe { sized(events) }) else {
            return 0;
        };
        let Some(principal) = job.principal() else {
            return 0;
        };
        let mut to = ToCaller { table, context, buffers: Default::default() };
        c_int::from(emit(principal, &mut to, &mut || Ok(())).is_ok())
    })
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_secondary_count(job: *const KxJob) -> usize {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, 0, |_, report| report.secondary.len()) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_secondary_uri(job: *const KxJob, index: usize) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, EMPTY.as_ptr(), |_, report| report.secondary.get(index).map_or(EMPTY.as_ptr(), |s| s.uri.as_ptr())) }
}

/// # Safety
/// job must be null or a job this library started and has not freed; length must be null or point to a writable
/// size_t.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_secondary(job: *const KxJob, index: usize, length: *mut usize) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe {
        let bytes: &[u8] = guarded(&[], || job.as_ref().map_or(&[], |job| job.secondary(index)));
        give_bytes(bytes, length)
    }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_secondary_encoding(job: *const KxJob, index: usize) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, EMPTY.as_ptr(), |_, report| report.secondary.get(index).map_or(EMPTY.as_ptr(), |s| s.encoding.as_ptr())) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_message_count(job: *const KxJob) -> usize {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, 0, |_, report| report.messages.len()) }
}

/// # Safety
/// job must be null or a job this library started and has not freed; terminated must be null or point to a
/// writable int.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_message(job: *const KxJob, index: usize, terminated: *mut c_int) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe {
        let (text, ending) = ended(job, (EMPTY.as_ptr(), false), |_, report| report.messages.get(index).map_or((EMPTY.as_ptr(), false), |(text, ending)| (text.as_ptr(), *ending)));
        if !terminated.is_null() {
            *terminated = c_int::from(ending);
        }
        text
    }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_warning_count(job: *const KxJob) -> usize {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, 0, |_, report| report.warnings.len()) }
}

/// # Safety
/// job must be null or a job this library started and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_job_warning(job: *const KxJob, index: usize) -> *const c_char {
    // SAFETY: passed on from the caller's contract.
    unsafe { ended(job, EMPTY.as_ptr(), |_, report| report.warnings.get(index).map_or(EMPTY.as_ptr(), |w| w.as_ptr())) }
}

/// The version the stylesheet in the file says it is written for, for the caller to give back; null with *error
/// set for a file that cannot be read or is no stylesheet.
///
/// # Safety
/// path must be null or NUL-terminated; error must be null or point to a writable `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kx_stylesheet_version(path: *const c_char, error: *mut *mut c_char) -> *mut c_char {
    let mut version = std::ptr::null_mut();
    // SAFETY: passed on from the caller's contract.
    unsafe {
        reported(error, || {
            let found = stylesheet_version(text_arg(path, "the path")?, &host()).map_err(|e| e.text)?;
            version = give(&found);
            Ok(())
        });
    }
    version
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char, c_int, c_void};

    use super::{KxOutputSink, KxTransformRequest, kx_job_error_code, kx_job_free, kx_job_streamed, kx_job_succeeded, kx_job_wait, kx_transform_start, limits, sized};

    /// What a sink was given: its calls, and each result's bytes.
    #[derive(Default)]
    struct Kept {
        log: String,
        results: Vec<Vec<u8>>,
        refuse: bool,
    }

    unsafe extern "C" fn open(context: *mut c_void, uri: *const c_char, encoding: *const c_char) -> *mut c_void {
        // SAFETY: the test's own Kept; the strings are the library's, valid for the call.
        let (kept, uri, encoding) = unsafe { (&mut *context.cast::<Kept>(), CStr::from_ptr(uri), CStr::from_ptr(encoding)) };
        if kept.refuse {
            return std::ptr::null_mut();
        }
        kept.log += &format!("open {} {}; ", uri.to_string_lossy(), encoding.to_string_lossy());
        kept.results.push(Vec::new());
        std::ptr::without_provenance_mut(kept.results.len())
    }

    unsafe extern "C" fn write(context: *mut c_void, result: *mut c_void, bytes: *const c_char, length: usize) -> c_int {
        // SAFETY: as above; bytes points to length bytes for the call.
        let (kept, bytes) = unsafe { (&mut *context.cast::<Kept>(), std::slice::from_raw_parts(bytes.cast::<u8>(), length)) };
        kept.results[result.addr() - 1].extend_from_slice(bytes);
        1
    }

    unsafe extern "C" fn close(context: *mut c_void, result: *mut c_void, complete: c_int) {
        // SAFETY: as above.
        let kept = unsafe { &mut *context.cast::<Kept>() };
        kept.log += &format!("close {} {complete}; ", result.addr());
    }

    /// Runs sheet on source with kept as the sink: whether it succeeded, its error's code, and whether it streamed.
    fn run(name: &str, sheet: &str, source: &str, kept: &mut Kept) -> (bool, String, bool) {
        let folder = std::env::temp_dir().join("kx-capi-sink");
        std::fs::create_dir_all(&folder).unwrap();
        let (sheet_path, source_path) = (folder.join(format!("{name}.xsl")), folder.join(format!("{name}.xml")));
        std::fs::write(&sheet_path, sheet).unwrap();
        std::fs::write(&source_path, source).unwrap();
        let (sheet_path, source_path) = (std::ffi::CString::new(sheet_path.to_str().unwrap()).unwrap(), std::ffi::CString::new(source_path.to_str().unwrap()).unwrap());
        let table = KxOutputSink { size: size_of::<KxOutputSink>(), open: Some(open), write: Some(write), close: Some(close) };
        // SAFETY: every field is valid zeroed.
        let mut request: KxTransformRequest = unsafe { std::mem::zeroed() };
        request.size = size_of::<KxTransformRequest>();
        request.stylesheet_path = sheet_path.as_ptr();
        request.source_path = source_path.as_ptr();
        request.base_output_uri = c"file:///out/main.xml".as_ptr();
        request.stream_source = 1;
        request.output_sink = &raw const table;
        request.output_context = (&raw mut *kept).cast();
        // SAFETY: the request points to what kx_c.h says; the job is waited for and freed here.
        unsafe {
            let job = kx_transform_start(&raw const request);
            assert_eq!(kx_job_wait(job, 60_000), 1);
            let ended = (kx_job_succeeded(job) == 1, CStr::from_ptr(kx_job_error_code(job)).to_string_lossy().into_owned(), kx_job_streamed(job) == 1);
            kx_job_free(job);
            ended
        }
    }

    const STREAMED: &str = r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"><xsl:output omit-xml-declaration="yes"/><xsl:mode streamable="yes" on-no-match="shallow-copy"/><xsl:template match="p"><q><xsl:value-of select="."/></q></xsl:template></xsl:stylesheet>"#;

    #[test]
    fn a_sink_takes_the_results_of_a_streamed_source() {
        let mut kept = Kept::default();
        assert_eq!(run("streamed", STREAMED, "<doc><p>a</p><p>b</p></doc>", &mut kept), (true, String::new(), true));
        assert_eq!(kept.log, "open file:///out/main.xml UTF-8; close 1 1; ");
        assert_eq!(kept.results, [b"<doc><q>a</q><q>b</q></doc>".to_vec()]);
    }

    #[test]
    fn a_sink_that_refuses_or_a_job_that_fails_ends_each_result() {
        let mut refused = Kept { refuse: true, ..Kept::default() };
        let (succeeded, code, _) = run("refused", STREAMED, "<doc/>", &mut refused);
        assert_eq!((succeeded, code.as_str(), refused.log.as_str()), (false, "KXIO0004", ""));
        let failing = r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"><xsl:template match="/"><r><xsl:result-document href="s.xml"><s/></xsl:result-document><xsl:value-of select="error()"/></r></xsl:template></xsl:stylesheet>"#;
        let mut kept = Kept::default();
        let (succeeded, code, streamed) = run("failing", failing, "<doc/>", &mut kept);
        assert_eq!((succeeded, code.as_str(), streamed), (false, "FOER0000", false));
        assert_eq!(kept.log.matches("open").count(), kept.log.matches("close").count(), "{}", kept.log);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Table {
        size: usize,
        first: *const u8,
        second: *const u8,
    }

    #[test]
    fn a_size_that_ends_inside_a_field_reads_none_of_it() {
        let mark = 7u8;
        let full = Table { size: size_of::<Table>(), first: &raw const mark, second: &raw const mark };
        for (size, first, second) in [
            (size_of::<Table>(), true, true),
            (size_of::<usize>() + size_of::<*const u8>(), true, false),
            (size_of::<usize>() + size_of::<*const u8>() + 3, true, false),
            (size_of::<usize>() + 1, false, false),
            (size_of::<Table>() + 64, true, true),
        ] {
            let mut table = full;
            table.size = size;
            // SAFETY: table is a whole Table; sized reads no more of it than a Table holds.
            let read = unsafe { sized(&raw const table) }.unwrap();
            assert_eq!((!read.first.is_null(), !read.second.is_null()), (first, second), "{size}");
        }
        let mut short = full;
        short.size = size_of::<usize>() - 1;
        // SAFETY: as above.
        assert!(unsafe { sized(&raw const short) }.is_none());
    }

    #[test]
    fn a_request_that_names_no_limit_has_the_defaults() {
        let unnamed = limits(0, 0);
        assert_eq!((unnamed.time_limit_ms, unnamed.max_bytes), (120_000, 512 << 20));
        assert!(unnamed.held.is_some());
        let named = limits(5, 7);
        assert_eq!((named.time_limit_ms, named.max_bytes), (5, 7));
    }
}
