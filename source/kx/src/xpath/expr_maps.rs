//! Maps and arrays in expressions (XPath 3.1 section 3.11): the map constructor, the square and curly array
//! constructors, and the lookup operator "?", unary and postfix. A postfix expression - a primary followed by
//! predicates, lookups and argument lists - is one node that applies them in turn.

use std::sync::{Arc, LazyLock};

use super::context::{DynamicContext, Focus};
use super::expr::{Expr, ExprPtr, Predicate, atomize_into, atomize_optional, filter, filter_kept, placed};
use super::expr_functions::{dynamic_call, evaluate_arguments};
use super::sequence_types::{SeqTypeC, coerce_argument};
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::xdm::array::ArrayItem;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::map::MapItem;
use crate::xdm::types::Type;

// --- Constructors ---

/// map { k1: v1, k2: v2, ... }
struct MapConstructor(Vec<(ExprPtr, ExprPtr)>);

impl Expr for MapConstructor {
    /// Each key is atomized to one atomic value (XPTY0004 otherwise); two keys the same key are XQDY0137.
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut map = MapItem::new();
        for (key, value) in &self.0 {
            let k = atomize_optional(key.evaluate(dc, focus)?, "a map key")?.ok_or_else(|| XPathError::new("XPTY0004", "a map key is an empty sequence, not one value"))?;
            let shown = k.canonical();
            let v = value.evaluate(dc, focus)?;
            if map.insert(k, v) {
                return Err(XPathError::new("XQDY0137", format!("the map constructor has two entries with the key {shown}")));
            }
            dc.check_length(map.size())?;
            dc.tick()?;
        }
        Ok(vec![Item::Map(Arc::new(map))])
    }
}

/// [ m1, m2, ... ]: a member for each expression.
struct SquareArray(Vec<ExprPtr>);

impl Expr for SquareArray {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        dc.check_length(self.0.len())?;
        let mut members = Vec::with_capacity(self.0.len());
        for member in &self.0 {
            members.push(member.evaluate(dc, focus)?);
        }
        Ok(vec![Item::Array(Arc::new(ArrayItem::new(members)))])
    }
}

/// array { E }: a member for each item of E.
struct CurlyArray(Option<ExprPtr>);

impl Expr for CurlyArray {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let items = match &self.0 {
            Some(content) => content.evaluate(dc, focus)?,
            None => Sequence::new(),
        };
        Ok(vec![Item::Array(Arc::new(ArrayItem::new(items.into_iter().map(|item| vec![item]).collect())))])
    }
}

// --- Lookups ---

/// What follows "?" (XPath 3.1 section 3.11.3): an NCName, an integer literal, "*" or a parenthesized expression.
pub enum KeySpec {
    Name(String),
    Integer(Integer),
    Wildcard,
    Expr(ExprPtr),
}

/// The keys of a lookup, worked out once for the items it is applied to.
enum Keys {
    Wildcard,
    /// From an NCName: a string key, which an array refuses.
    Name(Atomic),
    /// From an integer literal or a parenthesized expression.
    Values(Sequence),
}

