//! The higher-order functions of F&O 3.1 section 16 - fn:function-lookup, fn:function-name, fn:function-arity,
//! fn:for-each, fn:filter, fn:fold-left, fn:fold-right, fn:for-each-pair, fn:sort, fn:apply, fn:load-xquery-module
//! (FOQM0006: there is no XQuery processor) - and fn:random-number-generator (section 4.9.1). Each call of a function argument is a step of work
//! (DynamicContext::tick), and what they build is held to Limits::max_sequence_length.

use std::sync::{Arc, LazyLock};

use super::context::{DynamicContext, FN_NAMESPACE, Focus};
use super::expr_functions::builtin_item;
use super::function_item::{call_function, partial_application, signature_of};
use super::functions::{
    CallContext, CallSite, FunctionDef, FunctionLibrary, atomic_of, core_functions, define, function_item_name, is_not_built_yet, optional_atomic,
    signature_type,
};
use crate::collation::Collation;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::xdm::deep_equal::{atomic_equal, is_nan};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence, atomize};
use crate::xdm::map::MapItem;
use crate::xdm::operators::{CompareOp, value_compare};
use crate::xdm::types::Type;

/// The one function of an argument whose type is a function test (the conversion made it exactly one).
pub(crate) fn take_function(arg: &mut Sequence) -> Result<Item, XPathError> {
    let mut items = std::mem::take(arg).into_iter();
    match (items.next(), items.next()) {
        (Some(f), None) => Ok(f),
        _ => Err(XPathError::new("XPTY0004", "a function argument is not one function")),
    }
}

/// n as an xs:integer.
fn integer_of(n: usize) -> Integer {
    i64::try_from(n).map(Integer::from).unwrap_or_else(|_| Integer::parse(&n.to_string()).unwrap_or_default())
}

// --- Function identity (section 16.1) ---

/// fn:function-lookup($name, $arity): the function of the call's static context (its library) with that name and
/// arity, with the focus and static context of the call; the empty sequence when there is none. An arity past what
/// the processor can count is FOAR0002 for a variadic function (as a named reference is); a function of the
/// specifications not built yet is KXNI0001, not taken for one that does not exist.
fn function_lookup(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let name = atomic_of(&args[0])?.as_qname().cloned().ok_or_else(|| XPathError::new("XPTY0004", "the name to look up is not an xs:QName"))?;
    let arity = atomic_of(&args[1])?.as_integer().cloned().ok_or_else(|| XPathError::new("XPTY0004", "the arity to look up is not an xs:integer"))?;
    if arity.sign() < 0 {
        return Ok(Sequence::new());
    }
    let library = call.site.library.as_deref().unwrap_or_else(|| core_functions());
    let item_name = function_item_name(&name.uri, &name.local, &name.prefix);
    let Ok(arity) = arity.to_string().parse::<usize>() else {
        if library.find(&name.uri, &name.local, usize::MAX).is_some() {
            return Err(XPathError::new("FOAR0002", format!("the arity {arity} of {}:{} is more than this processor can count", item_name.prefix, item_name.local)));
        }
        return Ok(Sequence::new());
    };
    match library.find(&name.uri, &name.local, arity) {
        Some(def) => Ok(vec![builtin_item(def, &item_name, arity, call.site, call.focus)]),
        None if is_not_built_yet(&name.uri, &name.local, arity) => {
            Err(XPathError::new("KXNI0001", format!("{}:{}#{arity} is not implemented yet", item_name.prefix, item_name.local)))
        }
        None => Ok(Sequence::new()),
    }
}

/// fn:function-name($func): its name; the empty sequence for an anonymous function, a map or an array.
fn function_name(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    Ok(match args[0].first() {
        Some(Item::Function(f)) => f.name().map(|n| vec![Item::Atomic(Atomic::qname(n.clone()))]).unwrap_or_default(),
        _ => Sequence::new(),
    })
}

/// fn:function-arity($func): its arity; a map's or an array's is 1.
fn function_arity(_: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let arity = signature_of(&take_function(&mut args[0])?).map_or(1, |s| s.arity());
    Ok(vec![Item::Atomic(Atomic::integer(integer_of(arity)))])
}

// --- Basic higher-order functions (section 16.2) ---

/// fn:for-each($seq, $action): $action of each item, in order.
fn for_each(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let action = take_function(&mut args[1])?;
    let mut out = Sequence::new();
    for item in std::mem::take(&mut args[0]) {
        let value = call_function(&action, vec![vec![item]], call.dynamic)?;
        call.dynamic.check_length(out.len() + value.len())?;
        out.extend(value);
        call.dynamic.tick()?;
    }
    Ok(out)
}

