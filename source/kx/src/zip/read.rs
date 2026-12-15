//! Reading a zip archive from its bytes: the end of central directory record (and the Zip64 one where there is
//! one), the central directory, each entry's local header; then an entry's data, stored or inflated, its size and
//! CRC-32 checked. Everything is checked when the archive is opened that can be without opening the entries:
//! offsets and lengths inside the bytes, the local headers where the central directory says, entries that do not
//! overlap (an archive whose entries share their data is a way of making a small archive open to a great deal).

use super::crc32::Crc32;
use super::inflate::inflate;
use super::{DosTime, Failure, ZipError};

const LOCAL_HEADER: u32 = 0x0403_4B50;
const CENTRAL_HEADER: u32 = 0x0201_4B50;
const END_OF_CENTRAL: u32 = 0x0605_4B50;
const ZIP64_END: u32 = 0x0606_4B50;
const ZIP64_LOCATOR: u32 = 0x0706_4B50;

/// An entry, as the central directory describes it.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Its name, decoded (UTF-8 when its flag says so, the Info-ZIP Unicode path field when there is a good one,
    /// else the caller's decoder or code page 437).
    pub name: String,
    /// Its name as the archive has it.
    pub raw_name: Vec<u8>,
    /// 0: stored; 8: DEFLATE; others are not read.
    pub method: u16,
    pub flags: u16,
    pub crc: u32,
    pub compressed_size: u64,
    pub size: u64,
    pub modified: DosTime,
    /// A directory: the name ends with a slash.
    pub is_dir: bool,
    /// Where its local header begins in the archive.
    local: usize,
    /// Where its compressed data begins in the archive.
    data_start: usize,
}

impl Entry {
    pub fn encrypted(&self) -> bool {
        self.flags & 1 != 0
    }
}

/// Decodes a name not marked UTF-8 (None: it cannot).
pub type NameDecoder<'d> = &'d dyn Fn(&[u8]) -> Option<String>;

pub struct ReadOptions<'d> {
    /// At most this many entries (more is a "too-large" error).
    pub max_entries: usize,
    /// For a name not marked UTF-8 that is not ASCII: its text (None: code page 437).
    pub name_decoder: Option<NameDecoder<'d>>,
}

impl Default for ReadOptions<'_> {
    fn default() -> Self {
        Self { max_entries: 1 << 20, name_decoder: None }
    }
}

/// An archive opened: its entries in central directory order.
pub struct Archive<'a> {
    bytes: &'a [u8],
    pub entries: Vec<Entry>,
}

fn bad(message: impl Into<String>) -> ZipError {
    ZipError::new("read-error", message)
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, ZipError> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| bad("the archive ends too soon"))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, ZipError> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| bad("the archive ends too soon"))
}

fn u64_at(b: &[u8], at: usize) -> Result<u64, ZipError> {
    b.get(at..at + 8).map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])).ok_or_else(|| bad("the archive ends too soon"))
}

fn offset(v: u64, what: &str) -> Result<usize, ZipError> {
    usize::try_from(v).map_err(|_| bad(format!("the archive's {what} is out of range")))
}

/// Code page 437's characters for 0x80..=0xFF (the bytes below are ASCII).
const CP437_HIGH: &str = "\u{C7}\u{FC}\u{E9}\u{E2}\u{E4}\u{E0}\u{E5}\u{E7}\u{EA}\u{EB}\u{E8}\u{EF}\u{EE}\u{EC}\u{C4}\u{C5}\u{C9}\u{E6}\u{C6}\u{F4}\u{F6}\u{F2}\u{FB}\u{F9}\u{FF}\u{D6}\u{DC}\u{A2}\u{A3}\u{A5}\u{20A7}\u{192}\u{E1}\u{ED}\u{F3}\u{FA}\u{F1}\u{D1}\u{AA}\u{BA}\u{BF}\u{2310}\u{AC}\u{BD}\u{BC}\u{A1}\u{AB}\u{BB}\u{2591}\u{2592}\u{2593}\u{2502}\u{2524}\u{2561}\u{2562}\u{2556}\u{2555}\u{2563}\u{2551}\u{2557}\u{255D}\u{255C}\u{255B}\u{2510}\u{2514}\u{2534}\u{252C}\u{251C}\u{2500}\u{253C}\u{255E}\u{255F}\u{255A}\u{2554}\u{2569}\u{2566}\u{2560}\u{2550}\u{256C}\u{2567}\u{2568}\u{2564}\u{2565}\u{2559}\u{2558}\u{2552}\u{2553}\u{256B}\u{256A}\u{2518}\u{250C}\u{2588}\u{2584}\u{258C}\u{2590}\u{2580}\u{3B1}\u{DF}\u{393}\u{3C0}\u{3A3}\u{3C3}\u{B5}\u{3C4}\u{3A6}\u{398}\u{3A9}\u{3B4}\u{221E}\u{3C6}\u{3B5}\u{2229}\u{2261}\u{B1}\u{2265}\u{2264}\u{2320}\u{2321}\u{F7}\u{2248}\u{B0}\u{2219}\u{B7}\u{221A}\u{207F}\u{B2}\u{25A0}\u{A0}";

