//! The functions of the EXPath File Module 1.0 (namespace http://expath.org/ns/file) that read: what is known of a
//! file or folder (file:exists, file:size ...), what a file holds (file:read-binary, file:read-text,
//! file:read-text-lines), what a folder holds (file:list, file:children), paths (file:name, file:resolve-path ...)
//! and the system's separators. The functions that write (file:write, file:delete, file:create-temp-file ...) are
//! errors (KXNI0001): this version writes no files.
//!
//! What they may reach is the host's to say (Resources::file, a FileAccess). A path is read as an external entity's
//! file is (no device, another machine's share only for a stylesheet from there), and, when the host names read
//! roots, only under one of them, links resolved; a folder is listed only under read roots. The current directory a
//! relative path is resolved against is the host's, or else the folder of the static base URI, and the temporary
//! folder is the host's: neither is taken from the machine. What a call reads is counted against the evaluation's
//! byte limit (KXLM0003) before it is read.
//!
//! Where the specification leaves a choice: file:list and file:children give their paths in the order of the names
//! (a folder's own before what is in its folders); a link to a folder is listed but not gone into; file:read-text
//! reads UTF-8 unless told otherwise, a byte order mark dropped, and octets that are not text in the encoding are
//! file:io-error.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::expath::{FILE_NAMESPACE, error};
use super::fn_binary::binary;
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, optional_atomic, string_of};
use super::resources::FileAccess;
use super::text_decode::{check_encoding, decode_named};
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::host::{file_uri_of, file_uri_path, lexically_normal, may_read_entity_file, scheme_of};
use crate::xdm::datetime::{DateTimeValue, civil_from_days};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

pub(crate) fn file_error(local: &str, message: impl Into<String>) -> XPathError {
    error(FILE_NAMESPACE, local, message)
}

fn io_error(message: impl Into<String>) -> XPathError {
    file_error("io-error", message)
}

/// What the evaluation may read: file:io-error when it reads no files.
fn access(call: &CallContext<'_>) -> Result<FileAccess, XPathError> {
    call.dynamic.resources.file.clone().ok_or_else(|| io_error("this evaluation reads no files"))
}

/// The folder of the static base URI, when that is a file: URI.
fn base_folder(call: &CallContext<'_>) -> Option<PathBuf> {
    let base = &call.site.base_uri;
    if scheme_of(base) != "file" {
        return None;
    }
    file_uri_path(base).ok().and_then(|p| p.parent().map(lexically_normal))
}

/// The folder relative paths are resolved against: the host's, else the static base URI's.
fn current(call: &CallContext<'_>) -> Option<PathBuf> {
    call.dynamic.resources.file.as_ref().and_then(|a| a.current_dir.as_deref().map(lexically_normal)).or_else(|| base_folder(call))
}

