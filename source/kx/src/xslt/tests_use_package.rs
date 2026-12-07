//! xsl:use-package and xsl:accept (XSLT 3.0 sections 3.5.2 and 3.5.3.2) - M3e: a package compiled for each package that
//! uses it, and its components as the using package sees them. The expectations are the specification's and
//! xslt30-test's (use-package, accept).

use super::eval::Initial;
use super::test_helpers::{XSL, run_packages, run_packages_configured};
use crate::xdm::item::QNameValue;

fn package(attributes: &str, body: &str) -> String {
    format!("<xsl:package version='3.0' xmlns:xsl='{XSL}' xmlns:f='urn:f' xmlns:xs='http://www.w3.org/2001/XMLSchema' exclude-result-prefixes='f xs' {attributes}>{body}</xsl:package>")
}

fn name(local: &str) -> QNameValue {
    QNameValue { prefix: String::new(), uri: String::new(), local: local.to_owned() }
}

/// A library with a component of each kind public, and one of each private.
fn library() -> String {
    package(
        "name='urn:lib' package-version='1.0'",
        "<xsl:variable name='v' select='\"V\"' visibility='public'/><xsl:variable name='hidden-v' select='0'/>\
         <xsl:function name='f:twice' visibility='public'><xsl:param name='x'/><xsl:sequence select='$x * 2 + f:inner()'/></xsl:function>\
         <xsl:function name='f:inner'><xsl:sequence select='0'/></xsl:function>\
         <xsl:template name='t' visibility='public'><t><xsl:call-template name='inner'/></t></xsl:template>\
         <xsl:template name='inner'>in</xsl:template>\
         <xsl:attribute-set name='a' visibility='public'><xsl:attribute name='A' select='1'/></xsl:attribute-set>\
         <xsl:mode name='m' visibility='public'/><xsl:template match='b' mode='m'>B</xsl:template>",
    )
}

/// A top-level package that uses urn:lib with the xsl:accept elements accepts, and whose initial template is body.
fn user(accepts: &str, body: &str) -> String {
    package("", &format!("<xsl:use-package name='urn:lib'>{accepts}</xsl:use-package><xsl:template name='xsl:initial-template' visibility='public'>{body}</xsl:template>"))
}

fn using(accepts: &str, body: &str) -> String {
    run_packages(&user(accepts, body), &[&library()], Some("<a><b/></a>"))
}

#[test]
fn public_components_are_used() {
    assert_eq!(using("", "<xsl:value-of select='$v, f:twice(4)'/>"), "V 8");
    // The library's template calls a private template of its own.
    assert_eq!(using("", "<xsl:call-template name='t'/>"), "<t>in</t>");
    assert_eq!(using("", "<e xsl:use-attribute-sets='a'/>"), "<e A=\"1\"/>");
    // The library's mode, with its rules.
    assert_eq!(using("", "<xsl:apply-templates select='/a/b' mode='m'/>"), "B");
}

#[test]
fn private_components_are_not_visible() {
    assert_eq!(using("", "<xsl:value-of select='$hidden-v'/>"), "XPST0008");
    assert_eq!(using("", "<xsl:value-of select='f:inner()'/>"), "XPST0017");
    assert_eq!(using("", "<xsl:call-template name='inner'/>"), "XTSE0650");
    // A name of the using package's own does not clash with a private one of the library.
    let own = package("", "<xsl:use-package name='urn:lib'/><xsl:template name='inner'>mine</xsl:template>\
        <xsl:template name='xsl:initial-template' visibility='public'><xsl:call-template name='inner'/>,<xsl:call-template name='t'/></xsl:template>");
    assert_eq!(run_packages(&own, &[&library()], None), "mine,<t>in</t>");
}

