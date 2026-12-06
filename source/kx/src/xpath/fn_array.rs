//! The functions on arrays (F&O 3.1 section 17.3): array:size, get, put, append, subarray, remove, insert-before,
//! head, tail, reverse, join, for-each, filter, fold-left, fold-right, for-each-pair, sort, flatten. An array is never
//! changed: a function that adds or removes members makes a new one, held to Limits::max_sequence_length.

use std::collections::HashSet;
use std::sync::Arc;

use super::context::ARRAY_NAMESPACE;
use super::fn_hof::{sort_key, sorted_positions, take_function};
use super::function_item::call_function;
use super::functions::{CallContext, FunctionLibrary, atomic_of, define, integer_value};
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::xdm::array::ArrayItem;
use crate::xdm::item::{ITEM_BYTES, Item, Sequence};
use crate::xdm::types::Type;

/// The array of an argument of type array(*) (the conversion made it exactly one).
fn array_of(arg: &[Item]) -> Result<&Arc<ArrayItem>, XPathError> {
    match arg.first() {
        Some(Item::Array(a)) => Ok(a),
        _ => Err(XPathError::new("XPTY0004", "an argument is not an array")),
    }
}

fn array_value(members: Vec<Sequence>) -> Sequence {
    vec![Item::Array(Arc::new(ArrayItem::new(members)))]
}

/// An array of members it shares with the arrays they came from.
fn shared_value(members: Vec<Arc<Sequence>>) -> Sequence {
    vec![Item::Array(Arc::new(ArrayItem::of_shared(members)))]
}

/// The integer of an xs:integer argument (the conversion made it one).
fn integer_arg(arg: &[Item]) -> Result<&Integer, XPathError> {
    atomic_of(arg)?.as_integer().ok_or_else(|| XPathError::new("XPTY0004", "an argument is not an xs:integer"))
}

/// position as an index from 0: FOAY0001 unless it is from 1 to last.
fn index_of(position: &Integer, last: usize) -> Result<usize, XPathError> {
    position
        .as_i64()
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p >= 1 && p <= last)
        .map(|p| p - 1)
        .ok_or_else(|| XPathError::new("FOAY0001", format!("the position {position} is not from 1 to {last}")))
}

/// array:size($array).
fn size(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(integer_value(array_of(&args[0])?.size() as i64))
}

/// array:get($array, $position): FOAY0001 when there is no such member.
fn get(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(array_of(&args[0])?.get(integer_arg(&args[1])?)?.clone())
}

/// array:put($array, $position, $member): the member at $position replaced (FOAY0001 when there is none).
fn put(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let array = array_of(&args[0])?;
    let i = index_of(integer_arg(&args[1])?, array.size())?;
    let mut members = array.members().to_vec();
    members[i] = Arc::new(std::mem::take(&mut args[2]));
    Ok(shared_value(members))
}

/// array:append($array, $appendage): a member more at the end.
fn append(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let array = array_of(&args[0])?;
    call.dynamic.check_length(array.size() + 1)?;
    // A new array's members are counted (KXLM0003).
    call.dynamic.charge((array.size() + 1) as u64 * ITEM_BYTES)?;
    let mut members = Vec::with_capacity(array.size() + 1);
    members.extend_from_slice(array.members());
    members.push(Arc::new(std::mem::take(&mut args[1])));
    Ok(shared_value(members))
}

/// array:subarray($array, $start, $length?): the members from $start, $length of them (to the end without it).
/// FOAY0001 for a $start from outside 1 to size + 1 or an end past the last member; FOAY0002 for a negative
/// $length.
fn subarray(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let array = array_of(&args[0])?;
    let size = array.size();
    let start = index_of(integer_arg(&args[1])?, size + 1)?;
    let length = match args.get(2) {
        None => size - start,
        Some(arg) => {
            let length = integer_arg(arg)?;
            if length.sign() < 0 {
                return Err(XPathError::new("FOAY0002", format!("the length {length} is negative")));
            }
            length
                .as_i64()
                .and_then(|l| usize::try_from(l).ok())
                .filter(|&l| start + l <= size)
                .ok_or_else(|| XPathError::new("FOAY0001", format!("{length} members from position {} pass the end of an array of {size}", start + 1)))?
        }
    };
    Ok(shared_value(array.members()[start..start + length].to_vec()))
}

