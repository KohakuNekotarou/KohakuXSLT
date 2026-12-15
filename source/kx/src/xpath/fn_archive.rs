//! The functions of the EXPath Archive Module 1.0 (namespace http://expath.org/ns/archive): zip and gzip archives,
//! given and returned as xs:base64Binary, read (their options, entries and what entries hold) and written (entries
//! deleted, updated, or a new archive made); both its interfaces, the one that describes archives with elements and
//! the one that uses maps. The archives themselves are kx::zip's. Their errors are in the module's namespace
//! (arch:unknown-entry ...); what an entry opens to is counted against the evaluation's byte limit (KXLM0003) before
//! it is made.
//!
//! Where the specification leaves a choice, this module makes these. Of two entries with one name, the later is the
//! one read, and an archive this module writes again keeps only it. A name given twice in one call to make or update
//! entries gets the last value given for it, in the place of its first. An entry whose time is not given is written
//! 1980-01-01T00:00:00 (in a zip archive) or with no time (gzip), so the same call makes the same bytes. A gzip
//! member with no name in its header has the name "". arch:from-files reads what the EXPath File functions may
//! read (fn_file), and names each entry by the path given, as the specification's own definition of it does (an
//! absolute path, or one with "..", is not a name an entry may have). arch:to-files writes files, which this
//! version does not do.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use super::context::DynamicContext;
use super::expath::{ARCH_NAMESPACE, error};
use super::fn_binary::{EncodeError, binary, encode_text, octets};
use super::fn_file::files_for_archive;
use super::fn_serialize::parameters;
use super::functions::{CallContext, FunctionLibrary, define, optional_atomic};
use super::text_decode::{check_encoding, decode_named};
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::serialize::serialize_metered;
use crate::tree::{Document, NodeKind, NodeRef, TreeBuilder};
use crate::xdm::datetime::{DateTimeValue, civil_from_days, days_from_civil, days_in_month};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::map::MapItem;
use crate::xdm::types::Type;
use crate::xml::{Name, NamespaceDecl, Receiver};
use crate::zip::{self, Content, DosTime, Failure, NewEntry, ReadOptions, ZipError, gzip};

fn arch_error(local: &str, message: impl Into<String>) -> XPathError {
    error(ARCH_NAMESPACE, local, message)
}

/// The XPath error for what kx::zip found: KXLM0003 when an entry opens to more than the evaluation may make,
/// arch:read-error for everything else (an archive that is damaged, encrypted or of a kind not read).
fn zip_error(dc: &DynamicContext, z: ZipError) -> XPathError {
    if z.code == "too-large" {
        return dc.charge(u64::MAX).err().unwrap_or_else(|| XPathError::new("KXLM0003", z.message));
    }
    arch_error("read-error", z.message)
}

fn failure(dc: &DynamicContext, f: Failure<XPathError>) -> XPathError {
    match f {
        Failure::Zip(z) => zip_error(dc, z),
        Failure::Stopped(e) => e,
    }
}

/// How many bytes an entry may open to: what the evaluation may still make, less made (what this call has opened
/// already, which is counted when the call returns).
fn limit(dc: &DynamicContext, made: u64) -> usize {
    usize::try_from(dc.bytes_left().saturating_sub(made)).unwrap_or(usize::MAX)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Zip,
    Gzip,
}

impl Format {
    fn name(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::Gzip => "gzip",
        }
    }
}

/// An archive read: a zip archive's directory (its data read when asked for), or a gzip file's members (gzip has no
/// directory, so they are all inflated at once).
enum Opened<'a> {
    Zip(zip::Archive<'a>),
    Gzip(Vec<gzip::Member>),
}

/// One entry as the functions describe it.
struct Listed {
    name: String,
    size: u64,
    compressed_size: u64,
    modified: Option<DateTimeValue>,
    compression: &'static str,
    /// Its index in the archive.
    index: usize,
}

fn open<'a>(call: &mut CallContext<'_>, bytes: &'a [u8]) -> Result<Opened<'a>, XPathError> {
    if gzip::is_gzip(bytes) {
        let dc = &mut *call.dynamic;
        let left = limit(dc, 0);
        let members = gzip::read(bytes, left, &mut |_| dc.tick()).map_err(|f| failure(dc, f))?;
        return Ok(Opened::Gzip(members));
    }
    zip::open(bytes, &ReadOptions::default()).map(Opened::Zip).map_err(|z| zip_error(call.dynamic, z))
}

fn format_of(opened: &Opened<'_>) -> Format {
    match opened {
        Opened::Zip(_) => Format::Zip,
        Opened::Gzip(_) => Format::Gzip,
    }
}

fn method_name(method: u16) -> &'static str {
    match method {
        0 => "stored",
        8 => "deflate",
        _ => "unknown",
    }
}

