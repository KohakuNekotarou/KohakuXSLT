//! fn:transform in a stylesheet (F&O 3.1 section 16.3.2): the options, how the results are delivered, and the limits
//! that go on counting inside the transformation it runs.

use std::sync::{Arc, Mutex};

use super::test_helpers::{MAIN_URI, XSL, run_full_in, run_xsl};
use super::{CompileOptions, PackageSource, TransformFn, Transformer};
use crate::tree::parse_document;
use crate::xdm::item::{Atomic, Item, QNameValue};
use crate::xml::ParseOptions;
use crate::xpath::resources::Resources;
use crate::xpath::{DynamicContext, Limits};

/// A stylesheet at MAIN_URI whose initial template gives the value of expression; $a, $b ... are its parameters.
fn calling(expression: &str) -> String {
    let escaped = expression.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:map='http://www.w3.org/2005/xpath-functions/map'>\
         <xsl:param name='a'/><xsl:param name='b'/><xsl:param name='c'/>\
         <xsl:template name='xsl:initial-template'><xsl:sequence select=\"{escaped}\"/></xsl:template></xsl:stylesheet>"
    )
}

/// The value of expression (as run_xsl gives a result), its parameters the texts, with the transformer and the
/// dynamic context set up first.
fn evaluate_in(expression: &str, texts: &[(&str, &str)], configure: impl FnOnce(&mut Transformer), setup: impl FnOnce(&mut DynamicContext)) -> String {
    let options = CompileOptions { base_uri: MAIN_URI.to_owned(), ..CompileOptions::default() };
    let given = |t: &mut Transformer| {
        for (name, text) in texts {
            t.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: (*name).to_owned() }, vec![Item::Atomic(Atomic::string(*text))]));
        }
        configure(t);
    };
    run_full_in(&calling(expression), None, &options, given, |_| {}, false, setup)
}

fn evaluate(expression: &str, texts: &[(&str, &str)]) -> String {
    evaluate_in(expression, texts, |_| {}, |_| {})
}

fn stylesheet(body: &str) -> String {
    format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:f='urn:f' exclude-result-prefixes='#all'>{body}</xsl:stylesheet>")
}

/// A stylesheet whose template rule for the document node gives out with the n of doc and one more.
fn plus_one() -> String {
    stylesheet("<xsl:template match='/'><out><xsl:value-of select='doc/@n + 1'/></out></xsl:template>")
}

const SOURCE: &str = "parse-xml('<doc n=\"1\"><a/></doc>')";

#[test]
fn transform_is_available_in_a_stylesheet() {
    let xsl = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template'><xsl:value-of select=\"function-available('transform'), function-available('transform', 1), function-available('transform', 2)\"/></xsl:template></xsl:stylesheet>");
    assert_eq!(run_xsl(&xsl, None), "true true false");
}

#[test]
fn a_stylesheet_text_transforms_a_source_node() {
    let xsl = plus_one();
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}}})?output"), &[("a", &xsl)]), "<out>2</out>");
    assert_eq!(evaluate(&format!("map:keys(transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}}}))"), &[("a", &xsl)]), "output");
    // A stylesheet node: a document node, its outermost element, and an element inside another document.
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-node': parse-xml($a), 'source-node': {SOURCE}}})?output"), &[("a", &xsl)]), "<out>2</out>");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-node': parse-xml($a)/*, 'source-node': {SOURCE}}})?output"), &[("a", &xsl)]), "<out>2</out>");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-node': parse-xml(concat('<w>', $a, '</w>'))/w/*, 'source-node': {SOURCE}}})?output"), &[("a", &xsl)]), "<out>2</out>");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-node': parse-xml($a)/*/@version, 'source-node': {SOURCE}}})?output"), &[("a", &xsl)]), "FOXT0002");
    // An element that is not the first of its document is the stylesheet all the same.
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-node': parse-xml-fragment(concat('<noise/>', $a))/*[2], 'source-node': {SOURCE}}})?output"), &[("a", &xsl)]), "<out>2</out>");
}

