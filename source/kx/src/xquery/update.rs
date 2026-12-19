//! The XQuery Update Facility 3.0 at evaluation: what keeps an updating expression from shortcuts, and invoke
//! updating.

use crate::core::error::{Place, XPathError};
use crate::xdm::item::Sequence;
use crate::xpath::DynamicContext;
use crate::xpath::context::Focus;
use crate::xpath::expr::{Expr, ExprPtr, placed};
use crate::xpath::function_item::{call_function, single_function};
use crate::xslt::Out;

/// An updating expression (section 2.2): evaluated whole, once, however its value is asked for - the other ways of
/// asking (truth, exists, kept ...) keep the trait's own, which evaluate it - so that every update it makes is made.
struct Updating(ExprPtr);

impl Expr for Updating {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        self.0.evaluate(dc, focus)
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        self.0.write(dc, focus, out)
    }
}

pub(crate) fn make_updating(expr: ExprPtr) -> ExprPtr {
    Box::new(Updating(expr))
}

/// invoke updating F(args) (section 5.5): a dynamic call that may call an updating function, or a simple one.
struct InvokeUpdating {
    function: ExprPtr,
    args: Vec<ExprPtr>,
}

impl Expr for InvokeUpdating {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let function = single_function(self.function.evaluate(dc, focus)?)?;
        let args = self.args.iter().map(|a| a.evaluate(dc, focus)).collect::<Result<Vec<_>, _>>()?;
        dc.invoke_updating = true;
        call_function(&function, args, dc)
    }
}

pub(crate) fn make_invoke_updating(function: ExprPtr, args: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, InvokeUpdating { function, args })
}
