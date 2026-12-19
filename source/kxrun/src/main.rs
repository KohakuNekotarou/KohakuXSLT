//! kxrun: the command-line front of Kohaku XSLT. Arguments and output are UTF-8 (any path works).
//!   kxrun version                 the library's name and version, and the ICU the UCA collations use
//!   kxrun copy <in> <out>         reads an XML file and writes it back out as UTF-8 XML
//!   kxrun wf <file-or-folder>     checks well-formedness (a folder: every .xml .xsl .xslt .xsd under it)
//!   kxrun xpath [<xml>] <expr>    evaluates an XPath expression (the document its context item, the machine's
//!                                 timezone its implicit timezone) and prints its value
//!   kxrun xslt [--assertions] [--stream] [--allow-unstreamable] [--out <file>] [--package <file>]... [--limit-mb <n>] [--limit-seconds <n>] (<xsl> [<xml>] | --associated <xml>) [-p name=value | -s name=value]...
//!                                 runs a stylesheet (the document its global context item; each value an
//!                                 xs:untypedAtomic stylesheet parameter, -s a static one, name a QName as
//!                                 Q{uri}local or local) and prints the result; with --out, writes the principal
//!                                 result to file and the secondary results to the files their URIs name under
//!                                 its folder, and prints the paths written; each --package file holds a
//!                                 package the stylesheet's xsl:use-package can name; --associated runs the
//!                                 stylesheet the document names with an xml-stylesheet processing instruction;
//!                                 --stream reads the document as a stream, not held whole, when the stylesheet
//!                                 lets it give the same result (its tree is built otherwise);
//!                                 --limit-mb stops a run that makes more megabytes than n (without it nothing is
//!                                 counted), --limit-seconds one that takes longer than n seconds (60 without it):
//!                                 reading, compiling, running and serializing together; --allow-unstreamable
//!                                 runs a construct declared streamable that is not (XSLT 3.0 chapter 19) with
//!                                 its document read whole, where without it the stylesheet is refused (XTSE3430)
//!   kxrun xquery [--limit-mb <n>] [--limit-seconds <n>] [--updates-to <folder>] <xq> [<xml>] [-p name=value]...
//!                                 runs an XQuery main module (the document its context item, each value an
//!                                 xs:untypedAtomic external variable, the limits as xslt's) and prints its value
//!                                 serialized as its output declarations say; the documents its updates change
//!                                 and what fn:put puts are not written (a line on the standard error says how
//!                                 many) unless --updates-to names a folder: each is written into it under the
//!                                 name its URI ends with, and the paths printed, nothing written if one cannot be
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use kx::api::Host;
use kx::job::{QuerySource, SourceInput, StylesheetSource, TransformRequest, XQueryRequest};
use kx::tree::NodeRef;
use kx::xdm::item::{Atomic, Item, QNameValue, Sequence};
use kx::xdm::types::Type;
use kx::xpath::describe::describe_sequence_within;
use kx::xpath::resources::Resources;
use kx::xpath::{DynamicContext, StaticContext, compile_xpath, evaluate};

fn print(line: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

/// A line on the standard error: what is said beside the result.
fn note(line: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{line}");
}

fn host() -> Host {
    Host { decoder: Some(Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes))) }
}

fn usage() -> ExitCode {
    print("usage: kxrun version | copy <in> <out> | wf <file-or-folder> | xpath [<xml file>] <expression> | xslt [--assertions] [--stream] [--allow-unstreamable] [--out <file>] [--package <file>]... [--limit-mb <n>] [--limit-seconds <n>] (<stylesheet> [<xml file>] | --associated <xml file>) [-p name=value | -s name=value]... | xquery [--limit-mb <n>] [--limit-seconds <n>] [--updates-to <folder>] <query> [<xml file>] [-p name=value]...");
    ExitCode::from(2)
}

/// The stack an evaluation runs on: room for Limits::max_call_depth nested function calls (2.6 to 3.5KB each in a
/// release build - a 1MB stack held 300 of them and not 400) and the deepest nesting of expressions, with a margin.
const EVALUATION_STACK: usize = 16 * 1024 * 1024;

