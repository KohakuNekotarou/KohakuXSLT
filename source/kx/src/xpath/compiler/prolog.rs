//! Compiling an XQuery 3.1 query (section 4): its main module and the library modules it imports, each read once
//! however often it is imported (section 4.12). Each module's prolog makes its own static context; every function of
//! every module is named before anything is compiled, so that any of them may call any other; a module sees its own
//! global variables and functions and the public ones of the modules it imports; the query body comes last.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Weak};

use super::{CompiledXPath, Compiler, place_of, static_error};
use crate::core::error::{Place, XPathError};
use crate::core::uri::resolve_reference;
use crate::format::number::DecimalFormat;
use crate::core::xmlchars::XmlVersion;
use crate::xml::{XML_NAMESPACE, XMLNS_NAMESPACE};
use crate::xdm::item::{Item, Sequence};
use crate::xpath::ast::Ast;
use crate::xpath::context::{DecimalFormats, StaticContext};
use crate::xpath::expr::ExprPtr;
use crate::xpath::expr_core::{make_external_variable, make_value};
use crate::xpath::expr_functions::make_raise;
use crate::xpath::function_item::InlineBody;
use crate::xpath::functions::{FunctionDef, core_functions};
use crate::xpath::node_test::resolve_uri;
use crate::xpath::resources::Resources;
use crate::xpath::sequence_types::{SeqTypeC, resolve_sequence_type};
use crate::xpath::text_decode::decode_text;
use crate::xquery::prolog::{Global, Prolog, RESERVED, XQUERY_NAMESPACE, declared_function, is_visibility, make_query_body};
use crate::xquery::{Decl, DeclKind, Module, parse_xquery};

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

/// What a prolog sets that the compilers of its module's parts take.
struct Settings {
    empty_greatest: bool,
    copy_namespaces: (bool, bool),
}

/// A global variable's name, and its index in the prolog.
type GlobalName = (String, String, u32);

/// Whether a declaration's annotations make it %private (XQST0045 for one in a reserved namespace that XQuery does
/// not define; twice is the code for %public or %private given twice or together).
fn check_annotations(annotations: &[Box<Ast>], sc: &StaticContext, twice: &str) -> Result<bool, XPathError> {
    let mut visibility = None;
    for a in annotations {
        if is_visibility(&a.name, sc, place_of(a))? {
            if visibility.is_some() {
                return Err(static_error(twice, "%public or %private is given twice", a));
            }
            visibility = Some(a.name.local == "private");
        }
    }
    Ok(visibility == Some(true))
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

/// One module of a query: its static context as its prolog makes it, and what it declares and imports.
struct Unit {
    module: Module,
    sc: StaticContext,
    settings: Settings,
    /// A library module's target namespace.
    target: Option<String>,
    /// The namespaces it imports.
    imports: Vec<String>,
    /// A main module's output declarations: (serialization parameter, value).
    outputs: Vec<(String, String)>,
    /// What it declares, as indices in Query's lists.
    functions: Vec<usize>,
    variables: Vec<usize>,
}

struct Function {
    def: Arc<FunctionDef>,
    private: bool,
    unit: usize,
    decl: usize,
}

pub(crate) struct Variable {
    pub(crate) uri: String,
    pub(crate) local: String,
    pub(crate) private: bool,
    /// The type an external one is declared with.
    pub(crate) ty: Option<SeqTypeC>,
    pub(crate) external: bool,
    unit: usize,
    decl: usize,
}

/// Where the external variables of a query's modules take their values.
pub(crate) enum Externals<'v> {
    /// The host's: the variables the main module's static context names.
    Host,
    /// fn:load-xquery-module's: values by namespace URI and local name.
    Given(&'v [(String, String, Sequence)]),
}

/// What the modules' prologs come to: the prolog evaluation sees, each module's global variables, and the main
/// module's context item declaration (its value and whether it is external) and the types every module gives it.
pub(crate) struct Built {
    pub(crate) prolog: Arc<Prolog>,
    globals: Vec<Vec<GlobalName>>,
    used_externals: BTreeSet<usize>,
    context_item: Option<(Option<ExprPtr>, bool)>,
    pub(crate) context_types: Vec<SeqTypeC>,
}

/// The modules of a query as they are read, each at most once, through cycles of imports.
pub(crate) struct Query<'r> {
    host: &'r StaticContext,
    resources: &'r Resources,
    units: Vec<Unit>,
    by_location: HashMap<String, usize>,
    functions: Vec<Function>,
    pub(crate) variables: Vec<Variable>,
}

