//! kxrun: the command-line front of Kohaku XSLT. Arguments and output are UTF-8 (any path works).
//!   kxrun version                 the library's name and version, and the ICU the UCA collations use
//!   kxrun copy <in> <out>         reads an XML file and writes it back out as UTF-8 XML
//!   kxrun wf <file-or-folder>     checks well-formedness (a folder: every .xml .xsl .xslt .xsd under it)
//!   kxrun xpath [<xml>] <expr>    evaluates an XPath expression (the document its context item, the machine's
//!                                 timezone its implicit timezone) and prints its value
//!   kxrun xslt [--assertions] [--out <file>] [--package <file>]... [--limit-mb <n>] [--limit-seconds <n>] (<xsl> [<xml>] | --associated <xml>) [-p name=value | -s name=value]...
//!                                 runs a stylesheet (the document its global context item; each value an
//!                                 xs:untypedAtomic stylesheet parameter, -s a static one, name a QName as
//!                                 Q{uri}local or local) and prints the result; with --out, writes the principal
//!                                 result to file and the secondary results to the files their URIs name under
//!                                 its folder, and prints the paths written; each --package file holds a
//!                                 package the stylesheet's xsl:use-package can name; --associated runs the
//!                                 stylesheet the document names with an xml-stylesheet processing instruction;
//!                                 --limit-mb stops a run that makes more megabytes than n (without it nothing is
//!                                 counted), --limit-seconds one that takes longer than n seconds (60 without it):
//!                                 reading, compiling, running and serializing together
//!   kxrun schematron [--phase <id>] [--binding xslt|xslt2|xslt3] [--all-rules] [--max-per-check <n>] [--max-findings <n>] [--limit-mb <n>] [--limit-seconds <n>] [--emit-xslt] <schema> [<xml> [-p name=value]...]
//!                                 validates the document against an ISO Schematron schema and prints the SVRL
//!                                 report (a summary on the standard error); exit code 0 valid, 1 invalid (an
//!                                 assertion failed or a report was made, whatever its role), 2 an error.
//!                                 --phase: the phase (#ALL for every pattern; without it the schema's default);
//!                                 --binding: how a schema without queryBinding is read (xslt without it);
//!                                 --all-rules keeps every svrl:fired-rule, also those no finding follows;
//!                                 --max-per-check (100) and --max-findings (1000) limit the findings kept (0: no
//!                                 limit; kx:omitted counts the rest); --emit-xslt prints the stylesheet the
//!                                 schema is made instead (no document is needed); -p gives a schema-level
//!                                 sch:let a value
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use kx::api::Host;
use kx::job::{SourceInput, StylesheetSource, TransformRequest};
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
    print("usage: kxrun version | copy <in> <out> | wf <file-or-folder> | xpath [<xml file>] <expression> | xslt [--assertions] [--out <file>] [--package <file>]... [--limit-mb <n>] [--limit-seconds <n>] (<stylesheet> [<xml file>] | --associated <xml file>) [-p name=value | -s name=value]... | schematron [--phase <id>] [--binding xslt|xslt2|xslt3] [--all-rules] [--max-per-check <n>] [--max-findings <n>] [--limit-mb <n>] [--limit-seconds <n>] [--emit-xslt] <schema> [<xml file> [-p name=value]...]");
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
}

