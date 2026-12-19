//! Output declarations: the serialization parameters they make, and their errors.

use std::sync::Arc;

use crate::serialize::params::Method;
use crate::tree::builder::parse_document_at;
use crate::xml::ParseOptions;
use crate::xpath::resources::{Resources, TextResource};
use crate::xpath::{StaticContext, compile_xquery};

const OUTPUT: &str = "declare namespace output = 'http://www.w3.org/2010/xslt-xquery-serialization';";

/// The query's output declarations as parameters, or its error's code; a parameter document of the text at
/// file:///q/p.xml when there is one.
fn declared(prolog: &str, parameters: Option<&str>) -> Result<crate::serialize::SerializationParams, String> {
    let mut resources = Resources::none();
    if let Some(text) = parameters {
        let doc = parse_document_at(text.as_bytes(), &ParseOptions::default(), "file:///q/p.xml").expect("it is well-formed");
        resources.documents.insert("file:///q/p.xml".to_owned(), doc);
    }
    let sc = StaticContext { base_uri: "file:///q/main.xq".to_owned(), ..StaticContext::default() };
    match compile_xquery(&format!("{OUTPUT} {prolog} 1"), &sc, &Arc::new(resources)) {
        Ok(compiled) => Ok(compiled.output().cloned().expect("a main module has its output")),
        Err(e) => Err(e.code),
    }
}

fn code(prolog: &str, parameters: Option<&str>) -> String {
    declared(prolog, parameters).err().unwrap_or_default()
}

#[test]
fn declarations_make_parameters() {
    let none = declared("", None).unwrap();
    assert_eq!((none.method, none.omit_xml_declaration, none.indent), (Method::Xml, false, false));
    let p = declared("declare option output:method 'text'; declare option output:item-separator '|'; declare option output:indent 'yes';", None).unwrap();
    assert_eq!((p.method, p.item_separator.as_deref(), p.indent), (Method::Text, Some("|"), true));
    // The parameter document first, the declarations over it.
    let doc = "<output:serialization-parameters xmlns:output='http://www.w3.org/2010/xslt-xquery-serialization'>\
               <output:method value='text'/><output:indent value='yes'/></output:serialization-parameters>";
    let p = declared("declare option output:parameter-document 'p.xml'; declare option output:indent 'no';", Some(doc)).unwrap();
    assert_eq!((p.method, p.indent), (Method::Text, false));
}

#[test]
fn declarations_that_are_wrong() {
    assert_eq!(code("declare option output:indent 'maybe';", None), "SEPM0016");
    assert_eq!(code("declare option output:method 'none';", None), "SEPM0016");
    assert_eq!(code("declare option output:indent 'yes'; declare option output:indent 'no';", None), "XQST0110");
    assert_eq!(code("declare option output:colour 'red';", None), "XQST0109");
    assert_eq!(code("declare option output:parameter-document 'none.xml';", None), "XQST0119");
    assert_eq!(code("declare option output:parameter-document 'p.xml';", Some("<output:serialization-parameters xmlns:output='http://www.w3.org/2010/xslt-xquery-serialization'><output:indent value='maybe'/></output:serialization-parameters>")), "XQST0115");
    // In a library module.
    let mut resources = Resources::none();
    let library = format!("module namespace m = 'urn:m'; {OUTPUT} declare option output:indent 'yes';");
    resources.texts.insert("file:///q/m.xq".to_owned(), TextResource { bytes: library.into_bytes(), ..TextResource::default() });
    let sc = StaticContext { base_uri: "file:///q/main.xq".to_owned(), ..StaticContext::default() };
    let e = compile_xquery("import module namespace m = 'urn:m' at 'm.xq'; 1", &sc, &Arc::new(resources)).err().map(|e| e.code);
    assert_eq!(e.as_deref(), Some("XQST0108"));
}
