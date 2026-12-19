//! The JSON functions of F&O 3.1 section 17.5: fn:parse-json (17.5.1), fn:json-to-xml (17.5.3) and fn:xml-to-json
//! (17.5.4). (fn:json-doc reads a resource as fn:unparsed-text does, and comes with it.)

use std::collections::HashSet;
use std::sync::Arc;

use super::context::FN_NAMESPACE;
use super::function_item::call_function;
use super::functions::{CallContext, FunctionLibrary, define};
use super::options::{boolean_option, function_option, options_map, string_option};
use super::fn_node::node_of;
use crate::core::double::{format_double, parse_double};
use crate::core::error::XPathError;
use crate::json::{Escaping, Event, InvalidEscape, JsonError, RawString, Reader, normalized_key, write_string};
use crate::tree::{Document, NodeKind, NodeRef, TreeBuilder};
use crate::xdm::array::ArrayItem;
use crate::xml::{Name, NamespaceDecl, Receiver};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::map::MapItem;

type Args = [Sequence];
type R = Result<Sequence, XPathError>;

fn grammar_error(e: JsonError) -> XPathError {
    XPathError::new("FOJS0001", format!("not JSON: {} (at byte {})", e.message, e.offset))
}

fn option_error(message: impl Into<String>) -> XPathError {
    XPathError::new("FOJS0005", message)
}

/// The escape and fallback options, which both parse-json and json-to-xml take (and liberal, which changes
/// nothing: the grammar stays strict, which the specification permits).
struct StringOptions {
    escaping: Escaping,
    fallback: Option<Item>,
}

fn string_options(options: Option<&MapItem>) -> Result<StringOptions, XPathError> {
    let Some(options) = options else {
        return Ok(StringOptions { escaping: Escaping::Unescaped, fallback: None });
    };
    boolean_option(options, "liberal")?;
    let escape = boolean_option(options, "escape")?;
    let fallback = function_option(options, "fallback", "function(xs:string) as xs:string")?;
    if escape == Some(true) && fallback.is_some() {
        return Err(option_error("the fallback option cannot be given with escape: true"));
    }
    // The default is false (17.5.3's table, 17.5.1's examples; 17.5.1's table says true by mistake).
    let escaping = if escape == Some(true) { Escaping::Escaped } else { Escaping::Unescaped };
    Ok(StringOptions { escaping, fallback })
}

/// raw decoded as the options say: a character XML does not allow is what the fallback function returns for its
/// escape (U+FFFD when there is none).
fn decode(call: &mut CallContext<'_>, raw: RawString<'_>, options: &StringOptions) -> Result<String, XPathError> {
    let version = call.dynamic.xml_version;
    raw.decode(options.escaping, version, &mut |escape: &str| match &options.fallback {
        None => Ok("\u{FFFD}".to_owned()),
        Some(f) => {
            let value = call_function(f, vec![vec![Item::Atomic(Atomic::string(escape))]], call.dynamic)?;
            match value.first() {
                Some(Item::Atomic(a)) => Ok(a.as_str().unwrap_or_default().to_owned()),
                _ => Err(XPathError::new("XPTY0004", "the fallback function must return a string")),
            }
        }
    })
}

/// The duplicates option of parse-json.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Duplicates {
    UseFirst,
    UseLast,
    Reject,
}

/// What parse-json is inside of: an array's members so far, or an object's entries and the key of the next one.
enum Frame {
    Array(Vec<Sequence>),
    Object(MapItem, String),
}

/// fn:parse-json: the JSON text as XDM values - objects as maps, arrays as arrays, strings, numbers as xs:double,
/// booleans, null as the empty sequence. Built with a stack of its own (no recursion); each event a step of work,
/// each map and array held to the sequence limit.
fn parse_json(call: &mut CallContext<'_>, a: &Args) -> R {
    let Some(text) = a[0].first().and_then(|i| if let Item::Atomic(x) = i { x.as_str() } else { None }) else {
        return Ok(Sequence::new());
    };
    parse_json_text(call, text, a.get(1))
}