/// kxrun xslt's options before the stylesheet, and the arguments after them; None when a limit is not a number.
fn xslt_options<'a, 'b>(mut rest: &'a [&'b str]) -> Option<(XsltOptions, &'a [&'b str])> {
    let mut options = XsltOptions::default();
    loop {
        match rest {
            ["--assertions", more @ ..] => (options.assertions, rest) = (true, more),
            ["--associated", more @ ..] => (options.associated, rest) = (true, more),
            ["--out", file, more @ ..] => (options.out, rest) = (Some(PathBuf::from(*file)), more),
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

/// Where the secondary result at uri is written: the file its file: URI names, which must be under the folder of
/// out_file (the principal result's file) - a path out of that folder, on another drive or machine, a device, or a
/// name with ':' (an alternate data stream) is refused, with why.
fn secondary_path(out_file: &Path, uri: &str) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(out_file).map_err(|e| format!("{}: {e}", out_file.display()))?;
    let folder = kx::host::lexically_normal(absolute.parent().unwrap_or(&absolute));
    let path = kx::host::lexically_normal(&kx::host::file_uri_path(uri)?);
    let Some(rest) = path.strip_prefix(&folder).ok().filter(|rest| rest.components().next().is_some()) else {
        return Err(format!("{uri} is not written: it is not under {}, the principal result's folder", folder.display()));
    };
    if rest.to_string_lossy().contains(':') {
        return Err(format!("{uri} is not written: a name with ':' would be an alternate data stream"));
    }
    kx::host::may_read_entity_file(&path.to_string_lossy(), &folder.to_string_lossy()).map_err(|why| format!("{uri} is not written: {why}"))?;
    Ok(path)
}

/// Compiles the stylesheet and runs it with the document at xml_path as the global context item (kx::job, under one
/// time limit and one count of bytes for all of it); with assertions, xsl:assert is evaluated. Without out, prints
/// the principal result serialized, and on the standard error the URIs of the secondary results, which are not
/// written; with out, writes the principal result to it and each secondary
/// result to secondary_path, and prints the paths - every result serialized and placed before any is written, so
/// that one that cannot be leaves nothing written.
fn transform(stylesheet: Option<&str>, xml_path: Option<&str>, params: Params, static_params: Params, options: &XsltOptions) -> ExitCode {
    let encode = |name: &str, text: &str| kx::serialize::encoding::encode(name, text).map_err(|e| e.describe());
    let result = (|| -> Result<Vec<String>, String> {
        let mut request = TransformRequest::new(stylesheet.map_or(StylesheetSource::Associated, |path| StylesheetSource::File(path.to_owned())));
        request.source = xml_path.map(|path| SourceInput::File(path.to_owned()));
        request.params = params;
        request.static_params = static_params;
        request.packages = options.packages.iter().map(|path| path.to_string_lossy().into_owned()).collect();
        request.assertions = options.assertions;
        if let Some(out) = &options.out {
            request.base_output_uri = file_uri(out);
        }
        request.limits = kx::xpath::Limits {
            time_limit_ms: options.limit_seconds.map_or(60_000, |seconds| seconds.saturating_mul(1000)),
            max_bytes: options.limit_mb.map_or(0, |megabytes| megabytes.saturating_mul(1 << 20)),
            held: Some(kx_alloc::held),
            ..kx::xpath::Limits::default()
        };
        request.host = host();
        request.implicit_timezone = kx_win::local_timezone_minutes();
        request.collations = Arc::new(kx::collation::Collations { uca: kx_win::icu::uca_provider(), ..kx::collation::Collations::default() });
        let outcome = kx::job::transform(&request).map_err(|e| e.text)?;
        let Some(out) = &options.out else {
            for s in &outcome.secondary {
                note(&format!("not written (no --out): {}", s.uri));
            }
            return Ok(vec![outcome.principal_text.text]);
        };
        let out_path = kx::host::lexically_normal(&std::path::absolute(out).map_err(|e| format!("{}: {e}", out.display()))?);
        let mut files = vec![(out_path, encode(&outcome.principal_text.encoding, &outcome.principal_text.text)?)];
        for s in &outcome.secondary {
            files.push((secondary_path(out, &s.uri)?, encode(&s.encoding, &s.text)?));
        }
        // Two URIs can name one file: Windows does not tell case apart.
        let mut seen = std::collections::HashSet::new();
        if let Some((path, _)) = files.iter().find(|(path, _)| !seen.insert(path.to_string_lossy().to_lowercase())) {
            return Err(format!("two results would be written to {}", path.display()));
        }
        for (path, bytes) in &files {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| format!("cannot make the folder {}: {e}", folder.display()))?;
            }
            kx::host::write_file(&path.to_string_lossy(), bytes)?;
        }
        Ok(files.iter().map(|(path, _)| path.display().to_string()).collect())
    })();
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

/// kxrun schematron's options before the schema.
struct SchematronOptions {
    phase: Option<String>,
    binding: kx::schematron::Binding,
    report: kx::schematron::ReportLimits,
    limit_mb: Option<u64>,
    limit_seconds: Option<u32>,
    emit_xslt: bool,
}

/// kxrun schematron's options before the schema, and the arguments after them; None when one is not understood.
fn schematron_options<'a, 'b>(mut rest: &'a [&'b str]) -> Option<(SchematronOptions, &'a [&'b str])> {
    use kx::schematron::Binding;
    let mut options = SchematronOptions { phase: None, binding: Binding::Xslt, report: kx::schematron::ReportLimits::default(), limit_mb: None, limit_seconds: None, emit_xslt: false };
    loop {
        match rest {
            ["--phase", phase, more @ ..] => (options.phase, rest) = (Some((*phase).to_owned()), more),
            ["--binding", binding, more @ ..] => {
                options.binding = match *binding {
                    "xslt" => Binding::Xslt,
                    "xslt2" => Binding::Xslt2,
                    "xslt3" => Binding::Xslt3,
                    _ => return None,
                };
                rest = more;
            }
            ["--all-rules", more @ ..] => (options.report.quiet_rules, rest) = (true, more),
            ["--max-per-check", n, more @ ..] => (options.report.per_check, rest) = (n.parse().ok()?, more),
            ["--max-findings", n, more @ ..] => (options.report.total, rest) = (n.parse().ok()?, more),
            ["--limit-mb", megabytes, more @ ..] => (options.limit_mb, rest) = (Some(megabytes.parse().ok()?), more),
            ["--limit-seconds", seconds, more @ ..] => (options.limit_seconds, rest) = (Some(seconds.parse().ok()?), more),
            ["--emit-xslt", more @ ..] => (options.emit_xslt, rest) = (true, more),
            _ => return Some((options, rest)),
        }
    }
}

