//! instance of, treat as, castable as and cast as (XPath 3.1 sections 3.14.1 - 3.14.4).

use super::context::{DynamicContext, Focus};
use super::expr::{Expr, ExprPtr, NamespacesPtr, atomize_into, placed};
use super::sequence_types::{SeqTypeC, describe_type, matches_sequence};
use crate::core::error::{Place, XPathError};
use crate::xdm::cast::{cast, cast_to_list, castable};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CastTargetKind {
    #[default]
    Atomic,
    /// xs:numeric: a number stays as it is, anything else is cast to its first member type, xs:double.
    Numeric,
    /// xs:error: no value.
    Error,
    /// A built-in list type (xs:NMTOKENS, xs:IDREFS, xs:ENTITIES): a sequence of its item type.
    List,
}

/// The target type of cast as / castable as (XPath 3.1 section 3.14.2).
#[derive(Clone, Copy, Debug)]
pub struct CastTarget {
    pub kind: CastTargetKind,
    /// Atomic: the type; List: the item type.
    pub ty: Type,
    /// Written with '?'.
    pub allow_empty: bool,
}

struct InstanceOf {
    operand: ExprPtr,
    ty: SeqTypeC,
}

impl Expr for InstanceOf {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        Ok(vec![Item::Atomic(Atomic::boolean(self.truth(dc, focus)?))])
    }
    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        Ok(matches_sequence(&self.operand.evaluate(dc, focus)?, &self.ty))
    }
}

struct TreatAs {
    operand: ExprPtr,
    ty: SeqTypeC,
}

impl Expr for TreatAs {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let value = self.operand.evaluate(dc, focus)?;
        if !matches_sequence(&value, &self.ty) {
            return Err(XPathError::new("XPDY0050", format!("the value does not match the type {} of treat as", describe_type(&self.ty))));
        }
        Ok(value)
    }
}

struct Cast {
    operand: ExprPtr,
    target: CastTarget,
    namespaces: NamespacesPtr,
    castable: bool,
}

impl Cast {
    /// The value a cast to the target makes of a: one atomic value, or a list type's sequence.
    fn cast_one(&self, a: &Atomic) -> Result<Sequence, XPathError> {
        let resolver = |prefix: &str| self.namespaces.resolve(prefix);
        let one = match self.target.kind {
            CastTargetKind::Numeric if a.ty().is_numeric() => a.clone(),
            CastTargetKind::Numeric => cast(a, Type::Double, Some(&resolver))?,
            CastTargetKind::Error => return Err(XPathError::new("FORG0001", "no value can be cast to xs:error")),
            CastTargetKind::Atomic => cast(a, self.target.ty, Some(&resolver))?,
            CastTargetKind::List => return Ok(cast_to_list(a, self.target.ty)?.into_iter().map(Item::Atomic).collect()),
        };
        Ok(vec![Item::Atomic(one)])
    }
}

impl Expr for Cast {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        if self.castable {
            return Ok(vec![Item::Atomic(Atomic::boolean(self.truth(dc, focus)?))]);
        }
        let mut atoms = Sequence::new();
        atomize_into(&self.operand.evaluate(dc, focus)?, &mut atoms)?;
        match atoms.as_slice() {
            [] if self.target.allow_empty => Ok(Sequence::new()),
            [] => Err(XPathError::new("XPTY0004", "cast as a type without '?' needs a value, not an empty sequence")),
            [Item::Atomic(a)] => {
                let value = self.cast_one(a)?;
                dc.check_length(value.len())?; // a list type's sequence
                Ok(value)
            }
            _ => Err(XPathError::new("XPTY0004", format!("cast as needs one value, not {}", atoms.len()))),
        }
    }

    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        if !self.castable {
            return crate::xdm::item::effective_boolean_value(&self.evaluate(dc, focus)?);
        }
        let mut atoms = Sequence::new();
        atomize_into(&self.operand.evaluate(dc, focus)?, &mut atoms)?;
        let resolver = |prefix: &str| self.namespaces.resolve(prefix);
        match atoms.as_slice() {
            [] => Ok(self.target.allow_empty),
            [Item::Atomic(a)] => match self.target.kind {
                CastTargetKind::Numeric => Ok(a.ty().is_numeric() || castable(a, Type::Double, Some(&resolver))?),
                CastTargetKind::Error => Ok(false),
                CastTargetKind::Atomic => castable(a, self.target.ty, Some(&resolver)),
                CastTargetKind::List => Ok(cast_to_list(a, self.target.ty).is_ok()),
            },
            _ => Ok(false),
        }
    }
}

pub fn make_instance_of(operand: ExprPtr, ty: SeqTypeC, at: Place) -> ExprPtr {
    placed(at, InstanceOf { operand, ty })
}

pub fn make_treat_as(operand: ExprPtr, ty: SeqTypeC, at: Place) -> ExprPtr {
    placed(at, TreatAs { operand, ty })
}

/// cast as, or castable as.
pub fn make_cast(operand: ExprPtr, target: CastTarget, namespaces: NamespacesPtr, castable: bool, at: Place) -> ExprPtr {
    placed(at, Cast { operand, target, namespaces, castable })
}
