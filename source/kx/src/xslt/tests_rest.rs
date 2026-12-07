//! Rules the suites' last failing cases pointed at (M3f F9): one test a rule, with its section of the specification.

use std::sync::atomic::{AtomicU32, Ordering};

use super::eval::Initial;
use super::test_helpers::{XSL, run_xsl, run_xsl_configured, run_xsl_dc, serialize_xsl};
use crate::tree::NodeRef;
use crate::xdm::item::{Item, QNameValue};

fn sheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' exclude-result-prefixes='#all'>{body}</xsl:stylesheet>")
}

const MAIN: &str = "<xsl:template name='xsl:initial-template'>";

fn f(local: &str) -> QNameValue {
    QNameValue { prefix: "f".into(), uri: "urn:f".into(), local: local.to_owned() }
}

/// A folder of its own with the files given written into it: its file: URI, ending in a slash.
fn folder(files: &[(&str, &str)]) -> (std::path::PathBuf, String) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("kx-rest-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, content) in files {
        std::fs::write(dir.join(name), content).unwrap();
    }
    let uri = format!("file:///{}/", dir.to_string_lossy().replace('\\', "/"));
    (dir, uri)
}

/// Section 2.3.5 (XTDE0041): the initial function is one whose visibility is public or final, and a function of an
/// xsl:stylesheet is private unless it says otherwise (section 3.5.3.1: only templates and modes are exposed).
#[test]
fn the_initial_function_is_public() {
    let s = sheet("<xsl:function name='f:open' visibility='public'><xsl:sequence select='1'/></xsl:function><xsl:function name='f:last' visibility='final'><xsl:sequence select='2'/></xsl:function><xsl:function name='f:own'><xsl:sequence select='3'/></xsl:function><xsl:function name='f:closed' visibility='private'><xsl:sequence select='4'/></xsl:function>");
    let called = |local: &str| run_xsl_configured(&s, None, |t| t.initial = Initial::Function { name: f(local), args: Vec::new() });
    assert_eq!(called("open"), "1");
    assert_eq!(called("last"), "2");
    assert_eq!(called("own"), "XTDE0041");
    assert_eq!(called("closed"), "XTDE0041");
}

/// Section 2.9 (XTSE0020): a value an attribute does not take is a static error when it is written without curly
/// brackets, though the attribute is a value template; XTDE0030 when an expression gives it.
#[test]
fn a_fixed_terminate_is_checked_statically() {
    let never = |attribute: &str| run_xsl(&sheet(&format!("{MAIN}<out><xsl:if test='false()'><xsl:message {attribute}>m</xsl:message></xsl:if></out></xsl:template>")), None);
    assert_eq!(never("terminate='NO'"), "XTSE0020");
    assert_eq!(never("terminate=' no '"), "<out/>");
    assert_eq!(never("terminate=\"{'NO'}\""), "<out/>");
    assert_eq!(run_xsl(&sheet(&format!("{MAIN}<out><xsl:message terminate=\"{{'NO'}}\">m</xsl:message></out></xsl:template>")), None), "XTDE0030");
}