/// array:remove($array, $positions): without the members at those positions (each from 1 to size: FOAY0001
/// otherwise); the others keep their order.
fn remove(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let array = array_of(&args[0])?;
    let mut removed = HashSet::new();
    for position in &args[1] {
        let Item::Atomic(p) = position else { continue };
        let p = p.as_integer().ok_or_else(|| XPathError::new("XPTY0004", "a position is not an xs:integer"))?;
        removed.insert(index_of(p, array.size())?);
    }
    if removed.is_empty() {
        return Ok(vec![Item::Array(array.clone())]);
    }
    let members = array.members().iter().enumerate().filter(|(i, _)| !removed.contains(i)).map(|(_, m)| m.clone()).collect();
    Ok(shared_value(members))
}

/// array:insert-before($array, $position, $member): $member at $position (from 1 to size + 1: FOAY0001
/// otherwise), the members from there after it.
fn insert_before(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let array = array_of(&args[0])?;
    let i = index_of(integer_arg(&args[1])?, array.size() + 1)?;
    call.dynamic.check_length(array.size() + 1)?;
    call.dynamic.charge((array.size() + 1) as u64 * ITEM_BYTES)?;
    let mut members = array.members().to_vec();
    members.insert(i, Arc::new(std::mem::take(&mut args[2])));
    Ok(shared_value(members))
}

/// array:head($array): the first member (FOAY0001 for an empty array).
fn head(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let array = array_of(&args[0])?;
    array.members().first().map(|m| m.to_vec()).ok_or_else(|| XPathError::new("FOAY0001", "array:head of an empty array"))
}

/// array:tail($array): all the members but the first (FOAY0001 for an empty array).
fn tail(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let array = array_of(&args[0])?;
    match array.members().split_first() {
        Some((_, rest)) => Ok(shared_value(rest.to_vec())),
        None => Err(XPathError::new("FOAY0001", "array:tail of an empty array")),
    }
}

/// array:reverse($array).
fn reverse(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(shared_value(array_of(&args[0])?.members().iter().rev().cloned().collect()))
}

/// array:join($arrays): the members of each, in order.
fn join(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let mut members = Vec::new();
    for item in &args[0] {
        let Item::Array(array) = item else {
            return Err(XPathError::new("XPTY0004", "array:join was given an item that is not an array"));
        };
        call.dynamic.check_length(members.len() + array.size())?;
        call.dynamic.charge(array.size() as u64 * ITEM_BYTES)?;
        members.extend_from_slice(array.members());
    }
    Ok(shared_value(members))
}

/// array:for-each($array, $action): an array of $action of each member.
fn for_each(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let action = take_function(&mut args[1])?;
    let array = array_of(&args[0])?.clone();
    let mut members = Vec::with_capacity(array.size());
    for member in array.members() {
        members.push(call_function(&action, vec![member.to_vec()], call.dynamic)?);
        call.dynamic.tick()?;
    }
    Ok(array_value(members))
}

/// array:filter($array, $function): the members for which $function is true (XPTY0004 for anything other than one
/// xs:boolean).
fn filter(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let f = take_function(&mut args[1])?;
    let array = array_of(&args[0])?.clone();
    let mut members = Vec::new();
    for member in array.members() {
        let verdict = call_function(&f, vec![member.to_vec()], call.dynamic)?;
        match verdict.as_slice() {
            [Item::Atomic(b)] if b.ty() == Type::Boolean => {
                if b.as_bool() == Some(true) {
                    members.push(member.clone());
                }
            }
            _ => return Err(XPathError::new("XPTY0004", "the function of array:filter returned something other than one xs:boolean")),
        }
        call.dynamic.tick()?;
    }
    Ok(shared_value(members))
}

/// array:fold-left($array, $zero, $function): $function($function($zero, member 1), member 2) ...
fn fold_left(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let f = take_function(&mut args[2])?;
    let array = array_of(&args[0])?.clone();
    let mut value = std::mem::take(&mut args[1]);
    for member in array.members() {
        value = call_function(&f, vec![value, member.to_vec()], call.dynamic)?;
        call.dynamic.tick()?;
    }
    Ok(value)
}

/// array:fold-right($array, $zero, $function): $function(member 1, ... $function(member n, $zero)), worked from the
/// last member back.
fn fold_right(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let f = take_function(&mut args[2])?;
    let array = array_of(&args[0])?.clone();
    let mut value = std::mem::take(&mut args[1]);
    for member in array.members().iter().rev() {
        value = call_function(&f, vec![member.to_vec(), value], call.dynamic)?;
        call.dynamic.tick()?;
    }
    Ok(value)
}