#[test]
fn the_results_are_delivered_as_asked() {
    let xsl = plus_one();
    let with = |more: &str, then: &str| evaluate(&format!("let $r := transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}{more}}})?output return ({then})"), &[("a", &xsl)]);
    assert_eq!(with("", "$r instance of document-node()"), "true");
    assert_eq!(with(", 'delivery-format': 'document'", "$r instance of document-node()"), "true");
    assert_eq!(with(", 'delivery-format': 'serialized'", "$r instance of xs:string, starts-with($r, '<?xml'), ends-with($r, '<out>2</out>')"), "true true true");
    assert_eq!(with(", 'delivery-format': 'serialized', 'serialization-params': map{'omit-xml-declaration': true()}", "$r = '<out>2</out>'"), "true");
    assert_eq!(with(", 'delivery-format': 'raw'", "$r instance of element(out)"), "true");
    assert_eq!(with(", 'delivery-format': 'saved'", "1"), "FOXT0002");
    assert_eq!(with(", 'delivery-format': 1", "1"), "XPTY0004");
    // build-tree="no": the raw result unless a document is asked for.
    let raw = stylesheet("<xsl:output build-tree='no'/><xsl:template name='xsl:initial-template'><xsl:sequence select='1 to 3'/></xsl:template>");
    assert_eq!(evaluate("count(transform(map{'stylesheet-text': $a})?output)", &[("a", &raw)]), "3");
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a, 'delivery-format': 'document'})?output instance of document-node()", &[("a", &raw)]), "true");
    // An xsl:output of the stylesheet is what serialization-params is laid over.
    let text = stylesheet("<xsl:output method='text'/><xsl:template name='xsl:initial-template'><a>x&lt;y</a></xsl:template>");
    assert_eq!(evaluate("string-length(transform(map{'stylesheet-text': $a, 'delivery-format': 'serialized'})?output)", &[("a", &text)]), "3");
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a, 'delivery-format': 'serialized', 'serialization-params': map{'method': 'xml', 'omit-xml-declaration': true()}})?output = '<a>x&lt;y</a>'", &[("a", &text)]), "true");
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a, 'delivery-format': 'serialized', 'serialization-params': 1})?output", &[("a", &text)]), "XPTY0004");
}

#[test]
fn a_node_keeps_its_identity_through_the_transformation() {
    let same = stylesheet("<xsl:template match='/'><xsl:sequence select='doc/a'/></xsl:template>");
    assert_eq!(evaluate(&format!("let $s := {SOURCE} return transform(map{{'stylesheet-text': $a, 'source-node': $s, 'delivery-format': 'raw'}})?output is $s/doc/a"), &[("a", &same)]), "true");
}

#[test]
fn the_transformation_is_entered_as_the_options_say() {
    let xsl = stylesheet(
        "<xsl:template name='main'><named/></xsl:template>\
         <xsl:template name='xsl:initial-template'><default/></xsl:template>\
         <xsl:template match='/'><root/></xsl:template>\
         <xsl:template match='/' mode='m'><moded/></xsl:template>\
         <xsl:template match='a'><an-a/></xsl:template>\
         <xsl:function name='f:add' visibility='public'><xsl:param name='x'/><xsl:param name='y'/><xsl:sequence select='$x + $y'/></xsl:function>",
    );
    let with = |options: &str| evaluate(&format!("let $s := {SOURCE} return transform(map{{'stylesheet-text': $a{options}}})?output"), &[("a", &xsl)]);
    assert_eq!(with(""), "<default/>");
    assert_eq!(with(", 'initial-template': QName('', 'main')"), "<named/>");
    assert_eq!(with(", 'initial-template': QName('', 'main'), 'source-node': $s"), "<named/>");
    assert_eq!(with(", 'source-node': $s"), "<root/>");
    assert_eq!(with(", 'source-node': $s, 'initial-mode': QName('', 'm')"), "<moded/>");
    assert_eq!(with(", 'initial-match-selection': $s/doc/a"), "<an-a/>");
    assert_eq!(with(", 'initial-function': QName('urn:f', 'add'), 'function-params': [2, 3]"), "5");
    assert_eq!(with(", 'initial-function': QName('urn:f', 'add')"), "FOXT0002");
    assert_eq!(with(", 'initial-function': QName('urn:f', 'add'), 'function-params': [2]"), "XTDE0041");
    assert_eq!(with(", 'source-node': $s, 'initial-match-selection': $s"), "FOXT0002");
    assert_eq!(with(", 'initial-template': QName('', 'main'), 'initial-mode': QName('', 'm')"), "FOXT0002");
    assert_eq!(with(", 'initial-template': QName('', 'none')"), "XTDE0040");
    assert_eq!(with(", 'initial-template': 'main'"), "XPTY0004");
    // Without xsl:initial-template and without a source there is nothing to enter by.
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a})?output", &[("a", &plus_one())]), "XTDE0040");
}

#[test]
fn the_global_context_item_is_the_root_of_the_source_node_unless_given() {
    let xsl = stylesheet("<xsl:variable name='g' select='.'/><xsl:template match='/ | a'><out root='{$g instance of document-node()}' here='{. instance of document-node()}'/></xsl:template>");
    let with = |options: &str| evaluate(&format!("let $s := {SOURCE} return transform(map{{'stylesheet-text': $a{options}}})?output"), &[("a", &xsl)]);
    assert_eq!(with(", 'source-node': $s"), "<out root=\"true\" here=\"true\"/>");
    assert_eq!(with(", 'source-node': $s/doc/a"), "<out root=\"true\" here=\"false\"/>");
    assert_eq!(with(", 'source-node': $s, 'global-context-item': $s/doc/a"), "<out root=\"false\" here=\"true\"/>");
}

