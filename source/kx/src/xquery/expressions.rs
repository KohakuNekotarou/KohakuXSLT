//! XQuery's other expressions (XQuery 3.1 sections 3.6, 3.13, 3.15, 3.18.2): switch, typeswitch, try/catch, the
//! string constructor, and a binding of some / every checked against its declared type.

use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::xdm::deep_equal::deep_equal;
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use crate::xpath::DynamicContext;
use crate::xpath::context::{ERR_NAMESPACE, Focus};
use crate::xpath::expr::{Expr, ExprPtr, atomize_into, placed};
use crate::xpath::node_test::{NameMatcher, NameMode};
use crate::xpath::sequence_types::{SeqTypeC, matches_sequence};

use super::flwor::check_type;
use super::update::check_compatible;

/// The value of an operand of switch atomized: an atomic value or none (XPTY0004 for more).
fn switch_value(e: &dyn Expr, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
    let value = e.evaluate(dc, focus)?;
    let mut atoms = Sequence::new();
    atomize_into(&value, &mut atoms)?;
    if atoms.len() > 1 {
        return Err(XPathError::new("XPTY0004", format!("a switch operand is a sequence of {} items, not one", atoms.len())));
    }
    Ok(atoms)
}

struct Switch {
    operand: ExprPtr,
    /// The case operands of each case, and what it returns.
    cases: Vec<(Vec<ExprPtr>, ExprPtr)>,
    default: ExprPtr,
    collation: String,
}

impl Expr for Switch {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let value = switch_value(self.operand.as_ref(), dc, focus)?;
        let collation = dc.collation(&self.collation)?;
        for (operands, result) in &self.cases {
            for operand in operands {
                let case = switch_value(operand.as_ref(), dc, focus)?;
                if deep_equal(&value, &case, dc.implicit_timezone, &collation)? {
                    return result.evaluate(dc, focus);
                }
            }
        }
        self.default.evaluate(dc, focus)
    }
}

pub(crate) fn make_switch(operand: ExprPtr, cases: Vec<(Vec<ExprPtr>, ExprPtr)>, default: ExprPtr, collation: String, at: Place) -> ExprPtr {
    placed(at, Switch { operand, cases, default, collation })
}

/// A case of a typeswitch: its sequence types (none for the default), the slot of its variable, what it returns.
pub(crate) struct TypeCase {
    pub types: Vec<SeqTypeC>,
    pub slot: Option<u32>,
    pub result: ExprPtr,
}

struct Typeswitch {
    operand: ExprPtr,
    /// The default last.
    cases: Vec<TypeCase>,
}

impl Expr for Typeswitch {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let value = self.operand.evaluate(dc, focus)?;
        let (default, cases) = self.cases.split_last().expect("a typeswitch has a default");
        let case = cases.iter().find(|c| c.types.iter().any(|t| matches_sequence(&value, t))).unwrap_or(default);
        if let Some(slot) = case.slot {
            *dc.slot(slot) = value;
        }
        case.result.evaluate(dc, focus)
    }
}

pub(crate) fn make_typeswitch(operand: ExprPtr, cases: Vec<TypeCase>, at: Place) -> ExprPtr {
    placed(at, Typeswitch { operand, cases })
}

/// A catch clause: the names of the errors it catches, and its handler.
pub(crate) struct Catch {
    pub tests: Vec<NameMatcher>,
    pub handler: ExprPtr,
}

/// The variables of a catch clause, in the order of their slots.
pub(crate) const ERROR_VARIABLES: [&str; 7] = ["code", "description", "value", "module", "line-number", "column-number", "additional"];

struct TryCatch {
    body: ExprPtr,
    catches: Vec<Catch>,
    /// The first of the slots of the error variables (ERROR_VARIABLES), which the catches share.
    slot: u32,
}

