//! The compiled form of an XPath expression: a tree of Expr, each of which evaluates itself in a dynamic context with
//! a focus. Internal to the library; compile_xpath builds the tree. Chains of one operator are one node holding all
//! the operands, so the tree is no deeper than the expression's nesting. Every node is wrapped in its place, which an
//! error raised in it without a place gets.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::context::{DynamicContext, Focus};
use crate::collation::Collation;
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::tree::Axis;
use crate::xslt::Out;
use crate::xdm::item::{Atomic, Item, Sequence, atomize, effective_boolean_value};
use crate::xdm::operators::{CompareOp, value_compare};

pub trait Expr: Send + Sync {
    /// The value.
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError>;

    /// The effective boolean value; by default that of the value.
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        effective_boolean_value(&self.evaluate(dc, focus)?)
    }

    /// The value where the evaluation keeps it, for an expression that only names one (a variable): the items
    /// evaluate would give a copy of. None by default.
    fn kept<'a>(&self, _dc: &'a DynamicContext) -> Option<&'a Sequence> {
        None
    }

    /// Whether the value is nodes only, whatever the focus: then its effective boolean value, and its truth as a
    /// predicate, is whether it is empty. False by default.
    fn only_nodes(&self) -> bool {
        false
    }

    /// Whether the value has an item; by default, the value's length. An expression that walks for its items may
    /// stop at the first.
    fn exists(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        Ok(!self.evaluate(dc, focus)?.is_empty())
    }

    /// For an axis step without predicates (but for a whole number written out as the first, nth): its axis. Its
    /// value then depends on the context node alone. None for anything else.
    fn plain_step(&self) -> Option<Axis> {
        None
    }

    /// Whether self / rest[0] / rest[1] / ... has a node, rest being plain steps (plain_step), when self knows a
    /// shorter way than walking its own nodes one by one; None by default.
    fn exists_down(&self, _rest: &[ExprPtr], _dc: &mut DynamicContext, _focus: Focus<'_>) -> Option<Result<bool, XPathError>> {
        None
    }

    /// Writes the value as the content of a node being built (XQuery's constructors): by default each item. A
    /// constructor writes into out itself, so that a node built inside another is not built apart and then copied.
    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        self.evaluate(dc, focus)?.iter().try_for_each(|item| out.item(item))
    }
}

pub type ExprPtr = Box<dyn Expr>;

/// An expression at its place: an error raised in it without a place gets this one.
struct Placed<E> {
    at: Place,
    expr: E,
}

impl<E: Expr> Expr for Placed<E> {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        self.expr.evaluate(dc, focus).map_err(|e| e.placed(self.at))
    }

    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        self.expr.truth(dc, focus).map_err(|e| e.placed(self.at))
    }

    fn kept<'a>(&self, dc: &'a DynamicContext) -> Option<&'a Sequence> {
        self.expr.kept(dc)
    }

    fn only_nodes(&self) -> bool {
        self.expr.only_nodes()
    }

    fn exists(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        self.expr.exists(dc, focus).map_err(|e| e.placed(self.at))
    }

    fn plain_step(&self) -> Option<Axis> {
        self.expr.plain_step()
    }

    fn exists_down(&self, rest: &[ExprPtr], dc: &mut DynamicContext, focus: Focus<'_>) -> Option<Result<bool, XPathError>> {
        self.expr.exists_down(rest, dc, focus).map(|answer| answer.map_err(|e| e.placed(self.at)))
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        self.expr.write(dc, focus, out).map_err(|e| e.placed(self.at))
    }
}

/// expr at its place, boxed.
pub fn placed(at: Place, expr: impl Expr + 'static) -> ExprPtr {
    Box::new(Placed { at, expr })
}

/// The statically known namespaces, kept for what resolves prefixes during evaluation (casts to xs:QName, an untyped
/// value compared with a QName).
#[derive(Debug, Default)]
pub struct StaticNamespaces {
    /// With xml.
    pub bindings: BTreeMap<String, String>,
    pub default_element_namespace: String,
}

impl StaticNamespaces {
    /// The URI bound to prefix ("" gives the default element namespace); None when it is not bound.
    pub fn resolve(&self, prefix: &str) -> Option<String> {
        if prefix.is_empty() {
            return Some(self.default_element_namespace.clone());
        }
        self.bindings.get(prefix).filter(|uri| !uri.is_empty()).cloned()
    }
}

pub type NamespacesPtr = Arc<StaticNamespaces>;

// --- Helpers shared by the expression families. ---

/// value's items atomized, appended to out (FOTY0013 for a map or a function that is not an array).
pub fn atomize_into(value: &[Item], out: &mut Sequence) -> Result<(), XPathError> {
    for item in value {
        atomize(item, out)?;
    }
    Ok(())
}

/// The single atomic value value atomizes to; None for an empty sequence; XPTY0004 (naming what) for more than one.
pub fn atomize_optional(value: Sequence, what: &str) -> Result<Option<Atomic>, XPathError> {
    if value.is_empty() {
        return Ok(None);
    }
    let mut atoms = Vec::with_capacity(value.len());
    atomize_into(&value, &mut atoms)?;
    if atoms.len() > 1 {
        return Err(XPathError::new("XPTY0004", format!("{what} is a sequence of {} items, not one", atoms.len())));
    }
    Ok(match atoms.pop() {
        Some(Item::Atomic(a)) => Some(a),
        _ => None,
    })
}

