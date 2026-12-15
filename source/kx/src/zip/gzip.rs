//! gzip (RFC 1952): a file of members one after another, each a header (with an optional original file name, in
//! ISO 8859-1, and a modification time in seconds since 1970 UTC, 0 for none), DEFLATE data and a trailer (the
//! CRC-32 and the size, modulo 2^32, of what it holds). A gzip file has no index, so reading one inflates every
//! member: what they open to together may not pass the caller's limit. Writing is deterministic: no time unless
//! one is given, no operating system (255), no extra field.

use super::crc32::crc32;
use super::deflate::deflate;
use super::inflate::inflate_prefix;
use super::{Failure, ZipError};

/// One member of a gzip file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its original file name, if the header has one.
    pub name: Option<String>,
    /// Its modification time in seconds since 1970-01-01T00:00:00Z; 0 when the header has none.
    pub modified: u32,
    /// What it holds.
    pub data: Vec<u8>,
    /// How many bytes its compressed data took.
    pub compressed_size: u64,
}

/// Whether bytes start as a gzip file does.
pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1F, 0x8B])
}

fn bad(message: impl Into<String>) -> ZipError {
    ZipError::new("read-error", message)
}

const FHCRC: u8 = 2;
const FEXTRA: u8 = 4;
const FNAME: u8 = 8;
const FCOMMENT: u8 = 16;

/// The members of the gzip file bytes, each inflated and checked against its trailer; at most limit bytes in all
/// ("too-large" past it), progress as inflate calls it. An empty input, or bytes after the last member that do not
/// start another, are a "read-error".
pub fn read<E>(bytes: &[u8], limit: usize, progress: &mut dyn FnMut(usize) -> Result<(), E>) -> Result<Vec<Member>, Failure<E>> {
    let mut members = Vec::new();
    let mut at = 0;
    let mut left = limit;
    if bytes.is_empty() {
        return Err(Failure::Zip(bad("the data is empty, not a gzip file")));
    }
    while at < bytes.len() {
        let (name, modified, start) = header(bytes, at).map_err(Failure::Zip)?;
        let (data, used) = match inflate_prefix(&bytes[start..], left, progress) {
            Ok(r) => r,
            Err(Failure::Zip(z)) if z.code == "too-large" => {
                return Err(Failure::Zip(ZipError::new("too-large", format!("the gzip file opens to more than the limit of {limit} bytes"))));
            }
            Err(f) => return Err(f),
        };
        let trailer = bytes.get(start + used..start + used + 8).ok_or_else(|| Failure::Zip(bad("a gzip member ends without its trailer")))?;
        let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        let size = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
        if crc32(&data) != crc || data.len() as u32 != size {
            return Err(Failure::Zip(ZipError::new("entry-data-mismatch", "the data of a gzip member does not match the CRC-32 or size of its trailer")));
        }
        left -= data.len();
        members.push(Member { name, modified, data, compressed_size: used as u64 });
        at = start + used + 8;
    }
    Ok(members)
}

/// The header of the member at at: its name, its time and where its compressed data starts.
fn header(bytes: &[u8], at: usize) -> Result<(Option<String>, u32, usize), ZipError> {
    let h = bytes.get(at..at + 10).ok_or_else(|| bad("the data ends inside a gzip header"))?;
    if h[0] != 0x1F || h[1] != 0x8B {
        return Err(bad(format!("the bytes at {at} do not start a gzip member")));
    }
    if h[2] != 8 {
        return Err(ZipError::new("unsupported", format!("a gzip member uses compression method {}; only DEFLATE (8) is read", h[2])));
    }
    let flags = h[3];
    if flags & 0xE0 != 0 {
        return Err(bad("a gzip header has reserved flags set"));
    }
    let modified = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
    let mut p = at + 10;
    if flags & FEXTRA != 0 {
        let len = bytes.get(p..p + 2).ok_or_else(|| bad("the data ends inside a gzip header"))?;
        p += 2 + usize::from(u16::from_le_bytes([len[0], len[1]]));
        if p > bytes.len() {
            return Err(bad("the data ends inside a gzip header's extra field"));
        }
    }
    let zero_ended = |p: &mut usize| -> Result<Vec<u8>, ZipError> {
        let rest = bytes.get(*p..).unwrap_or(&[]);
        let end = rest.iter().position(|&b| b == 0).ok_or_else(|| bad("a gzip header's name or comment has no end"))?;
        let field = rest[..end].to_vec();
        *p += end + 1;
        Ok(field)
    };
    // ISO 8859-1: each byte is the code point of the same number.
    let name = if flags & FNAME != 0 { Some(zero_ended(&mut p)?.into_iter().map(char::from).collect()) } else { None };
    if flags & FCOMMENT != 0 {
        zero_ended(&mut p)?;
    }
    if flags & FHCRC != 0 {
        let check = bytes.get(p..p + 2).ok_or_else(|| bad("the data ends inside a gzip header"))?;
        if u16::from_le_bytes([check[0], check[1]]) != crc32(&bytes[at..p]) as u16 {
            return Err(bad("a gzip header does not match its CRC-16"));
        }
        p += 2;
    }
    if p > bytes.len() {
        return Err(bad("the data ends inside a gzip header"));
    }
    Ok((name, modified, p))
}

/// A member to write: an optional name (characters of ISO 8859-1, no NUL), a time (0: none) and the data.
pub struct NewMember<'a> {
    pub name: Option<String>,
    pub modified: u32,
    pub data: &'a [u8],
}

/// The gzip file of members, in their order; "bad-name" for a name ISO 8859-1 cannot write or that holds a NUL.
pub fn write(members: &[NewMember<'_>]) -> Result<Vec<u8>, ZipError> {
    let mut out = Vec::new();
    for m in members {
        let name: Option<Vec<u8>> = match &m.name {
            None => None,
            Some(n) => Some(
                n.chars()
                    .map(|c| u8::try_from(u32::from(c)).ok().filter(|&b| b != 0))
                    .collect::<Option<Vec<u8>>>()
                    .ok_or_else(|| ZipError::new("bad-name", format!("a gzip member's name is written in ISO 8859-1, which cannot hold {n:?}")))?,
            ),
        };
        out.extend_from_slice(&[0x1F, 0x8B, 8, if name.is_some() { FNAME } else { 0 }]);
        out.extend_from_slice(&m.modified.to_le_bytes());
        out.extend_from_slice(&[0, 255]);
        if let Some(name) = name {
            out.extend_from_slice(&name);
            out.push(0);
        }
        out.extend_from_slice(&deflate(m.data));
        out.extend_from_slice(&crc32(m.data).to_le_bytes());
        out.extend_from_slice(&(m.data.len() as u32).to_le_bytes());
    }
    Ok(out)
}