#[test]
fn parameters_are_given_by_name() {
    let xsl = stylesheet(
        "<xsl:param name='p' select='0'/><xsl:param name='s' static='yes' select='0'/>\
         <xsl:template name='main'><xsl:param name='t' select='0'/><out p='{$p}' s='{$s}' t='{$t}'><xsl:call-template name='deep'/></out></xsl:template>\
         <xsl:template name='deep'><xsl:param name='u' tunnel='yes' select='0'/><xsl:value-of select='$u'/></xsl:template>",
    );
    let with = |options: &str| evaluate(&format!("transform(map{{'stylesheet-text': $a, 'initial-template': QName('', 'main'){options}}})?output"), &[("a", &xsl)]);
    assert_eq!(with(""), "<out p=\"0\" s=\"0\" t=\"0\">0</out>");
    assert_eq!(with(", 'stylesheet-params': map{QName('', 'p'): 1}, 'static-params': map{QName('', 's'): 2}, 'template-params': map{QName('', 't'): 3}, 'tunnel-params': map{QName('', 'u'): 4}"), "<out p=\"1\" s=\"2\" t=\"3\">4</out>");
    assert_eq!(with(", 'stylesheet-params': map{'p': 1}"), "FOXT0002");
    assert_eq!(with(", 'template-params': map{'t': 1}"), "FOXT0002");
    assert_eq!(with(", 'stylesheet-params': 'p'"), "XPTY0004");
}

#[test]
fn a_secondary_result_is_an_entry_under_its_absolute_uri() {
    let xsl = stylesheet("<xsl:template name='xsl:initial-template'><xsl:result-document href='b.xml'><b/></xsl:result-document><a/></xsl:template>");
    let with = |options: &str, then: &str| evaluate(&format!("let $r := transform(map{{'stylesheet-text': $a{options}}}) return ({then})"), &[("a", &xsl)]);
    assert_eq!(with(", 'base-output-uri': 'http://example.com/out/a.xml'", "string-join(sort(map:keys($r)), ' ')"), "http://example.com/out/a.xml http://example.com/out/b.xml");
    assert_eq!(with(", 'base-output-uri': 'http://example.com/out/a.xml'", "$r?*"), "<a/><b/>");
    // A relative base output URI is resolved against the static base URI of the call.
    assert_eq!(with(", 'base-output-uri': 'out/a.xml'", "string-join(sort(map:keys($r)), ' ')"), "http://example.com/m/out/a.xml http://example.com/m/out/b.xml");
    assert_eq!(with(", 'base-output-uri': 'http://example.com/out/a.xml', 'delivery-format': 'serialized', 'serialization-params': map{'omit-xml-declaration': true()}", "$r('http://example.com/out/a.xml'), ends-with($r('http://example.com/out/b.xml'), '?><b/>')"), "&lt;a/&gt; true");
    assert_eq!(with(", 'base-output-uri': 'http://example.com/out/a.xml', 'delivery-format': 'raw'", "$r?* ! (. instance of element())"), "true true");
    // An empty principal result is no entry beside secondary results, unless xsl:result-document made it.
    let only = stylesheet("<xsl:template name='xsl:initial-template'><xsl:result-document href='b.xml'><b/></xsl:result-document></xsl:template>");
    assert_eq!(evaluate("map:keys(transform(map{'stylesheet-text': $a, 'base-output-uri': 'http://example.com/out/a.xml'}))", &[("a", &only)]), "http://example.com/out/b.xml");
    let both = stylesheet("<xsl:template name='xsl:initial-template'><xsl:result-document href='b.xml'><b/></xsl:result-document><xsl:result-document/></xsl:template>");
    assert_eq!(evaluate("count(map:keys(transform(map{'stylesheet-text': $a, 'base-output-uri': 'http://example.com/out/a.xml'})))", &[("a", &both)]), "2");
    let none = stylesheet("<xsl:template name='xsl:initial-template'/>");
    assert_eq!(evaluate("map:keys(transform(map{'stylesheet-text': $a}))", &[("a", &none)]), "output");
    // Without a base output URI the href is resolved against the stylesheet's base URI; without that too the result
    // document has no absolute URI to be known by.
    assert_eq!(with(", 'stylesheet-base-uri': 'http://example.org/s/x.xsl'", "string-join(sort(map:keys($r)), ' ')"), "http://example.org/s/b.xml output");
    assert_eq!(with("", "1"), "FOXT0002");
}