fn is_separator(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// path (a path or a file: URI) as an absolute path, "." and ".." folded. file:invalid-path for another URI, or a
/// relative path where there is no current directory.
fn absolute(call: &CallContext<'_>, path: &str) -> Result<PathBuf, XPathError> {
    if path.contains('\0') {
        return Err(file_error("invalid-path", "a path cannot hold the character x0"));
    }
    let p = match scheme_of(path).as_str() {
        "" => PathBuf::from(path),
        "file" => file_uri_path(path).map_err(|e| file_error("invalid-path", e))?,
        other => return Err(file_error("invalid-path", format!("{path}: only paths and file: URIs name files, not {other}: URIs"))),
    };
    let p = if p.is_absolute() {
        p
    } else {
        let Some(dir) = current(call) else {
            return Err(file_error("invalid-path", format!("{path} is relative, and there is no current directory to resolve it against")));
        };
        dir.join(p)
    };
    Ok(lexically_normal(&p))
}

fn same(a: &Component<'_>, b: &Component<'_>) -> bool {
    if cfg!(windows) { a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase() } else { a == b }
}

/// Whether path is root or under it (by their parts; on Windows, whatever their case).
fn under(path: &Path, root: &Path) -> bool {
    let mut parts = path.components();
    root.components().all(|r| parts.next().is_some_and(|p| same(&p, &r)))
}

/// Why path (absolute, folded) may not be read: a device, another machine's share, or a place outside the read roots,
/// as written or once links are resolved.
fn permitted(call: &CallContext<'_>, access: &FileAccess, path: &Path) -> Result<(), XPathError> {
    let text = path.to_string_lossy();
    let base = base_folder(call).map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
    may_read_entity_file(&text, &base).map_err(io_error)?;
    let Some(roots) = &access.read_roots else {
        return Ok(());
    };
    let roots: Vec<PathBuf> = roots.iter().filter(|r| r.is_absolute()).map(|r| lexically_normal(r)).collect();
    if !roots.iter().any(|r| under(path, r)) {
        return Err(io_error(format!("{text} is outside the folders this evaluation may read")));
    }
    if let Ok(real) = fs::canonicalize(path)
        && !roots.iter().filter_map(|r| fs::canonicalize(r).ok()).any(|r| under(&real, &r)) {
            return Err(io_error(format!("{text} leads (by a link) outside the folders this evaluation may read")));
        }
    Ok(())
}

/// path made absolute, when it may be read, with what the evaluation may read.
fn readable(call: &CallContext<'_>, path: &str) -> Result<(PathBuf, FileAccess), XPathError> {
    let access = access(call)?;
    let p = absolute(call, path)?;
    permitted(call, &access, &p)?;
    Ok((p, access))
}

fn metadata(path: &Path) -> Result<fs::Metadata, XPathError> {
    fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => file_error("not-found", format!("{} does not exist", path.display())),
        _ => io_error(format!("{}: {e}", path.display())),
    })
}

fn with_separator(path: &Path) -> String {
    let mut s = path.to_string_lossy().into_owned();
    if !s.ends_with(MAIN_SEPARATOR) {
        s.push(MAIN_SEPARATOR);
    }
    s
}

fn argument(a: &[Sequence], i: usize) -> Option<&Atomic> {
    a.get(i).and_then(|s| optional_atomic(s))
}

fn path_argument(a: &[Sequence], i: usize) -> &str {
    argument(a, i).and_then(Atomic::as_str).unwrap_or("")
}

fn string_item(s: impl Into<String>) -> Item {
    Item::Atomic(Atomic::string(s))
}

/// Whether n more octets may be read, made being what this call has read already: file:io-error past the host's
/// limit on a file, KXLM0003 past what the evaluation may still make.
fn room_for(call: &CallContext<'_>, access: &FileAccess, path: &Path, n: u64, made: u64) -> Result<(), XPathError> {
    if n > access.max_bytes {
        return Err(io_error(format!("{} is larger than the {} bytes a file may be read", path.display(), access.max_bytes)));
    }
    if n.saturating_add(made) > call.dynamic.bytes_left() {
        return Err(call.dynamic.charge(u64::MAX).err().unwrap_or_else(|| XPathError::new("KXLM0003", "the evaluation may not make that many bytes")));
    }
    Ok(())
}

/// The octets of the file at path from offset, length of them (all to the end when None). file:is-dir for a
/// folder, file:out-of-range past its end.
fn read_part(call: &CallContext<'_>, access: &FileAccess, path: &Path, offset: i64, length: Option<i64>, made: u64) -> Result<Vec<u8>, XPathError> {
    let m = metadata(path)?;
    if m.is_dir() {
        return Err(file_error("is-dir", format!("{} is a folder", path.display())));
    }
    let size = m.len();
    let start = u64::try_from(offset).ok().filter(|&o| o <= size);
    let Some(start) = start else {
        return Err(file_error("out-of-range", format!("the offset {offset} is outside the file's {size} bytes")));
    };
    let count = match length {
        None => size - start,
        Some(l) => match u64::try_from(l).ok().filter(|&l| l <= size - start) {
            Some(l) => l,
            None => return Err(file_error("out-of-range", format!("{l} bytes from {offset} are outside the file's {size} bytes"))),
        },
    };
    room_for(call, access, path, count, made)?;
    let failed = |e: std::io::Error| io_error(format!("cannot read {}: {e}", path.display()));
    let mut file = fs::File::open(path).map_err(failed)?;
    file.seek(SeekFrom::Start(start)).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(count).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() as u64 != count {
        return Err(io_error(format!("{} changed while it was read", path.display())));
    }
    Ok(bytes)
}