/// The entries of an archive in its order, each name once (the later of two entries with one name).
fn listing(opened: &Opened<'_>) -> Vec<Listed> {
    let all: Vec<Listed> = match opened {
        Opened::Zip(a) => a
            .entries
            .iter()
            .enumerate()
            .map(|(index, e)| Listed { name: e.name.clone(), size: e.size, compressed_size: e.compressed_size, modified: dos_date_time(e.modified), compression: method_name(e.method), index })
            .collect(),
        Opened::Gzip(members) => members
            .iter()
            .enumerate()
            .map(|(index, m)| Listed {
                name: m.name.clone().unwrap_or_default(),
                size: m.data.len() as u64,
                compressed_size: m.compressed_size,
                modified: (m.modified != 0).then(|| unix_date_time(m.modified)),
                compression: "deflate",
                index,
            })
            .collect(),
    };
    let mut last: HashMap<&str, usize> = HashMap::new();
    for (i, l) in all.iter().enumerate() {
        last.insert(&l.name, i);
    }
    let keep: Vec<bool> = all.iter().enumerate().map(|(i, l)| last.get(l.name.as_str()) == Some(&i)).collect();
    all.into_iter().zip(keep).filter_map(|(l, k)| k.then_some(l)).collect()
}

/// The overall compression: the one method all entries use, or "mixed".
fn compression_of(opened: &Opened<'_>) -> &'static str {
    match opened {
        Opened::Gzip(_) => "deflate",
        Opened::Zip(a) => {
            let mut methods = a.entries.iter().map(|e| method_name(e.method));
            match methods.next() {
                None => "stored",
                Some(first) if methods.all(|m| m == first) => first,
                Some(_) => "mixed",
            }
        }
    }
}

/// The index of the entry named name (the later, of two of that name).
fn find(opened: &Opened<'_>, name: &str) -> Option<usize> {
    match opened {
        Opened::Zip(a) => a.find(name),
        Opened::Gzip(members) => members.iter().rposition(|m| m.name.as_deref().unwrap_or("") == name),
    }
}

/// What entry index holds, checked against the archive; made counts what this call has opened.
fn extract(call: &mut CallContext<'_>, opened: &Opened<'_>, index: usize, made: &mut u64) -> Result<Vec<u8>, XPathError> {
    let dc = &mut *call.dynamic;
    let left = limit(dc, *made);
    let data = match opened {
        Opened::Zip(a) => a.extract(index, left, &mut |_| dc.tick()).map_err(|f| failure(dc, f))?,
        Opened::Gzip(members) => {
            let data = &members[index].data;
            if data.len() > left {
                return Err(zip_error(dc, ZipError::new("too-large", "an entry opens to more than the evaluation may make")));
            }
            data.clone()
        }
    };
    *made += data.len() as u64;
    Ok(data)
}

fn extract_named(call: &mut CallContext<'_>, opened: &Opened<'_>, name: &str, made: &mut u64) -> Result<Vec<u8>, XPathError> {
    let index = find(opened, name).ok_or_else(|| arch_error("unknown-entry", format!("the archive has no entry named {name:?}")))?;
    extract(call, opened, index, made)
}

// Times. A zip archive's are local times with no timezone (MS-DOS's), to the even second, 1980 to 2107; a gzip
// file's are seconds since 1970-01-01T00:00:00Z.

fn dos_date_time(t: DosTime) -> Option<DateTimeValue> {
    let (year, month, day, hour, minute, second) = t.fields();
    let month = u8::try_from(month).ok().filter(|m| (1..=12).contains(m))?;
    let day = u8::try_from(day).ok().filter(|&d| d >= 1 && d <= days_in_month(year, month))?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(DateTimeValue { year, month, day, hour: hour as u8, minute: minute as u8, second: Decimal::from(i64::from(second)), timezone: None })
}

fn unix_date_time(seconds: u32) -> DateTimeValue {
    let seconds = i128::from(seconds);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    DateTimeValue {
        year: i64::try_from(year).unwrap_or(1970),
        month,
        day,
        hour: (of_day / 3600) as u8,
        minute: (of_day / 60 % 60) as u8,
        second: Decimal::from((of_day % 60) as i64),
        timezone: Some(0),
    }
}

fn whole_seconds(t: &DateTimeValue) -> u32 {
    t.second.floor().to_integer().as_i64().and_then(|s| u32::try_from(s).ok()).unwrap_or(0)
}

/// t as a zip archive writes it: its fields as they are (a zip time has no timezone).
fn to_dos(t: &DateTimeValue) -> Result<DosTime, XPathError> {
    DosTime::new(t.year, u32::from(t.month), u32::from(t.day), u32::from(t.hour), u32::from(t.minute), whole_seconds(t))
        .ok_or_else(|| arch_error("read-error", "a zip archive's times are from 1980 to 2107"))
}

/// t as a gzip file writes it: seconds since 1970 (a time with no timezone taken as UTC).
fn to_unix(t: &DateTimeValue) -> Result<u32, XPathError> {
    let seconds = days_from_civil(t.year, t.month, t.day) * 86_400 + i128::from(t.hour) * 3600 + i128::from(t.minute) * 60 + i128::from(whole_seconds(t))
        - i128::from(t.timezone.unwrap_or(0)) * 60;
    u32::try_from(seconds).ok().filter(|&s| s != 0).ok_or_else(|| arch_error("read-error", "a gzip file's times are from 1970-01-01T00:00:01Z to 2106"))
}

// Writing. Both kinds of archive are written from a plan: each entry's name, what it holds (new data, or an entry
// of the archive read, copied as it is) and its time.

enum Body {
    New { data: Vec<u8>, compress: bool },
    Kept(usize),
}

#[derive(Clone)]
enum When {
    /// The time it had (an entry kept), or none for a new one.
    Same,
    /// The time of the archive's entry with this index (an entry updated).
    Of(usize),
    Given(DateTimeValue),
}

struct Planned {
    name: String,
    body: Body,
    when: When,
}

/// The planned entries, a name given again replacing the data of its first (its place stays).
#[derive(Default)]
struct Plan {
    entries: Vec<Planned>,
    by_name: HashMap<String, usize>,
}

impl Plan {
    fn put(&mut self, entry: Planned) {
        match self.by_name.get(&entry.name) {
            Some(&i) => self.entries[i] = entry,
            None => {
                self.by_name.insert(entry.name.clone(), self.entries.len());
                self.entries.push(entry);
            }
        }
    }
}

/// The data a new entry named name holds: none for a directory (a name that ends with "/").
fn entry_data(name: &str, data: Vec<u8>) -> Vec<u8> {
    if name.ends_with('/') { Vec::new() } else { data }
}

fn write(call: &mut CallContext<'_>, format: Format, opened: Option<&Opened<'_>>, plan: Plan) -> Result<Sequence, XPathError> {
    let bytes = match format {
        Format::Zip => {
            let archive = match opened {
                Some(Opened::Zip(a)) => Some(a),
                _ => None,
            };
            let mut entries = Vec::with_capacity(plan.entries.len());
            for p in plan.entries {
                let old = match &p.body {
                    Body::Kept(i) => archive.map(|a| &a.entries[*i]),
                    Body::New { .. } => None,
                };
                let modified = match (&p.when, old) {
                    (When::Given(t), _) => to_dos(t)?,
                    (When::Of(i), _) => archive.map_or(DosTime::EARLIEST, |a| a.entries[*i].modified),
                    (When::Same, Some(e)) => e.modified,
                    (When::Same, None) => DosTime::EARLIEST,
                };
                let content = match p.body {
                    Body::New { data, compress } => Content::Data { bytes: Cow::Owned(data), compress },
                    Body::Kept(i) => {
                        let a = archive.ok_or_else(|| arch_error("read-error", "an entry was kept from no zip archive"))?;
                        let e = &a.entries[i];
                        if e.encrypted() {
                            return Err(arch_error("read-error", format!("{} is encrypted, and cannot be written again", e.name)));
                        }
                        Content::Raw { method: e.method, crc: e.crc, size: e.size, compressed: a.raw_data(i) }
                    }
                };
                entries.push(NewEntry { name: p.name, content, modified });
                call.dynamic.tick()?;
            }
            zip::write(entries).map_err(|z| zip_error(call.dynamic, z))?
        }
        Format::Gzip => {
            let members = match opened {
                Some(Opened::Gzip(m)) => Some(m),
                _ => None,
            };
            let mut owned: Vec<(Option<String>, u32, Cow<'_, [u8]>)> = Vec::with_capacity(plan.entries.len());
            for p in plan.entries {
                let old = match &p.body {
                    Body::Kept(i) => members.map(|m| &m[*i]),
                    Body::New { .. } => None,
                };
                let modified = match (&p.when, old) {
                    (When::Given(t), _) => to_unix(t)?,
                    (When::Of(i), _) => members.map_or(0, |m| m[*i].modified),
                    (When::Same, Some(m)) => m.modified,
                    (When::Same, None) => 0,
                };
                let data: Cow<'_, [u8]> = match p.body {
                    Body::New { data, .. } => Cow::Owned(data),
                    Body::Kept(i) => Cow::Borrowed(&members.ok_or_else(|| arch_error("read-error", "a member was kept from no gzip file"))?[i].data),
                };
                let name = (!p.name.is_empty()).then_some(p.name);
                owned.push((name, modified, data));
            }
            let list: Vec<gzip::NewMember<'_>> = owned.iter().map(|(name, modified, data)| gzip::NewMember { name: name.clone(), modified: *modified, data }).collect();
            gzip::write(&list).map_err(|z| zip_error(call.dynamic, z))?
        }
    };
    if bytes.len() as u64 > call.dynamic.bytes_left() {
        call.dynamic.charge(bytes.len() as u64)?;
    }
    Ok(binary(bytes))
}

/// The plan that keeps every entry of an archive as it is (each name once).
fn keep_all(opened: &Opened<'_>, except: &[&str]) -> Plan {
    let mut plan = Plan::default();
    for l in listing(opened) {
        if !except.contains(&l.name.as_str()) {
            plan.put(Planned { name: l.name, body: Body::Kept(l.index), when: When::Same });
        }
    }
    plan
}

/// Whether an entry kept with index i is compressed (what an update of it keeps).
fn compressed(opened: &Opened<'_>, index: usize) -> bool {
    match opened {
        Opened::Zip(a) => a.entries[index].method != 0,
        Opened::Gzip(_) => true,
    }
}

/// Updates plan (made from opened) with name's new data, in the place of the entry of that name or at the end.
/// Its compression: asked, else the entry's own (an update keeps it), else compress_new; its time: when, else the
/// entry's own.
fn update_entry(plan: &mut Plan, opened: &Opened<'_>, name: String, data: Vec<u8>, when: Option<&DateTimeValue>, asked: Option<bool>, compress_new: bool) {
    let data = entry_data(&name, data);
    let existing = plan.by_name.get(&name).map(|&i| &plan.entries[i]);
    let compress = asked.unwrap_or_else(|| match existing.map(|p| &p.body) {
        Some(Body::Kept(i)) => compressed(opened, *i),
        Some(Body::New { compress, .. }) => *compress,
        None => compress_new,
    });
    let when = match (when, existing) {
        (Some(t), _) => When::Given(t.clone()),
        (None, Some(Planned { body: Body::Kept(i), .. })) => When::Of(*i),
        (None, Some(p)) => p.when.clone(),
        (None, None) => When::Same,
    };
    plan.put(Planned { name, body: Body::New { data, compress }, when });
}

// Arguments.

fn archive_bytes(arg: &[Item]) -> Result<&[u8], XPathError> {
    octets(arg).ok_or_else(|| XPathError::new("XPTY0004", "an archive (xs:base64Binary) is required"))
}

fn strings(arg: &[Item]) -> Vec<&str> {
    arg.iter().filter_map(|i| match i {
        Item::Atomic(a) => a.as_str(),
        _ => None,
    })
    .collect()
}

fn binaries(arg: &[Item]) -> Vec<&[u8]> {
    arg.iter().filter_map(|i| octets(std::slice::from_ref(i))).collect()
}

/// encoding when strings may be decoded with it: arch:unknown-encoding when they may not.
fn decoding(call: &CallContext<'_>, encoding: &str) -> Result<(), XPathError> {
    check_encoding(encoding, call.dynamic.resources.decoder.as_ref()).map_err(|e| arch_error("unknown-encoding", e.message))
}

fn decode(call: &CallContext<'_>, data: &[u8], encoding: &str) -> Result<String, XPathError> {
    decoding(call, encoding)?;
    decode_named(data, encoding, call.dynamic.resources.decoder.as_ref()).map_err(|e| arch_error("decoding-error", e.message))
}

fn encode(text: &str, encoding: &str) -> Result<Vec<u8>, XPathError> {
    encode_text(text, encoding).map_err(|e| match e {
        EncodeError::UnknownEncoding(m) => arch_error("unknown-encoding", m),
        EncodeError::Unencodable(m) => XPathError::new("SERE0008", m),
    })
}

// The options and entry elements.

/// The value of option local in an arch:options or arch:entry element: the value attribute of its first child
/// arch:local, else its own attribute attribute (as arch:options and arch:entries write it).
fn element_option(element: &NodeRef, local: &str, attribute: &str) -> Option<String> {
    let doc = &element.doc;
    let mut c = doc.first_child_of(element.index);
    while c != Document::NONE {
        if doc.kind_of(c) == NodeKind::Element {
            let child = NodeRef::node(doc, c);
            if child.namespace_uri() == ARCH_NAMESPACE && child.local_name() == local {
                return attribute_of(doc, c, "value");
            }
        }
        c = doc.next_sibling_of(c);
    }
    attribute_of(doc, element.index, attribute)
}

fn attribute_of(doc: &Arc<Document>, element: u32, local: &str) -> Option<String> {
    let names = doc.names();
    let first = doc.first_attribute_of(element);
    (first..first + doc.attribute_count_of(element)).find_map(|a| {
        let n = doc.attribute_name(a).fp;
        (names.uri(n).is_empty() && names.local(n) == local).then(|| doc.attribute_value(a).to_owned())
    })
}

/// The archive an options element or map asks for (zip when it names none): arch:read-error for another kind.
fn format_named(name: Option<&str>) -> Result<Format, XPathError> {
    match name.map(str::to_ascii_lowercase).as_deref() {
        None | Some("zip") => Ok(Format::Zip),
        Some("gzip") => Ok(Format::Gzip),
        Some(other) => Err(arch_error("read-error", format!("archives of the format {other:?} are not written (zip and gzip are)"))),
    }
}

/// Whether new entries are compressed, by an algorithm or compression the options give: deflate (the default) or
/// stored.
fn compress_named(name: Option<&str>) -> Result<bool, XPathError> {
    match name.map(str::to_ascii_lowercase).as_deref() {
        None | Some("deflate") => Ok(true),
        Some("stored") => Ok(false),
        Some(other) => Err(arch_error("read-error", format!("entries are not compressed with {other:?} (deflate and stored are)"))),
    }
}

fn value(attribute: &str, value: &str) -> (String, String) {
    (attribute.to_owned(), value.to_owned())
}

/// A parentless element arch:local: attributes on it, the text text (if any), then an empty child arch:name with a
/// value attribute for each child (both the forms the specification shows).
fn description(local: &str, attributes: &[(String, String)], text: Option<&str>, children: &[(String, String)]) -> Item {
    let arch = |local| Name { prefix: "arch", uri: ARCH_NAMESPACE, local };
    let none = |local| Name { prefix: "", uri: "", local };
    let mut b = TreeBuilder::default();
    b.start_element(arch(local), &[NamespaceDecl { prefix: "arch".to_owned(), uri: ARCH_NAMESPACE.to_owned() }]);
    for (name, v) in attributes {
        b.attribute(none(name), v, 0);
    }
    b.end_start_tag();
    if let Some(text) = text {
        b.characters(text);
    }
    for (name, v) in children {
        b.start_element(arch(name), &[]);
        b.attribute(none("value"), v, 0);
        b.end_start_tag();
        b.end_element();
    }
    b.end_element();
    let doc = b.take().expect("a description is small");
    Item::Node(NodeRef::root(&doc))
}

fn date_time_text(t: &DateTimeValue) -> String {
    Atomic::date_time(t.clone(), Type::DateTime).canonical()
}

/// arch:entry: its properties as attributes and as children, its name as its text and as the child arch:name.
fn entry_element(l: &Listed) -> Item {
    let mut properties = vec![value("size", &l.size.to_string()), value("compressed-size", &l.compressed_size.to_string())];
    if let Some(t) = &l.modified {
        properties.push(value("last-modified", &date_time_text(t)));
    }
    properties.push(value("compression", l.compression));
    let children: Vec<(String, String)> = std::iter::once(value("name", &l.name)).chain(properties.iter().cloned()).collect();
    description("entry", &properties, Some(&l.name), &children)
}

// The map interface.

fn key(k: &str) -> Atomic {
    Atomic::string(k)
}

fn map_value<'m>(map: &'m MapItem, k: &str) -> Option<&'m Atomic> {
    map.get(&key(k)).and_then(|v| optional_atomic(v))
}

