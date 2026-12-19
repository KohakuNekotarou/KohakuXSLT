//! Library modules: imports read once each, through cycles; what %private hides; the errors of modules and imports;
//! where a location may be read from; fn:load-xquery-module.

use std::sync::Arc;

use crate::xpath::Limits;
use crate::xpath::resources::{Resources, TextResource};
use crate::xpath::test_helpers::{EvalSetup, run_with};

const BASE: &str = "file:///q/main.xq";

/// Resources that read only modules: (location relative to BASE, text), each known by its namespace too when it
/// declares one (known: whether the host names it by namespace).
fn modules(texts: &[(&str, &str)], known: bool) -> Arc<Resources> {
    let mut r = Resources::none();
    for (location, text) in texts {
        let uri = crate::core::uri::resolve_reference(location, BASE).unwrap();
        r.texts.insert(uri.clone(), TextResource { bytes: text.as_bytes().to_vec(), ..TextResource::default() });
        if let Some(ns) = known.then(|| text.split('"').nth(1)).flatten().filter(|_| text.contains("module namespace")) {
            r.modules.entry(ns.to_owned()).or_default().push(uri);
        }
    }
    Arc::new(r)
}

fn q_in(resources: Arc<Resources>, query: &str) -> String {
    run_with(query, &EvalSetup { xquery: true, base_uri: BASE.into(), resources: Some(resources), ..EvalSetup::default() })
}

const A: &str = r#"module namespace a = "urn:a"; import module namespace b = "urn:b";
declare variable $a:one := 1; declare %private variable $a:secret := 2;
declare function a:twice($x) { 2 * $x }; declare %private function a:hidden() { 0 };
declare function a:via-b($n) { if ($n le 0) then 'a' else b:back($n - 1) };"#;
const B: &str = r#"module namespace b = "urn:b"; import module namespace a = "urn:a";
declare function b:back($n) { a:via-b($n) }; declare variable $b:from-a := $a:one + 10;"#;