/// fn:filter($seq, $f): the items for which $f is true (XPTY0004 for anything other than one xs:boolean).
fn filter(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let f = take_function(&mut args[1])?;
    let mut out = Sequence::new();
    for item in std::mem::take(&mut args[0]) {
        let verdict = call_function(&f, vec![vec![item.clone()]], call.dynamic)?;
        match verdict.as_slice() {
            [Item::Atomic(b)] if b.ty() == Type::Boolean => {
                if b.as_bool() == Some(true) {
                    out.push(item);
                }
            }
            _ => return Err(XPathError::new("XPTY0004", "the function of fn:filter returned something other than one xs:boolean")),
        }
        call.dynamic.tick()?;
    }
    Ok(out)
}

/// fn:fold-left($seq, $zero, $f): $f($f($zero, item 1), item 2) ...
fn fold_left(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let f = take_function(&mut args[2])?;
    let mut value = std::mem::take(&mut args[1]);
    for item in std::mem::take(&mut args[0]) {
        value = call_function(&f, vec![value, vec![item]], call.dynamic)?;
        call.dynamic.tick()?;
    }
    Ok(value)
}

/// fn:fold-right($seq, $zero, $f): $f(item 1, $f(item 2, ... $f(item n, $zero))), worked from the last item back.
fn fold_right(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let f = take_function(&mut args[2])?;
    let mut value = std::mem::take(&mut args[1]);
    for item in std::mem::take(&mut args[0]).into_iter().rev() {
        value = call_function(&f, vec![vec![item], value], call.dynamic)?;
        call.dynamic.tick()?;
    }
    Ok(value)
}

/// fn:for-each-pair($seq1, $seq2, $action): $action of the items at each position both have.
fn for_each_pair(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let action = take_function(&mut args[2])?;
    let second = std::mem::take(&mut args[1]);
    let mut out = Sequence::new();
    for (a, b) in std::mem::take(&mut args[0]).into_iter().zip(second) {
        let value = call_function(&action, vec![vec![a], vec![b]], call.dynamic)?;
        call.dynamic.check_length(out.len() + value.len())?;
        out.extend(value);
        call.dynamic.tick()?;
    }
    Ok(out)
}

// --- Sorting (section 16.2.6; array:sort sorts by the same order) ---

/// xs:string, xs:anyURI and xs:untypedAtomic: the values compared as strings by the collation.
fn is_string(a: &Atomic) -> bool {
    matches!(a.ty().primitive(), Type::String | Type::AnyUri | Type::UntypedAtomic)
}

/// deep-less-than (F&O 3.1 fn:sort) under collation: the keys in lexicographic order - the empty key first, then by
/// the first values that are not deep-equal: NaN before any other value, strings by the collation, others by lt (a
/// date/time value without a timezone in implicit_timezone). XPTY0004 for two values lt does not compare - also when
/// the first is NaN, so the error does not depend on which of the two came first.
fn deep_less_than(a: &[Atomic], b: &[Atomic], implicit_timezone: i16, collation: &Collation) -> Result<bool, XPathError> {
    for (i, x) in a.iter().enumerate() {
        let Some(y) = b.get(i) else {
            return Ok(is_nan(x)); // $A[1] lt () is the empty sequence: false
        };
        if atomic_equal(x, y, true, implicit_timezone, collation) {
            continue;
        }
        let less = if is_string(x) && is_string(y) {
            collation.compare(x.as_str().unwrap_or_default(), y.as_str().unwrap_or_default()) == std::cmp::Ordering::Less
        } else {
            value_compare(CompareOp::Lt, x, y, implicit_timezone, collation)?
        };
        return Ok(is_nan(x) || less);
    }
    Ok(b.len() > a.len())
}

/// The sort key of value: the atomic values key returns for it, or (without key) its atomized value.
pub(crate) fn sort_key(value: &[Item], key: Option<&Item>, dc: &mut DynamicContext) -> Result<Vec<Atomic>, XPathError> {
    let mut atoms = Sequence::new();
    match key {
        Some(k) => atoms = call_function(k, vec![value.to_vec()], dc)?,
        None => {
            for item in value {
                atomize(item, &mut atoms)?;
            }
        }
    }
    atoms
        .into_iter()
        .map(|item| match item {
            Item::Atomic(a) => Ok(a),
            _ => Err(XPathError::new("XPTY0004", "a sort key is not a sequence of atomic values")),
        })
        .collect()
}

/// The positions 0..keys.len() in the order of their keys by deep-less-than, stable (stable_order). Strings under
/// collation.
pub(crate) fn sorted_positions(keys: &[Vec<Atomic>], dc: &mut DynamicContext, collation: &Collation) -> Result<Vec<usize>, XPathError> {
    let tz = dc.implicit_timezone;
    stable_order(keys.len(), dc, |a, b| deep_less_than(&keys[a], &keys[b], tz, collation))
}

