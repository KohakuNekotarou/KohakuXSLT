//! The library's entry points for a host (the C entry points of kx-capi, kxrun). Every external DTD and external
//! entity is read from files, a relative one taken from the document's path (or base URI); one named by http:,
//! https: or any URI other than file: is not fetched: an external DTD then is not read (an entity it would have
//! declared is an error that says so), and an external entity referenced in the document is an error.

use std::sync::Arc;

use crate::host::{FileEntityResolver, read_file, write_file};
use crate::serialize::{SerializeOptions, serialize_node};
use crate::tree::{Document, NodeRef, parse_document, parse_document_at};
use crate::xml::{DecodeHook, ParseOptions};

/// What the host lends the library: a decoder for the legacy encodings (Shift_JIS ...), when it has one.
#[derive(Clone, Default)]
pub struct Host {
    pub decoder: Option<DecodeHook>,
}

/// as_written: the document as it is written, white space in element content kept (a copy of it); otherwise the
/// data model's tree, a transformation's source.
pub(crate) fn options(base_uri: &str, host: &Host, as_written: bool) -> ParseOptions {
    ParseOptions {
        base_uri: base_uri.to_owned(),
        decoder: host.decoder.clone(),
        resolver: Some(Arc::new(FileEntityResolver::default())),
        keep_element_content_whitespace: as_written,
        ..ParseOptions::default()
    }
}

/// options for a stylesheet module: as it is written, and with the lines of its elements, which its errors name.
pub(crate) fn stylesheet_options(base_uri: &str, host: &Host) -> ParseOptions {
    ParseOptions { element_lines: true, ..options(base_uri, host, true) }
}

/// The document in an XML file (any encoding the parser knows), external DTDs and entities read from files; the
/// error as copy_xml_file gives it.
pub fn read_document(path: &str, host: &Host) -> Result<Arc<Document>, String> {
    let bytes = read_file(path)?;
    parse_document(&bytes, &options(path, host, true)).map_err(|e| e.describe())
}