/// Appends more to out (KXLM0001 when out would grow too long).
pub fn append_to(out: &mut Sequence, more: Sequence, dc: &DynamicContext) -> Result<(), XPathError> {
    if more.is_empty() {
        return Ok(());
    }
    dc.check_length(out.len() + more.len())?;
    dc.charge_items(&more)?;
    if out.is_empty() {
        *out = more;
    } else {
        out.extend(more);
    }
    Ok(())
}

/// The predicate truth value of one evaluation (XPath 3.1 section 3.2.1): a singleton numeric value selects the
/// item at that position, anything else is taken as a boolean.
fn predicate_truth(value: &[Item], position: usize) -> Result<bool, XPathError> {
    if let [Item::Atomic(a)] = value
        && a.ty().is_numeric()
    {
        // Two numbers: the implicit timezone plays no part.
        return value_compare(CompareOp::Eq, a, &Atomic::integer(Integer::from(position as i64)), 0, &Collation::codepoint());
    }
    effective_boolean_value(value)
}

/// The items of input for which predicate holds, the focus moving along input.
fn filter_by_predicate(input: Sequence, predicate: &dyn Expr, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    let size = input.len();
    let mut keep = Vec::with_capacity(size);
    // A value of nodes only is never a number: whether it has one is the answer, and finding one is enough.
    let nodes = predicate.only_nodes();
    for (i, item) in input.iter().enumerate() {
        let focus = Focus::of(item, i + 1, size);
        let holds = if nodes { predicate.exists(dc, focus)? } else { predicate_truth(&predicate.evaluate(dc, focus)?, i + 1)? };
        keep.push(holds);
        dc.tick()?;
    }
    Ok(input.into_iter().zip(keep).filter_map(|(item, k)| k.then_some(item)).collect())
}

/// How a predicate is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredicateKind {
    /// Of every item, the item its focus.
    EachItem,
    /// Once: the compiler saw that its value cannot depend on the focus (focus::reads_focus).
    Once,
    /// "[last()]": the last item, whatever there is.
    Last,
}

pub struct Predicate {
    pub expr: ExprPtr,
    pub kind: PredicateKind,
}

/// What a predicate keeps of the items it is asked of.
enum Asked {
    /// The item at that position (1 or more), where there is one.
    Nth(usize),
    All,
    None,
    /// Whatever every item's turn leaves.
    EachItem,
}

/// The only position a number can be equal to: the whole number nearest to it.
fn nearest_position(a: &Atomic) -> Option<usize> {
    let d = if let Some(i) = a.as_integer() {
        i.to_f64()
    } else if let Some(d) = a.as_decimal() {
        d.to_f64()
    } else if let Some(d) = a.as_double() {
        d
    } else {
        f64::from(a.as_float()?)
    };
    // No sequence is as long as the whole numbers a double tells apart; NaN is in no range.
    (1.0..=9.0e15).contains(&d).then(|| d.round() as usize)
}

/// What predicate keeps of size items (1 or more), where one answer says it. A predicate asked once is evaluated
/// without a focus, since it reads none. An error of that evaluation is left to the items' turns, which raise it as
/// they always did - but a limit's is the evaluation's own.
fn ask(predicate: &Predicate, size: usize, dc: &mut DynamicContext) -> Result<Asked, XPathError> {
    match predicate.kind {
        PredicateKind::EachItem => return Ok(Asked::EachItem),
        PredicateKind::Last => return Ok(Asked::Nth(size)),
        PredicateKind::Once => {}
    }
    let value = match predicate.expr.evaluate(dc, Focus::ABSENT) {
        Ok(value) => value,
        Err(e) if e.code.starts_with("KX") => return Err(e),
        Err(_) => return Ok(Asked::EachItem),
    };
    if let [Item::Atomic(a)] = value.as_slice()
        && a.ty().is_numeric()
    {
        return Ok(match nearest_position(a) {
            Some(k) if predicate_truth(&value, k)? => Asked::Nth(k),
            _ => Asked::None,
        });
    }
    Ok(if effective_boolean_value(&value)? { Asked::All } else { Asked::None })
}

/// The items of input predicate leaves (XPath 3.1 section 3.2.1): what every item's turn would leave. No item asks
/// the predicate nothing.
pub fn filter(mut input: Sequence, predicate: &Predicate, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    if input.is_empty() {
        return Ok(input);
    }
    Ok(match ask(predicate, input.len(), dc)? {
        Asked::EachItem => filter_by_predicate(input, predicate.expr.as_ref(), dc)?,
        Asked::Nth(k) if k <= input.len() => vec![input.swap_remove(k - 1)],
        Asked::Nth(_) | Asked::None => Sequence::new(),
        Asked::All => input,
    })
}

/// filter's answer for the value base keeps (a variable's), with no copy of the items predicate leaves out. None:
/// base keeps no value.
pub fn filter_kept(base: &dyn Expr, predicate: &Predicate, dc: &mut DynamicContext) -> Result<Option<Sequence>, XPathError> {
    let Some(size) = base.kept(dc).map(Vec::len) else {
        return Ok(None);
    };
    if size == 0 {
        return Ok(Some(Sequence::new()));
    }
    let asked = ask(predicate, size, dc)?;
    // Asking leaves the variable as it was.
    let Some(kept) = base.kept(dc) else {
        return Ok(None);
    };
    Ok(Some(match asked {
        Asked::EachItem => {
            let all = kept.clone();
            filter_by_predicate(all, predicate.expr.as_ref(), dc)?
        }
        Asked::Nth(k) => kept.get(k - 1).cloned().into_iter().collect(),
        Asked::None => Sequence::new(),
        Asked::All => kept.clone(),
    }))
}