#[test]
fn post_process_is_called_with_each_key_and_value() {
    let xsl = stylesheet("<xsl:template name='xsl:initial-template'><xsl:result-document href='b.xml'><b/></xsl:result-document><a/></xsl:template>");
    let with = |options: &str, then: &str| evaluate(&format!("let $r := transform(map{{'stylesheet-text': $a, 'post-process': function($key, $value) {{ concat($key, ':', name($value/*)) }}{options}}}) return ({then})"), &[("a", &xsl)]);
    assert_eq!(with(", 'base-output-uri': 'http://example.com/a'", "string-join(sort($r?*), ' ')"), "http://example.com/a:a http://example.com/b.xml:b");
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a, 'source-node': parse-xml('<doc n=\"1\"/>'), 'post-process': function($key, $value) { $key }})?output", &[("a", &plus_one())]), "output");
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a, 'source-node': parse-xml('<doc n=\"1\"/>'), 'post-process': function($value) { $value }})?output", &[("a", &plus_one())]), "XPTY0004");
}

#[test]
fn a_stylesheet_is_supplied_by_one_option() {
    let xsl = plus_one();
    assert_eq!(evaluate("transform(map{})", &[]), "FOXT0002");
    assert_eq!(evaluate(&format!("transform(map{{'source-node': {SOURCE}}})"), &[]), "FOXT0002");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-text': $a, 'stylesheet-node': parse-xml($a), 'source-node': {SOURCE}}})"), &[("a", &xsl)]), "FOXT0002");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-text': $a, 'package-text': $a, 'source-node': {SOURCE}}})"), &[("a", &xsl)]), "FOXT0002");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-text': 1, 'source-node': {SOURCE}}})"), &[]), "XPTY0004");
}

#[test]
fn a_later_version_or_another_processor_is_foxt0001() {
    let xsl = plus_one();
    let with = |options: &str| evaluate(&format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}{options}}})?output"), &[("a", &xsl)]);
    assert_eq!(with(", 'xslt-version': 4.0"), "FOXT0001");
    assert_eq!(with(", 'xslt-version': 1.0"), "<out>2</out>");
    assert_eq!(with(", 'xslt-version': 3.0"), "<out>2</out>");
    assert_eq!(with(", 'xslt-version': '3.0'"), "XPTY0004");
    let xsl_ = "QName('http://www.w3.org/1999/XSL/Transform', ";
    assert_eq!(with(&format!(", 'requested-properties': map{{{xsl_}'is-schema-aware'): true()}}")), "FOXT0001");
    assert_eq!(with(&format!(", 'requested-properties': map{{{xsl_}'is-schema-aware'): false(), {xsl_}'xpath-version'): '3.1', {xsl_}'vendor'): 'Kohaku', {xsl_}'version'): '9'}}")), "<out>2</out>");
    assert_eq!(with(&format!(", 'requested-properties': map{{{xsl_}'supports-streaming'): 'yes'}}")), "<out>2</out>");
    assert_eq!(with(&format!(", 'requested-properties': map{{{xsl_}'product-name'): 'Another'}}")), "FOXT0001");
    assert_eq!(with(", 'requested-properties': map{'vendor': 'Kohaku'}"), "FOXT0002");
    // The version the stylesheet declares is the one requested when xslt-version is not there.
    let later = xsl.replace("version='3.0'", "version='4.0'");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}}})?output"), &[("a", &later)]), "FOXT0001");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}, 'xslt-version': 3.0}})?output"), &[("a", &later)]), "<out>2</out>");
}

#[test]
fn an_error_of_the_transformation_keeps_its_code() {
    let with = |xsl: &str| evaluate(&format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}}})?output"), &[("a", xsl)]);
    assert_eq!(with(&stylesheet("<xsl:template match='/'><xsl:sequence select='1 div 0'/></xsl:template>")), "FOAR0001");
    assert_eq!(with(&stylesheet("<xsl:template match='/'><xsl:message terminate='yes'>stop</xsl:message></xsl:template>")), "XTMM9000");
    assert_eq!(with(&stylesheet("<xsl:nothing/>")), "XTSE0010");
    assert_eq!(with(&stylesheet("<xsl:include href='other.xsl'/>")), "XTSE0165");
    assert_eq!(with("<xsl:stylesheet"), "FOXT0003");
    // The caller can catch it.
    let dividing = stylesheet("<xsl:template match='/'><xsl:sequence select='1 div 0'/></xsl:template>");
    let catching = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:err='http://www.w3.org/2005/xqt-errors'><xsl:param name='a'/>\
         <xsl:template name='xsl:initial-template'><xsl:try><xsl:sequence select=\"transform(map{{'stylesheet-text': $a, 'source-node': parse-xml('&lt;d/>')}})?output\"/><xsl:catch errors='err:FOAR0001'>caught</xsl:catch></xsl:try></xsl:template></xsl:stylesheet>"
    );
    let given = |t: &mut Transformer| t.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: "a".to_owned() }, vec![Item::Atomic(Atomic::string(dividing.as_str()))]));
    assert_eq!(run_full_in(&catching, None, &CompileOptions::default(), given, |_| {}, false, |_| {}), "caught");
}

