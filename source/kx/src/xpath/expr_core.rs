//! The core expressions: literals, variables, the context item, sequences, conditionals, logic, for / let / some /
//! every, ranges, arithmetic, string concatenation, comparisons and the simple map. (Filters are postfix
//! expressions: expr_maps.)

use std::sync::{Arc, LazyLock};

use super::context::{DynamicContext, Focus, VariableValue};
use crate::xslt::Out;
use super::expr::{Expr, ExprPtr, NamespacesPtr, append_to, atomize_into, atomize_optional, placed};
use super::sequence_types::{SeqTypeC, coerce_argument};
use crate::collation::Collation;
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::xdm::item::{Atomic, Item, Sequence, effective_boolean_value};
use crate::xdm::operators::{ArithOp, CompareOp, arithmetic, compare_as_strings, general_compare_pair, negate, unary_plus, value_compare};
use crate::xdm::types::Type;

// --- Primaries ---

struct Literal(Sequence);

impl Expr for Literal {
    fn evaluate(&self, _: &mut DynamicContext, _: Focus<'_>) -> Result<Sequence, XPathError> {
        Ok(self.0.clone())
    }
    fn truth(&self, _: &mut DynamicContext, _: Focus<'_>) -> Result<bool, XPathError> {
        effective_boolean_value(&self.0)
    }
}

struct Empty;

impl Expr for Empty {
    fn evaluate(&self, _: &mut DynamicContext, _: Focus<'_>) -> Result<Sequence, XPathError> {
        Ok(Sequence::new())
    }
    fn truth(&self, _: &mut DynamicContext, _: Focus<'_>) -> Result<bool, XPathError> {
        Ok(false)
    }
}

struct ContextItem;

impl Expr for ContextItem {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        dc.check_held()?;
        Ok(vec![focus.context_item()?.clone()])
    }
}

struct LocalVariable(u32);

impl Expr for LocalVariable {
    fn evaluate(&self, dc: &mut DynamicContext, _: Focus<'_>) -> Result<Sequence, XPathError> {
        dc.check_held()?;
        Ok(dc.slot_value(self.0).clone())
    }

    fn kept<'a>(&self, dc: &'a DynamicContext) -> Option<&'a Sequence> {
        Some(dc.slot_value(self.0))
    }
}

struct ExternalVariable(usize);

impl Expr for ExternalVariable {
    fn evaluate(&self, dc: &mut DynamicContext, _: Focus<'_>) -> Result<Sequence, XPathError> {
        dc.check_held()?;
        dc.variables.get(self.0).map(|v| v.items().clone()).ok_or_else(|| XPathError::new("XPDY0002", "an external variable has no value"))
    }

    fn kept<'a>(&self, dc: &'a DynamicContext) -> Option<&'a Sequence> {
        dc.variables.get(self.0).map(VariableValue::items)
    }
}

struct SequenceExpr(Vec<ExprPtr>);

impl Expr for SequenceExpr {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut out = Sequence::new();
        for item in &self.0 {
            let more = item.evaluate(dc, focus)?;
            append_to(&mut out, more, dc)?;
        }
        Ok(out)
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        self.0.iter().try_for_each(|item| item.write(dc, focus, out))
    }
}

// --- Conditionals and logic ---

struct If {
    condition: ExprPtr,
    then: ExprPtr,
    otherwise: ExprPtr,
}

impl Expr for If {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        if self.condition.truth(dc, focus)? { self.then.evaluate(dc, focus) } else { self.otherwise.evaluate(dc, focus) }
    }
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        if self.condition.truth(dc, focus)? { self.then.truth(dc, focus) } else { self.otherwise.truth(dc, focus) }
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        if self.condition.truth(dc, focus)? { self.then.write(dc, focus, out) } else { self.otherwise.write(dc, focus, out) }
    }
}

/// and / or, left to right, no further than the answer needs (XPath 3.1 section 3.8 allows either order).
struct Logical {
    is_and: bool,
    operands: Vec<ExprPtr>,
}

impl Expr for Logical {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        Ok(vec![Item::Atomic(Atomic::boolean(self.truth(dc, focus)?))])
    }
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        for operand in &self.operands {
            if operand.truth(dc, focus)? != self.is_and {
                return Ok(!self.is_and);
            }
        }
        Ok(self.is_and)
    }
}

// --- Bindings ---

struct For {
    slot: u32,
    sequence: ExprPtr,
    body: ExprPtr,
}