fn map_string(map: &MapItem, k: &str) -> Option<String> {
    map_value(map, k).map(|a| a.as_str().map_or_else(|| a.canonical(), str::to_owned))
}

fn integer_item(n: u64) -> Item {
    Item::Atomic(Atomic::integer(Integer::from(i64::try_from(n).unwrap_or(i64::MAX))))
}

fn string_item(s: &str) -> Item {
    Item::Atomic(Atomic::string(s))
}

fn as_map(item: &[Item]) -> Option<&MapItem> {
    match item.first() {
        Some(Item::Map(m)) => Some(m),
        _ => None,
    }
}

/// The entries of a map argument: its keys (strings) and their values, in the map's order.
fn map_entries(arg: &[Item]) -> Vec<(String, &Sequence)> {
    as_map(arg).map(|m| m.entries().map(|(k, v)| (k.as_str().map_or_else(|| k.canonical(), str::to_owned), v)).collect()).unwrap_or_default()
}

fn entry_map(l: &Listed, position: usize, content: Option<Vec<u8>>) -> Item {
    let mut m = MapItem::new();
    m.insert(key("position"), vec![integer_item(position as u64)]);
    m.insert(key("size"), vec![integer_item(l.size)]);
    m.insert(key("compressed-size"), vec![integer_item(l.compressed_size)]);
    if let Some(t) = &l.modified {
        m.insert(key("last-modified"), vec![Item::Atomic(Atomic::date_time(t.clone(), Type::DateTime))]);
    }
    m.insert(key("compression"), vec![string_item(l.compression)]);
    if let Some(data) = content {
        m.insert(key("content"), binary(data));
    }
    Item::Map(Arc::new(m))
}