/// array:for-each-pair($array1, $array2, $function): an array of $function of the members at each position both
/// have.
fn for_each_pair(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let f = take_function(&mut args[2])?;
    let (first, second) = (array_of(&args[0])?.clone(), array_of(&args[1])?.clone());
    let mut members = Vec::with_capacity(first.size().min(second.size()));
    for (a, b) in first.members().iter().zip(second.members()) {
        members.push(call_function(&f, vec![a.to_vec(), b.to_vec()], call.dynamic)?);
        call.dynamic.tick()?;
    }
    Ok(array_value(members))
}

/// array:sort($array, $collation?, $key?): the members in the order of their keys (the atomized member without
/// $key) - fn:sort's order, stable; strings under the collation named, or the default one.
fn sort(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let collation = call.collation(args.get(1).map(Vec::as_slice))?;
    let key = match args.get_mut(2) {
        Some(k) => Some(take_function(k)?),
        None => None,
    };
    let array = array_of(&args[0])?.clone();
    let mut keys = Vec::with_capacity(array.size());
    for member in array.members() {
        keys.push(sort_key(member, key.as_ref(), call.dynamic)?);
        call.dynamic.tick()?;
    }
    let order = sorted_positions(&keys, call.dynamic, &collation)?;
    Ok(shared_value(order.into_iter().map(|i| array.members()[i].clone()).collect()))
}

/// array:flatten($input): each array replaced by its members, at any depth, the order kept. Worked from a list of
/// our own, so arrays nested any number of levels deep are flattened without recursion.
fn flatten(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let mut pending: Vec<Item> = std::mem::take(&mut args[0]);
    pending.reverse();
    let mut out = Sequence::new();
    while let Some(item) = pending.pop() {
        call.dynamic.tick()?;
        match item {
            Item::Array(array) => {
                for member in array.members().iter().rev() {
                    pending.extend(member.iter().rev().cloned());
                }
            }
            other => {
                out.push(other);
                call.dynamic.check_length(out.len())?;
            }
        }
    }
    Ok(out)
}

pub fn register_array_functions(library: &mut FunctionLibrary) {
    define(library, ARRAY_NAMESPACE, "size", &["array(*)"], size);
    define(library, ARRAY_NAMESPACE, "get", &["array(*)", "xs:integer"], get);
    define(library, ARRAY_NAMESPACE, "put", &["array(*)", "xs:integer", "item()*"], put);
    define(library, ARRAY_NAMESPACE, "append", &["array(*)", "item()*"], append);
    define(library, ARRAY_NAMESPACE, "subarray", &["array(*)", "xs:integer"], subarray);
    define(library, ARRAY_NAMESPACE, "subarray", &["array(*)", "xs:integer", "xs:integer"], subarray);
    define(library, ARRAY_NAMESPACE, "remove", &["array(*)", "xs:integer*"], remove);
    define(library, ARRAY_NAMESPACE, "insert-before", &["array(*)", "xs:integer", "item()*"], insert_before);
    define(library, ARRAY_NAMESPACE, "head", &["array(*)"], head);
    define(library, ARRAY_NAMESPACE, "tail", &["array(*)"], tail);
    define(library, ARRAY_NAMESPACE, "reverse", &["array(*)"], reverse);
    define(library, ARRAY_NAMESPACE, "join", &["array(*)*"], join);
    define(library, ARRAY_NAMESPACE, "for-each", &["array(*)", "function(item()*) as item()*"], for_each);
    define(library, ARRAY_NAMESPACE, "filter", &["array(*)", "function(item()*) as xs:boolean"], filter);
    define(library, ARRAY_NAMESPACE, "fold-left", &["array(*)", "item()*", "function(item()*, item()*) as item()*"], fold_left);
    define(library, ARRAY_NAMESPACE, "fold-right", &["array(*)", "item()*", "function(item()*, item()*) as item()*"], fold_right);
    define(library, ARRAY_NAMESPACE, "for-each-pair", &["array(*)", "array(*)", "function(item()*, item()*) as item()*"], for_each_pair);
    define(library, ARRAY_NAMESPACE, "sort", &["array(*)"], sort);
    define(library, ARRAY_NAMESPACE, "sort", &["array(*)", "xs:string?"], sort);
    define(library, ARRAY_NAMESPACE, "sort", &["array(*)", "xs:string?", "function(item()*) as xs:anyAtomicType*"], sort);
    define(library, ARRAY_NAMESPACE, "flatten", &["item()*"], flatten);
}
