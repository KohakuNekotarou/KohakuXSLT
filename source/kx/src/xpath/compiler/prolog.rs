//! Compiling an XQuery 3.1 main module (section 4): the prolog's settings change the static context; its functions
//! are named in the static context's library before anything is compiled, so that any of them may call any other;
//! its global variables are seen by one another and by every function; the query body comes last.

use std::sync::{Arc, OnceLock, Weak};

use super::{CompiledXPath, Compiler, place_of, static_error};
use crate::core::error::{Place, XPathError};
use crate::core::uri::resolve_reference;
use crate::format::number::DecimalFormat;
use crate::xml::{XML_NAMESPACE, XMLNS_NAMESPACE};
use crate::xpath::ast::Ast;
use crate::xpath::context::{DecimalFormats, StaticContext};
use crate::xpath::expr_core::make_external_variable;
use crate::xpath::expr_functions::make_raise;
use crate::xpath::function_item::InlineBody;
use crate::xpath::functions::{FunctionDef, core_functions};
use crate::xpath::node_test::resolve_uri;
use crate::xpath::sequence_types::{SeqTypeC, resolve_sequence_type};
use crate::xquery::prolog::{Global, Prolog, RESERVED, XQUERY_NAMESPACE, declared_function, is_visibility, make_query_body};
use crate::xquery::{Decl, DeclKind, parse_xquery};

/// The namespace of local:, bound in every XQuery module (XQuery 3.1 section 4.13).
pub const LOCAL_NAMESPACE: &str = "http://www.w3.org/2005/xquery-local-functions";

/// The namespace of output declarations, and the serialization parameters they may name (section 4.19; XQuery has
/// no character maps).
const OUTPUT_NAMESPACE: &str = "http://www.w3.org/2010/xslt-xquery-serialization";
const SERIALIZATION_PARAMETERS: [&str; 21] = [
    "allow-duplicate-names",
    "byte-order-mark",
    "cdata-section-elements",
    "doctype-public",
    "doctype-system",
    "encoding",
    "escape-uri-attributes",
    "html-version",
    "include-content-type",
    "indent",
    "item-separator",
    "json-node-output-method",
    "media-type",
    "method",
    "normalization-form",
    "omit-xml-declaration",
    "parameter-document",
    "standalone",
    "suppress-indentation",
    "undeclare-prefixes",
    "version",
];

fn at(decl: &Decl) -> Place {
    Place { line: decl.line, column: decl.column }
}

/// What the prolog sets that the compilers of its parts take.
struct Settings {
    empty_greatest: bool,
    copy_namespaces: (bool, bool),
}

/// A global variable's name, and its index in the prolog.
type GlobalName = (String, String, u32);

/// Checks a declaration's annotations (XQST0045 for one in a reserved namespace that XQuery does not define;
/// twice is the code for %public or %private given twice or together).
fn check_annotations(annotations: &[Box<Ast>], sc: &StaticContext, twice: &str) -> Result<(), XPathError> {
    let mut visibility = false;
    for a in annotations {
        if is_visibility(&a.name, sc, place_of(a))? {
            if visibility {
                return Err(static_error(twice, "%public or %private is given twice", a));
            }
            visibility = true;
        }
    }
    Ok(())
}

/// The prolog's decimal formats (section 4.10): XQST0111 for a name declared twice, XQST0114 for a property given
/// twice, XQST0097 for a value a property may not have, XQST0098 for two properties with one character.
fn decimal_formats(prolog: &[Decl], sc: &StaticContext) -> Result<Option<Arc<DecimalFormats>>, XPathError> {
    let mut formats = sc.decimal_formats.as_deref().cloned().unwrap_or_default();
    let mut declared: Vec<Option<(String, String)>> = Vec::new();
    for decl in prolog {
        let DeclKind::DecimalFormat { name, properties } = &decl.kind else {
            continue;
        };
        let place = at(decl);
        let name = name.as_ref().map(|n| resolve_uri(n, sc, "", place).map(|uri| (uri, n.local.clone()))).transpose()?;
        if declared.contains(&name) {
            return Err(XPathError::at("XQST0111", "this decimal format is declared twice", place));
        }
        declared.push(name.clone());
        let mut format = DecimalFormat::default();
        for (i, (property, value)) in properties.iter().enumerate() {
            if properties[..i].iter().any(|(p, _)| p == property) {
                return Err(XPathError::at("XQST0114", format!("{property} is given twice"), place));
            }
            if !matches!(property.as_str(), "infinity" | "NaN") && value.chars().count() != 1 {
                return Err(XPathError::at("XQST0097", format!("{property}=\"{value}\" is not one character"), place));
            }
            format.set(property, value);
        }
        if let Err(why) = format.check() {
            let code = if why.starts_with("zero-digit") { "XQST0097" } else { "XQST0098" };
            return Err(XPathError::at(code, why, place));
        }
        match name {
            Some(key) => {
                formats.named.insert(key, format);
            }
            None => formats.unnamed = format,
        }
    }
    Ok(if declared.is_empty() { sc.decimal_formats.clone() } else { Some(Arc::new(formats)) })
}

