use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::{Finished, Job, JobError, QuerySource, SourceInput, StylesheetSource, TransformOutcome, TransformRequest, XPathRequest, XQueryRequest, transform};
use crate::api::Host;
use crate::xml::DecodeHook;
use crate::xpath::Limits;

/// A folder of the test's own under the system's temporary folder, named with name inside it, with the files
/// given written into it.
fn folder(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("kx-job-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder is made");
    for (file, content) in files {
        std::fs::write(dir.join(file), content).expect("the file is written");
    }
    dir
}

fn path(dir: &std::path::Path, file: &str) -> String {
    dir.join(file).to_string_lossy().into_owned()
}

fn uri(dir: &std::path::Path, file: &str) -> String {
    crate::host::file_uri_of(&dir.join(file))
}

fn windows() -> Host {
    let hook: DecodeHook = Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes));
    Host { decoder: Some(hook) }
}

fn stylesheet(declarations: &str, body: &str) -> String {
    format!(
        r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
<xsl:output omit-xml-declaration="yes"/>{declarations}
<xsl:template match="/" name="xsl:initial-template">{body}</xsl:template>
</xsl:stylesheet>"#
    )
}

/// A request to run a.xsl of dir on a.xml of dir (when with_source).
fn request(dir: &std::path::Path, with_source: bool) -> TransformRequest {
    let mut request = TransformRequest::new(StylesheetSource::File(path(dir, "a.xsl")));
    if with_source {
        request.source = Some(SourceInput::File(path(dir, "a.xml")));
    }
    request
}

fn text(outcome: Result<TransformOutcome, JobError>) -> String {
    match outcome {
        Ok(outcome) => outcome.principal_text.text,
        Err(e) => e.code,
    }
}

fn limited(mut request: TransformRequest, limits: Limits) -> TransformRequest {
    request.limits = limits;
    request
}

