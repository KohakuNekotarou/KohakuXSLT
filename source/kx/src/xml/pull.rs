//! A document's events as values, for reading a document one event at a time (parser::XmlPull).

use std::collections::VecDeque;

use super::receiver::{Name, NamespaceDecl, Receiver};

/// An element's or attribute's name, owned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedName {
    pub prefix: String,
    pub uri: String,
    pub local: String,
}

impl OwnedName {
    fn of(name: Name<'_>) -> Self {
        Self { prefix: name.prefix.to_owned(), uri: name.uri.to_owned(), local: name.local.to_owned() }
    }

    pub fn as_name(&self) -> Name<'_> {
        Name { prefix: &self.prefix, uri: &self.uri, local: &self.local }
    }
}

/// One call of a Receiver, as a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XmlEvent {
    StartDocument { base_uri: String },
    EndDocument,
    ElementLine(u32),
    StartElement { name: OwnedName, declared_here: Vec<NamespaceDecl> },
    EntityBase(String),
    Attribute { name: OwnedName, value: String, flags: u8 },
    EndStartTag,
    EndElement,
    Characters(String),
    ElementContentWhitespace(String),
    CharactersUnescaped(String),
    Comment(String),
    ProcessingInstruction { target: String, data: String },
    InstructionEntityBase(String),
}

impl XmlEvent {
    /// Makes the Receiver call this event stands for.
    pub fn deliver(&self, out: &mut dyn Receiver) {
        match self {
            Self::StartDocument { base_uri } => out.start_document(base_uri),
            Self::EndDocument => out.end_document(),
            Self::ElementLine(line) => out.element_line(*line),
            Self::StartElement { name, declared_here } => out.start_element(name.as_name(), declared_here),
            Self::EntityBase(uri) => out.entity_base(uri),
            Self::Attribute { name, value, flags } => out.attribute(name.as_name(), value, *flags),
            Self::EndStartTag => out.end_start_tag(),
            Self::EndElement => out.end_element(),
            Self::Characters(text) => out.characters(text),
            Self::ElementContentWhitespace(text) => out.element_content_whitespace(text),
            Self::CharactersUnescaped(text) => out.characters_unescaped(text),
            Self::Comment(text) => out.comment(text),
            Self::ProcessingInstruction { target, data } => out.processing_instruction(target, data),
            Self::InstructionEntityBase(uri) => out.instruction_entity_base(uri),
        }
    }
}

/// A queue of events is a receiver: each call becomes an event at its end.
impl Receiver for VecDeque<XmlEvent> {
    fn start_document(&mut self, base_uri: &str) {
        self.push_back(XmlEvent::StartDocument { base_uri: base_uri.to_owned() });
    }
    fn end_document(&mut self) {
        self.push_back(XmlEvent::EndDocument);
    }
    fn element_line(&mut self, line: u32) {
        self.push_back(XmlEvent::ElementLine(line));
    }
    fn start_element(&mut self, name: Name<'_>, declared_here: &[NamespaceDecl]) {
        self.push_back(XmlEvent::StartElement { name: OwnedName::of(name), declared_here: declared_here.to_vec() });
    }
    fn entity_base(&mut self, uri: &str) {
        self.push_back(XmlEvent::EntityBase(uri.to_owned()));
    }
    fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
        self.push_back(XmlEvent::Attribute { name: OwnedName::of(name), value: value.to_owned(), flags });
    }
    fn end_start_tag(&mut self) {
        self.push_back(XmlEvent::EndStartTag);
    }
    fn end_element(&mut self) {
        self.push_back(XmlEvent::EndElement);
    }
    fn characters(&mut self, text: &str) {
        self.push_back(XmlEvent::Characters(text.to_owned()));
    }
    fn element_content_whitespace(&mut self, text: &str) {
        self.push_back(XmlEvent::ElementContentWhitespace(text.to_owned()));
    }
    fn characters_unescaped(&mut self, text: &str) {
        self.push_back(XmlEvent::CharactersUnescaped(text.to_owned()));
    }
    fn comment(&mut self, text: &str) {
        self.push_back(XmlEvent::Comment(text.to_owned()));
    }
    fn processing_instruction(&mut self, target: &str, data: &str) {
        self.push_back(XmlEvent::ProcessingInstruction { target: target.to_owned(), data: data.to_owned() });
    }
    fn instruction_entity_base(&mut self, uri: &str) {
        self.push_back(XmlEvent::InstructionEntityBase(uri.to_owned()));
    }
}
