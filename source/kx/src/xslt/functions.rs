//! XSLT's own functions (XSLT 3.0 section 20) in the XPath function library a stylesheet's expressions are
//! compiled with: the core functions and these. They reach the transformation through the dynamic context's
//! extension (XsltState).

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use super::eval::{Message, Transformer};
use crate::core::error::XPathError;
use crate::xdm::item::{Item, Sequence};
use crate::xpath::context::FN_NAMESPACE;
use crate::xpath::functions::{FunctionDef, FunctionLibrary, core_functions, signature_type};

/// A global variable's state in a transformation.
pub(crate) enum GlobalSlot {
    Unevaluated,
    /// Being evaluated: a use now is a circularity (XTDE0640).
    Evaluating,
    Done(Sequence),
}

/// The state of one transformation, which XSLT's functions and the stylesheet functions reach through the dynamic
/// context: the transformation itself, the global variables' values, the messages written.
pub(crate) struct XsltState {
    pub(crate) transformer: Transformer,
    /// current(): the context item (if any) of each XPath expression being evaluated, innermost last.
    current: Mutex<Vec<Option<Item>>>,
    globals: Mutex<Vec<GlobalSlot>>,
    messages: Mutex<Vec<Message>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl XsltState {
    pub(crate) fn new(transformer: Transformer) -> Self {
        let globals = transformer.stylesheet.globals.iter().map(|_| GlobalSlot::Unevaluated).collect();
        Self { transformer, current: Mutex::default(), globals: Mutex::new(globals), messages: Mutex::default() }
    }

    /// The value of global g if it has one; else it is marked as being evaluated (XTDE0640 when it already is).
    pub(crate) fn begin_global(&self, g: usize) -> Result<Option<Sequence>, XPathError> {
        let mut globals = lock(&self.globals);
        match &globals[g] {
            GlobalSlot::Done(v) => Ok(Some(v.clone())),
            GlobalSlot::Evaluating => Err(XPathError::new("XTDE0640", format!("the global variable {} is defined in terms of itself", self.transformer.stylesheet.globals[g].name.local))),
            GlobalSlot::Unevaluated => {
                globals[g] = GlobalSlot::Evaluating;
                Ok(None)
            }
        }
    }

    /// Global g's evaluation has ended with value (None: with an error).
    pub(crate) fn end_global(&self, g: usize, value: Option<Sequence>) {
        lock(&self.globals)[g] = value.map_or(GlobalSlot::Unevaluated, GlobalSlot::Done);
    }

    pub(crate) fn add_message(&self, message: Message) {
        lock(&self.messages).push(message);
    }

    pub(crate) fn take_messages(&self) -> Vec<Message> {
        std::mem::take(&mut *lock(&self.messages))
    }
    /// An XPath expression's evaluation begins with item as its context item.
    pub(crate) fn push_current(&self, item: Option<Item>) {
        lock(&self.current).push(item);
    }

    /// The evaluation push_current began has ended.
    pub(crate) fn pop_current(&self) {
        lock(&self.current).pop();
    }

    fn current(&self) -> Option<Item> {
        lock(&self.current).last().cloned().flatten()
    }
}

fn state(dc: &crate::xpath::DynamicContext) -> Option<&XsltState> {
    dc.extension.as_deref().and_then(|e| e.downcast_ref::<XsltState>())
}

/// The library: the core functions, and current().
pub(crate) fn library() -> Arc<FunctionLibrary> {
    static LIBRARY: OnceLock<Arc<FunctionLibrary>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let mut lib = core_functions().clone();
            lib.add(FunctionDef {
                uri: FN_NAMESPACE.to_owned(),
                local: "current".to_owned(),
                params: Vec::new(),
                result: signature_type("item()"),
                variadic: false,
                implementation: Box::new(|call, _| {
                    let item = state(call.dynamic).and_then(XsltState::current);
                    item.map(|i| vec![i]).ok_or_else(|| XPathError::new("XTDE1360", "current() is called where there is no current item"))
                }),
            });
            Arc::new(lib)
        })
        .clone()
}
