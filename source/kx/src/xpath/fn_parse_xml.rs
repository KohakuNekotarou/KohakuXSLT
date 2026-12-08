//! fn:parse-xml and fn:parse-xml-fragment (F&O 3.1 sections 14.7.1, 14.7.2): XML in a string parsed into a new
//! tree whose base URI is the static base URI and which has no document URI; FODC0006 for what is not well-formed.
//! The string is read as it is (an XML declaration's encoding means nothing); DTDs and external entities are read
//! through the dynamic context's resources, as fn:doc reads documents.

use super::context::FN_NAMESPACE;
use super::functions::{CallContext, FunctionLibrary, define, optional_atomic};
use super::text_decode::is_encoding_name;
use crate::core::error::{XPathError, XmlError};
use crate::tree::{NodeRef, TreeBuilder};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xml::{Name, NamespaceDecl, ParseOptions, Receiver, parse_xml};

type Args = [Sequence];

fn text(arg: &[Item]) -> Option<&str> {
    optional_atomic(arg).and_then(Atomic::as_str)
}

fn options(call: &CallContext<'_>) -> ParseOptions {
    let resources = &call.dynamic.resources;
    ParseOptions { base_uri: call.site.base_uri.clone(), decoder: resources.decoder.clone(), resolver: resources.resolver.clone(), stop: call.dynamic.stop_hook(), ..ParseOptions::default() }
}

fn not_well_formed(e: &XmlError) -> XPathError {
    XPathError::new("FODC0006", e.describe())
}

/// The error of a reading that failed: why the scope stopped it when it did (KXLM0002, KXLM0003), else FODC0006.
fn failed(call: &mut CallContext<'_>, e: &XmlError) -> XPathError {
    match call.dynamic.check_stopped() {
        Err(stopped) => stopped,
        Ok(()) => not_well_formed(e),
    }
}

/// The tree built, counted as made (KXLM0003).
fn document_of(call: &CallContext<'_>, builder: TreeBuilder) -> Result<Sequence, XPathError> {
    let doc = builder.take().map_err(|e| not_well_formed(&e))?;
    call.dynamic.charge(doc.bytes())?;
    Ok(vec![Item::Node(NodeRef::root(&doc))])
}

fn parse_xml_value(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(xml) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    let mut builder = TreeBuilder::default();
    let info = parse_xml(xml, &options(call), &mut builder).map_err(|e| failed(call, &e))?;
    builder.set_dtd_info(info);
    document_of(call, builder)
}

/// The element a fragment is parsed inside, which the tree never sees. Content that closes it early leaves a
/// second root element or an unmatched end tag behind, and fails as not well-formed.
const WRAPPER: &str = "kxfragment";

/// The events of a document whose one element is WRAPPER, passed on without it: its children become the
/// document node's.
struct Unwrapped<'a> {
    inner: &'a mut TreeBuilder,
    /// Elements open, WRAPPER among them.
    depth: u32,
}

impl Receiver for Unwrapped<'_> {
    fn start_document(&mut self, base_uri: &str) {
        self.inner.start_document(base_uri);
    }
    fn end_document(&mut self) {
        self.inner.end_document();
    }
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        self.depth += 1;
        if self.depth > 1 {
            self.inner.start_element(name, declared_here);
        }
    }
    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        if self.depth > 1 {
            self.inner.attribute(name, value, flags);
        }
    }
    fn end_start_tag(&mut self) {
        if self.depth > 1 {
            self.inner.end_start_tag();
        }
    }
    fn end_element(&mut self) {
        if self.depth > 1 {
            self.inner.end_element();
        }
        self.depth = self.depth.saturating_sub(1);
    }
    fn characters(&mut self, text: &str) {
        self.inner.characters(text);
    }
    fn comment(&mut self, text: &str) {
        self.inner.comment(text);
    }
    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.inner.processing_instruction(target, data);
    }
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// The pseudo-attributes of an XML or text declaration's inside: (name, value), in order; why not.
fn pseudo_attributes(mut inside: &str) -> Result<Vec<(&str, &str)>, String> {
    let mut found = Vec::new();
    loop {
        let rest = inside.trim_start_matches(is_space);
        if rest.is_empty() {
            return Ok(found);
        }
        if rest.len() == inside.len() {
            return Err("its pseudo-attributes are not separated by white space".into());
        }
        let equals = rest.find('=').ok_or("a pseudo-attribute has no '='")?;
        let name = rest[..equals].trim_end_matches(is_space);
        let after = rest[equals + 1..].trim_start_matches(is_space);
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\'')).ok_or("a pseudo-attribute's value is not quoted")?;
        let close = after[1..].find(quote).ok_or("a pseudo-attribute's value is not closed")?;
        found.push((name, &after[1..=close]));
        inside = &after[close + 2..];
    }
}

/// An external parsed entity's text after its text declaration, when it has one (XML 1.0 production 77: '<?xml'
/// VersionInfo? EncodingDecl S? '?>' - the encoding declaration is not optional); why it is not one.
fn after_text_declaration(entity: &str) -> Result<&str, String> {
    let Some(rest) = entity.strip_prefix("<?xml") else {
        return Ok(entity);
    };
    if !(rest.starts_with(is_space) || rest.starts_with("?>")) {
        return Ok(entity); // a processing instruction: <?xml-stylesheet ...?>
    }
    let why = |w: &str| format!("the text declaration is not one: {w}");
    let end = rest.find("?>").ok_or_else(|| why("it has no '?>'"))?;
    let attributes = pseudo_attributes(&rest[..end]).map_err(|w| why(&w))?;
    let version_ok = |v: &str| v.strip_prefix("1.").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    match attributes.as_slice() {
        [("version", v), ("encoding", e)] if version_ok(v) && is_encoding_name(e) => {}
        [("encoding", e)] if is_encoding_name(e) => {}
        _ => return Err(why("it must be [version] encoding, with an encoding name")),
    }
    Ok(&rest[end + 2..])
}

/// fn:parse-xml-fragment: an external general parsed entity (its text declaration checked and set aside) parsed as
/// the content of WRAPPER, which Unwrapped then leaves out.
fn parse_xml_fragment_value(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(entity) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    let content = after_text_declaration(entity).map_err(|why| XPathError::new("FODC0006", why))?;
    let wrapped = format!("<{WRAPPER}>{content}</{WRAPPER}>");
    let mut builder = TreeBuilder::default();
    let mut unwrapped = Unwrapped { inner: &mut builder, depth: 0 };
    parse_xml(&wrapped, &options(call), &mut unwrapped).map_err(|e| failed(call, &e))?;
    document_of(call, builder)
}

pub fn register_parse_xml_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "parse-xml", &["xs:string?"], |call, a| parse_xml_value(call, a));
    define(lib, fn_, "parse-xml-fragment", &["xs:string?"], |call, a| parse_xml_fragment_value(call, a));
}