fn cp437(raw: &[u8]) -> String {
    let high: Vec<char> = CP437_HIGH.chars().collect();
    raw.iter().map(|&b| if b < 0x80 { char::from(b) } else { high[usize::from(b - 0x80)] }).collect()
}

/// The end of central directory record: where it is, searching back from the end over the longest comment.
fn find_end(b: &[u8]) -> Result<usize, ZipError> {
    if b.len() < 22 {
        return Err(bad("the data is too short to be a zip archive"));
    }
    let lowest = b.len().saturating_sub(22 + 0xFFFF);
    let mut at = b.len() - 22;
    loop {
        if u32_at(b, at)? == END_OF_CENTRAL && usize::from(u16_at(b, at + 20)?) == b.len() - at - 22 {
            return Ok(at);
        }
        if at == lowest {
            return Err(bad("the data has no end of central directory record: it is not a zip archive"));
        }
        at -= 1;
    }
}

/// The Info-ZIP Unicode path extra field (0x7075) of a name, when its CRC is the raw name's.
fn unicode_path(extra: &[u8], raw: &[u8]) -> Option<String> {
    let mut at = 0;
    while at + 4 <= extra.len() {
        let id = u16::from_le_bytes([extra[at], extra[at + 1]]);
        let len = usize::from(u16::from_le_bytes([extra[at + 2], extra[at + 3]]));
        let data = extra.get(at + 4..at + 4 + len)?;
        if id == 0x7075 && data.len() >= 5 && data[0] == 1 {
            let crc = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
            if crc == super::crc32(raw) {
                return String::from_utf8(data[5..].to_vec()).ok();
            }
        }
        at += 4 + len;
    }
    None
}

/// The Zip64 extended information field (0x0001): the 64-bit values for the fields that are all ones, in order.
fn zip64_fields(extra: &[u8], size: &mut u64, compressed: &mut u64, local: &mut u64) -> Result<(), ZipError> {
    let mut at = 0;
    while at + 4 <= extra.len() {
        let id = u16::from_le_bytes([extra[at], extra[at + 1]]);
        let len = usize::from(u16::from_le_bytes([extra[at + 2], extra[at + 3]]));
        let data = extra.get(at + 4..at + 4 + len).ok_or_else(|| bad("an entry's extra field runs past its end"))?;
        if id == 0x0001 {
            let mut k = 0;
            for field in [size, compressed, local] {
                if *field == 0xFFFF_FFFF {
                    *field = u64_at(data, k).map_err(|_| bad("an entry's Zip64 field is too short"))?;
                    k += 8;
                }
            }
            return Ok(());
        }
        at += 4 + len;
    }
    Ok(())
}

