//! A document's events as values, for reading a document one event at a time (parser::XmlPull).

use std::collections::VecDeque;
use std::rc::Rc;

use super::receiver::{Name, NamespaceDecl, Receiver};

/// An element's or attribute's name, owned (shared between the events of one reading).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedName {
    pub prefix: Rc<str>,
    pub uri: Rc<str>,
    pub local: Rc<str>,
}

impl OwnedName {
    fn of(name: Name<'_>) -> Self {
        Self { prefix: Rc::from(name.prefix), uri: Rc::from(name.uri), local: Rc::from(name.local) }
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

/// The names an EventQueue keeps to give out again.
const NAMES_KEPT: usize = 32;

/// A queue of events that is a receiver: each call becomes an event at its end. The names last given out are kept,
/// so that a name seen again costs no new strings.
#[derive(Default)]
pub(crate) struct EventQueue {
    pub(crate) events: VecDeque<XmlEvent>,
    names: Vec<OwnedName>,
    /// Strings of events given back (recycle), emptied, for the next events' characters.
    spare: Vec<String>,
}

/// The most strings an EventQueue keeps for reuse, and the largest it keeps.
const SPARE_STRINGS: usize = 16;
const SPARE_BYTES: usize = 1 << 16;

impl EventQueue {
    fn push_back(&mut self, event: XmlEvent) {
        self.events.push_back(event);
    }

    pub(crate) fn recycle(&mut self, mut text: String) {
        if self.spare.len() < SPARE_STRINGS && text.capacity() <= SPARE_BYTES && text.capacity() > 0 {
            text.clear();
            self.spare.push(text);
        }
    }

    /// text as a string of an event, in a spare string's room when there is one.
    fn text(&mut self, text: &str) -> String {
        match self.spare.pop() {
            Some(mut s) => {
                s.push_str(text);
                s
            }
            None => text.to_owned(),
        }
    }

    fn name(&mut self, name: Name<'_>) -> OwnedName {
        if let Some(at) = self.names.iter().position(|n| *n.local == *name.local && *n.uri == *name.uri && *n.prefix == *name.prefix) {
            return self.names[at].clone();
        }
        let owned = OwnedName::of(name);
        if self.names.len() == NAMES_KEPT {
            self.names.remove(0);
        }
        self.names.push(owned.clone());
        owned
    }
}

/// The Receiver of a queue of events: each call becomes an event at its end, its names made by `$name` and its
/// attribute values and characters by `$text`.
macro_rules! queue_receiver {
    ($queue:ty, $name:expr, $text:expr) => {
        impl Receiver for $queue {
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
                let name = $name(self, name);
                self.push_back(XmlEvent::StartElement { name, declared_here: declared_here.to_vec() });
            }
            fn entity_base(&mut self, uri: &str) {
                self.push_back(XmlEvent::EntityBase(uri.to_owned()));
            }
            fn attribute(&mut self, name: Name<'_>, value: &str, flags: u8) {
                let name = $name(self, name);
                let value = $text(self, value);
                self.push_back(XmlEvent::Attribute { name, value, flags });
            }
            fn end_start_tag(&mut self) {
                self.push_back(XmlEvent::EndStartTag);
            }
            fn end_element(&mut self) {
                self.push_back(XmlEvent::EndElement);
            }
            fn characters(&mut self, text: &str) {
                let text = $text(self, text);
                self.push_back(XmlEvent::Characters(text));
            }
            fn element_content_whitespace(&mut self, text: &str) {
                let text = $text(self, text);
                self.push_back(XmlEvent::ElementContentWhitespace(text));
            }
            fn characters_unescaped(&mut self, text: &str) {
                let text = $text(self, text);
                self.push_back(XmlEvent::CharactersUnescaped(text));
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
    };
}

queue_receiver!(EventQueue, EventQueue::name, EventQueue::text);
queue_receiver!(VecDeque<XmlEvent>, fresh_name, fresh_text);

/// Characters owned anew, for a plain queue.
fn fresh_text(_: &mut VecDeque<XmlEvent>, text: &str) -> String {
    text.to_owned()
}

/// A name owned anew, for a plain queue.
fn fresh_name(_: &mut VecDeque<XmlEvent>, name: Name<'_>) -> OwnedName {
    OwnedName::of(name)
}
