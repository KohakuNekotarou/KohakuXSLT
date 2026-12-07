//! Reading the test suites' own XML files with the library's parser and tree.

use std::io::Write;
use std::sync::Arc;

use kx::api::Host;
use kx::tree::{Axis, Document, NodeKind, NodeRef, iterate_axis};

/// The host the suites are read with: Windows decodes the legacy encodings, as for a plug-in.
pub fn host() -> Host {
    Host { decoder: Some(Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes))) }
}

/// The document at path, external DTDs and entities read from files.
pub fn load(path: &str) -> Result<Arc<Document>, String> {
    kx::api::read_document(path, &host())
}

/// The stylesheet module (or package) at path: its entities named by URI.
pub fn load_stylesheet(path: &str) -> Result<Arc<Document>, String> {
    kx::api::read_stylesheet_document(path, &host())
}

/// The document at path as a transformation's source: its base URI the file's file: URI.
pub fn load_source(path: &str) -> Result<Arc<Document>, String> {
    kx::api::read_source_document(path, &host())
}

pub fn local_name(n: &NodeRef) -> &str {
    n.local_name()
}

/// The value of the element's no-namespace attribute named local.
pub fn find_attribute<'a>(element: &'a NodeRef, local: &str) -> Option<&'a str> {
    let doc = &element.doc;
    let first = doc.first_attribute_of(element.index);
    (first..first + doc.attribute_count_of(element.index)).find_map(|a| {
        let name = doc.attribute_name(a);
        (doc.names().uri_code_of(name.fp) == 0 && doc.names().local(name.fp) == local).then(|| doc.attribute_value(a))
    })
}

/// The value of the element's no-namespace attribute named local, or "".
pub fn attribute(element: &NodeRef, local: &str) -> String {
    find_attribute(element, local).unwrap_or_default().to_owned()
}

/// True when the element has a no-namespace attribute named local.
pub fn has_attribute(element: &NodeRef, local: &str) -> bool {
    find_attribute(element, local).is_some()
}

/// The local names of an element's attributes.
pub fn attribute_names(element: &NodeRef) -> Vec<String> {
    iterate_axis(element, Axis::Attribute).map(|a| local_name(&a).to_owned()).collect()
}

pub fn child_elements(parent: &NodeRef) -> Vec<NodeRef> {
    iterate_axis(parent, Axis::Child).filter(|n| n.kind() == NodeKind::Element).collect()
}

/// line and a line end to stdout (nothing when stdout is closed).
pub fn print(line: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

/// Tabs and line ends of a message or an expression, made spaces for a TSV field.
pub fn field(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect()
}

#[cfg(test)]
pub mod testing {
    /// A scratch folder of the test's own under the system's temporary folder, as UTF-8.
    pub fn scratch(name: &str) -> String {
        let dir = std::env::temp_dir().join("kx-test").join("kxtest").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().into_owned()
    }

    pub fn write(path: &str, text: &str) {
        if let Some(parent) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        kx::host::write_file(path, text.as_bytes()).unwrap();
    }
}
