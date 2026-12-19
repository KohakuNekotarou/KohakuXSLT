//! fn:serialize (F&O 3.1 section 14.9.1): the sequence serialized by kx::serialize, its parameters an
//! output:serialization-parameters element or a map. A map is read by the option parameter conventions (section
//! 1.5): the 21 parameters by their string names, each converted to the table's type (XPTY0004 when it does not
//! convert); other entries - other strings, and xs:QName keys (no implementation-defined parameter exists) - are not
//! looked at.

use std::sync::LazyLock;

use super::context::FN_NAMESPACE;
use super::functions::{CallContext, FunctionLibrary, define, signature_type, string_of};
use super::options::option_value;
use super::sequence_types::SeqTypeC;
use crate::core::error::XPathError;
use crate::serialize::params::{ExpandedName, Method, OUTPUT_NAMESPACE, PARAMETER_NAMES, is_encoding_name};
use crate::serialize::{SerializationParams, serialize_metered};
use crate::xdm::item::{Atomic, Item, Sequence, string_value};
use crate::xdm::map::MapItem;
use crate::xdm::types::Type;

type Args = [Sequence];

/// The required type of each parameter (F&O's table), as XPath writes it; union(xs:string, xs:QName)? is read as
/// xs:anyAtomicType? and checked after.
fn required_type(name: &str) -> &'static str {
    match name {
        "cdata-section-elements" | "suppress-indentation" => "xs:QName*",
        "doctype-public" | "doctype-system" | "encoding" | "item-separator" | "media-type" | "normalization-form" | "version" => "xs:string?",
        "html-version" => "xs:decimal?",
        "json-node-output-method" | "method" => "xs:anyAtomicType?",
        "use-character-maps" => "map(xs:string, xs:string)?",
        _ => "xs:boolean?",
    }
}