impl<'r> Query<'r> {
    pub(crate) fn new(host: &'r StaticContext, resources: &'r Resources) -> Self {
        Self { host, resources, units: Vec::new(), by_location: HashMap::new(), functions: Vec::new(), variables: Vec::new() }
    }

    /// The locations of the library modules for the namespace ns: those the host knows of, or else the hints,
    /// resolved against base.
    pub(crate) fn locate(&self, ns: &str, hints: &[String], base: &str) -> Vec<String> {
        match self.resources.modules.get(ns) {
            Some(known) if !known.is_empty() => known.clone(),
            _ => hints.iter().map(|h| resolve_reference(h, base).unwrap_or_else(|| h.clone())).collect(),
        }
    }

    /// Reads the library modules for ns that are not read yet (XQST0059 for none found, or one that cannot be read
    /// or is not a library module for ns), and what they import.
    pub(crate) fn import(&mut self, ns: &str, hints: &[String], base: &str, place: Place) -> Result<(), XPathError> {
        let locations = self.locate(ns, hints, base);
        if locations.is_empty() {
            return Err(XPathError::at("XQST0059", format!("no module is known for the namespace {ns}"), place));
        }
        for location in locations {
            if self.by_location.contains_key(&location) {
                continue;
            }
            let unreadable = |why: String| XPathError::at("XQST0059", format!("the module {location} cannot be read: {why}"), place);
            let resource = self.resources.load_text(&location, base).map_err(unreadable)?;
            let text = decode_text(&resource, None, self.resources.decoder.as_ref(), XmlVersion::V1_0).map_err(|e| unreadable(e.message))?;
            let module = parse_xquery(&text)?;
            let Some((_, target)) = &module.library else {
                return Err(XPathError::at("XQST0059", format!("{location} is not a library module"), place));
            };
            // A module for another namespace is reported after its own errors (an empty namespace is one).
            let other = (target != ns).then(|| XPathError::at("XQST0059", format!("{location} is a library module for {target}, not {ns}"), place));
            let mut sc = StaticContext {
                base_uri: location.clone(),
                functions: self.host.functions.clone(),
                default_collation: self.host.default_collation.clone(),
                missing_function: self.host.missing_function,
                ..StaticContext::default()
            };
            sc.namespaces.insert("local".into(), LOCAL_NAMESPACE.into());
            self.by_location.insert(location, self.units.len());
            self.add(module, sc)?;
            if let Some(other) = other {
                return Err(other);
            }
        }
        Ok(())
    }

