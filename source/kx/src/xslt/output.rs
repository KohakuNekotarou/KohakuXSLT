//! xsl:output (XSLT 3.0 section 26): the output definitions, the unnamed one read into SerializationParams (over
//! XSLT's defaults); XTSE0020 for a value an attribute does not take (XTSE1570 for method), XTSE0090 for an attribute
//! xsl:output does not have, XTSE1560 for declarations of one definition that disagree.

use super::compile::{Compiler, static_error, xslt_output_defaults};
use super::eval::OutputFormat;
use crate::core::error::XPathError;
use crate::serialize::SerializationParams;
use crate::serialize::params::PARAMETER_NAMES;
use crate::tree::Document;
use crate::xdm::item::QNameValue;

/// One xsl:output declaration: its import precedence, its module and element, and its attributes in no namespace (as
/// its shadow attributes make them).
pub(super) struct OutputDecl {
    pub(super) precedence: u32,
    pub(super) module: usize,
    pub(super) element: u32,
    pub(super) attributes: Vec<(String, String)>,
}

/// The attributes whose values the declarations of a definition put together instead of agreeing on (section 26).
const GATHERED: &[&str] = &["cdata-section-elements", "suppress-indentation", "use-character-maps"];

/// The attributes of xsl:output that are not serialization parameters.
const NOT_PARAMETERS: &[&str] =
    &["name", "default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "use-when", "xpath-default-namespace"];

/// A value as the declarations are compared by: past its whitespace, a boolean's spellings as one.
fn compared(value: &str) -> &str {
    match value.trim() {
        "yes" | "true" | "1" => "yes",
        "no" | "false" | "0" => "no",
        v => v,
    }
}

impl Compiler {
    /// The output definitions (section 26): the declarations of each name, and the unnamed ones. Each declaration is
    /// checked; within a definition an attribute takes the value of the declarations of the highest import
    /// precedence that give it (XTSE1560 when they give different values), and cdata-section-elements and
    /// suppress-indentation take the names of all of them. The unnamed definition is read into params (method_given:
    /// whether it gives a method); a named one waits for xsl:result-document. Some(the unnamed definition's
    /// build-tree) when it gives one.
    pub(super) fn output_definitions(&mut self, decls: &[OutputDecl], params: &mut SerializationParams, method_given: &mut bool, named: &mut Vec<(QNameValue, OutputFormat)>) -> Result<Option<bool>, XPathError> {
        let mut build_tree = None;
        let mut definitions: Vec<(Option<QNameValue>, Vec<&OutputDecl>)> = Vec::new();
        for d in decls {
            self.enter(d.module);
            read_output(&self.doc, d.element, &d.attributes, &mut xslt_output_defaults(), &mut false)?;
            let name = d.attributes.iter().find(|(n, _)| n == "name").map(|(_, v)| self.qname(d.element, v)).transpose()?;
            let same = |n: &Option<QNameValue>| match (n, &name) {
                (Some(a), Some(b)) => a.uri == b.uri && a.local == b.local,
                (None, None) => true,
                _ => false,
            };
            match definitions.iter_mut().find(|(n, _)| same(n)) {
                Some((_, members)) => members.push(d),
                None => definitions.push((name, vec![d])),
            }
        }
        for (name, members) in &definitions {
            // Each attribute's value: (attribute, declaration, precedence, whether another of that precedence differs).
            let mut chosen: Vec<(&str, &OutputDecl, &str, bool)> = Vec::new();
            for d in members {
                for (attribute, value) in &d.attributes {
                    if GATHERED.contains(&attribute.as_str()) || NOT_PARAMETERS.contains(&attribute.as_str()) {
                        continue;
                    }
                    match chosen.iter_mut().find(|c| c.0 == attribute) {
                        None => chosen.push((attribute, d, value, false)),
                        Some(c) if d.precedence > c.1.precedence => *c = (attribute, d, value, false),
                        Some(c) if d.precedence == c.1.precedence && compared(c.2) != compared(value) => c.3 = true,
                        Some(_) => {}
                    }
                }
            }
            if let Some(c) = chosen.iter().find(|c| c.3) {
                let which = name.as_ref().map_or_else(|| "the unnamed output definition".to_owned(), |n| format!("the output definition {}", n.local));
                return Err(static_error("XTSE1560", format!("two xsl:output declarations of {which} give {} different values", c.0)));
            }
            // A named definition is read into a format of its own, for xsl:result-document (section 25.1).
            let (mut own, mut own_method_given, mut own_build_tree) = (xslt_output_defaults(), false, None);
            let (params, method_given) = if name.is_some() { (&mut own, &mut own_method_given) } else { (&mut *params, &mut *method_given) };
            for (attribute, d, value, _) in &chosen {
                if *attribute == "build-tree" {
                    own_build_tree = Some(compared(value) == "yes");
                }
                self.enter(d.module);
                read_output(&self.doc, d.element, &[((*attribute).to_owned(), (*value).to_owned())], params, method_given)?;
            }
            let mut given: Vec<String> = chosen.iter().map(|c| c.0.to_owned()).collect();
            if let Some((_, d, href, _)) = chosen.iter().find(|c| c.0 == "parameter-document") {
                self.enter(d.module);
                given.extend(self.parameter_document(d.element, href, params, method_given)?);
            }
            // Without html-version, the html method takes the HTML version from version (section 26); with neither,
            // the implementation's default (5.0) stands.
            let gives = |a: &str| given.iter().any(|g| g == a);
            if params.method == crate::serialize::params::Method::Html && gives("version") && !gives("html-version") {
                params.html_version = None;
            }
            // The declarations' character maps in order of increasing import precedence (declaration order within
            // one), a later mapping winning; a parameter document's over them all.
            let from_document = std::mem::take(&mut params.use_character_maps);
            let mut gathered = members.clone();
            gathered.sort_by_key(|d| d.precedence);
            for d in gathered {
                for (attribute, value) in d.attributes.iter().filter(|(a, _)| GATHERED.contains(&a.as_str())) {
                    self.enter(d.module);
                    if attribute == "use-character-maps" {
                        let mappings = self.used_character_maps(d.element, value)?;
                        params.use_character_maps.extend(mappings);
                        continue;
                    }
                    let mut one = xslt_output_defaults();
                    read_output(&self.doc, d.element, &[(attribute.clone(), value.clone())], &mut one, &mut false)?;
                    params.cdata_section_elements.append(&mut one.cdata_section_elements);
                    params.suppress_indentation.append(&mut one.suppress_indentation);
                }
            }
            params.use_character_maps.extend(from_document);
            match name {
                None => build_tree = own_build_tree,
                Some(n) => {
                    let build_tree = own_build_tree.unwrap_or(!matches!(own.method, crate::serialize::params::Method::Json | crate::serialize::params::Method::Adaptive));
                    named.push((n.clone(), OutputFormat { params: own, method_given: own_method_given, build_tree }));
                }
            }
        }
        Ok(build_tree)
    }

    /// An xsl:output's parameter-document (section 26): the output:serialization-parameters document at href (against
    /// the element e's base URI) read over params, its cdata-section-elements and suppress-indentation joining those
    /// of params; the names of the parameters it gives. A document that cannot be found is ignored; one that is
    /// ill-formed or no parameter document is SEPM0017.
    fn parameter_document(&self, e: u32, href: &str, params: &mut SerializationParams, method_given: &mut bool) -> Result<Vec<String>, XPathError> {
        let base = self.element_base_uri(e);
        let href = href.trim();
        let uri = if crate::core::uri::is_absolute(href) || base.is_empty() { href.to_owned() } else { crate::core::uri::resolve_reference(href, &base).unwrap_or_else(|| href.to_owned()) };
        read_parameter_document(&self.static_dc.resources, &uri, &base, params, method_given)
    }
}

/// The output:serialization-parameters document at uri (base: the static base URI the resolver is told) read over
/// params (section 26, Serialization 3.1 section 3.1), its cdata-section-elements and suppress-indentation joining
/// those of params; the names of the parameters it gives. A document that cannot be found is ignored; one that is
/// ill-formed or no parameter document is SEPM0017.
pub(crate) fn read_parameter_document(resources: &crate::xpath::resources::Resources, uri: &str, base: &str, params: &mut SerializationParams, method_given: &mut bool) -> Result<Vec<String>, XPathError> {
    let doc = match resources.load_document(uri, base) {
        Ok(doc) => doc,
        Err(why) if resources.load_text(uri, base).is_ok() => return Err(XPathError::new("SEPM0017", format!("the parameter document {uri} is not well-formed: {why}"))),
        Err(_) => return Ok(Vec::new()),
    };
    let (cdata, suppress) = (std::mem::take(&mut params.cdata_section_elements), std::mem::take(&mut params.suppress_indentation));
    let given = params
        .apply_element(&crate::tree::NodeRef::document_element(&doc))
        .map_err(|err| if err.code.starts_with("SE") { err } else { XPathError::new("SEPM0017", format!("{uri} is no parameter document: {}", err.message)) })?;
    params.cdata_section_elements.splice(0..0, cdata);
    params.suppress_indentation.splice(0..0, suppress);
    *method_given |= given.iter().any(|g| g == "method");
    Ok(given)
}

/// Reads the attributes in no namespace of the xsl:output element e (as its shadow attributes make them) into params
/// (method_given: whether method was among them). An attribute of another namespace is the implementation's to read,
/// or to set aside.
pub(crate) fn read_output(doc: &Document, e: u32, attributes: &[(String, String)], params: &mut SerializationParams, method_given: &mut bool) -> Result<(), XPathError> {
    const STANDARD: &[&str] =
        &["default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "use-when", "xpath-default-namespace"];
    for (name, value) in attributes {
        let (name, value) = (name.as_str(), value.as_str());
        match name {
            "name" => {}
            "build-tree" => {
                if !matches!(compared(value), "yes" | "no") {
                    return Err(XPathError::new("XTSE0020", format!("build-tree=\"{value}\" is not yes or no")));
                }
            }
            // Read by Compiler::output_definitions, for the definition it belongs to.
            "parameter-document" => {}
            // A zero-length value leaves the parameter absent (section 26), over a value of lower precedence too.
            "doctype-system" if value.is_empty() => params.doctype_system = None,
            "doctype-public" if value.is_empty() => params.doctype_public = None,
            s if STANDARD.contains(&s) => {}
            // Read by Compiler::output_definitions, which knows the character maps.
            "use-character-maps" => {}
            n if PARAMETER_NAMES.contains(&n) => {
                params.set_lexical(doc, e, n, value).map_err(|err| if err.code == "SEPM0017" { XPathError::new(if n == "method" { "XTSE1570" } else { "XTSE0020" }, err.message) } else { err })?;
                if n == "method" {
                    *method_given = true;
                }
            }
            _ => return Err(XPathError::new("XTSE0090", format!("xsl:output has no attribute {name}"))),
        }
    }
    Ok(())
}
