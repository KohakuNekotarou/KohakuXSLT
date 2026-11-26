//! XSLT's own functions (XSLT 3.0 section 20) in the XPath function library a stylesheet's expressions are
//! compiled with: the core functions and these. They reach the transformation through the dynamic context's
//! extension (XsltState).

use std::sync::{Arc, Mutex, OnceLock};

use crate::core::error::XPathError;
use crate::xdm::item::Item;
use crate::xpath::context::FN_NAMESPACE;
use crate::xpath::functions::{FunctionDef, FunctionLibrary, core_functions, signature_type};

/// What XSLT's functions read of the transformation.
#[derive(Default)]
pub(crate) struct XsltState {
    /// current(): the context item (if any) of each XPath expression being evaluated, innermost last.
    current: Mutex<Vec<Option<Item>>>,
}

impl XsltState {
    /// An XPath expression's evaluation begins with item as its context item.
    pub(crate) fn push_current(&self, item: Option<Item>) {
        if let Ok(mut c) = self.current.lock() {
            c.push(item);
        }
    }

    /// The evaluation push_current began has ended.
    pub(crate) fn pop_current(&self) {
        if let Ok(mut c) = self.current.lock() {
            c.pop();
        }
    }

    fn current(&self) -> Option<Item> {
        self.current.lock().ok().and_then(|c| c.last().cloned().flatten())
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
