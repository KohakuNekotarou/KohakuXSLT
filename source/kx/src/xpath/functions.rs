//! The functions an expression may call by name: their signatures and implementations (XPath 3.1 section 3.1.5), the
//! library of the core functions, and the names F&O 3.1 defines.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock};

use super::context::{ARRAY_NAMESPACE, CODEPOINT_COLLATION, DynamicContext, FN_NAMESPACE, Focus, MAP_NAMESPACE, MATH_NAMESPACE, StaticContext};
use super::expr::NamespacesPtr;
use super::sequence_types::{SeqTypeC, parse_resolved_sequence_type};
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::core::uri::resolve_reference;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

/// What a function knows of the call that made it.
#[derive(Clone, Debug)]
pub struct CallSite {
    /// The static context's (xs:QName(), fn:QName ...).
    pub namespaces: NamespacesPtr,
    /// The static base URI ("" when absent).
    pub base_uri: String,
    pub at: Place,
}

/// The dynamic context, the focus and the call site a function is called with.
pub struct CallContext<'a> {
    pub dynamic: &'a mut DynamicContext,
    pub focus: Focus<'a>,
    pub site: &'a CallSite,
}

/// A function's implementation: the arguments come converted to the parameters' types by the function conversion
/// rules (an implementation may take them).
pub type FunctionImpl = Box<dyn Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync>;

pub struct FunctionDef {
    pub uri: String,
    pub local: String,
    pub params: Vec<SeqTypeC>,
    /// The last parameter may repeat (fn:concat): any arity from params.len() up.
    pub variadic: bool,
    pub implementation: FunctionImpl,
}

impl FunctionDef {
    fn takes(&self, arity: usize) -> bool {
        self.params.len() == arity || (self.variadic && arity >= self.params.len())
    }
}