/// The text of the file named by a[0], in the encoding a[1] (UTF-8 when absent).
fn read_text_of(call: &mut CallContext<'_>, a: &[Sequence]) -> Result<String, XPathError> {
    let encoding = argument(a, 1).and_then(Atomic::as_str).unwrap_or("UTF-8").to_owned();
    let decoder = call.dynamic.resources.decoder.clone();
    check_encoding(&encoding, decoder.as_ref()).map_err(|e| file_error("unknown-encoding", e.message))?;
    let (path, access) = readable(call, path_argument(a, 0))?;
    let bytes = read_part(call, &access, &path, 0, None, 0)?;
    decode_named(&bytes, &encoding, decoder.as_ref()).map_err(|e| io_error(e.message))
}

/// Whether name matches pattern: '*' any characters, '?' one; on Windows whatever their case.
fn glob(pattern: &[char], name: &[char]) -> bool {
    let fold = |c: char| if cfg!(windows) { c.to_lowercase().next().unwrap_or(c) } else { c };
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || (pattern[p] != '*' && fold(pattern[p]) == fold(name[n]))) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((sp, sn)) = star {
            p = sp + 1;
            n = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// One thing found in a folder: its path from the folder listed (separator between parts, after a folder's
/// name), its own path, and whether it is a folder.
pub(crate) struct Found {
    pub relative: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// What the folder dir (absolute, folded) holds, in name order, its folders' contents too when recursive (a link to
/// a folder not gone into, nor a folder that may not be read). file:io-error when there are no read roots,
/// file:no-dir when dir is not a folder.
pub(crate) fn contents(call: &mut CallContext<'_>, access: &FileAccess, dir: &Path, recursive: bool, separator: char) -> Result<Vec<Found>, XPathError> {
    if access.read_roots.is_none() {
        return Err(io_error("a folder is listed only under the folders the host names for reading, and it has named none"));
    }
    if !fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Err(file_error("no-dir", format!("{} is not a folder", dir.display())));
    }
    let mut found = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        let failed = |e: std::io::Error| io_error(format!("cannot list {}: {e}", folder.display()));
        let mut here = Vec::new();
        for entry in fs::read_dir(&folder).map_err(failed)? {
            call.dynamic.tick()?;
            let entry = entry.map_err(failed)?;
            let link = entry.file_type().is_ok_and(|t| t.is_symlink());
            let path = entry.path();
            let is_dir = fs::metadata(&path).is_ok_and(|m| m.is_dir());
            here.push((entry.file_name().to_string_lossy().into_owned(), path, is_dir, link));
        }
        here.sort_by(|x, y| x.0.cmp(&y.0));
        let mut deeper = Vec::new();
        for (name, path, is_dir, link) in here {
            let mut relative = format!("{prefix}{name}");
            if is_dir {
                relative.push(separator);
            }
            if recursive && is_dir && !link && permitted(call, access, &path).is_ok() {
                deeper.push((path.clone(), relative.clone()));
            }
            found.push(Found { relative, path, is_dir });
            call.dynamic.check_length(found.len())?;
        }
        pending.extend(deeper.into_iter().rev());
    }
    Ok(found)
}

