//! The tests of xsl:result-document, the output states and fn:current-output-uri (XSLT 3.0 sections 2.3.6 and 25.1
//! to 25.3, and xsl:try's recovery of the secondary results, section 8.3) - M3d Task 3. The expectations are the
//! specification's rules.

use std::time::Instant;

use super::test_helpers::XSL;
use super::{CompileOptions, Initial, Results, Transformer, compile};
use crate::serialize::params::Method;
use crate::serialize::{SerializeOptions, serialize_node};
use crate::tree::{NodeKind, NodeRef, parse_document};
use crate::xdm::item::{Item, QNameValue};
use crate::xml::ParseOptions;
use crate::xpath::DynamicContext;
use crate::xpath::describe::describe_sequence;

const BASE: &str = "file:///out/main.xml";

/// A stylesheet with the declarations top and a template rule for the source's document node whose body is body.
fn sheet(top: &str, body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' exclude-result-prefixes='xs f'>{top}<xsl:template match='/'>{body}</xsl:template></xsl:stylesheet>")
}

/// Items as the other tests describe them: a document node serialized (no XML declaration), others by describe_sequence.
fn items(items: &[Item]) -> String {
    match items {
        [Item::Node(n)] if n.kind() == NodeKind::Document => serialize_node(n, &SerializeOptions { omit_xml_declaration: true }),
        items => describe_sequence(items),
    }
}

type Run = Result<(Transformer, Results, DynamicContext), String>;

/// xsl run on the source <doc/> with base as its base output URI, the transformer set up by configure and the
/// dynamic context by setup; or the error's code.
fn run_with(xsl: &str, base: &str, configure: impl FnOnce(&mut Transformer), setup: impl FnOnce(&mut DynamicContext)) -> Run {
    let doc = parse_document(xsl.as_bytes(), &ParseOptions::default()).map_err(|e| format!("XML: {}", e.describe()))?;
    let stylesheet = compile(&doc, &CompileOptions::default()).map_err(|e| e.code.clone())?;
    let mut t = Transformer::new(stylesheet);
    let source = parse_document(b"<doc/>", &ParseOptions::default()).expect("the source parses");
    t.global_context_item = Some(Item::Node(NodeRef::root(&source)));
    t.base_output_uri = base.to_owned();
    configure(&mut t);
    let mut dc = DynamicContext::default();
    setup(&mut dc);
    let results = t.run(&mut dc).map_err(|e| e.code.clone())?;
    Ok((t, results, dc))
}

/// The principal result, then each secondary result as [its URI] and its items, one to a line; or the error's code.
fn describe(run: Run) -> String {
    match run {
        Err(code) => code,
        Ok((_, results, _)) => {
            let mut out = items(&results.principal);
            for s in &results.secondary {
                out.push_str(&format!("\n[{}] {}", s.uri, items(&s.items)));
            }
            out
        }
    }
}

fn outputs(xsl: &str, base: &str) -> String {
    describe(run_with(xsl, base, |_| {}, |_| {}))
}

/// Each output serialized: the principal result by serialize, each secondary result by serialize_secondary.
pub(super) fn serialized(xsl: &str) -> String {
    match run_with(xsl, BASE, |_| {}, |_| {}) {
        Err(code) => code,
        Ok((t, results, mut dc)) => {
            let mut out = t.serialize(&results, &mut dc).unwrap_or_else(|e| e.code.clone());
            for s in &results.secondary {
                out.push_str(&format!("\n[{}] {}", s.uri, t.serialize_secondary(s, &mut dc).unwrap_or_else(|e| e.code.clone())));
            }
            out
        }
    }
}

const RD: &str = "<xsl:result-document href='t.xml'><t/></xsl:result-document>";
const FAIL: &str = "<xsl:sequence select=\"error(xs:QName('f:e'))\"/>";

#[test]
fn secondary_results_are_named_by_absolute_uris() {
    let xsl = sheet("", "<out><xsl:result-document href='a.xml'><x/></xsl:result-document><xsl:result-document href='sub/b.xml'><y/></xsl:result-document></out>");
    assert_eq!(outputs(&xsl, BASE), "<out/>\n[file:///out/a.xml] <x/>\n[file:///out/sub/b.xml] <y/>");
    // Without a base output URI a relative href names the secondary result as it is.
    assert_eq!(outputs(&sheet("", "<xsl:result-document href='a.xml'><x/></xsl:result-document>"), ""), "\n[a.xml] <x/>");
}

