//! XPath 1.0 compatibility mode (XPath 3.1 section 2.1.1): what an expression compiled with
//! StaticContext::compatibility does differently. The specification names the mode in four places, and a range
//! expression converts its operands by the rules of the first:
//!
//! | section | with the mode |
//! |---|---|
//! | 3.1.5.2 function conversion rules | an argument of a static function call that is not of the expected type: its first item when one item (or none) is expected; fn:string of it when xs:string(?) is; fn:number of it when xs:double(?) is - and then the rules of every call |
//! | 3.4.1 range expressions | an operand is converted as an argument where xs:integer? is expected: its first item |
//! | 3.5 arithmetic expressions | an operand is atomized; empty, it is NaN; its first item is taken; a boolean, a string, a decimal, a float or an untyped value is made a double by fn:number |
//! | 3.7.2 general comparisons | beside a single boolean the other operand is its effective boolean value; then both are atomized; for <, <=, > and >= every value is made a double by fn:number; a pair is compared as doubles when one is a number, as strings when one is a string or both are untyped, an untyped value beside any other as that other's type |
//! | 3.8 logical expressions | the operands are evaluated in order, the second not when the first decides (the order of this processor in either mode: nothing here) |
//!
//! The mode is the expression's: an inline function's body has it too, a dynamic function call and a partial
//! application convert as without it (the note of section 3.1.5.2). Each of the first three is an expression of its
//! own here, made when the expression is compiled; the expressions without the mode are the ones they were.
//!
//! The arguments converted are those of the functions of the specifications. A function the host declares in a
//! namespace of its own takes its arguments by the rules without the mode (XSLT 3.0 sections 5.2 and 10.3.2, of
//! xsl:function).

use std::sync::Arc;

use super::context::{ARRAY_NAMESPACE, DynamicContext, FN_NAMESPACE, Focus, MAP_NAMESPACE, MATH_NAMESPACE};
use super::expr::{Expr, ExprPtr, NamespacesPtr, atomize_into, placed};
use super::expr_call::invoke;
use super::expr_core::{comparison_collation, make_range};
use super::functions::{CallSite, FunctionDef};
use super::sequence_types::{ItemTypeCKind, SeqTypeC, matches_sequence};
use crate::collation::Collation;
use crate::core::error::{Place, XPathError};
use crate::xdm::cast::{PrefixResolver, cast};
use crate::xdm::item::{Atomic, Item, Sequence, effective_boolean_value, string_value};
use crate::xdm::operators::{ArithOp, CompareOp, arithmetic, compare_as_strings, negate, unary_plus, value_compare};
use crate::xdm::types::{Type, XS_NAMESPACE};

/// fn:number of a: the value cast to xs:double, NaN when it cannot be.
fn number(a: &Atomic) -> Atomic {
    cast(a, Type::Double, None).unwrap_or_else(|_| Atomic::double(f64::NAN))
}

/// An operand of an arithmetic expression (section 3.5): atomized, NaN when empty, its first item, made a double
/// when it is a boolean, a string, a decimal, a float or an untyped value.
fn operand(value: &[Item]) -> Result<Atomic, XPathError> {
    let mut atoms = Sequence::new();
    atomize_into(value, &mut atoms)?;
    let Some(Item::Atomic(first)) = atoms.into_iter().next() else {
        return Ok(Atomic::double(f64::NAN));
    };
    let ty = first.ty();
    let converted = [Type::Boolean, Type::String, Type::Decimal, Type::Float, Type::UntypedAtomic].iter().any(|t| ty.is_subtype_of(*t));
    Ok(if converted { number(&first) } else { first })
}

/// operands[0] ops[0] operands[1] ops[1] ...
struct Arithmetic {
    operands: Vec<ExprPtr>,
    ops: Vec<ArithOp>,
}

impl Expr for Arithmetic {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut acc = operand(&self.operands[0].evaluate(dc, focus)?)?;
        for (next, op) in self.operands[1..].iter().zip(&self.ops) {
            let next = operand(&next.evaluate(dc, focus)?)?;
            acc = arithmetic(*op, &acc, &next, dc.implicit_timezone)?;
        }
        Ok(vec![Item::Atomic(acc)])
    }
}