    /// Adds a module: its prolog's settings and namespaces change sc; then the modules it imports are read.
    pub(crate) fn add(&mut self, module: Module, mut sc: StaticContext) -> Result<(), XPathError> {
        let mut settings = Settings { empty_greatest: false, copy_namespaces: (true, true) };
        // The settings declared so far (each may be declared once, section 4), the prefixes (with the namespace of
        // a module declaration or import, which another import of the namespace may bind again), the imports.
        let mut declared: Vec<&str> = Vec::new();
        let mut prefixes: Vec<(&str, Option<&str>)> = Vec::new();
        let mut outputs: Vec<(String, String)> = Vec::new();
        let mut imports: Vec<(String, &[String], Place)> = Vec::new();
        let start = Place { line: 1, column: 1 };
        if let Some((prefix, target)) = &module.library {
            if target.is_empty() {
                return Err(XPathError::at("XQST0088", "a module's target namespace cannot be empty", start));
            }
            if matches!(prefix.as_str(), "xml" | "xmlns") {
                return Err(XPathError::at("XQST0070", format!("the prefix {prefix} may not be bound to {target}"), start));
            }
            prefixes.push((prefix, Some(target)));
            sc.namespaces.insert(prefix.clone(), target.clone());
        }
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
                    if prefixes.iter().any(|(p, _)| p == prefix) {
                        return Err(XPathError::at("XQST0033", format!("the prefix {prefix} is declared twice"), place));
                    }
                    prefixes.push((prefix, None));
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
                DeclKind::ImportModule { prefix, uri, locations } => {
                    if uri.is_empty() {
                        return Err(XPathError::at("XQST0088", "a module import's namespace cannot be empty", place));
                    }
                    if let Some(prefix) = prefix {
                        if matches!(prefix.as_str(), "xml" | "xmlns") {
                            return Err(XPathError::at("XQST0070", format!("the prefix {prefix} may not be bound to {uri}"), place));
                        }
                        if prefixes.iter().any(|(p, u)| p == prefix && *u != Some(uri.as_str())) {
                            return Err(XPathError::at("XQST0033", format!("the prefix {prefix} is declared twice"), place));
                        }
                        prefixes.push((prefix, Some(uri)));
                        sc.namespaces.insert(prefix.clone(), uri.clone());
                    }
                    if imports.iter().any(|(u, ..)| u == uri) {
                        return Err(XPathError::at("XQST0047", format!("the namespace {uri} is imported twice"), place));
                    }
                    imports.push((uri.clone(), locations, place));
                }
                // A library module declares only the context item's type (section 4.17).
                DeclKind::ContextItem { value: Some(_), .. } if module.library.is_some() => {
                    return Err(XPathError::at("XQST0113", "a library module cannot give the context item a value", place));
                }
                // Each option is checked for its name (unprefixed: in XQuery's namespace); an output declaration
                // names a serialization parameter once (section 4.19). compile_xquery makes them the query's
                // serialization parameters.
                DeclKind::DeclareOption { name, value } => {
                    if resolve_uri(name, &sc, XQUERY_NAMESPACE, place)? != OUTPUT_NAMESPACE {
                        continue;
                    }
                    if module.library.is_some() {
                        return Err(XPathError::at("XQST0108", format!("{name}: a library module has no output declarations"), place));
                    }
                    if !SERIALIZATION_PARAMETERS.contains(&name.local.as_str()) {
                        return Err(XPathError::at("XQST0109", format!("{name} is not a serialization parameter of XQuery"), place));
                    }
                    if outputs.iter().any(|(n, _)| *n == name.local) {
                        return Err(XPathError::at("XQST0110", format!("{name} is declared twice"), place));
                    }
                    outputs.push((name.local.clone(), value.clone()));
                }
                // Without schema types, strip and preserve build the same nodes; ordered and unordered give one
                // order.
                _ => {}
            }
        }
        sc.decimal_formats = decimal_formats(&module.prolog, &sc)?;
        let imports: Vec<(String, Vec<String>, Place)> = imports.into_iter().map(|(u, l, p)| (u, l.to_vec(), p)).collect();
        let base = sc.base_uri.clone();
        let target = module.library.as_ref().map(|(_, t)| t.clone());
        let names = imports.iter().map(|(u, ..)| u.clone()).collect();
        self.units.push(Unit { module, sc, settings, target, imports: names, outputs, functions: Vec::new(), variables: Vec::new() });
        for (uri, hints, place) in &imports {
            self.import(uri, hints, &base, *place)?;
        }
        Ok(())
    }

    /// Builds the modules' prolog: context is the initial context item of a module fn:load-xquery-module loads.
    pub(crate) fn build(&mut self, externals: &Externals<'_>, context: Option<Option<Item>>) -> Result<Built, XPathError> {
        let count = |f: fn(&DeclKind) -> bool| self.units.iter().flat_map(|u| &u.module.prolog).filter(|d| f(&d.kind)).count();
        let prolog = Arc::new(Prolog::new(count(|k| matches!(k, DeclKind::Variable { .. })), count(|k| matches!(k, DeclKind::Function { .. })), context));
        let weak = Arc::downgrade(&prolog);
        self.declare(&weak)?;
        let globals = self.link()?;
        let mut built = Built { prolog, globals, used_externals: BTreeSet::new(), context_item: None, context_types: Vec::new() };
        self.compile_variables(&mut built, externals, &weak)?;
        self.compile_functions(&mut built, &weak)?;
        Ok(built)
    }

    /// Names every module's functions and global variables, in the order declared.
    fn declare(&mut self, weak: &Weak<Prolog>) -> Result<(), XPathError> {
        for u in 0..self.units.len() {
            let unit = &self.units[u];
            let sc = &unit.sc;
            let mut functions = Vec::new();
            let mut variables = Vec::new();
            for (d, decl) in unit.module.prolog.iter().enumerate() {
                let place = at(decl);
                match &decl.kind {
                    DeclKind::Function { annotations, name, function, external } => {
                        let uri = resolve_uri(name, sc, &sc.default_function_namespace, place)?;
                        if uri.is_empty() {
                            return Err(XPathError::at("XQST0060", format!("the function {name} is in no namespace"), place));
                        }
                        if RESERVED.contains(&uri.as_str()) {
                            return Err(XPathError::at("XQST0045", format!("the function {name} is in a reserved namespace"), place));
                        }
                        if unit.target.as_ref().is_some_and(|t| *t != uri) {
                            return Err(XPathError::at("XQST0048", format!("the function {name} is not in the module's namespace"), place));
                        }
                        let private = check_annotations(annotations, sc, "XQST0106")?;
                        if *external {
                            return Err(XPathError::at("XPST0017", format!("there is no external function {name}"), place));
                        }
                        let params_ast = &function.children[..function.children.len() - 1];
                        let mut params = Vec::with_capacity(params_ast.len());
                        let mut seen: Vec<(String, &str)> = Vec::new();
                        for p in params_ast {
                            let p_uri = resolve_uri(&p.name, sc, "", place_of(p))?;
                            if seen.iter().any(|(u, l)| *u == p_uri && *l == p.name.local) {
                                return Err(static_error("XQST0039", format!("the function {name} has two parameters named ${}", p.name), p));
                            }
                            seen.push((p_uri, &p.name.local));
                            params.push(match &p.seq_type {
                                Some(t) => resolve_sequence_type(t, sc, place_of(p))?,
                                None => super::any_sequence(),
                            });
                        }
                        if functions.iter().any(|&f: &usize| self.functions[f].def.uri == uri && self.functions[f].def.local == name.local && self.functions[f].def.params.len() == params.len()) {
                            return Err(XPathError::at("XQST0034", format!("the function {name}#{} is declared twice", params.len()), place));
                        }
                        let result = match &function.seq_type {
                            Some(t) => resolve_sequence_type(t, sc, place)?,
                            None => super::any_sequence(),
                        };
                        let implementation = declared_function(weak.clone(), self.functions.len(), result.clone());
                        let def = Arc::new(FunctionDef { uri, local: name.local.clone(), params, result, variadic: false, implementation: Box::new(implementation) });
                        functions.push(self.functions.len());
                        self.functions.push(Function { def, private, unit: u, decl: d });
                    }
                    DeclKind::Variable { annotations, name, seq_type, external, .. } => {
                        let private = check_annotations(annotations, sc, "XQST0116")?;
                        let uri = resolve_uri(name, sc, "", place)?;
                        if RESERVED.contains(&uri.as_str()) {
                            return Err(XPathError::at("XQST0045", format!("the variable ${name} is in a reserved namespace"), place));
                        }
                        if unit.target.as_ref().is_some_and(|t| *t != uri) {
                            return Err(XPathError::at("XQST0048", format!("the variable ${name} is not in the module's namespace"), place));
                        }
                        if variables.iter().any(|&v: &usize| self.variables[v].uri == uri && self.variables[v].local == name.local) {
                            return Err(XPathError::at("XQST0049", format!("the variable ${name} is declared twice"), place));
                        }
                        let ty = seq_type.as_ref().map(|t| resolve_sequence_type(t, sc, place)).transpose()?;
                        variables.push(self.variables.len());
                        self.variables.push(Variable { uri, local: name.local.clone(), private, ty, external: *external, unit: u, decl: d });
                    }
                    _ => {}
                }
            }
            self.units[u].functions = functions;
            self.units[u].variables = variables;
        }
        Ok(())
    }

    /// Gives each module the functions it sees in its static context, and returns the global variables it sees:
    /// its own, and the public ones of every module whose namespace it imports (XQST0034, XQST0049 for two of one
    /// name).
    fn link(&mut self) -> Result<Vec<Vec<GlobalName>>, XPathError> {
        let mut all = Vec::with_capacity(self.units.len());
        for u in 0..self.units.len() {
            let unit = &self.units[u];
            let mut functions = unit.functions.clone();
            let mut variables = unit.variables.clone();
            for ns in &unit.imports {
                for (v, other) in self.units.iter().enumerate() {
                    if v != u && other.target.as_ref() == Some(ns) {
                        functions.extend(other.functions.iter().filter(|&&f| !self.functions[f].private));
                        variables.extend(other.variables.iter().filter(|&&x| !self.variables[x].private));
                    }
                }
            }
            let start = Place { line: 1, column: 1 };
            let mut library = unit.sc.functions.as_deref().unwrap_or_else(|| core_functions()).clone();
            for (i, &f) in functions.iter().enumerate() {
                let def = &self.functions[f].def;
                if functions[..i].iter().map(|&g| &self.functions[g].def).any(|o| o.uri == def.uri && o.local == def.local && o.params.len() == def.params.len()) {
                    return Err(XPathError::at("XQST0034", format!("two functions Q{{{}}}{}#{} are declared or imported", def.uri, def.local, def.params.len()), start));
                }
                library.add_shared(def.clone());
            }
            let mut globals: Vec<GlobalName> = Vec::with_capacity(variables.len());
            for &x in &variables {
                let var = &self.variables[x];
                if globals.iter().any(|(u, l, _)| *u == var.uri && *l == var.local) {
                    return Err(XPathError::at("XQST0049", format!("two variables $Q{{{}}}{} are declared or imported", var.uri, var.local), start));
                }
                globals.push((var.uri.clone(), var.local.clone(), x as u32));
            }
            self.units[u].sc.functions = Some(Arc::new(library));
            all.push(globals);
        }
        Ok(all)
    }

    /// The global variables, each initializer seeing every other variable its module sees (section 4.16); the
    /// context item declarations.
    fn compile_variables(&self, built: &mut Built, externals: &Externals<'_>, weak: &Weak<Prolog>) -> Result<(), XPathError> {
        for (index, var) in self.variables.iter().enumerate() {
            let unit = &self.units[var.unit];
            let decl = &unit.module.prolog[var.decl];
            let DeclKind::Variable { name, value, external, .. } = &decl.kind else {
                continue;
            };
            let place = at(decl);
            let others: Vec<GlobalName> = built.globals[var.unit].iter().filter(|g| g.2 as usize != index).cloned().collect();
            let mut compiler = Compiler::for_query(&unit.sc, &unit.settings, &others, weak);
            let given: Option<ExprPtr> = match externals {
                _ if !*external => None,
                Externals::Host => self.host.variables.iter().position(|v| v.local == var.local && v.uri == var.uri).map(|i| {
                    compiler.used_externals.insert(i);
                    make_external_variable(i, place)
                }),
                Externals::Given(values) => values.iter().find(|(u, l, _)| *u == var.uri && *l == var.local).map(|(.., v)| make_value(v.clone(), place)),
            };
            let value = match (given, value) {
                (Some(given), _) => given,
                (_, Some(v)) => compiler.compile(v)?,
                _ => make_raise(XPathError::new("XPDY0002", format!("the external variable ${name} has no value")), place),
            };
            let global = Global { name: name.to_string(), value, slot_count: compiler.frames[0].slot_count, ty: var.ty.clone() };
            built.used_externals.extend(std::mem::take(&mut compiler.used_externals));
            let _ = built.prolog.variables[index].set(global);
        }
        for (u, unit) in self.units.iter().enumerate() {
            for decl in &unit.module.prolog {
                let DeclKind::ContextItem { item_type, value, external } = &decl.kind else {
                    continue;
                };
                let place = at(decl);
                if let Some(t) = item_type {
                    built.context_types.push(resolve_sequence_type(t, &unit.sc, place)?);
                }
                if u == 0 && unit.target.is_none() {
                    let mut compiler = Compiler::for_query(&unit.sc, &unit.settings, &built.globals[u], weak);
                    let value = value.as_ref().map(|v| compiler.compile(v)).transpose()?;
                    built.used_externals.extend(std::mem::take(&mut compiler.used_externals));
                    built.context_item = Some((value, *external));
                }
            }
        }
        Ok(())
    }

    /// The functions' bodies, each with every global variable its module sees in scope.
    fn compile_functions(&self, built: &mut Built, weak: &Weak<Prolog>) -> Result<(), XPathError> {
        for (index, f) in self.functions.iter().enumerate() {
            let unit = &self.units[f.unit];
            let DeclKind::Function { function, .. } = &unit.module.prolog[f.decl].kind else {
                continue;
            };
            let arity = f.def.params.len();
            let mut compiler = Compiler::for_query(&unit.sc, &unit.settings, &built.globals[f.unit], weak);
            for p in &function.children[..arity] {
                let uri = resolve_uri(&p.name, &unit.sc, "", place_of(p))?;
                compiler.bind(uri, p.name.local.clone());
            }
            let expr = compiler.compile(&function.children[arity])?;
            built.used_externals.extend(std::mem::take(&mut compiler.used_externals));
            let _ = built.prolog.functions[index].set(InlineBody { expr, slot_count: compiler.frames[0].slot_count, param_count: arity as u32 });
        }
        Ok(())
    }

    /// The public functions and global variables of the modules whose target namespace is ns: the variables by
    /// index in the prolog, the functions with their definitions.
    pub(crate) fn exported(&self, ns: &str) -> (Vec<usize>, Vec<(Arc<FunctionDef>, usize)>) {
        let units = || self.units.iter().filter(|u| u.target.as_deref() == Some(ns));
        let variables = units().flat_map(|u| u.variables.iter().copied()).filter(|&v| !self.variables[v].private).collect();
        let functions = units().flat_map(|u| u.functions.iter().copied()).filter(|&f| !self.functions[f].private).map(|f| (self.functions[f].def.clone(), f)).collect();
        (variables, functions)
    }
}