/// Whether an entry's properties (or the defaults) ask for compression: compression-level 0 (or "0"), or
/// compression "stored", ask for none; compression "deflate", or another level, for DEFLATE.
fn map_compress(props: &[Option<&MapItem>], default: bool) -> Result<bool, XPathError> {
    for p in props.iter().flatten() {
        if let Some(c) = map_string(p, "compression") {
            return compress_named(Some(&c));
        }
        if let Some(level) = map_string(p, "compression-level") {
            return Ok(level.trim() != "0" && !level.eq_ignore_ascii_case("stored"));
        }
    }
    Ok(default)
}

/// An entry's new data: its content, a string encoded with its encoding (UTF-8 when it gives none) or binary data.
fn map_content(props: &[Option<&MapItem>]) -> Result<Vec<u8>, XPathError> {
    let encoding = props.iter().flatten().find_map(|p| map_string(p, "encoding"));
    let content = props.first().copied().flatten().and_then(|p| p.get(&key("content")));
    let Some(content) = content else {
        return Ok(Vec::new());
    };
    match optional_atomic(content) {
        None => Ok(Vec::new()),
        Some(a) => match a.as_binary() {
            Some(bytes) if encoding.is_none() => Ok(bytes.to_vec()),
            _ => {
                let text = a.as_str().map_or_else(|| a.canonical(), str::to_owned);
                encode(&text, encoding.as_deref().unwrap_or("utf-8"))
            }
        },
    }
}

