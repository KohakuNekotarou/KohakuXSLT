//! The events a parsed document (or, later, a transformation's result) is delivered as.

/// An element's or attribute's name: its prefix as written, its namespace URI ("" for none) and its local name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name<'a> {
    pub prefix: &'a str,
    pub uri: &'a str,
    pub local: &'a str,
}

/// A namespace declaration written on a start tag: prefix "" declares the default namespace; uri "" undeclares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamespaceDecl {
    pub prefix: String,
    pub uri: String,
}

/// Attribute flags, from the DTD (and xml:id).
pub const ATTR_IS_ID: u8 = 1;
pub const ATTR_IS_IDREFS: u8 = 2;

pub trait Receiver {
    fn start_document(&mut self, base_uri: &str);
    fn end_document(&mut self);
    /// `declared_here`: the namespace declarations written on this element's start tag.
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]);
    /// Every attribute of the element comes between start_element and end_start_tag.
    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8);
    fn end_start_tag(&mut self);
    fn end_element(&mut self);
    fn characters(&mut self, text: &str);
    /// Characters whose output escaping is disabled (XSLT 3.0 section 26.2): a writer that escapes writes them as they
    /// are; to any other receiver they are characters.
    fn characters_unescaped(&mut self, text: &str) {
        self.characters(text);
    }
    fn comment(&mut self, text: &str);
    fn processing_instruction(&mut self, target: &str, data: &str);
}
