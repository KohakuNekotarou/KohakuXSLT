//! Function items as XDM values (XDM 3.1 section 2.8.1). The data model only needs to know a function's arity and
//! name and what it holds; what a function is and how it is called belong to the XPath evaluator, which implements
//! this trait.

use std::any::Any;
use std::fmt;

use super::item::{QNameValue, Sequence};

pub trait FunctionValue: Send + Sync + fmt::Debug {
    fn arity(&self) -> usize;

    /// The function's name; None for an anonymous function.
    fn name(&self) -> Option<&QNameValue>;

    /// The value itself, for the evaluator to see its own type.
    fn as_any(&self) -> &dyn Any;

    /// The sequences the function holds (the values it captured, the arguments it fixed, the functions it wraps),
    /// taken out of it: a deep structure of values is then freed without recursion. An implementation that holds
    /// sequences also gives them to `item::dismantle` in its `Drop`.
    fn take_contents(&mut self) -> Vec<Sequence>;
}
