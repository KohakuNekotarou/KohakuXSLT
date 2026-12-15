//! DEFLATE decompression (RFC 1951): stored, fixed-Huffman and dynamic-Huffman blocks. Canonical codes are decoded
//! a bit at a time from per-length counts (as zlib's puff does): no tables to build wrong, nothing recursive. Every
//! read is checked against the input's end and every copy against what is written so far; the output may not grow
//! past a limit the caller sets, and the caller is asked now and then whether to go on.

use super::{Failure, ZipError};

const MAX_BITS: usize = 15;

/// How often (in bytes written) the caller's progress function is called.
const PROGRESS_EVERY: usize = 1 << 16;

struct Bits<'a> {
    input: &'a [u8],
    pos: usize,
    buffer: u32,
    count: u32,
}

fn truncated() -> ZipError {
    ZipError::new("read-error", "the compressed data ends too soon")
}

impl Bits<'_> {
    fn need(&mut self, n: u32) -> Result<u32, ZipError> {
        while self.count < n {
            let byte = *self.input.get(self.pos).ok_or_else(truncated)?;
            self.pos += 1;
            self.buffer |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let value = self.buffer & ((1u32 << n) - 1);
        self.buffer >>= n;
        self.count -= n;
        Ok(value)
    }

    fn align(&mut self) {
        self.buffer = 0;
        self.count = 0;
    }
}

/// A canonical Huffman code: how many codes of each length, and the symbols in code order.
struct Huffman {
    counts: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
}

