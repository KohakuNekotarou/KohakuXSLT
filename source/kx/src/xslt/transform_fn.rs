//! The transformations fn:transform asks for (F&O 3.1 section 16.3.2): the options read, the stylesheet compiled,
//! the transformation run in the caller's dynamic context, and its results made the map the function returns.
//! Nothing is written anywhere: a secondary result is an entry of the map.
//!
//! This is an XSLT 3.0 processor, so the options are read as the section says for one. Its table, and what is made
//! of each option here:
//!
//! | option                  | type                                    | here                                           |
//! | base-output-uri         | xs:string                               | resolved against the call's static base URI;   |
//! |                         |                                         | without it the stylesheet's base URI is what a |
//! |                         |                                         | secondary result's href is resolved against    |
//! | cache                   | xs:boolean                              | no effect: no stylesheet is kept               |
//! | delivery-format         | xs:string                               | document, serialized or raw; else FOXT0002     |
//! | enable-assertions       | xs:boolean                              | false by default                               |
//! | enable-messages         | xs:boolean                              | true by default; false: none is evaluated      |
//! | enable-trace            | xs:boolean                              | true by default; false: fn:trace writes none   |
//! | function-params         | array(item()*)                          | needed with initial-function (FOXT0002)        |
//! | global-context-item     | item()                                  | by default the root of source-node's tree      |
//! | initial-function        | xs:QName                                |                                                |
//! | initial-match-selection | item()*                                 | not with source-node (FOXT0002)                |
//! | initial-mode            | xs:QName                                | not with initial-template (FOXT0002)           |
//! | initial-template        | xs:QName                                | by default xsl:initial-template                |
//! | package-name            | xs:string                               | one of the host's packages (TransformFn)       |
//! | package-location        | xs:string                               | as stylesheet-location                         |
//! | package-node            | node()                                  | as stylesheet-node                             |
//! | package-text            | xs:string                               | as stylesheet-text                             |
//! | package-version         | xs:string                               | a range of versions; "*" by default            |
//! | post-process            | function(xs:string, item()*) as item()* | called with each result's key and value        |
//! | requested-properties    | map(xs:QName, xs:anyAtomicType)         | each must be what system-property says, else   |
//! |                         |                                         | FOXT0001; xsl:version is not looked at         |
//! | serialization-params    | map(xs:anyAtomicType, item()*)          | over the principal result's output definition  |
//! | source-node             | node()                                  |                                                |
//! | static-params           | map(xs:QName, item()*)                  |                                                |
//! | stylesheet-base-uri     | xs:string                               | the stylesheet's base URI when it is supplied  |
//! | stylesheet-location     | xs:string                               | read as xsl:include reads a module (FOXT0002   |
//! |                         |                                         | when it cannot be); the stylesheet's base URI  |
//! | stylesheet-node         | node()                                  | a document node or an element node             |
//! | stylesheet-params       | map(xs:QName, item()*)                  |                                                |
//! | stylesheet-text         | xs:string                               | parsed; no external entity is read             |
//! | template-params         | map(xs:QName, item()*)                  |                                                |
//! | tunnel-params           | map(xs:QName, item()*)                  |                                                |
//! | vendor-options          | map(xs:QName, item()*)                  | none is defined: not looked at                 |
//! | xslt-version            | xs:decimal                              | above 3.0: FOXT0001                            |
//!
//! An option of the wrong type is XPTY0004 (the option parameter conventions, section 1.5), except that a key that
//! is no xs:QName in a map of values by name is FOXT0002. How the transformation is entered is the first of these
//! that applies: initial-function, initial-template, source-node or initial-match-selection (templates are
//! applied), else the template named xsl:initial-template. An error of the stylesheet or of the transformation keeps
//! its code; a stylesheet text that is not well-formed XML has none, and is FOXT0003.
//!
//! The map has an entry for the principal result under the base output URI, or under "output" when there is none,
//! and one for each secondary result under its absolute URI (FOXT0002 when it has none: there is neither a base
//! output URI nor a base URI of the stylesheet to resolve its href against). A principal result that is empty has no entry when the transformation made
//! secondary results and did not make the principal one with xsl:result-document: XSLT 3.0 section 2.3.6.2 asks
//! this of an interface that also serves earlier versions of XSLT, as this function does.
//!
//! A function item among the values given to the transformation, or among its results, belongs to the transformation
//! it came from: it is made one that is called with that transformation's state (function_item::homed).

