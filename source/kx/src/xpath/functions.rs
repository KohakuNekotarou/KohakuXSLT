//! The functions an expression may call by name: their signatures and implementations (XPath 3.1 section 3.1.5), the
//! library of the core functions, and the names F&O 3.1 defines.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock};

use super::context::{ARRAY_NAMESPACE, CODEPOINT_COLLATION, DecimalFormats, DynamicContext, FN_NAMESPACE, Focus, MAP_NAMESPACE, MATH_NAMESPACE, StaticContext};
use super::expr::NamespacesPtr;
use super::sequence_types::{SeqTypeC, list_item_type, parse_resolved_sequence_type};
use super::spec_signatures::{SPEC_SIGNATURES, SpecSignature};
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::collation::Collation;
use crate::core::uri::{is_absolute, resolve_reference};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use crate::xdm::types::{Type, XS_NAMESPACE};

/// What a function knows of the call that made it.
#[derive(Clone, Debug)]
pub struct CallSite {
    /// The static context's (xs:QName(), fn:QName ...).
    pub namespaces: NamespacesPtr,
    /// The static base URI ("" when absent).
    pub base_uri: String,
    pub at: Place,
    /// The functions the static context names (fn:function-lookup); None: the core functions.
    pub library: Option<Arc<FunctionLibrary>>,
    /// The static context's decimal formats (fn:format-number); None: only the unnamed one, with the defaults.
    pub decimal_formats: Option<Arc<DecimalFormats>>,
    /// The static context's default collation (an absolute URI).
    pub default_collation: Arc<str>,
}

/// The dynamic context, the focus and the call site a function is called with.
pub struct CallContext<'a> {
    pub dynamic: &'a mut DynamicContext,
    pub focus: Focus<'a>,
    pub site: &'a CallSite,
    /// Whether it is a dynamic function call (through a function item), not a static one.
    pub dynamic_call: bool,
}

/// A function's implementation: the arguments come converted to the parameters' types by the function conversion
/// rules (an implementation may take them).
pub type FunctionImpl = Box<dyn Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync>;

pub struct FunctionDef {
    pub uri: String,
    pub local: String,
    pub params: Vec<SeqTypeC>,
    /// The type of what it returns (its signature's).
    pub result: SeqTypeC,
    /// The last parameter may repeat (fn:concat): any arity from params.len() up.
    pub variadic: bool,
    /// An updating function (XQuery Update Facility 3.0 section 4.2): a static call of it is an updating expression,
    /// a dynamic one needs invoke updating (XUDY0038).
    pub updating: bool,
    pub implementation: FunctionImpl,
}

impl FunctionDef {
    fn takes(&self, arity: usize) -> bool {
        self.params.len() == arity || (self.variadic && arity >= self.params.len())
    }

    /// The type of the argument at index (a variadic function's last parameter repeats).
    pub fn parameter(&self, index: usize) -> Option<&SeqTypeC> {
        self.params.get(index).or(if self.variadic { self.params.last() } else { None })
    }
}

impl fmt::Debug for FunctionDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FunctionDef(Q{{{}}}{}#{})", self.uri, self.local, self.params.len())
    }
}

#[derive(Default)]
#[derive(Clone)]
pub struct FunctionLibrary {
    /// uri -> local name -> the definitions of that name.
    by_name: HashMap<String, HashMap<String, Vec<Arc<FunctionDef>>>>,
    /// The names that only the static context maps to a function: uri and local name, then the function and the
    /// name it has for itself (XSLT's xsl:original, section 3.5.3.4).
    static_only: Vec<(String, String, Arc<FunctionDef>, QNameValue)>,
    /// What a lookup by name when the expression is evaluated finds in place of the definition a call names:
    /// uri -> local name -> by arity, a function or none (XSLT's packages, section 3.5.3.6).
    dynamic: HashMap<String, HashMap<String, Vec<DynamicBinding>>>,
}

/// What a lookup by name finds for a name with that many parameters: a function, or none.
type DynamicBinding = (usize, Option<Arc<FunctionDef>>);

impl fmt::Debug for FunctionLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: usize = self.by_name.values().map(HashMap::len).sum();
        write!(f, "FunctionLibrary({names} names)")
    }
}