#[test]
fn final_result_trees_have_their_uris_as_base_uris() {
    let (_, results, _) = run_with(&sheet("", "<p/><xsl:result-document href='a.xml'><x/></xsl:result-document>"), BASE, |_| {}, |_| {}).expect("it runs");
    let [Item::Node(root)] = results.secondary[0].items.as_slice() else { panic!("one document node") };
    assert_eq!((root.kind(), root.doc.base_uri()), (NodeKind::Document, "file:///out/a.xml"));
    let [Item::Node(principal)] = results.principal.as_slice() else { panic!("one document node") };
    assert_eq!(principal.doc.base_uri(), BASE);
    assert!(results.principal_format.is_none());
}

#[test]
fn a_result_document_for_the_base_output_uri_is_the_principal_result() {
    let (_, results, _) = run_with(&sheet("", "<xsl:result-document method='text'><x>hi</x></xsl:result-document>"), BASE, |_| {}, |_| {}).expect("it runs");
    assert!(results.secondary.is_empty());
    assert_eq!(items(&results.principal), "<x>hi</x>");
    assert!(matches!(results.principal_format.as_ref().map(|f| f.params.method), Some(Method::Text)));
    assert_eq!(outputs(&sheet("", "<xsl:result-document href='main.xml'><a/></xsl:result-document>"), BASE), "<a/>");
    assert_eq!(serialized(&sheet("<xsl:output omit-xml-declaration='yes'/>", "<xsl:result-document method='text'><x>1</x></xsl:result-document>")), "1");
}

#[test]
fn a_uri_is_written_once() {
    // XTDE1490: two final result trees with one URI - the principal result's too, once the principal result is not
    // empty (an initial final result tree created implicitly).
    for body in [
        "<xsl:result-document><a/></xsl:result-document><xsl:result-document><b/></xsl:result-document>",
        "<xsl:result-document href='main.xml'><a/></xsl:result-document><xsl:result-document><b/></xsl:result-document>",
        "<a/><xsl:result-document><b/></xsl:result-document>",
        "<xsl:result-document><b/></xsl:result-document><a/>",
        "<a/><xsl:result-document href='main.xml'><b/></xsl:result-document>",
        "<xsl:result-document href='a.xml'/><xsl:result-document href='./a.xml'/>",
    ] {
        assert_eq!(outputs(&sheet("", body), BASE), "XTDE1490", "{body}");
    }
}

#[test]
fn result_documents_in_temporary_output_state_are_errors() {
    // Section 25.2: xsl:variable, xsl:param, xsl:with-param, xsl:function, xsl:key, xsl:sort and xsl:merge-key evaluate
    // their content in temporary output state, and what it calls too (XTDE1480).
    let top = format!(
        "<xsl:template name='p'><xsl:param name='x'>{RD}</xsl:param><xsl:sequence select='$x'/></xsl:template>\
         <xsl:template name='w'><xsl:param name='x'/><xsl:sequence select='$x'/></xsl:template>\
         <xsl:template name='rd'>{RD}</xsl:template>\
         <xsl:function name='f:f'>{RD}</xsl:function>\
         <xsl:key name='k' match='doc'>{RD}<xsl:sequence select=\"'x'\"/></xsl:key>"
    );
    for body in [
        format!("<xsl:variable name='v'>{RD}</xsl:variable><xsl:sequence select='$v'/>"),
        "<xsl:call-template name='p'/>".to_owned(),
        format!("<xsl:call-template name='w'><xsl:with-param name='x'>{RD}</xsl:with-param></xsl:call-template>"),
        format!("<xsl:for-each select='1 to 2'><xsl:sort>{RD}<xsl:sequence select='.'/></xsl:sort><xsl:sequence select='.'/></xsl:for-each>"),
        "<xsl:sequence select='f:f()'/>".to_owned(),
        "<xsl:sequence select=\"key('k', 'x')\"/>".to_owned(),
        format!("<xsl:merge><xsl:merge-source select='1 to 2'><xsl:merge-key>{RD}<xsl:sequence select='.'/></xsl:merge-key></xsl:merge-source><xsl:merge-action><xsl:sequence select='current-merge-key()'/></xsl:merge-action></xsl:merge>"),
        "<xsl:variable name='v'><xsl:call-template name='rd'/></xsl:variable><xsl:sequence select='$v'/>".to_owned(),
        format!("<xsl:result-document href='a.xml'><xsl:variable name='v'>{RD}</xsl:variable><xsl:sequence select='$v'/></xsl:result-document>"),
    ] {
        assert_eq!(outputs(&sheet(&top, &body), BASE), "XTDE1480", "{body}");
    }
    // xsl:message is not among them.
    assert_eq!(outputs(&sheet("", &format!("<xsl:message>{RD}</xsl:message>")), BASE), "\n[file:///out/t.xml] <t/>");
}