/// The expression's value, the document (when one is named) its context item, as one line; or the error. The
/// evaluation runs on a thread of its own with EVALUATION_STACK.
fn xpath(xml_path: Option<&str>, expression: &str) -> ExitCode {
    let (xml_path, expression) = (xml_path.map(str::to_owned), expression.to_owned());
    match kx::host::run_with_stack(EVALUATION_STACK, move || evaluate_xpath(xml_path.as_deref(), &expression)) {
        Ok(code) => code,
        Err(e) => {
            print(&e);
            ExitCode::FAILURE
        }
    }
}

/// The file: URI of path, made absolute against the current folder.
fn file_uri(path: &Path) -> String {
    kx::host::file_uri_of(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn evaluate_xpath(xml_path: Option<&str>, expression: &str) -> ExitCode {
    let mut dc = DynamicContext::default();
    // Files are read (fn:doc ...) relative to the current folder, in the encodings Windows knows; the process's
    // environment variables are fn:environment-variable's.
    let environment = std::env::vars_os().map(|(n, v)| (n.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    dc.resources = Arc::new(Resources { decoder: host().decoder, environment, ..Resources::files() });
    let static_base = format!("{}/", file_uri(Path::new(".")).trim_end_matches(['/', '.']));
    if let Some(path) = xml_path {
        // Read as fn:doc reads it: doc(document-uri(.)) is the context item.
        match dc.document(&file_uri(Path::new(path)), &static_base) {
            Ok(doc) => dc.set_context_item(Item::Node(NodeRef::root(&doc))),
            Err(e) => {
                print(&e);
                return ExitCode::FAILURE;
            }
        }
    }
    dc.limits.time_limit_ms = 60_000;
    dc.implicit_timezone = kx_win::local_timezone_minutes();
    dc.collations = std::sync::Arc::new(kx::collation::Collations { uca: kx_win::icu::uca_provider(), ..kx::collation::Collations::default() });
    let sc = StaticContext { base_uri: static_base, ..StaticContext::default() };
    match compile_xpath(expression, &sc).and_then(|compiled| evaluate(&compiled, &mut dc)) {
        Ok(value) => {
            print(&describe_sequence_within(&value, 100_000));
            ExitCode::SUCCESS
        }
        Err(e) => {
            print(&e.describe());
            ExitCode::FAILURE
        }
    }
}

/// Stylesheet parameters by name.
type Params = Vec<(QNameValue, Sequence)>;

/// After the stylesheet: an optional XML file, then -p name=value pairs (stylesheet parameters) and -s name=value
/// pairs (static parameters), mixed (None: not that shape).
fn xslt_arguments<'a>(rest: &[&'a str]) -> Option<(Option<&'a str>, Params, Params)> {
    let (xml, mut pairs) = match rest.first() {
        Some(first) if *first != "-p" && *first != "-s" => (Some(*first), &rest[1..]),
        _ => (None, rest),
    };
    let (mut params, mut static_params) = (Vec::new(), Vec::new());
    while let [flag @ ("-p" | "-s"), pair, more @ ..] = pairs {
        let (name, value) = pair.split_once('=')?;
        let (uri, local) = match name.strip_prefix("Q{").and_then(|n| n.split_once('}')) {
            Some((uri, local)) => (uri.to_owned(), local.to_owned()),
            None => (String::new(), name.to_owned()),
        };
        let param = (QNameValue { prefix: String::new(), uri, local }, vec![Item::Atomic(Atomic::from_string(value, Type::UntypedAtomic))]);
        if *flag == "-s" { static_params.push(param) } else { params.push(param) }
        pairs = more;
    }
    pairs.is_empty().then_some((xml, params, static_params))
}

/// kxrun xslt's options before the stylesheet.
#[derive(Default)]
struct XsltOptions {
    /// --assertions: xsl:assert is evaluated.
    assertions: bool,
    /// --stream: the source is read as a stream when the stylesheet lets it.
    stream: bool,
    /// --allow-unstreamable: a construct declared streamable that is not runs on its document read whole.
    allow_unstreamable: bool,
    /// --out: the file the principal result is written to, its folder the one secondary results are written under.
    out: Option<PathBuf>,
    /// --package, each: the file of a package xsl:use-package can name.
    packages: Vec<PathBuf>,
    /// --associated: the stylesheet is the one the document names for itself.
    associated: bool,
    /// --limit-mb: the megabytes the run may make, and half of what it may hold at once (KXLM0003 beyond them);
    /// without it nothing is counted.
    limit_mb: Option<u64>,
    /// --limit-seconds: how long the run may take (KXLM0002 after it); without it, 60.
    limit_seconds: Option<u32>,
    /// --updates-to (xquery): the folder the documents the query's updates change are written to.
    updates_to: Option<PathBuf>,
}

/// kxrun xslt's options before the stylesheet, and the arguments after them; None when a limit is not a number.
fn xslt_options<'a, 'b>(mut rest: &'a [&'b str]) -> Option<(XsltOptions, &'a [&'b str])> {
    let mut options = XsltOptions::default();
    loop {
        match rest {
            ["--assertions", more @ ..] => (options.assertions, rest) = (true, more),
            ["--stream", more @ ..] => (options.stream, rest) = (true, more),
            ["--allow-unstreamable", more @ ..] => (options.allow_unstreamable, rest) = (true, more),
            ["--associated", more @ ..] => (options.associated, rest) = (true, more),
            ["--out", file, more @ ..] => (options.out, rest) = (Some(PathBuf::from(*file)), more),
            ["--updates-to", folder, more @ ..] => (options.updates_to, rest) = (Some(PathBuf::from(*folder)), more),
            ["--package", file, more @ ..] => {
                options.packages.push(PathBuf::from(*file));
                rest = more;
            }
            ["--limit-mb", megabytes, more @ ..] => (options.limit_mb, rest) = (Some(megabytes.parse().ok()?), more),
            ["--limit-seconds", seconds, more @ ..] => (options.limit_seconds, rest) = (Some(seconds.parse().ok()?), more),
            _ => return Some((options, rest)),
        }
    }
}

