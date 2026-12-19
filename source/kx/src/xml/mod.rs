//! Reading XML: the encoding worked out (XML 1.0 Appendix F), XML 1.0 and 1.1, Namespaces in XML, the DTD's
//! entities and attribute defaults, external entities through a resolver. Never recursive: an element's depth
//! costs heap, not stack.

pub mod decoder;
pub mod dtd;
pub mod parser;
pub mod pull;
pub mod receiver;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_dtd;
#[cfg(test)]
mod tests_external;
#[cfg(test)]
mod tests_pull;

use std::sync::Arc;

pub use decoder::decode_xml_bytes;
pub use dtd::{DtdInfo, UnparsedEntity};
pub use parser::{XmlPull, parse_xml, parse_xml_bytes, parse_xml_reader};
pub use pull::{OwnedName, XmlEvent};
pub use receiver::{ATTR_IS_ID, ATTR_IS_IDREFS, Name, NamespaceDecl, Receiver};

pub const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
pub const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

/// Turns a whole document in a named encoding into UTF-8; nothing when it does not know the encoding or the
/// bytes are not valid in it. UTF-8, UTF-16, ISO-8859-1 and US-ASCII never reach it.
pub type DecodeHook = Arc<dyn Fn(&str, &[u8]) -> Option<String> + Send + Sync>;

/// What an EntityResolver did with a system identifier.
#[derive(Debug)]
pub enum Fetched {
    /// The bytes, and the resolved URI (the base for the entity's own relative references).
    Read { bytes: Vec<u8>, resolved_uri: String },
    /// It does not read this kind of identifier (not a file, say): why.
    Refused(String),
    /// It should have been readable and was not (a missing file, say): why.
    Failed(String),
}

/// Fetches an external entity or DTD: `system_id` as written, `base_uri` the URI of the entity it was declared in.
/// The parser does not read an external DTD subset, or an external parameter entity between declarations, that is
/// refused (as without a resolver); every other refusal and every failure is an error (XML-IO).
pub trait EntityResolver: Send + Sync {
    fn fetch(&self, system_id: &str, base_uri: &str) -> Fetched;

    /// A document read as a stream: what fetch gives, as a reader; a resolver that can reads it as it is taken, so
    /// that it is not held whole.
    fn open(&self, system_id: &str, base_uri: &str) -> Opened {
        match self.fetch(system_id, base_uri) {
            Fetched::Read { bytes, resolved_uri } => Opened::Read { reader: Box::new(std::io::Cursor::new(bytes)), resolved_uri },
            Fetched::Refused(why) => Opened::Refused(why),
            Fetched::Failed(why) => Opened::Failed(why),
        }
    }
}

/// What EntityResolver::open did with a system identifier: as Fetched, with a reader for the bytes.
pub enum Opened {
    Read { reader: Box<dyn std::io::Read + Send>, resolved_uri: String },
    Refused(String),
    Failed(String),
}

/// ParseOptions::stop.
pub type StopHook = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
pub struct ParseOptions {
    pub base_uri: String,
    /// For encodings other than UTF-8, UTF-16, ISO-8859-1 and US-ASCII; without it they are refused (XML-ENC).
    pub decoder: Option<DecodeHook>,
    /// For the external DTD subset, external parameter entities and external general entities. Without it none of
    /// them is read (a reference to an entity they might declare is an error that says so).
    pub resolver: Option<Arc<dyn EntityResolver>>,
    /// With a resolver: read the external DTD subset (the internal subset still comes first and wins).
    pub load_external_dtd: bool,
    /// The most characters entity references may expand to in one document (XML-LIMIT beyond it).
    pub max_entity_expansion: u64,
    /// White space in element content (Receiver::element_content_whitespace) is delivered as characters: for a
    /// copy of the document as it is written, where the data model's tree leaves it out.
    pub keep_element_content_whitespace: bool,
    /// Each element's line in the document is given before it (Receiver::element_line): for a document whose errors
    /// are to name their lines, a stylesheet module.
    pub element_lines: bool,
    /// Asked now and then while a document is read (every few thousand elements, every few tens of thousands of
    /// characters of one text): when it answers true the reading ends with the error KXLM0002. For a host's
    /// cancel flag and time limit.
    pub stop: Option<StopHook>,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self { base_uri: String::new(), decoder: None, resolver: None, load_external_dtd: true, max_entity_expansion: 10_000_000, keep_element_content_whitespace: false, element_lines: false, stop: None }
    }
}