/// parse_json's value for text, with the options map options_arg (fn:json-doc's too).
pub(super) fn parse_json_text(call: &mut CallContext<'_>, text: &str, options_arg: Option<&Sequence>) -> R {
    let options = match options_arg {
        Some(arg) => Some(options_map(arg)?),
        None => None,
    };
    let strings = string_options(options)?;
    let duplicates = match options.map(|o| string_option(o, "duplicates")).transpose()?.flatten().as_deref() {
        None | Some("use-first") => Duplicates::UseFirst,
        Some("use-last") => Duplicates::UseLast,
        Some("reject") => Duplicates::Reject,
        Some(other) => return Err(option_error(format!("duplicates: {other} is not use-first, use-last or reject"))),
    };
    let mut reader = Reader::new(text);
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<Sequence> = None;
    while let Some(event) = reader.next_event().map_err(grammar_error)? {
        call.dynamic.tick()?;
        let value = match event {
            Event::StartArray => {
                stack.push(Frame::Array(Vec::new()));
                continue;
            }
            Event::StartObject => {
                stack.push(Frame::Object(MapItem::new(), String::new()));
                continue;
            }
            Event::Key(raw) => {
                let key = decode(call, raw, &strings)?;
                if let Some(Frame::Object(_, pending)) = stack.last_mut() {
                    *pending = key;
                }
                continue;
            }
            Event::EndArray | Event::EndObject => match stack.pop() {
                Some(Frame::Array(members)) => vec![Item::Array(Arc::new(ArrayItem::new(members)))],
                Some(Frame::Object(map, _)) => vec![Item::Map(Arc::new(map))],
                None => Sequence::new(),
            },
            Event::String(raw) => vec![Item::Atomic(Atomic::string(decode(call, raw, &strings)?))],
            Event::Number(n) => vec![Item::Atomic(Atomic::double(parse_double(n).unwrap_or(f64::NAN)))],
            Event::Boolean(b) => vec![Item::Atomic(Atomic::boolean(b))],
            Event::Null => Sequence::new(),
        };
        match stack.last_mut() {
            None => root = Some(value),
            Some(Frame::Array(members)) => {
                members.push(value);
                call.dynamic.check_length(members.len())?;
            }
            Some(Frame::Object(map, key)) => {
                let key = Atomic::string(std::mem::take(key));
                let present = map.contains(&key);
                match duplicates {
                    Duplicates::UseFirst if present => {}
                    Duplicates::Reject if present => {
                        return Err(XPathError::new("FOJS0003", format!("the key \"{}\" is used twice", key.canonical())));
                    }
                    _ => {
                        map.insert(key, value);
                    }
                }
                call.dynamic.check_length(map.size())?;
            }
        }
    }
    Ok(root.unwrap_or_default())
}

/// The duplicates option of json-to-xml.
#[derive(Clone, Copy, PartialEq, Eq)]
enum XmlDuplicates {
    Retain,
    UseFirst,
    Reject,
}

fn fn_name(local: &str) -> Name<'_> {
    Name { prefix: "", uri: FN_NAMESPACE, local }
}

fn no_namespace(local: &str) -> Name<'_> {
    Name { prefix: "", uri: "", local }
}

/// Where json-to-xml is: what each open object's keys have been (for use-first and reject; None for arrays and
/// for retain), the key of the value to come, and how deep inside a value it is skipping (a duplicate under
/// use-first).
struct XmlBuild {
    out: TreeBuilder,
    keys: Vec<Option<HashSet<String>>>,
    key: Option<(String, bool)>,
    skipping: usize,
    first: bool,
}

impl XmlBuild {
    /// The start tag of the element for a value: the namespace declared on the outermost, its key and escaped-key.
    fn open(&mut self, local: &str) {
        let declared: &[NamespaceDecl] = if self.first { &[NamespaceDecl { prefix: String::new(), uri: FN_NAMESPACE.to_owned() }] } else { &[] };
        self.first = false;
        self.out.start_element(fn_name(local), declared);
        if let Some((key, escaped)) = self.key.take() {
            self.out.attribute(no_namespace("key"), &key, 0);
            if escaped {
                self.out.attribute(no_namespace("escaped-key"), "true", 0);
            }
        }
    }

    fn leaf(&mut self, local: &str, text: &str, escaped: bool) {
        self.open(local);
        if escaped {
            self.out.attribute(no_namespace("escaped"), "true", 0);
        }
        self.out.end_start_tag();
        self.out.characters(text);
        self.out.end_element();
    }
}

