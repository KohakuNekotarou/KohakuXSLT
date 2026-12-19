//! The prologs of a query's modules as evaluation sees them (XQuery 3.1 section 4): their global variables, each
//! computed when it is first used and kept for the rest of the evaluation (section 4.16), the bodies of the functions
//! they declare (section 4.18), and the initial context item the main module declares (section 4.17).
//!
//! The functions and the variables may use one another in any order, so what refers to them holds the prolog weakly
//! and the compiled query holds it: no cycle of references keeps a query alive.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use crate::core::error::{Place, XPathError};
use crate::xdm::types::XS_NAMESPACE;
use crate::xml::XML_NAMESPACE;
use crate::xpath::ast::QName;
use crate::xpath::context::{ARRAY_NAMESPACE, FN_NAMESPACE, MAP_NAMESPACE, MATH_NAMESPACE, StaticContext, XSI_NAMESPACE};
use crate::xpath::node_test::resolve_uri;
use crate::xdm::item::{Item, Sequence};
use crate::xpath::context::{DynamicContext, Focus};
use crate::xpath::expr::{Expr, ExprPtr, placed};
use crate::xpath::function_item::InlineBody;
use crate::xpath::functions::CallContext;
use crate::xpath::sequence_types::{SeqTypeC, coerce_argument};
use crate::xquery::flwor::check_type;
use crate::xquery::update::{check_compatible, summary};

/// The namespace of the annotations XQuery itself defines; an unprefixed annotation name is in it (section 4.15).
pub(crate) const XQUERY_NAMESPACE: &str = "http://www.w3.org/2012/xquery";

/// The namespaces no function, variable or annotation may be declared in (sections 4.15, 4.16, 4.18).
pub(crate) const RESERVED: [&str; 8] = [XML_NAMESPACE, XS_NAMESPACE, XSI_NAMESPACE, FN_NAMESPACE, MATH_NAMESPACE, MAP_NAMESPACE, ARRAY_NAMESPACE, XQUERY_NAMESPACE];

/// Which of the annotations XQuery and the Update Facility define the annotation name is (%public, %private:
/// XQuery 3.1 section 4.15; %updating, %simple: XQuery Update Facility 3.0 section 4.2); None for one in no reserved
/// namespace, XQST0045 for another in a reserved namespace.
pub(crate) fn known_annotation(name: &QName, sc: &StaticContext, at: Place) -> Result<Option<&'static str>, XPathError> {
    let uri = resolve_uri(name, sc, XQUERY_NAMESPACE, at)?;
    if uri == XQUERY_NAMESPACE
        && let Some(known) = ["public", "private", "updating", "simple"].into_iter().find(|w| *w == name.local)
    {
        return Ok(Some(known));
    }
    if RESERVED.contains(&uri.as_str()) {
        return Err(XPathError::at("XQST0045", format!("the annotation %{name} is in a reserved namespace"), at));
    }
    Ok(None)
}

/// The variables and functions of every module of a query, each set once it is compiled.
pub(crate) struct Prolog {
    /// Names it among the prologs one evaluation sees (fn:load-xquery-module makes one at each call).
    id: u64,
    /// The initial context item of a module fn:load-xquery-module loads; None: the evaluation's.
    context: Option<Option<Item>>,
    pub(crate) variables: Vec<OnceLock<Global>>,
    pub(crate) functions: Vec<OnceLock<InlineBody>>,
}

impl Prolog {
    pub(crate) fn new(variables: usize, functions: usize, context: Option<Option<Item>>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            context,
            variables: (0..variables).map(|_| OnceLock::new()).collect(),
            functions: (0..functions).map(|_| OnceLock::new()).collect(),
        }
    }
}

/// A global variable: its value as its initializer computes it in a frame of its own, with the initial context item
/// as the focus, matched against its declared type.
pub(crate) struct Global {
    pub(crate) name: String,
    pub(crate) value: ExprPtr,
    pub(crate) slot_count: u32,
    pub(crate) ty: Option<SeqTypeC>,
}

fn gone() -> XPathError {
    XPathError::new("KXIE0003", "the query that declared this function or variable is no longer there")
}

struct GlobalVariable {
    prolog: Weak<Prolog>,
    index: u32,
}

