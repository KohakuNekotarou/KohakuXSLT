//! DEFLATE compression (RFC 1951): LZ77 matches found through hash chains (a 32 KiB window, a bounded chain, one
//! step of lazy matching), each block written as whichever is smallest of stored, fixed-Huffman and
//! dynamic-Huffman. The same input always gives the same bytes.

use super::inflate::{CODE_LENGTH_ORDER, DISTANCES, LENGTHS, fixed_lengths};

const WINDOW: usize = 1 << 15;
const HASH_BITS: u32 = 15;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// How many earlier places with the same hash are tried for a match.
const MAX_CHAIN: usize = 128;
/// A match this long is taken without looking for a longer one at the next byte.
const GOOD_ENOUGH: usize = 32;
/// The tokens a block holds before it is written.
const BLOCK_TOKENS: usize = 1 << 14;

#[derive(Clone, Copy)]
enum Token {
    Literal(u8),
    /// A length (3..=258) and a distance (1..=32768).
    Match(u16, u16),
}

struct BitWriter {
    bytes: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, bits: u32) {
        self.buffer |= u64::from(value) << self.count;
        self.count += bits;
        while self.count >= 8 {
            self.bytes.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count -= 8;
        }
    }

    fn flush_byte(&mut self) {
        if self.count > 0 {
            self.bytes.push(self.buffer as u8);
            self.buffer = 0;
            self.count = 0;
        }
    }
}

fn hash(data: &[u8], i: usize) -> usize {
    let v = u32::from(data[i]) | (u32::from(data[i + 1]) << 8) | (u32::from(data[i + 2]) << 16);
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

struct Matcher<'a> {
    data: &'a [u8],
    head: Vec<i64>,
    prev: Vec<i64>,
}

impl Matcher<'_> {
    fn insert(&mut self, i: usize) {
        if i + MIN_MATCH <= self.data.len() {
            let h = hash(self.data, i);
            self.prev[i % WINDOW] = self.head[h];
            self.head[h] = i as i64;
        }
    }

    /// The longest match for the bytes at i among the earlier places in the window: (length, distance).
    fn longest(&self, i: usize) -> (usize, usize) {
        if i + MIN_MATCH > self.data.len() {
            return (0, 0);
        }
        let limit = (self.data.len() - i).min(MAX_MATCH);
        let mut candidate = self.head[hash(self.data, i)];
        let (mut best_len, mut best_dist) = (0, 0);
        let mut chain = 0;
        while candidate >= 0 && chain < MAX_CHAIN {
            let c = candidate as usize;
            if c >= i || i - c > WINDOW {
                break;
            }
            if self.data[c + best_len.min(limit - 1)] == self.data[i + best_len.min(limit - 1)] {
                let mut len = 0;
                while len < limit && self.data[c + len] == self.data[i + len] {
                    len += 1;
                }
                if len > best_len {
                    best_len = len;
                    best_dist = i - c;
                    if len == limit {
                        break;
                    }
                }
            }
            let next = self.prev[c % WINDOW];
            if next >= candidate {
                break;
            }
            candidate = next;
            chain += 1;
        }
        if best_len >= MIN_MATCH { (best_len, best_dist) } else { (0, 0) }
    }
}

/// data compressed as raw DEFLATE (no zlib or gzip wrapper).
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut w = BitWriter { bytes: Vec::with_capacity(data.len() / 2 + 64), buffer: 0, count: 0 };
    let mut m = Matcher { data, head: vec![-1; 1 << HASH_BITS], prev: vec![-1; WINDOW] };
    let mut tokens = Vec::with_capacity(BLOCK_TOKENS);
    let mut block_start = 0;
    let mut i = 0;
    while i < data.len() {
        let (len, dist) = m.longest(i);
        if len >= MIN_MATCH {
            // One step of lazy matching: a longer match at the next byte wins over this one.
            let lazy = if len < GOOD_ENOUGH && i + 1 < data.len() {
                m.insert(i);
                let next = m.longest(i + 1);
                if next.0 > len { Some(next) } else { None }
            } else {
                m.insert(i);
                None
            };
            match lazy {
                Some((next_len, next_dist)) => {
                    tokens.push(Token::Literal(data[i]));
                    for k in i + 1..i + 1 + next_len {
                        m.insert(k);
                    }
                    tokens.push(Token::Match(next_len as u16, next_dist as u16));
                    i += 1 + next_len;
                }
                None => {
                    for k in i + 1..i + len {
                        m.insert(k);
                    }
                    tokens.push(Token::Match(len as u16, dist as u16));
                    i += len;
                }
            }
        } else {
            m.insert(i);
            tokens.push(Token::Literal(data[i]));
            i += 1;
        }
        if tokens.len() >= BLOCK_TOKENS {
            write_block(&mut w, &tokens, &data[block_start..i], false);
            tokens.clear();
            block_start = i;
        }
    }
    write_block(&mut w, &tokens, &data[block_start..], true);
    w.flush_byte();
    w.bytes
}