pub fn make_compat_arithmetic(operands: Vec<ExprPtr>, ops: Vec<ArithOp>, at: Place) -> ExprPtr {
    placed(at, Arithmetic { operands, ops })
}

struct Unary {
    negate: bool,
    operand: ExprPtr,
}

impl Expr for Unary {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let a = operand(&self.operand.evaluate(dc, focus)?)?;
        Ok(vec![Item::Atomic(if self.negate { negate(&a)? } else { unary_plus(&a)? })])
    }
}

pub fn make_compat_unary(negate: bool, operand: ExprPtr, at: Place) -> ExprPtr {
    placed(at, Unary { negate, operand })
}

/// Whether value is a single atomic value that is an xs:boolean.
fn single_boolean(value: &[Item]) -> bool {
    matches!(value, [Item::Atomic(a)] if a.ty().is_subtype_of(Type::Boolean))
}

/// Whether x op y, by the rules of a pair of atomic values (section 3.7.2).
fn compare_pair(op: CompareOp, x: &Atomic, y: &Atomic, resolver: PrefixResolver<'_>, implicit_timezone: i16, collation: &Collation) -> Result<bool, XPathError> {
    let (xt, yt) = (x.ty(), y.ty());
    let (string, untyped) = (|t: Type| t.is_subtype_of(Type::String), |t: Type| t == Type::UntypedAtomic);
    let (x, y) = if xt.is_numeric() || yt.is_numeric() {
        (number(x), number(y))
    } else if string(xt) || string(yt) || (untyped(xt) && untyped(yt)) {
        (cast(x, Type::String, None)?, cast(y, Type::String, None)?)
    } else if untyped(xt) {
        (cast(x, yt, Some(resolver))?, y.clone())
    } else if untyped(yt) {
        (x.clone(), cast(y, xt, Some(resolver))?)
    } else {
        (x.clone(), y.clone())
    };
    value_compare(op, &x, &y, implicit_timezone, collation)
}

struct GeneralComparison {
    op: CompareOp,
    left: ExprPtr,
    right: ExprPtr,
    namespaces: NamespacesPtr,
    /// The default collation (None: the codepoint collation).
    collation: Option<Arc<str>>,
}

impl Expr for GeneralComparison {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        Ok(vec![Item::Atomic(Atomic::boolean(self.truth(dc, focus)?))])
    }
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        let mut left = self.left.evaluate(dc, focus)?;
        let mut right = self.right.evaluate(dc, focus)?;
        if single_boolean(&left) {
            right = vec![Item::Atomic(Atomic::boolean(effective_boolean_value(&right)?))];
        } else if single_boolean(&right) {
            left = vec![Item::Atomic(Atomic::boolean(effective_boolean_value(&left)?))];
        }
        let (mut a, mut b) = (Sequence::new(), Sequence::new());
        atomize_into(&left, &mut a)?;
        atomize_into(&right, &mut b)?;
        if matches!(self.op, CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge) {
            for item in a.iter_mut().chain(b.iter_mut()) {
                if let Item::Atomic(value) = item {
                    *value = number(value);
                }
            }
        }
        let resolver = |prefix: &str| self.namespaces.resolve(prefix);
        let codepoint = Collation::codepoint();
        // Looked up when the first pair of strings is compared.
        let mut collation: Option<Arc<Collation>> = None;
        for x in &a {
            for y in &b {
                if let (Item::Atomic(x), Item::Atomic(y)) = (x, y) {
                    let used = if self.collation.is_some() && !x.ty().is_numeric() && !y.ty().is_numeric() && (compare_as_strings(x, y) || x.ty().is_subtype_of(Type::String) || y.ty().is_subtype_of(Type::String)) {
                        if collation.is_none() {
                            collation = Some(comparison_collation(&self.collation, dc)?);
                        }
                        collation.as_ref().unwrap_or(&codepoint)
                    } else {
                        &codepoint
                    };
                    if compare_pair(self.op, x, y, &resolver, dc.implicit_timezone, used)? {
                        return Ok(true);
                    }
                }
                dc.tick()?;
            }
        }
        Ok(false)
    }
}