fn map_time(props: &[Option<&MapItem>]) -> Option<DateTimeValue> {
    props.iter().flatten().find_map(|p| map_value(p, "last-modified").and_then(Atomic::as_date_time).cloned())
}

/// The keys of entries in the order to write them: those with a position by it (arch:duplicate-position when two
/// share one), then the others in the map's order.
fn map_order<'e>(entries: &'e [(String, &'e Sequence)]) -> Result<Vec<&'e (String, &'e Sequence)>, XPathError> {
    let mut positioned = Vec::new();
    let mut others = Vec::new();
    for e in entries {
        let position = as_map(e.1).and_then(|m| map_value(m, "position")).and_then(|a| a.as_integer().and_then(Integer::as_i64).or_else(|| a.canonical().trim().parse().ok()));
        match position {
            Some(p) => positioned.push((p, e)),
            None => others.push(e),
        }
    }
    positioned.sort_by_key(|(p, _)| *p);
    if let Some(w) = positioned.windows(2).find(|w| w[0].0 == w[1].0) {
        return Err(arch_error("duplicate-position", format!("{:?} and {:?} both ask for position {}", w[0].1.0, w[1].1.0, w[0].0)));
    }
    Ok(positioned.into_iter().map(|(_, e)| e).chain(others).collect())
}

// The functions.

fn options(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let opened = open(call, archive_bytes(&a[0])?)?;
    let (format, compression) = (format_of(&opened).name(), compression_of(&opened));
    // The children are arch:format and arch:algorithm (section 4.1); the attributes as the tests read them.
    Ok(vec![description("options", &[value("format", format), value("compression", compression)], None, &[value("format", format), value("algorithm", compression)])])
}

fn entries(call: &mut CallContext<'_>, a: &mut [Sequence], elements: bool) -> Result<Sequence, XPathError> {
    let opened = open(call, archive_bytes(&a[0])?)?;
    let list = listing(&opened);
    call.dynamic.check_length(list.len())?;
    let mut out = Vec::with_capacity(list.len());
    for l in &list {
        call.dynamic.tick()?;
        out.push(if elements { entry_element(l) } else { string_item(&l.name) });
    }
    Ok(out)
}

fn extract_binary(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut made = 0;
    let mut out = Vec::new();
    for name in strings(&a[1]) {
        out.extend(binary(extract_named(call, &opened, name, &mut made)?));
    }
    Ok(out)
}

fn extract_text(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let encoding = a.get(2).and_then(|e| optional_atomic(e)).and_then(Atomic::as_str).unwrap_or("utf-8").to_owned();
    decoding(call, &encoding)?;
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut made = 0;
    let mut out = Vec::new();
    for name in strings(&a[1]) {
        let data = extract_named(call, &opened, name, &mut made)?;
        out.push(string_item(&decode(call, &data, &encoding)?));
    }
    Ok(out)
}

fn delete_names(call: &mut CallContext<'_>, archive: &[Item], names: &[&str]) -> Result<Sequence, XPathError> {
    let bytes = archive_bytes(archive)?;
    if names.is_empty() {
        return Ok(binary(bytes.to_vec()));
    }
    let opened = open(call, bytes)?;
    if let Some(missing) = names.iter().find(|n| find(&opened, n).is_none()) {
        return Err(arch_error("unknown-entry", format!("the archive has no entry named {missing:?} to delete")));
    }
    let plan = keep_all(&opened, names);
    write(call, format_of(&opened), Some(&opened), plan)
}

fn mismatch(names: usize, data: usize) -> XPathError {
    arch_error("entry-data-mismatch", format!("{names} entry names are given with {data} values"))
}

fn update(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let names = strings(&a[1]);
    let data = binaries(&a[2]);
    if names.len() != data.len() {
        return Err(mismatch(names.len(), data.len()));
    }
    let when = a.get(3).and_then(|t| optional_atomic(t)).and_then(Atomic::as_date_time).cloned();
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut plan = keep_all(&opened, &[]);
    for (name, bytes) in names.into_iter().zip(data) {
        update_entry(&mut plan, &opened, name.to_owned(), bytes.to_vec(), when.as_ref(), None, true);
    }
    write(call, format_of(&opened), Some(&opened), plan)
}

fn create(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let names = strings(&a[0]);
    let data = binaries(&a[1]);
    if names.len() != data.len() {
        return Err(mismatch(names.len(), data.len()));
    }
    let options = a.get(2).and_then(|o| match o.first() {
        Some(Item::Node(n)) => Some(n.clone()),
        _ => None,
    });
    let format = format_named(options.as_ref().and_then(|o| element_option(o, "format", "format")).as_deref())?;
    let compress = compress_named(options.as_ref().and_then(|o| element_option(o, "algorithm", "compression")).as_deref())?;
    let mut plan = Plan::default();
    for (name, bytes) in names.into_iter().zip(data) {
        plan.put(Planned { name: name.to_owned(), body: Body::New { data: entry_data(name, bytes.to_vec()), compress }, when: When::Same });
    }
    write(call, format, None, plan)
}

/// arch:from-files: a zip archive of the files and folders named (fn_file::files_for_archive), deflated.
fn from_files(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let paths: Vec<String> = strings(&a[0]).into_iter().map(str::to_owned).collect();
    let compress = compress_named(None)?;
    let mut plan = Plan::default();
    let mut made = 0;
    for path in &paths {
        for (name, data) in files_for_archive(call, path, &mut made)? {
            plan.put(Planned { body: Body::New { data: entry_data(&name, data), compress }, name, when: When::Same });
        }
    }
    write(call, Format::Zip, None, plan)
}

fn text(_: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let encoding = a.get(1).and_then(|e| optional_atomic(e)).and_then(Atomic::as_str).unwrap_or("utf-8").to_owned();
    let joined: String = strings(&a[0]).concat();
    Ok(binary(encode(&joined, &encoding)?))
}

fn xml(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let params = parameters(a.get(1))?;
    let encoding = a.get(2).and_then(|e| optional_atomic(e)).and_then(Atomic::as_str).unwrap_or("utf-8").to_owned();
    // The encoding is checked before the serialization is made.
    encode("", &encoding)?;
    let meter = call.dynamic.meter();
    let dc = &mut *call.dynamic;
    let text = serialize_metered(&a[0], &params, &mut || dc.tick(), &meter)?;
    Ok(binary(encode(&text, &encoding)?))
}

fn options_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut m = MapItem::new();
    m.insert(key("format"), vec![string_item(format_of(&opened).name())]);
    m.insert(key("compression"), vec![string_item(compression_of(&opened))]);
    Ok(vec![Item::Map(Arc::new(m))])
}

fn entries_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let content = a.get(1).and_then(|c| optional_atomic(c)).and_then(Atomic::as_bool).unwrap_or(false);
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut made = 0;
    let mut m = MapItem::new();
    for (position, l) in listing(&opened).iter().enumerate() {
        call.dynamic.tick()?;
        let data = if content { Some(extract(call, &opened, l.index, &mut made)?) } else { None };
        m.insert(key(&l.name), vec![entry_map(l, position + 1, data)]);
    }
    Ok(vec![Item::Map(Arc::new(m))])
}