/// The document in an XML file as a transformation's source: read_document's, with the file's file: URI as its base
/// URI and its document URI, so that relative URIs resolved against it (fn:doc, fn:document) name the files beside it. Errors name the
/// file by that URI. A relative path is taken from the current folder (file_uri_of takes an absolute one).
pub fn read_source_document(path: &str, host: &Host) -> Result<Arc<Document>, String> {
    let bytes = read_file(path)?;
    let path = std::path::Path::new(path);
    let uri = crate::host::file_uri_of(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
    parse_document_at(&bytes, &options(&uri, host, false), &uri).map_err(|e| e.describe())
}

/// The document in a stylesheet module's file: read_document's, with the file's file: URI as its base URI, so that
/// what it reads from an external entity has that entity's URI as its base URI (the static base URI of the
/// declarations in it). Errors name the file by that URI. A relative path is taken from the current folder.
pub fn read_stylesheet_document(path: &str, host: &Host) -> Result<Arc<Document>, String> {
    let bytes = read_file(path)?;
    let path = std::path::Path::new(path);
    let uri = crate::host::file_uri_of(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
    parse_document(&bytes, &stylesheet_options(&uri, host)).map_err(|e| e.describe())
}

/// read_source_document for a document in memory: bytes (any encoding the parser knows) with base_uri as its base
/// URI, the base for its relative external identifiers too (with none, relative ones are not read).
pub fn parse_source_document(bytes: &[u8], base_uri: &str, host: &Host) -> Result<Arc<Document>, String> {
    parse_document(bytes, &options(base_uri, host, false)).map_err(|e| e.describe())
}

/// Reads an XML file (any encoding the parser knows) and writes it back out as UTF-8 XML. Paths are UTF-8. The
/// error: "<path>:<line>:<column>: <message>" when the input is not well-formed, otherwise what went wrong.
pub fn copy_xml_file(in_path: &str, out_path: &str, host: &Host) -> Result<(), String> {
    let doc = read_document(in_path, host)?;
    write_file(out_path, serialize_node(&NodeRef::root(&doc), &SerializeOptions::default()).as_bytes())
}

/// Parses an XML file (any encoding the parser knows); the error as copy_xml_file gives it.
pub fn check_xml_file(path: &str, host: &Host) -> Result<(), String> {
    read_document(path, host).map(|_| ())
}

/// copy_xml_file in memory: `bytes` (any encoding the parser knows) written back out as UTF-8 XML. `base_uri` names
/// the document in error messages and is the base for relative external identifiers (with none, relative ones are
/// not read).
pub fn copy_xml(bytes: &[u8], base_uri: &str, host: &Host) -> Result<String, String> {
    let doc = parse_document(bytes, &options(base_uri, host, true)).map_err(|e| e.describe())?;
    Ok(serialize_node(&NodeRef::root(&doc), &SerializeOptions::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows() -> Host {
        let hook: DecodeHook = Arc::new(|name: &str, bytes: &[u8]| kx_win::decode_code_page(name, bytes));
        Host { decoder: Some(hook) }
    }

    /// A scratch folder of the test's own under the system's temporary folder, as UTF-8.
    fn scratch(name: &str) -> String {
        let dir = std::env::temp_dir().join("kx-test").join("api").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().into_owned()
    }

    #[test]
    fn api_version_names_the_library() {
        assert!(crate::version().starts_with("Kohaku XSLT "));
    }

    #[test]
    fn api_copy_file_with_japanese_path() {
        let folder = scratch("japanese");
        let input = format!("{folder}\\\u{65E5}\u{672C} a.xml"); // U+65E5 U+672C, a space
        let output = format!("{folder}\\\u{65E5}\u{672C} a.out.xml");
        write_file(&input, "<a>\u{65E5}</a>".as_bytes()).unwrap();
        copy_xml_file(&input, &output, &windows()).unwrap();
        assert_eq!(read_file(&output).unwrap(), "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\u{65E5}</a>".as_bytes());
    }

    #[test]
    fn api_copy_xml_in_memory() {
        // Shift_JIS in, UTF-8 out: the host decoder is used as for files.
        assert_eq!(
            copy_xml(b"<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><a>\x93\xFA</a>", "mem.xml", &windows()).unwrap(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\u{65E5}</a>"
        );
        let error = copy_xml(b"<a>", "mem.xml", &windows()).unwrap_err();
        assert!(error.contains("mem.xml:1:4: "), "{error}");
    }

    #[test]
    fn api_source_document_has_a_file_uri() {
        // A transformation's source: relative URIs resolved against its base name the files beside it.
        let folder = scratch("source");
        let input = format!("{folder}\\src a.xml");
        write_file(&input, b"<a/>").unwrap();
        let doc = read_source_document(&input, &windows()).unwrap();
        assert_eq!(doc.base_uri(), crate::host::file_uri_of(std::path::Path::new(&input)));
        assert!(doc.base_uri().starts_with("file:///") && !doc.base_uri().contains('\\'), "{}", doc.base_uri());
    }

    #[test]
    fn api_source_document_from_a_relative_path() {
        // A relative path names the file from the current folder: its base URI is the absolute path's, so that
        // fn:doc reads the files beside it - not a root-relative file:///<the relative path>.
        let folder = scratch("relative");
        let input = format!("{folder}\\src.xml");
        write_file(&input, b"<a/>").unwrap();
        let here = std::env::current_dir().unwrap();
        let (Some(here_prefix), Some(there_prefix)) = (here.components().next(), std::path::Path::new(&input).components().next()) else {
            return;
        };
        if here_prefix != there_prefix {
            return; // the temporary folder on another drive: no relative path reaches it
        }
        let mut relative = std::path::PathBuf::new();
        for _ in here.components().skip(2) {
            relative.push("..");
        }
        for part in std::path::Path::new(&input).components().skip(2) {
            relative.push(part);
        }
        let doc = read_source_document(&relative.to_string_lossy(), &windows()).unwrap();
        assert_eq!(doc.base_uri(), crate::host::file_uri_of(std::path::Path::new(&input)));
    }

    #[test]
    fn api_copy_file_reports_where_the_input_is_wrong() {
        let folder = scratch("broken");
        let input = format!("{folder}\\broken.xml");
        write_file(&input, b"<a>\n<b></a>").unwrap();
        let error = copy_xml_file(&input, &format!("{folder}\\broken.out.xml"), &windows()).unwrap_err();
        assert!(error.contains(":2:4: "), "{error}");
        assert!(!copy_xml_file(&format!("{folder}\\no such file.xml"), &format!("{folder}\\x.xml"), &windows()).unwrap_err().is_empty());
        assert!(check_xml_file(&input, &windows()).is_err());
    }
}
