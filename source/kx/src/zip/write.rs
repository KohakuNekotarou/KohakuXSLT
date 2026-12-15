//! Writing a zip archive: the entries in the order given, each stored or compressed with DEFLATE as asked, names
//! in UTF-8 with the flag that says so, Zip64 records only where a size, an offset or the number of entries needs
//! them. Nothing varies but what the entries are: the same entries make the same bytes.

use std::borrow::Cow;

use super::crc32::crc32;
use super::deflate::deflate;
use super::{DosTime, ZipError};

/// What a new entry holds.
pub enum Content<'a> {
    /// Its data, stored when compress is false, else compressed with DEFLATE (stored after all when that is no
    /// smaller).
    Data { bytes: Cow<'a, [u8]>, compress: bool },
    /// An entry of another archive, its compressed bytes copied as they are.
    Raw { method: u16, crc: u32, size: u64, compressed: &'a [u8] },
}

pub struct NewEntry<'a> {
    /// Its name: segments separated by "/", a directory's ending with one.
    pub name: String,
    pub content: Content<'a>,
    pub modified: DosTime,
}

/// Whether a new entry may have name: not empty, no backslash, no absolute path or drive, no "." or ".." segment,
/// no empty segment but a directory's trailing slash, no control character, at most 65535 bytes.
pub fn check_name(name: &str) -> Result<(), ZipError> {
    let bad = |why: &str| Err(ZipError::new("bad-name", format!("an entry may not be named {name:?}: {why}")));
    if name.is_empty() {
        return bad("the name is empty");
    }
    if name.len() > 0xFFFF {
        return bad("the name is longer than 65535 bytes");
    }
    if name.contains('\\') {
        return bad("names separate their parts with /, not \\");
    }
    if name.chars().any(char::is_control) {
        return bad("the name has a control character");
    }
    if name.starts_with('/') || name.as_bytes().get(1) == Some(&b':') {
        return bad("the name is an absolute path");
    }
    let body = name.strip_suffix('/').unwrap_or(name);
    if body.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
        return bad("a part of the name is empty, . or ..");
    }
    Ok(())
}

struct Written {
    name: String,
    method: u16,
    crc: u32,
    size: u64,
    compressed: u64,
    local: u64,
    modified: DosTime,
}

fn needs_zip64(w: &Written) -> bool {
    w.size >= 0xFFFF_FFFF || w.compressed >= 0xFFFF_FFFF || w.local >= 0xFFFF_FFFF
}

