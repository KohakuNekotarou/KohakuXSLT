//! The functions of the EXPath Binary Module 1.0 (namespace http://expath.org/ns/binary): constants written in
//! hexadecimal, binary or octal digits; octets; parts, joins, padding and search; strings encoded and decoded;
//! numbers packed and unpacked in either octet order; bitwise operations. Pure functions of their arguments. Their
//! errors are in the module's namespace (bin:index-out-of-range ...). What one makes is counted (KXLM0003) before it
//! is made.

use super::context::DynamicContext;
use super::expath::{BIN_NAMESPACE, error};
use super::functions::{CallContext, FunctionLibrary, define, optional_atomic};
use super::text_decode::{check_encoding, decode_named};
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

fn bin_error(local: &str, message: impl Into<String>) -> XPathError {
    error(BIN_NAMESPACE, local, message)
}

/// The octets of an xs:base64Binary? argument; None for an empty sequence.
pub(crate) fn octets(arg: &[Item]) -> Option<&[u8]> {
    optional_atomic(arg).and_then(Atomic::as_binary)
}

fn required_octets(arg: &[Item]) -> Result<&[u8], XPathError> {
    octets(arg).ok_or_else(|| XPathError::new("XPTY0004", "an xs:base64Binary is required"))
}

pub(crate) fn binary(bytes: Vec<u8>) -> Sequence {
    vec![Item::Atomic(Atomic::binary(bytes, Type::Base64Binary))]
}

fn integer_arg(arg: &[Item]) -> Result<&Integer, XPathError> {
    optional_atomic(arg).and_then(Atomic::as_integer).ok_or_else(|| XPathError::new("XPTY0004", "an xs:integer is required"))
}

fn string_arg(arg: &[Item]) -> Option<&str> {
    optional_atomic(arg).and_then(Atomic::as_str)
}

/// An offset into length octets: bin:index-out-of-range when it is negative or past them.
fn offset_in(arg: &[Item], length: usize) -> Result<usize, XPathError> {
    let offset = integer_arg(arg)?;
    match offset.as_i64().and_then(|o| usize::try_from(o).ok()) {
        Some(o) if o <= length => Ok(o),
        _ => Err(bin_error("index-out-of-range", format!("the offset {offset} is outside the {length} octets"))),
    }
}

/// A size: bin:negative-size when it is negative; one too large for this machine is taken as usize::MAX, which no
/// data holds and no limit allows.
fn size_of(arg: &[Item]) -> Result<usize, XPathError> {
    let size = integer_arg(arg)?;
    if size.sign() < 0 {
        return Err(bin_error("negative-size", format!("the size {size} is negative")));
    }
    Ok(size.as_i64().and_then(|s| usize::try_from(s).ok()).unwrap_or(usize::MAX))
}

/// The part of bytes from offset_arg, of the size size_arg gives (else to the end).
fn part_of<'b>(bytes: &'b [u8], offset_arg: &[Item], size_arg: Option<&[Item]>) -> Result<&'b [u8], XPathError> {
    let offset = integer_arg(offset_arg)?;
    if offset.sign() < 0 {
        return Err(bin_error("index-out-of-range", format!("the offset {offset} is negative")));
    }
    let size = size_arg.map(size_of).transpose()?;
    let offset = offset_in(offset_arg, bytes.len())?;
    let size = size.unwrap_or(bytes.len() - offset);
    if size > bytes.len() - offset {
        return Err(bin_error("index-out-of-range", format!("{size} octets from offset {offset} run past the {} octets", bytes.len())));
    }
    Ok(&bytes[offset..offset + size])
}

/// A vector for n octets, KXLM0003 when the evaluation may not make that many (or the machine cannot).
fn room(dc: &DynamicContext, n: usize) -> Result<Vec<u8>, XPathError> {
    if n as u64 > dc.bytes_left() {
        dc.charge(n as u64)?;
    }
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| XPathError::new("KXLM0003", format!("{n} octets cannot be made")))?;
    Ok(v)
}

