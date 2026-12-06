//! The functions on maps (F&O 3.1 section 17.1): map:merge, map:size, map:keys, map:contains, map:get, map:find,
//! map:put, map:entry, map:remove, map:for-each. A map is never changed: a function that adds or removes entries
//! makes a new one (a copy, so one entry put costs the size of the map), held to Limits::max_sequence_length.

use std::sync::{Arc, LazyLock};

use super::context::MAP_NAMESPACE;
use super::fn_hof::take_function;
use super::function_item::call_function;
use super::functions::{CallContext, FunctionLibrary, atomic_of, boolean_value, define, integer_value};
use super::sequence_types::{SeqTypeC, coerce_argument};
use crate::core::error::XPathError;
use crate::xdm::array::ArrayItem;
use crate::xdm::item::{Atomic, ITEM_BYTES, Item, Sequence};
use crate::xdm::map::{MapItem, same_key};
use crate::xdm::types::Type;

/// The map of an argument of type map(*) (the conversion made it exactly one).
pub(crate) fn map_of(arg: &[Item]) -> Result<&Arc<MapItem>, XPathError> {
    match arg.first() {
        Some(Item::Map(m)) => Ok(m),
        _ => Err(XPathError::new("XPTY0004", "an argument is not a map")),
    }
}

fn map_value(map: MapItem) -> Sequence {
    vec![Item::Map(Arc::new(map))]
}

/// What map:merge does with an entry whose key is the same key as one already merged (its "duplicates" option).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Duplicates {
    UseFirst,
    UseLast,
    Combine,
    Reject,
}

/// The "duplicates" option of map:merge's $options (the option parameter conventions, F&O 3.1 section 1.5): its
/// value converted to xs:string by the function conversion rules (XPTY0004 when it does not convert); use-first
/// when it is absent; FOJS0005 for a value that is not one of the five. Other options are ignored.
fn duplicates_option(options: &MapItem) -> Result<Duplicates, XPathError> {
    static STRING: LazyLock<SeqTypeC> = LazyLock::new(|| SeqTypeC::atomic(Type::String, false));
    let Some(value) = options.get(&Atomic::string("duplicates")) else {
        return Ok(Duplicates::UseFirst);
    };
    let converted = coerce_argument(value.clone(), &STRING)?;
    let text = atomic_of(&converted)?.as_str().unwrap_or_default().to_owned();
    match text.as_str() {
        // use-any keeps whichever the processor likes: the first.
        "use-first" | "use-any" => Ok(Duplicates::UseFirst),
        "use-last" => Ok(Duplicates::UseLast),
        "combine" => Ok(Duplicates::Combine),
        "reject" => Ok(Duplicates::Reject),
        _ => Err(XPathError::new("FOJS0005", format!("the duplicates option of map:merge is '{text}', not use-first, use-last, use-any, combine or reject"))),
    }
}

/// map:merge($maps, $options?): one map of the entries of all of them, in order. An entry whose key is the same key
/// as one merged before takes its place as the specification's map:put does - its key - with the value the
/// "duplicates" option chooses (the first, the last, both in order) or FOJS0003 (reject).
fn merge(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let duplicates = match args.get(1) {
        Some(options) => duplicates_option(map_of(options)?)?,
        None => Duplicates::UseFirst,
    };
    let maps = std::mem::take(&mut args[0]);
    if let [one] = maps.as_slice() {
        return Ok(vec![one.clone()]);
    }
    let mut merged = MapItem::new();
    for item in &maps {
        let Item::Map(map) = item else {
            return Err(XPathError::new("XPTY0004", "map:merge was given an item that is not a map"));
        };
        // An entry taken whole is shared with the map it came from, not copied.
        for entry in map.shared_entries() {
            let (key, value) = (&entry.0, &entry.1);
            match merged.get(key) {
                None => {
                    merged.insert_shared(entry.clone());
                }
                Some(earlier) => match duplicates {
                    Duplicates::UseFirst => {
                        let earlier = earlier.clone();
                        merged.insert(key.clone(), earlier);
                    }
                    Duplicates::UseLast => {
                        merged.insert_shared(entry.clone());
                    }
                    Duplicates::Combine => {
                        call.dynamic.check_length(earlier.len() + value.len())?;
                        call.dynamic.charge((earlier.len() + value.len()) as u64 * ITEM_BYTES)?;
                        let both = earlier.iter().chain(value).cloned().collect();
                        merged.insert(key.clone(), both);
                    }
                    Duplicates::Reject => {
                        return Err(XPathError::new("FOJS0003", format!("map:merge met the key {} twice", key.canonical())));
                    }
                },
            }
            call.dynamic.check_length(merged.size())?;
            call.dynamic.tick()?;
        }
    }
    // A new map's entries are counted (KXLM0003).
    call.dynamic.charge(merged.size() as u64 * ITEM_BYTES)?;
    Ok(map_value(merged))
}

/// map:size($map).
fn size(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(integer_value(map_of(&args[0])?.size() as i64))
}