fn length_code(len: u16) -> (usize, u32, u32) {
    let (base, extra) = LENGTHS;
    let mut i = base.len() - 1;
    while base[i] > len {
        i -= 1;
    }
    (257 + i, u32::from(extra[i]), u32::from(len - base[i]))
}

fn distance_code(dist: u16) -> (usize, u32, u32) {
    let (base, extra) = DISTANCES;
    let mut i = base.len() - 1;
    while base[i] > dist {
        i -= 1;
    }
    (i, u32::from(extra[i]), u32::from(dist - base[i]))
}

/// Code lengths for the symbol frequencies freq, no longer than max_bits: a Huffman code, its overlong lengths
/// brought down (as miniz does) so that the code stays complete. At least two symbols get a code, so that every
/// decoder takes the code.
fn code_lengths(freq: &[u32], max_bits: usize) -> Vec<u8> {
    let mut used: Vec<usize> = (0..freq.len()).filter(|&s| freq[s] > 0).collect();
    for s in 0..freq.len() {
        if used.len() >= 2 {
            break;
        }
        if !used.contains(&s) {
            used.push(s);
        }
    }
    used.sort_by_key(|&s| (freq[s], s));
    // Huffman's algorithm on the sorted leaves with a second queue of merged nodes; parent links give the depths.
    let n = used.len();
    let mut weight: Vec<u64> = used.iter().map(|&s| u64::from(freq[s].max(1))).collect();
    let mut parent = vec![usize::MAX; 2 * n];
    let (mut leaf, mut merged) = (0, n);
    for next in n..2 * n - 1 {
        let mut pick = || {
            if leaf < n && (merged >= next || weight[leaf] <= weight[merged]) {
                leaf += 1;
                leaf - 1
            } else {
                merged += 1;
                merged - 1
            }
        };
        let (a, b) = (pick(), pick());
        weight.push(weight[a] + weight[b]);
        parent[a] = next;
        parent[b] = next;
    }
    let mut depth = vec![0usize; 2 * n - 1];
    for k in (0..2 * n - 2).rev() {
        depth[k] = depth[parent[k]] + 1;
    }
    let mut counts = vec![0u32; max_bits + 1];
    for &d in &depth[..n] {
        counts[d.min(max_bits)] += 1;
    }
    let mut total: u64 = (1..=max_bits).map(|l| u64::from(counts[l]) << (max_bits - l)).sum();
    while total > 1u64 << max_bits {
        counts[max_bits] -= 1;
        for l in (1..max_bits).rev() {
            if counts[l] > 0 {
                counts[l] -= 1;
                counts[l + 1] += 2;
                break;
            }
        }
        total -= 1;
    }
    // The most frequent symbols get the shortest codes.
    let mut lengths = vec![0u8; freq.len()];
    let mut order = used.iter().rev();
    for (l, &count) in counts.iter().enumerate().skip(1) {
        for _ in 0..count {
            if let Some(&s) = order.next() {
                lengths[s] = l as u8;
            }
        }
    }
    lengths
}

/// The canonical codes (bit-reversed, ready to write least significant bit first) for code lengths.
fn canonical(lengths: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    for &l in lengths {
        count[usize::from(l)] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[usize::from(l)];
            next[usize::from(l)] += 1;
            c.reverse_bits() >> (32 - u32::from(l))
        })
        .collect()
}

/// The run-length form of the code lengths (RFC 1951 section 3.2.7): (symbol 0..=18, extra bits value).
fn run_lengths(lengths: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lengths.len() {
        let l = lengths[i];
        let mut run = 1;
        while i + run < lengths.len() && lengths[i + run] == l {
            run += 1;
        }
        i += run;
        if l == 0 {
            while run >= 11 {
                let r = run.min(138);
                out.push((18, (r - 11) as u8));
                run -= r;
            }
            if run >= 3 {
                out.push((17, (run - 3) as u8));
                run = 0;
            }
        } else {
            out.push((l, 0));
            run -= 1;
            while run >= 3 {
                let r = run.min(6);
                out.push((16, (r - 3) as u8));
                run -= r;
            }
        }
        for _ in 0..run {
            out.push((l, 0));
        }
    }
    out
}

fn token_bits(tokens: &[Token], lit: &[u8], dist: &[u8]) -> u64 {
    let mut bits = u64::from(lit[256]);
    for t in tokens {
        bits += match *t {
            Token::Literal(b) => u64::from(lit[usize::from(b)]),
            Token::Match(len, d) => {
                let (lc, le, _) = length_code(len);
                let (dc, de, _) = distance_code(d);
                u64::from(lit[lc]) + u64::from(le) + u64::from(dist[dc]) + u64::from(de)
            }
        };
    }
    bits
}