fn octet_value(arg: &[Item]) -> Result<u8, XPathError> {
    let v = integer_arg(arg)?;
    v.as_i64().and_then(|v| u8::try_from(v).ok()).ok_or_else(|| bin_error("octet-out-of-range", format!("{v} is not an octet (0 to 255)")))
}

/// Whether an $octet-order argument (absent: most significant first) asks for the least significant octet first.
fn little_endian(arg: Option<&[Item]>) -> Result<bool, XPathError> {
    match arg.and_then(string_arg) {
        None => Ok(false),
        Some("least-significant-first" | "little-endian" | "LE") => Ok(true),
        Some("most-significant-first" | "big-endian" | "BE") => Ok(false),
        Some(other) => Err(bin_error("unknown-significance-order", format!("\"{other}\" is not an octet order"))),
    }
}

/// Digits each worth bits bits (hexadecimal 4, octal 3, binary 1) to octets: the bits in order, zero-padded on the
/// left to whole octets.
fn from_digits(text: &str, bits: u32, radix: u32, dc: &DynamicContext) -> Result<Sequence, XPathError> {
    let total = text.chars().count() * bits as usize;
    let mut out = room(dc, total.div_ceil(8))?;
    out.resize(total.div_ceil(8), 0);
    let mut position = out.len() * 8 - total;
    for c in text.chars() {
        let digit = c.to_digit(radix).ok_or_else(|| bin_error("non-numeric-character", format!("{c:?} is not a base-{radix} digit")))?;
        for k in (0..bits).rev() {
            if digit >> k & 1 == 1 {
                out[position / 8] |= 0x80 >> (position % 8);
            }
            position += 1;
        }
    }
    Ok(binary(out))
}

fn digits_function(bits: u32, radix: u32) -> impl Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync + 'static {
    move |call, a| match string_arg(&a[0]) {
        None => Ok(Vec::new()),
        Some(text) => from_digits(text, bits, radix, call.dynamic),
    }
}

fn pad(call: &mut CallContext<'_>, a: &mut [Sequence], left: bool) -> Result<Sequence, XPathError> {
    let size = size_of(&a[1])?;
    let octet = a.get(2).map(|o| octet_value(o)).transpose()?.unwrap_or(0);
    let Some(input) = octets(&a[0]) else {
        return Ok(Vec::new());
    };
    let mut out = room(call.dynamic, size.saturating_add(input.len()))?;
    if left {
        out.resize(size, octet);
        out.extend_from_slice(input);
    } else {
        out.extend_from_slice(input);
        out.resize(input.len() + size, octet);
    }
    Ok(binary(out))
}

fn encoding_of(call: &CallContext<'_>, arg: Option<&[Item]>) -> Result<String, XPathError> {
    let name = arg.and_then(string_arg).unwrap_or("utf-8").to_owned();
    check_encoding(&name, call.dynamic.resources.decoder.as_ref()).map_err(|e| bin_error("unknown-encoding", e.message))?;
    Ok(name)
}

fn decode_string(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let name = encoding_of(call, a.get(1).map(Vec::as_slice))?;
    let Some(input) = octets(&a[0]) else {
        return Ok(Vec::new());
    };
    let bytes = match a.get(2) {
        Some(offset) => part_of(input, offset, a.get(3).map(Vec::as_slice))?,
        None => input,
    };
    let text = decode_named(bytes, &name, call.dynamic.resources.decoder.as_ref()).map_err(|e| bin_error("conversion-error", e.message))?;
    Ok(vec![Item::Atomic(Atomic::string(text))])
}

/// Why text could not be encoded: the encoding is not one strings are written in, or it cannot hold a character.
pub(crate) enum EncodeError {
    UnknownEncoding(String),
    Unencodable(String),
}

