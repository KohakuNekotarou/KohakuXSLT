//! Static function calls (XPath 3.1 section 3.1.5): the arguments evaluated, converted by the function conversion
//! rules, and handed to the function.

use std::sync::Arc;

use super::context::{DynamicContext, Focus};
use super::expr::{Expr, ExprPtr, placed};
use super::functions::{CallContext, CallSite, FunctionDef};
use super::sequence_types::coerce_argument;
use crate::core::error::{Place, XPathError};
use crate::xdm::item::Sequence;

struct FunctionCall {
    def: Arc<FunctionDef>,
    args: Vec<ExprPtr>,
    site: CallSite,
}

impl Expr for FunctionCall {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut values = Vec::with_capacity(self.args.len());
        for (i, arg) in self.args.iter().enumerate() {
            let Some(ty) = self.def.params.get(i).or(self.def.params.last()) else {
                return Err(XPathError::new("XPTY0004", "a function was given an argument it has no parameter for"));
            };
            values.push(coerce_argument(arg.evaluate(dc, focus)?, ty)?);
        }
        let mut call = CallContext { dynamic: dc, focus, site: &self.site };
        (self.def.implementation)(&mut call, &mut values)
    }
}

/// A call of def with args, each converted to its parameter's type.
pub fn make_function_call(def: Arc<FunctionDef>, args: Vec<ExprPtr>, site: CallSite, at: Place) -> ExprPtr {
    placed(at, FunctionCall { def, args, site })
}