fn extract_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut made = 0;
    let mut out = MapItem::new();
    for (name, props) in map_entries(&a[1]) {
        let data = extract_named(call, &opened, &name, &mut made)?;
        let mut entry = as_map(props).cloned().unwrap_or_default();
        let content = match map_string(&entry, "encoding") {
            Some(encoding) => vec![string_item(&decode(call, &data, &encoding)?)],
            None => binary(data),
        };
        entry.insert(key("content"), content);
        out.insert(key(&name), vec![Item::Map(Arc::new(entry))]);
    }
    Ok(vec![Item::Map(Arc::new(out))])
}

fn extract_binary_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut made = 0;
    let mut out = Vec::new();
    for (name, _) in map_entries(&a[1]) {
        out.extend(binary(extract_named(call, &opened, &name, &mut made)?));
    }
    Ok(out)
}

fn extract_text_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let given = a.get(2).and_then(|e| optional_atomic(e)).and_then(Atomic::as_str).map(str::to_owned);
    if let Some(encoding) = &given {
        decoding(call, encoding)?;
    }
    let opened = open(call, archive_bytes(&a[0])?)?;
    let mut made = 0;
    let mut out = Vec::new();
    for (name, props) in map_entries(&a[1]) {
        let encoding = as_map(props).and_then(|m| map_string(m, "encoding")).or_else(|| given.clone()).unwrap_or_else(|| "utf-8".to_owned());
        decoding(call, &encoding)?;
        let data = extract_named(call, &opened, &name, &mut made)?;
        out.push(string_item(&decode(call, &data, &encoding)?));
    }
    Ok(out)
}