/// The archive of entries, in their order: "bad-name" for a name check_name refuses or one that another entry
/// has already (ignoring ASCII case, as the file systems an archive is opened on often do).
pub fn write(entries: Vec<NewEntry<'_>>) -> Result<Vec<u8>, ZipError> {
    let mut seen = std::collections::HashSet::new();
    for e in &entries {
        check_name(&e.name)?;
        if !seen.insert(e.name.to_ascii_lowercase()) {
            return Err(ZipError::new("bad-name", format!("two entries are named {:?}", e.name)));
        }
    }
    let mut out = Vec::new();
    let mut written = Vec::with_capacity(entries.len());
    for e in entries {
        let (method, crc, size, data): (u16, u32, u64, Cow<'_, [u8]>) = match e.content {
            Content::Data { bytes, compress } => {
                let crc = crc32(&bytes);
                let size = bytes.len() as u64;
                let packed = if compress && !bytes.is_empty() && !e.name.ends_with('/') { Some(deflate(&bytes)) } else { None };
                match packed {
                    Some(p) if p.len() < bytes.len() => (8, crc, size, Cow::Owned(p)),
                    _ => (0, crc, size, bytes),
                }
            }
            Content::Raw { method, crc, size, compressed } => (method, crc, size, Cow::Borrowed(compressed)),
        };
        let w = Written { name: e.name, method, crc, size, compressed: data.len() as u64, local: out.len() as u64, modified: e.modified };
        let zip64 = w.size >= 0xFFFF_FFFF || w.compressed >= 0xFFFF_FFFF;
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&(if zip64 { 45u16 } else { 20u16 }).to_le_bytes());
        out.extend_from_slice(&(1u16 << 11).to_le_bytes());
        out.extend_from_slice(&w.method.to_le_bytes());
        out.extend_from_slice(&w.modified.time.to_le_bytes());
        out.extend_from_slice(&w.modified.date.to_le_bytes());
        out.extend_from_slice(&w.crc.to_le_bytes());
        let (c32, s32) = if zip64 { (0xFFFF_FFFFu32, 0xFFFF_FFFFu32) } else { (w.compressed as u32, w.size as u32) };
        out.extend_from_slice(&c32.to_le_bytes());
        out.extend_from_slice(&s32.to_le_bytes());
        out.extend_from_slice(&(w.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(if zip64 { 20u16 } else { 0u16 }).to_le_bytes());
        out.extend_from_slice(w.name.as_bytes());
        if zip64 {
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&16u16.to_le_bytes());
            out.extend_from_slice(&w.size.to_le_bytes());
            out.extend_from_slice(&w.compressed.to_le_bytes());
        }
        out.extend_from_slice(&data);
        written.push(w);
    }
    let cd_start = out.len() as u64;
    for w in &written {
        let big = needs_zip64(w);
        let mut extra = Vec::new();
        if w.size >= 0xFFFF_FFFF {
            extra.extend_from_slice(&w.size.to_le_bytes());
        }
        if w.compressed >= 0xFFFF_FFFF {
            extra.extend_from_slice(&w.compressed.to_le_bytes());
        }
        if w.local >= 0xFFFF_FFFF {
            extra.extend_from_slice(&w.local.to_le_bytes());
        }
        let clip = |v: u64| if v >= 0xFFFF_FFFF { 0xFFFF_FFFFu32 } else { v as u32 };
        let version: u16 = if big { 45 } else { 20 };
        out.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&(1u16 << 11).to_le_bytes());
        out.extend_from_slice(&w.method.to_le_bytes());
        out.extend_from_slice(&w.modified.time.to_le_bytes());
        out.extend_from_slice(&w.modified.date.to_le_bytes());
        out.extend_from_slice(&w.crc.to_le_bytes());
        out.extend_from_slice(&clip(w.compressed).to_le_bytes());
        out.extend_from_slice(&clip(w.size).to_le_bytes());
        out.extend_from_slice(&(w.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(if extra.is_empty() { 0 } else { extra.len() as u16 + 4 }).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment length
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        out.extend_from_slice(&(if w.name.ends_with('/') { 0x10u32 } else { 0 }).to_le_bytes());
        out.extend_from_slice(&clip(w.local).to_le_bytes());
        out.extend_from_slice(w.name.as_bytes());
        if !extra.is_empty() {
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            out.extend_from_slice(&extra);
        }
    }
    let cd_size = out.len() as u64 - cd_start;
    let count = written.len() as u64;
    if count >= 0xFFFF || cd_start >= 0xFFFF_FFFF || cd_size >= 0xFFFF_FFFF {
        let z = out.len() as u64;
        out.extend_from_slice(&0x0606_4B50u32.to_le_bytes());
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_start.to_le_bytes());
        out.extend_from_slice(&0x0706_4B50u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&z.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
    }
    let clip16 = |v: u64| if v >= 0xFFFF { 0xFFFFu16 } else { v as u16 };
    let clip32 = |v: u64| if v >= 0xFFFF_FFFF { 0xFFFF_FFFFu32 } else { v as u32 };
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&clip16(count).to_le_bytes());
    out.extend_from_slice(&clip16(count).to_le_bytes());
    out.extend_from_slice(&clip32(cd_size).to_le_bytes());
    out.extend_from_slice(&clip32(cd_start).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}
