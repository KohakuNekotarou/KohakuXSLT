//! Reading and writing files by UTF-8 path, and finding the XML files under a folder.

use std::fs::ReadDir;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::resolver::{file_uri_path, lexically_normal, may_read_entity_file, may_read_named_file};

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

/// The file a secondary result (xsl:result-document) whose URI is `uri` may be written to, when the principal
/// result goes to `principal`: the path the file: URI names, which has to be under the principal result's folder
/// (".." and "%2E%2E" folded first) and below it, with no ':' after the folder (an alternate data stream) and no
/// device or other machine's share (may_read_entity_file); why not otherwise. Reads nothing and makes nothing.
/// Two URIs can still name one file - Windows does not tell case apart - which the caller that writes them sees.
pub fn secondary_result_path(principal: &Path, uri: &str) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(principal).map_err(|e| format!("{}: {e}", principal.display()))?;
    let folder = lexically_normal(absolute.parent().unwrap_or(&absolute));
    let path = lexically_normal(&file_uri_path(uri)?);
    let Some(rest) = path.strip_prefix(&folder).ok().filter(|rest| rest.components().next().is_some()) else {
        return Err(format!("{uri} is not written: it is not under {}, the principal result's folder", folder.display()));
    };
    if rest.to_string_lossy().contains(':') {
        return Err(format!("{uri} is not written: a name with ':' would be an alternate data stream"));
    }
    may_read_entity_file(&path.to_string_lossy(), &folder.to_string_lossy()).map_err(|why| format!("{uri} is not written: {why}"))?;
    Ok(path)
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
    use std::path::{Path, PathBuf};

    use super::{read_file, secondary_result_path};

    #[test]
    fn a_device_is_not_opened() {
        for device in ["NUL", "nul.xml", r"\\.\pipe\kx-no-such-pipe", "con.xml"] {
            let why = read_file(device).expect_err(device);
            assert!(why.contains("names a device"), "{why}");
        }
    }

    #[test]
    fn secondary_results_are_written_only_under_the_principal_results_folder() {
        let out = Path::new("C:/w/out/main.xml");
        assert_eq!(secondary_result_path(out, "file:///C:/w/out/a.xml"), Ok(PathBuf::from("C:/w/out/a.xml")));
        assert_eq!(secondary_result_path(out, "file:///C:/w/out/sub/b%20c.xml"), Ok(PathBuf::from("C:/w/out/sub/b c.xml")));
        for uri in [
            "file:///C:/w/a.xml",
            "file:///C:/w/out/../a.xml",
            "file:///C:/w/out/%2E%2E/a.xml",
            "file:///C:/w/out/x%5C..%5C..%5Ca.xml",
            "file:///C:/w/outside/a.xml",
            "file:///D:/w/out/a.xml",
            "file://server/share/w/out/a.xml",
            "http://e.x/w/out/a.xml",
            "file:///C:/w/out/nul.xml",
            "file:///C:/w/out/a.xml:s",
            "file:///C:/w/out/",
            "a.xml",
        ] {
            assert!(secondary_result_path(out, uri).is_err(), "{uri}");
        }
    }
}
