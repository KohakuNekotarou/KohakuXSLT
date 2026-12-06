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
use crate::xdm::item::{Atomic, Item, Sequence, atomize, effective_boolean_value, sequence_bytes};
use crate::xdm::operators::{CompareOp, value_compare};

pub trait Expr: Send + Sync {
    /// The value.
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError>;

    /// The effective boolean value; by default that of the value.
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        effective_boolean_value(&self.evaluate(dc, focus)?)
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
    dc.charge(sequence_bytes(&more))?;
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
pub fn filter_by_predicate(input: Sequence, predicate: &dyn Expr, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    let size = input.len();
    let mut keep = Vec::with_capacity(size);
    for (i, item) in input.iter().enumerate() {
        let value = predicate.evaluate(dc, Focus::of(item, i + 1, size))?;
        keep.push(predicate_truth(&value, i + 1)?);
        dc.tick()?;
    }
    Ok(input.into_iter().zip(keep).filter_map(|(item, k)| k.then_some(item)).collect())
}