#[test]
fn accept_gives_the_visibility() {
    assert_eq!(using("<xsl:accept component='variable' names='v' visibility='hidden'/>", "<xsl:value-of select='$v'/>"), "XPST0008");
    assert_eq!(using("<xsl:accept component='function' names='f:twice#1' visibility='hidden'/>", "<xsl:value-of select='f:twice(1)'/>"), "XPST0017");
    assert_eq!(using("<xsl:accept component='*' names='*' visibility='hidden'/>", "<xsl:call-template name='t'/>"), "XTSE0650");
    // The last xsl:accept that names it wins; a name before a wildcard.
    assert_eq!(using("<xsl:accept component='variable' names='*' visibility='hidden'/><xsl:accept component='variable' names='v' visibility='private'/>", "<xsl:value-of select='$v'/>"), "V");
    assert_eq!(using("<xsl:accept component='variable' names='v' visibility='private'/><xsl:accept component='variable' names='*' visibility='hidden'/>", "<xsl:value-of select='$v'/>"), "V");
    // What is accepted is private unless xsl:accept says otherwise: no initial template of the top-level package.
    let start = |accepts: &str| run_packages_configured(&user(accepts, "<ok/>"), &[&library()], None, |t| t.initial = Initial::Template(name("t")));
    assert_eq!(start(""), "XTDE0040");
    assert_eq!(start("<xsl:accept component='template' names='t' visibility='public'/>"), "<t>in</t>");
    assert_eq!(start("<xsl:accept component='template' names='t' visibility='final'/>"), "<t>in</t>");
}

#[test]
fn accept_is_checked() {
    assert_eq!(using("<xsl:accept component='variable' names='nothing' visibility='private'/>", "<ok/>"), "XTSE3030");
    assert_eq!(using("<xsl:accept component='function' names='f:twice#2' visibility='private'/>", "<ok/>"), "XTSE3030");
    // A private component of the library is no component the using package can name.
    assert_eq!(using("<xsl:accept component='variable' names='hidden-v' visibility='private'/>", "<ok/>"), "XTSE3040");
    assert_eq!(using("<xsl:accept component='*' names='v' visibility='private'/>", "<ok/>"), "XTSE3032");
    assert_eq!(using("<xsl:accept component='variable' names='v' visibility='abstract'/>", "<ok/>"), "XTSE3040");
    // A wildcard that may not give its visibility is not an error: it does not match.
    assert_eq!(using("<xsl:accept component='variable' names='*' visibility='abstract'/>", "<xsl:value-of select='$v'/>"), "V");
}

