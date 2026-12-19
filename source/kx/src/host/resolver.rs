//! Fetching external entities and DTDs from files (the only kind of URI it reads).

use std::path::{Component, Path, PathBuf};

use crate::xml::{EntityResolver, Fetched, Opened};

/// The largest file FileEntityResolver reads unless told otherwise.
pub const MAX_ENTITY_FILE_BYTES: u64 = 64 << 20;

/// An EntityResolver over the file system: a system identifier is a path or a file: URI, a relative one taken from
/// the referring entity's base (a path or a file: URI). http:, https: and every other scheme are refused, and so is
/// whatever may_read_entity_file refuses. Only regular files of at most `max_bytes` are read.
pub struct FileEntityResolver {
    pub max_bytes: u64,
}

impl Default for FileEntityResolver {
    fn default() -> Self {
        Self { max_bytes: MAX_ENTITY_FILE_BYTES }
    }
}

/// The URI scheme of `s`, lower-cased, or "" when it has none. A single letter before ':' is a drive, not a scheme.
fn scheme_of(s: &str) -> String {
    let b = s.as_bytes();
    if b.first().is_none_or(|c| !c.is_ascii_alphabetic()) {
        return String::new();
    }
    let mut i = 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'+' | b'-' | b'.')) {
        i += 1;
    }
    if i < 2 || i >= b.len() || b[i] != b':' {
        return String::new();
    }
    s[..i].to_ascii_lowercase()
}

/// %XX escapes undone (as bytes: the result is UTF-8 when the escapes were). A '%' not followed by two hexadecimal
/// digits stays as it is.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let hex = |c: u8| (c as char).to_digit(16);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A file: URI as a path: file:///C:/a%20b/x.dtd -> C:/a b/x.dtd, file://server/share/x -> //server/share/x.
fn file_uri_to_path(uri: &str) -> String {
    let mut rest = &uri[5..]; // after "file:"
    let mut prefix = String::new();
    if let Some(after) = rest.strip_prefix("//") {
        let slash = after.find('/').unwrap_or(after.len());
        let authority = &after[..slash];
        rest = &after[slash..];
        if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
            prefix = format!("//{authority}");
        }
    }
    // "/C:/x" (or the old "/C|/x") names a drive.
    let b = rest.as_bytes();
    if prefix.is_empty() && b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && (b[2] == b':' || b[2] == b'|') {
        let path = percent_decode(&rest[1..]);
        return format!("{}:{}", &path[..1], &path[2..]);
    }
    prefix + &percent_decode(rest)
}

/// The path a file: URI names; why not for any other URI, or a relative reference.
pub fn file_uri_path(uri: &str) -> Result<PathBuf, String> {
    match scheme_of(uri).as_str() {
        "file" => Ok(PathBuf::from(file_uri_to_path(uri))),
        "" => Err(format!("{uri} is not an absolute URI")),
        scheme => Err(format!("{uri}: only file: URIs name files, not {scheme}: URIs")),
    }
}

/// A path or a file: URI as a filesystem path; why not for any other URI.
fn as_path(reference: &str) -> Result<PathBuf, String> {
    match scheme_of(reference).as_str() {
        "" => Ok(PathBuf::from(percent_decode(reference))),
        "file" => Ok(PathBuf::from(file_uri_to_path(reference))),
        scheme => Err(format!("only files are read, not {scheme}: URIs")),
    }
}

fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// \\.\... or \\?\... (either slash): a device or the raw namespace.
fn is_device_path(p: &str) -> bool {
    let c: Vec<char> = p.chars().take(4).collect();
    c.len() == 4 && is_separator(c[0]) && is_separator(c[1]) && (c[2] == '.' || c[2] == '?') && is_separator(c[3])
}

/// The server of \\server\share\... (either slash), lower-cased; "" for a path on this machine.
fn server_of(p: &str) -> String {
    let mut chars = p.chars();
    if p.chars().count() < 3 || !chars.next().is_some_and(is_separator) || !chars.next().is_some_and(is_separator) || is_device_path(p) {
        return String::new();
    }
    p.chars().skip(2).take_while(|c| !is_separator(*c)).collect::<String>().to_lowercase()
}

/// A name Windows takes for a device in every folder, whatever extension or colon follows it.
fn is_reserved_device_name(name: &str) -> bool {
    let stem = name.split(['.', ':']).next().unwrap_or("").trim_end_matches(' ').to_ascii_lowercase();
    if matches!(stem.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") {
        return true;
    }
    let c: Vec<char> = stem.chars().collect();
    // COM and LPT with a digit 1-9, or a superscript 1, 2 or 3.
    c.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && matches!(c[3], '1'..='9' | '\u{B9}' | '\u{B2}' | '\u{B3}')
}

