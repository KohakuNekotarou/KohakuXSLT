//! The principal result as events: its shape, the events in document order, and that neither recurses.

use super::events::{Shape, emit, shape};
use super::{SourceInput, StylesheetSource, TransformRequest, XPathRequest, transform, xpath};
use crate::core::error::XPathError;
use crate::tree::{NodeRef, TreeBuilder};
use crate::xdm::item::{Item, Sequence};
use crate::xml::{Name, NamespaceDecl, Receiver};

/// Every event as a short text, one after another.
#[derive(Default)]
struct Log(Vec<String>);

fn qname(name: &Name<'_>) -> String {
    let prefixed = if name.prefix.is_empty() { name.local.to_owned() } else { format!("{}:{}", name.prefix, name.local) };
    if name.uri.is_empty() { prefixed } else { format!("{prefixed}{{{}}}", name.uri) }
}

impl Receiver for Log {
    fn start_document(&mut self, _base_uri: &str) {
        self.0.push("start-document".to_owned());
    }
    fn end_document(&mut self) {
        self.0.push("end-document".to_owned());
    }
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        self.0.push(format!("<{}", qname(&name)));
        for d in declared_here {
            self.0.push(format!("xmlns:{}={}", d.prefix, d.uri));
        }
    }
    fn attribute(&mut self, name: Name<'_>, value: &str, _flags: u8) {
        self.0.push(format!("@{}={value}", qname(&name)));
    }
    fn end_start_tag(&mut self) {
        self.0.push(">".to_owned());
    }
    fn end_element(&mut self) {
        self.0.push("/".to_owned());
    }
    fn characters(&mut self, text: &str) {
        self.0.push(format!("'{text}'"));
    }
    fn comment(&mut self, text: &str) {
        self.0.push(format!("<!--{text}-->"));
    }
    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.0.push(format!("<?{target} {data}?>"));
    }
}

