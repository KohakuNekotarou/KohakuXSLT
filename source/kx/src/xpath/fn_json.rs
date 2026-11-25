//! The JSON functions of F&O 3.1 section 17.5: fn:parse-json (17.5.1). (fn:json-doc reads a resource as
//! fn:unparsed-text does, and comes with it.)

use std::sync::Arc;

use super::context::FN_NAMESPACE;
use super::function_item::call_function;
use super::functions::{CallContext, FunctionLibrary, define};
use super::options::{boolean_option, function_option, options_map, string_option};
use crate::core::double::parse_double;
use crate::core::error::XPathError;
use crate::json::{Escaping, Event, JsonError, RawString, Reader};
use crate::xdm::array::ArrayItem;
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
    raw.decode(options.escaping, &mut |escape: &str| match &options.fallback {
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
    let options = match a.get(1) {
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

pub fn register_json_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "parse-json", &["xs:string?"], |call, a| parse_json(call, a));
    define(lib, fn_, "parse-json", &["xs:string?", "map(*)"], |call, a| parse_json(call, a));
}