/// The limits --limit-mb and --limit-seconds ask for.
fn limits(options: &XsltOptions) -> kx::xpath::Limits {
    kx::xpath::Limits {
        time_limit_ms: options.limit_seconds.map_or(60_000, |seconds| seconds.saturating_mul(1000)),
        max_bytes: options.limit_mb.map_or(0, |megabytes| megabytes.saturating_mul(1 << 20)),
        held: Some(kx_alloc::held),
        ..kx::xpath::Limits::default()
    }
}

fn collations() -> Arc<kx::collation::Collations> {
    Arc::new(kx::collation::Collations { uca: kx_win::icu::uca_provider(), ..kx::collation::Collations::default() })
}

/// Runs the query at query_path (kx::job, on a thread with EVALUATION_STACK) with the document at xml_path as the
/// context item, and prints its value serialized.
fn xquery(query_path: &str, xml_path: Option<&str>, params: Params, options: &XsltOptions) -> ExitCode {
    let mut request = XQueryRequest::new(QuerySource::File(query_path.to_owned()));
    request.source = xml_path.map(|path| SourceInput::File(path.to_owned()));
    request.params = params;
    request.limits = limits(options);
    request.host = host();
    request.implicit_timezone = kx_win::local_timezone_minutes();
    request.collations = collations();
    match kx::host::run_with_stack(EVALUATION_STACK, move || kx::job::xquery(&request).map_err(|e| e.text)).and_then(|r| r) {
        Ok(outcome) => {
            print(&outcome.text.text);
            match (&options.updates_to, outcome.updated.len()) {
                (_, 0) => ExitCode::SUCCESS,
                (None, n) => {
                    note(&format!("{n} documents changed or put, not written (no --updates-to)"));
                    ExitCode::SUCCESS
                }
                (Some(folder), _) => match write_updated(folder, &outcome.updated) {
                    Ok(paths) => {
                        paths.iter().for_each(|path| print(path));
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        print(&e);
                        ExitCode::FAILURE
                    }
                },
            }
        }
        Err(e) => {
            print(&e);
            ExitCode::FAILURE
        }
    }
}