#[test]
fn a_stylesheet_location_is_read_as_a_module_is() {
    let xsl = plus_one();
    let prepared = |dc: &mut DynamicContext| {
        let mut resources = Resources::none();
        for (uri, text) in [("http://example.com/m/inner.xsl", xsl.clone()), ("http://example.com/m/holder.xml", format!("<holder><x xml:id='s'/>{}</holder>", xsl.replace("<xsl:stylesheet ", "<xsl:stylesheet xml:id='here' ")))] {
            let doc = parse_document(text.as_bytes(), &ParseOptions { base_uri: uri.to_owned(), ..ParseOptions::default() }).expect("the module parses");
            resources.documents.insert(uri.to_owned(), doc);
        }
        dc.resources = Arc::new(resources);
    };
    let with = |location: &str| evaluate_in(&format!("transform(map{{'stylesheet-location': '{location}', 'source-node': {SOURCE}}})?output"), &[], |_| {}, prepared);
    assert_eq!(with("inner.xsl"), "<out>2</out>");
    assert_eq!(with("http://example.com/m/inner.xsl"), "<out>2</out>");
    assert_eq!(with("holder.xml#here"), "<out>2</out>");
    // The stylesheet's base URI is the location, or stylesheet-base-uri when that is supplied.
    let based = |more: &str| {
        let prepared = |dc: &mut DynamicContext| {
            let mut resources = Resources::none();
            let text = stylesheet("<xsl:template name='xsl:initial-template'><xsl:value-of select='static-base-uri()'/></xsl:template>");
            let doc = parse_document(text.as_bytes(), &ParseOptions { base_uri: "file:///elsewhere/base.xsl".to_owned(), ..ParseOptions::default() }).expect("the module parses");
            resources.documents.insert("http://example.com/m/base.xsl".to_owned(), doc);
            dc.resources = Arc::new(resources);
        };
        evaluate_in(&format!("transform(map{{{more}}})?output"), &[], |_| {}, prepared)
    };
    assert_eq!(based("'stylesheet-location': 'base.xsl'"), "http://example.com/m/base.xsl");
    assert_eq!(based("'stylesheet-location': 'base.xsl', 'stylesheet-base-uri': 'other/'"), "http://example.com/m/other/");
    assert_eq!(based("'stylesheet-node': doc('base.xsl')"), "file:///elsewhere/base.xsl");
    assert_eq!(based("'stylesheet-node': doc('base.xsl'), 'stylesheet-base-uri': 'http://example.org/'"), "http://example.org/");
    // What the resources do not hold is not read: nothing is fetched from another machine.
    assert_eq!(with("http://example.com/elsewhere.xsl"), "FOXT0002");
}

#[test]
fn a_package_is_named_with_a_range_of_versions() {
    let package = |version: &str| format!("<xsl:package name='urn:p' package-version='{version}' version='3.0' xmlns:xsl='{XSL}'><xsl:template name='xsl:initial-template' visibility='public'><v>{version}</v></xsl:template></xsl:package>");
    let host = |dc: &mut DynamicContext| {
        let packages = ["1.2", "2.0", "1.10"].iter().map(|v| PackageSource { doc: parse_document(package(v).as_bytes(), &ParseOptions::default()).expect("the package parses"), base_uri: String::new(), name: None, version: None }).collect();
        dc.transform_host = Some(Arc::new(TransformFn { packages, ..TransformFn::default() }));
    };
    let with = |options: &str| evaluate_in(&format!("transform(map{{'package-name': 'urn:p'{options}}})?output"), &[], |_| {}, host);
    assert_eq!(with(""), "<v>2.0</v>");
    assert_eq!(with(", 'package-version': '1.*'"), "<v>1.10</v>");
    assert_eq!(with(", 'package-version': '1.2'"), "<v>1.2</v>");
    assert_eq!(with(", 'package-version': '3.*'"), "FOXT0002");
    assert_eq!(evaluate_in("transform(map{'package-name': 'urn:q'})?output", &[], |_| {}, host), "FOXT0002");
    // A transformation's own host has no packages.
    assert_eq!(evaluate("transform(map{'package-name': 'urn:p'})?output", &[]), "FOXT0002");
    // A package given as text is the top-level package.
    assert_eq!(evaluate("transform(map{'package-text': $a})?output", &[("a", &package("7"))]), "<v>7</v>");
}