/// Validates the document at xml_path against the schema (kx::job::schematron) and prints the report: exit code 0
/// valid, 1 invalid, 2 an error (printed). With emit_xslt, prints the stylesheet the schema is made instead.
fn schematron(schema: &str, xml_path: &str, params: Params, options: SchematronOptions) -> ExitCode {
    let (schema, xml_path) = (schema.to_owned(), xml_path.to_owned());
    match kx::host::run_with_stack(EVALUATION_STACK, move || validate(&schema, &xml_path, params, &options)) {
        Ok(code) => code,
        Err(e) => {
            print(&e);
            ExitCode::from(2)
        }
    }
}

fn validate(schema: &str, xml_path: &str, params: Params, options: &SchematronOptions) -> ExitCode {
    let mut request = kx::job::SchematronRequest::new(schema.to_owned(), SourceInput::File(xml_path.to_owned()));
    request.phase = options.phase.clone();
    request.without_binding = options.binding;
    request.params = params;
    request.report = options.report.clone();
    request.limits = kx::xpath::Limits {
        time_limit_ms: options.limit_seconds.map_or(60_000, |seconds| seconds.saturating_mul(1000)),
        max_bytes: options.limit_mb.map_or(0, |megabytes| megabytes.saturating_mul(1 << 20)),
        held: Some(kx_alloc::held),
        ..kx::xpath::Limits::default()
    };
    request.host = host();
    request.implicit_timezone = kx_win::local_timezone_minutes();
    request.collations = Arc::new(kx::collation::Collations { uca: kx_win::icu::uca_provider(), ..kx::collation::Collations::default() });
    if options.emit_xslt {
        return match kx::job::schematron_stylesheet(&request) {
            Ok(text) => {
                print(&text);
                ExitCode::SUCCESS
            }
            Err(e) => {
                print(&e.text);
                ExitCode::from(2)
            }
        };
    }
    match kx::job::schematron(&request) {
        Ok(outcome) => {
            for warning in &outcome.warnings {
                note(&format!("warning: {warning}"));
            }
            for (message, _) in &outcome.messages {
                note(&format!("message: {message}"));
            }
            print(outcome.svrl.trim_end());
            let f = &outcome.findings;
            note(&format!("{}: {} failed, {} reported ({} errors, {} warnings), {} not in the report; phase {}, binding {}", if f.valid() { "valid" } else { "invalid" }, f.failed, f.reported, f.errors, f.warnings, f.omitted, outcome.phase, outcome.binding.name()));
            if f.valid() { ExitCode::SUCCESS } else { ExitCode::from(1) }
        }
        Err(e) => {
            print(&e.text);
            ExitCode::from(2)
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
            let Some((options, rest)) = xslt_options(rest) else {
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
        ["schematron", rest @ ..] => {
            let Some((options, rest)) = schematron_options(rest) else {
                return usage();
            };
            match rest {
                [schema] if options.emit_xslt => schematron(schema, "", Vec::new(), options),
                [schema, xml, more @ ..] => match xslt_arguments(more) {
                    Some((None, params, static_params)) if static_params.is_empty() => schematron(schema, xml, params, options),
                    _ => usage(),
                },
                _ => usage(),
            }
        }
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
        assert_eq!((options.limit_mb, options.limit_seconds, options.assertions, rest.len()), (None, None, true, 2));
        assert!(xslt_options(&["--limit-mb", "many", "a.xsl"]).is_none());
        assert!(xslt_options(&["--limit-seconds", "-1", "a.xsl"]).is_none());
    }

    #[test]
    fn secondary_results_are_written_only_under_the_principal_results_folder() {
        let out = Path::new("C:/w/out/main.xml");
        assert_eq!(secondary_path(out, "file:///C:/w/out/a.xml"), Ok(PathBuf::from("C:/w/out/a.xml")));
        assert_eq!(secondary_path(out, "file:///C:/w/out/sub/b%20c.xml"), Ok(PathBuf::from("C:/w/out/sub/b c.xml")));
        for uri in [
            "file:///C:/w/a.xml",
            "file:///C:/w/out/../a.xml",
            "file:///C:/w/out/%2E%2E/a.xml",
            "file:///C:/w/out/x%5C..%5C..%5Ca.xml",
            "file:///C:/w/outside/a.xml",
            "file:///D:/w/out/a.xml",
            "file://server/share/w/out/a.xml",
            "http://e.x/w/out/a.xml",
            "file:///C:/w/out/nul.xml",
            "file:///C:/w/out/a.xml:s",
            "file:///C:/w/out/",
            "a.xml",
        ] {
            assert!(secondary_path(out, uri).is_err(), "{uri}");
        }
    }
}
