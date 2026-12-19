//! fn:load-xquery-module (F&O 3.1 section 16.3.1): the library modules of a namespace, read and compiled as a module
//! import reads them, their public global variables evaluated, given as a map of their values ("variables") and a
//! map of their public functions by name and arity ("functions"). Each call loads them anew, with the external
//! variables and the context item its options give.

use std::sync::Arc;

use crate::core::error::{Place, XPathError};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence, string_value};
use crate::xdm::map::MapItem;
use crate::core::integer::Integer;
use crate::xpath::compiler::{Externals, Query};
use crate::xpath::context::{Focus, StaticContext};
use crate::xpath::expr_functions::builtin_item;
use crate::xpath::functions::{CallContext, FunctionDef, signature_type};
use crate::xpath::sequence_types::coerce_argument;
use crate::xquery::flwor::check_type;
use crate::xquery::prolog::{loaded_function, make_global_variable};

/// An option's value converted to ty (XPTY0004 when it cannot be), None when the option is not given.
fn option(options: Option<&MapItem>, name: &str, ty: &str) -> Result<Option<Sequence>, XPathError> {
    options.and_then(|o| o.get(&Atomic::string(name))).map(|v| coerce_argument(v.clone(), &signature_type(ty))).transpose()
}

fn qname_of(key: &Atomic) -> Option<&QNameValue> {
    key.as_qname()
}

fn map_item(map: MapItem) -> Item {
    Item::Map(Arc::new(map))
}

pub(crate) fn load_xquery_module(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let ns = args[0].first().map(string_value).transpose()?.unwrap_or_default();
    if ns.is_empty() {
        return Err(XPathError::new("FOQM0001", "fn:load-xquery-module: the module URI is empty"));
    }
    let options = match args.get(1).and_then(|a| a.first()) {
        Some(Item::Map(m)) => Some(m.clone()),
        _ => None,
    };
    let options = options.as_deref();
    if let Some(version) = option(options, "xquery-version", "xs:decimal")? {
        let v: f64 = version.first().map(string_value).transpose()?.unwrap_or_default().parse().unwrap_or(f64::MAX);
        if v > 3.1 + 1e-9 {
            return Err(XPathError::new("FOQM0006", format!("fn:load-xquery-module: there is no XQuery {v} processor")));
        }
    }
    let hints: Vec<String> = option(options, "location-hints", "xs:string*")?.unwrap_or_default().iter().map(string_value).collect::<Result<_, _>>()?;
    let context = option(options, "context-item", "item()?")?.and_then(|mut c| c.pop());
    option(options, "vendor-options", "map(xs:QName, item()*)")?;
    let mut given = Vec::new();
    if let Some(Some(Item::Map(variables))) = option(options, "variables", "map(xs:QName, item()*)")?.map(|mut v| v.pop()) {
        for (key, value) in variables.entries() {
            if let Some(q) = qname_of(key) {
                given.push((q.uri.clone(), q.local.clone(), value.clone()));
            }
        }
    }
    let host = StaticContext { base_uri: call.site.base_uri.clone(), ..StaticContext::default() };
    let resources = call.dynamic.resources.clone();
    let mut query = Query::new(&host, &resources);
    if query.locate(&ns, &hints, &host.base_uri).is_empty() {
        return Err(XPathError::new("FOQM0002", format!("fn:load-xquery-module: no module is known for the namespace {ns}")));
    }
    let failed = |e: XPathError| XPathError::new("FOQM0003", format!("fn:load-xquery-module: {}: {}", e.code, e.message));
    let start = Place { line: 1, column: 1 };
    query.import(&ns, &hints, &host.base_uri, start).map_err(failed)?;
    let built = query.build(&Externals::Given(&given), Some(context.clone())).map_err(failed)?;
    // What the options give must match the types declared for it.
    let wrong = |e: XPathError| XPathError::new("FOQM0005", format!("fn:load-xquery-module: {}", e.message));
    for var in query.variables.iter().filter(|v| v.external) {
        if let Some((.., value)) = given.iter().find(|(u, l, _)| *u == var.uri && *l == var.local) {
            check_type(value, var.ty.as_ref(), &format!("$Q{{{}}}{}", var.uri, var.local)).map_err(wrong)?;
        }
    }
    if let Some(item) = &context {
        for ty in &built.context_types {
            check_type(std::slice::from_ref(item), Some(ty), "the context item").map_err(wrong)?;
        }
    }
    let (variables, functions) = query.exported(&ns);
    let dc = &mut *call.dynamic;
    dc.enter_call()?;
    let weak = Arc::downgrade(&built.prolog);
    let mut values = MapItem::new();
    for index in variables {
        let var = &query.variables[index];
        let value = make_global_variable(weak.clone(), index as u32, start).evaluate(dc, Focus::ABSENT);
        let value = match value {
            Ok(v) => v,
            Err(e) => {
                dc.leave_call();
                return Err(e);
            }
        };
        values.insert(Atomic::qname(QNameValue { prefix: String::new(), uri: var.uri.clone(), local: var.local.clone() }), value);
    }
    dc.leave_call();
    let mut by_name: Vec<(QNameValue, MapItem)> = Vec::new();
    for (def, index) in functions {
        let name = QNameValue { prefix: String::new(), uri: def.uri.clone(), local: def.local.clone() };
        let arity = def.params.len();
        let implementation = loaded_function(built.prolog.clone(), index, def.result.clone());
        let item_def = Arc::new(FunctionDef { uri: def.uri.clone(), local: def.local.clone(), params: def.params.clone(), result: def.result.clone(), variadic: false, updating: def.updating, implementation: Box::new(implementation) });
        let item = builtin_item(&item_def, &name, arity, call.site, Focus::ABSENT);
        let key = Atomic::integer(Integer::from(arity as i64));
        match by_name.iter_mut().find(|(n, _)| n.uri == name.uri && n.local == name.local) {
            Some((_, arities)) => {
                arities.insert(key, vec![item]);
            }
            None => {
                let mut arities = MapItem::new();
                arities.insert(key, vec![item]);
                by_name.push((name, arities));
            }
        }
    }
    let mut functions = MapItem::new();
    for (name, arities) in by_name {
        functions.insert(Atomic::qname(name), vec![map_item(arities)]);
    }
    let mut result = MapItem::new();
    result.insert(Atomic::string("variables"), vec![map_item(values)]);
    result.insert(Atomic::string("functions"), vec![map_item(functions)]);
    Ok(vec![map_item(result)])
}