/// Whether a document whose base is `base` may have `target` (both paths) read for it; why not for a device -
/// \\.\..., \\?\..., or a reserved name (CON, PRN, AUX, NUL, COM1-9, LPT1-9, CONIN$, CONOUT$, with any extension) in
/// any folder - and for another machine's share: \\server\... is read only when base is on \\server too, so a
/// document cannot make Windows contact a machine of its choosing.
pub fn may_read_entity_file(target: &str, base: &str) -> Result<(), String> {
    if is_device_path(target) {
        return Err(format!("{target} names a device, not a file"));
    }
    let server = server_of(target);
    if !server.is_empty() && server != server_of(base) {
        return Err(format!("{target} is on another machine ({server}), and the document is not from there"));
    }
    let name = target.rsplit(is_separator).next().unwrap_or(target);
    if is_reserved_device_name(name) {
        return Err(format!("{target} names a device, not a file"));
    }
    Ok(())
}

/// \\?\C:\... or \\?\UNC\server\share\... (backslashes only, as Windows takes them): a file's path
/// in the long form, which Windows passes on as it is written - not a device.
fn is_long_file_path(p: &str) -> bool {
    let Some(rest) = p.strip_prefix(r"\\?\") else {
        return false;
    };
    let b = rest.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\') || rest.get(..4).is_some_and(|unc| unc.eq_ignore_ascii_case(r"UNC\"))
}

/// Whether a file the host names itself (a stylesheet, a source, a package) may be read; why not for a device, as
/// may_read_entity_file has them: reading one could wait for good. Another machine's share is the host's to name,
/// and so is a path in the long form (\\?\C:\... and \\?\UNC\...).
pub fn may_read_named_file(path: &str) -> Result<(), String> {
    if (is_device_path(path) && !is_long_file_path(path)) || is_reserved_device_name(path.rsplit(is_separator).next().unwrap_or(path)) {
        return Err(format!("{path} names a device, not a file"));
    }
    Ok(())
}

