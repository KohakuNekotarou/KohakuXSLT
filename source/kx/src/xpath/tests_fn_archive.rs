//! The EXPath Archive 1.0 functions (arch:). The archives read here were written by another program (Python's
//! zipfile and gzip modules); the EXPath test set (expath-archive) runs through kxtest's qt3run.

use super::context::Limits;
use super::expath::{ARCH_NAMESPACE, BIN_NAMESPACE};
use super::test_helpers::{EvalSetup, run_with};

/// a.txt (stored, 2020-05-17T10:30:04, "Some text here") and dir/b.xml (deflated, 2021-01-02T03:04:06,
/// "<r>" 200 "x" "</r>").
const PYTHON_ZIP: &str = "UEsDBBQAAAAAAMJTsVC7Vp9QDgAAAA4AAAAFAAAAYS50eHRTb21lIHRleHQgaGVyZVBLAwQUAAAACACDGCJS/0Bt0wwAAADPAAAACQAAAGRpci9iLnhtbLMpsqsYJsBGv8gOAFBLAQIUAxQAAAAAAMJTsVC7Vp9QDgAAAA4AAAAFAAAAAAAAAAAAAACAAQAAAABhLnR4dFBLAQIUAxQAAAAIAIMYIlL/QG3TDAAAAM8AAAAJAAAAAAAAAAAAAACAATEAAABkaXIvYi54bWxQSwUGAAAAAAIAAgBqAAAAZAAAAAAA";

/// One unnamed member, "hello gzip", at 2020-09-13T12:26:40Z.
const PYTHON_GZIP: &str = "H4sIAAAQXl8C/8tIzcnJV0ivyiwAABlq0t8KAAAA";

fn setup() -> EvalSetup {
    EvalSetup {
        namespaces: vec![("arch".into(), ARCH_NAMESPACE.into()), ("bin".into(), BIN_NAMESPACE.into()), ("map".into(), "http://www.w3.org/2005/xpath-functions/map".into())],
        ..EvalSetup::default()
    }
}

fn arch(expression: &str) -> String {
    let expression = expression.replace("$zip", &format!("xs:base64Binary('{PYTHON_ZIP}')")).replace("$gz", &format!("xs:base64Binary('{PYTHON_GZIP}')"));
    run_with(&expression, &setup())
}

fn check(cases: &[(&str, &str)]) {
    for (expression, expected) in cases {
        assert_eq!(arch(expression), *expected, "{expression}");
    }
}

#[test]
fn reads_what_another_program_wrote() {
    check(&[
        ("arch:entry-names($zip)", "string \"a.txt\", string \"dir/b.xml\""),
        ("string(arch:options($zip)/@format)", "string \"zip\""),
        ("string(arch:options($zip)/arch:algorithm/@value)", "string \"mixed\""),
        ("for $e in arch:entries($zip) return string($e)", "string \"a.txt\", string \"dir/b.xml\""),
        ("arch:entries($zip)[2]/arch:size/@value/string()", "string \"207\""),
        ("arch:entries($zip)[1]/@last-modified/string()", "string \"2020-05-17T10:30:04\""),
        ("arch:entries($zip)[1]/arch:name/@value/string()", "string \"a.txt\""),
        ("arch:extract-text($zip, 'a.txt')", "string \"Some text here\""),
        ("string-length(arch:extract-text($zip, 'dir/b.xml', 'UTF-8'))", "integer 207"),
        ("count(arch:extract-binary($zip, ('a.txt', 'a.txt')))", "integer 2"),
        ("arch:extract-text($zip, 'c.txt')", "unknown-entry"),
        ("arch:extract-text($zip, 'a.txt', 'NOT-AN-ENCODING')", "unknown-encoding"),
        ("arch:entries(bin:part($zip, 4, 50))", "read-error"),
        ("arch:options-map($zip)('format')", "string \"zip\""),
        ("arch:entries-map($zip)('dir/b.xml')('compression')", "string \"deflate\""),
        ("arch:entries-map($zip)('a.txt')('position')", "integer 1"),
        ("sort(map:keys(arch:entries-map($zip, true())('a.txt')))", "string \"compressed-size\", string \"compression\", string \"content\", string \"last-modified\", string \"position\", string \"size\""),
        ("arch:extract-text-map($zip, map { 'a.txt': map {} })", "string \"Some text here\""),
        ("arch:extract-map($zip, map { 'a.txt': map { 'encoding': 'utf-8' } })('a.txt')('content')", "string \"Some text here\""),
    ]);
}

#[test]
fn reads_gzip() {
    check(&[
        ("arch:options-map($gz)('format')", "string \"gzip\""),
        ("arch:entry-names($gz)", "string \"\""),
        ("arch:extract-text($gz, '')", "string \"hello gzip\""),
        ("arch:entries-map($gz)('')('last-modified')", "dateTime 2020-09-13T12:26:40Z"),
        ("arch:extract-text(arch:update($gz, 'n.txt', arch:text('two')), 'n.txt')", "string \"two\""),
        ("arch:entry-names(arch:update($gz, 'n.txt', arch:text('two')))", "string \"\", string \"n.txt\""),
        ("arch:extract-text(arch:create(('x', 'y'), (arch:text('1'), arch:text('2')), parse-xml(\"<arch:options xmlns:arch='http://expath.org/ns/archive'><arch:format value='gzip'/></arch:options>\")/*), 'y')", "string \"2\""),
    ]);
}