use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{CompileOptions, child_nodes, compile_within};
use super::embedded::stylesheet_module_at;
use super::eval::{Initial, Transformer};
use super::functions::{SYSTEM_PROPERTIES, state};
use super::package_version::VersionRange;
use super::packages::{PackageSource, entries};
use crate::core::error::XPathError;
use crate::core::uri::{is_absolute, resolve_reference};
use crate::tree::{Document, NodeKind, NodeRef, parse_document};
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence, string_value};
use crate::xdm::map::MapItem;
use crate::xdm::types::Type;
use crate::xml::ParseOptions;
use crate::xpath::context::{DynamicContext, TransformHost};
use crate::xpath::expr_path::root_of;
use crate::xpath::fn_doc::node_base_uri;
use crate::xpath::fn_serialize::parameters_over;
use crate::xpath::function_item::{call_function, homed};
use crate::xpath::functions::signature_type;
use crate::xpath::options::{boolean_option, function_option, option_value, string_option};
use crate::xpath::sequence_types::coerce_argument;

/// The version of XSLT this processor implements.
const XSLT_VERSION: f64 = 3.0;

/// The options that supply the stylesheet: exactly one of them must be there.
const STYLESHEET_OPTIONS: [&str; 7] = ["stylesheet-location", "stylesheet-node", "stylesheet-text", "package-location", "package-node", "package-text", "package-name"];

/// The host of fn:transform that runs the transformations with this processor (DynamicContext::transform_host). A
/// transformation has one with no packages unless the dynamic context brings its own (Transformer::allow_transform).
#[derive(Clone)]
pub struct TransformFn {
    /// The packages package-name may name, and xsl:use-package in the stylesheets the function loads.
    pub packages: Vec<PackageSource>,
    /// Whether the stylesheets the function loads have xsl:evaluate (CompileOptions::dynamic_evaluation).
    pub dynamic_evaluation: bool,
    /// Whether the stylesheets the function loads run constructs declared streamable that are not guaranteed
    /// streamable without streaming (CompileOptions::allow_unstreamable).
    pub allow_unstreamable: bool,
}

impl Default for TransformFn {
    fn default() -> Self {
        Self { packages: Vec::new(), dynamic_evaluation: true, allow_unstreamable: false }
    }
}

/// How the results are delivered: as each was built (a tree, or the raw result where build-tree="no"), or as
/// delivery-format says.
#[derive(Clone, Copy, PartialEq)]
enum Delivery {
    AsBuilt,
    Document,
    Serialized,
    Raw,
}

fn bad_options(message: impl Into<String>) -> XPathError {
    XPathError::new("FOXT0002", message)
}

/// The option name converted to ty (as XPath writes the type); None when there is no such entry.
fn value(options: &MapItem, name: &str, ty: &str) -> Result<Option<Sequence>, XPathError> {
    option_value(options, name, &signature_type(ty))
}

/// The one item of the option name, of type ty.
fn item(options: &MapItem, name: &str, ty: &str) -> Result<Option<Item>, XPathError> {
    Ok(value(options, name, ty)?.and_then(|v| v.into_iter().next()))
}

fn qname(options: &MapItem, name: &str) -> Result<Option<QNameValue>, XPathError> {
    Ok(match item(options, name, "xs:QName")? {
        Some(Item::Atomic(a)) => a.as_qname().cloned(),
        _ => None,
    })
}

fn node(options: &MapItem, name: &str) -> Result<Option<NodeRef>, XPathError> {
    Ok(match item(options, name, "node()")? {
        Some(Item::Node(n)) => Some(n),
        _ => None,
    })
}