/// arch:from-files' entries for path: (its name in the archive, what it holds). A file is one entry, named path
/// as given (its separators made '/', "." parts dropped); a folder is an entry for each folder and file under it
/// (a folder's with no data), named path, '/', and their path from it. made is what this call has read already.
pub(crate) fn files_for_archive(call: &mut CallContext<'_>, path: &str, made: &mut u64) -> Result<Vec<(String, Vec<u8>)>, XPathError> {
    let (p, access) = readable(call, path)?;
    let m = metadata(&p)?;
    let name: Vec<&str> = path.split(['/', '\\']).filter(|s| *s != ".").collect();
    let name = name.join("/");
    if !m.is_dir() {
        let bytes = read_part(call, &access, &p, 0, None, *made)?;
        *made += bytes.len() as u64;
        return Ok(vec![(name, bytes)]);
    }
    let folder = if name.is_empty() || name.ends_with('/') { name } else { format!("{name}/") };
    let mut entries = Vec::new();
    for f in contents(call, &access, &p, true, '/')? {
        let entry = format!("{folder}{}", f.relative);
        if f.is_dir {
            entries.push((entry, Vec::new()));
        } else {
            permitted(call, &access, &f.path)?;
            let bytes = read_part(call, &access, &f.path, 0, None, *made)?;
            *made += bytes.len() as u64;
            entries.push((entry, bytes));
        }
    }
    Ok(entries)
}

/// A time read from the file system as an xs:dateTime in UTC, to the millisecond.
fn date_time(t: std::time::SystemTime) -> DateTimeValue {
    let millis: i128 = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i128,
        Err(e) => -(e.duration().as_millis() as i128),
    };
    let seconds = millis.div_euclid(1000);
    let fraction = millis.rem_euclid(1000);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    let whole = (of_day % 60) as i64;
    let second = if fraction == 0 { Decimal::from(whole) } else { Decimal::parse(&format!("{whole}.{fraction:03}")).unwrap_or_else(|| Decimal::from(whole)) };
    DateTimeValue {
        year: i64::try_from(year).unwrap_or(1970),
        month,
        day,
        hour: (of_day / 3600) as u8,
        minute: (of_day / 60 % 60) as u8,
        second,
        timezone: Some(0),
    }
}

// The functions.

fn exists(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (p, _) = readable(call, path_argument(a, 0))?;
    Ok(boolean_value(fs::metadata(p).is_ok()))
}

fn is_dir(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (p, _) = readable(call, path_argument(a, 0))?;
    Ok(boolean_value(fs::metadata(p).is_ok_and(|m| m.is_dir())))
}

fn is_file(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (p, _) = readable(call, path_argument(a, 0))?;
    Ok(boolean_value(fs::metadata(p).is_ok_and(|m| m.is_file())))
}

fn last_modified(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (p, _) = readable(call, path_argument(a, 0))?;
    let t = metadata(&p)?.modified().map_err(|e| io_error(format!("{}: {e}", p.display())))?;
    Ok(vec![Item::Atomic(Atomic::date_time(date_time(t), Type::DateTime))])
}

fn size(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (p, _) = readable(call, path_argument(a, 0))?;
    let m = metadata(&p)?;
    let n = if m.is_dir() { 0 } else { m.len() };
    Ok(vec![Item::Atomic(Atomic::integer(Integer::from(i64::try_from(n).unwrap_or(i64::MAX))))])
}

fn read_binary(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (p, access) = readable(call, path_argument(a, 0))?;
    // An integer too large for i64 is outside any file.
    let number = |i: usize| argument(a, i).map(|n| n.as_integer().and_then(Integer::as_i64).unwrap_or(i64::MAX));
    let offset = number(1).unwrap_or(0);
    Ok(binary(read_part(call, &access, &p, offset, number(2), 0)?))
}

fn read_text(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(string_of(read_text_of(call, a)?, Type::String))
}

/// file:read-text-lines: the lines as fn:unparsed-text-lines has them (split at x0A, x0D and x0Dx0A; no empty
/// line after a final newline).
fn read_text_lines(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let text = read_text_of(call, a)?;
    let mut lines = Sequence::new();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        call.dynamic.tick()?;
        let (line, after) = match rest.find(['\n', '\r']) {
            Some(i) => {
                let newline = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                (&rest[..i], &rest[i + newline..])
            }
            None => (rest, ""),
        };
        lines.push(string_item(line));
        call.dynamic.check_length(lines.len())?;
        rest = after;
    }
    Ok(lines)
}