impl Expr for TryCatch {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        // The updates the body adds are kept only if it raises no error and they are compatible with each other
        // (XQuery Update Facility 3.0 section 7.5); otherwise they are dropped and the error caught.
        let mark = dc.updates.len();
        let error = match self.body.evaluate(dc, focus).and_then(|value| check_compatible(&dc.updates[mark..]).map(|()| value)) {
            Ok(value) => return Ok(value),
            Err(e) => e,
        };
        dc.updates.truncate(mark);
        // Limits, what this processor does not have, and what computing a global variable raised are not caught.
        if error.code.starts_with("KX") || error.from_global {
            return Err(error);
        }
        let uri = error.code_namespace.clone().unwrap_or_else(|| ERR_NAMESPACE.to_owned());
        let caught = |m: &NameMatcher| match m.mode {
            NameMode::Any => true,
            NameMode::Exact => m.uri == uri && m.local == error.code,
            NameMode::AnyLocal => m.uri == uri,
            NameMode::AnyUri => m.local == error.code,
        };
        let Some(catch) = self.catches.iter().find(|c| c.tests.iter().any(caught)) else {
            return Err(error);
        };
        let XPathError { code, message, detail, line, column, .. } = error;
        let (value, described, prefix) = match detail {
            Some(d) => (d.value().to_vec(), d.described(), d.prefix().to_owned()),
            None => (Vec::new(), true, String::new()),
        };
        let prefix = if uri == ERR_NAMESPACE { "err".to_owned() } else { prefix };
        let number = |n: u32| -> Sequence { if n == 0 { Vec::new() } else { vec![Item::Atomic(Atomic::integer(Integer::from(i64::from(n))))] } };
        let values = [
            vec![Item::Atomic(Atomic::qname(QNameValue { prefix, uri, local: code }))],
            if described { vec![Item::Atomic(Atomic::string(message))] } else { Vec::new() },
            value,
            Vec::new(),
            number(line),
            number(column),
            Vec::new(),
        ];
        for (i, v) in values.into_iter().enumerate() {
            *dc.slot(self.slot + i as u32) = v;
        }
        catch.handler.evaluate(dc, focus)
    }
}

pub(crate) fn make_try_catch(body: ExprPtr, catches: Vec<Catch>, slot: u32, at: Place) -> ExprPtr {
    placed(at, TryCatch { body, catches, slot })
}

/// A part of a string constructor: its characters, or an interpolation.
pub(crate) enum Part {
    Text(String),
    Interpolation(ExprPtr),
}

/// ``[ ... `{ E }` ... ]``: the characters, each interpolation's atomized value joined by spaces.
struct StringConstructor(Vec<Part>);

impl Expr for StringConstructor {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut text = String::new();
        for part in &self.0 {
            match part {
                Part::Text(t) => text.push_str(t),
                Part::Interpolation(e) => {
                    let value = e.evaluate(dc, focus)?;
                    let mut atoms = Sequence::new();
                    atomize_into(&value, &mut atoms)?;
                    for (i, atom) in atoms.iter().enumerate() {
                        if i > 0 {
                            text.push(' ');
                        }
                        if let Item::Atomic(a) = atom {
                            text.push_str(&a.canonical());
                        }
                    }
                }
            }
        }
        dc.charge(text.len() as u64)?;
        Ok(vec![Item::Atomic(Atomic::string(text))])
    }
}

pub(crate) fn make_string_constructor(parts: Vec<Part>, at: Place) -> ExprPtr {
    placed(at, StringConstructor(parts))
}

/// The sequence of a some / every binding whose variable declares a type: each item checked against it (XPTY0004).
struct EachTyped {
    sequence: ExprPtr,
    ty: SeqTypeC,
}

impl Expr for EachTyped {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let value = self.sequence.evaluate(dc, focus)?;
        for item in &value {
            check_type(std::slice::from_ref(item), Some(&self.ty), "a quantified variable")?;
        }
        Ok(value)
    }
}

pub(crate) fn make_each_typed(sequence: ExprPtr, ty: SeqTypeC, at: Place) -> ExprPtr {
    placed(at, EachTyped { sequence, ty })
}