impl Expr for For {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let input = self.sequence.evaluate(dc, focus)?;
        let mut out = Sequence::new();
        for item in input {
            *dc.slot(self.slot) = vec![item];
            let more = self.body.evaluate(dc, focus)?;
            append_to(&mut out, more, dc)?;
            dc.tick()?;
        }
        Ok(out)
    }
}

struct Let {
    slot: u32,
    value: ExprPtr,
    body: ExprPtr,
}

impl Expr for Let {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        *dc.slot(self.slot) = self.value.evaluate(dc, focus)?;
        self.body.evaluate(dc, focus)
    }
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        *dc.slot(self.slot) = self.value.evaluate(dc, focus)?;
        self.body.truth(dc, focus)
    }
}

struct Quantified {
    every: bool,
    slot: u32,
    sequence: ExprPtr,
    test: ExprPtr,
}

impl Expr for Quantified {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        Ok(vec![Item::Atomic(Atomic::boolean(self.truth(dc, focus)?))])
    }
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        let input = self.sequence.evaluate(dc, focus)?;
        for item in input {
            *dc.slot(self.slot) = vec![item];
            if self.test.truth(dc, focus)? != self.every {
                return Ok(!self.every);
            }
            dc.tick()?;
        }
        Ok(self.every)
    }
}

// --- Ranges, arithmetic, concatenation ---

/// An operand of "to", converted as an argument whose type is xs:integer? (XPath 3.1 section 3.4.1).
fn range_operand(value: Sequence) -> Result<Option<Integer>, XPathError> {
    static INTEGER_OPTIONAL: LazyLock<SeqTypeC> = LazyLock::new(|| SeqTypeC::atomic(Type::Integer, true));
    let v = coerce_argument(value, &INTEGER_OPTIONAL)?;
    Ok(match v.first() {
        Some(Item::Atomic(a)) => a.as_integer().cloned(),
        _ => None,
    })
}

struct Range {
    from: ExprPtr,
    to: ExprPtr,
}

impl Range {
    fn expand(from: &Integer, to: &Integer, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
        let count = &(to - from) + &Integer::from(1);
        let length = count.as_i64().and_then(|c| usize::try_from(c).ok()).filter(|&c| c <= dc.limits.max_sequence_length);
        let Some(length) = length else {
            return Err(dc.too_long(&count.to_string()));
        };
        let mut out = Vec::with_capacity(length);
        let mut i = from.clone();
        loop {
            let done = i == *to;
            let next = &i + &Integer::from(1);
            out.push(Item::Atomic(Atomic::integer(std::mem::replace(&mut i, next))));
            if done {
                return Ok(out);
            }
            dc.tick()?;
        }
    }
}

impl Expr for Range {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Some(from) = range_operand(self.from.evaluate(dc, focus)?)? else {
            return Ok(Sequence::new());
        };
        let to = range_operand(self.to.evaluate(dc, focus)?)?;
        match to {
            Some(to) if from <= to => Self::expand(&from, &to, dc),
            _ => Ok(Sequence::new()),
        }
    }
}

/// operands[0] ops[0] operands[1] ops[1] ...
struct Arithmetic {
    operands: Vec<ExprPtr>,
    ops: Vec<ArithOp>,
}

const ARITHMETIC_OPERAND: &str = "an operand of an arithmetic operator";

impl Expr for Arithmetic {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Some(mut acc) = atomize_optional(self.operands[0].evaluate(dc, focus)?, ARITHMETIC_OPERAND)? else {
            return Ok(Sequence::new());
        };
        for (operand, op) in self.operands[1..].iter().zip(&self.ops) {
            let Some(next) = atomize_optional(operand.evaluate(dc, focus)?, ARITHMETIC_OPERAND)? else {
                return Ok(Sequence::new());
            };
            acc = arithmetic(*op, &acc, &next, dc.implicit_timezone)?;
        }
        Ok(vec![Item::Atomic(acc)])
    }
}

struct Unary {
    negate: bool,
    operand: ExprPtr,
}

impl Expr for Unary {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Some(a) = atomize_optional(self.operand.evaluate(dc, focus)?, "the operand of a unary operator")? else {
            return Ok(Sequence::new());
        };
        Ok(vec![Item::Atomic(if self.negate { negate(&a)? } else { unary_plus(&a)? })])
    }
}

/// a || b || ... : fn:concat (XPath 3.1 section 3.6).
struct Concat(Vec<ExprPtr>);

impl Expr for Concat {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut parts = Vec::with_capacity(self.0.len());
        for operand in &self.0 {
            if let Some(a) = atomize_optional(operand.evaluate(dc, focus)?, "an operand of '||'")? {
                parts.push(a.into_canonical());
            }
        }
        // Counted as fn:concat is (KXLM0003): its length before it is made, and what it made after.
        dc.charge(parts.iter().map(|p| p.len() as u64).sum())?;
        let value = vec![Item::Atomic(Atomic::string(parts.concat()))];
        dc.charge_items(&value)?;
        Ok(value)
    }
}

