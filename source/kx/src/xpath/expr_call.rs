//! Static function calls (XPath 3.1 section 3.1.5): the arguments evaluated, converted by the function conversion
//! rules, and handed to the function. An arrow chain (section 3.24) is one node as well: "E => f(a) => g()" stands
//! for g(f(E, a)), and it is evaluated call after call, so a long chain is no deeper a tree than a short one.

use std::sync::Arc;

use super::context::{DynamicContext, Focus};
use super::expr::{Expr, ExprPtr, placed};
use super::functions::{CallContext, CallSite, FunctionDef};
use super::sequence_types::{SeqTypeC, coerce_argument};
use crate::core::error::{Place, XPathError};
use crate::xdm::item::Sequence;

/// The type of def's argument at index (a variadic function's last parameter repeats).
fn parameter(def: &FunctionDef, index: usize) -> Result<&SeqTypeC, XPathError> {
    def.params.get(index).or(def.params.last()).ok_or_else(|| XPathError::new("XPTY0004", "a function was given an argument it has no parameter for"))
}

/// def called with first (when given) and then the values of args, each converted to its parameter's type.
fn invoke(def: &FunctionDef, first: Option<Sequence>, args: &[ExprPtr], site: &CallSite, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
    let mut values = Vec::with_capacity(args.len() + usize::from(first.is_some()));
    if let Some(value) = first {
        values.push(coerce_argument(value, parameter(def, 0)?)?);
    }
    for arg in args {
        let ty = parameter(def, values.len())?;
        values.push(coerce_argument(arg.evaluate(dc, focus)?, ty)?);
    }
    let mut call = CallContext { dynamic: dc, focus, site };
    (def.implementation)(&mut call, &mut values)
}

struct FunctionCall {
    def: Arc<FunctionDef>,
    args: Vec<ExprPtr>,
    site: CallSite,
}

impl Expr for FunctionCall {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        invoke(&self.def, None, &self.args, &self.site, dc, focus)
    }
}

/// A call of def with args, each converted to its parameter's type.
pub fn make_function_call(def: Arc<FunctionDef>, args: Vec<ExprPtr>, site: CallSite, at: Place) -> ExprPtr {
    placed(at, FunctionCall { def, args, site })
}

/// One call of an arrow chain: the function, the arguments that follow the value so far, and the call's place.
pub struct ArrowCall {
    pub def: Arc<FunctionDef>,
    pub args: Vec<ExprPtr>,
    pub site: CallSite,
}

struct ArrowChain {
    operand: ExprPtr,
    calls: Vec<ArrowCall>,
}

impl Expr for ArrowChain {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut value = self.operand.evaluate(dc, focus)?;
        for call in &self.calls {
            value = invoke(&call.def, Some(value), &call.args, &call.site, dc, focus).map_err(|e| e.placed(call.site.at))?;
        }
        Ok(value)
    }
}

/// operand => calls[0] => calls[1] ...: each call is given the value so far as its first argument.
pub fn make_arrow_chain(operand: ExprPtr, calls: Vec<ArrowCall>, at: Place) -> ExprPtr {
    placed(at, ArrowChain { operand, calls })
}
