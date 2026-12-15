//! What a dynamic context may read by URI (XPath 3.1 section 2.1.2: available documents, available text resources,
//! available collections, environment variables), lent by the host. By default only files are read, under the
//! rules external entities follow (host::FileEntityResolver: no other scheme, no device, another machine's share only
//! for a document from there, at most 64 MB); none() reads nothing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::host::{FileEntityResolver, MAX_ENTITY_FILE_BYTES};
use crate::tree::{Document, parse_document_at};
use crate::xml::{Name, NamespaceDecl, Receiver, parse_xml_bytes};
use crate::xdm::item::Sequence;
use crate::xml::{DecodeHook, EntityResolver, Fetched, ParseOptions, StopHook};

/// A text resource the host has at hand: its octets, and what it knows of them.
#[derive(Clone, Debug, Default)]
pub struct TextResource {
    pub bytes: Vec<u8>,
    /// External encoding information (the encoding to read it in), when there is some.
    pub encoding: Option<String>,
    pub media_type: Option<String>,
}

/// What the functions of the EXPath File Module (file:read-text, file:list ...) and arch:from-files may reach,
/// lent by the host. A path is read only as an external entity's file is (host::may_read_entity_file: no device,
/// another machine's share only for a stylesheet from there) and, when there are read roots, only under one of them
/// once links are resolved.
#[derive(Clone, Debug)]
pub struct FileAccess {
    /// The folders under which files and folders may be read, their properties asked and their contents listed.
    /// None: any file external entities may be read from, and no folder listed (file:list and file:children are
    /// errors).
    pub read_roots: Option<Vec<PathBuf>>,
    /// The folder a relative path is resolved against (what file:current-dir returns). None: the folder of the
    /// static base URI, when that is a file: URI; otherwise a relative path is an error.
    pub current_dir: Option<PathBuf>,
    /// What file:temp-dir returns. None: file:temp-dir is an error (the machine's own is not told).
    pub temp_dir: Option<PathBuf>,
    /// The largest file read whole (file:read-text ...) or part read (file:read-binary).
    pub max_bytes: u64,
}

impl Default for FileAccess {
    fn default() -> Self {
        Self { read_roots: None, current_dir: None, temp_dir: None, max_bytes: MAX_ENTITY_FILE_BYTES }
    }
}

#[derive(Clone)]
pub struct Resources {
    /// Reads a resource by its absolute URI (the static base URI goes with it, for the rule about other machines);
    /// None: nothing is read but what the maps below hold.
    pub resolver: Option<Arc<dyn EntityResolver>>,
    /// Documents the host has prepared, by absolute URI.
    pub documents: HashMap<String, Arc<Document>>,
    /// Text resources the host has prepared, by absolute URI.
    pub texts: HashMap<String, TextResource>,
    /// Collections, by absolute URI; the default collection under "".
    pub collections: HashMap<String, Sequence>,
    /// The URIs fn:uri-collection gives, by absolute URI; the default under "".
    pub uri_collections: HashMap<String, Vec<String>>,
    /// Environment variables: (name, value). None by default.
    pub environment: Vec<(String, String)>,
    /// For the encodings other than UTF-8, UTF-16, ISO-8859-1 and US-ASCII (Shift_JIS ...).
    pub decoder: Option<DecodeHook>,
    /// What the EXPath File functions may read; None: nothing (each of them is an error but those about paths
    /// alone).
    pub file: Option<FileAccess>,
}

impl Resources {
    /// Files only, read as external entities are (the EXPath File functions too, under FileAccess's defaults).
    pub fn files() -> Self {
        Self { resolver: Some(Arc::new(FileEntityResolver::default())), file: Some(FileAccess::default()), ..Self::none() }
    }

    /// Nothing at all.
    pub fn none() -> Self {
        Self {
            resolver: None,
            documents: HashMap::new(),
            texts: HashMap::new(),
            collections: HashMap::new(),
            uri_collections: HashMap::new(),
            environment: Vec::new(),
            decoder: None,
            file: None,
        }
    }
}

impl Default for Resources {
    fn default() -> Self {
        Self::files()
    }
}

