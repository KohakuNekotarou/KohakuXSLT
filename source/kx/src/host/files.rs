//! Reading and writing files by UTF-8 path, and finding the XML files under a folder.

use std::fs::ReadDir;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::resolver::may_read_named_file;

/// The bytes of the file at `path`, or why they could not be read. A path that names a device is not opened
/// (may_read_named_file).
pub fn read_file(path: &str) -> Result<Vec<u8>, String> {
    may_read_named_file(path)?;
    std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))
}

/// The first most bytes of the file at path, and whether they are all of it; why not, when it cannot be read.
pub fn read_file_start(path: &str, most: u64) -> Result<(Vec<u8>, bool), String> {
    may_read_named_file(path)?;
    let failed = |e: std::io::Error| format!("cannot read {path}: {e}");
    let mut bytes = Vec::new();
    // One byte more than asked for: whether the file ends here.
    std::fs::File::open(path).map_err(failed)?.take(most.saturating_add(1)).read_to_end(&mut bytes).map_err(failed)?;
    let whole = bytes.len() as u64 <= most;
    bytes.truncate(usize::try_from(most).unwrap_or(usize::MAX));
    Ok((bytes, whole))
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

#[cfg(test)]
mod tests {
    use super::read_file;

    #[test]
    fn a_device_is_not_opened() {
        for device in ["NUL", "nul.xml", r"\\.\pipe\kx-no-such-pipe", "con.xml"] {
            let why = read_file(device).expect_err(device);
            assert!(why.contains("names a device"), "{why}");
        }
    }
}