/// The keys of key evaluated with the lookup's own focus.
fn keys_of(key: &KeySpec, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Keys, XPathError> {
    Ok(match key {
        KeySpec::Name(name) => Keys::Name(Atomic::string(name.clone())),
        KeySpec::Integer(i) => Keys::Values(vec![Item::Atomic(Atomic::integer(i.clone()))]),
        KeySpec::Wildcard => Keys::Wildcard,
        KeySpec::Expr(e) => {
            let mut atoms = Sequence::new();
            atomize_into(&e.evaluate(dc, focus)?, &mut atoms)?;
            Keys::Values(atoms)
        }
    })
}

/// An array's position from a key, converted as an argument of type xs:integer.
fn array_position(key: &Item) -> Result<Integer, XPathError> {
    static INTEGER: LazyLock<SeqTypeC> = LazyLock::new(|| SeqTypeC::atomic(Type::Integer, false));
    let converted = coerce_argument(vec![key.clone()], &INTEGER)?;
    match converted.first() {
        Some(Item::Atomic(a)) => a.as_integer().cloned().ok_or_else(|| XPathError::new("XPTY0004", "an array's position is not an integer")),
        _ => Err(XPathError::new("XPTY0004", "an array's position is not an integer")),
    }
}

/// The values keys select in item (a map or an array), appended to out.
fn look_up(item: &Item, keys: &Keys, out: &mut Sequence, dc: &mut DynamicContext) -> Result<(), XPathError> {
    match item {
        Item::Map(map) => match keys {
            Keys::Wildcard => {
                for (_, value) in map.entries() {
                    dc.check_length(out.len() + value.len())?;
                    out.extend(value.iter().cloned());
                }
            }
            Keys::Name(key) => out.extend(map.get(key).into_iter().flatten().cloned()),
            Keys::Values(keys) => {
                for key in keys {
                    if let Item::Atomic(k) = key {
                        out.extend(map.get(k).into_iter().flatten().cloned());
                    }
                }
            }
        },
        Item::Array(array) => match keys {
            Keys::Wildcard => {
                for member in array.members() {
                    dc.check_length(out.len() + member.len())?;
                    out.extend(member.iter().cloned());
                }
            }
            Keys::Name(_) => return Err(XPathError::new("XPTY0004", "an array is looked up by an integer, not a name")),
            Keys::Values(keys) => {
                for key in keys {
                    let member = array.get(&array_position(key)?)?;
                    out.extend(member.iter().cloned());
                }
            }
        },
        Item::Node(_) | Item::Atomic(_) | Item::Function(_) => {
            return Err(XPathError::new("XPTY0004", "'?' looks up a map or an array, and this item is neither"));
        }
    }
    dc.check_length(out.len())?;
    dc.tick()
}

/// ?key: a lookup in the context item.
struct UnaryLookup(KeySpec);

impl Expr for UnaryLookup {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let item = focus.context_item()?;
        let keys = keys_of(&self.0, dc, focus)?;
        let mut out = Sequence::new();
        look_up(item, &keys, &mut out, dc)?;
        Ok(out)
    }
}

/// What may follow a primary expression in a postfix expression.
pub enum PostfixOp {
    Predicate(Predicate),
    Lookup(KeySpec),
    /// An argument list: a dynamic call of the function so far (a placeholder is None).
    Call(Vec<Option<ExprPtr>>),
}

/// A primary expression followed by predicates, lookups and argument lists, applied in turn.
struct Postfix {
    base: ExprPtr,
    ops: Vec<PostfixOp>,
}

impl Expr for Postfix {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut ops = self.ops.as_slice();
        // A variable's value is filtered where it is kept: "$s[$i]" takes one item, not a copy of them all.
        let kept = match ops.first() {
            Some(PostfixOp::Predicate(predicate)) => filter_kept(self.base.as_ref(), predicate, dc)?,
            _ => None,
        };
        let mut current = match kept {
            Some(filtered) => {
                ops = &ops[1..];
                filtered
            }
            None => self.base.evaluate(dc, focus)?,
        };
        for op in ops {
            current = match op {
                PostfixOp::Predicate(predicate) => filter(current, predicate, dc)?,
                PostfixOp::Lookup(key) => {
                    // E?K: K is evaluated with the lookup's focus, once; then each item of E is looked up in turn.
                    let keys = keys_of(key, dc, focus)?;
                    let mut out = Sequence::new();
                    for item in &current {
                        look_up(item, &keys, &mut out, dc)?;
                    }
                    out
                }
                PostfixOp::Call(args) => {
                    let values = evaluate_arguments(args, None, dc, focus)?;
                    dynamic_call(current, values, dc)?
                }
            };
        }
        Ok(current)
    }
}

pub fn make_map_constructor(entries: Vec<(ExprPtr, ExprPtr)>, at: Place) -> ExprPtr {
    placed(at, MapConstructor(entries))
}

pub fn make_square_array(members: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, SquareArray(members))
}

pub fn make_curly_array(content: Option<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, CurlyArray(content))
}

pub fn make_unary_lookup(key: KeySpec, at: Place) -> ExprPtr {
    placed(at, UnaryLookup(key))
}

/// base followed by ops (predicates and lookups), applied in turn.
pub fn make_postfix(base: ExprPtr, ops: Vec<PostfixOp>, at: Place) -> ExprPtr {
    placed(at, Postfix { base, ops })
}