// --- Comparisons ---

struct ValueComparison {
    op: CompareOp,
    left: ExprPtr,
    right: ExprPtr,
    /// The default collation (None: the codepoint collation).
    collation: Option<Arc<str>>,
}

/// The collation a comparison of strings uses: looked up only when strings are compared, so that an unsupported
/// default collation is an error only where it is used (F&O 3.1 section 5.3.5).
pub(super) fn comparison_collation(uri: &Option<Arc<str>>, dc: &mut DynamicContext) -> Result<Arc<Collation>, XPathError> {
    match uri {
        None => Ok(Collation::codepoint()),
        Some(uri) => dc.collation(uri),
    }
}

const VALUE_COMPARISON_OPERAND: &str = "an operand of a value comparison";

impl Expr for ValueComparison {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Some(a) = atomize_optional(self.left.evaluate(dc, focus)?, VALUE_COMPARISON_OPERAND)? else {
            return Ok(Sequence::new());
        };
        let Some(b) = atomize_optional(self.right.evaluate(dc, focus)?, VALUE_COMPARISON_OPERAND)? else {
            return Ok(Sequence::new());
        };
        let collation = if compare_as_strings(&a, &b) { comparison_collation(&self.collation, dc)? } else { Collation::codepoint() };
        Ok(vec![Item::Atomic(Atomic::boolean(value_compare(self.op, &a, &b, dc.implicit_timezone, &collation)?))])
    }
}

/// Existential: true when some pair of the atomized operands compares true (XPath 3.1 section 3.7.2).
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
        let mut a = Sequence::new();
        atomize_into(&self.left.evaluate(dc, focus)?, &mut a)?;
        if a.is_empty() {
            return Ok(false);
        }
        let mut b = Sequence::new();
        atomize_into(&self.right.evaluate(dc, focus)?, &mut b)?;
        let resolver = |prefix: &str| self.namespaces.resolve(prefix);
        let codepoint = Collation::codepoint();
        // Looked up when the first pair of strings is compared.
        let mut collation: Option<Arc<Collation>> = None;
        for x in &a {
            for y in &b {
                if let (Item::Atomic(x), Item::Atomic(y)) = (x, y) {
                    let used = if compare_as_strings(x, y) && self.collation.is_some() {
                        if collation.is_none() {
                            collation = Some(comparison_collation(&self.collation, dc)?);
                        }
                        collation.as_ref().unwrap_or(&codepoint)
                    } else {
                        &codepoint
                    };
                    if general_compare_pair(self.op, x, y, Some(&resolver), dc.implicit_timezone, used)? {
                        return Ok(true);
                    }
                }
                dc.tick()?;
            }
        }
        Ok(false)
    }
}

/// A general comparison "=" with a range for an operand (`$c = (32 to 55295)`): an integer of the other operand is
/// compared with the bounds, so the range is not made for it; an item of another type is compared with the range
/// made, as the comparison is without this.
struct RangeComparison {
    value: ExprPtr,
    from: ExprPtr,
    to: ExprPtr,
    /// Whether the range is the right operand: the operands are evaluated from the left.
    range_last: bool,
    namespaces: NamespacesPtr,
}

impl RangeComparison {
    /// The range's bounds; None for an empty range.
    fn bounds(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Option<(Integer, Integer)>, XPathError> {
        let Some(from) = range_operand(self.from.evaluate(dc, focus)?)? else {
            return Ok(None);
        };
        let to = range_operand(self.to.evaluate(dc, focus)?)?;
        Ok(to.filter(|to| from <= *to).map(|to| (from, to)))
    }
}

impl Expr for RangeComparison {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        Ok(vec![Item::Atomic(Atomic::boolean(self.truth(dc, focus)?))])
    }
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        let mut items = Sequence::new();
        let bounds = if self.range_last {
            atomize_into(&self.value.evaluate(dc, focus)?, &mut items)?;
            if items.is_empty() {
                return Ok(false);
            }
            self.bounds(dc, focus)?
        } else {
            let bounds = self.bounds(dc, focus)?;
            if bounds.is_some() {
                atomize_into(&self.value.evaluate(dc, focus)?, &mut items)?;
            }
            bounds
        };
        let Some((from, to)) = bounds else {
            return Ok(false);
        };
        let resolver = |prefix: &str| self.namespaces.resolve(prefix);
        let codepoint = Collation::codepoint();
        let mut made: Option<Sequence> = None;
        for item in &items {
            dc.tick()?;
            let Item::Atomic(x) = item else {
                continue;
            };
            if let Some(i) = x.as_integer() {
                if from <= *i && *i <= to {
                    return Ok(true);
                }
                continue;
            }
            if made.is_none() {
                made = Some(Range::expand(&from, &to, dc)?);
            }
            for y in made.iter().flatten() {
                if let Item::Atomic(y) = y
                    && general_compare_pair(CompareOp::Eq, x, y, Some(&resolver), dc.implicit_timezone, &codepoint)?
                {
                    return Ok(true);
                }
                dc.tick()?;
            }
        }
        Ok(false)
    }
}