impl Huffman {
    /// The code for the code lengths of symbols 0..lengths.len(); an over-subscribed set is an error, an
    /// incomplete one is allowed only where RFC 1951 allows it (a single distance code), which decode catches.
    fn new(lengths: &[u8]) -> Result<Self, ZipError> {
        let mut counts = [0u16; MAX_BITS + 1];
        for &l in lengths {
            counts[usize::from(l)] += 1;
        }
        counts[0] = 0;
        let mut left: i32 = 1;
        for &count in &counts[1..] {
            left <<= 1;
            left -= i32::from(count);
            if left < 0 {
                return Err(ZipError::new("read-error", "the compressed data has an over-subscribed Huffman code"));
            }
        }
        let mut offsets = [0u16; MAX_BITS + 2];
        for len in 1..=MAX_BITS {
            offsets[len + 1] = offsets[len] + counts[len];
        }
        let mut symbols = vec![0u16; usize::from(offsets[MAX_BITS + 1])];
        for (symbol, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[usize::from(offsets[usize::from(l)])] = symbol as u16;
                offsets[usize::from(l)] += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, ZipError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAX_BITS {
            code |= bits.need(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(ZipError::new("read-error", "the compressed data has a code its Huffman table does not define"))
    }
}

const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

pub(super) const LENGTHS: (&[u16], &[u8]) = (&LENGTH_BASE, &LENGTH_EXTRA);
pub(super) const DISTANCES: (&[u16], &[u8]) = (&DIST_BASE, &DIST_EXTRA);

/// The order code length code lengths come in (RFC 1951 section 3.2.7).
pub(super) const CODE_LENGTH_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// The fixed codes' lengths (RFC 1951 section 3.2.6).
pub(super) fn fixed_lengths() -> ([u8; 288], [u8; 30]) {
    let mut lit = [0u8; 288];
    for (i, l) in lit.iter_mut().enumerate() {
        *l = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    (lit, [5u8; 30])
}

struct Output<'p, E> {
    bytes: Vec<u8>,
    limit: usize,
    next_progress: usize,
    progress: &'p mut dyn FnMut(usize) -> Result<(), E>,
}

impl<E> Output<'_, E> {
    fn room(&self, n: usize) -> Result<(), Failure<E>> {
        if n > self.limit.saturating_sub(self.bytes.len()) {
            return Err(Failure::Zip(ZipError::new("too-large", format!("the data opens to more than {} bytes", self.limit))));
        }
        Ok(())
    }

    fn report(&mut self) -> Result<(), Failure<E>> {
        if self.bytes.len() >= self.next_progress {
            self.next_progress = self.bytes.len() + PROGRESS_EVERY;
            (self.progress)(self.bytes.len()).map_err(Failure::Stopped)?;
        }
        Ok(())
    }
}

/// The data that input (raw DEFLATE, no zlib or gzip wrapper) compresses: at most limit bytes (else a "too-large"
/// error), progress called with the length so far every 64 KiB written (an error from it stops the work). Bytes
/// after the final block are ignored.
pub fn inflate<E>(input: &[u8], limit: usize, progress: &mut dyn FnMut(usize) -> Result<(), E>) -> Result<Vec<u8>, Failure<E>> {
    inflate_prefix(input, limit, progress).map(|(bytes, _)| bytes)
}

/// inflate, and how many bytes of input the compressed data took (up to and with the byte that holds the end of
/// the final block): where what follows it (a gzip trailer) starts.
pub fn inflate_prefix<E>(input: &[u8], limit: usize, progress: &mut dyn FnMut(usize) -> Result<(), E>) -> Result<(Vec<u8>, usize), Failure<E>> {
    let mut bits = Bits { input, pos: 0, buffer: 0, count: 0 };
    let mut out = Output { bytes: Vec::new(), limit, next_progress: PROGRESS_EVERY, progress };
    let (fixed_lit, fixed_dist) = fixed_lengths();
    let fixed = (Huffman::new(&fixed_lit).map_err(Failure::Zip)?, Huffman::new(&fixed_dist).map_err(Failure::Zip)?);
    loop {
        let last = bits.need(1).map_err(Failure::Zip)? == 1;
        match bits.need(2).map_err(Failure::Zip)? {
            0 => stored(&mut bits, &mut out)?,
            1 => codes(&mut bits, &mut out, &fixed.0, &fixed.1)?,
            2 => {
                let (lit, dist) = dynamic_codes(&mut bits).map_err(Failure::Zip)?;
                codes(&mut bits, &mut out, &lit, &dist)?;
            }
            _ => return Err(Failure::Zip(ZipError::new("read-error", "the compressed data has a block of the reserved type 3"))),
        }
        if last {
            // need() reads a byte only when it wants a bit of it, so pos is just past the last byte used.
            return Ok((out.bytes, bits.pos));
        }
    }
}

fn stored<E>(bits: &mut Bits<'_>, out: &mut Output<'_, E>) -> Result<(), Failure<E>> {
    bits.align();
    let header = bits.input.get(bits.pos..bits.pos + 4).ok_or_else(|| Failure::Zip(truncated()))?;
    let len = u16::from_le_bytes([header[0], header[1]]);
    let nlen = u16::from_le_bytes([header[2], header[3]]);
    if len != !nlen {
        return Err(Failure::Zip(ZipError::new("read-error", "a stored block's length does not match its complement")));
    }
    bits.pos += 4;
    let len = usize::from(len);
    let data = bits.input.get(bits.pos..bits.pos + len).ok_or_else(|| Failure::Zip(truncated()))?;
    out.room(len)?;
    out.bytes.extend_from_slice(data);
    bits.pos += len;
    out.report()
}

fn dynamic_codes(bits: &mut Bits<'_>) -> Result<(Huffman, Huffman), ZipError> {
    let nlen = bits.need(5)? as usize + 257;
    let ndist = bits.need(5)? as usize + 1;
    let ncode = bits.need(4)? as usize + 4;
    if nlen > 286 || ndist > 30 {
        return Err(ZipError::new("read-error", "the compressed data has too many literal/length or distance codes"));
    }
    let mut code_lengths = [0u8; 19];
    for &i in &CODE_LENGTH_ORDER[..ncode] {
        code_lengths[i] = bits.need(3)? as u8;
    }
    let lencode = Huffman::new(&code_lengths)?;
    let mut lengths = [0u8; 286 + 30];
    let mut index = 0;
    while index < nlen + ndist {
        let symbol = lencode.decode(bits)?;
        let (value, repeat) = match symbol {
            0..=15 => {
                lengths[index] = symbol as u8;
                index += 1;
                continue;
            }
            16 => {
                let previous = *lengths[..index].last().ok_or_else(|| ZipError::new("read-error", "the compressed data repeats a code length before the first"))?;
                (previous, 3 + bits.need(2)? as usize)
            }
            17 => (0, 3 + bits.need(3)? as usize),
            _ => (0, 11 + bits.need(7)? as usize),
        };
        if index + repeat > nlen + ndist {
            return Err(ZipError::new("read-error", "the compressed data has more code lengths than codes"));
        }
        lengths[index..index + repeat].fill(value);
        index += repeat;
    }
    if lengths[256] == 0 {
        return Err(ZipError::new("read-error", "the compressed data has no code for the end of a block"));
    }
    Ok((Huffman::new(&lengths[..nlen])?, Huffman::new(&lengths[nlen..nlen + ndist])?))
}

fn codes<E>(bits: &mut Bits<'_>, out: &mut Output<'_, E>, lit: &Huffman, dist: &Huffman) -> Result<(), Failure<E>> {
    loop {
        let symbol = lit.decode(bits).map_err(Failure::Zip)?;
        match symbol {
            0..=255 => {
                out.room(1)?;
                out.bytes.push(symbol as u8);
            }
            256 => return Ok(()),
            _ => {
                let i = usize::from(symbol - 257);
                if i >= LENGTH_BASE.len() {
                    return Err(Failure::Zip(ZipError::new("read-error", "the compressed data has a length code past 285")));
                }
                let len = usize::from(LENGTH_BASE[i]) + bits.need(u32::from(LENGTH_EXTRA[i])).map_err(Failure::Zip)? as usize;
                let d = usize::from(dist.decode(bits).map_err(Failure::Zip)?);
                if d >= DIST_BASE.len() {
                    return Err(Failure::Zip(ZipError::new("read-error", "the compressed data has a distance code past 29")));
                }
                let distance = usize::from(DIST_BASE[d]) + bits.need(u32::from(DIST_EXTRA[d])).map_err(Failure::Zip)? as usize;
                if distance > out.bytes.len() {
                    return Err(Failure::Zip(ZipError::new("read-error", "the compressed data refers back before its start")));
                }
                out.room(len)?;
                let start = out.bytes.len() - distance;
                for k in 0..len {
                    let byte = out.bytes[start + k];
                    out.bytes.push(byte);
                }
            }
        }
        out.report()?;
    }
}
