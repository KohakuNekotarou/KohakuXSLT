//! Function items (XPath 3.1 sections 3.1.5-3.1.7, XDM 3.1 section 2.8.1): what they are - a built-in function
//! named by reference, an inline function with the values it captured, a partial application, a function coerced
//! to another type - how they are called, how a function is coerced to an expected type (section 3.1.5.3), and
//! whether one matches a typed function test. Maps and arrays are functions too: of one argument, a key or a
//! position.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, LazyLock};

use super::context::{DynamicContext, Focus, Home};
use super::expr::ExprPtr;
use super::functions::{CallContext, CallSite, FunctionDef};
use super::sequence_types::{ItemTypeC, ItemTypeCKind, SeqTypeC, coerce_argument, matches_sequence};
use super::subtype::subtype;
use crate::core::error::XPathError;
use crate::xdm::function::FunctionValue;
use crate::xdm::item::{Item, QNameValue, Sequence, dismantle};
use crate::xdm::types::Type;

/// The parameter types and the result type of a function. A variadic function's repeated parameter is kept once,
/// with the arity, so a reference such as fn:concat#4294967296 costs what fn:concat#3 does.
#[derive(Clone, Debug)]
pub struct FunctionSignature {
    /// The parameters' types; when the arity is more, the last of them repeats up to it.
    params: Vec<SeqTypeC>,
    arity: usize,
    pub result: SeqTypeC,
}

impl FunctionSignature {
    pub fn new(params: Vec<SeqTypeC>, result: SeqTypeC) -> Self {
        Self { arity: params.len(), params, result }
    }

    pub fn arity(&self) -> usize {
        self.arity
    }

    /// The type of the parameter at index; None past the arity.
    pub fn param(&self, index: usize) -> Option<&SeqTypeC> {
        if index >= self.arity {
            return None;
        }
        self.params.get(index).or(self.params.last())
    }
}

/// item()*
pub fn any_sequence() -> SeqTypeC {
    SeqTypeC { empty_sequence: false, item: ItemTypeC::default(), occurrence: Some('*') }
}

/// The focus a built-in function was referred to with, kept with the function item.
#[derive(Clone, Debug)]
pub struct OwnedFocus {
    pub item: Item,
    pub position: usize,
    pub size: usize,
}

/// An inline function's body: its parameters are the first slots of its frame, the values it captured and its own
/// variables the others.
pub struct InlineBody {
    pub expr: ExprPtr,
    pub slot_count: u32,
    pub param_count: u32,
    /// Whether the function is an updating function (XQuery Update Facility 3.0 section 4.2).
    pub updating: bool,
}

pub enum FunctionKind {
    /// A function of the library, with the focus and the place it was named in.
    Builtin { def: Arc<FunctionDef>, site: CallSite, focus: Option<OwnedFocus> },
    /// An inline function: its body and the values it captured, each with the slot it goes in.
    Inline { body: Arc<InlineBody>, captured: Vec<(u32, Sequence)> },
    /// A partial application: the function (one item) and the arguments fixed at each position (None: a
    /// placeholder, the new function's parameter).
    Partial { base: Sequence, fixed: Vec<Option<Sequence>> },
    /// A function (one item) coerced to this item's signature.
    Coerced { base: Sequence },
    /// A function (one item) of another run of the host language - a transformation fn:transform ran, or the one
    /// that called it: it is called with what that run has in the dynamic context for its functions.
    Homed { base: Sequence, home: Home },
}

pub struct FunctionItem {
    pub name: Option<QNameValue>,
    pub signature: FunctionSignature,
    pub kind: FunctionKind,
}

impl FunctionValue for FunctionItem {
    fn arity(&self) -> usize {
        self.signature.arity()
    }

    fn name(&self) -> Option<&QNameValue> {
        self.name.as_ref()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn take_contents(&mut self) -> Vec<Sequence> {
        match &mut self.kind {
            FunctionKind::Builtin { focus, .. } => focus.take().map(|f| vec![vec![f.item]]).unwrap_or_default(),
            FunctionKind::Inline { captured, .. } => std::mem::take(captured).into_iter().map(|(_, v)| v).collect(),
            FunctionKind::Partial { base, fixed } => {
                let mut out: Vec<Sequence> = std::mem::take(fixed).into_iter().flatten().collect();
                out.push(std::mem::take(base));
                out
            }
            FunctionKind::Coerced { base } | FunctionKind::Homed { base, .. } => vec![std::mem::take(base)],
        }
    }
}

impl Drop for FunctionItem {
    fn drop(&mut self) {
        dismantle(self.take_contents());
    }
}

impl fmt::Debug for FunctionItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.name {
            Some(n) => write!(f, "FunctionItem(Q{{{}}}{}#{})", n.uri, n.local, self.arity()),
            None => write!(f, "FunctionItem(anonymous#{})", self.arity()),
        }
    }
}