/// text in the encoding name: UTF-8, UTF-16 (with a byte order mark, big-endian, as Java writes it), UTF-16BE/LE,
/// UTF-32 (big-endian)/BE/LE, ISO-8859-1 or US-ASCII.
pub(crate) fn encode_text(text: &str, name: &str) -> Result<Vec<u8>, EncodeError> {
    let unencodable = |c: char| EncodeError::Unencodable(format!("U+{:04X} cannot be written in {name}", u32::from(c)));
    Ok(match name.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => text.as_bytes().to_vec(),
        "utf-16" | "utf16" => [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect(),
        "utf-16be" => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        "utf-16le" => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        "utf-32" | "utf32" | "utf-32be" => text.chars().flat_map(|c| u32::from(c).to_be_bytes()).collect(),
        "utf-32le" => text.chars().flat_map(|c| u32::from(c).to_le_bytes()).collect(),
        "iso-8859-1" | "iso_8859-1" | "latin1" | "l1" => text.chars().map(|c| u8::try_from(u32::from(c)).map_err(|_| unencodable(c))).collect::<Result<_, _>>()?,
        "us-ascii" | "ascii" => text.chars().map(|c| if c.is_ascii() { Ok(c as u8) } else { Err(unencodable(c)) }).collect::<Result<_, _>>()?,
        _ => return Err(EncodeError::UnknownEncoding(format!("strings cannot be encoded in {name} (UTF-8, UTF-16, UTF-32, ISO-8859-1 and US-ASCII can)"))),
    })
}

fn encode_string(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let name = encoding_of(call, a.get(1).map(Vec::as_slice))?;
    let Some(text) = string_arg(&a[0]) else {
        return Ok(Vec::new());
    };
    match encode_text(text, &name) {
        Ok(bytes) => Ok(binary(bytes)),
        Err(EncodeError::UnknownEncoding(m)) => Err(bin_error("unknown-encoding", m)),
        Err(EncodeError::Unencodable(m)) => Err(bin_error("conversion-error", m)),
    }
}

/// octets in the order asked, from most significant first.
fn ordered(mut big_endian: Vec<u8>, little: bool) -> Vec<u8> {
    if little {
        big_endian.reverse();
    }
    big_endian
}

/// The size octets from offset, most significant first.
fn number_octets(a: &[Sequence], size: usize, order: Option<&[Item]>) -> Result<Vec<u8>, XPathError> {
    let little = little_endian(order)?;
    let input = required_octets(&a[0])?;
    let offset = integer_arg(&a[1])?;
    let start = offset.as_i64().and_then(|o| usize::try_from(o).ok()).filter(|&o| o <= input.len() && size <= input.len() - o);
    let start = start.ok_or_else(|| bin_error("index-out-of-range", format!("{size} octets from offset {offset} run past the {} octets", input.len())))?;
    Ok(ordered(input[start..start + size].to_vec(), little))
}

fn unpack_integer(a: &mut [Sequence], signed: bool) -> Result<Sequence, XPathError> {
    let size = size_of(&a[2])?;
    let mut be = number_octets(a, size, a.get(3).map(Vec::as_slice))?;
    be.reverse();
    let value = if signed { Integer::from_signed_le_bytes(&be) } else { Integer::from_unsigned_le_bytes(&be) };
    Ok(vec![Item::Atomic(Atomic::integer(value))])
}

fn bitwise(a: &mut [Sequence], op: fn(u8, u8) -> u8) -> Result<Sequence, XPathError> {
    let (Some(x), Some(y)) = (octets(&a[0]), octets(&a[1])) else {
        return Ok(Vec::new());
    };
    if x.len() != y.len() {
        return Err(bin_error("differing-length-arguments", format!("the arguments have {} and {} octets", x.len(), y.len())));
    }
    Ok(binary(x.iter().zip(y).map(|(&p, &q)| op(p, q)).collect()))
}

/// bytes shifted by bits to the left (negative: to the right), zeros shifted in, the length kept.
fn shift(bytes: &[u8], by: &Integer) -> Vec<u8> {
    let n = bytes.len();
    let total = n as u64 * 8;
    let magnitude = by.as_i64().map_or(u64::MAX, i64::unsigned_abs);
    if magnitude >= total {
        return vec![0; n];
    }
    let (whole, bits) = ((magnitude / 8) as usize, (magnitude % 8) as u32);
    let get = |i: isize| if i >= 0 && (i as usize) < n { bytes[i as usize] } else { 0 };
    (0..n as isize)
        .map(|i| {
            if by.sign() > 0 {
                let (hi, lo) = (get(i + whole as isize), get(i + whole as isize + 1));
                if bits == 0 { hi } else { (hi << bits) | (lo >> (8 - bits)) }
            } else {
                let (hi, lo) = (get(i - whole as isize - 1), get(i - whole as isize));
                if bits == 0 { lo } else { (lo >> bits) | (hi << (8 - bits)) }
            }
        })
        .collect()
}