#[derive(Default)]
pub struct FunctionLibrary {
    /// uri -> local name -> the definitions of that name.
    by_name: HashMap<String, HashMap<String, Vec<Arc<FunctionDef>>>>,
}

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

    /// The function of that name and arity.
    pub fn find(&self, uri: &str, local: &str, arity: usize) -> Option<&Arc<FunctionDef>> {
        self.by_name.get(uri)?.get(local)?.iter().find(|def| def.takes(arity))
    }

    /// Whether some arity of that name is here.
    pub fn has_name(&self, uri: &str, local: &str) -> bool {
        self.by_name.get(uri).is_some_and(|names| names.contains_key(local))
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

/// define, for a function whose last parameter may repeat when variadic.
pub fn define_with(
    library: &mut FunctionLibrary,
    uri: &str,
    local: &str,
    params: &[&str],
    variadic: bool,
    implementation: impl Fn(&mut CallContext<'_>, &mut [Sequence]) -> Result<Sequence, XPathError> + Send + Sync + 'static,
) {
    static SIGNATURES: LazyLock<StaticContext> = LazyLock::new(StaticContext::default);
    let params = params
        .iter()
        .map(|p| parse_resolved_sequence_type(p, &SIGNATURES).unwrap_or_else(|e| panic!("the signature type {p} of {local}: {}", e.describe())))
        .collect();
    library.add(FunctionDef { uri: uri.to_owned(), local: local.to_owned(), params, variadic, implementation: Box::new(implementation) });
}

/// The functions of F&O 3.1 this version has, and the constructor functions of its atomic types. Built once;
/// immutable afterwards, so any number of threads may use it.
pub fn core_functions() -> &'static FunctionLibrary {
    static LIBRARY: LazyLock<FunctionLibrary> = LazyLock::new(|| {
        let mut library = FunctionLibrary::default();
        super::fn_core::register_core_functions(&mut library);
        super::fn_node::register_node_functions(&mut library);
        super::fn_string::register_string_functions(&mut library);
        super::fn_qname::register_qname_functions(&mut library);
        super::fn_constructors::register_constructor_functions(&mut library);
        library
    });
    &LIBRARY
}

/// Every function of F&O 3.1 with its arities (the prefix, the local name, the least and the most arguments; None:
/// any number from the least up), taken from the signatures in the specification's text
/// (work/xslt3/specs/xpath-functions-31.html, 2017-03-21).
const SPEC_FUNCTIONS: &[(&str, &str, usize, Option<usize>)] = &[
    ("array", "append", 2, Some(2)),
    ("array", "filter", 2, Some(2)),
    ("array", "flatten", 1, Some(1)),
    ("array", "fold-left", 3, Some(3)),
    ("array", "fold-right", 3, Some(3)),
    ("array", "for-each", 2, Some(2)),
    ("array", "for-each-pair", 3, Some(3)),
    ("array", "get", 2, Some(2)),
    ("array", "head", 1, Some(1)),
    ("array", "insert-before", 3, Some(3)),
    ("array", "join", 1, Some(1)),
    ("array", "put", 3, Some(3)),
    ("array", "remove", 2, Some(2)),
    ("array", "reverse", 1, Some(1)),
    ("array", "size", 1, Some(1)),
    ("array", "sort", 1, Some(3)),
    ("array", "subarray", 2, Some(3)),
    ("array", "tail", 1, Some(1)),
    ("fn", "QName", 2, Some(2)),
    ("fn", "abs", 1, Some(1)),
    ("fn", "adjust-date-to-timezone", 1, Some(2)),
    ("fn", "adjust-dateTime-to-timezone", 1, Some(2)),
    ("fn", "adjust-time-to-timezone", 1, Some(2)),
    ("fn", "analyze-string", 2, Some(3)),
    ("fn", "apply", 2, Some(2)),
    ("fn", "available-environment-variables", 0, Some(0)),
    ("fn", "avg", 1, Some(1)),
    ("fn", "base-uri", 0, Some(1)),
    ("fn", "boolean", 1, Some(1)),
    ("fn", "ceiling", 1, Some(1)),
    ("fn", "codepoint-equal", 2, Some(2)),
    ("fn", "codepoints-to-string", 1, Some(1)),
    ("fn", "collation-key", 1, Some(2)),
    ("fn", "collection", 0, Some(1)),
    ("fn", "compare", 2, Some(3)),
    ("fn", "concat", 2, None),
    ("fn", "contains", 2, Some(3)),
    ("fn", "contains-token", 2, Some(3)),
    ("fn", "count", 1, Some(1)),
    ("fn", "current-date", 0, Some(0)),
    ("fn", "current-dateTime", 0, Some(0)),
    ("fn", "current-time", 0, Some(0)),
    ("fn", "data", 0, Some(1)),
    ("fn", "dateTime", 2, Some(2)),
    ("fn", "day-from-date", 1, Some(1)),
    ("fn", "day-from-dateTime", 1, Some(1)),
    ("fn", "days-from-duration", 1, Some(1)),
    ("fn", "deep-equal", 2, Some(3)),
    ("fn", "default-collation", 0, Some(0)),
    ("fn", "default-language", 0, Some(0)),
    ("fn", "distinct-values", 1, Some(2)),
    ("fn", "doc", 1, Some(1)),
    ("fn", "doc-available", 1, Some(1)),
    ("fn", "document-uri", 0, Some(1)),
    ("fn", "element-with-id", 1, Some(2)),
    ("fn", "empty", 1, Some(1)),
    ("fn", "encode-for-uri", 1, Some(1)),
    ("fn", "ends-with", 2, Some(3)),
    ("fn", "environment-variable", 1, Some(1)),
    ("fn", "error", 0, Some(3)),
    ("fn", "escape-html-uri", 1, Some(1)),
    ("fn", "exactly-one", 1, Some(1)),
    ("fn", "exists", 1, Some(1)),
    ("fn", "false", 0, Some(0)),
    ("fn", "filter", 2, Some(2)),
    ("fn", "floor", 1, Some(1)),
    ("fn", "fold-left", 3, Some(3)),
    ("fn", "fold-right", 3, Some(3)),
    ("fn", "for-each", 2, Some(2)),
    ("fn", "for-each-pair", 3, Some(3)),
    ("fn", "format-date", 2, Some(5)),
    ("fn", "format-dateTime", 2, Some(5)),
    ("fn", "format-integer", 2, Some(3)),
    ("fn", "format-number", 2, Some(3)),
    ("fn", "format-time", 2, Some(5)),
    ("fn", "function-arity", 1, Some(1)),
    ("fn", "function-lookup", 2, Some(2)),
    ("fn", "function-name", 1, Some(1)),
    ("fn", "generate-id", 0, Some(1)),
    ("fn", "has-children", 0, Some(1)),
    ("fn", "head", 1, Some(1)),
    ("fn", "hours-from-dateTime", 1, Some(1)),
    ("fn", "hours-from-duration", 1, Some(1)),
    ("fn", "hours-from-time", 1, Some(1)),
    ("fn", "id", 1, Some(2)),
    ("fn", "idref", 1, Some(2)),
    ("fn", "implicit-timezone", 0, Some(0)),
    ("fn", "in-scope-prefixes", 1, Some(1)),
    ("fn", "index-of", 2, Some(3)),
    ("fn", "innermost", 1, Some(1)),
    ("fn", "insert-before", 3, Some(3)),
    ("fn", "iri-to-uri", 1, Some(1)),
    ("fn", "json-doc", 1, Some(2)),
    ("fn", "json-to-xml", 1, Some(2)),
    ("fn", "lang", 1, Some(2)),
    ("fn", "last", 0, Some(0)),
    ("fn", "load-xquery-module", 1, Some(2)),
    ("fn", "local-name", 0, Some(1)),
    ("fn", "local-name-from-QName", 1, Some(1)),
    ("fn", "lower-case", 1, Some(1)),
    ("fn", "matches", 2, Some(3)),
    ("fn", "max", 1, Some(2)),
    ("fn", "min", 1, Some(2)),
    ("fn", "minutes-from-dateTime", 1, Some(1)),
    ("fn", "minutes-from-duration", 1, Some(1)),
    ("fn", "minutes-from-time", 1, Some(1)),
    ("fn", "month-from-date", 1, Some(1)),
    ("fn", "month-from-dateTime", 1, Some(1)),
    ("fn", "months-from-duration", 1, Some(1)),
    ("fn", "name", 0, Some(1)),
    ("fn", "namespace-uri", 0, Some(1)),
    ("fn", "namespace-uri-for-prefix", 2, Some(2)),
    ("fn", "namespace-uri-from-QName", 1, Some(1)),
    ("fn", "nilled", 0, Some(1)),
    ("fn", "node-name", 0, Some(1)),
    ("fn", "normalize-space", 0, Some(1)),
    ("fn", "normalize-unicode", 1, Some(2)),
    ("fn", "not", 1, Some(1)),
    ("fn", "number", 0, Some(1)),
    ("fn", "one-or-more", 1, Some(1)),
    ("fn", "outermost", 1, Some(1)),
    ("fn", "parse-ietf-date", 1, Some(1)),
    ("fn", "parse-json", 1, Some(2)),
    ("fn", "parse-xml", 1, Some(1)),
    ("fn", "parse-xml-fragment", 1, Some(1)),
    ("fn", "path", 0, Some(1)),
    ("fn", "position", 0, Some(0)),
    ("fn", "prefix-from-QName", 1, Some(1)),
    ("fn", "random-number-generator", 0, Some(1)),
    ("fn", "remove", 2, Some(2)),
    ("fn", "replace", 3, Some(4)),
    ("fn", "resolve-QName", 2, Some(2)),
    ("fn", "resolve-uri", 1, Some(2)),
    ("fn", "reverse", 1, Some(1)),
    ("fn", "root", 0, Some(1)),
    ("fn", "round", 1, Some(2)),
    ("fn", "round-half-to-even", 1, Some(2)),
    ("fn", "seconds-from-dateTime", 1, Some(1)),
    ("fn", "seconds-from-duration", 1, Some(1)),
    ("fn", "seconds-from-time", 1, Some(1)),
    ("fn", "serialize", 1, Some(2)),
    ("fn", "sort", 1, Some(3)),
    ("fn", "starts-with", 2, Some(3)),
    ("fn", "static-base-uri", 0, Some(0)),
    ("fn", "string", 0, Some(1)),
    ("fn", "string-join", 1, Some(2)),
    ("fn", "string-length", 0, Some(1)),
    ("fn", "string-to-codepoints", 1, Some(1)),
    ("fn", "subsequence", 2, Some(3)),
    ("fn", "substring", 2, Some(3)),
    ("fn", "substring-after", 2, Some(3)),
    ("fn", "substring-before", 2, Some(3)),
    ("fn", "sum", 1, Some(2)),
    ("fn", "tail", 1, Some(1)),
    ("fn", "timezone-from-date", 1, Some(1)),
    ("fn", "timezone-from-dateTime", 1, Some(1)),
    ("fn", "timezone-from-time", 1, Some(1)),
    ("fn", "tokenize", 1, Some(3)),
    ("fn", "trace", 1, Some(2)),
    ("fn", "transform", 1, Some(1)),
    ("fn", "translate", 3, Some(3)),
    ("fn", "true", 0, Some(0)),
    ("fn", "unordered", 1, Some(1)),
    ("fn", "unparsed-text", 1, Some(2)),
    ("fn", "unparsed-text-available", 1, Some(2)),
    ("fn", "unparsed-text-lines", 1, Some(2)),
    ("fn", "upper-case", 1, Some(1)),
    ("fn", "uri-collection", 0, Some(1)),
    ("fn", "xml-to-json", 1, Some(2)),
    ("fn", "year-from-date", 1, Some(1)),
    ("fn", "year-from-dateTime", 1, Some(1)),
    ("fn", "years-from-duration", 1, Some(1)),
    ("fn", "zero-or-one", 1, Some(1)),
    ("map", "contains", 2, Some(2)),
    ("map", "entry", 2, Some(2)),
    ("map", "find", 2, Some(2)),
    ("map", "for-each", 2, Some(2)),
    ("map", "get", 2, Some(2)),
    ("map", "keys", 1, Some(1)),
    ("map", "merge", 1, Some(2)),
    ("map", "put", 3, Some(3)),
    ("map", "remove", 2, Some(2)),
    ("map", "size", 1, Some(1)),
    ("math", "acos", 1, Some(1)),
    ("math", "asin", 1, Some(1)),
    ("math", "atan", 1, Some(1)),
    ("math", "atan2", 2, Some(2)),
    ("math", "cos", 1, Some(1)),
    ("math", "exp", 1, Some(1)),
    ("math", "exp10", 1, Some(1)),
    ("math", "log", 1, Some(1)),
    ("math", "log10", 1, Some(1)),
    ("math", "pi", 0, Some(0)),
    ("math", "pow", 2, Some(2)),
    ("math", "sin", 1, Some(1)),
    ("math", "sqrt", 1, Some(1)),
    ("math", "tan", 1, Some(1)),
];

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
    SPEC_FUNCTIONS
        .iter()
        .find(|(p, l, _, _)| *p == prefix && *l == local)
        .is_some_and(|(_, _, least, most)| arity >= *least && most.is_none_or(|m| arity <= m))
}

/// A function's name with the prefix its specification uses (fn:, math:, map:, array:), however it was written, so
/// that the same missing function is always named the same way.
pub fn canonical_name(uri: &str, name: &super::ast::QName) -> String {
    match prefix_of(uri) {
        Some(prefix) => format!("{prefix}:{}", name.local),
        None => name.to_string(),
    }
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

/// FOCH0002 unless collation (an xs:string argument) names the Unicode codepoint collation - a relative URI once
/// resolved against the static base URI (F&O 3.1 section 5.3.5; FOCH0002 when there is none to resolve it with).
pub fn check_collation(call: &CallContext<'_>, collation: &[Item]) -> Result<(), XPathError> {
    let Some(uri) = optional_atomic(collation).and_then(Atomic::as_str) else {
        return Ok(());
    };
    if uri == CODEPOINT_COLLATION || resolve_reference(uri, &call.site.base_uri).is_some_and(|resolved| resolved == CODEPOINT_COLLATION) {
        return Ok(());
    }
    Err(XPathError::new("FOCH0002", format!("the collation {uri} is not supported")))
}