/// The option name, a map of values by name: its entries (none when the option is not there). FOXT0002 for a key
/// that is no xs:QName.
fn named(options: &MapItem, name: &str) -> Result<Vec<(QNameValue, Sequence)>, XPathError> {
    let Some(Item::Map(map)) = item(options, name, "map(*)")? else {
        return Ok(Vec::new());
    };
    map.entries()
        .map(|(key, value)| match key.as_qname() {
            Some(q) if key.ty() == Type::QName => Ok((q.clone(), value.clone())),
            _ => Err(bad_options(format!("{name}: the key {} is an xs:{}, not an xs:QName", key.as_str().unwrap_or_default(), key.ty().local_name()))),
        })
        .collect()
}

/// reference resolved against the static base URI of the call; as it is when it is absolute, or there is no base.
fn resolved(reference: &str, static_base: &str) -> String {
    if is_absolute(reference) {
        return reference.to_owned();
    }
    resolve_reference(reference, static_base).unwrap_or_else(|| reference.to_owned())
}

/// The document a stylesheet node stands for: a document node's own; an element's that is the first element of its
/// document, that document; another element's, a document of its own, as an embedded stylesheet module is.
fn module_of(node: &NodeRef, option: &str) -> Result<Arc<Document>, XPathError> {
    let doc = &node.doc;
    match node.kind() {
        NodeKind::Document => Ok(doc.clone()),
        NodeKind::Element if node.is_tree_node() => {
            if doc.kind_of(0) == NodeKind::Document && child_nodes(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element) == Some(node.index) {
                return Ok(doc.clone());
            }
            let base = match node.parent() {
                Some(parent) => node_base_uri(&parent, &mut || Ok(()))?.unwrap_or_default(),
                None => doc.base_uri().to_owned(),
            };
            Ok(Arc::new(doc.subtree(node.index, &base)))
        }
        _ => Err(bad_options(format!("{option} is neither a document node nor an element node"))),
    }
}

/// The version the outermost element of a stylesheet document gives: its version attribute, or xsl:version on a
/// literal result element; None when it has none that is a number.
fn declared_version(doc: &Document) -> Option<f64> {
    let root = child_nodes(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element)?;
    let wanted = if doc.names().uri(doc.name_of(root).fp) == XSLT_NAMESPACE { "" } else { XSLT_NAMESPACE };
    let first = doc.first_attribute_of(root);
    let version = (first..first + doc.attribute_count_of(root)).find(|&a| {
        let name = doc.attribute_name(a);
        doc.names().uri(name.fp) == wanted && doc.names().local(name.fp) == "version"
    })?;
    doc.attribute_value(version).trim().parse().ok()
}

impl TransformFn {
    /// The stylesheet the options supply, and the base URI it is compiled with ("": its document's):
    /// stylesheet-base-uri when that is supplied, else the location it was read from, or what its package's source
    /// gives.
    fn stylesheet(&self, options: &MapItem, static_base: &str, dc: &mut DynamicContext) -> Result<(Arc<Document>, String), XPathError> {
        let given: Vec<&str> = STYLESHEET_OPTIONS.iter().copied().filter(|name| options.contains(&Atomic::string(*name))).collect();
        let [option] = given.as_slice() else {
            return Err(bad_options(if given.is_empty() { "no stylesheet is supplied: one of stylesheet-location, stylesheet-node, stylesheet-text, package-location, package-node, package-text and package-name is needed".to_owned() } else { format!("{} are supplied: a stylesheet is supplied by one option only", given.join(" and ")) }));
        };
        let given_base = string_option(options, "stylesheet-base-uri")?.map(|uri| resolved(&uri, static_base));
        let (doc, own_base) = match *option {
            "stylesheet-location" | "package-location" => {
                let location = resolved(&string_option(options, option)?.unwrap_or_default(), static_base);
                let doc = stylesheet_module_at(&location, static_base, &dc.resources).map_err(|e| bad_options(format!("{option}: {}", e.message)))?;
                // An embedded module has the base URI its element had.
                let base = if location.contains('#') { String::new() } else { location };
                (doc, base)
            }
            "stylesheet-node" | "package-node" => match node(options, option)? {
                Some(n) => (module_of(&n, option)?, String::new()),
                None => return Err(bad_options(format!("{option} is not a node"))),
            },
            "stylesheet-text" | "package-text" => {
                let text = string_option(options, option)?.unwrap_or_default();
                let parsed = parse_document(text.as_bytes(), &ParseOptions { base_uri: given_base.clone().unwrap_or_default(), element_lines: true, stop: dc.stop_hook(), ..ParseOptions::default() });
                let parsed = match parsed {
                    Ok(doc) => doc,
                    Err(e) => {
                        dc.check_stopped()?;
                        return Err(XPathError::new("FOXT0003", format!("{option} is not a well-formed XML document: {}", e.describe())));
                    }
                };
                (parsed, String::new())
            }
            _ => self.package(options)?,
        };
        Ok((doc, given_base.unwrap_or(own_base)))
    }