/// Parses text as an XQuery 3.1 main module and compiles it against sc, as its prolog changes sc, with the library
/// modules it imports, read through resources: XPathError for a query that is not right.
pub fn compile_xquery(text: &str, sc: &StaticContext, resources: &Resources) -> Result<Arc<CompiledXPath>, XPathError> {
    let module = parse_xquery(text)?;
    let start = Place { line: 1, column: 1 };
    if module.library.is_some() {
        return Err(XPathError::at("XPST0003", "a library module is not a query: it has no query body", start));
    }
    if module.body.is_none() {
        return Err(XPathError::at("XPST0003", "a main module needs a query body", start));
    }
    let mut main = sc.clone();
    main.namespaces.insert("local".into(), LOCAL_NAMESPACE.into());
    let mut query = Query::new(sc, resources);
    query.add(module, main)?;
    let mut built = query.build(&Externals::Host, None)?;
    let unit = &query.units[0];
    let Some(body) = &unit.module.body else {
        return Err(XPathError::at("XPST0003", "a main module needs a query body", start));
    };
    let weak = Arc::downgrade(&built.prolog);
    let mut compiler = Compiler::for_query(&unit.sc, &unit.settings, &built.globals[0], &weak);
    let root = compiler.compile(body)?;
    built.used_externals.extend(std::mem::take(&mut compiler.used_externals));
    let slot_count = compiler.frames[0].slot_count;
    let (default, external) = built.context_item.take().unwrap_or((None, true));
    let root = make_query_body(default, built.context_types, external, root, built.prolog, place_of(body));
    let output = Some(crate::xquery::output::output_params(&unit.outputs, &unit.sc, resources)?);
    Ok(Arc::new(CompiledXPath { root, slot_count, external_count: sc.variables.len(), used_externals: built.used_externals.into_iter().collect(), output }))
}