impl<'a> Compiler<'a> {
    fn for_query(sc: &'a StaticContext, settings: &Settings, globals: &[GlobalName], prolog: &Weak<Prolog>) -> Self {
        let mut compiler = Compiler::new(sc);
        compiler.empty_greatest = settings.empty_greatest;
        compiler.copy_namespaces = settings.copy_namespaces;
        compiler.globals = globals.to_vec();
        compiler.prolog = prolog.clone();
        compiler
    }
}

/// Parses text as an XQuery 3.1 main module and compiles it against sc, as its prolog changes sc: XPathError for a
/// query that is not right, KXNI0001 for what this version does not do yet (modules imported).
pub fn compile_xquery(text: &str, sc: &StaticContext) -> Result<Arc<CompiledXPath>, XPathError> {
    let module = parse_xquery(text)?;
    let start = Place { line: 1, column: 1 };
    if module.library.is_some() {
        return Err(XPathError::at("XPST0003", "a library module is not a query: it has no query body", start));
    }
    let Some(body) = &module.body else {
        return Err(XPathError::at("XPST0003", "a main module needs a query body", start));
    };
    let mut sc = sc.clone();
    sc.namespaces.insert("local".into(), LOCAL_NAMESPACE.into());
    let mut settings = Settings { empty_greatest: false, copy_namespaces: (true, true) };
    // The settings declared so far (each may be declared once, section 4), and the prefixes.
    let mut declared: Vec<&str> = Vec::new();
    let mut prefixes: Vec<&str> = Vec::new();
    let mut outputs: Vec<&str> = Vec::new();
    for decl in &module.prolog {
        let place = at(decl);
        let once = match &decl.kind {
            DeclKind::BoundarySpace { .. } => Some("XQST0068"),
            DeclKind::DefaultCollation(_) => Some("XQST0038"),
            DeclKind::BaseUri(_) => Some("XQST0032"),
            DeclKind::Construction { .. } => Some("XQST0067"),
            DeclKind::Ordering { .. } => Some("XQST0065"),
            DeclKind::EmptyOrder { .. } => Some("XQST0069"),
            DeclKind::CopyNamespaces { .. } => Some("XQST0055"),
            DeclKind::ContextItem { .. } => Some("XQST0099"),
            DeclKind::DefaultNamespace { function: true, .. } => Some("XQST0066 function"),
            DeclKind::DefaultNamespace { function: false, .. } => Some("XQST0066 element"),
            _ => None,
        };
        if let Some(once) = once {
            if declared.contains(&once) {
                return Err(XPathError::at(&once[..8], "this is declared twice", place));
            }
            declared.push(once);
        }
        match &decl.kind {
            DeclKind::Namespace { prefix, uri } => {
                if matches!(prefix.as_str(), "xml" | "xmlns") || uri == XML_NAMESPACE || uri == XMLNS_NAMESPACE {
                    return Err(XPathError::at("XQST0070", format!("the prefix {prefix} may not be bound to {uri}"), place));
                }
                if prefixes.contains(&prefix.as_str()) {
                    return Err(XPathError::at("XQST0033", format!("the prefix {prefix} is declared twice"), place));
                }
                prefixes.push(prefix);
                sc.namespaces.insert(prefix.clone(), uri.clone());
            }
            DeclKind::DefaultNamespace { uri, .. } if uri == XML_NAMESPACE || uri == XMLNS_NAMESPACE => {
                return Err(XPathError::at("XQST0070", format!("{uri} cannot be a default namespace"), place));
            }
            DeclKind::DefaultNamespace { function: true, uri } => sc.default_function_namespace.clone_from(uri),
            DeclKind::DefaultNamespace { function: false, uri } => sc.default_element_namespace.clone_from(uri),
            DeclKind::DefaultCollation(uri) => sc.default_collation = resolve_reference(uri, &sc.base_uri).unwrap_or_else(|| uri.clone()),
            DeclKind::BaseUri(uri) => sc.base_uri = resolve_reference(uri, &sc.base_uri).unwrap_or_else(|| uri.clone()),
            DeclKind::EmptyOrder { greatest } => settings.empty_greatest = *greatest,
            DeclKind::CopyNamespaces { preserve, inherit } => settings.copy_namespaces = (*preserve, *inherit),
            DeclKind::ImportSchema { .. } => return Err(XPathError::at("XQST0009", "this processor does not import schemas (the Schema Aware Feature)", place)),
            DeclKind::ImportModule { .. } => return Err(XPathError::at("KXNI0001", "importing modules is not implemented yet", place)),
            // Each option is checked for its name (unprefixed: in XQuery's namespace); an output declaration names a
            // serialization parameter once (section 4.19). None is acted on yet.
            DeclKind::DeclareOption { name, .. } => {
                if resolve_uri(name, &sc, XQUERY_NAMESPACE, place)? != OUTPUT_NAMESPACE {
                    continue;
                }
                if !SERIALIZATION_PARAMETERS.contains(&name.local.as_str()) {
                    return Err(XPathError::at("XQST0109", format!("{name} is not a serialization parameter of XQuery"), place));
                }
                if outputs.contains(&name.local.as_str()) {
                    return Err(XPathError::at("XQST0110", format!("{name} is declared twice"), place));
                }
                outputs.push(&name.local);
            }
            // Without schema types, strip and preserve build the same nodes; ordered and unordered give one order.
            _ => {}
        }
    }
    sc.decimal_formats = decimal_formats(&module.prolog, &sc)?;
    // The functions, named before anything is compiled.
    let prolog = Arc::new(Prolog {
        variables: module.prolog.iter().filter(|d| matches!(d.kind, DeclKind::Variable { .. })).map(|_| OnceLock::new()).collect(),
        functions: module.prolog.iter().filter(|d| matches!(d.kind, DeclKind::Function { .. })).map(|_| OnceLock::new()).collect(),
    });
    let weak = Arc::downgrade(&prolog);
    let mut library = sc.functions.as_deref().unwrap_or_else(|| core_functions()).clone();
    let mut functions: Vec<(&Ast, Vec<SeqTypeC>)> = Vec::new();
    let mut names: Vec<(String, String, usize)> = Vec::new();
    for decl in &module.prolog {
        let DeclKind::Function { annotations, name, function, external } = &decl.kind else {
            continue;
        };
        let place = at(decl);
        let uri = resolve_uri(name, &sc, &sc.default_function_namespace, place)?;
        if uri.is_empty() {
            return Err(XPathError::at("XQST0060", format!("the function {name} is in no namespace"), place));
        }
        if RESERVED.contains(&uri.as_str()) {
            return Err(XPathError::at("XQST0045", format!("the function {name} is in a reserved namespace"), place));
        }
        check_annotations(annotations, &sc, "XQST0106")?;
        if *external {
            return Err(XPathError::at("XPST0017", format!("there is no external function {name}"), place));
        }
        let params_ast = &function.children[..function.children.len() - 1];
        let mut params = Vec::with_capacity(params_ast.len());
        let mut seen: Vec<(String, &str)> = Vec::new();
        for p in params_ast {
            let p_uri = resolve_uri(&p.name, &sc, "", place_of(p))?;
            if seen.iter().any(|(u, l)| *u == p_uri && *l == p.name.local) {
                return Err(static_error("XQST0039", format!("the function {name} has two parameters named ${}", p.name), p));
            }
            seen.push((p_uri, &p.name.local));
            params.push(match &p.seq_type {
                Some(t) => resolve_sequence_type(t, &sc, place_of(p))?,
                None => super::any_sequence(),
            });
        }
        if names.iter().any(|(u, l, n)| *u == uri && *l == name.local && *n == params.len()) {
            return Err(XPathError::at("XQST0034", format!("the function {name}#{} is declared twice", params.len()), place));
        }
        names.push((uri.clone(), name.local.clone(), params.len()));
        let result = match &function.seq_type {
            Some(t) => resolve_sequence_type(t, &sc, place)?,
            None => super::any_sequence(),
        };
        let implementation = declared_function(weak.clone(), functions.len(), result.clone());
        library.add(FunctionDef { uri, local: name.local.clone(), params: params.clone(), result, variadic: false, implementation: Box::new(implementation) });
        functions.push((function, params));
    }
    sc.functions = Some(Arc::new(library));
    // The global variables: each initializer sees every other (section 4.16).
    let mut globals: Vec<GlobalName> = Vec::new();
    for decl in &module.prolog {
        if let DeclKind::Variable { annotations, name, .. } = &decl.kind {
            let place = at(decl);
            check_annotations(annotations, &sc, "XQST0116")?;
            let uri = resolve_uri(name, &sc, "", place)?;
            if RESERVED.contains(&uri.as_str()) {
                return Err(XPathError::at("XQST0045", format!("the variable ${name} is in a reserved namespace"), place));
            }
            if globals.iter().any(|(u, l, _)| *u == uri && *l == name.local) {
                return Err(XPathError::at("XQST0049", format!("the variable ${name} is declared twice"), place));
            }
            let index = globals.len() as u32;
            globals.push((uri, name.local.clone(), index));
        }
    }
    let mut used_externals = std::collections::BTreeSet::new();
    let mut context_item = None;
    let mut index = 0;
    for decl in &module.prolog {
        let place = at(decl);
        match &decl.kind {
            DeclKind::Variable { name, seq_type, value, external, .. } => {
                let others: Vec<GlobalName> = globals.iter().filter(|g| g.2 != index).cloned().collect();
                let mut compiler = Compiler::for_query(&sc, &settings, &others, &weak);
                let uri = &globals[index as usize].0;
                let host = sc.variables.iter().position(|v| v.local == name.local && v.uri == *uri);
                let value = match (host, value) {
                    (Some(i), _) if *external => {
                        compiler.used_externals.insert(i);
                        make_external_variable(i, place)
                    }
                    (_, Some(v)) => compiler.compile(v)?,
                    _ => make_raise(XPathError::new("XPDY0002", format!("the external variable ${name} has no value")), place),
                };
                let ty = seq_type.as_ref().map(|t| resolve_sequence_type(t, &sc, place)).transpose()?;
                let global = Global { name: name.to_string(), value, slot_count: compiler.frames[0].slot_count, ty };
                used_externals.extend(std::mem::take(&mut compiler.used_externals));
                let _ = prolog.variables[index as usize].set(global);
                index += 1;
            }
            DeclKind::ContextItem { item_type, value, external } => {
                let ty = item_type.as_ref().map(|t| resolve_sequence_type(t, &sc, place)).transpose()?;
                let mut compiler = Compiler::for_query(&sc, &settings, &globals, &weak);
                let value = value.as_ref().map(|v| compiler.compile(v)).transpose()?;
                used_externals.extend(std::mem::take(&mut compiler.used_externals));
                context_item = Some((value, ty, *external));
            }
            _ => {}
        }
    }
    // The functions' bodies, with every global variable in scope.
    for (i, (function, params)) in functions.iter().enumerate() {
        let mut compiler = Compiler::for_query(&sc, &settings, &globals, &weak);
        for p in &function.children[..params.len()] {
            let uri = resolve_uri(&p.name, &sc, "", place_of(p))?;
            compiler.bind(uri, p.name.local.clone());
        }
        let expr = compiler.compile(&function.children[params.len()])?;
        used_externals.extend(std::mem::take(&mut compiler.used_externals));
        let _ = prolog.functions[i].set(InlineBody { expr, slot_count: compiler.frames[0].slot_count, param_count: params.len() as u32 });
    }
    let mut compiler = Compiler::for_query(&sc, &settings, &globals, &weak);
    let root = compiler.compile(body)?;
    used_externals.extend(std::mem::take(&mut compiler.used_externals));
    let slot_count = compiler.frames[0].slot_count;
    let (default, ty, external) = context_item.unwrap_or((None, None, true));
    let root = make_query_body(default, ty, external, root, prolog, place_of(body));
    Ok(Arc::new(CompiledXPath { root, slot_count, external_count: sc.variables.len(), used_externals: used_externals.into_iter().collect() }))
}