/// A function item of that name, signature and kind.
pub fn function_item(name: Option<QNameValue>, signature: FunctionSignature, kind: FunctionKind) -> Item {
    Item::Function(Arc::new(FunctionItem { name, signature, kind }))
}

/// The signature of def called with arity arguments, an arity def takes (a variadic function's last parameter
/// repeated).
pub fn signature_of_def(def: &FunctionDef, arity: usize) -> FunctionSignature {
    let kept = arity.min(def.params.len());
    FunctionSignature { params: def.params[..kept].to_vec(), arity, result: def.result.clone() }
}

fn map_signature() -> &'static FunctionSignature {
    static SIGNATURE: LazyLock<FunctionSignature> = LazyLock::new(|| FunctionSignature::new(vec![SeqTypeC::atomic(Type::AnyAtomic, false)], any_sequence()));
    &SIGNATURE
}

fn array_signature() -> &'static FunctionSignature {
    static SIGNATURE: LazyLock<FunctionSignature> = LazyLock::new(|| FunctionSignature::new(vec![SeqTypeC::atomic(Type::Integer, false)], any_sequence()));
    &SIGNATURE
}

/// The signature of a function, a map (function(xs:anyAtomicType) as item()*) or an array (function(xs:integer)
/// as item()*); None for any other item.
pub fn signature_of(item: &Item) -> Option<&FunctionSignature> {
    match item {
        Item::Function(f) => f.as_any().downcast_ref::<FunctionItem>().map(|fi| &fi.signature),
        Item::Map(_) => Some(map_signature()),
        Item::Array(_) => Some(array_signature()),
        Item::Node(_) | Item::Atomic(_) => None,
    }
}

/// The function a dynamic call is made on: one function, map or array (XPTY0004 otherwise).
pub fn single_function(value: Sequence) -> Result<Item, XPathError> {
    let mut items = value.into_iter();
    match (items.next(), items.next()) {
        (Some(item), None) if signature_of(&item).is_some() => Ok(item),
        (None, _) => Err(XPathError::new("XPTY0004", "a dynamic call is made on an empty sequence, not a function")),
        (Some(_), Some(_)) => Err(XPathError::new("XPTY0004", "a dynamic call is made on a sequence of more than one item, not a function")),
        (Some(_), None) => Err(XPathError::new("XPTY0004", "a dynamic call is made on an item that is not a function")),
    }
}

fn arity_error(arity: usize, given: usize) -> XPathError {
    XPathError::new("XPTY0004", format!("a function of {arity} arguments is called with {given}"))
}

/// function called with args (XPath 3.1 section 3.1.5.1): the arguments converted to its parameter types, the
/// body or implementation run, an inline function's value converted to its result type. Each call is a level of
/// nesting (KXLM0004 past the limit).
pub fn call_function(function: &Item, args: Vec<Sequence>, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    if !std::mem::take(&mut dc.invoke_updating) && is_updating(function) {
        return Err(XPathError::new("XUDY0038", "an updating function is called without invoke updating"));
    }
    let Some(signature) = signature_of(function) else {
        return Err(XPathError::new("XPTY0004", "an item that is not a function is called"));
    };
    if args.len() != signature.arity() {
        return Err(arity_error(signature.arity(), args.len()));
    }
    dc.enter_call()?;
    dc.enter_item_call();
    let result = call_checked(function, args, dc);
    dc.leave_item_call();
    dc.leave_call();
    result
}

/// Whether function is an updating function item (XQuery Update Facility 3.0 section 4.2): one of an updating
/// declaration or inline function, or made from one.
pub fn is_updating(function: &Item) -> bool {
    let Item::Function(f) = function else {
        return false;
    };
    match f.as_any().downcast_ref::<FunctionItem>().map(|item| &item.kind) {
        Some(FunctionKind::Builtin { def, .. }) => def.updating,
        Some(FunctionKind::Inline { body, .. }) => body.updating,
        Some(FunctionKind::Partial { base, .. } | FunctionKind::Coerced { base } | FunctionKind::Homed { base, .. }) => base.first().is_some_and(is_updating),
        None => false,
    }
}

/// The call of the function another is made from, which call_function has already let through.
fn call_base(base: &Item, args: Vec<Sequence>, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    dc.invoke_updating = true;
    call_function(base, args, dc)
}