#[test]
fn the_version_range_selects() {
    let lib = |version: &str| package(&format!("name='urn:lib' package-version='{version}'"), &format!("<xsl:variable name='v' select='\"{version}\"' visibility='public'/>"));
    let run = |range: &str| {
        let top = package("", &format!("<xsl:use-package name='urn:lib' {range}/><xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select='$v'/></xsl:template>"));
        run_packages(&top, &[&lib("1.0"), &lib("2.5"), &lib("2.0"), &lib("3.0-beta")], None)
    };
    // The highest version of those the range takes (3.0-beta comes before 3.0, and after 2.5).
    assert_eq!(run(""), "3.0-beta");
    assert_eq!(run("package-version='*'"), "3.0-beta");
    assert_eq!(run("package-version='to 2.9'"), "2.5");
    assert_eq!(run("package-version='to 3.0'"), "3.0-beta");
    assert_eq!(run("package-version='2.0'"), "2.0");
    assert_eq!(run("package-version='1.*'"), "1.0");
    assert_eq!(run("package-version='to 2.0'"), "2.0");
    assert_eq!(run("package-version='4.0+'"), "XTSE3000");
    // No range (xslt30-test use-package-291 to 294; package-200 expects XTSE3000 for one).
    assert_eq!(run("package-version='1.0 to'"), "XTSE0020");
    let none = package("", "<xsl:use-package name='urn:absent'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&none, &[&lib("1.0")], None), "XTSE3000");
    // A name and a version given beside the package count where its xsl:package has none.
    let bare = super::PackageSource {
        doc: crate::tree::parse_document(package("", "<xsl:variable name='v' select='\"bare\"' visibility='public'/>").as_bytes(), &crate::xml::ParseOptions::default()).expect("the package parses"),
        base_uri: String::new(),
        name: Some("urn:lib".to_owned()),
        version: Some("9.0".to_owned()),
    };
    let mut options = super::test_helpers::package_options(&[&lib("1.0")]);
    options.packages.push(bare);
    let top = package("", "<xsl:use-package name='urn:lib'/><xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select='$v'/></xsl:template>");
    let doc = crate::tree::parse_document(top.as_bytes(), &crate::xml::ParseOptions::default()).expect("the stylesheet parses");
    let compiled = super::compile(&doc, &options).expect("the stylesheet compiles");
    assert!(compiled.globals.iter().any(|g| g.name.local == "v"));
    // And the xsl:package's own name is the one it goes by.
    let named = super::PackageSource { name: Some("urn:other".to_owned()), ..super::test_helpers::package_options(&[&lib("1.0")]).packages.remove(0) };
    let options = super::CompileOptions { packages: vec![named], ..super::CompileOptions::default() };
    let other = package("", "<xsl:use-package name='urn:other'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    let doc = crate::tree::parse_document(other.as_bytes(), &crate::xml::ParseOptions::default()).expect("the stylesheet parses");
    assert_eq!(super::compile(&doc, &options).err().map(|e| e.code), Some("XTSE3000".to_owned()));
}

#[test]
fn a_package_does_not_use_itself() {
    let a = package("name='urn:a'", "<xsl:use-package name='urn:b'/>");
    let b = package("name='urn:b'", "<xsl:use-package name='urn:a'/>");
    let top = package("", "<xsl:use-package name='urn:a'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&top, &[&a, &b], None), "XTSE3005");
    // The top-level package, by its name.
    let me = package("name='urn:a'", "<xsl:use-package name='urn:b'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&me, &[&a, &b], None), "XTSE3005");
    let own = package("name='urn:lib'", "<xsl:use-package name='urn:lib'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&own, &[&library()], None), "XTSE3005");
}

#[test]
fn diamond_chain_is_limited() {
    // Each package uses the next one twice: 2^n instances for a chain of n.
    let link = |i: usize| {
        package(&format!("name='urn:p{i}'"), &format!("<xsl:use-package name='urn:p{}'/><xsl:use-package name='urn:p{}'/>", i + 1, i + 1))
    };
    let mut packages: Vec<String> = (0..12).map(link).collect();
    packages.push(package("name='urn:p12'", ""));
    let refs: Vec<&str> = packages.iter().map(String::as_str).collect();
    let top = package("", "<xsl:use-package name='urn:p0'/><xsl:template name='xsl:initial-template' visibility='public'><ok/></xsl:template>");
    assert_eq!(run_packages(&top, &refs, None), "KXLM0007");
    // A short one compiles: each use is an instance of its own.
    assert_eq!(run_packages(&top, &refs[8..], None).as_str(), "XTSE3000");
    let small = package("", "<xsl:use-package name='urn:p9'/><xsl:template name='xsl:initial-template' visibility='public'><ok/></xsl:template>");
    assert_eq!(run_packages(&small, &refs, None), "<ok/>");
    // One inside another, past the depth.
    let chain: Vec<String> = (0..70).map(|i| package(&format!("name='urn:c{i}'"), &format!("<xsl:use-package name='urn:c{}'/>", i + 1))).chain([package("name='urn:c70'", "")]).collect();
    let refs: Vec<&str> = chain.iter().map(String::as_str).collect();
    let deep = package("", "<xsl:use-package name='urn:c0'/><xsl:template name='xsl:initial-template' visibility='public'><ok/></xsl:template>");
    assert_eq!(run_packages(&deep, &refs, None), "KXLM0007");
    assert_eq!(run_packages(&deep.replace("urn:c0", "urn:c20"), &refs, None), "<ok/>");
}

#[test]
fn two_accepted_of_one_name_clash() {
    let other = package("name='urn:other'", "<xsl:variable name='v' select='1' visibility='public'/><xsl:variable name='w' select='2' visibility='public'/>");
    let top = |accepts: &str| {
        package("", &format!("<xsl:use-package name='urn:lib'/><xsl:use-package name='urn:other'>{accepts}</xsl:use-package>\
            <xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select='$v, $w'/></xsl:template>"))
    };
    assert_eq!(run_packages(&top(""), &[&library(), &other], None), "XTSE3050");
    assert_eq!(run_packages(&top("<xsl:accept component='variable' names='v' visibility='hidden'/>"), &[&library(), &other], None), "V 2");
    // The same package twice.
    let twice = package("", "<xsl:use-package name='urn:lib'/><xsl:use-package name='urn:lib'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&twice, &[&library()], None), "XTSE3050");
    // An accepted component and a declaration of the using package.
    let declared = package("", "<xsl:use-package name='urn:lib'/><xsl:variable name='v' select='0'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&declared, &[&library()], None), "XTSE3050");
    let mode = package("", "<xsl:use-package name='urn:lib'/><xsl:mode name='m'/><xsl:template name='xsl:initial-template' visibility='public'/>");
    assert_eq!(run_packages(&mode, &[&library()], None), "XTSE3050");
}

#[test]
fn use_package_is_in_the_principal_module() {
    let imported = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:use-package name='urn:lib'/></xsl:stylesheet>");
    let top = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:import href='lower.xsl'/><xsl:template name='xsl:initial-template'><ok/></xsl:template></xsl:stylesheet>");
    let mut options = super::test_helpers::module_options(&[("lower.xsl", &imported)]);
    options.packages = super::test_helpers::package_options(&[&library()]).packages;
    let doc = crate::tree::parse_document(top.as_bytes(), &crate::xml::ParseOptions::default()).expect("the stylesheet parses");
    assert_eq!(super::compile(&doc, &options).err().map(|e| e.code), Some("XTSE3008".to_owned()));
    // In an xsl:stylesheet (an implicit package) it is as in a package.
    let sheet = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'><xsl:use-package name='urn:lib'/><xsl:template name='xsl:initial-template'><xsl:value-of select='$v'/></xsl:template></xsl:stylesheet>");
    assert_eq!(run_packages(&sheet, &[&library()], None), "V");
}

#[test]
fn a_library_has_no_global_context_item() {
    let lib = |body: &str| package("name='urn:lib'", body);
    let top = "<xsl:use-package name='urn:lib'/><xsl:variable name='own' select='name(/*)'/>\
        <xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select='$own, $v'/></xsl:template>";
    let run = |body: &str| run_packages(&package("", top), &[&lib(body)], Some("<a/>"));
    assert_eq!(run("<xsl:variable name='v' select='1' visibility='public'/>"), "a 1");
    assert_eq!(run("<xsl:variable name='v' select='name(/*)' visibility='public'/>"), "XPDY0002");
    assert_eq!(run("<xsl:variable name='v' select='.' visibility='public'/>"), "XPDY0002");
    // The declaration is ignored in a library, unless it requires the item.
    assert_eq!(run("<xsl:global-context-item use='optional'/><xsl:variable name='v' select='1' visibility='public'/>"), "a 1");
    assert_eq!(run("<xsl:global-context-item use='absent'/><xsl:variable name='v' select='1' visibility='public'/>"), "a 1");
    assert_eq!(run("<xsl:global-context-item use='required'/><xsl:variable name='v' select='1' visibility='public'/>"), "XTTE0590");
}

#[test]
fn a_parameter_of_a_library_is_supplied() {
    let lib = package("name='urn:lib'", "<xsl:param name='p' select='\"default\"'/><xsl:variable name='v' select='$p' visibility='public'/>");
    let top = package("", "<xsl:use-package name='urn:lib'/><xsl:template name='xsl:initial-template' visibility='public'><xsl:value-of select='$v'/></xsl:template>");
    assert_eq!(run_packages(&top, &[&lib], None), "default");
    let given = run_packages_configured(&top, &[&lib], None, |t| {
        t.params = vec![(name("p"), vec![crate::xdm::item::Item::Atomic(crate::xdm::item::Atomic::from_string("given", crate::xdm::types::Type::String))])];
    });
    assert_eq!(given, "given");
}

#[test]
fn the_unnamed_mode_is_each_package_s_own() {
    let lib = package(
        "name='urn:lib'",
        "<xsl:mode/><xsl:template match='b'>lib-b</xsl:template><xsl:template match='c'>lib-c</xsl:template>\
         <xsl:template name='walk' visibility='public'><xsl:param name='nodes'/><xsl:apply-templates select='$nodes'/></xsl:template>",
    );
    let top = package(
        "",
        "<xsl:use-package name='urn:lib'/><xsl:mode/><xsl:template match='b'>top-b</xsl:template>\
         <xsl:template match='/'><xsl:apply-templates select='a/*'/>|<xsl:call-template name='walk'><xsl:with-param name='nodes' select='a/*'/></xsl:call-template></xsl:template>",
    );
    assert_eq!(run_packages(&top, &[&lib], Some("<a><b/><c/></a>")), "top-b|lib-blib-c");
}
