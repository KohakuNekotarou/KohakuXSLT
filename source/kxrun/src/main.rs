//! kxrun: the command-line front of Kohaku XSLT. Arguments and output are UTF-8 (any path works).
//!   kxrun version                 the library's name and version, and the ICU the UCA collations use
//!   kxrun copy <in> <out>         reads an XML file and writes it back out as UTF-8 XML
//!   kxrun wf <file-or-folder>     checks well-formedness (a folder: every .xml .xsl .xslt .xsd under it)
//!   kxrun xpath [<xml>] <expr>    evaluates an XPath expression (the document its context item, the machine's
//!                                 timezone its implicit timezone) and prints its value
//!   kxrun xslt [--assertions] <xsl> [<xml>] [-p name=value | -s name=value]...
//!                                 runs a stylesheet (the document its global context item; each value an
//!                                 xs:untypedAtomic stylesheet parameter, -s a static one, name a QName as
//!                                 Q{uri}local or local) and prints the result
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use kx::api::Host;
use kx::tree::NodeRef;
use kx::xdm::item::{Atomic, Item, QNameValue, Sequence};
use kx::xdm::types::Type;
use kx::xpath::describe::describe_sequence_within;
use kx::xpath::resources::Resources;
use kx::xpath::{DynamicContext, StaticContext, compile_xpath, evaluate};

fn print(line: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

fn host() -> Host {
    Host { decoder: Some(Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes))) }
}

fn usage() -> ExitCode {
    print("usage: kxrun version | copy <in> <out> | wf <file-or-folder> | xpath [<xml file>] <expression> | xslt [--assertions] <stylesheet> [<xml file>] [-p name=value | -s name=value]...");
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

fn xslt(stylesheet: &str, xml_path: Option<&str>, params: Params, static_params: Params, assertions: bool) -> ExitCode {
    let (stylesheet, xml_path) = (stylesheet.to_owned(), xml_path.map(str::to_owned));
    match kx::host::run_with_stack(EVALUATION_STACK, move || transform(&stylesheet, xml_path.as_deref(), params, static_params, assertions)) {
        Ok(code) => code,
        Err(e) => {
            print(&e);
            ExitCode::FAILURE
        }
    }
}

/// Compiles the stylesheet, runs it with the document at xml_path as the global context item, and prints the
/// principal result serialized; with assertions, xsl:assert is evaluated.
fn transform(stylesheet: &str, xml_path: Option<&str>, params: Params, static_params: Params, assertions: bool) -> ExitCode {
    let host = host();
    let result = (|| -> Result<String, String> {
        let doc = kx::api::read_document(stylesheet, &host)?;
        let resources = Arc::new(Resources { decoder: host.decoder.clone(), ..Resources::files() });
        let options = kx::xslt::CompileOptions { base_uri: file_uri(Path::new(stylesheet)), resources, static_params };
        let compiled = kx::xslt::compile(&doc, &options).map_err(|e| e.describe())?;
        let mut transformer = kx::xslt::Transformer::new(compiled);
        transformer.params = params;
        transformer.assertions = assertions;
        if let Some(path) = xml_path {
            let source = kx::api::read_source_document(path, &host)?;
            transformer.global_context_item = Some(Item::Node(NodeRef::root(&source)));
        }
        let mut dc = DynamicContext::default();
        dc.resources = Arc::new(Resources { decoder: host.decoder.clone(), ..Resources::files() });
        dc.limits.time_limit_ms = 60_000;
        dc.implicit_timezone = kx_win::local_timezone_minutes();
        dc.collations = Arc::new(kx::collation::Collations { uca: kx_win::icu::uca_provider(), ..kx::collation::Collations::default() });
        let results = transformer.run(&mut dc).map_err(|e| e.describe())?;
        transformer.serialize(&results, &mut dc).map_err(|e| e.describe())
    })();
    match result {
        Ok(text) => {
            print(&text);
            ExitCode::SUCCESS
        }
        Err(e) => {
            print(&e);
            ExitCode::FAILURE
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
        ["xslt", "--assertions", stylesheet, rest @ ..] => match xslt_arguments(rest) {
            Some((xml, params, static_params)) => xslt(stylesheet, xml, params, static_params, true),
            None => usage(),
        },
        ["xslt", stylesheet, rest @ ..] => match xslt_arguments(rest) {
            Some((xml, params, static_params)) => xslt(stylesheet, xml, params, static_params, false),
            None => usage(),
        },
        _ => usage(),
    }
}