    /// The package package-name names, of the highest version package-version allows (any by default), with the
    /// base URI its source gives. FOXT0002 when the host has none.
    fn package(&self, options: &MapItem) -> Result<(Arc<Document>, String), XPathError> {
        let name = string_option(options, "package-name")?.unwrap_or_default();
        let versions = string_option(options, "package-version")?.unwrap_or_else(|| "*".to_owned());
        let Some(range) = VersionRange::parse(&versions) else {
            return Err(bad_options(format!("package-version: \"{versions}\" is no range of package versions")));
        };
        let known = entries(&self.packages);
        let mut best: Option<usize> = None;
        for (i, entry) in known.iter().enumerate() {
            if entry.name == name && range.matches(&entry.version) && best.is_none_or(|b| entry.version > known[b].version) {
                best = Some(i);
            }
        }
        match best {
            Some(b) => Ok((known[b].source.doc.clone(), known[b].source.base_uri.clone())),
            None => Err(bad_options(format!("package-name: there is no package named {name} of a version in the range {versions}"))),
        }
    }

    /// What system-property gives for the property local of the XSLT namespace in the stylesheets loaded here.
    fn property(&self, local: &str) -> &'static str {
        if local == "supports-dynamic-evaluation" && !self.dynamic_evaluation {
            return "no";
        }
        SYSTEM_PROPERTIES.iter().find(|(name, _)| *name == local).map_or("", |(_, value)| value)
    }

    /// FOXT0001 unless this processor is one of the requested XSLT version or a later one, with each of the
    /// requested properties as it is requested (true and false are yes and no).
    fn suitable(&self, options: &MapItem, doc: &Document) -> Result<(), XPathError> {
        let requested = match item(options, "xslt-version", "xs:decimal")? {
            Some(version) => string_value(&version)?.parse().ok(),
            None => declared_version(doc),
        };
        if let Some(version) = requested.filter(|v: &f64| *v > XSLT_VERSION) {
            return Err(XPathError::new("FOXT0001", format!("XSLT {version} is requested, and this processor implements XSLT 3.0")));
        }
        let atomic = signature_type("xs:anyAtomicType");
        for (name, wanted) in named(options, "requested-properties")? {
            if name.uri == XSLT_NAMESPACE && name.local == "version" {
                continue;
            }
            let wanted = match coerce_argument(wanted, &atomic)?.first() {
                Some(Item::Atomic(a)) if a.ty() == Type::Boolean => if a.as_bool() == Some(true) { "yes".to_owned() } else { "no".to_owned() },
                Some(other) => string_value(other)?,
                None => String::new(),
            };
            let has = if name.uri == XSLT_NAMESPACE { self.property(&name.local) } else { "" };
            if wanted != has {
                return Err(XPathError::new("FOXT0001", format!("the property Q{{{}}}{} is requested to be \"{wanted}\", and here it is \"{has}\"", name.uri, name.local)));
            }
        }
        Ok(())
    }
}