/// Each of the documents a query's updates changed, or fn:put put, written into folder under the name its URI ends
/// with (as kxrun xslt --out writes a secondary result: kx::host::secondary_result_path says where); the paths. A
/// part file first, all put in place only when every one is written.
fn write_updated(folder: &Path, updated: &[kx::job::Updated]) -> Result<Vec<String>, String> {
    use kx::xslt::ResultSink;
    let files = Files { out: folder.join("updated"), made: Mutex::default() };
    let written = updated.iter().try_for_each(|u| {
        let name = kx::host::file_uri_path(&u.text.uri).ok().and_then(|path| path.file_name().map(|name| folder.join(name)));
        let name = name.ok_or_else(|| format!("{:?} is not written: its URI names no file", u.text.uri))?;
        let params = kx::serialize::SerializationParams { encoding: u.text.encoding.clone(), ..Default::default() };
        let mut writer = files.open(&file_uri(&name), &params).map_err(|e| e.message)?;
        writer.write(&u.text.text).and_then(|()| writer.close()).map_err(|e| e.message)
    });
    match written.and_then(|()| files.put_in_place()) {
        Ok(paths) => Ok(paths),
        Err(e) => {
            files.remove_parts();
            Err(e)
        }
    }
}

/// stylesheet None: the one the document at xml_path names for itself.
fn xslt(stylesheet: Option<&str>, xml_path: Option<&str>, params: Params, static_params: Params, options: XsltOptions) -> ExitCode {
    let (stylesheet, xml_path) = (stylesheet.map(str::to_owned), xml_path.map(str::to_owned));
    match kx::host::run_with_stack(EVALUATION_STACK, move || transform(stylesheet.as_deref(), xml_path.as_deref(), params, static_params, &options)) {
        Ok(code) => code,
        Err(e) => {
            print(&e);
            ExitCode::FAILURE
        }
    }
}

/// Compiles the stylesheet and runs it with the document at xml_path as the global context item (kx::job, under one
/// time limit and one count of bytes for all of it); with assertions, xsl:assert is evaluated. Without out, prints
/// the principal result serialized, and on the standard error the URIs of the secondary results, which are not
/// written; with out, writes the principal result to it and each secondary result to the file
/// kx::host::secondary_result_path gives as they are made (Files), and prints the paths - each written to a part
/// file first, put in place only when the whole of it has succeeded, so that a run that fails leaves nothing written.
fn transform(stylesheet: Option<&str>, xml_path: Option<&str>, params: Params, static_params: Params, options: &XsltOptions) -> ExitCode {
    let files = options.out.as_ref().map(|out| Arc::new(Files { out: out.clone(), made: Mutex::default() }));
    let result = (|| -> Result<Vec<String>, String> {
        let mut request = TransformRequest::new(stylesheet.map_or(StylesheetSource::Associated, |path| StylesheetSource::File(path.to_owned())));
        request.source = xml_path.map(|path| SourceInput::File(path.to_owned()));
        request.params = params;
        request.static_params = static_params;
        request.packages = options.packages.iter().map(|path| path.to_string_lossy().into_owned()).collect();
        request.assertions = options.assertions;
        request.stream_source = options.stream;
        request.allow_unstreamable = options.allow_unstreamable;
        if let Some(out) = &options.out {
            request.base_output_uri = file_uri(out);
        }
        request.limits = limits(options);
        request.host = host();
        request.implicit_timezone = kx_win::local_timezone_minutes();
        request.collations = collations();
        request.sink = files.clone().map(|f| f as Arc<dyn kx::xslt::ResultSink>);
        let outcome = kx::job::transform(&request).map_err(|e| e.text)?;
        let Some(files) = &files else {
            for s in &outcome.secondary {
                note(&format!("not written (no --out): {}", s.uri));
            }
            return Ok(vec![outcome.principal_text.text]);
        };
        files.put_in_place()
    })();
    if result.is_err()
        && let Some(files) = &files
    {
        files.remove_parts();
    }
    match result {
        Ok(lines) => {
            for line in &lines {
                print(line);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            print(&e);
            ExitCode::FAILURE
        }
    }
}

/// The results of kxrun xslt --out, written as they are made: each to a part file beside its own, (part, file).
struct Files {
    out: PathBuf,
    made: Mutex<Vec<(PathBuf, PathBuf)>>,
}

/// A result being written: its part file, and the encoding its text is written in.
struct Part {
    file: std::io::BufWriter<std::fs::File>,
    encoding: String,
}

/// A result that cannot be written (kxrun's own code).
fn not_written(message: String) -> kx::core::error::XPathError {
    kx::core::error::XPathError::new("KXIO0004", message)
}

impl kx::xslt::ResultSink for Files {
    fn open(&self, uri: &str, params: &kx::serialize::SerializationParams) -> Result<Box<dyn kx::xslt::ResultWriter>, kx::core::error::XPathError> {
        let path = if uri == file_uri(&self.out) {
            kx::host::lexically_normal(&std::path::absolute(&self.out).map_err(|e| not_written(format!("{}: {e}", self.out.display())))?)
        } else {
            kx::host::secondary_result_path(&self.out, uri).map_err(not_written)?
        };
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        // Two URIs can name one file: Windows does not tell case apart.
        let key = path.to_string_lossy().to_lowercase();
        if made.iter().any(|(_, p)| p.to_string_lossy().to_lowercase() == key) {
            return Err(not_written(format!("two results would be written to {}", path.display())));
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| not_written(format!("cannot make the folder {}: {e}", folder.display())))?;
        }
        let mut part = path.clone().into_os_string();
        part.push(".kxpart");
        let part = PathBuf::from(part);
        let file = std::fs::File::create(&part).map_err(|e| not_written(format!("cannot write {}: {e}", part.display())))?;
        made.push((part, path));
        Ok(Box::new(Part { file: std::io::BufWriter::new(file), encoding: params.encoding.clone() }))
    }
}