fn create_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let defaults = a.get(1).and_then(|d| as_map(d));
    let format = format_named(defaults.and_then(|d| map_string(d, "format")).as_deref())?;
    let compress = compress_named(defaults.and_then(|d| map_string(d, "compression")).as_deref())?;
    let entries = map_entries(&a[0]);
    let mut plan = Plan::default();
    for (name, props) in map_order(&entries)? {
        let props = [as_map(props), defaults];
        let data = entry_data(name, map_content(&props)?);
        let compress = map_compress(&props, compress)?;
        let when = map_time(&props).map_or(When::Same, When::Given);
        plan.put(Planned { name: name.clone(), body: Body::New { data, compress }, when });
    }
    write(call, format, None, plan)
}

fn update_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let defaults = a.get(2).and_then(|d| as_map(d));
    let opened = open(call, archive_bytes(&a[0])?)?;
    let entries = map_entries(&a[1]);
    let mut plan = keep_all(&opened, &[]);
    for (name, props) in map_order(&entries)? {
        let props = [as_map(props), defaults];
        let data = map_content(&props)?;
        // The entry's own compression, if it asks for one; else an entry updated keeps its own, and a new one
        // takes the defaults'.
        let own = props[0].filter(|p| p.contains(&key("compression")) || p.contains(&key("compression-level")));
        let asked = own.map(|p| map_compress(&[Some(p)], true)).transpose()?;
        let compress_new = map_compress(&props, true)?;
        update_entry(&mut plan, &opened, name.clone(), data, map_time(&props).as_ref(), asked, compress_new);
    }
    write(call, format_of(&opened), Some(&opened), plan)
}