fn write_tokens(w: &mut BitWriter, tokens: &[Token], lit: &[u8], dist: &[u8]) {
    let (lit_codes, dist_codes) = (canonical(lit), canonical(dist));
    for t in tokens {
        match *t {
            Token::Literal(b) => w.put(lit_codes[usize::from(b)], u32::from(lit[usize::from(b)])),
            Token::Match(len, d) => {
                let (lc, le, lv) = length_code(len);
                w.put(lit_codes[lc], u32::from(lit[lc]));
                w.put(lv, le);
                let (dc, de, dv) = distance_code(d);
                w.put(dist_codes[dc], u32::from(dist[dc]));
                w.put(dv, de);
            }
        }
    }
    w.put(lit_codes[256], u32::from(lit[256]));
}

fn write_block(w: &mut BitWriter, tokens: &[Token], raw: &[u8], last: bool) {
    let mut lit_freq = vec![0u32; 286];
    let mut dist_freq = vec![0u32; 30];
    lit_freq[256] = 1;
    for t in tokens {
        match *t {
            Token::Literal(b) => lit_freq[usize::from(b)] += 1,
            Token::Match(len, d) => {
                lit_freq[length_code(len).0] += 1;
                dist_freq[distance_code(d).0] += 1;
            }
        }
    }
    let lit = code_lengths(&lit_freq, 15);
    let dist = code_lengths(&dist_freq, 15);
    let nlen = (257..=286).rev().find(|&n| lit[n - 1] != 0).unwrap_or(257);
    let ndist = (1..=30).rev().find(|&n| dist[n - 1] != 0).unwrap_or(1);
    let mut all = lit[..nlen].to_vec();
    all.extend_from_slice(&dist[..ndist]);
    let runs = run_lengths(&all);
    let mut cl_freq = vec![0u32; 19];
    for &(s, _) in &runs {
        cl_freq[usize::from(s)] += 1;
    }
    let cl = code_lengths(&cl_freq, 7);
    let ncode = (4..=19).rev().find(|&n| cl[CODE_LENGTH_ORDER[n - 1]] != 0).unwrap_or(4);
    let extra_of = |s: u8| match s {
        16 => 2,
        17 => 3,
        18 => 7,
        _ => 0,
    };
    let header_bits = 14 + 3 * ncode as u64 + runs.iter().map(|&(s, _)| u64::from(cl[usize::from(s)]) + extra_of(s)).sum::<u64>();
    let dynamic_bits = header_bits + token_bits(tokens, &lit, &dist);
    let (fixed_lit, fixed_dist) = fixed_lengths();
    let fixed_bits = token_bits(tokens, &fixed_lit, &fixed_dist);
    // A stored block: its header bits up to the byte boundary, then 4 bytes of lengths per 65535 bytes of data.
    let stored_bits = (raw.len().div_ceil(65535).max(1) as u64) * (8 + 32) + raw.len() as u64 * 8;
    let last_bit = u32::from(last);
    if stored_bits <= dynamic_bits.min(fixed_bits) {
        let mut chunks = raw.chunks(65535).peekable();
        if raw.is_empty() {
            w.put(last_bit, 1);
            w.put(0, 2);
            w.flush_byte();
            w.bytes.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
        }
        while let Some(chunk) = chunks.next() {
            w.put(if chunks.peek().is_none() { last_bit } else { 0 }, 1);
            w.put(0, 2);
            w.flush_byte();
            let len = chunk.len() as u16;
            w.bytes.extend_from_slice(&len.to_le_bytes());
            w.bytes.extend_from_slice(&(!len).to_le_bytes());
            w.bytes.extend_from_slice(chunk);
        }
    } else if fixed_bits <= dynamic_bits {
        w.put(last_bit, 1);
        w.put(1, 2);
        write_tokens(w, tokens, &fixed_lit, &fixed_dist);
    } else {
        w.put(last_bit, 1);
        w.put(2, 2);
        w.put((nlen - 257) as u32, 5);
        w.put((ndist - 1) as u32, 5);
        w.put((ncode - 4) as u32, 4);
        for &i in &CODE_LENGTH_ORDER[..ncode] {
            w.put(u32::from(cl[i]), 3);
        }
        let cl_codes = canonical(&cl);
        for &(s, extra) in &runs {
            w.put(cl_codes[usize::from(s)], u32::from(cl[usize::from(s)]));
            w.put(u32::from(extra), extra_of(s) as u32);
        }
        write_tokens(w, tokens, &lit, &dist);
    }
}