/// fn:json-to-xml: the JSON text as the XML representation of JSON (17.4.2) - a document node, its element in the
/// namespace http://www.w3.org/2005/xpath-functions (declared as the default namespace), numbers as written, no
/// white space; escaped="true" / escaped-key="true" where escape: true left a backslash in a string or a key.
fn json_to_xml(call: &mut CallContext<'_>, a: &Args) -> R {
    let Some(text) = a[0].first().and_then(|i| if let Item::Atomic(x) = i { x.as_str() } else { None }) else {
        return Ok(Sequence::new());
    };
    let options = match a.get(1) {
        Some(arg) => Some(options_map(arg)?),
        None => None,
    };
    let strings = string_options(options)?;
    let duplicates = match options.map(|o| string_option(o, "duplicates")).transpose()?.flatten().as_deref() {
        None | Some("retain") => XmlDuplicates::Retain,
        Some("use-first") => XmlDuplicates::UseFirst,
        Some("reject") => XmlDuplicates::Reject,
        Some(other) => return Err(option_error(format!("duplicates: {other} is not retain, use-first or reject"))),
    };
    if options.map(|o| boolean_option(o, "validate")).transpose()?.flatten() == Some(true) {
        return Err(XPathError::new("FOJS0004", "json-to-xml cannot validate: there is no schema-aware processing"));
    }
    let escaped = strings.escaping == Escaping::Escaped;
    let mut b = XmlBuild { out: TreeBuilder::default(), keys: Vec::new(), key: None, skipping: 0, first: true };
    b.out.start_document(&call.site.base_uri);
    let mut reader = Reader::new(text);
    while let Some(event) = reader.next_event().map_err(grammar_error)? {
        call.dynamic.tick()?;
        if b.skipping > 0 {
            match event {
                Event::StartArray | Event::StartObject => b.skipping += 1,
                Event::EndArray | Event::EndObject => b.skipping -= 1,
                _ => {}
            }
            continue;
        }
        match event {
            Event::Key(raw) => {
                let key = decode(call, raw, &strings)?;
                if let Some(Some(seen)) = b.keys.last_mut()
                    && !seen.insert(key.clone())
                {
                    if duplicates == XmlDuplicates::Reject {
                        return Err(XPathError::new("FOJS0003", format!("the key \"{key}\" is used twice")));
                    }
                    // use-first: the value of this entry is left out, all of it.
                    b.skipping = match reader.next_event().map_err(grammar_error)? {
                        Some(Event::StartArray | Event::StartObject) => 1,
                        _ => 0,
                    };
                    continue;
                }
                let has_backslash = escaped && key.contains('\\');
                b.key = Some((key, has_backslash));
            }
            Event::StartArray => {
                b.open("array");
                b.out.end_start_tag();
                b.keys.push(None);
            }
            Event::StartObject => {
                b.open("map");
                b.out.end_start_tag();
                b.keys.push((duplicates != XmlDuplicates::Retain).then(HashSet::new));
            }
            Event::EndArray | Event::EndObject => {
                b.out.end_element();
                b.keys.pop();
            }
            Event::String(raw) => {
                let value = decode(call, raw, &strings)?;
                let has_backslash = escaped && value.contains('\\');
                b.leaf("string", &value, has_backslash);
            }
            Event::Number(n) => b.leaf("number", n, false),
            Event::Boolean(v) => b.leaf("boolean", if v { "true" } else { "false" }, false),
            Event::Null => b.leaf("null", "", false),
        }
    }
    b.out.end_document();
    let tree = b.out.take().map_err(|e| XPathError::new(e.code, e.message))?;
    // The tree is counted as made (KXLM0003).
    call.dynamic.charge(tree.bytes())?;
    Ok(vec![Item::Node(NodeRef::root(&tree))])
}

fn not_json(message: impl Into<String>) -> XPathError {
    XPathError::new("FOJS0006", message)
}

