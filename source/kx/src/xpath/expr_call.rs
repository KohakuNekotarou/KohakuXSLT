//! Static function calls (XPath 3.1 section 3.1.5): the arguments evaluated, converted by the function conversion
//! rules, and handed to the function. An arrow chain (section 3.24) is one node as well: "E => f(a) => g()" stands
//! for g(f(E, a)), and it is evaluated call after call, so a long chain is no deeper a tree than a short one. A step
//! of the chain may call a function by name or the function an expression gives (a dynamic call), and a
//! placeholder among its arguments makes it a partial application.

use std::sync::Arc;

use super::context::{DynamicContext, FN_NAMESPACE, Focus};
use super::expr::{Expr, ExprPtr, placed};
use super::expr_functions::{builtin_item, dynamic_call, evaluate_arguments};
use super::function_item::partial_application;
use super::functions::{CallContext, CallSite, FunctionDef, boolean_value, integer_value};
use super::sequence_types::coerce_argument;
use crate::core::error::{Place, XPathError};
use crate::xdm::item::{Item, QNameValue, Sequence};

/// def called with values, each converted to its parameter's type.
pub(super) fn invoke(def: &FunctionDef, mut values: Vec<Sequence>, site: &CallSite, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
    for (i, value) in values.iter_mut().enumerate() {
        let ty = def.parameter(i).ok_or_else(|| XPathError::new("XPTY0004", "a function was given an argument it has no parameter for"))?;
        *value = coerce_argument(std::mem::take(value), ty)?;
    }
    let result = {
        let mut call = CallContext { dynamic: dc, focus, site, dynamic_call: false };
        (def.implementation)(&mut call, &mut values)?
    };
    // What a function makes is counted (KXLM0003).
    dc.charge_items(&result)?;
    Ok(result)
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
        invoke(&self.def, values, &self.site, dc, focus)
    }
}

/// The functions that only look at their argument: fn:count, fn:exists, fn:empty and fn:head.
#[derive(Clone, Copy)]
enum Glance {
    Count,
    Exists,
    Empty,
    Head,
}

impl Glance {
    fn of(def: &FunctionDef) -> Option<Self> {
        if def.uri != FN_NAMESPACE || def.params.len() != 1 || def.variadic {
            return None;
        }
        match def.local.as_str() {
            "count" => Some(Self::Count),
            "exists" => Some(Self::Exists),
            "empty" => Some(Self::Empty),
            "head" => Some(Self::Head),
            _ => None,
        }
    }

    /// What the function gives for items.
    fn at(self, items: &[Item]) -> Sequence {
        match self {
            Self::Count => integer_value(items.len() as i64),
            Self::Exists => boolean_value(!items.is_empty()),
            Self::Empty => boolean_value(items.is_empty()),
            Self::Head => items.first().cloned().into_iter().collect(),
        }
    }
}

/// A call of such a function: a variable's value is looked at where it is kept ("count($s)" takes no copy of $s);
/// any other argument is the call's as ever.
struct GlanceCall {
    glance: Glance,
    call: FunctionCall,
}

impl Expr for GlanceCall {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Some(result) = self.call.args[0].kept(dc).map(|items| self.glance.at(items)) else {
            return self.call.evaluate(dc, focus);
        };
        dc.charge_items(&result)?;
        Ok(result)
    }
}

/// A call of def with args, each converted to its parameter's type.
pub fn make_function_call(def: Arc<FunctionDef>, args: Vec<ExprPtr>, site: CallSite, at: Place) -> ExprPtr {
    match Glance::of(&def) {
        Some(glance) if args.len() == 1 => placed(at, GlanceCall { glance, call: FunctionCall { def, args, site } }),
        _ => placed(at, FunctionCall { def, args, site }),
    }
}

/// One step of an arrow chain: the function and the arguments that follow the value so far (a placeholder is
/// None).
pub enum ArrowStep {
    /// A function of the library, by name; compatible: the call is in XPath 1.0 compatibility mode.
    Static { def: Arc<FunctionDef>, name: QNameValue, args: Vec<Option<ExprPtr>>, site: CallSite, compatible: bool },
    /// The function a variable reference or a parenthesized expression gives.
    Dynamic { function: ExprPtr, args: Vec<Option<ExprPtr>>, at: Place },
}

struct ArrowChain {
    operand: ExprPtr,
    steps: Vec<ArrowStep>,
}

impl Expr for ArrowChain {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut value = self.operand.evaluate(dc, focus)?;
        for step in &self.steps {
            value = match step {
                ArrowStep::Static { def, name, args, site, compatible } => {
                    let values = evaluate_arguments(args, Some(value), dc, focus)?;
                    let result = if values.iter().any(Option::is_none) {
                        partial_application(builtin_item(def, name, values.len(), site, focus), values).map(|f| vec![f])
                    } else {
                        let mut values: Vec<Sequence> = values.into_iter().flatten().collect();
                        let converted = if *compatible { super::compat::convert_arguments(def, &mut values) } else { Ok(()) };
                        converted.and_then(|()| invoke(def, values, site, dc, focus))
                    };
                    result.map_err(|e| e.placed(site.at))?
                }
                ArrowStep::Dynamic { function, args, at } => {
                    let f = function.evaluate(dc, focus)?;
                    let values = evaluate_arguments(args, Some(value), dc, focus)?;
                    dynamic_call(f, values, dc).map_err(|e| e.placed(*at))?
                }
            };
        }
        Ok(value)
    }
}

/// operand => steps[0] => steps[1] ...: each step is given the value so far as its first argument.
pub fn make_arrow_chain(operand: ExprPtr, steps: Vec<ArrowStep>, at: Place) -> ExprPtr {
    placed(at, ArrowChain { operand, steps })
}