pub fn make_compat_general_compare(op: CompareOp, left: ExprPtr, right: ExprPtr, namespaces: NamespacesPtr, collation: Option<Arc<str>>, at: Place) -> ExprPtr {
    placed(at, GeneralComparison { op, left, right, namespaces, collation })
}

/// An argument of a static function call converted as the mode has it (section 3.1.5.2), before the function
/// conversion rules of every call: left as it is when it is of the expected type; else its first item when one item
/// (or none) is expected, fn:string of that for xs:string, fn:number of it for xs:double - and for xs:numeric, the
/// type of the functions whose parameter XPath 1.0 had as a number (fn:round, fn:floor, fn:ceiling). Where a number
/// is expected an empty sequence is NaN too, though the type has it: the number XPath 1.0 made of a node-set that
/// selects nothing (xslt30-test version-021, xpath-compat-0302).
pub fn convert_argument(mut value: Sequence, expected: &SeqTypeC) -> Result<Sequence, XPathError> {
    let atomic = |ty: Type| expected.item.kind == ItemTypeCKind::Atomic && expected.item.atomic == ty;
    let number_expected = atomic(Type::Double) || expected.item.kind == ItemTypeCKind::Numeric;
    if expected.empty_sequence || !matches!(expected.occurrence, None | Some('?')) {
        return Ok(value);
    }
    if matches_sequence(&value, expected) && !(number_expected && value.is_empty()) {
        return Ok(value);
    }
    value.truncate(1);
    if atomic(Type::String) {
        let text = match value.first() {
            Some(item) => string_value(item)?,
            None => String::new(),
        };
        return Ok(vec![Item::Atomic(Atomic::string(text))]);
    }
    if number_expected {
        let mut atoms = Sequence::new();
        atomize_into(&value, &mut atoms)?;
        let number = match atoms.first() {
            Some(Item::Atomic(a)) => number(a),
            _ => Atomic::double(f64::NAN),
        };
        return Ok(vec![Item::Atomic(number)]);
    }
    Ok(value)
}

/// The first item of the operand's value: what the mode makes of a value where one item (or none) is expected.
struct FirstItem(ExprPtr);

impl Expr for FirstItem {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut value = self.0.evaluate(dc, focus)?;
        value.truncate(1);
        Ok(value)
    }
}

/// from to to (section 3.4.1), each operand converted as an argument of the type xs:integer? is in the mode: its
/// first item, then as without the mode.
pub fn make_compat_range(from: ExprPtr, to: ExprPtr, at: Place) -> ExprPtr {
    make_range(placed(at, FirstItem(from)), placed(at, FirstItem(to)), at)
}

/// Whether the mode converts the arguments of a call of def: a function of the specifications, not one the host
/// declares in a namespace of its own.
pub fn converts(def: &FunctionDef) -> bool {
    [FN_NAMESPACE, MATH_NAMESPACE, MAP_NAMESPACE, ARRAY_NAMESPACE, XS_NAMESPACE].contains(&def.uri.as_str())
}

/// values, each converted for the parameter of def it is the argument of.
pub fn convert_arguments(def: &FunctionDef, values: &mut [Sequence]) -> Result<(), XPathError> {
    for (i, value) in values.iter_mut().enumerate() {
        if let Some(expected) = def.parameter(i) {
            *value = convert_argument(std::mem::take(value), expected)?;
        }
    }
    Ok(())
}

struct FunctionCall {
    def: Arc<FunctionDef>,
    args: Vec<ExprPtr>,
    site: CallSite,
}

impl Expr for FunctionCall {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut values = Vec::with_capacity(self.args.len());
        for arg in &self.args {
            values.push(arg.evaluate(dc, focus)?);
        }
        convert_arguments(&self.def, &mut values)?;
        invoke(&self.def, values, &self.site, dc, focus)
    }
}

/// A call of def with args, each converted as the mode has it and then to its parameter's type.
pub fn make_compat_function_call(def: Arc<FunctionDef>, args: Vec<ExprPtr>, site: CallSite, at: Place) -> ExprPtr {
    placed(at, FunctionCall { def, args, site })
}