fn list(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (dir, access) = readable(call, path_argument(a, 0))?;
    let recursive = argument(a, 1).and_then(Atomic::as_bool).unwrap_or(false);
    let pattern: Option<Vec<char>> = argument(a, 2).and_then(Atomic::as_str).map(|p| p.chars().collect());
    let found = contents(call, &access, &dir, recursive, MAIN_SEPARATOR)?;
    let matches = |f: &Found| {
        let Some(pattern) = &pattern else {
            return true;
        };
        let name = f.path.file_name().map(|n| n.to_string_lossy().chars().collect::<Vec<char>>()).unwrap_or_default();
        glob(pattern, &name)
    };
    Ok(found.iter().filter(|f| matches(f)).map(|f| string_item(f.relative.clone())).collect())
}

fn children(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (dir, access) = readable(call, path_argument(a, 0))?;
    let found = contents(call, &access, &dir, false, MAIN_SEPARATOR)?;
    Ok(found.iter().map(|f| string_item(if f.is_dir { with_separator(&f.path) } else { f.path.to_string_lossy().into_owned() })).collect())
}

/// file:name: what follows the path's last separator, separators at its end left out.
fn name(_: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let path = path_argument(a, 0).trim_end_matches(is_separator);
    let name = path.rsplit(is_separator).next().unwrap_or("");
    Ok(string_of(name, Type::String))
}

fn parent(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let p = absolute(call, path_argument(a, 0))?;
    Ok(p.parent().map_or_else(Sequence::new, |d| string_of(with_separator(d), Type::String)))
}

/// A canonical path as people write it: without Windows' \\?\ (or \\?\UNC\ for \\).
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

fn path_to_native(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (p, _) = readable(call, path_argument(a, 0))?;
    let real = fs::canonicalize(&p).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => file_error("not-found", format!("{} does not exist", p.display())),
        _ => io_error(format!("{}: {e}", p.display())),
    })?;
    let mut text = plain(&real);
    if fs::metadata(&real).is_ok_and(|m| m.is_dir()) && !text.ends_with(MAIN_SEPARATOR) {
        text.push(MAIN_SEPARATOR);
    }
    Ok(string_of(text, Type::String))
}

fn path_to_uri(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let path = path_argument(a, 0);
    let mut uri = file_uri_of(&absolute(call, path)?);
    if path.ends_with(is_separator) && !uri.ends_with('/') {
        uri.push('/');
    }
    Ok(string_of(uri, Type::AnyUri))
}

fn resolve_path(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let path = path_argument(a, 0);
    let p = absolute(call, path)?;
    // Whether it is a folder is looked at only where the path may be read.
    let folder = path.ends_with(is_separator)
        || call.dynamic.resources.file.as_ref().is_some_and(|access| permitted(call, access, &p).is_ok() && fs::metadata(&p).is_ok_and(|m| m.is_dir()));
    Ok(string_of(if folder { with_separator(&p) } else { p.to_string_lossy().into_owned() }, Type::String))
}

fn temp_dir(call: &mut CallContext<'_>, _: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let dir = access(call)?.temp_dir.ok_or_else(|| io_error("the host has given no temporary folder"))?;
    Ok(string_of(with_separator(&lexically_normal(&dir)), Type::String))
}

fn base_dir(call: &mut CallContext<'_>, _: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(base_folder(call).map_or_else(Sequence::new, |d| string_of(with_separator(&d), Type::String)))
}

fn current_dir(call: &mut CallContext<'_>, _: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let dir = current(call).ok_or_else(|| io_error("there is no current directory: the host has given none, and the static base URI is not a file"))?;
    Ok(string_of(with_separator(&dir), Type::String))
}

