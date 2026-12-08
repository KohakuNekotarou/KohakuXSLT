//! The version a stylesheet says it is written for, for a host that sends some versions elsewhere: read from the
//! start of the file, no further than the start tag of its outermost element, so that the answer comes soon for a
//! file of any size, and whatever the rest of it holds.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::JobError;
use super::read::file_uri;
use crate::api::{Host, stylesheet_options};
use crate::core::error::XPathError;
use crate::core::xmlchars::is_whitespace;
use crate::host::read_file_start;
use crate::xml::{Name, NamespaceDecl, ParseOptions, Receiver, parse_xml_bytes};
use crate::xslt::XSLT_NAMESPACE;

/// The bytes of a file read first: the start tag of a stylesheet's outermost element is nearly always among them.
const FIRST_BYTES: u64 = 64 << 10;

/// How many times more is read when it was not.
const TIMES_MORE: u64 = 8;

/// The most bytes read for it: a file whose outermost element begins later is no stylesheet.
const MOST_BYTES: u64 = 256 << 20;

/// The version of the stylesheet module in the file at path, as it is written but for white space around it: the
/// version attribute of an xsl:stylesheet, xsl:transform or xsl:package, the xsl:version attribute of a simplified
/// stylesheet's literal result element. XTSE0165 for a document that is no stylesheet module, XTSE0010 for one
/// that does not say its version; for a file that cannot be read, or is not well-formed as far as that start tag,
/// the errors a job's reading of it gives. What follows the start tag is not looked at.
pub fn stylesheet_version(path: &str, host: &Host) -> Result<String, JobError> {
    let uri = file_uri(path);
    let mut most = FIRST_BYTES;
    loop {
        let (mut bytes, whole) = read_file_start(path, most).map_err(JobError::input)?;
        if !whole {
            // Cut before a "<", which is where a character begins in the encodings files are written in.
            bytes.truncate(bytes.iter().rposition(|&b| b == b'<').unwrap_or(bytes.len()));
        }
        let begun = Arc::new(AtomicBool::new(false));
        let mut outermost = Outermost { begun: begun.clone(), ..Outermost::default() };
        let options = ParseOptions { stop: Some(Arc::new(move || begun.load(Ordering::Relaxed))), ..stylesheet_options(&uri, host) };
        let read = parse_xml_bytes(&bytes, &options, &mut outermost);
        if outermost.begun.load(Ordering::Relaxed) {
            return Ok(outermost.version(&uri)?);
        }
        match read {
            Err(e) if whole => return Err(e.into()),
            Ok(_) if whole => return Err(XPathError::new("XTSE0165", format!("{uri} holds no stylesheet module")).into()),
            _ if most >= MOST_BYTES => return Err(XPathError::new("XTSE0165", format!("no element begins in the first {MOST_BYTES} bytes of {uri}: it is not read as a stylesheet module")).into()),
            // What was read ends before the start tag does.
            _ => most = most.saturating_mul(TIMES_MORE),
        }
    }
}

/// What the start tag of a document's outermost element says.
#[derive(Default)]
struct Outermost {
    /// Elements whose start tags have begun: the first is the outermost.
    elements: u32,
    /// Whether the outermost element is xsl:stylesheet, xsl:transform or xsl:package.
    module: bool,
    version: Option<String>,
    /// Set when the outermost element's start tag has ended: the reading need go no further.
    begun: Arc<AtomicBool>,
}

impl Outermost {
    fn version(self, uri: &str) -> Result<String, XPathError> {
        match self.version {
            Some(version) => Ok(version),
            None if self.module => Err(XPathError::new("XTSE0010", format!("the stylesheet module {uri} does not say its version"))),
            None => Err(XPathError::new("XTSE0165", format!("{uri} is not a stylesheet module"))),
        }
    }
}

impl Receiver for Outermost {
    fn start_document(&mut self, _: &str) {}

    fn end_document(&mut self) {}

    fn start_element(&mut self, name: Name<'_>, _: &[NamespaceDecl]) {
        self.elements += 1;
        if self.elements == 1 {
            self.module = name.uri == XSLT_NAMESPACE && matches!(name.local, "stylesheet" | "transform" | "package");
        }
    }

    fn attribute(&mut self, name: Name<'_>, value: &str, _: u8) {
        // A literal result element says its version in the XSLT namespace, the elements of XSLT in none.
        let said_in = if self.module { "" } else { XSLT_NAMESPACE };
        if self.elements == 1 && name.local == "version" && name.uri == said_in {
            self.version = Some(value.trim_matches(is_whitespace).to_owned());
        }
    }

    fn end_start_tag(&mut self) {
        if self.elements == 1 {
            self.begun.store(true, Ordering::Relaxed);
        }
    }

    fn end_element(&mut self) {}

    fn characters(&mut self, _: &str) {}

    fn comment(&mut self, _: &str) {}

    fn processing_instruction(&mut self, _: &str, _: &str) {}
}