pub fn register_binary_functions(library: &mut FunctionLibrary) {
    const NS: &str = BIN_NAMESPACE;
    define(library, NS, "hex", &["xs:string?"], digits_function(4, 16));
    define(library, NS, "bin", &["xs:string?"], digits_function(1, 2));
    define(library, NS, "octal", &["xs:string?"], digits_function(3, 8));
    define(library, NS, "to-octets", &["xs:base64Binary"], |call, a| {
        let input = required_octets(&a[0])?;
        call.dynamic.check_length(input.len())?;
        Ok(input.iter().map(|&b| Item::Atomic(Atomic::integer(Integer::from(i64::from(b))))).collect())
    });
    define(library, NS, "from-octets", &["xs:integer*"], |call, a| {
        let mut out = room(call.dynamic, a[0].len())?;
        for item in &a[0] {
            out.push(octet_value(std::slice::from_ref(item))?);
        }
        Ok(binary(out))
    });
    define(library, NS, "length", &["xs:base64Binary"], |_, a| Ok(vec![Item::Atomic(Atomic::integer(Integer::from(required_octets(&a[0])?.len() as i64)))]));
    for params in [&["xs:base64Binary?", "xs:integer"][..], &["xs:base64Binary?", "xs:integer", "xs:integer"]] {
        define(library, NS, "part", params, |_, a| match octets(&a[0]) {
            None => Ok(Vec::new()),
            Some(input) => Ok(binary(part_of(input, &a[1], a.get(2).map(Vec::as_slice))?.to_vec())),
        });
    }
    define(library, NS, "join", &["xs:base64Binary*"], |call, a| {
        let parts: Vec<&[u8]> = a[0].iter().filter_map(|i| octets(std::slice::from_ref(i))).collect();
        let mut out = room(call.dynamic, parts.iter().map(|p| p.len()).sum())?;
        for p in parts {
            out.extend_from_slice(p);
        }
        Ok(binary(out))
    });
    define(library, NS, "insert-before", &["xs:base64Binary?", "xs:integer", "xs:base64Binary?"], |call, a| {
        let Some(input) = octets(&a[0]) else {
            return Ok(Vec::new());
        };
        let offset = offset_in(&a[1], input.len())?;
        let Some(extra) = octets(&a[2]) else {
            return Ok(a[0].clone());
        };
        let mut out = room(call.dynamic, input.len() + extra.len())?;
        out.extend_from_slice(&input[..offset]);
        out.extend_from_slice(extra);
        out.extend_from_slice(&input[offset..]);
        Ok(binary(out))
    });
    for params in [&["xs:base64Binary?", "xs:integer"][..], &["xs:base64Binary?", "xs:integer", "xs:integer"]] {
        define(library, NS, "pad-left", params, |call, a| pad(call, a, true));
        define(library, NS, "pad-right", params, |call, a| pad(call, a, false));
    }
    define(library, NS, "find", &["xs:base64Binary?", "xs:integer", "xs:base64Binary"], |_, a| {
        let Some(input) = octets(&a[0]) else {
            return Ok(Vec::new());
        };
        let offset = offset_in(&a[1], input.len())?;
        let search = required_octets(&a[2])?;
        let found = if search.is_empty() { Some(offset) } else { input[offset..].windows(search.len()).position(|w| w == search).map(|p| p + offset) };
        Ok(found.map(|p| Item::Atomic(Atomic::integer(Integer::from(p as i64)))).into_iter().collect())
    });
    define(library, NS, "decode-string", &["xs:base64Binary?"], decode_string);
    define(library, NS, "decode-string", &["xs:base64Binary?", "xs:string"], decode_string);
    define(library, NS, "decode-string", &["xs:base64Binary?", "xs:string", "xs:integer"], decode_string);
    define(library, NS, "decode-string", &["xs:base64Binary?", "xs:string", "xs:integer", "xs:integer"], decode_string);
    define(library, NS, "encode-string", &["xs:string?"], encode_string);
    define(library, NS, "encode-string", &["xs:string?", "xs:string"], encode_string);
    for params in [&["xs:double"][..], &["xs:double", "xs:string"]] {
        define(library, NS, "pack-double", params, |_, a| {
            let little = little_endian(a.get(1).map(Vec::as_slice))?;
            let v = optional_atomic(&a[0]).and_then(Atomic::as_double).unwrap_or(0.0);
            let bits = if v.is_nan() { 0x7FF8_0000_0000_0000 } else { v.to_bits() };
            Ok(binary(ordered(bits.to_be_bytes().to_vec(), little)))
        });
    }
    for params in [&["xs:float"][..], &["xs:float", "xs:string"]] {
        define(library, NS, "pack-float", params, |_, a| {
            let little = little_endian(a.get(1).map(Vec::as_slice))?;
            let v = optional_atomic(&a[0]).and_then(Atomic::as_float).unwrap_or(0.0);
            let bits = if v.is_nan() { 0x7FC0_0000 } else { v.to_bits() };
            Ok(binary(ordered(bits.to_be_bytes().to_vec(), little)))
        });
    }
    for params in [&["xs:integer", "xs:integer"][..], &["xs:integer", "xs:integer", "xs:string"]] {
        define(library, NS, "pack-integer", params, |call, a| {
            let little = little_endian(a.get(2).map(Vec::as_slice))?;
            let size = size_of(&a[1])?;
            room(call.dynamic, size)?;
            let mut le = integer_arg(&a[0])?.to_twos_complement_le(size);
            if !little {
                le.reverse();
            }
            Ok(binary(le))
        });
    }
    for params in [&["xs:base64Binary", "xs:integer"][..], &["xs:base64Binary", "xs:integer", "xs:string"]] {
        define(library, NS, "unpack-double", params, |_, a| {
            let be = number_octets(a, 8, a.get(2).map(Vec::as_slice))?;
            let v = f64::from_bits(u64::from_be_bytes([be[0], be[1], be[2], be[3], be[4], be[5], be[6], be[7]]));
            Ok(vec![Item::Atomic(Atomic::double(if v.is_nan() { f64::NAN } else { v }))])
        });
        define(library, NS, "unpack-float", params, |_, a| {
            let be = number_octets(a, 4, a.get(2).map(Vec::as_slice))?;
            let v = f32::from_bits(u32::from_be_bytes([be[0], be[1], be[2], be[3]]));
            Ok(vec![Item::Atomic(Atomic::float(if v.is_nan() { f32::NAN } else { v }))])
        });
    }
    for params in [&["xs:base64Binary", "xs:integer", "xs:integer"][..], &["xs:base64Binary", "xs:integer", "xs:integer", "xs:string"]] {
        define(library, NS, "unpack-integer", params, |_, a| unpack_integer(a, true));
        define(library, NS, "unpack-unsigned-integer", params, |_, a| unpack_integer(a, false));
    }
    define(library, NS, "or", &["xs:base64Binary?", "xs:base64Binary?"], |_, a| bitwise(a, |p, q| p | q));
    define(library, NS, "xor", &["xs:base64Binary?", "xs:base64Binary?"], |_, a| bitwise(a, |p, q| p ^ q));
    define(library, NS, "and", &["xs:base64Binary?", "xs:base64Binary?"], |_, a| bitwise(a, |p, q| p & q));
    define(library, NS, "not", &["xs:base64Binary?"], |_, a| Ok(octets(&a[0]).map(|x| binary(x.iter().map(|b| !b).collect())).unwrap_or_default()));
    define(library, NS, "shift", &["xs:base64Binary?", "xs:integer"], |_, a| {
        let Some(input) = octets(&a[0]) else {
            return Ok(Vec::new());
        };
        Ok(binary(shift(input, integer_arg(&a[1])?)))
    });
}