fn invalid_escape(_: InvalidEscape) -> XPathError {
    XPathError::new("FOJS0007", "an escaped string or key holds an invalid JSON escape sequence")
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// xs:boolean's lexical form, white space collapsed; None for anything else.
fn boolean_lexical(s: &str) -> Option<bool> {
    match s.trim_matches(is_space) {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// The kinds of element of the XML representation of JSON.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JsonKind {
    Map,
    Array,
    String,
    Number,
    Boolean,
    Null,
}

/// What holds an element: nothing (the outermost), a map, or an array.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Top,
    Map,
    Array,
}

fn json_kind(doc: &Arc<Document>, element: u32) -> Result<JsonKind, XPathError> {
    let node = NodeRef::node(doc, element);
    if node.namespace_uri() != FN_NAMESPACE {
        return Err(not_json(format!("{} is not an element of the XML representation of JSON", node.local_name())));
    }
    Ok(match node.local_name() {
        "map" => JsonKind::Map,
        "array" => JsonKind::Array,
        "string" => JsonKind::String,
        "number" => JsonKind::Number,
        "boolean" => JsonKind::Boolean,
        "null" => JsonKind::Null,
        other => return Err(not_json(format!("{other} is not an element of the XML representation of JSON"))),
    })
}

/// The attributes the schema allows an element (C.2): key and escaped-key on a map's child (key required) and on
/// the outermost element, escaped on a string; attributes of other namespaces ignored. The key and whether it is
/// escaped, when there is one.
fn json_attributes(doc: &Arc<Document>, element: u32, kind: JsonKind, within: Within) -> Result<(Option<String>, bool, bool), XPathError> {
    let (mut key, mut escaped_key, mut escaped) = (None, false, false);
    let first = doc.first_attribute_of(element);
    for a in first..first + doc.attribute_count_of(element) {
        let name = doc.attribute_name(a);
        let (uri, local) = (doc.names().uri(name.fp), doc.names().local(name.fp));
        if uri == FN_NAMESPACE {
            return Err(not_json(format!("the attribute {local} is in the namespace of the XML representation of JSON")));
        }
        if !uri.is_empty() {
            continue;
        }
        let value = doc.attribute_value(a);
        match local {
            "key" if within != Within::Array => key = Some(value.to_owned()),
            "escaped-key" if within != Within::Array => {
                escaped_key = boolean_lexical(value).ok_or_else(|| not_json(format!("escaped-key=\"{value}\" is not a boolean")))?;
            }
            "escaped" if kind == JsonKind::String => {
                escaped = boolean_lexical(value).ok_or_else(|| not_json(format!("escaped=\"{value}\" is not a boolean")))?;
            }
            _ => return Err(not_json(format!("the attribute {local} is not allowed here"))),
        }
    }
    if within == Within::Map && key.is_none() {
        return Err(not_json("an entry of a map has no key"));
    }
    Ok((key, escaped_key, escaped))
}

/// The children of an element that matter to xml-to-json (comments and processing instructions do not): its element
/// children, and whether it has text children - any, and any that is not only white space.
struct JsonChildren {
    elements: Vec<u32>,
    text: bool,
    non_space_text: bool,
}

fn json_children(call: &mut CallContext<'_>, doc: &Arc<Document>, element: u32) -> Result<JsonChildren, XPathError> {
    let mut children = JsonChildren { elements: Vec::new(), text: false, non_space_text: false };
    let mut c = doc.first_child_of(element);
    while c != Document::NONE {
        call.dynamic.tick()?;
        match doc.kind_of(c) {
            NodeKind::Element => children.elements.push(c),
            NodeKind::Text => {
                children.text = true;
                children.non_space_text |= !doc.text_of(c).chars().all(is_space);
            }
            _ => {}
        }
        c = doc.next_sibling_of(c);
    }
    Ok(children)
}

/// What xml-to-json still has to do: an element to write (what holds it, how deep it is), the comma between two
/// members, or the end of a map or an array (its bracket, how deep it is, whether it has members).
enum JsonWork {
    Value(u32, Within, usize),
    Comma,
    Close(&'static str, usize, bool),
}

/// fn:xml-to-json: an element (or a document node holding one element and no text) of the XML representation of
/// JSON written as JSON text - no white space, or with indent each member on a line of its own, two spaces deeper
/// than what holds it, and a space after a key. The tree is walked with a stack of its own. FOJS0006 for what the
/// schema of C.2 does not allow, FOJS0007 for an invalid escape.
fn xml_to_json(call: &mut CallContext<'_>, a: &Args) -> R {
    let Some(node) = node_of(&a[0]).cloned() else {
        return Ok(Sequence::new());
    };
    let indent = match a.get(1) {
        Some(arg) => boolean_option(options_map(arg)?, "indent")?.unwrap_or(false),
        None => false,
    };
    let line = |out: &mut String, depth: usize| {
        if indent {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", depth));
        }
    };
    let doc = node.doc.clone();
    let top = match node.kind() {
        NodeKind::Element => node.index,
        NodeKind::Document => {
            let children = json_children(call, &doc, node.index)?;
            match (children.elements.as_slice(), children.text) {
                ([only], false) => *only,
                _ => return Err(not_json("a document node must hold one element and no text")),
            }
        }
        _ => return Err(not_json("xml-to-json takes an element or a document node")),
    };
    let mut out = String::new();
    let mut work = vec![JsonWork::Value(top, Within::Top, 0)];
    while let Some(next) = work.pop() {
        call.dynamic.tick()?;
        let (element, within, depth) = match next {
            JsonWork::Comma => {
                out.push(',');
                continue;
            }
            JsonWork::Close(close, depth, members) => {
                if members {
                    line(&mut out, depth);
                }
                out.push_str(close);
                continue;
            }
            JsonWork::Value(element, within, depth) => (element, within, depth),
        };
        if within != Within::Top {
            line(&mut out, depth);
        }
        let kind = json_kind(&doc, element)?;
        let (key, escaped_key, escaped) = json_attributes(&doc, element, kind, within)?;
        if within == Within::Map
            && let Some(key) = &key
        {
            out.push('"');
            write_string(&mut out, key, escaped_key).map_err(invalid_escape)?;
            out.push_str(if indent { "\": " } else { "\":" });
        }
        let JsonChildren { elements: children, text, non_space_text } = json_children(call, &doc, element)?;
        let value = || NodeRef::node(&doc, element).string_value();
        match kind {
            JsonKind::Map | JsonKind::Array => {
                if non_space_text {
                    return Err(not_json("a map or array holds text"));
                }
                let child_within = if kind == JsonKind::Map { Within::Map } else { Within::Array };
                if kind == JsonKind::Map {
                    let mut keys = HashSet::with_capacity(children.len());
                    for &child in &children {
                        let (key, escaped_key, _) = json_attributes(&doc, child, json_kind(&doc, child)?, Within::Map)?;
                        let normalized = normalized_key(key.as_deref().unwrap_or_default(), escaped_key).map_err(invalid_escape)?;
                        if !keys.insert(normalized) {
                            return Err(not_json(format!("the key \"{}\" is used twice in a map", key.unwrap_or_default())));
                        }
                    }
                }
                let (open, close) = if kind == JsonKind::Map { ("{", "}") } else { ("[", "]") };
                out.push_str(open);
                work.push(JsonWork::Close(close, depth, !children.is_empty()));
                for (i, &child) in children.iter().enumerate().rev() {
                    work.push(JsonWork::Value(child, child_within, depth + 1));
                    if i > 0 {
                        work.push(JsonWork::Comma);
                    }
                }
            }
            _ if !children.is_empty() => return Err(not_json("a string, number, boolean or null holds an element")),
            JsonKind::Null if text => return Err(not_json("null must be empty")),
            JsonKind::Null => out.push_str("null"),
            JsonKind::Boolean => match boolean_lexical(&value()) {
                Some(true) => out.push_str("true"),
                Some(false) => out.push_str("false"),
                None => return Err(not_json("a boolean holds no xs:boolean")),
            },
            JsonKind::Number => match parse_double(value().trim_matches(is_space)) {
                Some(v) if v.is_finite() => out.push_str(&format_double(v)),
                _ => return Err(not_json("a number holds no finite xs:double")),
            },
            JsonKind::String => {
                out.push('"');
                write_string(&mut out, &value(), escaped).map_err(invalid_escape)?;
                out.push('"');
            }
        }
    }
    Ok(vec![Item::Atomic(Atomic::string(out))])
}

pub fn register_json_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "parse-json", &["xs:string?"], |call, a| parse_json(call, a));
    define(lib, fn_, "parse-json", &["xs:string?", "map(*)"], |call, a| parse_json(call, a));
    define(lib, fn_, "json-to-xml", &["xs:string?"], |call, a| json_to_xml(call, a));
    define(lib, fn_, "json-to-xml", &["xs:string?", "map(*)"], |call, a| json_to_xml(call, a));
    define(lib, fn_, "xml-to-json", &["node()?"], |call, a| xml_to_json(call, a));
    define(lib, fn_, "xml-to-json", &["node()?", "map(*)"], |call, a| xml_to_json(call, a));
}