#[test]
fn a_transformation_started_by_a_function_is_in_temporary_output_state() {
    let top = format!("<xsl:function name='f:start' visibility='public'><xsl:sequence select=\"(current-output-uri(), '-')[1]\"/></xsl:function><xsl:function name='f:rd' visibility='public'>{RD}</xsl:function>");
    let xsl = sheet(&top, "");
    let start = |local: &'static str| {
        move |t: &mut Transformer| t.initial = Initial::Function { name: QNameValue { prefix: "f".to_owned(), uri: "urn:f".to_owned(), local: local.to_owned() }, args: Vec::new() }
    };
    assert_eq!(describe(run_with(&xsl, BASE, start("start"), |_| {})), "-");
    assert_eq!(describe(run_with(&xsl, BASE, start("rd"), |_| {})), "XTDE1480");
}

#[test]
fn the_current_output_uri() {
    // Section 25.3.1: the base output URI, then the result document's URI; absent in stylesheet functions, dynamic
    // function calls, global variables and patterns (and what they call), but not in local variables.
    let top = "<xsl:variable name='g' select='current-output-uri()'/>\
               <xsl:function name='f:u'><xsl:sequence select='current-output-uri()'/></xsl:function>\
               <xsl:function name='f:a'><xsl:param name='n'/><xsl:apply-templates select='$n' mode='r'/></xsl:function>\
               <xsl:template match='doc' mode='r'><xsl:sequence select=\"(current-output-uri(), '-')[1]\"/></xsl:template>\
               <xsl:template match='doc[empty(current-output-uri())]' mode='p'>empty</xsl:template>\
               <xsl:template match='doc' mode='p' priority='-1'>set</xsl:template>";
    let body = "<r><top><xsl:value-of select=\"(current-output-uri(), '-')[1]\"/></top>\
                <xsl:variable name='l'><xsl:value-of select=\"(current-output-uri(), '-')[1]\"/></xsl:variable><local><xsl:value-of select='$l'/></local>\
                <global><xsl:value-of select=\"($g, '-')[1]\"/></global>\
                <function><xsl:value-of select=\"(f:u(), '-')[1]\"/></function>\
                <dynamic><xsl:value-of select=\"(current-output-uri#0(), '-')[1]\"/></dynamic>\
                <inline><xsl:value-of select=\"((function() { current-output-uri() })(), '-')[1]\"/></inline>\
                <pattern><xsl:apply-templates select='doc' mode='p'/></pattern>\
                <rule><xsl:value-of select=\"f:a(doc)\"/></rule>\
                <xsl:result-document href='a.xml'><a><xsl:variable name='m'><xsl:value-of select='current-output-uri()'/></xsl:variable><xsl:value-of select='current-output-uri(), $m'/></a></xsl:result-document></r>";
    assert_eq!(
        outputs(&sheet(top, body), BASE),
        "<r><top>file:///out/main.xml</top><local>file:///out/main.xml</local><global>-</global><function>-</function><dynamic>-</dynamic><inline>-</inline><pattern>empty</pattern><rule>-</rule></r>\n[file:///out/a.xml] <a>file:///out/a.xml file:///out/a.xml</a>"
    );
    // Without a base output URI it is absent.
    assert_eq!(outputs(&sheet("", "<xsl:value-of select='empty(current-output-uri())'/>"), ""), "true");
}