/// An error of a stylesheet that has no URI to be named by - one given as text, or as a node of a tree that has
/// none: its line goes into the message, and its place is left to the instruction that called fn:transform, which
/// is in a module that can be opened.
fn unnamed_place(mut e: XPathError) -> XPathError {
    if let Some(place) = e.source.take_if(|place| place.module.is_empty()) {
        let within = if e.line == 0 { String::new() } else { format!(", {}:{} in the expression", e.line, e.column) };
        e.message = format!("{} (line {} of the stylesheet given to fn:transform{within})", e.message, place.line);
        (e.line, e.column) = (0, 0);
    }
    e
}

impl TransformHost for TransformFn {
    fn transform(&self, options: &MapItem, static_base: &str, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
        let (doc, base_uri) = self.stylesheet(options, static_base, dc)?;
        self.suitable(options, &doc)?;
        boolean_option(options, "cache")?;
        item(options, "vendor-options", "map(*)")?;
        let delivery = match string_option(options, "delivery-format")?.as_deref() {
            None => Delivery::AsBuilt,
            Some("document") => Delivery::Document,
            Some("serialized") => Delivery::Serialized,
            Some("raw") => Delivery::Raw,
            Some(other) => return Err(bad_options(format!("delivery-format: \"{other}\" is not document, serialized or raw"))),
        };
        let post_process = function_option(options, "post-process", "function(xs:string, item()*) as item()*")?;
        let serialization = item(options, "serialization-params", "map(*)")?;
        let base_output_uri = string_option(options, "base-output-uri")?.map(|uri| resolved(&uri, static_base));

        // How the transformation is entered.
        let source = node(options, "source-node")?;
        let selection = value(options, "initial-match-selection", "item()*")?;
        if source.is_some() && selection.is_some() {
            return Err(bad_options("source-node and initial-match-selection are both supplied"));
        }
        let mode = qname(options, "initial-mode")?;
        let initial = if let Some(name) = qname(options, "initial-function")? {
            let Some(Item::Array(arguments)) = item(options, "function-params", "array(*)")? else {
                return Err(bad_options("initial-function is supplied without function-params"));
            };
            Initial::Function { name, args: arguments.members().iter().map(|member| member.as_ref().clone()).collect() }
        } else if let Some(name) = qname(options, "initial-template")? {
            if mode.is_some() {
                return Err(bad_options("initial-template and initial-mode are both supplied"));
            }
            Initial::Template(name)
        } else if source.is_some() || selection.is_some() {
            let select = selection.or_else(|| source.clone().map(|n| vec![Item::Node(n)]));
            match mode {
                Some(m) if m.uri == XSLT_NAMESPACE && m.local == "unnamed" => Initial::Mode { unnamed: true, name: None, select },
                Some(m) if m.uri == XSLT_NAMESPACE && m.local == "default" => Initial::Mode { unnamed: false, name: None, select },
                name => Initial::Mode { unnamed: false, name, select },
            }
        } else {
            Initial::Template(QNameValue { prefix: "xsl".to_owned(), uri: XSLT_NAMESPACE.to_owned(), local: "initial-template".to_owned() })
        };

        // The functions among the values given are the caller's.
        let caller = dc.home();
        let given = |values: Vec<(QNameValue, Sequence)>| -> Result<Vec<(QNameValue, Sequence)>, XPathError> { values.into_iter().map(|(name, value)| Ok((name, homed(value, &caller)?))).collect() };
        let initial = match initial {
            Initial::Function { name, args } => Initial::Function { name, args: args.into_iter().map(|a| homed(a, &caller)).collect::<Result<_, _>>()? },
            Initial::Mode { unnamed, name, select } => Initial::Mode { unnamed, name, select: select.map(|s| homed(s, &caller)).transpose()? },
            other => other,
        };
        let options_of_it = CompileOptions { base_uri, resources: dc.resources.clone(), static_params: given(named(options, "static-params")?)?, packages: self.packages.clone(), dynamic_evaluation: self.dynamic_evaluation, allow_transform: true, limits: dc.limits.clone(), allow_unstreamable: self.allow_unstreamable };
        let compiled = compile_within(&doc, &options_of_it, Some(&*dc)).map_err(unnamed_place)?;
        let stylesheet_base = compiled.base_uri.clone();
        let mut transformer = Transformer::new(compiled);
        transformer.global_context_item = match item(options, "global-context-item", "item()")? {
            Some(item) => homed(vec![item], &caller)?.into_iter().next(),
            None => source.as_ref().map(|n| Item::Node(root_of(n))),
        };
        transformer.initial = initial;
        transformer.params = given(named(options, "stylesheet-params")?)?;
        transformer.initial_params = given(named(options, "template-params")?)?;
        transformer.initial_tunnel_params = given(named(options, "tunnel-params")?)?;
        transformer.assertions = boolean_option(options, "enable-assertions")?.unwrap_or(false);
        transformer.messages = boolean_option(options, "enable-messages")?.unwrap_or(true);
        transformer.base_output_uri = base_output_uri.clone().unwrap_or(stylesheet_base);
        match delivery {
            Delivery::Document => (transformer.build_tree, transformer.secondary_build_tree) = (true, Some(true)),
            Delivery::Raw => (transformer.build_tree, transformer.secondary_build_tree) = (false, Some(false)),
            Delivery::AsBuilt | Delivery::Serialized => {}
        }
        let tracing = boolean_option(options, "enable-trace")?.unwrap_or(true);

        // The transformation is an execution scope of its own in the caller's dynamic context.
        let scope = dc.set_aside_scope();
        let trace = if tracing { None } else { Some(dc.trace.take()) };
        let outcome = transformer.run_homed(dc, None);
        if let Some(trace) = trace {
            dc.trace = trace;
        }
        dc.restore_scope(scope);
        let (mut results, home) = outcome.map_err(unnamed_place)?;
        // Its messages are the calling transformation's, when a transformation called.
        if let Some(caller) = state(dc) {
            for message in std::mem::take(&mut results.messages) {
                caller.add_message(message);
            }
        }

        let mut delivered: Vec<(String, Sequence)> = Vec::new();
        let left_out = results.principal_format.is_none() && !results.secondary.is_empty() && results.principal.iter().all(|i| matches!(i, Item::Node(n) if n.kind() == NodeKind::Document && n.doc.first_child_of(n.index) == Document::NONE));
        let principal = match delivery {
            Delivery::Serialized => {
                let (mut format, explicit) = match &results.principal_format {
                    Some(format) => (format.clone(), true),
                    None => (transformer.output_format(), false),
                };
                if let Some(Item::Map(over)) = &serialization {
                    let (params, method) = parameters_over(over, &format.params)?;
                    format.params = params;
                    format.method_given = method.unwrap_or(format.method_given);
                }
                vec![Item::Atomic(Atomic::string(transformer.serialize_items(&results.principal, &format, explicit, dc)?))]
            }
            _ => homed(std::mem::take(&mut results.principal), &home)?,
        };
        if !left_out {
            delivered.push((base_output_uri.unwrap_or_else(|| "output".to_owned()), principal));
        }
        for secondary in &results.secondary {
            if !is_absolute(&secondary.uri) {
                return Err(bad_options(format!("the result document {} has no absolute URI: base-output-uri is needed, or a base URI of the stylesheet", secondary.uri)));
            }
            let value = if delivery == Delivery::Serialized { vec![Item::Atomic(Atomic::string(transformer.serialize_secondary(secondary, dc)?))] } else { homed(secondary.items.clone(), &home)? };
            delivered.push((secondary.uri.clone(), value));
        }
        let mut map = MapItem::new();
        for (key, value) in delivered {
            let value = match &post_process {
                Some(function) => call_function(function, vec![vec![Item::Atomic(Atomic::string(key.clone()))], value], dc)?,
                None => value,
            };
            map.insert(Atomic::string(key), value);
        }
        Ok(vec![Item::Map(Arc::new(map))])
    }
}
