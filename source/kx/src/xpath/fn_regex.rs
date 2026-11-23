//! The functions on regular expressions (F&O 3.1 section 5.6): fn:matches. A search's work is counted against the
//! dynamic context: its time limit and cancel flag, and Limits::max_regex_states.

use super::context::{DynamicContext, FN_NAMESPACE};
use super::functions::{CallContext, FunctionLibrary, boolean_value, define, optional_atomic};
use crate::core::error::XPathError;
use crate::regex::Budget;
use crate::xdm::item::{Atomic, Item, Sequence};

type Args = [Sequence];
type R = Result<Sequence, XPathError>;

impl Budget for DynamicContext {
    fn check(&mut self) -> Result<(), XPathError> {
        self.check_time()
    }

    fn max_states(&self) -> usize {
        self.limits.max_regex_states
    }
}

/// The value of an xs:string? or xs:string argument ("" for the empty sequence).
fn text(arg: &[Item]) -> &str {
    optional_atomic(arg).and_then(Atomic::as_str).unwrap_or("")
}

/// The flags argument when there is one.
fn flags(a: &Args, at: usize) -> &str {
    a.get(at).map_or("", |arg| text(arg))
}

/// fn:matches($input, $pattern[, $flags]): whether some substring of the input matches.
fn matches(call: &mut CallContext<'_>, a: &Args) -> R {
    let regex = call.dynamic.regex(text(&a[1]), flags(a, 2))?;
    Ok(boolean_value(regex.search(text(&a[0]), 0, call.dynamic)?.is_some()))
}

pub fn register_regex_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "matches", &["xs:string?", "xs:string"], |call, a| matches(call, a));
    define(lib, fn_, "matches", &["xs:string?", "xs:string", "xs:string"], |call, a| matches(call, a));
}