#[test]
fn a_job_gives_what_the_transformer_gives() {
    let body = r#"<r n="{count(//e)}"><xsl:message>seen <xsl:value-of select="name(/*)"/></xsl:message><xsl:result-document href="second.txt" method="text" encoding="UTF-16">two</xsl:result-document><xsl:copy-of select="//e"/></r>"#;
    let dir = folder("plain", &[("a.xsl", stylesheet("", body).as_bytes()), ("a.xml", b"<d><e>1</e><e>2</e></d>")]);
    let mut request = limited(request(&dir, true), Limits { max_bytes: 1 << 20, ..Limits::default() });
    request.base_output_uri = uri(&dir, "out.xml");
    let outcome = transform(&request).unwrap_or_else(|e| panic!("{}", e.text));
    assert_eq!(outcome.principal_text.text, r#"<r n="2"><e>1</e><e>2</e></r>"#);
    assert_eq!((outcome.principal_text.uri.as_str(), outcome.principal_text.encoding.to_ascii_uppercase().as_str()), (uri(&dir, "out.xml").as_str(), "UTF-8"));
    assert_eq!(outcome.secondary.len(), 1);
    assert_eq!((outcome.secondary[0].uri.as_str(), outcome.secondary[0].encoding.as_str(), outcome.secondary[0].text.as_str()), (uri(&dir, "second.txt").as_str(), "UTF-16", "two"));
    assert_eq!(outcome.messages, [("seen d".to_owned(), false)]);
    assert!(outcome.warnings.is_empty());
    assert_eq!(outcome.principal.len(), 1);
    assert!(outcome.bytes_made > 0 && outcome.bytes_made <= 1 << 20, "{}", outcome.bytes_made);
    // Without a limit nothing is counted, and without a source there is no context item.
    let dir = folder("no source", &[("a.xsl", stylesheet("", "<r/>").as_bytes())]);
    let outcome = transform(&self::request(&dir, false)).unwrap_or_else(|e| panic!("{}", e.text));
    assert_eq!((outcome.principal_text.text.as_str(), outcome.bytes_made), ("<r/>", 0));
}

#[test]
fn a_device_is_no_input() {
    // What the host names is read as a file or not at all: a device could keep the job's thread for good.
    let dir = folder("device", &[("a.xsl", stylesheet("", "<r/>").as_bytes())]);
    let refused = |request: &TransformRequest, device: &str| {
        let e = transform(request).err().unwrap_or_else(|| panic!("{device} was read"));
        assert_eq!(e.code, "KXIO0001", "{device}: {}", e.text);
        assert!(e.text.contains("names a device"), "{device}: {}", e.text);
    };
    for device in ["NUL", r"\\.\pipe\kx-no-such-pipe", "con.xsl"] {
        refused(&TransformRequest::new(StylesheetSource::File(device.into())), device);
        let mut with_source = request(&dir, false);
        with_source.source = Some(SourceInput::File(device.into()));
        refused(&with_source, device);
        let mut with_package = request(&dir, false);
        with_package.packages = vec![device.into()];
        refused(&with_package, device);
    }
}

#[test]
fn inputs_are_counted() {
    let limits = || Limits { max_bytes: 64 << 10, ..Limits::default() };
    // Larger than what is left: not read. (Read, it would be an error of its own - it is not well-formed.)
    let large = "<d>".repeat(70_000);
    let dir = folder("large", &[("a.xsl", stylesheet("", "<r/>").as_bytes()), ("a.xml", large.as_bytes())]);
    assert_eq!(text(transform(&limited(request(&dir, true), limits()))), "KXLM0003");
    assert_eq!(text(transform(&request(&dir, true))), "XML-WF");
    let mut in_memory = limited(request(&dir, false), limits());
    in_memory.source = Some(SourceInput::Bytes { bytes: large.as_bytes().into(), base_uri: uri(&dir, "a.xml") });
    assert_eq!(text(transform(&in_memory)), "KXLM0003");
    // The stylesheet too.
    let dir = folder("large stylesheet", &[("a.xsl", format!("{}{}", stylesheet("", "<r/>"), " ".repeat(200_000)).as_bytes())]);
    assert_eq!(text(transform(&limited(request(&dir, false), limits()))), "KXLM0003");
    assert_eq!(text(transform(&request(&dir, false))), "<r/>");
    // A file that fits whose tree does not: counted when it is read.
    let small = format!("<d>{}</d>", "<e/>".repeat(10_000));
    let dir = folder("tree", &[("a.xsl", stylesheet("", "<r/>").as_bytes()), ("a.xml", small.as_bytes())]);
    assert_eq!(text(transform(&limited(request(&dir, true), limits()))), "KXLM0003");
    assert_eq!(text(transform(&limited(request(&dir, true), Limits { max_bytes: 16 << 20, ..Limits::default() }))), "<r/>");
}

#[test]
fn one_count_and_one_deadline_span_compiling_and_running() {
    // Compiling makes about 100 KB, and so does running: either fits in 150 KB, both do not.
    let making = "string-length(string-join((1 to 1000) ! 'xxxxxxxxxxxxxxxxxxxx'))";
    let compiling = format!(r#"<xsl:variable name="s" static="yes" select="{making}"/>"#);
    let running = format!(r#"<r><xsl:value-of select="{making}"/></r>"#);
    let limits = || Limits { max_bytes: 150 << 10, ..Limits::default() };
    let dir = folder("compiling", &[("a.xsl", stylesheet(&compiling, "<r/>").as_bytes())]);
    assert_eq!(text(transform(&limited(request(&dir, false), limits()))), "<r/>");
    let dir = folder("running", &[("a.xsl", stylesheet("", &running).as_bytes())]);
    assert_eq!(text(transform(&limited(request(&dir, false), limits()))), "<r>20000</r>");
    let dir = folder("both", &[("a.xsl", stylesheet(&compiling, &running).as_bytes())]);
    assert_eq!(text(transform(&limited(request(&dir, false), limits()))), "KXLM0003");
    // The same work compiling and running: six tenths of the time both take is enough for either, not for both.
    let working = "count((1 to 400000)[. mod 7 = 0])";
    let compiling = format!(r#"<xsl:variable name="n" static="yes" select="{working}"/>"#);
    let running = format!(r#"<r><xsl:value-of select="{working}"/></r>"#);
    let dir = folder("time", &[("a.xsl", stylesheet(&compiling, &running).as_bytes())]);
    let took = || {
        let started = Instant::now();
        assert_eq!(text(transform(&request(&dir, false))), "<r>57142</r>");
        started.elapsed().as_millis()
    };
    let both = took().min(took());
    let limit = u32::try_from(both * 6 / 10).expect("it is not that long").max(1);
    assert_eq!(text(transform(&limited(request(&dir, false), Limits { time_limit_ms: limit, ..Limits::default() }))), "KXLM0002");
}

#[test]
fn an_error_names_its_file_line_and_column() {
    // Not well-formed in its third line: the file, the line and the column.
    let dir = folder("broken", &[("a.xsl", b"<xsl:stylesheet version=\"3.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\">\n<xsl:template name=\"t\">\n<r></q>\n</xsl:template>\n</xsl:stylesheet>")]);
    let e = transform(&request(&dir, false)).err().expect("it is an error");
    assert_eq!(e.code, "XML-WF");
    assert!(e.text.starts_with(&format!("{}:3:", uri(&dir, "a.xsl"))), "{}", e.text);
    assert_eq!((e.file.as_str(), e.line), (uri(&dir, "a.xsl").as_str(), 3));
    // The source's too.
    let dir = folder("broken source", &[("a.xsl", stylesheet("", "<r/>").as_bytes()), ("a.xml", b"<d>\n<e>\n</d>")]);
    let e = transform(&request(&dir, true)).err().expect("it is an error");
    assert!(e.code == "XML-WF" && e.text.starts_with(&format!("{}:3:", uri(&dir, "a.xml"))), "{}", e.text);
    // A stylesheet that is XML and not XSLT: the error's name first.
    let dir = folder("wrong", &[("a.xsl", stylesheet(r#"<xsl:template name="t" match="e" bogus="1"/>"#, "<r/>").as_bytes())]);
    let e = transform(&request(&dir, false)).err().expect("it is an error");
    assert!(e.code.starts_with("XTSE") && e.text.starts_with(&format!("{}:2: {}: ", uri(&dir, "a.xsl"), e.code)), "{} / {}", e.code, e.text);
    assert_eq!((e.file.as_str(), e.line), (uri(&dir, "a.xsl").as_str(), 2));
    // An expression that is wrong: the module and the line of its element first, its place in the expression last.
    let dir = folder("expression", &[("a.xsl", stylesheet("", r#"<r><xsl:value-of select="1 +"/></r>"#).as_bytes())]);
    let e = transform(&request(&dir, false)).err().expect("it is an error");
    assert!(e.code == "XPST0003" && e.text.starts_with(&format!("{}:3: XPST0003: ", uri(&dir, "a.xsl"))) && e.text.ends_with(" in the expression)"), "{} / {}", e.code, e.text);
    // An error while it runs, in a module beside the stylesheet (U+65E5 U+672C and spaces in the names).
    let included = "<xsl:stylesheet version=\"3.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\">\n<xsl:template name=\"t\">\n<xsl:sequence select=\"1 div 0\"/>\n</xsl:template>\n</xsl:stylesheet>";
    let main = stylesheet(r#"<xsl:include href="included module.xsl"/>"#, r#"<xsl:call-template name="t"/>"#);
    let dir = folder("\u{65E5}\u{672C} folder", &[("a.xsl", main.as_bytes()), ("included module.xsl", included.as_bytes())]);
    let e = transform(&request(&dir, false)).err().expect("it is an error");
    // The module's URI is the href as it is written, resolved: its space is not escaped.
    let module = uri(&dir, "included module.xsl").replace("included%20module", "included module");
    assert_eq!((e.code.as_str(), e.file.as_str(), e.line), ("FOAR0001", module.as_str(), 3));
    assert!(e.text.starts_with(&format!("{module}:3: FOAR0001: ")), "{}", e.text);
    // An input that is not there: no place.
    let e = transform(&TransformRequest::new(StylesheetSource::File(path(&dir, "none.xsl")))).err().expect("it is an error");
    assert_eq!((e.code.as_str(), e.file.as_str(), e.line), ("KXIO0001", "", 0));
}

#[test]
fn paths_with_japanese_and_spaces() {
    // U+65E5 U+672C and a space in the folder's name.
    let name = "\u{65E5}\u{672C} folder";
    let include = r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"><xsl:variable name="included" select="'included'"/></xsl:stylesheet>"#;
    let body = r#"<r><xsl:value-of select="$included, doc('beside the stylesheet.xml')/*/name(), doc(resolve-uri('beside.xml', base-uri(/)))/*/name(), string(/d)" separator="|"/></r>"#;
    let dir = folder(name, &[
        ("a.xsl", stylesheet(r#"<xsl:include href="included module.xsl"/>"#, body).as_bytes()),
        ("included module.xsl", include.as_bytes()),
        ("beside the stylesheet.xml", b"<s/>"),
        ("beside.xml", b"<b/>"),
        ("a.xml", b"<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><d>\x93\xFA</d>"),
    ]);
    let mut from_file = request(&dir, true);
    from_file.host = windows();
    assert_eq!(text(transform(&from_file)), "<r>included|s|b|\u{65E5}</r>");
    // The same source handed over as bytes, with its base URI.
    let mut from_bytes = request(&dir, false);
    from_bytes.host = windows();
    from_bytes.source = Some(SourceInput::Bytes { bytes: std::fs::read(dir.join("a.xml")).expect("it is read").into(), base_uri: uri(&dir, "a.xml") });
    assert_eq!(text(transform(&from_bytes)), "<r>included|s|b|\u{65E5}</r>");
}

#[test]
fn the_associated_stylesheet_runs() {
    let dir = folder("associated", &[("a.xsl", stylesheet("", r#"<r><xsl:value-of select="name(/*)"/></r>"#).as_bytes()), ("a.xml", b"<?xml-stylesheet type=\"text/xsl\" href=\"a.xsl\"?><d/>")]);
    let mut request = TransformRequest::new(StylesheetSource::Associated);
    request.source = Some(SourceInput::File(path(&dir, "a.xml")));
    assert_eq!(text(transform(&request)), "<r>d</r>");
    request.source = Some(SourceInput::Bytes { bytes: std::fs::read(dir.join("a.xml")).expect("it is read").into(), base_uri: uri(&dir, "a.xml") });
    assert_eq!(text(transform(&request)), "<r>d</r>");
}

#[test]
fn a_missing_stylesheet_is_an_error_not_a_panic() {
    let dir = folder("missing", &[("plain.xml", b"<d/>")]);
    let e = transform(&request(&dir, false)).err().expect("it is an error");
    assert!(e.code == "KXIO0001" && e.text.contains("a.xsl"), "{} / {}", e.code, e.text);
    // The source names none, or there is no source to name one.
    let mut associated = TransformRequest::new(StylesheetSource::Associated);
    assert_eq!(text(transform(&associated)), "KXIO0001");
    associated.source = Some(SourceInput::File(path(&dir, "plain.xml")));
    let e = transform(&associated).err().expect("it is an error");
    assert!(e.code == "KXIO0001" && e.text.contains("names no XSLT stylesheet"), "{} / {}", e.code, e.text);
    associated.source = Some(SourceInput::File(path(&dir, "none.xml")));
    assert_eq!(text(transform(&associated)), "KXIO0001");
    // A package that is not there.
    let dir = folder("package", &[("a.xsl", stylesheet("", "<r/>").as_bytes())]);
    let mut request = request(&dir, false);
    request.packages = vec![path(&dir, "none.xsl")];
    assert_eq!(text(transform(&request)), "KXIO0001");
}

/// How the job ended, as text gives it; "running" when it has not within ten seconds.
fn ended(job: &mut Job) -> String {
    match job.wait(Duration::from_secs(10)) {
        None => "running".to_owned(),
        Some(Finished::Transform(Ok(outcome))) => outcome.principal_text.text.clone(),
        Some(Finished::XPath(Ok(outcome))) => outcome.text.clone(),
        Some(Finished::XQuery(Ok(outcome))) => outcome.text.text.clone(),
        Some(Finished::Transform(Err(e)) | Finished::XPath(Err(e)) | Finished::XQuery(Err(e))) => e.code.clone(),
    }
}

/// An expression that would take days.
const ENDLESS: &str = "count(for $i in 1 to 1000000, $j in 1 to 1000000 return 1[$i = -1])";

/// A request that spins while it compiles, with a time limit of a minute.
fn spinning() -> TransformRequest {
    let dir = folder("spinning", &[("a.xsl", stylesheet(&format!(r#"<xsl:variable name="v" static="yes" select="{ENDLESS}"/>"#), "<r/>").as_bytes())]);
    limited(request(&dir, false), Limits { time_limit_ms: 60_000, ..Limits::default() })
}

#[test]
fn a_job_ends_with_its_outcome() {
    let dir = folder("job", &[("a.xsl", stylesheet("", r#"<r n="{count(//e)}"/>"#).as_bytes()), ("a.xml", b"<d><e/><e/></d>")]);
    let mut job = Job::start_transform(request(&dir, true));
    // Until a wait has seen the end, the job has not ended for its holder.
    assert!(job.ended().is_none());
    assert_eq!(ended(&mut job), r#"<r n="2"/>"#);
    assert!(matches!(job.ended(), Some(Finished::Transform(Ok(_)))));
    // The same every time it is asked.
    assert_eq!(ended(&mut job), r#"<r n="2"/>"#);
    assert!(matches!(job.wait(Duration::ZERO), Some(Finished::Transform(Ok(_)))));
    // An error is an outcome too.
    let dir = folder("job error", &[("a.xsl", b"<r>")]);
    assert_eq!(ended(&mut Job::start_transform(request(&dir, false))), "XML-WF");
}

#[test]
fn wait_zero_only_looks() {
    let mut job = Job::start_transform(spinning());
    let started = Instant::now();
    assert!(job.wait(Duration::ZERO).is_none());
    assert!(started.elapsed() < Duration::from_millis(200), "{:?}", started.elapsed());
    assert!(job.wait(Duration::from_millis(50)).is_none());
    job.cancel();
    assert_eq!(ended(&mut job), "KXLM0002");
    assert!(job.wait(Duration::ZERO).is_some());
}

#[test]
fn cancel_stops_a_spinning_job_within_a_second() {
    // Compiling, running, and serializing: a thousand million numbers written as JSON.
    let running = folder("running", &[("a.xsl", stylesheet("", &format!(r#"<r><xsl:value-of select="{ENDLESS}"/></r>"#)).as_bytes())]);
    let nested = r#"<xsl:variable name="a" select="array {1 to 1000}"/><xsl:variable name="b" select="array {(1 to 1000) ! $a}"/><xsl:output method="json"/>"#;
    let serializing = folder("serializing", &[("a.xsl", stylesheet(nested, r#"<xsl:sequence select="array {(1 to 1000) ! $b}"/>"#).as_bytes())]);
    let limits = || Limits { time_limit_ms: 60_000, max_bytes: 1 << 30, ..Limits::default() };
    for (what, request) in [("compiling", spinning()), ("running", limited(request(&running, false), limits())), ("serializing", limited(request(&serializing, false), limits()))] {
        let mut job = Job::start_transform(request);
        assert!(job.wait(Duration::from_millis(300)).is_none(), "{what}");
        let asked = Instant::now();
        job.cancel();
        assert_eq!(ended(&mut job), "KXLM0002", "{what}");
        assert!(asked.elapsed() < Duration::from_secs(1), "{what}: {:?}", asked.elapsed());
    }
}

#[test]
fn dropping_a_running_job_joins_it() {
    let mut job = Job::start_transform(spinning());
    assert!(job.wait(Duration::from_millis(200)).is_none());
    let dropped = Instant::now();
    drop(job);
    assert!(dropped.elapsed() < Duration::from_secs(2), "{:?}", dropped.elapsed());
    // One that has ended, and one never waited for.
    let dir = folder("dropped", &[("a.xsl", stylesheet("", "<r/>").as_bytes())]);
    let mut job = Job::start_transform(request(&dir, false));
    assert_eq!(ended(&mut job), "<r/>");
    drop(job);
    drop(Job::start_transform(request(&dir, false)));
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the stack a level costs is measured in the release build")]
fn deep_recursion_is_an_error_on_the_jobs_stack() {
    let function = r#"<xsl:function name="f:f" xmlns:f="urn:f"><xsl:param name="n"/><xsl:sequence select="f:f($n + 1) + 1"/></xsl:function>"#;
    let dir = folder("function", &[("a.xsl", stylesheet(function, r#"<r xmlns:f="urn:f"><xsl:value-of select="f:f(1)"/></r>"#).as_bytes())]);
    assert_eq!(ended(&mut Job::start_transform(request(&dir, false))), "KXLM0004");
    let template = r#"<xsl:template name="t"><xsl:param name="n"/><e><xsl:call-template name="t"><xsl:with-param name="n" select="$n + 1"/></xsl:call-template></e></xsl:template>"#;
    let dir = folder("template", &[("a.xsl", stylesheet(template, r#"<r><xsl:call-template name="t"><xsl:with-param name="n" select="1"/></xsl:call-template></r>"#).as_bytes())]);
    assert_eq!(ended(&mut Job::start_transform(request(&dir, false))), "KXLM0004");
    // An expression of its own depth.
    let mut job = Job::start_xpath(XPathRequest::new("let $f := function($f, $n) { $f($f, $n + 1) + 1 } return $f($f, 1)"));
    assert_eq!(ended(&mut job), "KXLM0004");
}

#[test]
fn xpath_over_a_document() {
    let dir = folder("xpath \u{65E5}", &[("a.xml", b"<d><e>1</e><e>2</e></d>"), ("b.xml", b"<b/>")]);
    let mut request = XPathRequest::new("count(//e), string(/d/e[2]), name(doc('b.xml')/*)");
    request.source = Some(SourceInput::File(path(&dir, "a.xml")));
    let mut job = Job::start_xpath(request.clone());
    let Some(Finished::XPath(Ok(outcome))) = job.wait(Duration::from_secs(10)) else { panic!("{}", ended(&mut job)) };
    assert_eq!((outcome.value.len(), outcome.text.as_str()), (3, r#"integer 2, string "2", string "b""#));
    // The same from bytes; no document at all; an error; a limit.
    request.source = Some(SourceInput::Bytes { bytes: std::fs::read(dir.join("a.xml")).expect("it is read").into(), base_uri: uri(&dir, "a.xml") });
    assert_eq!(ended(&mut Job::start_xpath(request.clone())), r#"integer 2, string "2", string "b""#);
    assert_eq!(ended(&mut Job::start_xpath(XPathRequest::new("1 + 1"))), "integer 2");
    assert_eq!(ended(&mut Job::start_xpath(XPathRequest::new("1 +"))), "XPST0003");
    assert_eq!(ended(&mut Job::start_xpath(XPathRequest::new("//e"))), "XPDY0002");
    request.expression = "count(//e)".to_owned();
    request.limits = Limits { max_bytes: 100, ..Limits::default() };
    assert_eq!(ended(&mut Job::start_xpath(request)), "KXLM0003");
    let mut spinning = XPathRequest::new(ENDLESS);
    spinning.limits = Limits { time_limit_ms: 200, ..Limits::default() };
    assert_eq!(ended(&mut Job::start_xpath(spinning)), "KXLM0002");
}

#[test]
fn a_timezone_out_of_range_is_refused() {
    let dir = folder("timezone", &[("a.xsl", stylesheet("", "<r/>").as_bytes())]);
    for (minutes, expected) in [(840, "<r/>"), (-840, "<r/>"), (841, "KXIO0002"), (-841, "KXIO0002"), (i16::MIN, "KXIO0002")] {
        let mut asked = request(&dir, false);
        asked.implicit_timezone = minutes;
        assert_eq!(text(transform(&asked)), expected, "{minutes} minutes");
    }
    let mut asked = XPathRequest::new("1");
    asked.implicit_timezone = 900;
    assert_eq!(super::xpath(&asked).map(|o| o.text).unwrap_or_else(|e| e.code), "KXIO0002");
    asked.implicit_timezone = -300;
    assert_eq!(super::xpath(&asked).map(|o| o.text).unwrap_or_else(|e| e.code), "integer 1");
}

#[test]
fn the_version_of_a_stylesheet() {
    const XSL: &str = r#"xmlns:xsl="http://www.w3.org/1999/XSL/Transform""#;
    let dir = folder(
        "version 日本",
        &[
            ("one.xsl", format!(r#"<xsl:stylesheet version="1.0" {XSL}/>"#).as_bytes()),
            ("three.xsl", format!("<?xml version=\"1.0\"?>\n<!-- first -->\n<xsl:transform version=\" 3.0 \" {XSL}/>").as_bytes()),
            ("simplified.xsl", format!(r#"<html xsl:version="2.0" version="5" {XSL}/>"#).as_bytes()),
            ("package.xsl", format!(r#"<xsl:package version="3.0" package-version="1.2" name="urn:p" {XSL}/>"#).as_bytes()),
            ("unsaid.xsl", format!(r#"<xsl:stylesheet {XSL}/>"#).as_bytes()),
            ("other.xml", b"<a version='1.0'/>"),
            ("template.xsl", format!(r#"<xsl:template version="1.0" {XSL}/>"#).as_bytes()),
            ("broken.xsl", b"<xsl:stylesheet\n  version='1.0'"),
        ],
    );
    let version = |file: &str| super::stylesheet_version(&path(&dir, file), &Host::default()).map_err(|e| e.code);
    assert_eq!(version("one.xsl"), Ok("1.0".to_owned()));
    assert_eq!(version("three.xsl"), Ok("3.0".to_owned()));
    assert_eq!(version("simplified.xsl"), Ok("2.0".to_owned()));
    assert_eq!(version("package.xsl"), Ok("3.0".to_owned()));
    assert_eq!(version("unsaid.xsl"), Err("XTSE0010".to_owned()));
    assert_eq!(version("other.xml"), Err("XTSE0165".to_owned()));
    assert_eq!(version("template.xsl"), Err("XTSE0165".to_owned()));
    assert_eq!(version("no such.xsl"), Err("KXIO0001".to_owned()));
    assert_eq!(super::stylesheet_version("NUL", &Host::default()).map_err(|e| e.code), Err("KXIO0001".to_owned()));
    // What follows the first start tag is not read: a module that is broken far on says its version all the same.
    let far = format!("<xsl:stylesheet version=\" 3.0 \" {XSL}>{}<broken", "<a/>".repeat(100_000));
    std::fs::write(dir.join("far.xsl"), &far).expect("the file is written");
    assert_eq!(version("far.xsl"), Ok("3.0".to_owned()));
    let broken = super::stylesheet_version(&path(&dir, "broken.xsl"), &Host::default()).expect_err("it is not well-formed");
    assert_eq!((broken.file.as_str(), broken.line), (uri(&dir, "broken.xsl").as_str(), 2));
}

#[test]
fn a_failed_transformation_keeps_its_messages() {
    let told_with = |declarations: &str, body: &str| {
        let dir = folder("messages", &[("a.xsl", stylesheet(declarations, body).as_bytes())]);
        match transform(&request(&dir, false)) {
            Ok(outcome) => ("ok".to_owned(), outcome.messages),
            Err(e) => (e.code, e.messages),
        }
    };
    let told = |body: &str| told_with("", body);
    let (one, two, before) = (("one".to_owned(), false), ("two".to_owned(), true), ("before".to_owned(), false));
    assert_eq!(told("<xsl:message>one</xsl:message><r/>"), ("ok".to_owned(), vec![one.clone()]));
    // The terminating message is the last of them.
    assert_eq!(told(r#"<xsl:message>one</xsl:message><xsl:message terminate="yes">two</xsl:message><r/>"#), ("XTMM9000".to_owned(), vec![one.clone(), two]));
    assert_eq!(told(r#"<xsl:message>before</xsl:message><r><xsl:sequence select="1 div 0"/></r>"#), ("FOAR0001".to_owned(), vec![before.clone()]));
    // An error after the transformation has run: in serializing its result.
    let apart = r#"<xsl:output build-tree="no"/>"#;
    assert_eq!(told_with(apart, r#"<xsl:message>before</xsl:message><xsl:attribute name="a" select="1"/>"#), ("SENR0001".to_owned(), vec![before]));
    // One that never ran has none.
    assert_eq!(told(r#"<xsl:message>one</xsl:message><xsl:no-such/>"#), ("XTSE0010".to_owned(), Vec::new()));
}

#[test]
fn the_results_a_deterministic_function_keeps_are_counted() {
    // A call makes little; what grows is the table of the results kept, whose key holds the arguments: here a
    // string of 200,000 characters, made once, with a number that differs.
    let declarations = r#"<xsl:variable name="long" select="string-join((1 to 20000) ! 'xxxxxxxxxx')"/>
<xsl:function name="f:m" as="xs:integer" new-each-time="no" xmlns:f="urn:f" xmlns:xs="http://www.w3.org/2001/XMLSchema"><xsl:param name="s" as="xs:string"/><xsl:param name="i" as="xs:integer"/><xsl:sequence select="$i"/></xsl:function>"#;
    let run = |calls: u32| {
        let body = format!(r#"<r><xsl:value-of select="count(for $i in 1 to {calls} return f:m($long, $i)[. = 0])" xmlns:f="urn:f"/></r>"#);
        let dir = folder("kept results", &[("a.xsl", stylesheet(declarations, &body).as_bytes())]);
        text(transform(&limited(request(&dir, false), Limits { max_bytes: 8 << 20, time_limit_ms: 60_000, ..Limits::default() })))
    };
    assert_eq!(run(10), "<r>0</r>");
    // 500 keys of 200,000 bytes are 100 MB.
    assert_eq!(run(500), "KXLM0003");
}

#[test]
fn a_job_reading_a_large_source_can_be_stopped() {
    // About 30 MB: reading it takes seconds, and the job is asked to stop while it reads.
    let mut source = String::from("<rows>");
    for i in 0..300_000 {
        source += &format!("<row id=\"{i}\"><name>name of the row {i}</name><v a=\"x\" b=\"y\">123.45</v><note>plain text of some length</note></row>\n");
    }
    source += "</rows>";
    let dir = folder("large source", &[("a.xsl", stylesheet("", r#"<r n="{count(/*/*)}"/>"#).as_bytes())]);
    let mut asked = request(&dir, false);
    asked.source = Some(SourceInput::Bytes { bytes: Arc::from(source.as_bytes()), base_uri: "mem:large.xml".to_owned() });
    let mut job = Job::start_transform(asked.clone());
    std::thread::sleep(Duration::from_millis(100));
    let told = Instant::now();
    job.cancel();
    assert_eq!(ended(&mut job), "KXLM0002");
    assert!(told.elapsed() < Duration::from_secs(1), "{:?} after it was told to stop", told.elapsed());
    // So does its time limit end it.
    let started = Instant::now();
    assert_eq!(text(transform(&limited(asked, Limits { time_limit_ms: 100, ..Limits::default() }))), "KXLM0002");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?} under a limit of 100 ms", started.elapsed());
    // And the reading of a document fn:doc asks for.
    let dir = folder("large doc", &[("a.xsl", stylesheet("", r#"<r n="{count(doc('large.xml')/*/*)}"/>"#).as_bytes()), ("large.xml", source.as_bytes())]);
    let started = Instant::now();
    assert_eq!(text(transform(&limited(request(&dir, false), Limits { time_limit_ms: 100, ..Limits::default() }))), "KXLM0002");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?} under a limit of 100 ms, in fn:doc", started.elapsed());
}

/// What the request gives, on a thread with an evaluation's stack, and the most megabytes that thread held at once
/// over what it held when it began (rounded up).
fn most_held(request: TransformRequest) -> (String, u64) {
    crate::host::run_with_stack(crate::query::EVALUATION_STACK, move || {
        kx_alloc::start_most();
        let before = kx_alloc::held();
        let outcome = text(transform(&request));
        (outcome, u64::try_from(kx_alloc::most() - before).unwrap_or(0).div_ceil(1 << 20))
    })
    .expect("the thread runs")
}

/// A limit of megabytes on the bytes made, with the program's count of what the thread holds.
fn holding(megabytes: u64) -> Limits {
    Limits { max_bytes: megabytes << 20, held: Some(kx_alloc::held), ..Limits::default() }
}

/// What a stylesheet of declarations and body gives under holding(megabytes), and the most megabytes it held.
fn held_under(megabytes: u64, name: &str, declarations: &str, body: &str) -> (String, u64) {
    let dir = folder(name, &[("a.xsl", stylesheet(declarations, body).as_bytes())]);
    most_held(limited(request(&dir, false), holding(megabytes)))
}

/// The stylesheet is stopped for what it holds under a limit of 4 MB, before it holds three times that.
#[track_caller]
fn assert_holds_too_much(name: &str, declarations: &str, body: &str) {
    let (outcome, most) = held_under(4, name, declarations, body);
    assert!(outcome == "KXLM0003" && most <= 12, "{name}: {}, having held {most} MB", outcome.chars().take(60).collect::<String>());
}

const BIG: &str = r#"<xsl:variable name="big" select="1 to 20000"/>"#;

#[test]
fn what_calls_hold_is_counted() {
    // 20,000 integers handed down 300 calls stand in every one of them: 190 MB that nothing counted as made.
    let template = r#"<xsl:template name="a"><xsl:param name="s"/><xsl:param name="d"/><xsl:if test="$d lt 300"><xsl:call-template name="a"><xsl:with-param name="s" select="$s"/><xsl:with-param name="d" select="$d + 1"/></xsl:call-template></xsl:if></xsl:template>"#;
    let start = r#"<xsl:call-template name="a"><xsl:with-param name="s" select="1 to 20000"/><xsl:with-param name="d" select="1"/></xsl:call-template>"#;
    assert_holds_too_much("a template's parameter", template, start);
    let tunnel = r#"<xsl:template name="a"><xsl:param name="s" tunnel="yes"/><xsl:param name="d"/><xsl:if test="$d lt 300"><xsl:call-template name="a"><xsl:with-param name="s" select="$s" tunnel="yes"/><xsl:with-param name="d" select="$d + 1"/></xsl:call-template></xsl:if></xsl:template>"#;
    let start_tunnel = r#"<xsl:call-template name="a"><xsl:with-param name="s" select="1 to 20000" tunnel="yes"/><xsl:with-param name="d" select="1"/></xsl:call-template>"#;
    assert_holds_too_much("a tunnel parameter", tunnel, start_tunnel);
    let function = r#"<xsl:function xmlns:f="urn:f" name="f:down"><xsl:param name="s"/><xsl:param name="d"/><xsl:sequence select="if ($d lt 300) then f:down($s, $d + 1) else count($s)"/></xsl:function>"#;
    assert_holds_too_much("a function's argument", function, r#"<xsl:value-of xmlns:f="urn:f" select="f:down(1 to 20000, 1)"/>"#);
    let inline = r#"<xsl:variable name="g" select="function($g, $s, $d) { if ($d lt 300) then $g($g, $s, $d + 1) else count($s) }"/><xsl:value-of select="$g($g, 1 to 20000, 1)"/>"#;
    assert_holds_too_much("an inline function's argument", "", inline);
    let closed = r#"<xsl:variable name="g" select="let $s := 1 to 20000 return function($g, $d) { if ($d lt 300) then $g($g, $d + 1) else count($s) }"/><xsl:value-of select="$g($g, 1)"/>"#;
    assert_holds_too_much("what an inline function closes over", "", closed);
    // A copy in a local variable of each call, of XSLT and of XPath.
    let local = format!(r#"{BIG}<xsl:template name="a"><xsl:param name="d"/><xsl:variable name="t" select="$big"/><xsl:if test="$d lt 300"><xsl:call-template name="a"><xsl:with-param name="d" select="$d + 1"/></xsl:call-template></xsl:if><xsl:if test="count($t) eq 0"><no/></xsl:if></xsl:template>"#);
    assert_holds_too_much("a local variable", &local, r#"<xsl:call-template name="a"><xsl:with-param name="d" select="1"/></xsl:call-template>"#);
    let bound = format!(r#"{BIG}<xsl:function xmlns:f="urn:f" name="f:down"><xsl:param name="d"/><xsl:sequence select="let $t := $big return if ($d lt 300) then f:down($d + 1) + count($t) else 0"/></xsl:function>"#);
    assert_holds_too_much("a let", &bound, r#"<xsl:value-of xmlns:f="urn:f" select="f:down(1)"/>"#);
    // Function items that each hold a copy.
    assert_holds_too_much("closures", BIG, r#"<xsl:value-of select="count(for $i in 1 to 300 return (let $s := $big return function() { $s }))"/>"#);
    assert_holds_too_much("partial applications", BIG, r#"<xsl:value-of select="count(for $i in 1 to 300 return subsequence($big, ?))"/>"#);
}

#[test]
fn what_a_call_held_is_counted_no_more() {
    // 2,000 calls one after another, each handed the 20,000 integers: more than a gigabyte, were every copy still
    // counted.
    let declarations = format!(
        r#"{BIG}<xsl:template name="a"><xsl:param name="s"/><xsl:variable name="t" select="$s"/><xsl:if test="count($t) ne 20000"><no/></xsl:if></xsl:template>
<xsl:function xmlns:f="urn:f" name="f:n"><xsl:param name="s"/><xsl:sequence select="let $t := $s return count($t)"/></xsl:function>"#
    );
    let body = r#"<r><xsl:for-each select="1 to 2000"><xsl:call-template name="a"><xsl:with-param name="s" select="$big"/></xsl:call-template></xsl:for-each><xsl:value-of xmlns:f="urn:f" select="sum(for $i in 1 to 2000 return f:n($big)), sum(for $i in 1 to 2000 return (function($s) { count($s) })($big))"/></r>"#;
    assert_eq!(held_under(4, "calls one after another", &declarations, body).0, "<r>40000000 40000000</r>");
    let again = r#"<r><xsl:iterate select="1 to 2000"><xsl:param name="s" select="()"/><xsl:on-completion><xsl:value-of select="count($s)"/></xsl:on-completion><xsl:variable name="t" select="$big"/><xsl:next-iteration><xsl:with-param name="s" select="$t"/></xsl:next-iteration></xsl:iterate></r>"#;
    assert_eq!(held_under(4, "set again", BIG, again).0, "<r>20000</r>");
}

#[test]
fn what_xsl_value_of_gathers_is_counted_while_it_is_held() {
    // Each call gathers 10,000 integers for its xsl:value-of - counted apart, as they are gone when it has joined
    // them - and calls the next before it joins them: 40 calls hold them all.
    let some = r#"<xsl:variable name="some" select="1 to 10000"/>"#;
    let nested = format!(r#"{some}<xsl:template name="a"><xsl:param name="d"/><xsl:variable name="v"><xsl:value-of><xsl:sequence select="$some"/><xsl:if test="$d lt 40"><xsl:call-template name="a"><xsl:with-param name="d" select="$d + 1"/></xsl:call-template></xsl:if></xsl:value-of></xsl:variable><xsl:if test="empty($v)"><no/></xsl:if></xsl:template>"#);
    let start = r#"<r><xsl:call-template name="a"><xsl:with-param name="d" select="1"/></xsl:call-template></r>"#;
    assert_holds_too_much("value-of inside value-of", &nested, start);
    // It is what the thread holds that stops it: with no count kept, it runs, holding more than three times the
    // limit.
    let dir = folder("value-of uncounted", &[("a.xsl", stylesheet(&nested, start).as_bytes())]);
    let (outcome, most) = most_held(limited(request(&dir, false), Limits { max_bytes: 4 << 20, ..Limits::default() }));
    assert!(outcome == "<r/>" && most > 12, "uncounted: {outcome}, having held {most} MB");
    // One after another, each is gone when its strings are joined.
    let after = r#"<r><xsl:for-each select="1 to 20"><xsl:value-of><xsl:sequence select="$some"/></xsl:value-of></xsl:for-each></r>"#;
    // The separator of a sequence constructor's items is the zero-length string.
    let one = (1..=10000).map(|i| i.to_string().len()).sum::<usize>();
    assert_eq!(held_under(4, "value-of after value-of", some, after).0.len(), 20 * one + 7);
}

#[test]
fn a_document_is_counted_while_its_tree_is_built() {
    // 2 MB of empty elements make a tree of many times that: the reading stops when the job holds too much, not
    // after the tree is built.
    let flat = format!("<r>{}</r>", "<a/>".repeat(500_000));
    let counting = r#"<n><xsl:value-of select="count(//a)"/></n>"#;
    let dir = folder("a flat source", &[("a.xsl", stylesheet("", counting).as_bytes()), ("a.xml", flat.as_bytes())]);
    let (outcome, most) = most_held(limited(request(&dir, true), holding(4)));
    assert!(outcome == "KXLM0003" && most <= 12, "the source: {outcome}, having held {most} MB");
    // The same text given to fn:parse-xml, as a parameter (which nothing counts as made).
    let parsing = r#"<n><xsl:value-of select="count(parse-xml($p)//a)"/></n>"#;
    let dir = folder("a flat text", &[("a.xsl", stylesheet(r#"<xsl:param name="p"/>"#, parsing).as_bytes())]);
    let mut request = limited(request(&dir, false), holding(4));
    request.params.push((crate::xdm::item::QNameValue { prefix: String::new(), uri: String::new(), local: "p".to_owned() }, vec![crate::xdm::item::Item::Atomic(crate::xdm::item::Atomic::string(flat.as_str()))]));
    let (outcome, most) = most_held(request);
    assert!(outcome == "KXLM0003" && most <= 12, "fn:parse-xml: {outcome}, having held {most} MB");
}

#[test]
fn an_error_in_a_stylesheet_given_as_text_is_where_it_was_run() {
    let inner = "<xsl:stylesheet version=\"3.0\" xmlns:xsl=\"http://www.w3.org/1999/XSL/Transform\">\n<xsl:template name=\"xsl:initial-template\">\n<r><xsl:value-of select=\"1 div 0\"/></r></xsl:template></xsl:stylesheet>";
    let declarations = format!("<xsl:variable name=\"t\"><![CDATA[{inner}]]></xsl:variable>");
    let body = r#"<xsl:sequence select="transform(map { 'stylesheet-text': string($t), 'initial-template': QName('http://www.w3.org/1999/XSL/Transform', 'initial-template') })?output"/>"#;
    let dir = folder("stylesheet text", &[("a.xsl", stylesheet(&declarations, body).as_bytes())]);
    let e = transform(&request(&dir, false)).err().expect("it divides by zero");
    // Not line 3 of no file: the place of the call, and the line of the text in the message.
    assert_eq!(e.code, "FOAR0001");
    assert!(e.file.ends_with("a.xsl") && e.line != 0, "{:?} {}", e.file, e.line);
    assert!(e.text.contains("(line 3 of the stylesheet given to fn:transform, 1:"), "{}", e.text);
}

/// A request for the query text, over the document of the bytes when there are some.
fn query(text: &str, source: Option<&[u8]>) -> XQueryRequest {
    let mut request = XQueryRequest::new(QuerySource::Text { text: text.to_owned(), base_uri: String::new() });
    request.source = source.map(|bytes| SourceInput::Bytes { bytes: bytes.into(), base_uri: "file:///in.xml".to_owned() });
    request
}

#[test]
fn xquery_over_a_document() {
    let source: &[u8] = b"<d><e>1</e><e>2</e></d>";
    let mut job = Job::start_xquery(query("<n>{count(//e)}</n>", Some(source)));
    let Some(Finished::XQuery(Ok(outcome))) = job.wait(Duration::from_secs(10)) else { panic!("{}", ended(&mut job)) };
    assert_eq!((outcome.value.len(), outcome.text.text.as_str(), outcome.text.encoding.to_ascii_uppercase().as_str()), (1, r#"<?xml version="1.0" encoding="UTF-8"?><n>2</n>"#, "UTF-8"));
    // Output declarations, an external variable, one with no value, an error and the limits.
    let mut request = query(r#"declare namespace output = "http://www.w3.org/2010/xslt-xquery-serialization"; declare option output:method "text"; declare variable $p external; $p || '/' || /d/e[1]"#, Some(source));
    request.params.push((crate::xdm::item::QNameValue { prefix: String::new(), uri: String::new(), local: "p".to_owned() }, vec![crate::xdm::item::Item::Atomic(crate::xdm::item::Atomic::string("x"))]));
    assert_eq!(ended(&mut Job::start_xquery(request)), "x/1");
    assert_eq!(ended(&mut Job::start_xquery(query("declare variable $p external; $p", None))), "XPDY0002");
    assert_eq!(ended(&mut Job::start_xquery(query("declare namespace output = 'http://www.w3.org/2010/xslt-xquery-serialization'; declare option output:method 'none'; 1", None))), "SEPM0016");
    assert_eq!(ended(&mut Job::start_xquery(query("1 +", None))), "XPST0003");
    let mut limited = query("count(//e)", Some(source));
    limited.limits = Limits { max_bytes: 100, ..Limits::default() };
    assert_eq!(ended(&mut Job::start_xquery(limited)), "KXLM0003");
    let mut spinning = query(ENDLESS, None);
    spinning.limits = Limits { time_limit_ms: 200, ..Limits::default() };
    assert_eq!(ended(&mut Job::start_xquery(spinning)), "KXLM0002");
    let mut job = Job::start_xquery(query(ENDLESS, None));
    assert!(job.wait(Duration::from_millis(300)).is_none());
    let asked = Instant::now();
    job.cancel();
    assert_eq!(ended(&mut job), "KXLM0002");
    assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
}

#[test]
fn xquery_from_a_file_imports_beside_it() {
    let dir = folder("xquery \u{65E5}", &[
        ("main.xq", b"import module namespace m = 'urn:m' at 'm.xq'; m:twice(21)"),
        ("m.xq", b"module namespace m = 'urn:m'; declare function m:twice($n) { $n * 2 };"),
    ]);
    let mut request = XQueryRequest::new(QuerySource::File(path(&dir, "main.xq")));
    request.limits = Limits::default();
    assert_eq!(ended(&mut Job::start_xquery(request)), r#"<?xml version="1.0" encoding="UTF-8"?>42"#);
    assert_eq!(ended(&mut Job::start_xquery(XQueryRequest::new(QuerySource::File(path(&dir, "none.xq"))))), "KXIO0001");
}

#[test]
fn an_unstreamable_construct_runs_whole_only_when_allowed() {
    // A streamable mode whose rule asks for last() is not streamable (XSLT 3.0 chapter 19): refused (XTSE3430)
    // unless the request allows running it with the document read whole.
    let declarations = r#"<xsl:mode streamable="yes"/><xsl:template match="e"><xsl:value-of select="last()"/></xsl:template>"#;
    let dir = folder("unstreamable", &[("a.xsl", stylesheet(declarations, "<xsl:apply-templates select='d/e'/>").as_bytes()), ("a.xml", b"<d><e/><e/></d>")]);
    assert_eq!(text(transform(&request(&dir, true))), "XTSE3430");
    let mut allowed = request(&dir, true);
    allowed.allow_unstreamable = true;
    assert_eq!(text(transform(&allowed)), "22");
}

#[test]
fn a_streamed_source_has_its_accumulators() {
    // twice asks for n's value: n's events come first. text() sees no white space stripped; the skipped element's
    // nodes are counted all the same, and a cut (f, g) has the values after its nodes.
    let xsl = r##"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
<xsl:output omit-xml-declaration="yes"/>
<xsl:strip-space elements="*"/>
<xsl:mode streamable="yes" use-accumulators="#all" on-no-match="deep-skip"/>
<xsl:accumulator name="twice" initial-value="0" streamable="yes"><xsl:accumulator-rule match="e" phase="end" select="accumulator-after('n') * 2"/></xsl:accumulator>
<xsl:accumulator name="n" initial-value="0" streamable="yes"><xsl:accumulator-rule match="e" select="$value + 1"/></xsl:accumulator>
<xsl:accumulator name="texts" initial-value="0" streamable="yes"><xsl:accumulator-rule match="text()" select="$value + 1"/></xsl:accumulator>
<xsl:template match="/"><r><xsl:apply-templates/></r></xsl:template>
<xsl:template match="d"><xsl:apply-templates/></xsl:template>
<xsl:template match="e"><e n="{accumulator-before('n')}" t="{accumulator-before('texts')}"/></xsl:template>
<xsl:template match="f"><f after="{accumulator-after('texts')}"/></xsl:template>
<xsl:template match="g"><g twice="{accumulator-after('twice')}"/></xsl:template>
</xsl:stylesheet>"##;
    let xml = b"<d> <e>a</e> <skip><e>b</e></skip> <f><e>c</e></f> <g><e/></g> <e/> </d>";
    let dir = folder("streamed accumulators", &[("a.xsl", xsl.as_bytes()), ("a.xml", xml)]);
    let expected = r#"<r><e n="1" t="0"/><f after="3"/><g twice="8"/><e n="5" t="3"/></r>"#;
    for stream in [false, true] {
        let mut request = request(&dir, true);
        request.stream_source = stream;
        let outcome = transform(&request).unwrap_or_else(|e| panic!("{}", e.text));
        assert_eq!((outcome.principal_text.text.as_str(), outcome.streamed), (expected, stream));
    }
}

/// What the updating query gave: its updated documents as (URI, text, put), or its error's code.
fn updated(request: XQueryRequest) -> Result<Vec<(String, String, bool)>, String> {
    let mut job = Job::start_xquery(request);
    match job.wait(Duration::from_secs(10)) {
        Some(Finished::XQuery(Ok(outcome))) => Ok(outcome.updated.iter().map(|u| (u.text.uri.clone(), u.text.text.clone(), u.put)).collect()),
        Some(Finished::XQuery(Err(e))) => Err(e.code.clone()),
        _ => panic!("{}", ended(&mut job)),
    }
}

#[test]
fn xquery_updates_the_documents_it_read_and_puts() {
    let source: &[u8] = b"<d><e>1</e></d>";
    let changed = updated(query("replace value of node /d/e with 'x', insert node <f/> into /d", Some(source))).expect("it updates");
    assert_eq!(changed, [("file:///in.xml".to_owned(), "<d><e>x</e><f/></d>".to_owned(), false)]);
    // What fn:put puts of a tree the updates change is that node as changed; the documents read come first.
    let put = updated(query("put(/d, 'file:///p.xml'), delete node /d/e, put(<a/>, 'file:///a.xml')", Some(source))).expect("it puts");
    let texts: Vec<(&str, bool)> = put.iter().map(|(uri, _, put)| (uri.as_str(), *put)).collect();
    assert_eq!(texts, [("file:///in.xml", false), ("file:///p.xml", true), ("file:///a.xml", true)]);
    assert!(put[1].1.ends_with("<d/>") && put[2].1.ends_with("<a/>"), "{put:?}");
    // A tree the query made is changed for its errors only.
    assert_eq!(updated(query("delete node <r><a/></r>/a", None)), Ok(Vec::new()));
    assert_eq!(updated(query("let $r := <r/> return (insert node attribute a {1} into $r, insert node attribute a {2} into $r)", None)), Err("XUDY0021".to_owned()));
    // The documents read in the order of their URIs, those not changed left out.
    let dir = folder("updated documents", &[("a.xml", b"<d><e/></d>"), ("b.xml", b"<d><e/></d>"), ("c.xml", b"<d/>")]);
    let mut request = XQueryRequest::new(QuerySource::Text { text: "count(doc('c.xml')/d), delete node doc('b.xml')/d/e, delete node doc('a.xml')/d/e".to_owned(), base_uri: uri(&dir, "q.xq") });
    request.limits = Limits::default();
    let read: Vec<(String, String)> = updated(request).expect("it updates").into_iter().map(|(uri, text, _)| (uri, text)).collect();
    assert_eq!(read, [(uri(&dir, "a.xml"), "<d/>".to_owned()), (uri(&dir, "b.xml"), "<d/>".to_owned())]);
}

#[test]
fn an_updating_query_stops_at_its_limits() {
    // A million insertions into one node are counted as they are made.
    let million = "copy $c := <r/> modify (for $i in 1 to 1000000 return insert node <a/> into $c) return count($c/a)";
    let mut limited = query(million, None);
    limited.limits = Limits { max_bytes: 10 << 20, ..Limits::default() };
    assert_eq!(ended(&mut Job::start_xquery(limited)), "KXLM0003");
    let mut timed = query(million, None);
    timed.limits = Limits { time_limit_ms: 50, ..Limits::default() };
    assert_eq!(ended(&mut Job::start_xquery(timed)), "KXLM0002");
}