impl FunctionLibrary {
    pub fn add(&mut self, def: FunctionDef) {
        self.by_name.entry(def.uri.clone()).or_default().entry(def.local.clone()).or_default().push(Arc::new(def));
    }

    /// A function another library has too.
    pub(crate) fn add_shared(&mut self, def: Arc<FunctionDef>) {
        self.by_name.entry(def.uri.clone()).or_default().entry(def.local.clone()).or_default().push(def);
    }

    /// Each function of that name replaced by what wrap makes of it.
    pub fn rewrap(&mut self, uri: &str, local: &str, wrap: impl Fn(&Arc<FunctionDef>) -> FunctionDef) {
        if let Some(defs) = self.by_name.get_mut(uri).and_then(|names| names.get_mut(local)) {
            for def in defs.iter_mut() {
                *def = Arc::new(wrap(def));
            }
        }
    }

    /// Makes uri:local a name of the static context alone for def, a function whose own name is name: a call and
    /// a named function reference find it, and its function item has its own name; what looks a name up when the
    /// expression is evaluated (find) does not.
    pub fn add_static_only(&mut self, uri: &str, local: &str, def: FunctionDef, name: QNameValue) {
        self.static_only.push((uri.to_owned(), local.to_owned(), Arc::new(def), name));
    }

    /// Makes def (none: no function) what a lookup by name when the expression is evaluated finds for uri:local
    /// with arity parameters, whatever a call of that name names.
    pub fn add_dynamic(&mut self, uri: &str, local: &str, arity: usize, def: Option<FunctionDef>) {
        let of_name = self.dynamic.entry(uri.to_owned()).or_default().entry(local.to_owned()).or_default();
        of_name.retain(|(a, _)| *a != arity);
        of_name.push((arity, def.map(Arc::new)));
    }

    /// Keeps the functions keep accepts (by namespace URI, local name and number of parameters) and drops the others:
    /// from calls, named function references and lookups by name alike.
    pub fn retain(&mut self, keep: impl Fn(&str, &str, usize) -> bool) {
        for (uri, names) in &mut self.by_name {
            for (local, defs) in names.iter_mut() {
                defs.retain(|def| keep(uri, local, def.params.len()));
            }
            names.retain(|_, defs| !defs.is_empty());
        }
        self.static_only.retain(|(uri, local, def, _)| keep(uri, local, def.params.len()));
        for (uri, names) in &mut self.dynamic {
            for (local, bindings) in names.iter_mut() {
                bindings.retain(|(arity, _)| keep(uri, local, *arity));
            }
            names.retain(|_, bindings| !bindings.is_empty());
        }
    }

    fn dynamic_of(&self, uri: &str, local: &str) -> &[DynamicBinding] {
        self.dynamic.get(uri).and_then(|names| names.get(local)).map_or(&[], Vec::as_slice)
    }

    fn defined(&self, uri: &str, local: &str, arity: usize) -> Option<&Arc<FunctionDef>> {
        self.by_name.get(uri)?.get(local)?.iter().find(|def| def.takes(arity))
    }

    /// The function a call or a named function reference of that name and arity names, and the name of its own
    /// where that is another one.
    pub fn find_static(&self, uri: &str, local: &str, arity: usize) -> Option<(&Arc<FunctionDef>, Option<&QNameValue>)> {
        match self.static_only.iter().find(|(u, l, def, _)| u == uri && l == local && def.takes(arity)) {
            Some((_, _, def, name)) => Some((def, Some(name))),
            None => self.defined(uri, local, arity).map(|def| (def, None)),
        }
    }

    /// The function of that name and arity, as a lookup by name when the expression is evaluated finds it.
    pub fn find(&self, uri: &str, local: &str, arity: usize) -> Option<&Arc<FunctionDef>> {
        match self.dynamic_of(uri, local).iter().find(|(a, _)| *a == arity) {
            Some((_, def)) => def.as_ref(),
            None => self.defined(uri, local, arity),
        }
    }