/// The archive in bytes, its central directory read and checked.
pub fn open<'a>(bytes: &'a [u8], options: &ReadOptions<'_>) -> Result<Archive<'a>, ZipError> {
    let end = find_end(bytes)?;
    let disk = u16_at(bytes, end + 4)?;
    let cd_disk = u16_at(bytes, end + 6)?;
    let mut count = u64::from(u16_at(bytes, end + 10)?);
    let mut cd_size = u64::from(u32_at(bytes, end + 12)?);
    let mut cd_offset = u64::from(u32_at(bytes, end + 16)?);
    let mut cd_limit = end;
    if end >= 20 && u32_at(bytes, end - 20)? == ZIP64_LOCATOR {
        let z = offset(u64_at(bytes, end - 20 + 8)?, "Zip64 end record offset")?;
        if z > end - 20 || u32_at(bytes, z)? != ZIP64_END {
            return Err(bad("the archive's Zip64 end of central directory record is not where its locator says"));
        }
        count = u64_at(bytes, z + 32)?;
        cd_size = u64_at(bytes, z + 40)?;
        cd_offset = u64_at(bytes, z + 48)?;
        cd_limit = z;
    } else if disk != 0 || cd_disk != 0 {
        return Err(ZipError::new("unsupported", "the archive is split over several files"));
    }
    if count > options.max_entries as u64 {
        return Err(ZipError::new("too-large", format!("the archive has {count} entries, more than the limit of {}", options.max_entries)));
    }
    let cd_start = offset(cd_offset, "central directory offset")?;
    let cd_end = cd_start.checked_add(offset(cd_size, "central directory size")?).filter(|&e| e <= cd_limit).ok_or_else(|| bad("the archive's central directory runs past its end record"))?;
    let mut entries = Vec::with_capacity(count as usize);
    let mut at = cd_start;
    for _ in 0..count {
        if at + 46 > cd_end || u32_at(bytes, at)? != CENTRAL_HEADER {
            return Err(bad("the archive's central directory has fewer entries than it says, or a damaged one"));
        }
        let flags = u16_at(bytes, at + 8)?;
        let method = u16_at(bytes, at + 10)?;
        let modified = DosTime { time: u16_at(bytes, at + 12)?, date: u16_at(bytes, at + 14)? };
        let crc = u32_at(bytes, at + 16)?;
        let mut compressed_size = u64::from(u32_at(bytes, at + 20)?);
        let mut size = u64::from(u32_at(bytes, at + 24)?);
        let name_len = usize::from(u16_at(bytes, at + 28)?);
        let extra_len = usize::from(u16_at(bytes, at + 30)?);
        let comment_len = usize::from(u16_at(bytes, at + 32)?);
        let mut local = u64::from(u32_at(bytes, at + 42)?);
        let next = at + 46 + name_len + extra_len + comment_len;
        if next > cd_end {
            return Err(bad("an entry of the archive's central directory runs past its end"));
        }
        let raw_name = bytes[at + 46..at + 46 + name_len].to_vec();
        let extra = &bytes[at + 46 + name_len..at + 46 + name_len + extra_len];
        zip64_fields(extra, &mut size, &mut compressed_size, &mut local)?;
        let name = if flags & (1 << 11) != 0 {
            String::from_utf8(raw_name.clone()).map_err(|_| bad("an entry's name is marked UTF-8 and is not"))?
        } else if let Some(name) = unicode_path(extra, &raw_name) {
            name
        } else if raw_name.is_ascii() {
            String::from_utf8_lossy(&raw_name).into_owned()
        } else {
            options.name_decoder.and_then(|d| d(&raw_name)).unwrap_or_else(|| cp437(&raw_name))
        };
        // The local header: its signature, and where the data begins after its own name and extra field.
        let l = offset(local, "local header offset")?;
        if l.checked_add(30).is_none_or(|e| e > cd_start) || u32_at(bytes, l)? != LOCAL_HEADER {
            return Err(bad(format!("the local header of {name} is not where the central directory says")));
        }
        let data_start = l + 30 + usize::from(u16_at(bytes, l + 26)?) + usize::from(u16_at(bytes, l + 28)?);
        if data_start.checked_add(offset(compressed_size, "entry size")?).is_none_or(|e| e > cd_start) {
            return Err(bad(format!("the data of {name} runs past the start of the central directory")));
        }
        let is_dir = name.ends_with('/');
        entries.push(Entry { name, raw_name, method, flags, crc, compressed_size, size, modified, is_dir, local: l, data_start });
        at = next;
    }
    // No two entries' local headers and data may overlap.
    let mut spans: Vec<(usize, usize)> = entries.iter().map(|e| (e.local, e.data_start + e.compressed_size as usize)).collect();
    spans.sort_unstable();
    for pair in spans.windows(2) {
        if pair[1].0 < pair[0].1 {
            return Err(bad("two entries of the archive overlap"));
        }
    }
    Ok(Archive { bytes, entries })
}

impl Archive<'_> {
    /// The index of the entry named name (the last one, when there are several of that name).
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().rposition(|e| e.name == name)
    }

    /// The compressed bytes of entry index, as the archive has them.
    pub fn raw_data(&self, index: usize) -> &[u8] {
        let e = &self.entries[index];
        &self.bytes[e.data_start..e.data_start + e.compressed_size as usize]
    }

    /// What entry index holds: at most limit bytes ("too-large" when its size says more), stored or inflated, its
    /// size and CRC-32 checked ("entry-data-mismatch"); progress as inflate calls it.
    pub fn extract<E>(&self, index: usize, limit: usize, progress: &mut dyn FnMut(usize) -> Result<(), E>) -> Result<Vec<u8>, Failure<E>> {
        let e = &self.entries[index];
        if e.encrypted() {
            return Err(Failure::Zip(ZipError::new("unsupported", format!("{} is encrypted", e.name))));
        }
        if e.size > limit as u64 {
            return Err(Failure::Zip(ZipError::new("too-large", format!("{} opens to {} bytes, more than the limit of {limit}", e.name, e.size))));
        }
        let size = e.size as usize;
        let raw = self.raw_data(index);
        let data = match e.method {
            0 => raw.to_vec(),
            8 => match inflate(raw, size, progress) {
                Ok(data) => data,
                Err(Failure::Zip(z)) if z.code == "too-large" => return Err(Failure::Zip(mismatch(&e.name, "opens to more than its size"))),
                Err(f) => return Err(f),
            },
            m => return Err(Failure::Zip(ZipError::new("unsupported", format!("{} is compressed with method {m}; only stored (0) and DEFLATE (8) are read", e.name)))),
        };
        if data.len() != size {
            return Err(Failure::Zip(mismatch(&e.name, "does not have the size the archive says")));
        }
        let mut crc = Crc32::default();
        crc.update(&data);
        if crc.value() != e.crc {
            return Err(Failure::Zip(mismatch(&e.name, "does not have the CRC-32 the archive says")));
        }
        Ok(data)
    }
}

fn mismatch(name: &str, what: &str) -> ZipError {
    ZipError::new("entry-data-mismatch", format!("the data of {name} {what}"))
}