fn writes(local: &'static str) -> impl Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync + 'static {
    move |_, _| Err(XPathError::new("KXNI0001", format!("file:{local} writes files, which this version does not do")))
}

pub fn register_file_functions(library: &mut FunctionLibrary) {
    const NS: &str = FILE_NAMESPACE;
    const S: &str = "xs:string";
    const I: &str = "xs:integer";
    const B: &str = "xs:base64Binary";
    const BOOL: &str = "xs:boolean";
    const ITEMS: &str = "item()*";
    const STRINGS: &str = "xs:string*";
    const PARAMS: &str = "element(Q{http://www.w3.org/2010/xslt-xquery-serialization}serialization-parameters)";
    define(library, NS, "exists", &[S], exists);
    define(library, NS, "is-dir", &[S], is_dir);
    define(library, NS, "is-file", &[S], is_file);
    define(library, NS, "last-modified", &[S], last_modified);
    define(library, NS, "size", &[S], size);
    define(library, NS, "read-binary", &[S], read_binary);
    define(library, NS, "read-binary", &[S, I], read_binary);
    define(library, NS, "read-binary", &[S, I, I], read_binary);
    define(library, NS, "read-text", &[S], read_text);
    define(library, NS, "read-text", &[S, S], read_text);
    define(library, NS, "read-text-lines", &[S], read_text_lines);
    define(library, NS, "read-text-lines", &[S, S], read_text_lines);
    define(library, NS, "list", &[S], list);
    define(library, NS, "list", &[S, BOOL], list);
    define(library, NS, "list", &[S, BOOL, S], list);
    define(library, NS, "name", &[S], name);
    define(library, NS, "parent", &[S], parent);
    define(library, NS, "children", &[S], children);
    define(library, NS, "path-to-native", &[S], path_to_native);
    define(library, NS, "path-to-uri", &[S], path_to_uri);
    define(library, NS, "resolve-path", &[S], resolve_path);
    define(library, NS, "dir-separator", &[], |_, _| Ok(string_of(MAIN_SEPARATOR.to_string(), Type::String)));
    define(library, NS, "line-separator", &[], |_, _| Ok(string_of(if cfg!(windows) { "\r\n" } else { "\n" }, Type::String)));
    define(library, NS, "path-separator", &[], |_, _| Ok(string_of(if cfg!(windows) { ";" } else { ":" }, Type::String)));
    define(library, NS, "temp-dir", &[], temp_dir);
    define(library, NS, "base-dir", &[], base_dir);
    define(library, NS, "current-dir", &[], current_dir);
    // The ones that write.
    define(library, NS, "append", &[S, ITEMS], writes("append"));
    define(library, NS, "append", &[S, ITEMS, PARAMS], writes("append"));
    define(library, NS, "append-binary", &[S, B], writes("append-binary"));
    define(library, NS, "append-text", &[S, S], writes("append-text"));
    define(library, NS, "append-text", &[S, S, S], writes("append-text"));
    define(library, NS, "append-text-lines", &[S, STRINGS], writes("append-text-lines"));
    define(library, NS, "append-text-lines", &[S, STRINGS, S], writes("append-text-lines"));
    define(library, NS, "copy", &[S, S], writes("copy"));
    define(library, NS, "create-dir", &[S], writes("create-dir"));
    define(library, NS, "create-temp-dir", &[S, S], writes("create-temp-dir"));
    define(library, NS, "create-temp-dir", &[S, S, S], writes("create-temp-dir"));
    define(library, NS, "create-temp-file", &[S, S], writes("create-temp-file"));
    define(library, NS, "create-temp-file", &[S, S, S], writes("create-temp-file"));
    define(library, NS, "delete", &[S], writes("delete"));
    define(library, NS, "delete", &[S, BOOL], writes("delete"));
    define(library, NS, "move", &[S, S], writes("move"));
    define(library, NS, "write", &[S, ITEMS], writes("write"));
    define(library, NS, "write", &[S, ITEMS, PARAMS], writes("write"));
    define(library, NS, "write-binary", &[S, B], writes("write-binary"));
    define(library, NS, "write-binary", &[S, B, I], writes("write-binary"));
    define(library, NS, "write-text", &[S, S], writes("write-text"));
    define(library, NS, "write-text", &[S, S, S], writes("write-text"));
    define(library, NS, "write-text-lines", &[S, STRINGS], writes("write-text-lines"));
    define(library, NS, "write-text-lines", &[S, STRINGS, S], writes("write-text-lines"));
}