/// Section 3.10: where forwards compatible behavior is in effect, an XSLT element this version does not define is
/// set aside with its attributes - an expression in its use-when that cannot be compiled among them
/// (xslt30-test forwards-008).
#[test]
fn use_when_of_an_unknown_element() {
    let future = |version: &str| format!("<xsl:stylesheet version='{version}' xmlns:xsl='{XSL}'><xsl:new-declaration use-when='fn:new-function()'/>{MAIN}<out/></xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&future("4.0"), None), "<out/>");
    assert_eq!(run_xsl(&future("3.0"), None), "XPST0081");
    // A known element's use-when is an error as before.
    let known = format!("<xsl:stylesheet version='4.0' xmlns:xsl='{XSL}'><xsl:variable name='v' select='1' use-when='fn:new-function()'/>{MAIN}<out/></xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&known, None), "XPST0081");
}

/// Section 20.2.2: fn:element-available expands an unprefixed name with the default namespace in scope.
#[test]
fn element_available_uses_the_default_namespace() {
    let asked = |declaration: &str| run_xsl(&sheet(&format!("{MAIN}<variable {declaration} name='v' select=\"element-available('value-of'), element-available('no-such')\"/><xsl:value-of select='$v'/></xsl:template>")), None);
    assert_eq!(run_xsl(&sheet(&format!("{MAIN}<xsl:value-of select=\"element-available('value-of'), element-available('xsl:value-of')\"/></xsl:template>")), None), "false true");
    assert_eq!(asked(&format!("xmlns='{XSL}'")), "true false");
}

/// Section 18.2.5: a dynamic error in initial-value is the error of every call of accumulator-before and
/// accumulator-after that names the accumulator (xslt30-test accumulator-056); one in a rule stays with the values
/// computed from it.
#[test]
fn an_error_in_an_initial_value_is_every_call_s() {
    let counted = |initial: &str, item: &str| {
        let declarations = format!("<xsl:accumulator name='a' initial-value='{initial}'><xsl:accumulator-rule match='sec' select='0'/><xsl:accumulator-rule match='item' select='{item}'/></xsl:accumulator><xsl:mode use-accumulators='a'/>");
        let body = "<xsl:for-each select='//item'><xsl:try><xsl:value-of select=\"accumulator-before('a')\"/><xsl:catch errors='*:FOAR0001'>E</xsl:catch></xsl:try></xsl:for-each>";
        run_xsl(&sheet(&format!("{declarations}<xsl:template match='/'>{body}</xsl:template>")), Some("<doc><item/><sec><item/><item/></sec></doc>"))
    };
    assert_eq!(counted("5", "$value + 1"), "612");
    assert_eq!(counted("1 div 0", "$value + 1"), "EEE");
    assert_eq!(counted("5", "$value + 1 + (1 idiv (5 - $value))"), "E12");
}

/// Section 10.3.8: cache="yes" asks for the results of earlier calls to be kept, without which this does not end.
#[test]
fn a_cached_function_keeps_its_results() {
    let fib = |attributes: &str| {
        let s = sheet(&format!("<xsl:function name='f:fib' as='xs:integer' {attributes}><xsl:param name='n' as='xs:integer'/><xsl:sequence select='if ($n le 2) then 1 else f:fib($n - 1) + f:fib($n - 2)'/></xsl:function>{MAIN}<xsl:value-of select='f:fib(80)'/></xsl:template>"));
        run_xsl_dc(&s, None, |dc| dc.limits.time_limit_ms = 3000)
    };
    assert_eq!(fib("cache='yes'"), "23416728348467685");
    assert_eq!(fib("cache='yes' new-each-time='maybe'"), "23416728348467685");
    // A function that is to give new nodes each time is evaluated each time.
    let fresh = sheet(&format!("<xsl:function name='f:node' cache='yes' new-each-time='yes'><xsl:param name='n'/><a/></xsl:function>{MAIN}<xsl:value-of select='f:node(1) is f:node(1)'/></xsl:template>"));
    assert_eq!(run_xsl(&fresh, None), "false");
}

/// Serialization 3.1 sections 7.1 and 6.1.1: the HTML5 forms of the html and xhtml methods write the elements of
/// the XHTML, SVG and MathML namespaces unprefixed and drop the declarations of those namespaces from every
/// element; an attribute that needs one has it on its own element (xslt30-test output-0602a, -0603a).
#[test]
fn html5_drops_the_declarations_of_its_namespaces() {
    let s = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:svg='http://www.w3.org/2000/svg' xmlns:n='urn:n'><xsl:output method='html' version='5.0' indent='no'/>{MAIN}<html><body><p svg:a='1'>x</p><svg:svg width='1'/><n:z/></body></html></xsl:template></xsl:stylesheet>");
    let out = serialize_xsl(&s, None);
    assert!(out.contains("<html xmlns:n=\"urn:n\">"), "{out}");
    assert!(out.contains("<p xmlns:svg=\"http://www.w3.org/2000/svg\" svg:a=\"1\">x</p>"), "{out}");
    assert!(out.contains("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\"/>"), "{out}");
    assert_eq!(out.matches("xmlns:svg").count(), 1, "{out}");
}

/// Section 18.1.4: fn:stream-available is true for a resource that is well-formed XML as far as the end of its
/// first start tag, whatever follows.
#[test]
fn stream_available_reads_as_far_as_the_first_start_tag() {
    let (_, uri) = folder(&[("whole.xml", "<a><b/></a>"), ("unfinished.xml", "<?xml version='1.0'?><!--c--><a x='1'><b>"), ("two.xml", "<a/><b/>"), ("text.txt", "hello"), ("tag.xml", "<a x='1' x='2'>"), ("cut.xml", "<a x='1'")]);
    let asked = |name: &str| run_xsl(&sheet(&format!("{MAIN}<xsl:value-of select=\"stream-available('{uri}{name}')\"/></xsl:template>")), None);
    assert_eq!(asked("whole.xml"), "true");
    assert_eq!(asked("unfinished.xml"), "true");
    assert_eq!(asked("two.xml"), "true");
    assert_eq!(asked("text.txt"), "false");
    assert_eq!(asked("tag.xml"), "false");
    assert_eq!(asked("cut.xml"), "false");
    assert_eq!(asked("missing.xml"), "false");
    assert_eq!(run_xsl(&sheet(&format!("{MAIN}<xsl:value-of select='stream-available(())'/></xsl:template>")), None), "false");
}

/// XDM 3.1 section 6.1.2: a source read from a file has the file's URI as its document URI, and fn:doc gives that
/// very document for it - stripped as the stylesheet says or not (xslt30-test accessor-008, -031).
#[test]
fn a_source_file_is_the_document_of_its_uri() {
    let (dir, _) = folder(&[("source.xml", "<doc> <a/> </doc>")]);
    let source = crate::api::read_source_document(&dir.join("source.xml").to_string_lossy(), &crate::api::Host::default()).unwrap();
    for strip in ["", "<xsl:strip-space elements='*'/>"] {
        let s = sheet(&format!("{strip}<xsl:template match='/'><out named=\"{{ends-with(document-uri(/), '/source.xml')}}\" same=\"{{doc(document-uri(/)) is /}}\" nodes=\"{{count(doc(document-uri(/))/doc/node())}}\"/></xsl:template>"));
        let nodes = if strip.is_empty() { 3 } else { 1 };
        assert_eq!(run_xsl_configured(&s, None, |t| t.global_context_item = Some(Item::Node(NodeRef::root(&source)))), format!("<out named=\"true\" same=\"true\" nodes=\"{nodes}\"/>"), "{strip}");
    }
}

/// Section 5.1.1 with XML Base section 4.2: what a stylesheet module reads from an external entity has that entity's
/// URI as its base URI, and a module read from a file names its entities by URI (xslt30-test use-when-0136).
#[test]
fn a_stylesheet_file_names_its_entities_by_uri() {
    let (dir, _) = folder(&[
        ("main.xsl", &format!("<!DOCTYPE xsl:stylesheet [<!ENTITY child SYSTEM 'child.ent'>]><xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>&child;<xsl:template name='t'/></xsl:stylesheet>")),
        ("child.ent", &format!("<xsl:variable name='sbu' select='static-base-uri()' static='yes' xmlns:xsl='{XSL}'/>")),
    ]);
    let module = crate::api::read_stylesheet_document(&dir.join("main.xsl").to_string_lossy(), &crate::api::Host::default()).unwrap();
    let s = sheet("<xsl:template match='/'><out uri=\"{starts-with(base-uri(/*/*[1]), 'file:///')}\" entity=\"{ends-with(base-uri(/*/*[1]), '/child.ent')}\" module=\"{ends-with(base-uri(/*/*[2]), '/main.xsl')}\"/></xsl:template>");
    assert_eq!(run_xsl_configured(&s, None, |t| t.global_context_item = Some(Item::Node(NodeRef::root(&module)))), "<out uri=\"true\" entity=\"true\" module=\"true\"/>");
    let compiled = super::compile(&module, &super::CompileOptions { base_uri: module.base_uri().to_owned(), ..super::CompileOptions::default() }).map_err(|e| e.describe());
    assert!(compiled.is_ok(), "{:?}", compiled.err());
}