fn call_checked(function: &Item, mut args: Vec<Sequence>, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    match function {
        Item::Map(map) => {
            let key = coerce_argument(args.swap_remove(0), &map_signature().params[0])?;
            let value = match key.first() {
                Some(Item::Atomic(k)) => map.get(k).cloned().unwrap_or_default(),
                _ => Sequence::new(),
            };
            Ok(value)
        }
        Item::Array(array) => {
            let position = coerce_argument(args.swap_remove(0), &array_signature().params[0])?;
            match position.first() {
                Some(Item::Atomic(p)) => Ok(array.get(p.as_integer().ok_or_else(|| XPathError::new("XPTY0004", "an array's position is not an integer"))?)?.clone()),
                _ => Err(XPathError::new("XPTY0004", "an array's position is not an integer")),
            }
        }
        Item::Function(f) => {
            let Some(item) = f.as_any().downcast_ref::<FunctionItem>() else {
                return Err(XPathError::new("XPTY0004", "this function cannot be called"));
            };
            for (i, arg) in args.iter_mut().enumerate() {
                let ty = item.signature.param(i).ok_or_else(|| arity_error(item.signature.arity(), i + 1))?;
                *arg = coerce_argument(std::mem::take(arg), ty)?;
            }
            match &item.kind {
                FunctionKind::Builtin { def, site, focus } => {
                    let focus = focus.as_ref().map_or(Focus::ABSENT, |f| Focus::of(&f.item, f.position, f.size));
                    let result = {
                        let mut call = CallContext { dynamic: dc, focus, site, dynamic_call: true };
                        (def.implementation)(&mut call, &mut args)?
                    };
                    // What a function makes is counted (KXLM0003).
                    dc.charge_items(&result)?;
                    Ok(result)
                }
                FunctionKind::Inline { body, captured } => {
                    let mut frame = vec![Sequence::new(); body.slot_count as usize];
                    for (slot, arg) in frame.iter_mut().zip(args) {
                        *slot = arg;
                    }
                    for (slot, value) in captured {
                        frame[*slot as usize] = value.clone();
                    }
                    let saved = dc.swap_slots(frame);
                    let value = body.expr.evaluate(dc, Focus::ABSENT);
                    dc.swap_slots(saved);
                    coerce_argument(value?, &item.signature.result)
                }
                FunctionKind::Partial { base, fixed } => {
                    let mut supplied = args.into_iter();
                    let all = fixed.iter().map(|f| f.clone().unwrap_or_else(|| supplied.next().unwrap_or_default())).collect();
                    call_base(&base[0], all, dc)
                }
                FunctionKind::Coerced { base } => {
                    let value = call_base(&base[0], args, dc)?;
                    coerce_argument(value, &item.signature.result)
                }
                FunctionKind::Homed { base, home } => {
                    let saved = dc.enter_home(home);
                    let value = call_base(&base[0], args, dc);
                    dc.leave_home(saved);
                    value
                }
            }
        }
        Item::Node(_) | Item::Atomic(_) => Err(XPathError::new("XPTY0004", "an item that is not a function is called")),
    }
}

/// Whether item is a function or holds one in its maps and arrays, however deep: looked through with a list of
/// what is still to see, not by recursion.
fn holds_function(item: &Item) -> bool {
    let mut pending = vec![item];
    while let Some(item) = pending.pop() {
        match item {
            Item::Function(_) => return true,
            Item::Map(map) => pending.extend(map.entries().flat_map(|(_, value)| value.iter())),
            Item::Array(array) => pending.extend(array.members().iter().flat_map(|member| member.iter())),
            Item::Node(_) | Item::Atomic(_) => {}
        }
    }
    false
}

/// How deeply the maps and arrays that hold a function may stand inside one another in a value homed makes over
/// (KXLM0004 beyond it): homed recurses once a level.
const MAX_HOMED_NESTING: usize = 200;

/// items with each function among them - those the maps and arrays hold too - made a function of home
/// (FunctionKind::Homed): for values that pass from one run of the host language to another.
pub fn homed(items: Sequence, home: &Home) -> Result<Sequence, XPathError> {
    homed_at(items, home, 0)
}

fn homed_at(items: Sequence, home: &Home, depth: usize) -> Result<Sequence, XPathError> {
    if !items.iter().any(holds_function) {
        return Ok(items);
    }
    if depth > MAX_HOMED_NESTING {
        return Err(XPathError::new("KXLM0004", format!("maps and arrays that hold a function nest deeper than the limit of {MAX_HOMED_NESTING}")));
    }
    items
        .into_iter()
        .map(|item| {
            Ok(match &item {
                Item::Function(function) => match signature_of(&item) {
                    Some(signature) => function_item(function.name().cloned(), signature.clone(), FunctionKind::Homed { base: vec![item.clone()], home: home.clone() }),
                    None => item,
                },
                Item::Map(map) if holds_function(&item) => {
                    let mut made = crate::xdm::map::MapItem::new();
                    for (key, value) in map.entries() {
                        made.insert(key.clone(), homed_at(value.clone(), home, depth + 1)?);
                    }
                    Item::Map(Arc::new(made))
                }
                Item::Array(array) if holds_function(&item) => {
                    let members = array.members().iter().map(|member| homed_at(member.as_ref().clone(), home, depth + 1)).collect::<Result<Vec<_>, _>>()?;
                    Item::Array(Arc::new(crate::xdm::array::ArrayItem::new(members)))
                }
                _ => item,
            })
        })
        .collect()
}