#[test]
fn messages_assertions_and_traces_are_enabled_by_option() {
    let xsl = stylesheet("<xsl:template match='/'><xsl:message>said</xsl:message><xsl:assert test='false()'/><out><xsl:value-of select=\"trace(1, 'traced')\"/></out></xsl:template>");
    let run = |options: &str| {
        let messages = Arc::new(Mutex::new(Vec::new()));
        let (kept, lines) = (messages.clone(), Arc::new(Mutex::new(Vec::<String>::new())));
        let written = lines.clone();
        let options_ = CompileOptions { base_uri: MAIN_URI.to_owned(), ..CompileOptions::default() };
        let given = |t: &mut Transformer| t.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: "a".to_owned() }, vec![Item::Atomic(Atomic::string(xsl.as_str()))]));
        let seen = move |results: &super::Results| {
            kept.lock().expect("the lock").extend(results.messages.iter().map(|m| m.content.iter().map(|i| crate::xdm::item::string_value(i).unwrap_or_default()).collect::<String>()));
        };
        let setup = move |dc: &mut DynamicContext| {
            dc.trace = Some(Box::new(move |line: &str| written.lock().expect("the lock").push(line.to_owned())));
        };
        let result = run_full_in(&calling(&format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}{options}}})?output")), None, &options_, given, seen, false, setup);
        let (said, traced) = (messages.lock().expect("the lock").len(), lines.lock().expect("the lock").len());
        format!("{result} {said} {traced}")
    };
    assert_eq!(run(""), "<out>1</out> 1 1");
    assert_eq!(run(", 'enable-messages': false(), 'enable-trace': false()"), "<out>1</out> 0 0");
    assert_eq!(run(", 'enable-assertions': true()"), "XTMM9001 0 0");
    // A message that is not evaluated does not end the transformation.
    let ending = stylesheet("<xsl:template match='/'><xsl:message terminate='yes'>stop</xsl:message><out/></xsl:template>");
    assert_eq!(evaluate(&format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}, 'enable-messages': false()}})?output"), &[("a", &ending)]), "<out/>");
}

#[test]
fn a_transformation_may_be_kept_from_transforming() {
    let xsl = plus_one();
    let expression = format!("transform(map{{'stylesheet-text': $a, 'source-node': {SOURCE}}})?output");
    assert_eq!(evaluate_in(&expression, &[("a", &xsl)], |t| t.allow_transform = false, |_| {}), "FOXT0004");
    assert_eq!(evaluate_in(&expression, &[("a", &xsl)], |t| t.allow_transform = true, |_| {}), "<out>2</out>");
}

#[test]
fn a_function_is_called_in_the_transformation_it_came_from() {
    // A function of the transformation called: its own global variable, though the caller has one of the name.
    let inner = stylesheet("<xsl:variable name='g' select='\"inner\"'/><xsl:function name='f:g'><xsl:param name='x'/><xsl:sequence select='concat($g, $x)'/></xsl:function><xsl:template name='xsl:initial-template'><xsl:sequence select='f:g#1, map{\"k\": [f:g(?)]}'/></xsl:template>");
    let outer = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' exclude-result-prefixes='#all'><xsl:param name='a'/><xsl:variable name='g' select='\"outer\"'/>\
         <xsl:function name='f:g'><xsl:param name='x'/><xsl:sequence select='concat($g, $x)'/></xsl:function>\
         <xsl:function name='f:other'><xsl:param name='x'/><xsl:sequence select='concat(\"other\", $x)'/></xsl:function>\
         <xsl:template name='xsl:initial-template'><xsl:variable name='r' select=\"transform(map{{'stylesheet-text': $a, 'delivery-format': 'raw'}})?output\"/>\
         <xsl:value-of select=\"$r[1]('1'), $r[2]?k?1('2'), f:g('3'), function-name($r[1]), function-arity($r[1])\"/></xsl:template></xsl:stylesheet>"
    );
    let given = |t: &mut Transformer| t.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: "a".to_owned() }, vec![Item::Atomic(Atomic::string(inner.as_str()))]));
    assert_eq!(run_full_in(&outer, None, &CompileOptions::default(), given, |_| {}, false, |_| {}), "inner1 inner2 outer3 f:g 1");
    // A function of the caller given to the transformation: the caller's global variable.
    let calling_back = stylesheet("<xsl:param name='f'/><xsl:variable name='g' select='\"inner\"'/><xsl:function name='f:g'><xsl:param name='x'/><xsl:sequence select='concat($g, $x)'/></xsl:function><xsl:template name='xsl:initial-template'><xsl:value-of select='$f(\"1\"), f:g(\"2\")'/></xsl:template>");
    let outer = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' exclude-result-prefixes='#all'><xsl:param name='a'/><xsl:variable name='g' select='\"outer\"'/>\
         <xsl:function name='f:g'><xsl:param name='x'/><xsl:sequence select='concat($g, $x)'/></xsl:function>\
         <xsl:template name='xsl:initial-template'><xsl:sequence select=\"transform(map{{'stylesheet-text': $a, 'stylesheet-params': map{{QName('', 'f'): f:g#1}}}})?output\"/></xsl:template></xsl:stylesheet>"
    );
    let given = |t: &mut Transformer| t.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: "a".to_owned() }, vec![Item::Atomic(Atomic::string(calling_back.as_str()))]));
    assert_eq!(run_full_in(&outer, None, &CompileOptions::default(), given, |_| {}, false, |_| {}), "outer1 inner2");
}