    /// Whether find finds some arity of that name.
    pub fn has_name(&self, uri: &str, local: &str) -> bool {
        let dynamic = self.dynamic_of(uri, local);
        let hidden = |def: &Arc<FunctionDef>| dynamic.iter().any(|(a, d)| d.is_none() && def.takes(*a));
        dynamic.iter().any(|(_, def)| def.is_some()) || self.by_name.get(uri).and_then(|names| names.get(local)).is_some_and(|defs| defs.iter().any(|def| !hidden(def)))
    }
}

/// Defines uri:local, its parameter types written as XPath writes them ("xs:string?", "item()*").
pub fn define(
    library: &mut FunctionLibrary,
    uri: &str,
    local: &str,
    params: &[&str],
    implementation: impl Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync + 'static,
) {
    define_with(library, uri, local, params, false, implementation);
}

/// A type of a signature, as the specification writes it, resolved; "none" (what never returns, fn:error) is
/// xs:error, the type with no values.
pub fn signature_type(text: &str) -> SeqTypeC {
    static SIGNATURES: LazyLock<StaticContext> = LazyLock::new(StaticContext::default);
    let text = if text == "none" { "xs:error" } else { text };
    parse_resolved_sequence_type(text, &SIGNATURES).unwrap_or_else(|e| panic!("the signature type {text}: {}", e.describe()))
}

/// The specification's signature of prefix:local with arity parameters (variadic: the last one repeats).
pub fn spec_signature(prefix: &str, local: &str, arity: usize, variadic: bool) -> Option<&'static SpecSignature> {
    SPEC_SIGNATURES.iter().find(|s| s.prefix == prefix && s.local == local && s.params.len() == arity && s.variadic == variadic)
}

/// define, for a function whose last parameter may repeat when variadic. The parameter types must be the
/// specification's, as the generated table has them (a definition that differs panics when the library is built,
/// which every test that calls a function does); the result type comes from the table (a constructor function's,
/// in the xs namespace: xs:T?).
pub fn define_with(
    library: &mut FunctionLibrary,
    uri: &str,
    local: &str,
    params: &[&str],
    variadic: bool,
    implementation: impl Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync + 'static,
) {
    let result = if uri == XS_NAMESPACE {
        match list_item_type(local) {
            // F&O 3.1 section 18.3: xs:NMTOKENS($arg as xs:anyAtomicType?) as xs:NMTOKEN*, ...
            Some(item) => signature_type(&format!("xs:{}*", item.local_name())),
            None => signature_type(&format!("xs:{local}?")),
        }
    } else {
        let prefix = prefix_of(uri).unwrap_or_else(|| panic!("{local} is not in a namespace of the specification"));
        let spec = spec_signature(prefix, local, params.len(), variadic).unwrap_or_else(|| panic!("the specification has no {prefix}:{local}#{}", params.len()));
        if spec.params != params {
            panic!("{prefix}:{local}#{}: the parameters {params:?} are not the specification's {:?}", params.len(), spec.params);
        }
        signature_type(spec.result)
    };
    let params = params.iter().map(|p| signature_type(p)).collect();
    library.add(FunctionDef { uri: uri.to_owned(), local: local.to_owned(), params, result, variadic, updating: false, implementation: Box::new(implementation) });
}

/// The functions of F&O 3.1 this version has, and the constructor functions of its atomic types. Built once;
/// immutable afterwards, so any number of threads may use it.
pub fn core_functions() -> &'static FunctionLibrary {
    static LIBRARY: LazyLock<FunctionLibrary> = LazyLock::new(|| {
        let mut library = FunctionLibrary::default();
        super::fn_core::register_core_functions(&mut library);
        super::fn_node::register_node_functions(&mut library);
        super::fn_id::register_id_functions(&mut library);
        super::fn_string::register_string_functions(&mut library);
        super::fn_qname::register_qname_functions(&mut library);
        super::fn_hof::register_hof_functions(&mut library);
        super::fn_map::register_map_functions(&mut library);
        super::fn_array::register_array_functions(&mut library);
        super::fn_constructors::register_constructor_functions(&mut library);
        super::fn_datetime::register_datetime_functions(&mut library);
        super::fn_regex::register_regex_functions(&mut library);
        super::fn_format::register_format_functions(&mut library);
        super::fn_math::register_math_functions(&mut library);
        super::fn_json::register_json_functions(&mut library);
        super::fn_uri::register_uri_functions(&mut library);
        super::fn_doc::register_doc_functions(&mut library);
        super::fn_parse_xml::register_parse_xml_functions(&mut library);
        super::fn_serialize::register_serialize_functions(&mut library);
        super::fn_transform::register_transform_functions(&mut library);
        crate::xquery::update::register_put(&mut library);
        library
    });
    &LIBRARY
}

