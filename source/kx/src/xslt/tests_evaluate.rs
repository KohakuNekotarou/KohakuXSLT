//! xsl:evaluate (XSLT 3.0 section 10.4).

use super::CompileOptions;
use super::evaluate::{EVALUATE_CACHE, Key, REMEMBERED_TEXT, Remembered};
use super::test_helpers::{XSL, package_options, run_options, run_xsl};

const SOURCE: &str = "<doc><a>1</a><a>2</a></doc>";

/// A stylesheet whose rule for the document node holds body in an out element, after decls.
fn sheet(decls: &str, body: &str) -> String {
    format!(
        "<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:map='http://www.w3.org/2005/xpath-functions/map' xmlns:f='urn:f' exclude-result-prefixes='#all'>{decls}<xsl:template match='/'><out>{body}</out></xsl:template></xsl:stylesheet>"
    )
}

fn run(decls: &str, body: &str) -> String {
    run_xsl(&sheet(decls, body), Some(SOURCE))
}

/// The out element's content, for a body that is one xsl:evaluate with these attributes and children.
fn evaluate(attributes: &str, children: &str) -> String {
    let out = run("", &format!("<xsl:evaluate {attributes}>{children}</xsl:evaluate>"));
    out.strip_prefix("<out>").and_then(|o| o.strip_suffix("</out>")).map_or(out.clone(), str::to_owned)
}