/// The path with "." dropped and "a/.." folded, its separators made backslashes.
pub fn lexically_normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The file: URI of an absolute path (file_uri_to_path's inverse): its separators made '/', and the characters a URI
/// takes for its own - '%', '#', '?', space and the controls - written as %HH.
pub fn file_uri_of(path: &Path) -> String {
    let written = path.to_string_lossy();
    // The long form names the file its short form names: \\?\C:\x is C:\x, \\?\UNC\s\x is \\s\x.
    let short = match written.get(4..) {
        Some(rest) if is_long_file_path(&written) && rest.get(..4).is_some_and(|unc| unc.eq_ignore_ascii_case(r"UNC\")) => format!(r"\\{}", &rest[4..]),
        Some(rest) if is_long_file_path(&written) => rest.to_owned(),
        _ => written.into_owned(),
    };
    let text = short.replace('\\', "/");
    let mut out = String::from(if text.starts_with("//") { "file:" } else if text.starts_with('/') { "file://" } else { "file:///" });
    for c in text.chars() {
        if matches!(c, '%' | '#' | '?' | ' ') || c.is_control() {
            let mut buffer = [0u8; 4];
            for b in c.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl FileEntityResolver {
    /// The file system_id names, checked, as fetch reads it: its path, its size and the URI to give it; or why not.
    fn found(&self, system_id: &str, base_uri: &str) -> Result<(String, u64, String), Fetched> {
        if system_id.contains('#') {
            return Err(Fetched::Failed("a system identifier cannot have a fragment identifier (#)".into()));
        }
        let target = match as_path(system_id) {
            Ok(p) => p,
            Err(why) => return Err(Fetched::Refused(why)),
        };
        // Before anything touches the path: no other machine, no device (as written, and again once resolved).
        let base = if base_uri.is_empty() { None } else { as_path(base_uri).ok() };
        let base_text = base.as_ref().map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
        if let Err(why) = may_read_entity_file(&target.to_string_lossy(), &base_text) {
            return Err(Fetched::Refused(why));
        }
        let target = if target.is_absolute() {
            target
        } else {
            let Some(base) = &base else {
                return Err(Fetched::Refused(if base_uri.is_empty() {
                    "there is no base URI to resolve it against".into()
                } else {
                    format!("it is relative to {base_uri}, which is not a file")
                }));
            };
            // A path with a root directory but no drive keeps the base's drive.
            base.parent().unwrap_or(Path::new("")).join(&target)
        };
        let resolved = lexically_normal(&target).to_string_lossy().into_owned();
        if let Err(why) = may_read_entity_file(&resolved, &base_text) {
            return Err(Fetched::Refused(why));
        }
        let metadata = match std::fs::metadata(&resolved) {
            Ok(m) if m.is_file() => m,
            Ok(_) => return Err(Fetched::Failed(format!("cannot open {resolved} (it is not a file)"))),
            Err(_) => return Err(Fetched::Failed(format!("cannot open {resolved}"))),
        };
        // Where it was read from, written as the document says where it is itself: a file: URI for a document named
        // by one (the base URI of the elements read from the entity), a path for one named by a path.
        let is_file_uri = |text: &str| text.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"));
        let resolved_uri = if is_file_uri(base_uri) || is_file_uri(system_id) { file_uri_of(Path::new(&resolved)) } else { resolved.clone() };
        Ok((resolved, metadata.len(), resolved_uri))
    }
}

impl EntityResolver for FileEntityResolver {
    fn fetch(&self, system_id: &str, base_uri: &str) -> Fetched {
        let (resolved, size, resolved_uri) = match self.found(system_id, base_uri) {
            Ok(found) => found,
            Err(why) => return why,
        };
        if size > self.max_bytes {
            return Fetched::Failed(format!("{resolved} is larger than {} bytes", self.max_bytes));
        }
        match std::fs::read(&resolved) {
            Ok(bytes) => Fetched::Read { bytes, resolved_uri },
            Err(e) => Fetched::Failed(format!("cannot read {resolved}: {e}")),
        }
    }

    /// The file read as it is taken: of any size, as it is not held.
    fn open(&self, system_id: &str, base_uri: &str) -> Opened {
        let (resolved, _, resolved_uri) = match self.found(system_id, base_uri) {
            Ok(found) => found,
            Err(Fetched::Refused(why)) => return Opened::Refused(why),
            // found gives no Read.
            Err(Fetched::Failed(why) | Fetched::Read { resolved_uri: why, .. }) => return Opened::Failed(why),
        };
        match std::fs::File::open(&resolved) {
            Ok(file) => Opened::Read { reader: Box::new(file), resolved_uri },
            Err(e) => Opened::Failed(format!("cannot read {resolved}: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{file_uri_of, file_uri_to_path, may_read_named_file};
    use std::path::Path;

    #[test]
    fn file_uris_of_paths() {
        for (path, uri, back) in [
            (r"C:\a b\x%y#z?.xml", "file:///C:/a%20b/x%25y%23z%3F.xml", "C:/a b/x%y#z?.xml"),
            ("C:/x/\u{65E5}.xml", "file:///C:/x/\u{65E5}.xml", "C:/x/\u{65E5}.xml"),
            (r"\\server\share\x.xml", "file://server/share/x.xml", "//server/share/x.xml"),
            ("/usr/x.xml", "file:///usr/x.xml", "/usr/x.xml"),
            (r"\\?\C:\a b\x.xml", "file:///C:/a%20b/x.xml", "C:/a b/x.xml"),
            (r"\\?\UNC\server\share\x.xml", "file://server/share/x.xml", "//server/share/x.xml"),
        ] {
            assert_eq!(file_uri_of(Path::new(path)), uri, "{path}");
            assert_eq!(file_uri_to_path(uri), back, "{uri}");
        }
    }

    #[test]
    fn files_the_host_names() {
        for device in [
            "NUL", "nul", "nul.xsl", "NUL:", r"C:\x\con.xsl", "C:/x/aux", r"\\.\pipe\x", "COM1", "lpt9.txt", "conin$",
            r"\\?\GLOBALROOT\Device\Null", r"\\?\pipe\x", r"\\?\C:\x\nul.xsl", "//?/C:/x/a.xsl", r"\\?\C:", r"\\.\C:\x\a.xsl",
        ] {
            assert!(may_read_named_file(device).is_err(), "{device}");
        }
        for file in [
            "a.xsl", r"C:\x\a.xsl", r"\\server\share\a.xsl", "C:/x/null.xsl", "C:/x/com10.xsl", "C:/x/a.nul", "x.xsl:stream", "C:",
            r"\\?\C:\x\a.xsl", r"\\?\c:\a long folder\a.xsl", r"\\?\UNC\server\share\a.xsl", r"\\?\unc\server\share\a.xsl",
        ] {
            assert!(may_read_named_file(file).is_ok(), "{file}");
        }
    }
}