fn prefix_of(uri: &str) -> Option<&'static str> {
    match uri {
        FN_NAMESPACE => Some("fn"),
        MATH_NAMESPACE => Some("math"),
        MAP_NAMESPACE => Some("map"),
        ARRAY_NAMESPACE => Some("array"),
        _ => None,
    }
}

/// Whether F&O 3.1 defines a function of that name and arity (in the fn, math, map or array namespace).
pub fn is_spec_function(uri: &str, local: &str, arity: usize) -> bool {
    let Some(prefix) = prefix_of(uri) else {
        return false;
    };
    SPEC_SIGNATURES.iter().any(|s| s.prefix == prefix && s.local == local && (s.params.len() == arity || (s.variadic && arity > s.params.len())))
}

/// For a name and arity the library has no function of: whether F&O 3.1 defines one, so that it is a function this
/// version does not have yet (KXNI0001).
pub fn is_not_built_yet(uri: &str, local: &str, arity: usize) -> bool {
    is_spec_function(uri, local, arity)
}

/// The name a function of the library carries as a function item: with the prefix its specification uses (fn,
/// math, map, array, xs), and the prefix it was written with in any other namespace.
pub fn function_item_name(uri: &str, local: &str, written_prefix: &str) -> QNameValue {
    let prefix = if uri == XS_NAMESPACE { "xs" } else { prefix_of(uri).unwrap_or(written_prefix) };
    QNameValue { prefix: prefix.to_owned(), uri: uri.to_owned(), local: local.to_owned() }
}

// --- Helpers for implementations. ---

pub fn boolean_value(value: bool) -> Sequence {
    vec![Item::Atomic(Atomic::boolean(value))]
}

pub fn integer_value(value: i64) -> Sequence {
    vec![Item::Atomic(Atomic::integer(Integer::from(value)))]
}

pub fn string_of(value: impl Into<String>, ty: Type) -> Sequence {
    vec![Item::Atomic(Atomic::from_string(value, ty))]
}

/// The atomic value of an argument converted to an optional atomic type; None for an empty sequence.
pub fn optional_atomic(arg: &[Item]) -> Option<&Atomic> {
    match arg.first() {
        Some(Item::Atomic(a)) => Some(a),
        _ => None,
    }
}

/// The atomic value of an argument converted to an atomic type of exactly one (the conversion made sure of it).
pub fn atomic_of(arg: &[Item]) -> Result<&Atomic, XPathError> {
    optional_atomic(arg).ok_or_else(|| XPathError::new("XPTY0004", "an argument has no value"))
}

impl CallContext<'_> {
    /// The collation a function uses (F&O 3.1 section 5.3.5): the one its collation argument names (an xs:string;
    /// a relative URI resolved against the static base URI, FOCH0002 when there is none to resolve it with), else
    /// the static context's default; FOCH0002 when it is not supported.
    pub fn collation(&mut self, argument: Option<&[Item]>) -> Result<Arc<Collation>, XPathError> {
        let Some(uri) = argument.and_then(optional_atomic).and_then(Atomic::as_str) else {
            let default = self.site.default_collation.clone();
            return self.dynamic.collation(&default);
        };
        if uri == CODEPOINT_COLLATION {
            return self.dynamic.collation(uri);
        }
        match resolve_reference(uri, &self.site.base_uri) {
            Some(absolute) => self.dynamic.collation(&absolute),
            None if is_absolute(uri) => self.dynamic.collation(uri),
            None => Err(XPathError::new("FOCH0002", format!("the collation {uri} is not supported (a relative URI and no base URI to resolve it with)"))),
        }
    }
}