// --- The simple map and filters ---

struct SimpleMap(Vec<ExprPtr>);

impl Expr for SimpleMap {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut current = self.0[0].evaluate(dc, focus)?;
        for step in &self.0[1..] {
            let size = current.len();
            let mut out = Sequence::new();
            for (i, item) in current.iter().enumerate() {
                let more = step.evaluate(dc, Focus::of(item, i + 1, size))?;
                append_to(&mut out, more, dc)?;
                dc.tick()?;
            }
            current = out;
        }
        Ok(current)
    }
}

pub fn make_literal(value: Atomic, at: Place) -> ExprPtr {
    placed(at, Literal(vec![Item::Atomic(value)]))
}

/// A value given before the expression is compiled (an external variable's).
pub(crate) fn make_value(value: Sequence, at: Place) -> ExprPtr {
    placed(at, Literal(value))
}

pub fn make_empty(at: Place) -> ExprPtr {
    placed(at, Empty)
}

pub fn make_context_item(at: Place) -> ExprPtr {
    placed(at, ContextItem)
}

pub fn make_local_variable(slot: u32, at: Place) -> ExprPtr {
    placed(at, LocalVariable(slot))
}

pub fn make_external_variable(index: usize, at: Place) -> ExprPtr {
    placed(at, ExternalVariable(index))
}

pub fn make_sequence(items: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, SequenceExpr(items))
}

pub fn make_if(condition: ExprPtr, then: ExprPtr, otherwise: ExprPtr, at: Place) -> ExprPtr {
    placed(at, If { condition, then, otherwise })
}

pub fn make_logical(is_and: bool, operands: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, Logical { is_and, operands })
}

pub fn make_for(slot: u32, sequence: ExprPtr, body: ExprPtr, at: Place) -> ExprPtr {
    placed(at, For { slot, sequence, body })
}

pub fn make_let(slot: u32, value: ExprPtr, body: ExprPtr, at: Place) -> ExprPtr {
    placed(at, Let { slot, value, body })
}

pub fn make_quantified(every: bool, slot: u32, sequence: ExprPtr, test: ExprPtr, at: Place) -> ExprPtr {
    placed(at, Quantified { every, slot, sequence, test })
}

pub fn make_range(from: ExprPtr, to: ExprPtr, at: Place) -> ExprPtr {
    placed(at, Range { from, to })
}

/// operands[0] ops[0] operands[1] ops[1] ...
pub fn make_arithmetic(operands: Vec<ExprPtr>, ops: Vec<ArithOp>, at: Place) -> ExprPtr {
    placed(at, Arithmetic { operands, ops })
}

pub fn make_unary(negate: bool, operand: ExprPtr, at: Place) -> ExprPtr {
    placed(at, Unary { negate, operand })
}

pub fn make_concat(operands: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, Concat(operands))
}

/// collation: the default collation, None for the codepoint collation.
pub fn make_value_compare(op: CompareOp, left: ExprPtr, right: ExprPtr, collation: Option<Arc<str>>, at: Place) -> ExprPtr {
    placed(at, ValueComparison { op, left, right, collation })
}

/// collation: the default collation, None for the codepoint collation.
pub fn make_general_compare(op: CompareOp, left: ExprPtr, right: ExprPtr, namespaces: NamespacesPtr, collation: Option<Arc<str>>, at: Place) -> ExprPtr {
    placed(at, GeneralComparison { op, left, right, namespaces, collation })
}

/// value = (from to to), the range the right operand when range_last (make_general_compare's answer).
pub fn make_range_compare(value: ExprPtr, from: ExprPtr, to: ExprPtr, range_last: bool, namespaces: NamespacesPtr, at: Place) -> ExprPtr {
    placed(at, RangeComparison { value, from, to, range_last, namespaces })
}

pub fn make_simple_map(steps: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, SimpleMap(steps))
}