#[test]
fn format_names_an_output_definition() {
    let top = "<xsl:output omit-xml-declaration='yes'/><xsl:output name='t' method='text'/>";
    assert_eq!(serialized(&sheet(top, "<xsl:result-document href='a.txt' format='t'><x>1</x><y>2</y></xsl:result-document>")), "\n[file:///out/a.txt] 12");
    // XTDE1460 when it is evaluated, not before.
    let unknown = "<xsl:variable name='f' select=\"'nope'\"/><xsl:result-document href='a.txt' format='{$f}'/>";
    assert_eq!(serialized(&sheet(top, unknown)), "XTDE1460");
    assert_eq!(serialized(&sheet(top, "<xsl:if test='false()'><xsl:result-document href='a.txt' format='nope'/></xsl:if>")), "");
}

#[test]
fn attributes_override_the_output_definition() {
    let top = "<xsl:output omit-xml-declaration='yes'/><xsl:output name='x' omit-xml-declaration='yes' cdata-section-elements='a' doctype-system='s.dtd'/><xsl:output name='s' method='text' item-separator='|'/>";
    assert_eq!(serialized(&sheet(top, "<xsl:result-document href='a.txt' format='x' method=\"{'text'}\"><x>1</x><y>2</y></xsl:result-document>")), "\n[file:///out/a.txt] 12");
    assert_eq!(serialized(&sheet(top, "<xsl:result-document href='a.xml' indent=\"{'maybe'}\"/>")), "XTDE0030");
    // A value written without curly brackets is checked when the stylesheet is compiled (section 2.12), though the
    // instruction is never evaluated: XTSE0020, XTSE1570 for method.
    for literal in ["standalone='TRUE'", "indent='maybe'", "build-tree='perhaps'", "html-version='five'", "cdata-section-elements='1a'"] {
        assert_eq!(serialized(&sheet(top, &format!("<xsl:if test='false()'><xsl:result-document href='a.xml' {literal}/></xsl:if>"))), "XTSE0020", "{literal}");
    }
    assert_eq!(serialized(&sheet(top, "<xsl:if test='false()'><xsl:result-document href='a.xml' method='nonsense'/></xsl:if>")), "XTSE1570");
    // cdata-section-elements: the names of both; doctype-system="": absent.
    let merged = "<xsl:result-document href='a.xml' format='x' cdata-section-elements='b' doctype-system=''><r><a>1</a><b>2</b></r></xsl:result-document>";
    assert_eq!(serialized(&sheet(top, merged)), "\n[file:///out/a.xml] <r><a><![CDATA[1]]></a><b><![CDATA[2]]></b></r>");
    assert_eq!(serialized(&sheet(top, "<xsl:result-document href='a.txt' format='s'><xsl:sequence select='1, 2'/></xsl:result-document>")), "\n[file:///out/a.txt] 1|2");
    assert_eq!(serialized(&sheet(top, "<xsl:result-document href='a.txt' format='s' item-separator='#absent'><xsl:sequence select='1, 2'/></xsl:result-document>")), "\n[file:///out/a.txt] 1 2");
}

#[test]
fn build_tree_no_keeps_the_raw_result() {
    let (_, results, _) = run_with(&sheet("", "<xsl:result-document href='a.xml' build-tree='no'><xsl:sequence select='1'/><x/></xsl:result-document>"), BASE, |_| {}, |_| {}).expect("it runs");
    let raw = &results.secondary[0].items;
    assert_eq!(raw.len(), 2);
    assert!(matches!(&raw[0], Item::Atomic(_)));
    assert!(matches!(&raw[1], Item::Node(n) if n.kind() == NodeKind::Element));
}

#[test]
fn try_discards_the_secondary_results_of_what_failed() {
    let body = format!("<xsl:try><xsl:result-document href='a.xml'><x/></xsl:result-document>{FAIL}<xsl:catch><xsl:result-document href='a.xml'><caught/></xsl:result-document></xsl:catch></xsl:try>");
    assert_eq!(outputs(&sheet("", &body), BASE), "\n[file:///out/a.xml] <caught/>");
    let nested = format!("<xsl:try><xsl:result-document href='o.xml'><o/></xsl:result-document><xsl:try><xsl:result-document href='i.xml'><i/></xsl:result-document>{FAIL}<xsl:catch/></xsl:try><xsl:catch/></xsl:try>");
    assert_eq!(outputs(&sheet("", &nested), BASE), "\n[file:///out/o.xml] <o/>");
    let no = body.replace("<xsl:try>", "<xsl:try rollback-output='no'>");
    assert_eq!(outputs(&sheet("", &no), BASE), "\n[file:///out/a.xml] <caught/>");
}