impl Expr for GlobalVariable {
    fn evaluate(&self, dc: &mut DynamicContext, _: Focus<'_>) -> Result<Sequence, XPathError> {
        let prolog = self.prolog.upgrade().ok_or_else(gone)?;
        let key = (prolog.id, self.index);
        match dc.query_globals.get(&key) {
            Some(Some(value)) => return Ok(value.clone()),
            Some(None) => return Err(XPathError::new("XQDY0054", "a global variable's value depends on itself")),
            None => {}
        }
        let global = prolog.variables[self.index as usize].get().ok_or_else(gone)?;
        dc.query_globals.insert(key, None);
        let saved = dc.swap_slots(vec![Sequence::new(); global.slot_count as usize]);
        let initial = match &prolog.context {
            Some(item) => item.clone(),
            None => dc.initial_item().cloned(),
        };
        let focus = initial.as_ref().map_or(Focus::ABSENT, |item| Focus::of(item, 1, 1));
        // An initializer that needs another's value is a level of nesting, as a call is (KXLM0004).
        let value = dc.enter_call().and_then(|()| {
            let value = global.value.evaluate(dc, focus);
            dc.leave_call();
            value
        });
        dc.swap_slots(saved);
        // Its type is matched, not converted to (section 4.16); an error is not the try/catch's around a reference
        // to it (section 3.15).
        let value = value.and_then(|v| check_type(&v, global.ty.as_ref(), &format!("${}", global.name)).map(|()| v));
        match value {
            Ok(v) => {
                dc.query_globals.insert(key, Some(v.clone()));
                Ok(v)
            }
            Err(mut e) => {
                dc.query_globals.remove(&key);
                e.from_global = true;
                Err(e)
            }
        }
    }
}

pub(crate) fn make_global_variable(prolog: Weak<Prolog>, index: u32, at: Place) -> ExprPtr {
    placed(at, GlobalVariable { prolog, index })
}

/// The implementation of a declared function: its body evaluated in a frame of its own, the arguments (already
/// converted to the parameters' types) in its first slots, with no focus; the value converted to the result type.
/// Each call is a level of nesting (KXLM0004 past the limit).
pub(crate) fn declared_function(prolog: Weak<Prolog>, index: usize, result: SeqTypeC) -> impl Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync + 'static {
    move |call, args| call_declared(&*prolog.upgrade().ok_or_else(gone)?, index, &result, call.dynamic, args)
}

/// declared_function holding the prolog, for a function item fn:load-xquery-module gives (nothing the prolog holds
/// refers to it).
pub(crate) fn loaded_function(prolog: Arc<Prolog>, index: usize, result: SeqTypeC) -> impl Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync + 'static {
    move |call, args| call_declared(&prolog, index, &result, call.dynamic, args)
}

fn call_declared(prolog: &Prolog, index: usize, result: &SeqTypeC, dc: &mut DynamicContext, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let body = prolog.functions[index].get().ok_or_else(gone)?;
    dc.enter_call()?;
    let mut frame = vec![Sequence::new(); body.slot_count as usize];
    for (slot, arg) in frame.iter_mut().zip(args.iter_mut()) {
        *slot = std::mem::take(arg);
    }
    let saved = dc.swap_slots(frame);
    let value = body.expr.evaluate(dc, Focus::ABSENT);
    dc.swap_slots(saved);
    dc.leave_call();
    coerce_argument(value?, result)
}

/// The query body, under the context item its prolog declares (none declared: external, default None, no type): the
/// host's item, or else the declared default (not external: the declared value whatever the host gives), checked
/// against the types the main module and the library modules declare for it (XPTY0004). It holds the prolog for as
/// long as the query is.
struct QueryBody {
    default: Option<ExprPtr>,
    types: Vec<SeqTypeC>,
    external: bool,
    body: ExprPtr,
    _prolog: Arc<Prolog>,
}

impl Expr for QueryBody {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let given = dc.initial_item().cloned().filter(|_| self.external);
        let default = match (&given, &self.default) {
            (None, Some(default)) => {
                let mut value = default.evaluate(dc, Focus::ABSENT)?;
                if value.len() != 1 {
                    return Err(XPathError::new("XPTY0004", "the context item's default value is not one item"));
                }
                value.pop()
            }
            _ => None,
        };
        if let Some(item) = given.as_ref().or(default.as_ref()) {
            for ty in &self.types {
                check_type(std::slice::from_ref(item), Some(ty), "the context item")?;
            }
        }
        let value = match default {
            None => self.body.evaluate(dc, focus)?,
            Some(item) => {
                let saved = dc.replace_initial(Some(item.clone()));
                let value = self.body.evaluate(dc, Focus::of(&item, 1, 1));
                dc.replace_initial(saved);
                value?
            }
        };
        if !dc.updates.is_empty() {
            check_compatible(&dc.updates)?;
            if !dc.applies_updates {
                return Err(XPathError::new("KXNI0001", format!("updates are not applied here: {}", summary(&dc.updates))));
            }
        }
        Ok(value)
    }
}

pub(crate) fn make_query_body(default: Option<ExprPtr>, types: Vec<SeqTypeC>, external: bool, body: ExprPtr, prolog: Arc<Prolog>, at: Place) -> ExprPtr {
    placed(at, QueryBody { default, types, external, body, _prolog: prolog })
}