impl kx::xslt::ResultWriter for Part {
    fn write(&mut self, text: &str) -> Result<(), kx::core::error::XPathError> {
        let bytes = kx::serialize::encoding::encoded(&self.encoding, text)?;
        self.file.write_all(&bytes).map_err(|e| not_written(format!("cannot write a result: {e}")))
    }

    fn close(mut self: Box<Self>) -> Result<(), kx::core::error::XPathError> {
        self.file.flush().map_err(|e| not_written(format!("cannot write a result: {e}")))
    }
}

impl Files {
    /// Each part file put in place of its own; the paths.
    fn put_in_place(&self) -> Result<Vec<String>, String> {
        let made = std::mem::take(&mut *self.made.lock().unwrap_or_else(|e| e.into_inner()));
        let mut paths = Vec::with_capacity(made.len());
        for (part, path) in &made {
            std::fs::rename(part, path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            paths.push(path.display().to_string());
        }
        Ok(paths)
    }

    fn remove_parts(&self) {
        for (part, _) in self.made.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let _ = std::fs::remove_file(part);
        }
    }
}

fn well_formed(target: &str) -> ExitCode {
    let root = Path::new(target);
    let files: Vec<String> = if root.is_dir() {
        kx::host::xml_files_under(root).iter().map(|p| p.to_string_lossy().into_owned()).collect()
    } else {
        vec![target.to_owned()]
    };
    let host = host();
    let mut bad = 0;
    for f in &files {
        if let Err(problem) = kx::api::check_xml_file(f, &host) {
            bad += 1;
            print(&problem);
        }
    }
    print(&format!("{} files, {bad} not well-formed", files.len()));
    if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["version"] => {
            print(kx::version());
            print(&format!("ICU: {}", kx_win::icu::description()));
            ExitCode::SUCCESS
        }
        ["copy", input, output] => match kx::api::copy_xml_file(input, output, &host()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                print(&e);
                ExitCode::FAILURE
            }
        },
        ["wf", target] => well_formed(target),
        ["xpath", expression] => xpath(None, expression),
        ["xpath", xml, expression] => xpath(Some(xml), expression),
        ["xslt", rest @ ..] => {
            let Some((options, rest)) = xslt_options(rest).filter(|(options, _)| options.updates_to.is_none()) else {
                return usage();
            };
            match rest {
                [first, more @ ..] => match xslt_arguments(more) {
                    Some((xml, params, static_params)) if !options.associated => xslt(Some(first), xml, params, static_params, options),
                    Some((None, params, static_params)) => xslt(None, Some(first), params, static_params, options),
                    _ => usage(),
                },
                [] => usage(),
            }
        }
        ["xquery", rest @ ..] => match xslt_options(rest) {
            Some((options, [query, more @ ..])) if !options.assertions && !options.stream && !options.associated && options.out.is_none() && options.packages.is_empty() => match xslt_arguments(more) {
                Some((xml, params, static_params)) if static_params.is_empty() => xquery(query, xml, params, &options),
                _ => usage(),
            },
            _ => usage(),
        },
        _ => usage(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_flags_are_read() {
        let (options, rest) = xslt_options(&["--limit-mb", "256", "--limit-seconds", "10", "a.xsl"]).unwrap();
        assert_eq!((options.limit_mb, options.limit_seconds, rest), (Some(256), Some(10), &["a.xsl"][..]));
        let (options, rest) = xslt_options(&["--assertions", "a.xsl", "b.xml"]).unwrap();
        assert_eq!((options.limit_mb, options.limit_seconds, options.assertions, options.allow_unstreamable, rest.len()), (None, None, true, false, 2));
        let (options, rest) = xslt_options(&["--allow-unstreamable", "--assertions", "a.xsl"]).unwrap();
        assert_eq!((options.allow_unstreamable, options.assertions, rest.len()), (true, true, 1));
        let (options, rest) = xslt_options(&["--updates-to", "out", "q.xq"]).unwrap();
        assert_eq!((options.updates_to, rest.len()), (Some(PathBuf::from("out")), 1));
        assert!(xslt_options(&["--limit-mb", "many", "a.xsl"]).is_none());
        assert!(xslt_options(&["--limit-seconds", "-1", "a.xsl"]).is_none());
    }

    /// The principal result of samples/<name>/stylesheet.xsl over its source.xml, with params.
    fn sample(name: &str, params: &[(&str, &str)]) -> String {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples").join(name);
        let path = |file: &str| folder.join(file).to_string_lossy().into_owned();
        let mut request = TransformRequest::new(StylesheetSource::File(path("stylesheet.xsl")));
        request.source = Some(SourceInput::File(path("source.xml")));
        request.params = params
            .iter()
            .map(|(name, value)| {
                let name = QNameValue { prefix: String::new(), uri: String::new(), local: (*name).to_owned() };
                (name, vec![Item::Atomic(Atomic::from_string(*value, Type::UntypedAtomic))])
            })
            .collect();
        request.host = host();
        kx::job::transform(&request).unwrap_or_else(|e| panic!("{name}: {}", e.text)).principal_text.text
    }

    #[test]
    fn updated_documents_are_written_into_the_folder_by_name_or_not_at_all() {
        let folder = std::env::temp_dir().join(format!("kxrun-updates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let updated = |uri: &str| kx::job::Updated { text: kx::job::Serialized { uri: uri.to_owned(), encoding: "UTF-8".to_owned(), text: "<a/>".to_owned() }, put: true };
        let written = write_updated(&folder, &[updated("file:///x/../../etc/a.xml")]).unwrap();
        assert_eq!(written, [folder.join("a.xml").display().to_string()]);
        assert_eq!(std::fs::read_to_string(folder.join("a.xml")).unwrap(), "<a/>");
        assert!(write_updated(&folder, &[updated("http://example.com/")]).is_err());
        assert!(write_updated(&folder, &[updated("file:///p/b.xml"), updated("file:///q/b.xml")]).is_err());
        assert!(!folder.join("b.xml").exists() && !folder.join("b.xml.kxpart").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_samples_give_their_expected_results() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        for (name, params, expected) in [
            ("json-to-tagged", &[][..], "expected.xml"),
            ("grouping", &[], "expected.xml"),
            ("japanese-dates", &[], "expected.xml"),
            ("japanese-dates", &[("numerals", "digits")], "expected-digits.xml"),
        ] {
            let expected = std::fs::read_to_string(folder.join(name).join(expected)).unwrap_or_else(|e| panic!("{name}: {e}"));
            // The file ends with a line break; the result does not.
            assert_eq!(sample(name, params), expected.strip_suffix('\n').unwrap_or(&expected), "{name} {params:?}");
        }
    }
}