#[test]
fn evaluates_a_string() {
    assert_eq!(evaluate(r#"xpath="'1 + 2'""#, ""), "3");
    // The xpath attribute is an expression: its value, as a string, is the target expression.
    assert_eq!(evaluate(r#"xpath="concat('count((1, 2', ', 3))')""#, ""), "3");
    assert_eq!(evaluate(r#"xpath="/doc/a[1]""#, ""), "1");
    // An error of the target expression's evaluation keeps its code (section 10.4.3).
    assert_eq!(evaluate(r#"xpath="'1 div 0'""#, ""), "FOAR0001");
    // xsl:fallback is for a processor without the instruction.
    assert_eq!(evaluate(r#"xpath="'1'""#, "<xsl:fallback>no</xsl:fallback>"), "1");
    assert_eq!(run("", "<xsl:evaluate/>"), "XTSE0010");
}

#[test]
fn a_broken_expression_is_xtde3160() {
    assert_eq!(evaluate(r#"xpath="'1 +'""#, ""), "XTDE3160");
    assert_eq!(evaluate(r#"xpath="'nope()'""#, ""), "XTDE3160");
    assert_eq!(evaluate(r#"xpath="'p:a'" context-item=".""#, ""), "XTDE3160");
    assert_eq!(evaluate(r#"xpath="''""#, ""), "XTDE3160");
    // Not one string: the function conversion rules have no string for it.
    assert_eq!(evaluate(r#"xpath="('1', '2')""#, ""), "XPTY0004");
}

#[test]
fn sees_only_its_params() {
    // Section 10.4.1: the variables of the stylesheet are not in scope, the instruction's parameters are.
    assert_eq!(run("<xsl:variable name='g' select='5'/>", r#"<xsl:evaluate xpath="'$g'"/>"#), "XTDE3160");
    assert_eq!(run("", r#"<xsl:variable name='v' select='5'/><xsl:evaluate xpath="'$v'"/>"#), "XTDE3160");
    assert_eq!(evaluate(r#"xpath="'$v * 2'""#, "<xsl:with-param name='v' select='7'/>"), "14");
    assert_eq!(evaluate(r#"xpath="'$f:v'""#, "<xsl:with-param name='f:v' select='7'/>"), "7");
    assert_eq!(evaluate(r#"xpath="'$v'""#, "<xsl:with-param name='v' as='xs:string' select='/doc/a[2]'/>"), "2");
    // The xsl:with-param is all the declaration the parameter has: its as is the parameter's required type.
    assert_eq!(evaluate(r#"xpath="'$v'""#, "<xsl:with-param name='v' as='xs:integer' select=\"'x'\"/>"), "XTTE0590");
    // Section 9.10: no tunnel parameters here.
    assert_eq!(evaluate(r#"xpath="'$v'""#, "<xsl:with-param name='v' select='1' tunnel='yes'/>"), "XTSE0020");
    assert_eq!(evaluate(r#"xpath="'$v'""#, "<xsl:with-param name='v' select='1' tunnel='no'/>"), "1");
}

#[test]
fn with_params_wins_over_with_param() {
    assert_eq!(evaluate(r#"xpath="'$v'" with-params="map{QName('', 'v'): 9}""#, "<xsl:with-param name='v' select='7'/>"), "9");
    assert_eq!(evaluate(r#"xpath="'$v + $w'" with-params="map{QName('', 'w'): 1}""#, "<xsl:with-param name='v' select='7'/>"), "8");
    assert_eq!(evaluate(r#"xpath="'$q:w'" with-params="map{QName('urn:q', 'w'): 1}" xmlns:q="urn:q""#, ""), "1");
    assert_eq!(evaluate(r#"xpath="'$w'" with-params="map{QName('urn:q', 'w'): 1}""#, ""), "XTDE3160");
}

#[test]
fn with_params_must_be_a_map() {
    assert_eq!(evaluate(r#"xpath="'1'" with-params="1""#, ""), "XTTE3165");
    assert_eq!(evaluate(r#"xpath="'1'" with-params="()""#, ""), "XTTE3165");
    assert_eq!(evaluate(r#"xpath="'1'" with-params="(map{}, map{})""#, ""), "XTTE3165");
    assert_eq!(evaluate(r#"xpath="'1'" with-params="map{'v': 1}""#, ""), "XTTE3165");
    assert_eq!(evaluate(r#"xpath="'1'" with-params="map{}""#, ""), "1");
}

#[test]
fn context_item_absent_by_default() {
    // Section 10.4.2: without context-item (or with the empty sequence for it) there is no focus.
    assert_eq!(evaluate(r#"xpath="'.'""#, ""), "XPDY0002");
    assert_eq!(evaluate(r#"xpath="'position()'""#, ""), "XPDY0002");
    assert_eq!(evaluate(r#"xpath="'.'" context-item="()""#, ""), "XPDY0002");
    assert_eq!(evaluate(r#"xpath="'concat(., position(), last())'" context-item="/doc/a[2]""#, ""), "211");
    assert_eq!(evaluate(r#"xpath="'. + 1'" context-item="41""#, ""), "42");
}

#[test]
fn two_context_items_are_xtte3210() {
    assert_eq!(evaluate(r#"xpath="'1'" context-item="/doc/a""#, ""), "XTTE3210");
}

#[test]
fn namespace_context_must_be_one_node() {
    assert_eq!(evaluate(r#"xpath="'1'" namespace-context="1""#, ""), "XTTE3170");
    assert_eq!(evaluate(r#"xpath="'1'" namespace-context="()""#, ""), "XTTE3170");
    assert_eq!(evaluate(r#"xpath="'1'" namespace-context="/doc/a""#, ""), "XTTE3170");
}

#[test]
fn the_namespaces_come_from_the_instruction_or_the_node() {
    let source = "<doc xmlns='urn:d' xmlns:p='urn:p'><a>1</a><p:a>2</p:a></doc>";
    let one = |attributes: &str| run_xsl(&sheet("", &format!("<xsl:evaluate context-item='/' {attributes}/>")), Some(source));
    // The instruction's namespaces, and the innermost xpath-default-namespace.
    assert_eq!(one(r#"xpath="'count(/doc/a)'""#), "<out>0</out>");
    assert_eq!(one(r#"xpath="'count(/doc/a)'" xpath-default-namespace="urn:d""#), "<out>1</out>");
    assert_eq!(one(r#"xpath="'string(/q:doc/q:a)'" xmlns:q="urn:d""#), "<out>1</out>");
    assert_eq!(one(r#"xpath="'count(/*/p:a)'""#), "XTDE3160");
    // namespace-context: the node's in-scope namespaces, its default namespace the one for elements and types; the
    // instruction's are not there then.
    assert_eq!(one(r#"xpath="'concat(/doc/a, /doc/p:a)'" namespace-context="/*""#), "<out>12</out>");
    assert_eq!(one(r#"xpath="'count(/*/q:a)'" namespace-context="/*" xmlns:q="urn:d""#), "XTDE3160");
    assert_eq!(one(r#"xpath="'xs:integer(1)'" namespace-context="/*""#), "XTDE3160");
    // The functions are in the standard function namespace either way.
    assert_eq!(one(r#"xpath="'count(/doc)'" namespace-context="/*""#), "<out>1</out>");
}

#[test]
fn xslt_functions_are_not_there() {
    // Section 10.4.1: the functions of F&O, not the ones XSLT adds to the standard function namespace.
    let key = "<xsl:key name='k' match='a' use='.'/>";
    for call in ["key('k', '1')", "current()", "current-group()", "system-property('xsl:version')", "document('')", "element-available('xsl:if')", "function-available('fn:abs')", "regex-group(1)", "copy-of()", "snapshot()", "unparsed-entity-uri('e')"] {
        let escaped = call.replace('\'', "''");
        assert_eq!(run(key, &format!(r#"<xsl:evaluate context-item="/" xpath="'{escaped}'"/>"#)), "XTDE3160", "{call}");
    }
    // The ones F&O 3.1 defines too are.
    assert_eq!(evaluate(r#"xpath="'map:size(map:merge((map{1: 2}, map{3: 4})))'""#, ""), "2");
    assert_eq!(evaluate(r#"xpath="'string(json-to-xml(''[1]'')/*/*)'""#, ""), "1");
    assert_eq!(evaluate(r#"xpath="'xs:integer(''7'') + 1'""#, ""), "8");
    // What a lookup by name finds is what a call can name (section 10.4.2).
    assert_eq!(evaluate(r#"xpath="'exists(function-lookup(QName(''http://www.w3.org/2005/xpath-functions'', ''key''), 2))'""#, ""), "false");
    assert_eq!(evaluate(r#"xpath="'exists(function-lookup(QName(''http://www.w3.org/2005/xpath-functions'', ''abs''), 1))'""#, ""), "true");
}

#[test]
fn calls_a_public_function_of_the_package() {
    let function = |visibility: &str| format!("<xsl:function name='f:square' {visibility}><xsl:param name='n'/><xsl:sequence select='$n * $n'/></xsl:function>");
    let call = r#"<xsl:evaluate xpath="'f:square(4)'"/>"#;
    assert_eq!(run(&function("visibility='public'"), call), "<out>16</out>");
    assert_eq!(run(&function("visibility='final'"), call), "<out>16</out>");
    // A private function is not there, and a function is private unless it says otherwise.
    assert_eq!(run(&function("visibility='private'"), call), "XTDE3160");
    assert_eq!(run(&function(""), call), "XTDE3160");
    assert_eq!(run(&function(""), r#"<xsl:evaluate xpath="'exists(function-lookup(QName(''urn:f'', ''square''), 1))'"/>"#), "<out>false</out>");
    // The function sees the stylesheet's variables, as anywhere.
    let seeing = "<xsl:variable name='g' select='5'/><xsl:function name='f:g' visibility='public'><xsl:sequence select='$g'/></xsl:function>";
    assert_eq!(run(seeing, r#"<xsl:evaluate xpath="'f:g() + 1'"/>"#), "<out>6</out>");
}

#[test]
fn the_result_is_converted_to_as() {
    // The function conversion rules: atomized, an untyped value cast.
    assert_eq!(run("", r#"<xsl:variable name='v' as='xs:integer'><xsl:evaluate xpath="'/doc/a[2]'" context-item="/" as="xs:integer"/></xsl:variable><xsl:value-of select='$v + 1'/>"#), "<out>3</out>");
    assert_eq!(evaluate(r#"xpath="'/doc/a'" context-item="/" as="xs:string*""#, ""), "1 2");
    assert_eq!(evaluate(r#"xpath="'(1, 2)'" as="xs:integer""#, ""), "XPTY0004");
    assert_eq!(evaluate(r#"xpath="'''x'''" as="xs:integer""#, ""), "XPTY0004");
    assert_eq!(evaluate(r#"xpath="'1'" as="nope""#, ""), "XPST0051");
}

#[test]
fn the_base_uri_is_the_attribute_or_the_instruction() {
    assert_eq!(evaluate(r#"xpath="'static-base-uri()'" base-uri="http://example.com/{'x'}""#, ""), "http://example.com/x");
    assert_eq!(evaluate(r#"xpath="'resolve-uri(''y'')'" base-uri="http://example.com/x""#, ""), "http://example.com/y");
}

/// run, with dynamic evaluation disabled when the stylesheet is compiled (section 10.4.4).
fn run_disabled(decls: &str, body: &str) -> String {
    let options = CompileOptions { dynamic_evaluation: false, ..CompileOptions::default() };
    run_options(&sheet(decls, body), Some(SOURCE), &options, |_| {})
}

#[test]
fn disabled_statically() {
    let available = "<xsl:value-of select=\"element-available('xsl:evaluate'), system-property('xsl:supports-dynamic-evaluation')\"/>";
    assert_eq!(run("", available), "<out>true yes</out>");
    assert_eq!(run_disabled("", available), "<out>false no</out>");
    // In a static expression too.
    let statically = "<xsl:text use-when=\"element-available('xsl:evaluate')\">e</xsl:text><xsl:text use-when=\"system-property('xsl:supports-dynamic-evaluation') = 'yes'\">p</xsl:text>";
    assert_eq!(run("", statically), "<out>ep</out>");
    assert_eq!(run_disabled("", statically), "<out/>");
    // The other elements and properties are as they were.
    assert_eq!(run_disabled("", "<xsl:value-of select=\"element-available('xsl:if'), system-property('xsl:version')\"/>"), "<out>true 3.0</out>");
    // Fallback processing with an xsl:fallback; without one an error when the instruction is evaluated, not before.
    assert_eq!(run_disabled("", r#"<xsl:evaluate xpath="'1'"><xsl:fallback>no</xsl:fallback></xsl:evaluate>"#), "<out>no</out>");
    assert_eq!(run_disabled("", r#"<xsl:evaluate xpath="'1'"/>"#), "XTDE3175");
    assert_eq!(run_disabled("", r#"<xsl:if test="false()"><xsl:evaluate xpath="'1'"/></xsl:if>ok"#), "<out>ok</out>");
    assert_eq!(run_disabled("", r#"<xsl:try><xsl:evaluate xpath="'1'"/><xsl:catch errors="*:XTDE3175">caught</xsl:catch></xsl:try>"#), "<out>caught</out>");
}

#[test]
fn a_used_package_is_disabled_with_its_user() {
    let library = format!(
        "<xsl:package name='urn:lib' package-version='1.0' version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f'><xsl:function name='f:supported' visibility='public'><xsl:sequence select=\"system-property('xsl:supports-dynamic-evaluation')\"/></xsl:function><xsl:function name='f:evaluated' visibility='public'><xsl:evaluate xpath=\"'1'\"/></xsl:function></xsl:package>"
    );
    let top = |select: &str| format!("<xsl:package version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' exclude-result-prefixes='#all'><xsl:use-package name='urn:lib'/><xsl:template name='xsl:initial-template' visibility='public'><out><xsl:value-of select='{select}'/></out></xsl:template></xsl:package>");
    let mut options = package_options(&[&library]);
    assert_eq!(run_options(&top("f:supported(), f:evaluated()"), None, &options, |_| {}), "<out>yes 1</out>");
    options.dynamic_evaluation = false;
    assert_eq!(run_options(&top("f:supported()"), None, &options, |_| {}), "<out>no</out>");
    assert_eq!(run_options(&top("f:evaluated()"), None, &options, |_| {}), "XTDE3175");
}

/// The key of text as a target expression with no variables, the instruction's namespaces and base URI.
fn key(text: &str) -> Key {
    Key { text: text.to_owned(), variables: Vec::new(), base_uri: None, namespaces: None }
}

#[test]
fn the_same_expression_is_compiled_once() {
    let remembered = Remembered::default();
    let mut compiled = 0;
    for _ in 0..3 {
        let got = remembered.get(key("1 + 1"), |_| {
            compiled += 1;
            crate::xpath::compile_xpath("1 + 1", &crate::xpath::context::StaticContext::default())
        });
        assert!(got.is_ok());
    }
    assert_eq!((compiled, remembered.len()), (1, 1));
    // An expression that does not compile is not remembered; one with other variables is another expression.
    assert!(remembered.get(key("1 +"), |_| crate::xpath::compile_xpath("1 +", &crate::xpath::context::StaticContext::default())).is_err());
    assert_eq!(remembered.len(), 1);
    let other = Key { variables: vec![(String::new(), "v".to_owned())], ..key("1 + 1") };
    assert!(remembered.get(other, |_| crate::xpath::compile_xpath("1 + 1", &crate::xpath::context::StaticContext::default())).is_ok());
    assert_eq!(remembered.len(), 2);
    // A very long expression is compiled each time: what is remembered stays small.
    let long = format!("1{}", " + 1".repeat(REMEMBERED_TEXT / 4));
    assert!(remembered.get(key(&long), |_| crate::xpath::compile_xpath(&long, &crate::xpath::context::StaticContext::default())).is_ok());
    assert_eq!(remembered.len(), 2);
}

#[test]
fn many_different_expressions_stay_bounded() {
    let remembered = Remembered::default();
    for i in 0..10 * EVALUATE_CACHE {
        let text = format!("1 + {i}");
        assert!(remembered.get(key(&text), |_| crate::xpath::compile_xpath(&text, &crate::xpath::context::StaticContext::default())).is_ok());
        assert!(remembered.len() <= EVALUATE_CACHE, "{}", remembered.len());
    }
    // And through the instruction: 100,000 expressions, each different, each with its own value.
    let body = r#"<xsl:variable name='values' as='xs:integer*'><xsl:for-each select='1 to 100000'><xsl:evaluate xpath="'1 + ' || ." as='xs:integer'/></xsl:for-each></xsl:variable><xsl:value-of select='sum($values)'/>"#;
    assert_eq!(run("", body), "<out>5000150000</out>");
}

#[test]
fn a_remembered_expression_is_for_its_own_context() {
    // The same text with other parameters: the second time $p2 is not declared (evaluate-042).
    let params = r#"<xsl:for-each select='2 to 3'><xsl:try><xsl:evaluate xpath="'$p1 + $p2'" with-params="map{QName('', 'p' || .): 1}"><xsl:with-param name='p1' select='20'/></xsl:evaluate><xsl:catch errors='*:XTDE3160'>caught</xsl:catch></xsl:try></xsl:for-each>"#;
    assert_eq!(run("", params), "<out>21caught</out>");
    // With the namespaces of other nodes.
    let source = "<doc><x xmlns:p='urn:1'><p:a/></x><y xmlns:p='urn:2'><p:a/></y></doc>";
    let namespaces = r#"<xsl:for-each select='/doc/*'><xsl:evaluate xpath="'local-name(//p:a/..)'" context-item='/' namespace-context='.'/></xsl:for-each>"#;
    assert_eq!(run_xsl(&sheet("", namespaces), Some(source)), "<out>x y</out>");
    // With other base URIs.
    let base = r#"<xsl:for-each select='1 to 2'><xsl:evaluate xpath="'static-base-uri()'" base-uri='http://example.com/{.}'/></xsl:for-each>"#;
    assert_eq!(run("", base), "<out>http://example.com/1 http://example.com/2</out>");
}

#[test]
fn a_very_long_expression_is_an_error_not_a_crash() {
    let out = evaluate(r#"xpath="string-join(((1 to 100000) ! '(', '1', (1 to 100000) ! ')'))""#, "");
    assert!(out == "KXLM0004" || out == "XTDE3160", "{out}");
    // A long one that is not deep is an expression like another.
    assert_eq!(evaluate(r#"xpath="string-join((1 to 20000) ! '1', ' + ')""#, ""), "20000");
}

#[test]
fn evaluate_inside_a_recursive_function_hits_the_depth_limit() {
    let function = "<xsl:function name='f:r' visibility='public'><xsl:evaluate xpath=\"'f:r()'\"/></xsl:function>";
    // On the stack a host gives an evaluation: the limit of nested calls is met before that stack's end.
    let stylesheet = sheet(function, "<xsl:value-of select='f:r()'/>");
    let result = crate::host::run_with_stack(crate::query::EVALUATION_STACK, move || run_xsl(&stylesheet, Some(SOURCE)));
    assert_eq!(result.as_deref(), Ok("KXLM0004"));
}