#[test]
fn a_static_expression_transforms_too() {
    let inner = stylesheet("<xsl:function name='f:negative' as='xs:boolean'><xsl:param name='n' as='xs:integer'/><xsl:sequence select='$n lt 0'/></xsl:function><xsl:template name='get'><xsl:sequence select='f:negative#1'/></xsl:template>");
    let outer = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:param name='a' static='yes'/>\
         <xsl:variable name='decider' static='yes' select=\"transform(map{{'stylesheet-text': $a, 'initial-template': QName('', 'get'), 'delivery-format': 'raw'}})?output\"/>\
         <xsl:template name='xsl:initial-template'><out xsl:use-when='$decider(-1)'>42</out><out xsl:use-when='not($decider(-1))'>24</out></xsl:template></xsl:stylesheet>"
    );
    let options = |allow_transform: bool| CompileOptions { static_params: vec![(QNameValue { prefix: String::new(), uri: String::new(), local: "a".to_owned() }, vec![Item::Atomic(Atomic::string(inner.as_str()))])], allow_transform, ..CompileOptions::default() };
    assert_eq!(run_full_in(&outer, None, &options(true), |_| {}, |_| {}, false, |_| {}), "<out>42</out>");
    assert_eq!(run_full_in(&outer, None, &options(false), |_| {}, |_| {}, false, |_| {}), "FOXT0004");
    // A stylesheet compiled without fn:transform runs without it, unless the host says otherwise.
    let calling = calling("transform(map{'stylesheet-text': $a})?output");
    let none = stylesheet("<xsl:template name='xsl:initial-template'><in/></xsl:template>");
    let off = CompileOptions { allow_transform: false, ..CompileOptions::default() };
    let given = |t: &mut Transformer| t.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: "a".to_owned() }, vec![Item::Atomic(Atomic::string(none.as_str()))]));
    assert_eq!(run_full_in(&calling, None, &off, given, |_| {}, false, |_| {}), "FOXT0004");
    let allowed = |t: &mut Transformer| {
        given(t);
        t.allow_transform = true;
    };
    assert_eq!(run_full_in(&calling, None, &off, allowed, |_| {}, false, |_| {}), "<in/>");
}

/// A stylesheet that transforms with itself, its text its parameter.
fn transforming_itself() -> String {
    stylesheet("<xsl:param name='self'/><xsl:template name='xsl:initial-template'><xsl:sequence select=\"transform(map{'stylesheet-text': $self, 'stylesheet-params': map{QName('', 'self'): $self}})?output\"/></xsl:template>")
}

#[test]
fn a_stylesheet_that_transforms_itself_stops() {
    let xsl = transforming_itself();
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a, 'stylesheet-params': map{QName('', 'self'): $a}})?output", &[("a", &xsl)]), "KXLM0004");
}

#[test]
fn the_time_limit_spans_the_inner_transformation() {
    let slow = stylesheet("<xsl:template name='xsl:initial-template'><xsl:sequence select='count((1 to 100000)[some $j in 1 to 100000 satisfies $j = -1])'/></xsl:template>");
    let limited = |dc: &mut DynamicContext| dc.limits = Limits { time_limit_ms: 100, ..Limits::default() };
    assert_eq!(evaluate_in("transform(map{'stylesheet-text': $a})?output", &[("a", &slow)], |_| {}, limited), "KXLM0002");
}

#[test]
fn the_made_bytes_limit_spans_it() {
    let big = stylesheet("<xsl:template name='xsl:initial-template'><xsl:sequence select=\"string-join((1 to 20000) ! 'abcdefghij')\"/></xsl:template>");
    let limited = |dc: &mut DynamicContext| dc.limits = Limits { max_bytes: 100_000, ..Limits::default() };
    assert_eq!(evaluate_in("string-length(transform(map{'stylesheet-text': $a})?output)", &[("a", &big)], |_| {}, limited), "KXLM0003");
    assert_eq!(evaluate("string-length(transform(map{'stylesheet-text': $a})?output)", &[("a", &big)]), "200000");
}

#[test]
fn the_inner_transformation_writes_its_own_result_documents() {
    // Inside a function item the calling transformation is in temporary output state; the one called is not.
    let xsl = stylesheet("<xsl:template name='xsl:initial-template'><xsl:result-document href='http://example.com/b.xml'><b/></xsl:result-document></xsl:template>");
    assert_eq!(evaluate("for-each(1 to 2, function($i) { count(map:keys(transform(map{'stylesheet-text': $a, 'base-output-uri': 'http://example.com/a.xml'}))) })", &[("a", &xsl)]), "1 1");
}