#[test]
fn imports() {
    let r = || modules(&[("a.xq", A), ("b.xq", B)], true);
    assert_eq!(q_in(r(), r#"import module namespace a = "urn:a"; a:twice($a:one)"#), "integer 2");
    // Modules that import each other, read once each.
    assert_eq!(q_in(r(), r#"import module namespace a = "urn:a"; import module namespace b = "urn:b"; a:via-b(5), $b:from-a"#), r#"string "a", integer 11"#);
    // %private hides; importing is not transitive.
    assert_eq!(q_in(r(), r#"import module namespace a = "urn:a"; $a:secret"#), "XPST0008");
    assert_eq!(q_in(r(), r#"import module namespace a = "urn:a"; a:hidden()"#), "XPST0017");
    assert_eq!(q_in(r(), r#"import module namespace a = "urn:a"; declare namespace b = "urn:b"; $b:from-a"#), "XPST0008");
    // Location hints, resolved against the importing module's base URI, when the host names no module.
    assert_eq!(q_in(modules(&[("lib/a.xq", A), ("lib/b.xq", B)], false), r#"import module namespace a = "urn:a" at "lib/a.xq"; a:twice(4)"#), "XQST0059");
    let b_at = B.replace(r#"import module namespace a = "urn:a";"#, r#"import module namespace a = "urn:a" at "a.xq";"#);
    let a_at = A.replace(r#"import module namespace b = "urn:b";"#, r#"import module namespace b = "urn:b" at "b.xq";"#);
    assert_eq!(q_in(modules(&[("lib/a.xq", &a_at), ("lib/b.xq", &b_at)], false), r#"import module namespace a = "urn:a" at "lib/a.xq"; a:twice(4)"#), "integer 8");
}

#[test]
fn import_errors() {
    let r = |texts: &[(&str, &str)]| modules(texts, true);
    assert_eq!(q_in(r(&[]), r#"import module namespace a = "urn:a"; 1"#), "XQST0059");
    assert_eq!(q_in(r(&[("a.xq", A)]), r#"import module namespace a = "urn:a"; 1"#), "XQST0059");
    assert_eq!(q_in(r(&[("a.xq", A), ("b.xq", B)]), r#"import module namespace a = "urn:a"; import module namespace a2 = "urn:a"; 1"#), "XQST0047");
    assert_eq!(q_in(r(&[]), r#"import module ""; 1"#), "XQST0088");
    assert_eq!(q_in(r(&[]), r#"import module namespace xml = "urn:a"; 1"#), "XQST0070");
    assert_eq!(q_in(r(&[("c.xq", r#"module namespace c = "urn:c"; declare function c:f() { 1 }; declare function c:f() { 2 };"#)]), r#"import module namespace c = "urn:c"; 1"#), "XQST0034");
    assert_eq!(q_in(r(&[("c.xq", r#"module namespace c = "urn:c"; declare function c:f() { 1 };"#)]), r#"import module namespace c = "urn:c"; declare function c:f() { 2 }; 1"#), "XQST0034");
    assert_eq!(q_in(r(&[("c.xq", r#"module namespace c = "urn:c"; declare variable $c:v := 1;"#)]), r#"import module namespace c = "urn:c"; declare variable $c:v := 2; 1"#), "XQST0049");
    assert_eq!(q_in(r(&[("c.xq", r#"module namespace c = "urn:c"; declare function local:f() { 1 };"#)]), r#"import module namespace c = "urn:c"; 1"#), "XQST0048");
    assert_eq!(q_in(r(&[("c.xq", r#"module namespace c = "urn:c"; declare context item := 1;"#)]), r#"import module namespace c = "urn:c"; 1"#), "XQST0113");
    assert_eq!(q_in(r(&[("c.xq", r#"module namespace c = "urn:c"; declare context item as xs:string external;"#)]), r#"import module namespace c = "urn:c"; declare context item := 1; ."#), "XPTY0004");
    assert_eq!(q_in(r(&[("c.xq", r#"module namespace c = "urn:c"; 1 +"#)]), r#"import module namespace c = "urn:c"; 1"#), "XPST0003");
    // A module for another namespace, and a main module, are not the module imported.
    let mut wrong = Resources::none();
    wrong.texts.insert("file:///q/c.xq".into(), TextResource { bytes: br#"module namespace d = "urn:d";"#.to_vec(), ..TextResource::default() });
    wrong.texts.insert("file:///q/m.xq".into(), TextResource { bytes: b"1".to_vec(), ..TextResource::default() });
    assert_eq!(q_in(Arc::new(wrong.clone()), r#"import module namespace c = "urn:c" at "c.xq"; 1"#), "XQST0059");
    assert_eq!(q_in(Arc::new(wrong), r#"import module namespace c = "urn:c" at "m.xq"; 1"#), "XQST0059");
}

/// A location is read as fn:doc reads a file: no other scheme, no folder, nothing that is not there.
#[test]
fn locations_that_are_not_read() {
    let files = || Arc::new(Resources::files());
    for location in ["http://example.com/m.xq", "ftp://example.com/m.xq", "file:///", "file:///no/such/folder/m.xq", "../../../../no-such.xq"] {
        assert_eq!(q_in(files(), &format!(r#"import module namespace c = "urn:c" at "{location}"; 1"#)), "XQST0059", "{location}");
    }
    // A module that imports itself.
    let own = modules(&[("c.xq", r#"module namespace c = "urn:c"; import module namespace c2 = "urn:c"; declare variable $c:v := 1;"#)], true);
    assert_eq!(q_in(own, r#"import module namespace c = "urn:c"; $c:v"#), "integer 1");
}

#[test]
fn load_xquery_module() {
    const E: &str = r#"module namespace e = "urn:e"; declare variable $e:v as xs:string external := "default";
declare function e:f() { 'f' }; declare function e:f($x) { 'f' || $x };
declare %private function e:p() { 1 }; declare variable $e:n as xs:integer external;"#;
    let r = || modules(&[("e.xq", E)], true);
    let load = "load-xquery-module('urn:e', map{'variables': map{QName('urn:e', 'n'): 5}, 'context-item': 7})";
    assert_eq!(q_in(r(), &format!("let $m := {load} return ($m?variables(QName('urn:e', 'v')), $m?variables(QName('urn:e', 'n')), $m?functions(QName('urn:e', 'f'))(1)('x'), map:size($m?functions))")), r#"string "default", integer 5, string "fx", integer 1"#);
    assert_eq!(q_in(r(), "load-xquery-module('urn:e', map{'variables': map{QName('urn:e', 'n'): 5, QName('urn:e', 'v'): 'given'}})?variables(QName('urn:e', 'v'))"), r#"string "given""#);
    // Each call has its own values.
    assert_eq!(q_in(r(), "for $n in (1, 2) return load-xquery-module('urn:e', map{'variables': map{QName('urn:e', 'n'): $n}})?variables(QName('urn:e', 'n'))"), "integer 1, integer 2");
    assert_eq!(q_in(r(), "load-xquery-module('')"), "FOQM0001");
    assert_eq!(q_in(r(), "load-xquery-module('urn:none')"), "FOQM0002");
    assert_eq!(q_in(modules(&[("x.xq", r#"module namespace x = "urn:x"; 1 +"#)], true), "load-xquery-module('urn:x')"), "FOQM0003");
    // An external variable with no value; a module's context item, given or not.
    assert_eq!(q_in(r(), "load-xquery-module('urn:e')"), "XPDY0002");
    let c = || modules(&[("c.xq", r#"module namespace c = "urn:c"; declare variable $c:ctx := . + 1;"#)], true);
    assert_eq!(q_in(c(), "load-xquery-module('urn:c', map{'context-item': 7})?variables(QName('urn:c', 'ctx'))"), "integer 8");
    assert_eq!(q_in(c(), "load-xquery-module('urn:c')"), "XPDY0002");
    assert_eq!(q_in(r(), "load-xquery-module('urn:e', map{'variables': map{QName('urn:e', 'n'): 'five'}})"), "FOQM0005");
    assert_eq!(q_in(r(), "load-xquery-module('urn:e', map{'xquery-version': '3.1'})"), "XPTY0004");
    assert_eq!(q_in(r(), "load-xquery-module('urn:e', map{'xquery-version': 4.0})"), "FOQM0006");
    // Called from XPath, as XSLT may.
    let xpath = EvalSetup { base_uri: BASE.into(), resources: Some(r()), ..EvalSetup::default() };
    assert_eq!(run_with("load-xquery-module('urn:e', map{'variables': map{QName('urn:e', 'n'): 5}})?functions(QName('urn:e', 'f'))(0)()", &xpath), r#"string "f""#);
}

/// A module whose loading loads itself again and again stops at the limit of nested calls.
#[test]
fn load_without_end() {
    let r = modules(&[("s.xq", r#"module namespace s = "urn:s"; declare variable $s:v := load-xquery-module('urn:s');"#)], true);
    let limits = Limits { max_call_depth: 20, ..Limits::default() };
    assert_eq!(run_with("load-xquery-module('urn:s')", &EvalSetup { base_uri: BASE.into(), resources: Some(r), limits, ..EvalSetup::default() }), "KXLM0004");
}
