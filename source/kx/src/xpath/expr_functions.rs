//! The expressions that make function items: inline functions (XPath 3.1 section 3.1.7), named function references
//! (3.1.6) and static calls with placeholders, partial applications (3.1.5.1); and the dynamic call of a function
//! a postfix or an arrow expression makes (3.2.2).

use std::sync::Arc;

use super::context::{DynamicContext, Focus};
use super::expr::{Expr, ExprPtr, placed};
use super::function_item::{FunctionKind, FunctionSignature, InlineBody, OwnedFocus, call_function, function_item, partial_application, signature_of_def, single_function};
use super::functions::{CallSite, FunctionDef};
use crate::core::error::{Place, XPathError};
use crate::xdm::item::{Item, QNameValue, Sequence};

/// Where a captured variable's value is when the function is made: a slot of the frame it is made in, or a
/// variable the host gave.
#[derive(Clone, Copy, Debug)]
pub enum CaptureSource {
    Slot(u32),
    External(usize),
}

/// function($p, ...) as T { body }: a function item holding the values of the variables its body uses from
/// outside it, each put in its slot of the body's frame when the function is called.
struct InlineFunction {
    signature: FunctionSignature,
    body: Arc<InlineBody>,
    captures: Vec<(u32, CaptureSource)>,
}

impl Expr for InlineFunction {
    fn evaluate(&self, dc: &mut DynamicContext, _: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut captured = Vec::with_capacity(self.captures.len());
        for &(slot, source) in &self.captures {
            let value = match source {
                CaptureSource::Slot(s) => dc.slot_value(s).clone(),
                CaptureSource::External(i) => dc.variables.get(i).map(|v| v.items().clone()).ok_or_else(|| XPathError::new("XPDY0002", "an external variable has no value"))?,
            };
            captured.push((slot, value));
        }
        let kind = FunctionKind::Inline { body: self.body.clone(), captured };
        Ok(vec![function_item(None, self.signature.clone(), kind)])
    }
}

/// The focus an expression is evaluated with, kept.
fn owned_focus(focus: Focus<'_>) -> Option<OwnedFocus> {
    focus.item.map(|item| OwnedFocus { item: item.clone(), position: focus.position, size: focus.size })
}

/// name#arity: the function, with the focus and static context of the reference (a context-dependent function
/// reads them when it is called).
struct NamedFunctionRef {
    def: Arc<FunctionDef>,
    name: QNameValue,
    signature: FunctionSignature,
    site: CallSite,
}

impl Expr for NamedFunctionRef {
    fn evaluate(&self, _: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let kind = FunctionKind::Builtin { def: self.def.clone(), site: self.site.clone(), focus: owned_focus(focus) };
        Ok(vec![function_item(Some(self.name.clone()), self.signature.clone(), kind)])
    }
}

/// The arguments of a call, evaluated; a placeholder is None.
pub fn evaluate_arguments(args: &[Option<ExprPtr>], first: Option<Sequence>, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Vec<Option<Sequence>>, XPathError> {
    let mut values = Vec::with_capacity(args.len() + usize::from(first.is_some()));
    if let Some(value) = first {
        values.push(Some(value));
    }
    for arg in args {
        values.push(match arg {
            Some(e) => Some(e.evaluate(dc, focus)?),
            None => None,
        });
    }
    Ok(values)
}

/// f(a, ?, ...): a partial application of a function of the library.
struct PartialStaticCall {
    def: Arc<FunctionDef>,
    name: QNameValue,
    args: Vec<Option<ExprPtr>>,
    site: CallSite,
}

/// The function a static call names, as an item: what a partial application of it applies.
pub fn builtin_item(def: &Arc<FunctionDef>, name: &QNameValue, arity: usize, site: &CallSite, focus: Focus<'_>) -> Item {
    let kind = FunctionKind::Builtin { def: def.clone(), site: site.clone(), focus: owned_focus(focus) };
    function_item(Some(name.clone()), signature_of_def(def, arity), kind)
}

impl Expr for PartialStaticCall {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let args = evaluate_arguments(&self.args, None, dc, focus)?;
        let base = builtin_item(&self.def, &self.name, self.args.len(), &self.site, focus);
        Ok(vec![partial_application(base, args)?])
    }
}

/// A dynamic call of function with args (a placeholder among them makes it a partial application).
pub fn dynamic_call(function: Sequence, args: Vec<Option<Sequence>>, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
    let function = single_function(function)?;
    if args.iter().any(Option::is_none) {
        return Ok(vec![partial_application(function, args)?]);
    }
    call_function(&function, args.into_iter().flatten().collect(), dc)
}

pub fn make_inline_function(signature: FunctionSignature, body: Arc<InlineBody>, captures: Vec<(u32, CaptureSource)>, at: Place) -> ExprPtr {
    placed(at, InlineFunction { signature, body, captures })
}

pub fn make_named_function_ref(def: Arc<FunctionDef>, name: QNameValue, arity: usize, site: CallSite, at: Place) -> ExprPtr {
    let signature = signature_of_def(&def, arity);
    placed(at, NamedFunctionRef { def, name, signature, site })
}

pub fn make_partial_static_call(def: Arc<FunctionDef>, name: QNameValue, args: Vec<Option<ExprPtr>>, site: CallSite, at: Place) -> ExprPtr {
    placed(at, PartialStaticCall { def, name, args, site })
}

/// A dynamic error found while compiling, raised only if the expression is evaluated.
struct Raise(XPathError);

impl Expr for Raise {
    fn evaluate(&self, _: &mut DynamicContext, _: Focus<'_>) -> Result<Sequence, XPathError> {
        Err(self.0.clone())
    }
}

pub fn make_raise(error: XPathError, at: Place) -> ExprPtr {
    placed(at, Raise(error))
}
