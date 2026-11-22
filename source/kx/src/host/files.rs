//! Reading and writing whole files by UTF-8 path, and finding the XML files under a folder.

use std::fs::ReadDir;
use std::path::{Path, PathBuf};

/// The bytes of the file at `path`, or why they could not be read.
pub fn read_file(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))
}

/// Writes `bytes` to the file at `path` (replacing it), or says why it could not.
pub fn write_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {path}: {e}"))
}

/// Every regular file under root, in the order a recursive directory walk meets them: a folder's entries in the
/// order Windows lists them, each subfolder walked where it is met (not followed through a link).
pub fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut open: Vec<ReadDir> = std::fs::read_dir(root).into_iter().collect();
    while let Some(entries) = open.last_mut() {
        let Some(Ok(entry)) = entries.next() else {
            open.pop(); // the folder's end, or a folder that cannot be listed further
            continue;
        };
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            open.extend(std::fs::read_dir(&path));
        } else if path.is_file() {
            files.push(path);
        }
    }
    files
}

/// The .xml, .xsl, .xslt and .xsd files (in any case) of files_under(root).
pub fn xml_files_under(root: &Path) -> Vec<PathBuf> {
    files_under(root)
        .into_iter()
        .filter(|path| {
            let extension = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            matches!(extension.as_str(), "xml" | "xsl" | "xslt" | "xsd")
        })
        .collect()
}
