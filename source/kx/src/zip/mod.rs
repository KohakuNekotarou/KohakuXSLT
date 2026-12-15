//! Zip archives (PKWARE APPNOTE 6.3), independent of XPath: reading one from its bytes (read.rs) and writing one
//! (write.rs), with DEFLATE (inflate.rs, deflate.rs, RFC 1951) and CRC-32 (crc32.rs); and gzip files (gzip.rs, RFC
//! 1952), which use the same DEFLATE and CRC-32. Nothing here recurses, every offset and length read from an archive
//! is checked against the bytes there are before it is used, and what an entry opens to may not pass a limit the
//! caller sets: a damaged or hostile archive is an error, never a crash, a read out of range or memory without end.
//! Encryption, and methods other than stored and DEFLATE, are errors for the entries that use them.

pub mod crc32;
pub mod deflate;
pub mod gzip;
pub mod inflate;
pub mod read;
pub mod write;
#[cfg(test)]
mod tests;

pub use crc32::crc32;
pub use deflate::deflate;
pub use inflate::{inflate, inflate_prefix};
pub use read::{Archive, Entry, NameDecoder, ReadOptions, open};
pub use write::{Content, NewEntry, check_name, write};

/// What went wrong with an archive. code: "read-error" (the bytes are not a zip archive this module reads),
/// "entry-data-mismatch" (an entry's data does not match what the archive says of it: its size or CRC),
/// "too-large" (an entry opens to more than the caller's limit), "unsupported" (an encrypted entry, a method other
/// than stored and DEFLATE, a split archive), "bad-name" (a name a new entry may not have).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipError {
    pub code: &'static str,
    pub message: String,
}

impl ZipError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

/// Why opening data stopped: the data itself, or the caller's progress function (with its error).
#[derive(Debug)]
pub enum Failure<E> {
    Zip(ZipError),
    Stopped(E),
}

/// The MS-DOS date and time an entry carries (APPNOTE section 4.4.6): to the even second, from 1980 to 2107.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DosTime {
    pub time: u16,
    pub date: u16,
}

impl DosTime {
    /// 1980-01-01T00:00:00, the earliest a zip entry can say: what a new entry carries unless it is given another,
    /// so that the same entries always make the same bytes.
    pub const EARLIEST: DosTime = DosTime { time: 0, date: (1 << 5) | 1 };

    /// The time of year, month (1-12), day (1-31), hour, minute and second; None outside 1980..=2107 or for a
    /// field out of range. Odd seconds go down to the even second before.
    pub fn new(year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> Option<DosTime> {
        if !(1980..=2107).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        Some(DosTime { time: ((hour << 11) | (minute << 5) | (second / 2)) as u16, date: ((((year - 1980) as u32) << 9) | (month << 5) | day) as u16 })
    }

    /// (year, month, day, hour, minute, second) as written; a field out of range is given as it is.
    pub fn fields(self) -> (i64, u32, u32, u32, u32, u32) {
        let (t, d) = (u32::from(self.time), u32::from(self.date));
        (1980 + i64::from(d >> 9), (d >> 5) & 0xF, d & 0x1F, t >> 11, (t >> 5) & 0x3F, (t & 0x1F) * 2)
    }
}