/// map:keys($map): in the order they were added.
fn keys(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(map_of(&args[0])?.entries().map(|(k, _)| Item::Atomic(k.clone())).collect())
}

/// map:contains($map, $key).
fn contains(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(boolean_value(map_of(&args[0])?.contains(atomic_of(&args[1])?)))
}

/// map:get($map, $key): the value; the empty sequence when there is no such key.
fn get(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(map_of(&args[0])?.get(atomic_of(&args[1])?).cloned().unwrap_or_default())
}

/// What map:find has still to look at: an item (searched), or a value found (added to the result).
enum Search {
    Item(Item),
    Found(Sequence),
}

/// map:find($input, $key): an array of the values of every entry with that key, in the maps and arrays of $input
/// at any depth - in order: a sequence item by item, an array member by member, a map entry by entry (the value
/// added when the key is the same key, then searched). Worked from a list of our own, so a structure nested any
/// number of levels deep is searched without recursion.
fn find(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let key = atomic_of(&args[1])?.clone();
    let mut pending: Vec<Search> = std::mem::take(&mut args[0]).into_iter().rev().map(Search::Item).collect();
    let mut found = Vec::new();
    while let Some(next) = pending.pop() {
        call.dynamic.tick()?;
        match next {
            Search::Found(value) => {
                found.push(value);
                call.dynamic.check_length(found.len())?;
            }
            Search::Item(Item::Array(array)) => {
                for member in array.members().iter().rev() {
                    pending.extend(member.iter().rev().cloned().map(Search::Item));
                }
            }
            Search::Item(Item::Map(map)) => {
                let entries: Vec<_> = map.entries().collect();
                for (k, value) in entries.into_iter().rev() {
                    pending.extend(value.iter().rev().cloned().map(Search::Item));
                    if same_key(k, &key) {
                        pending.push(Search::Found(value.clone()));
                    }
                }
            }
            Search::Item(_) => {}
        }
    }
    Ok(vec![Item::Array(Arc::new(ArrayItem::new(found)))])
}

/// map:put($map, $key, $value): a new map with the entry, in place of one with the same key (whose key it takes).
fn put(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let key = atomic_of(&args[1])?.clone();
    let value = std::mem::take(&mut args[2]);
    let mut map = MapItem::clone(map_of(&args[0])?);
    map.insert(key, value);
    call.dynamic.check_length(map.size())?;
    // A new map's entries are counted (KXLM0003).
    call.dynamic.charge(map.size() as u64 * ITEM_BYTES)?;
    Ok(map_value(map))
}

/// map:entry($key, $value): a map of that one entry.
fn entry(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let mut map = MapItem::new();
    map.insert(atomic_of(&args[0])?.clone(), std::mem::take(&mut args[1]));
    Ok(map_value(map))
}

/// map:remove($map, $keys): a new map without the entries of those keys (keys it does not have are ignored); the map
/// itself when it has none of them.
fn remove(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let source = map_of(&args[0])?;
    let keys = args[1].iter().filter_map(|k| if let Item::Atomic(a) = k { Some(a) } else { None });
    Ok(match source.without(keys) {
        Some(map) => map_value(map),
        None => vec![Item::Map(source.clone())],
    })
}

/// map:for-each($map, $action): $action of each entry's key and value, in the entries' order.
fn for_each(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let action = take_function(&mut args[1])?;
    let map = map_of(&args[0])?.clone();
    let mut out = Sequence::new();
    for (key, value) in map.entries() {
        let result = call_function(&action, vec![vec![Item::Atomic(key.clone())], value.clone()], call.dynamic)?;
        call.dynamic.check_length(out.len() + result.len())?;
        out.extend(result);
        call.dynamic.tick()?;
    }
    Ok(out)
}

pub fn register_map_functions(library: &mut FunctionLibrary) {
    define(library, MAP_NAMESPACE, "merge", &["map(*)*"], merge);
    define(library, MAP_NAMESPACE, "merge", &["map(*)*", "map(*)"], merge);
    define(library, MAP_NAMESPACE, "size", &["map(*)"], size);
    define(library, MAP_NAMESPACE, "keys", &["map(*)"], keys);
    define(library, MAP_NAMESPACE, "contains", &["map(*)", "xs:anyAtomicType"], contains);
    define(library, MAP_NAMESPACE, "get", &["map(*)", "xs:anyAtomicType"], get);
    define(library, MAP_NAMESPACE, "find", &["item()*", "xs:anyAtomicType"], find);
    define(library, MAP_NAMESPACE, "put", &["map(*)", "xs:anyAtomicType", "item()*"], put);
    define(library, MAP_NAMESPACE, "entry", &["xs:anyAtomicType", "item()*"], entry);
    define(library, MAP_NAMESPACE, "remove", &["map(*)", "xs:anyAtomicType*"], remove);
    define(library, MAP_NAMESPACE, "for-each", &["map(*)", "function(xs:anyAtomicType, item()*) as item()*"], for_each);
}