/// A static expression that transforms with its own stylesheet: the transformations of the stylesheets compiled one
/// inside another are counted as one nesting (KXLM0004), not each from none.
#[test]
fn a_static_expression_that_transforms_itself_stops() {
    let xsl = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:param name='self' static='yes'/>\
         <xsl:variable name='again' static='yes' select=\"transform(map{{'stylesheet-text': $self, 'static-params': map{{QName('', 'self'): $self}}}})?output\"/>\
         <xsl:template name='xsl:initial-template'><out/></xsl:template></xsl:stylesheet>"
    );
    let options = CompileOptions { static_params: vec![(QNameValue { prefix: String::new(), uri: String::new(), local: "self".to_owned() }, vec![Item::Atomic(Atomic::string(xsl.as_str()))])], ..CompileOptions::default() };
    assert_eq!(run_full_in(&xsl, None, &options, |_| {}, |_| {}, false, |_| {}), "KXLM0004");
}

/// The limits of the calling evaluation hold while the stylesheet fn:transform names is compiled: the bytes its
/// static expressions make, and the time they take.
#[test]
fn the_limits_span_the_inner_stylesheet_s_static_expressions() {
    let big = stylesheet("<xsl:variable name='big' static='yes' select=\"string-length(string-join((1 to 20000) ! 'abcdefghij'))\"/><xsl:template name='xsl:initial-template'><out/></xsl:template>");
    let limited = |dc: &mut DynamicContext| dc.limits = Limits { max_bytes: 100_000, ..Limits::default() };
    assert_eq!(evaluate_in("transform(map{'stylesheet-text': $a})?output", &[("a", &big)], |_| {}, limited), "KXLM0003");
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a})?output", &[("a", &big)]), "<out/>");

    let slow = stylesheet("<xsl:variable name='slow' static='yes' select='count((1 to 1000)[some $j in 1 to 100000 satisfies $j = -1])'/><xsl:template name='xsl:initial-template'><out/></xsl:template>");
    let limited = |dc: &mut DynamicContext| dc.limits = Limits { time_limit_ms: 100, ..Limits::default() };
    let started = std::time::Instant::now();
    assert_eq!(evaluate_in("transform(map{'stylesheet-text': $a})?output", &[("a", &slow)], |_| {}, limited), "KXLM0002");
    assert!(started.elapsed() < std::time::Duration::from_millis(2500), "the static expression ran on for {:?}", started.elapsed());
}

/// Maps and arrays that pass into the transformation are looked through for functions without recursion: an array
/// nested a hundred thousand deep is a value like another; one that holds a function that deep is KXLM0004.
#[test]
fn deeply_nested_values_pass_into_the_transformation() {
    let inner = stylesheet("<xsl:param name='p'/><xsl:template name='xsl:initial-template'><xsl:sequence select='array:size($p)' xmlns:array='http://www.w3.org/2005/xpath-functions/array'/></xsl:template>");
    let deep = |bottom: &str| format!("transform(map{{'stylesheet-text': $a, 'stylesheet-params': map{{QName('', 'p'): fold-left(1 to 100000, {bottom}, function($x, $i) {{ [$x] }})}}}})?output");
    assert_eq!(evaluate(&deep("[]"), &[("a", &inner)]), "1");
    assert_eq!(evaluate(&deep("[abs#1]"), &[("a", &inner)]), "KXLM0004");
    // A function a few levels down is one of the calling transformation still.
    assert_eq!(evaluate("transform(map{'stylesheet-text': $a, 'stylesheet-params': map{QName('', 'p'): [[map{'f': abs#1}]]}})?output", &[("a", &inner)]), "1");
}

/// A stylesheet-node that is an element without a parent (a variable's as="element()") is a module as another.
#[test]
fn a_parentless_element_is_a_stylesheet_node() {
    let inner = stylesheet("<xsl:template name='xsl:initial-template'><in/></xsl:template>");
    let outer = format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:param name='a'/><xsl:template name='xsl:initial-template'>\
         <xsl:variable name='module' as='element()'><xsl:copy-of select='parse-xml($a)/*'/></xsl:variable>\
         <xsl:sequence select=\"transform(map{{'stylesheet-node': $module}})?output\"/></xsl:template></xsl:stylesheet>"
    );
    let given = |t: &mut Transformer| t.params.push((QNameValue { prefix: String::new(), uri: String::new(), local: "a".to_owned() }, vec![Item::Atomic(Atomic::string(inner.as_str()))]));
    assert_eq!(run_full_in(&outer, None, &CompileOptions::default(), given, |_| {}, false, |_| {}), "<in/>");
}