/// A partial application of function (section 3.1.5.1): the arguments given (Some) converted to its parameter
/// types now and kept; a new anonymous function of the placeholders (None). Of a map or an array too: the result is
/// a function that is neither.
pub fn partial_application(function: Item, args: Vec<Option<Sequence>>) -> Result<Item, XPathError> {
    let Some(signature) = signature_of(&function) else {
        return Err(XPathError::new("XPTY0004", "an item that is not a function is partially applied"));
    };
    if args.len() != signature.arity() {
        return Err(arity_error(signature.arity(), args.len()));
    }
    let mut params = Vec::new();
    let mut fixed = Vec::with_capacity(args.len());
    for (i, arg) in args.into_iter().enumerate() {
        let ty = signature.param(i).ok_or_else(|| arity_error(signature.arity(), i + 1))?;
        match arg {
            Some(value) => fixed.push(Some(coerce_argument(value, ty)?)),
            None => {
                params.push(ty.clone());
                fixed.push(None);
            }
        }
    }
    let result = signature.result.clone();
    Ok(function_item(None, FunctionSignature::new(params, result), FunctionKind::Partial { base: vec![function], fixed }))
}

/// A function's signature against a typed function test: the same arity, the result covariant, the parameters
/// contravariant (XPath 3.1 section 2.5.6.2).
fn signature_matches(signature: &FunctionSignature, ty: &ItemTypeC) -> bool {
    let any = any_sequence();
    let expected_result = ty.result.as_deref().unwrap_or(&any);
    signature.arity() == ty.params.len()
        && subtype(&signature.result, expected_result)
        && ty.params.iter().enumerate().all(|(i, expected)| signature.param(i).is_some_and(|actual| subtype(expected, actual)))
}

/// Whether item matches a typed function test (section 2.5.5.7): a function by its signature; a map of one
/// argument whose type the test's is a subtype of xs:anyAtomicType, and whose values (and the empty sequence it
/// gives for a missing key) match the test's result type; an array of one argument (xs:integer) whose members do.
pub fn matches_function_type(item: &Item, ty: &ItemTypeC) -> bool {
    let any = any_sequence();
    let expected_result = ty.result.as_deref().unwrap_or(&any);
    match item {
        Item::Function(f) => f.as_any().downcast_ref::<FunctionItem>().is_some_and(|fi| signature_matches(&fi.signature, ty)),
        Item::Map(map) => {
            ty.params.len() == 1
                && subtype(&ty.params[0], &map_signature().params[0])
                && matches_sequence(&[], expected_result)
                && map.entries().all(|(_, value)| matches_sequence(value, expected_result))
        }
        Item::Array(array) => {
            ty.params.len() == 1 && subtype(&ty.params[0], &array_signature().params[0]) && array.members().iter().all(|m| matches_sequence(m, expected_result))
        }
        Item::Node(_) | Item::Atomic(_) => false,
    }
}

/// Function coercion (section 3.1.5.3) of item to a typed function test: XPTY0004 for a function of another
/// arity; the item itself when it matches the type already; otherwise a function of the expected signature that
/// calls it (its name kept) - its arguments and result are converted when it is called.
pub fn coerce_function(item: Item, ty: &ItemTypeC) -> Result<Item, XPathError> {
    if ty.kind != ItemTypeCKind::Function {
        return Ok(item);
    }
    let Some(signature) = signature_of(&item) else {
        return Ok(item); // not a function: the match that follows refuses it
    };
    if signature.arity() != ty.params.len() {
        return Err(XPathError::new("XPTY0004", format!("a function of {} arguments is supplied where one of {} is required", signature.arity(), ty.params.len())));
    }
    if matches_function_type(&item, ty) {
        return Ok(item);
    }
    let name = match &item {
        Item::Function(f) => f.name().cloned(),
        _ => None,
    };
    let result = ty.result.as_deref().cloned().unwrap_or_else(any_sequence);
    Ok(function_item(name, FunctionSignature::new(ty.params.clone(), result), FunctionKind::Coerced { base: vec![item] }))
}