impl Resources {
    /// The document at absolute_uri: one the host prepared, or read through the resolver and parsed (its base URI
    /// and document URI absolute_uri; its external DTD and entities read through the same resolver). Why not.
    pub fn load_document(&self, absolute_uri: &str, static_base: &str) -> Result<Arc<Document>, String> {
        self.load_document_within(absolute_uri, static_base, None)
    }

    /// load_document, the reading asking stop now and then whether to go on (ParseOptions::stop).
    pub fn load_document_within(&self, absolute_uri: &str, static_base: &str, stop: Option<StopHook>) -> Result<Arc<Document>, String> {
        if let Some(doc) = self.documents.get(absolute_uri) {
            return Ok(doc.clone());
        }
        self.read(absolute_uri, static_base, absolute_uri, false, stop)
    }

    /// load_document for a stylesheet module: one that is read is read with the lines of its elements, which its
    /// errors name.
    pub fn load_module(&self, absolute_uri: &str, static_base: &str) -> Result<Arc<Document>, String> {
        if let Some(doc) = self.documents.get(absolute_uri) {
            return Ok(doc.clone());
        }
        self.read(absolute_uri, static_base, absolute_uri, true, None)
    }

    /// The text resource at absolute_uri: one the host prepared, or the octets read through the resolver. Why not.
    pub fn load_text(&self, absolute_uri: &str, static_base: &str) -> Result<TextResource, String> {
        if let Some(text) = self.texts.get(absolute_uri) {
            return Ok(text.clone());
        }
        let Some(resolver) = &self.resolver else {
            return Err(format!("{absolute_uri} is not among the text resources available"));
        };
        match resolver.fetch(absolute_uri, static_base) {
            Fetched::Read { bytes, .. } => Ok(TextResource { bytes, encoding: None, media_type: None }),
            Fetched::Refused(why) | Fetched::Failed(why) => Err(why),
        }
    }

    /// Whether the resource at location (an absolute URI) is read through the resolver and is well-formed XML at
    /// least as far as the end of its first start tag (fn:stream-available): nothing of it is kept.
    pub fn begins_as_xml(&self, location: &str, static_base: &str) -> bool {
        let Some(resolver) = &self.resolver else {
            return false;
        };
        let Fetched::Read { bytes, .. } = resolver.fetch(location, static_base) else {
            return false;
        };
        let options = ParseOptions { base_uri: location.to_owned(), decoder: self.decoder.clone(), resolver: Some(resolver.clone()), ..ParseOptions::default() };
        let mut probe = FirstTag(false);
        let _ = parse_xml_bytes(&bytes, &options, &mut probe);
        probe.0
    }

    /// The document at location (an absolute URI) read through the resolver and parsed - its base URI location -
    /// with document_uri as its document URI (a host preparing a document to be found under another URI). Why not.
    pub fn read_document(&self, location: &str, static_base: &str, document_uri: &str) -> Result<Arc<Document>, String> {
        self.read(location, static_base, document_uri, false, None)
    }

    fn read(&self, location: &str, static_base: &str, document_uri: &str, element_lines: bool, stop: Option<StopHook>) -> Result<Arc<Document>, String> {
        let Some(resolver) = &self.resolver else {
            return Err(format!("{location} is not among the documents available"));
        };
        let bytes = match resolver.fetch(location, static_base) {
            Fetched::Read { bytes, .. } => bytes,
            Fetched::Refused(why) | Fetched::Failed(why) => return Err(why),
        };
        let options = ParseOptions { base_uri: location.to_owned(), decoder: self.decoder.clone(), resolver: Some(resolver.clone()), element_lines, stop, ..ParseOptions::default() };
        parse_document_at(&bytes, &options, document_uri).map_err(|e| e.describe())
    }
}

/// Whether a first start tag came to its end: all a document is asked when only its beginning matters.
struct FirstTag(bool);

impl Receiver for FirstTag {
    fn start_document(&mut self, _base_uri: &str) {}
    fn end_document(&mut self) {}
    fn start_element(&mut self, _name: Name<'_>, _declared_here: &[NamespaceDecl]) {}
    fn attribute(&mut self, _name: Name<'_>, _value: &str, _flags: u8) {}
    fn end_start_tag(&mut self) {
        self.0 = true;
    }
    fn end_element(&mut self) {}
    fn characters(&mut self, _text: &str) {}
    fn comment(&mut self, _text: &str) {}
    fn processing_instruction(&mut self, _target: &str, _data: &str) {}
}