/// The positions 0..n in the order less(a, b) gives, stable: a merge sort of our own, whose comparisons may fail
/// (the first error is the result) and need not be a total order (NaN against an empty key is less both ways; such
/// items come out in some order, the sort does not stop). XSLT's sorts use it too.
pub(crate) fn stable_order(n: usize, dc: &mut DynamicContext, mut less: impl FnMut(usize, usize) -> Result<bool, XPathError>) -> Result<Vec<usize>, XPathError> {
    let mut order: Vec<usize> = (0..n).collect();
    let mut merged = vec![0usize; n];
    let mut width = 1;
    while width < n {
        let mut start = 0;
        while start < n {
            let middle = (start + width).min(n);
            let end = (start + 2 * width).min(n);
            let (mut i, mut j, mut k) = (start, middle, start);
            while i < middle && j < end {
                dc.tick()?;
                // The right one goes first only if it is less: equal keys keep their order.
                if less(order[j], order[i])? {
                    merged[k] = order[j];
                    j += 1;
                } else {
                    merged[k] = order[i];
                    i += 1;
                }
                k += 1;
            }
            merged[k..k + (middle - i)].copy_from_slice(&order[i..middle]);
            k += middle - i;
            merged[k..k + (end - j)].copy_from_slice(&order[j..end]);
            start = end;
        }
        std::mem::swap(&mut order, &mut merged);
        width *= 2;
    }
    Ok(order)
}

/// fn:sort($input, $collation?, $key?): the items in the order of their keys (fn:data#1 without $key), stable;
/// strings under the collation named, or the default one.
fn sort(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let collation = call.collation(args.get(1).map(Vec::as_slice))?;
    let key = match args.get_mut(2) {
        Some(k) => Some(take_function(k)?),
        None => None,
    };
    let input = std::mem::take(&mut args[0]);
    let mut keys = Vec::with_capacity(input.len());
    for item in &input {
        keys.push(sort_key(std::slice::from_ref(item), key.as_ref(), call.dynamic)?);
        call.dynamic.tick()?;
    }
    let order = sorted_positions(&keys, call.dynamic, &collation)?;
    let mut items: Vec<Option<Item>> = input.into_iter().map(Some).collect();
    Ok(order.into_iter().filter_map(|i| items[i].take()).collect())
}

/// fn:apply($function, $array): the dynamic call of $function with the members of $array as its arguments;
/// FOAP0001 when their number is not its arity.
fn apply(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let function = take_function(&mut args[0])?;
    let Some(Item::Array(array)) = args[1].first() else {
        return Err(XPathError::new("XPTY0004", "the arguments of fn:apply are not an array"));
    };
    let arity = signature_of(&function).map_or(0, |s| s.arity());
    if arity != array.size() {
        return Err(XPathError::new("FOAP0001", format!("a function of {arity} arguments is applied to an array of {} members", array.size())));
    }
    let members = array.members().iter().map(|m| m.to_vec()).collect();
    call_function(&function, members, call.dynamic)
}

// --- fn:random-number-generator (section 4.9.1) ---

/// SplitMix64: the state after state, and the 64 random bits it gives.
fn split_mix(state: u64) -> (u64, u64) {
    let next = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = next;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (next, z ^ (z >> 31))
}

/// A seed's state: FNV-1a of its type and canonical form, so the same seed gives the same numbers in any
/// evaluation.
fn state_of_seed(seed: &Atomic) -> u64 {
    let text = format!("{:?}:{}", seed.ty(), seed.canonical());
    text.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3))
}

/// The state a generator's "next" and "permute" functions were given (their fixed first argument).
fn state_argument(arg: &[Item]) -> Result<u64, XPathError> {
    atomic_of(arg)?.as_integer().and_then(Integer::as_i64).map(|v| v as u64).ok_or_else(|| XPathError::new("XPTY0004", "a random number generator's state is not an integer"))
}

/// Where the functions behind a generator's entries live; no library has them, and the function items they become
/// are partial applications, without a name.
const GENERATOR_NAMESPACE: &str = "urn:x-kohaku-xslt:random-number-generator";

/// The function behind a generator's "next": state -> the generator of the state after it.
static NEXT: LazyLock<Arc<FunctionDef>> = LazyLock::new(|| {
    Arc::new(FunctionDef {
        uri: GENERATOR_NAMESPACE.into(),
        local: "next".into(),
        params: vec![signature_type("xs:integer")],
        result: signature_type("map(xs:string, item())"),
        variadic: false,
        implementation: Box::new(|call, args| generator(state_argument(&args[0])?, call.site)),
    })
});