#[test]
fn writes_and_reads_back() {
    check(&[
        ("arch:extract-text(arch:create('new.txt', arch:text('A simple string')), 'new.txt')", "string \"A simple string\""),
        ("arch:create(('a', 'b'), arch:text('x'))", "entry-data-mismatch"),
        // A name given twice: the later value, in the first one's place.
        ("let $a := arch:create(('a', 'b', 'a'), (arch:text('1'), arch:text('2'), arch:text('3'))) return (arch:entry-names($a), arch:extract-text($a, 'a'))", "string \"a\", string \"b\", string \"3\""),
        ("arch:entry-names(arch:update($zip, ('new.txt', 'a.txt'), (arch:text('n'), arch:text('u'))))", "string \"a.txt\", string \"dir/b.xml\", string \"new.txt\""),
        ("arch:extract-text(arch:update($zip, 'a.txt', arch:text('u')), ('a.txt', 'dir/b.xml'))[1]", "string \"u\""),
        // An updated entry keeps its compression; one kept is copied as it was.
        ("arch:entries-map(arch:update($zip, 'a.txt', arch:text(string-join((1 to 100) ! 'aa'))))('a.txt')('compression')", "string \"stored\""),
        ("arch:entries(arch:update($zip, 'a.txt', arch:text('u')))[2]/@compressed-size/string()", "string \"12\""),
        ("arch:entries(arch:update($zip, 'a.txt', arch:text('u'), xs:dateTime('2024-02-03T04:05:06')))[1]/@last-modified/string()", "string \"2024-02-03T04:05:06\""),
        ("arch:entries(arch:update($zip, 'a.txt', arch:text('u')))[1]/@last-modified/string()", "string \"2020-05-17T10:30:04\""),
        ("arch:entry-names(arch:delete($zip, 'a.txt'))", "string \"dir/b.xml\""),
        ("arch:delete($zip, ()) = $zip", "boolean true"),
        ("arch:delete($zip, 'nope')", "unknown-entry"),
        ("arch:entries-map(arch:create('d/', arch:text('ignored')))('d/')('size')", "integer 0"),
        ("arch:options(arch:create('a', arch:text('aaaa'), parse-xml(\"<arch:options xmlns:arch='http://expath.org/ns/archive'><arch:algorithm value='stored'/></arch:options>\")/*))/@compression/string()", "string \"stored\""),
        ("arch:create('a', arch:text('a'), parse-xml(\"<arch:options xmlns:arch='http://expath.org/ns/archive'><arch:format value='tar'/></arch:options>\")/*)", "read-error"),
        ("bin:decode-string(arch:text('\u{e9}', 'ISO-8859-1'), 'ISO-8859-1')", "string \"\u{e9}\""),
        ("arch:text('\u{3042}', 'US-ASCII')", "SERE0008"),
        ("arch:text('a', 'EBCDIC-X')", "unknown-encoding"),
        ("arch:text(())", "base64Binary "),
        ("bin:decode-string(arch:xml(parse-xml(\"<a b='1'/>\"), parse-xml(\"<output:serialization-parameters xmlns:output='http://www.w3.org/2010/xslt-xquery-serialization'><output:omit-xml-declaration value='yes'/></output:serialization-parameters>\")/*))", "string \"<a b=\"1\"/>\""),
        ("arch:to-files($zip)", "KXNI0001"),
    ]);
}

#[test]
fn the_map_interface_writes() {
    check(&[
        ("arch:entry-names(arch:create-map(map { 'b': map { 'content': arch:text('2'), 'position': 2 }, 'a': map { 'content': 'one', 'encoding': 'utf-8', 'position': 1 }, 'c': map {} }))", "string \"a\", string \"b\", string \"c\""),
        ("arch:create-map(map { 'b': map { 'position': 1 }, 'a': map { 'position': 1 } })", "duplicate-position"),
        ("arch:extract-text(arch:create-map(map { 'a': map { 'content': 'one', 'encoding': 'utf-8' } }), 'a')", "string \"one\""),
        ("arch:entries-map(arch:create-map(map { 'a': map { 'content': arch:text(string-join((1 to 100) ! 'aa')) } }, map { 'compression-level': 0 }))('a')('compression')", "string \"stored\""),
        ("arch:entry-names(arch:update-map($zip, map { 'z': map { 'content': arch:text('z') } }))", "string \"a.txt\", string \"dir/b.xml\", string \"z\""),
        ("arch:entry-names(arch:delete-map($zip, map { 'a.txt': () }))", "string \"dir/b.xml\""),
        ("arch:delete-map($zip, map { 'q': () })", "unknown-entry"),
        ("count(arch:extract-binary-map($zip, map { 'a.txt': (), 'dir/b.xml': () }))", "integer 2"),
    ]);
}

#[test]
fn errors_are_in_the_archive_namespace() {
    let mut sc = super::context::StaticContext::default();
    sc.namespaces.insert("arch".into(), ARCH_NAMESPACE.into());
    let compiled = super::compiler::compile_xpath("arch:extract-text(arch:create('a', arch:text('a')), 'b')", &sc).expect("compiles");
    let mut dc = super::context::DynamicContext::default();
    let e = super::compiler::evaluate(&compiled, &mut dc).expect_err("raises");
    assert_eq!(e.code, "unknown-entry");
    assert_eq!(e.code_namespace.as_deref(), Some(ARCH_NAMESPACE));
}

#[test]
fn what_an_entry_opens_to_counts_against_the_byte_limit() {
    let mut s = setup();
    s.limits = Limits { max_bytes: 4096, ..Limits::default() };
    // 1501 octets that DEFLATE packs small: opened once they fit (with the 1501 that made them), twice they do not.
    let big = "arch:create('big', bin:pad-left(bin:hex('01'), 1500))";
    assert_eq!(run_with(&format!("bin:length(arch:extract-binary({big}, 'big'))"), &s), "integer 1501");
    assert_eq!(run_with(&format!("arch:extract-binary({big}, ('big', 'big'))"), &s), "KXLM0003");
}