fn delete_map(call: &mut CallContext<'_>, a: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let names: Vec<String> = map_entries(&a[1]).into_iter().map(|(k, _)| k).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    delete_names(call, &a[0], &names)
}

pub fn register_archive_functions(library: &mut FunctionLibrary) {
    const NS: &str = ARCH_NAMESPACE;
    const B: &str = "xs:base64Binary";
    const S: &str = "xs:string";
    const NAMES: &str = "xs:string*";
    const ENTRIES: &str = "map(xs:string,map(xs:string,item()*))";
    const ENTRIES_OPT: &str = "map(xs:string,map(xs:string,item()?))";
    const ANY_MAP: &str = "map(xs:string,item()*)";
    const PARAMS: &str = "element(Q{http://www.w3.org/2010/xslt-xquery-serialization}serialization-parameters)?";
    define(library, NS, "options", &[B], options);
    define(library, NS, "entry-names", &[B], |call, a| entries(call, a, false));
    define(library, NS, "entries", &[B], |call, a| entries(call, a, true));
    define(library, NS, "extract-binary", &[B, NAMES], extract_binary);
    define(library, NS, "extract-text", &[B, NAMES], extract_text);
    define(library, NS, "extract-text", &[B, NAMES, S], extract_text);
    define(library, NS, "delete", &[B, NAMES], |call, a| {
        let names = strings(&a[1]);
        delete_names(call, &a[0], &names)
    });
    define(library, NS, "update", &[B, NAMES, "xs:base64Binary*"], update);
    define(library, NS, "update", &[B, NAMES, "xs:base64Binary*", "xs:dateTime"], update);
    define(library, NS, "from-files", &[NAMES], from_files);
    define(library, NS, "create", &[NAMES, "xs:base64Binary*"], create);
    define(library, NS, "create", &[NAMES, "xs:base64Binary*", "element(Q{http://expath.org/ns/archive}options)"], create);
    define(library, NS, "to-files", &[B], |_, _| Err(XPathError::new("KXNI0001", "arch:to-files writes files, which this version does not do")));
    define(library, NS, "text", &[NAMES], text);
    define(library, NS, "text", &[NAMES, S], text);
    define(library, NS, "xml", &["item()*"], xml);
    define(library, NS, "xml", &["item()*", PARAMS], xml);
    define(library, NS, "xml", &["item()*", PARAMS, S], xml);
    define(library, NS, "options-map", &[B], options_map);
    define(library, NS, "entries-map", &[B], entries_map);
    define(library, NS, "entries-map", &[B, "xs:boolean"], entries_map);
    define(library, NS, "extract-map", &[B, ENTRIES_OPT], extract_map);
    define(library, NS, "extract-binary-map", &[B, ANY_MAP], extract_binary_map);
    define(library, NS, "extract-text-map", &[B, ENTRIES_OPT], extract_text_map);
    define(library, NS, "extract-text-map", &[B, ENTRIES_OPT, S], extract_text_map);
    define(library, NS, "create-map", &[ENTRIES], create_map);
    define(library, NS, "create-map", &[ENTRIES, ANY_MAP], create_map);
    define(library, NS, "update-map", &[B, ENTRIES], update_map);
    define(library, NS, "update-map", &[B, ENTRIES, ANY_MAP], update_map);
    define(library, NS, "delete-map", &[B, ANY_MAP], delete_map);
}