/// The principal result of a stylesheet whose initial template holds body, with declarations beside it.
fn principal(declarations: &str, body: &str) -> Sequence {
    let text = format!(
        r#"<xsl:stylesheet version="3.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:xs="http://www.w3.org/2001/XMLSchema" exclude-result-prefixes="xs">{declarations}<xsl:template name="xsl:initial-template">{body}</xsl:template></xsl:stylesheet>"#
    );
    let dir = std::env::temp_dir().join(format!("kx-job-events-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder is made");
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = dir.join(format!("{}.xsl", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(&file, text).expect("the file is written");
    let request = TransformRequest::new(StylesheetSource::File(file.to_string_lossy().into_owned()));
    transform(&request).unwrap_or_else(|e| panic!("{}", e.text)).principal
}

fn events(items: &[Item]) -> Result<String, XPathError> {
    let mut log = Log::default();
    emit(items, &mut log, &mut || Ok(()))?;
    Ok(log.0.join(" "))
}

const AID: &str = "http://ns.adobe.com/AdobeInDesign/4.0/";

#[test]
fn events_come_in_document_order() {
    let body = format!(
        r#"<xsl:comment>before</xsl:comment><Root xmlns:aid="{AID}"><p aid:pstyle="Body" n="1">text<b/></p><xsl:processing-instruction name="pi">data</xsl:processing-instruction><xsl:comment>in</xsl:comment><e xmlns="urn:e"/></Root><xsl:processing-instruction name="after">x</xsl:processing-instruction>"#
    );
    let result = principal("", &body);
    assert_eq!(shape(&result), Shape::OneElement);
    let expected = format!(
        "<!--before--> <Root xmlns:aid={AID} > <p @aid:pstyle{{{AID}}}=Body @n=1 > 'text' <b > / / <?pi data?> <!--in--> <e{{urn:e}} xmlns:=urn:e > / / <?after x?>"
    );
    // The document node itself is no event: what holds the nodes is the receiver's business.
    assert_eq!(events(&result).expect("a tree has events"), expected);
}

#[test]
fn the_shape_of_a_result() {
    assert_eq!(shape(&[]), Shape::Empty);
    assert_eq!(shape(&principal("", "")), Shape::Empty);
    assert_eq!(shape(&principal("", "<xsl:comment>only</xsl:comment>")), Shape::Empty);
    assert_eq!(shape(&principal("", "<r/>")), Shape::OneElement);
    // White space beside the root is what a document may have there.
    assert_eq!(shape(&principal("", "<xsl:text>&#10;</xsl:text><r/><xsl:text> </xsl:text><xsl:comment>c</xsl:comment>")), Shape::OneElement);
    assert_eq!(shape(&principal("", "just text")), Shape::TextAtTop);
    assert_eq!(shape(&principal("", "<r/>and text")), Shape::TextAtTop);
    assert_eq!(shape(&principal("", "<a/><b/>")), Shape::ManyElements);
    // Not built into a tree: the nodes of the sequence are looked at as a document's children would be.
    let apart = r#"<xsl:output build-tree="no"/>"#;
    assert_eq!(shape(&principal(apart, "<r/>")), Shape::OneElement);
    assert_eq!(shape(&principal(apart, "<a/><b/>")), Shape::ManyElements);
    // An item that is no node of a tree.
    let json = r#"<xsl:output method="json" build-tree="no"/>"#;
    let map = principal(json, r#"<xsl:sequence select="map{'a': 1}"/>"#);
    assert_eq!(shape(&map), Shape::NotATree);
    assert_eq!(events(&map).expect_err("a map has no events").code, "KXIO0003");
    let text = r#"<xsl:output method="text" build-tree="no"/>"#;
    assert_eq!(shape(&principal(text, r#"<xsl:sequence select="1, 2"/>"#)), Shape::NotATree);
    // An attribute on its own (no transformation's result can be serialized with one: an expression's value).
    let mut request = XPathRequest::new("/r/@a");
    request.source = Some(SourceInput::Bytes { bytes: std::sync::Arc::from(&b"<r a='1'/>"[..]), base_uri: String::new() });
    let attribute = xpath(&request).unwrap_or_else(|e| panic!("{}", e.text)).value;
    assert_eq!(shape(&attribute), Shape::NotATree);
    assert_eq!(events(&attribute).expect_err("an attribute alone has no events").code, "KXIO0003");
}

#[test]
fn an_element_alone_brings_its_namespaces() {
    // Not built into a tree: the element is given with the namespaces in scope on it.
    let result = principal(r#"<xsl:output build-tree="no"/>"#, &format!(r#"<Root xmlns:aid="{AID}"><p aid:pstyle="Body"/></Root>"#));
    assert_eq!(events(&result).expect("it has events"), format!("<Root xmlns:aid={AID} > <p @aid:pstyle{{{AID}}}=Body > / /"));
}

#[test]
fn the_tick_ends_the_events() {
    let result = principal("", "<r><a/><b/><c/></r>");
    let mut log = Log::default();
    let mut left = 2;
    let stopped = emit(&result, &mut log, &mut || {
        left -= 1;
        if left < 0 { Err(XPathError::new("KXLM0002", "stopped")) } else { Ok(()) }
    });
    assert_eq!(stopped.expect_err("it stops").code, "KXLM0002");
}

#[test]
fn a_deep_result_does_not_recurse() {
    const DEPTH: usize = 100_000;
    let mut builder = TreeBuilder::default();
    builder.start_document("");
    for _ in 0..DEPTH {
        builder.start_element(Name { prefix: "", uri: "", local: "e" }, &[]);
        builder.end_start_tag();
    }
    for _ in 0..DEPTH {
        builder.end_element();
    }
    builder.end_document();
    let doc = builder.take().expect("the document is built");
    let result = vec![Item::Node(NodeRef::root(&doc))];
    let walked = std::thread::Builder::new()
        .stack_size(512 << 10)
        .spawn(move || {
            let mut log = Log::default();
            let shape = shape(&result);
            emit(&result, &mut log, &mut || Ok(())).expect("it has events");
            (shape, log.0.len())
        })
        .expect("the thread starts")
        .join()
        .expect("it does not overflow its stack");
    // A start, the end of its start tag and an end for each element.
    assert_eq!(walked, (Shape::OneElement, DEPTH * 3));
}
