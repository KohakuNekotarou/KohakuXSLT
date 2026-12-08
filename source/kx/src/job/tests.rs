use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use super::{JobError, SourceInput, StylesheetSource, TransformOutcome, TransformRequest, transform};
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
    // The source's too.
    let dir = folder("broken source", &[("a.xsl", stylesheet("", "<r/>").as_bytes()), ("a.xml", b"<d>\n<e>\n</d>")]);
    let e = transform(&request(&dir, true)).err().expect("it is an error");
    assert!(e.code == "XML-WF" && e.text.starts_with(&format!("{}:3:", uri(&dir, "a.xml"))), "{}", e.text);
    // A stylesheet that is XML and not XSLT: the error's name first.
    let dir = folder("wrong", &[("a.xsl", stylesheet(r#"<xsl:template name="t" match="e" bogus="1"/>"#, "<r/>").as_bytes())]);
    let e = transform(&request(&dir, false)).err().expect("it is an error");
    assert!(e.code.starts_with("XTSE") && e.text.starts_with(&format!("{}: ", e.code)), "{} / {}", e.code, e.text);
    // An expression that is wrong: its place in the expression first.
    let dir = folder("expression", &[("a.xsl", stylesheet("", r#"<r><xsl:value-of select="1 +"/></r>"#).as_bytes())]);
    let e = transform(&request(&dir, false)).err().expect("it is an error");
    assert!(e.code == "XPST0003" && e.text.contains(": XPST0003: "), "{} / {}", e.code, e.text);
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
