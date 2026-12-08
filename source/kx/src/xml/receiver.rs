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
    /// Before start_element, when ParseOptions::element_lines asks for it: the line of the document (1-based) the
    /// element's start tag begins in; for an element an entity's replacement text holds, the line of the reference
    /// in the document.
    fn element_line(&mut self, _line: u32) {}
    /// `declared_here`: the namespace declarations written on this element's start tag.
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]);
    /// After start_element, before the element's attributes, for an element whose start tag is in another external
    /// entity than its parent's: the entity's URI, the element's base URI but for an xml:base attribute.
    fn entity_base(&mut self, _uri: &str) {}
    /// Every attribute of the element comes between start_element and end_start_tag.
    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8);
    fn end_start_tag(&mut self);
    fn end_element(&mut self);
    fn characters(&mut self, text: &str);
    /// White space in the content of an element its DTD declares to hold elements only (XML 1.0 section 2.10): a
    /// whole run of character data between two pieces of markup. The data model's tree has no text node for it
    /// (XDM 3.1 section 6.7.3); to any other receiver it is characters.
    fn element_content_whitespace(&mut self, text: &str) {
        self.characters(text);
    }
    /// Characters whose output escaping is disabled (XSLT 3.0 section 26.2): a writer that escapes writes them as they
    /// are; to any other receiver they are characters.
    fn characters_unescaped(&mut self, text: &str) {
        self.characters(text);
    }
    fn comment(&mut self, text: &str);
    fn processing_instruction(&mut self, target: &str, data: &str);
    /// After processing_instruction, for one written in another external entity than its parent's start tag: the
    /// entity's URI, the processing instruction's base URI (XDM 3.1 section 6.5.3).
    fn instruction_entity_base(&mut self, _uri: &str) {}
}