fn types() -> &'static [(&'static str, SeqTypeC)] {
    static TYPES: LazyLock<Vec<(&'static str, SeqTypeC)>> = LazyLock::new(|| PARAMETER_NAMES.iter().map(|&n| (n, signature_type(required_type(n)))).collect());
    &TYPES
}

fn atomic(value: &[Item]) -> Option<&Atomic> {
    match value.first() {
        Some(Item::Atomic(a)) => Some(a),
        _ => None,
    }
}

fn text(value: &[Item]) -> Result<String, XPathError> {
    match value.first() {
        Some(item) => string_value(item),
        None => Ok(String::new()),
    }
}

/// method and json-node-output-method: a string naming a method, or an xs:QName with a namespace (an
/// implementation-defined method: none exists, SEPM0016).
fn method_value(name: &str, value: &[Item], json_node: bool) -> Result<Method, XPathError> {
    let a = atomic(value).ok_or_else(|| XPathError::new("XPTY0004", format!("{name} must be a string or a QName")))?;
    if a.ty() == Type::QName {
        let q = a.as_qname().map(|q| q.uri.clone()).unwrap_or_default();
        if q.is_empty() {
            return Err(XPathError::new("XPTY0004", format!("{name}: a QName must have a namespace (the methods of this specification are strings)")));
        }
        return Err(XPathError::new("SEPM0016", format!("{name}: the method {} is not one this processor has", string_value(&value[0])?)));
    }
    if !(a.ty().is_subtype_of(Type::String) || a.ty() == Type::UntypedAtomic) {
        return Err(XPathError::new("XPTY0004", format!("{name} must be a string or a QName, not an xs:{}", a.ty().local_name())));
    }
    let s = a.as_str().unwrap_or_default();
    match Method::from_name(s).filter(|m| !json_node || matches!(m, Method::Xml | Method::Xhtml | Method::Html | Method::Text)) {
        Some(m) => Ok(m),
        None => Err(XPathError::new("SEPM0016", format!("{name}: \"{s}\" is not an output method"))),
    }
}

fn names(value: &[Item]) -> Vec<ExpandedName> {
    value.iter().filter_map(|i| atomic(std::slice::from_ref(i))?.as_qname()).map(|q| ExpandedName { uri: q.uri.clone(), local: q.local.clone() }).collect()
}

/// The parameters a map gives (the entries of the parameters' names; () is the default).
fn from_map(map: &MapItem) -> Result<SerializationParams, XPathError> {
    let mut p = SerializationParams::default();
    for (name, ty) in types() {
        let Some(value) = option_value(map, name, ty)? else {
            continue;
        };
        if value.is_empty() && !matches!(*name, "cdata-section-elements" | "suppress-indentation" | "standalone") {
            continue; // the default
        }
        let flag = || atomic(&value).and_then(Atomic::as_bool).unwrap_or(false);
        match *name {
            "allow-duplicate-names" => p.allow_duplicate_names = flag(),
            "byte-order-mark" => p.byte_order_mark = flag(),
            "cdata-section-elements" => p.cdata_section_elements = names(&value),
            "doctype-public" => p.doctype_public = Some(text(&value)?).filter(|s| !s.is_empty()),
            "doctype-system" => p.doctype_system = Some(text(&value)?).filter(|s| !s.is_empty()),
            "encoding" => {
                let e = text(&value)?;
                if !is_encoding_name(&e) {
                    return Err(XPathError::new("SEPM0016", format!("encoding: \"{e}\" is not an encoding name")));
                }
                p.encoding = e;
            }
            "escape-uri-attributes" => p.escape_uri_attributes = flag(),
            "html-version" => p.html_version = text(&value)?.parse::<f64>().ok(),
            "include-content-type" => p.include_content_type = flag(),
            "indent" => p.indent = flag(),
            "item-separator" => p.item_separator = Some(text(&value)?),
            "json-node-output-method" => p.json_node_output_method = method_value(name, &value, true)?,
            "media-type" => p.media_type = Some(text(&value)?),
            "method" => p.method = method_value(name, &value, false)?,
            "normalization-form" => p.normalization_form = text(&value)?,
            "omit-xml-declaration" => p.omit_xml_declaration = flag(),
            "standalone" => p.standalone = atomic(&value).and_then(Atomic::as_bool),
            "suppress-indentation" => p.suppress_indentation = names(&value),
            "undeclare-prefixes" => p.undeclare_prefixes = flag(),
            "use-character-maps" => {
                let Some(Item::Map(maps)) = value.first() else {
                    continue;
                };
                for (key, replacement) in maps.entries() {
                    let k = key.as_str().unwrap_or_default();
                    let mut chars = k.chars();
                    let (Some(c), None) = (chars.next(), chars.next()) else {
                        return Err(XPathError::new("SEPM0016", format!("use-character-maps: the key \"{k}\" is not one character")));
                    };
                    p.use_character_maps.push((c, text(replacement)?));
                }
            }
            _ => p.version = text(&value)?, // "version"
        }
    }
    Ok(p)
}

/// base with the parameters map gives over it (fn:transform's serialization-params, F&O 3.1 section 16.3.2): an
/// entry's value takes the place of base's - () is the parameter's default - and the parameters that list names or
/// characters (cdata-section-elements, suppress-indentation, use-character-maps) add theirs to base's, as an
/// xsl:output declaration of higher import precedence does; a parameter with no entry is base's. With it, whether
/// the map gives the method (None: it has no entry for it).
pub(crate) fn parameters_over(map: &MapItem, base: &SerializationParams) -> Result<(SerializationParams, Option<bool>), XPathError> {
    let given = from_map(map)?;
    let mut p = base.clone();
    let mut method = None;
    let added = |names: &mut Vec<ExpandedName>, more: Vec<ExpandedName>, cleared: bool| {
        if cleared {
            names.clear();
        }
        for name in more {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    };
    for name in PARAMETER_NAMES {
        let Some(value) = map.get(&Atomic::string(name)) else {
            continue;
        };
        match name {
            "allow-duplicate-names" => p.allow_duplicate_names = given.allow_duplicate_names,
            "byte-order-mark" => p.byte_order_mark = given.byte_order_mark,
            "cdata-section-elements" => added(&mut p.cdata_section_elements, given.cdata_section_elements.clone(), value.is_empty()),
            "doctype-public" => p.doctype_public = given.doctype_public.clone(),
            "doctype-system" => p.doctype_system = given.doctype_system.clone(),
            "encoding" => p.encoding = given.encoding.clone(),
            "escape-uri-attributes" => p.escape_uri_attributes = given.escape_uri_attributes,
            "html-version" => p.html_version = given.html_version,
            "include-content-type" => p.include_content_type = given.include_content_type,
            "indent" => p.indent = given.indent,
            "item-separator" => p.item_separator = given.item_separator.clone(),
            "json-node-output-method" => p.json_node_output_method = given.json_node_output_method,
            "media-type" => p.media_type = given.media_type.clone(),
            "method" => {
                p.method = given.method;
                method = Some(!value.is_empty());
            }
            "normalization-form" => p.normalization_form = given.normalization_form.clone(),
            "omit-xml-declaration" => p.omit_xml_declaration = given.omit_xml_declaration,
            "standalone" => p.standalone = given.standalone,
            "suppress-indentation" => added(&mut p.suppress_indentation, given.suppress_indentation.clone(), value.is_empty()),
            "undeclare-prefixes" => p.undeclare_prefixes = given.undeclare_prefixes,
            "use-character-maps" => {
                if value.is_empty() {
                    p.use_character_maps.clear();
                }
                for (c, replacement) in &given.use_character_maps {
                    p.use_character_maps.retain(|(had, _)| had != c);
                    p.use_character_maps.push((*c, replacement.clone()));
                }
            }
            _ => p.version = given.version.clone(), // "version"
        }
    }
    Ok((p, method))
}

/// The parameters $params gives: () the defaults, an output:serialization-parameters element, or a map;
/// XPTY0004 for anything else.
pub(crate) fn parameters(arg: Option<&Sequence>) -> Result<SerializationParams, XPathError> {
    match arg.and_then(|a| a.first()) {
        None => Ok(SerializationParams::default()),
        Some(Item::Map(map)) => from_map(map),
        Some(Item::Node(n)) if n.namespace_uri() == OUTPUT_NAMESPACE && n.local_name() == "serialization-parameters" && n.is_tree_node() => SerializationParams::from_element(n),
        Some(_) => Err(XPathError::new("XPTY0004", "the serialization parameters must be an output:serialization-parameters element or a map")),
    }
}

fn serialize_value(call: &mut CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let params = parameters(a.get(1))?;
    let meter = call.dynamic.meter();
    let text = serialize_metered(&a[0], &params, &mut || call.dynamic.tick(), &meter)?;
    Ok(string_of(text, Type::String))
}

pub fn register_serialize_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "serialize", &["item()*"], |call, a| serialize_value(call, a));
    define(lib, fn_, "serialize", &["item()*", "item()?"], |call, a| serialize_value(call, a));
}