#[test]
fn a_failed_transformation_gives_no_secondary_results() {
    assert_eq!(outputs(&sheet("", &format!("<xsl:result-document href='a.xml'><x/></xsl:result-document>{FAIL}")), BASE), "e");
}

#[test]
fn a_resource_is_not_both_read_and_written() {
    // XTDE1500, for the same absolute URI.
    let prepared = |dc: &mut DynamicContext| {
        let mut resources = crate::xpath::resources::Resources::none();
        let options = ParseOptions { base_uri: "file:///out/x.xml".to_owned(), ..ParseOptions::default() };
        resources.documents.insert("file:///out/x.xml".to_owned(), parse_document(b"<x/>", &options).expect("it parses"));
        dc.resources = std::sync::Arc::new(resources);
    };
    let read_then_write = sheet("", "<xsl:sequence select=\"count(doc('file:///out/x.xml'))\"/><xsl:result-document href='x.xml'/>");
    assert_eq!(describe(run_with(&read_then_write, BASE, |_| {}, prepared)), "XTDE1500");
    let write_then_read = sheet("", "<xsl:result-document href='x.xml'/><xsl:sequence select=\"count(doc('file:///out/x.xml'))\"/>");
    assert_eq!(describe(run_with(&write_then_read, BASE, |_| {}, prepared)), "XTDE1500");
    assert_eq!(describe(run_with(&sheet("", "<xsl:sequence select=\"count(doc('file:///out/x.xml'))\"/><xsl:result-document href='y.xml'/>"), BASE, |_| {}, prepared)), "1\n[file:///out/y.xml] ");
}

#[test]
fn validation_needs_a_schema_aware_processor() {
    assert_eq!(outputs(&sheet("", "<xsl:result-document href='a.xml' validation='strict'/>"), BASE), "XTSE1660");
    assert_eq!(outputs(&sheet("", "<xsl:result-document href='a.xml' type='xs:untyped'/>"), BASE), "XTSE1660");
    assert_eq!(outputs(&sheet("", "<xsl:result-document href='a.xml' validation='strip'><x/></xsl:result-document>"), BASE), "\n[file:///out/a.xml] <x/>");
}

#[test]
fn many_secondary_results_are_checked_in_linear_time() {
    let xsl = sheet("", "<xsl:for-each select='1 to 10000'><xsl:result-document href='r{.}.xml'><x/></xsl:result-document></xsl:for-each>");
    let start = Instant::now();
    let (_, results, _) = run_with(&xsl, BASE, |_| {}, |_| {}).expect("it runs");
    assert_eq!(results.secondary.len(), 10000);
    assert!(start.elapsed().as_secs_f64() < 2.0, "{:?}", start.elapsed());
}

#[test]
fn exsl_document_writes_a_secondary_result() {
    // EXSLT common's exsl:document, which XSLT 1.0 stylesheets write their other outputs with: an extension
    // instruction where its namespace is an extension namespace, doing what xsl:result-document does.
    let xsl = |version: &str, prefixes: &str, body: &str| {
        format!("<xsl:stylesheet version='{version}' xmlns:xsl='{XSL}' xmlns:exsl='http://exslt.org/common' {prefixes}><xsl:template match='/'>{body}</xsl:template></xsl:stylesheet>")
    };
    let write = "<out><xsl:if test=\"element-available('exsl:document')\"><exsl:document href='{1 + 1}.txt' method='text' encoding='UTF-8' indent='no'>t<xsl:fallback>f</xsl:fallback></exsl:document></xsl:if></out>";
    for version in ["1.0", "3.0"] {
        assert_eq!(serialized(&xsl(version, "extension-element-prefixes='exsl'", write)), "<?xml version=\"1.0\" encoding=\"UTF-8\"?><out/>\n[file:///out/2.txt] t", "{version}");
    }
    // Where the namespace is not an extension namespace it is a literal result element.
    assert_eq!(outputs(&xsl("3.0", "", "<exsl:document href='a.txt'/>"), BASE), "<exsl:document xmlns:exsl=\"http://exslt.org/common\" href=\"a.txt\"/>");
    // Other elements of the namespace are no instructions.
    assert_eq!(outputs(&xsl("3.0", "extension-element-prefixes='exsl'", "<xsl:value-of select=\"element-available('exsl:other')\"/><exsl:other><xsl:fallback>f</xsl:fallback></exsl:other>"), BASE), "falsef");
}