/// The function behind a generator's "permute": (state, sequence) -> the sequence shuffled (Fisher-Yates), the
/// state's own stream of numbers choosing the swaps.
static PERMUTE: LazyLock<Arc<FunctionDef>> = LazyLock::new(|| {
    Arc::new(FunctionDef {
        uri: GENERATOR_NAMESPACE.into(),
        local: "permute".into(),
        params: vec![signature_type("xs:integer"), signature_type("item()*")],
        result: signature_type("item()*"),
        variadic: false,
        implementation: Box::new(|call, args| {
            let mut state = state_argument(&args[0])? ^ 0xD1B5_4A32_D192_ED03;
            let mut items = std::mem::take(&mut args[1]);
            for i in (1..items.len()).rev() {
                let (next, bits) = split_mix(state);
                state = next;
                let j = ((u128::from(bits) * (i as u128 + 1)) >> 64) as usize; // 0..=i
                items.swap(i, j);
                call.dynamic.tick()?;
            }
            Ok(items)
        }),
    })
});

/// The generator of state: a map of "number" (an xs:double in [0, 1)), "next" (a function of no arguments
/// returning the next generator) and "permute" (a function returning a random permutation of a sequence).
fn generator(state: u64, site: &CallSite) -> Result<Sequence, XPathError> {
    let (next_state, bits) = split_mix(state);
    let number = (bits >> 11) as f64 / (1u64 << 53) as f64;
    let fixed = vec![Item::Atomic(Atomic::integer(Integer::from(next_state as i64)))];
    let name = |local: &str| QNameValue { prefix: String::new(), uri: GENERATOR_NAMESPACE.into(), local: local.into() };
    let next = partial_application(builtin_item(&NEXT, &name("next"), 1, site, Focus::ABSENT), vec![Some(fixed.clone())])?;
    let permute = partial_application(builtin_item(&PERMUTE, &name("permute"), 2, site, Focus::ABSENT), vec![Some(fixed), None])?;
    let mut map = MapItem::new();
    map.insert(Atomic::string("number"), vec![Item::Atomic(Atomic::double(number))]);
    map.insert(Atomic::string("next"), vec![next]);
    map.insert(Atomic::string("permute"), vec![permute]);
    Ok(vec![Item::Map(Arc::new(map))])
}

/// fn:random-number-generator($seed?): the generator of $seed; without one (or with the empty sequence), of the
/// evaluation's own seed - within one evaluation (an execution scope) the same arguments give the same generator.
fn random_number_generator(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let state = match args.first().and_then(|seed| optional_atomic(seed)) {
        Some(seed) => state_of_seed(seed),
        None => call.dynamic.implicit_seed(),
    };
    generator(state, call.site)
}

pub fn register_hof_functions(library: &mut FunctionLibrary) {
    define(library, FN_NAMESPACE, "function-lookup", &["xs:QName", "xs:integer"], function_lookup);
    define(library, FN_NAMESPACE, "function-name", &["function(*)"], function_name);
    define(library, FN_NAMESPACE, "function-arity", &["function(*)"], function_arity);
    define(library, FN_NAMESPACE, "for-each", &["item()*", "function(item()) as item()*"], for_each);
    define(library, FN_NAMESPACE, "filter", &["item()*", "function(item()) as xs:boolean"], filter);
    define(library, FN_NAMESPACE, "fold-left", &["item()*", "item()*", "function(item()*, item()) as item()*"], fold_left);
    define(library, FN_NAMESPACE, "fold-right", &["item()*", "item()*", "function(item(), item()*) as item()*"], fold_right);
    define(library, FN_NAMESPACE, "for-each-pair", &["item()*", "item()*", "function(item(), item()) as item()*"], for_each_pair);
    define(library, FN_NAMESPACE, "sort", &["item()*"], sort);
    define(library, FN_NAMESPACE, "sort", &["item()*", "xs:string?"], sort);
    define(library, FN_NAMESPACE, "sort", &["item()*", "xs:string?", "function(item()) as xs:anyAtomicType*"], sort);
    define(library, FN_NAMESPACE, "apply", &["function(*)", "array(*)"], apply);
    // Section 16.3.1: no XQuery processor is available to load a module with.
    let no_xquery = |_: &mut CallContext<'_>, _: &mut [Sequence]| -> Result<Sequence, XPathError> {
        Err(XPathError::new("FOQM0006", "fn:load-xquery-module: no XQuery processor is available"))
    };
    define(library, FN_NAMESPACE, "load-xquery-module", &["xs:string"], no_xquery);
    define(library, FN_NAMESPACE, "load-xquery-module", &["xs:string", "map(*)"], no_xquery);
    define(library, FN_NAMESPACE, "random-number-generator", &[], random_number_generator);
    define(library, FN_NAMESPACE, "random-number-generator", &["xs:anyAtomicType?"], random_number_generator);
}
